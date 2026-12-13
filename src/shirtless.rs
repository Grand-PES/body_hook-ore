//! Native shirtless goal celebration support for PES2021 & Football Life.
//!
//! Replaces hardcoded RVA Lua/x64 caves with cross-EXE AoB mid-hooks, live in-engine skin-tone
//! capture, drop-in `Asset/model/character/face/real/<id>/` probing, full LiveCPK + CriFsBinder
//! CPK resolution for per-player `body.ini`, and direct `"ore.lua.v1"` script controls
//! (`body_hook.shirtless.*`).

use crate::config::{PluginConfig, ShirtlessMode, reload_config};
use crate::game::{
    BoundedMap, current_addrs, current_host, debug_log, game_file_exists,
    game_load_tex_if_exists, game_release_resource, to_nul_bytes,
};
use crate::patterns::ShirtlessAddresses;
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, Ordering};
use ore_plugin_abi::sdk::{HostRef, LuaCallRef};
use ore_plugin_abi::{ORE_MIDCTX_SKIP_STOLEN, OreLuaCallCtx, OreMidContext};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const MAX_BODY_INI_BYTES: usize = 64 * 1024;
const MAX_INI_CACHE_ENTRIES: usize = 512;
const MAX_TEX_CACHE_ENTRIES: usize = 128;
const NEYMAR_PLAYER_ID: u32 = 40352;
const SHIRTLESS_CASE_MIN: u8 = 0x0E;
const SHIRTLESS_CASE_MAX: u8 = 0x11;
const MAT_ARM_HASH: u32 = 0x5794_8546;
const MAT_TORSO_HASH: u32 = 0xB5BE_0C46;

const PATH_SHIRTLESS_BODY: &str = "/Assets/pes16/model/character/parts/naked/scenes/shirtless_body.fmdl";
const PATH_UNDERSHIRT_BODY: &str = "/Assets/pes16/model/character/parts/undershirt/scenes/undershirt.fmdl";
const PATH_UNDERSHIRT_TEX: &str = "/Assets/pes16/model/character/parts/undershirt/sourceimages/undershirt_bsm.ftex";
const PATH_KONAMI_SHORTS: &str = "/Assets/pes16/model/character/parts/shirtless/shorts/pants.fmdl";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlayerBodyIni {
    pub present: bool,
    pub mode: Option<ShirtlessMode>,
    pub skin_tone: Option<u8>,
    pub konami_shorts: Option<bool>,
    pub neymar_native: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastCelebration {
    pub player_id: u32,
    pub skin_tone: u8,
    pub mode: &'static str,
    pub source: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShirtlessSettings {
    pub enabled: bool,
    pub default_mode: ShirtlessMode,
    pub lua_mode_override: Option<ShirtlessMode>,
    pub neymar_native: bool,
    pub konami_shorts: bool,
}

impl ShirtlessSettings {
    fn effective_config_mode(self) -> ShirtlessMode {
        self.lua_mode_override.unwrap_or(self.default_mode)
    }
}

struct PinnedPathBuf {
    raw: Box<[u8; 260]>,
}

impl PinnedPathBuf {
    fn new(initial: Option<&str>) -> Self {
        let mut raw = Box::new([0u8; 260]);
        if let Some(s) = initial {
            let bytes = s.as_bytes();
            if bytes.len() < raw.len() {
                raw[..bytes.len()].copy_from_slice(bytes);
                raw[bytes.len()] = 0;
            }
        }
        Self { raw }
    }

    fn write_cstr(&mut self, s: &str) -> Option<u64> {
        let bytes = s.as_bytes();
        if bytes.is_empty() || bytes.len() >= self.raw.len() {
            return None;
        }
        self.raw[..bytes.len()].copy_from_slice(bytes);
        self.raw[bytes.len()] = 0;
        Some(self.raw.as_ptr() as u64)
    }

    fn as_ptr_u64(&self) -> u64 {
        self.raw.as_ptr() as u64
    }
}

struct NativeSlotsBackup {
    model_slot_11: u64,
    tex_slot_11: u64,
    naked_hand_l_slot: u64,
    naked_hand_r_slot: u64,
    orig_model_ptr: u64,
    orig_tex_ptr: u64,
    orig_hand_l_ptr: u64,
    orig_hand_r_ptr: u64,
}

struct ShirtlessState {
    settings: ShirtlessSettings,
    backup: Option<NativeSlotsBackup>,
    active_undershirt_branch: bool,
    active_tone: Option<u8>,
    active_torso_bsm_path: Option<String>,
    konami_shorts_pending: bool,
    random_flip: bool,
    last: Option<LastCelebration>,
    model_buf: PinnedPathBuf,
    tex_buf: PinnedPathBuf,
    hand_l_buf: PinnedPathBuf,
    hand_r_buf: PinnedPathBuf,
    shorts_buf: PinnedPathBuf,
    ini_cache: BoundedMap<u32, PlayerBodyIni>,
    torso_bsm_cache: BoundedMap<String, u64>,
}

impl ShirtlessState {
    fn new(cfg: &PluginConfig, addrs: Option<ShirtlessAddresses>) -> Self {
        Self {
            settings: ShirtlessSettings {
                enabled: cfg.shirtless_celebration && addrs.is_some(),
                default_mode: cfg.shirtless_mode,
                lua_mode_override: None,
                neymar_native: cfg.shirtless_neymar_native,
                konami_shorts: cfg.shirtless_konami_shorts,
            },
            backup: None,
            active_undershirt_branch: false,
            active_tone: None,
            active_torso_bsm_path: None,
            konami_shorts_pending: false,
            random_flip: false,
            last: None,
            model_buf: PinnedPathBuf::new(None),
            tex_buf: PinnedPathBuf::new(None),
            hand_l_buf: PinnedPathBuf::new(None),
            hand_r_buf: PinnedPathBuf::new(None),
            shorts_buf: PinnedPathBuf::new(Some(PATH_KONAMI_SHORTS)),
            ini_cache: BoundedMap::new(MAX_INI_CACHE_ENTRIES),
            torso_bsm_cache: BoundedMap::new(MAX_TEX_CACHE_ENTRIES),
        }
    }
}

static STATE: OnceLock<Mutex<Option<ShirtlessState>>> = OnceLock::new();
static ACTIVE_FLAG: AtomicBool = AtomicBool::new(false);

fn state_slot() -> &'static Mutex<Option<ShirtlessState>> {
    STATE.get_or_init(|| Mutex::new(None))
}

pub fn init_shirtless(host: HostRef<'_>, cfg: &PluginConfig, addrs: Option<ShirtlessAddresses>) {
    let mut st = ShirtlessState::new(cfg, addrs);
    if let Some(a) = addrs
        && let (Some(m), Some(t), Some(hl), Some(hr)) = (
            host.read_u64(a.model_slot_11),
            host.read_u64(a.tex_slot_11),
            host.read_u64(a.naked_hand_l_slot),
            host.read_u64(a.naked_hand_r_slot),
        )
    {
        st.backup = Some(NativeSlotsBackup {
            model_slot_11: a.model_slot_11,
            tex_slot_11: a.tex_slot_11,
            naked_hand_l_slot: a.naked_hand_l_slot,
            naked_hand_r_slot: a.naked_hand_r_slot,
            orig_model_ptr: m,
            orig_tex_ptr: t,
            orig_hand_l_ptr: hl,
            orig_hand_r_ptr: hr,
        });
    }
    ACTIVE_FLAG.store(st.settings.enabled, Ordering::Release);
    if let Ok(mut guard) = state_slot().lock() {
        *guard = Some(st);
    }
}

pub fn shutdown_shirtless(host: Option<HostRef<'_>>) {
    ACTIVE_FLAG.store(false, Ordering::Release);
    let old = state_slot().lock().ok().and_then(|mut g| g.take());
    if let Some(mut st) = old {
        if let (Some(h), Some(bk)) = (host, &st.backup) {
            restore_native_slots(h, bk);
        }
        for mut handle in st.torso_bsm_cache.drain_values() {
            game_release_resource(&mut handle);
        }
    }
}

pub fn is_shirtless_active() -> bool {
    ACTIVE_FLAG.load(Ordering::Acquire)
}

fn restore_native_slots(host: HostRef<'_>, bk: &NativeSlotsBackup) {
    let _ = host.write_bytes(bk.model_slot_11, &bk.orig_model_ptr.to_le_bytes());
    let _ = host.write_bytes(bk.tex_slot_11, &bk.orig_tex_ptr.to_le_bytes());
    let _ = host.write_bytes(bk.naked_hand_l_slot, &bk.orig_hand_l_ptr.to_le_bytes());
    let _ = host.write_bytes(bk.naked_hand_r_slot, &bk.orig_hand_r_ptr.to_le_bytes());
}

// ---------------------------------------------------------------------------
// Per-player `body.ini` Everything Resolver (LiveCPK -> Lua -> CriFsBinder CPK)
// ---------------------------------------------------------------------------

/// Parses a `body.ini` buffer's `[shirtless]` section.
pub fn parse_body_ini_text(text: &str) -> PlayerBodyIni {
    let mut out = PlayerBodyIni {
        present: true,
        ..PlayerBodyIni::default()
    };
    let mut in_shirtless = false;
    for raw_line in text.lines() {
        let line = strip_inline_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let sec = line[1..line.len() - 1].trim();
            in_shirtless = sec.eq_ignore_ascii_case("shirtless");
            continue;
        }
        if !in_shirtless {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = strip_ini_quotes(v.trim());
        if key.eq_ignore_ascii_case("mode") {
            out.mode = ShirtlessMode::parse(val);
        } else if key.eq_ignore_ascii_case("skin_tone") || key.eq_ignore_ascii_case("skin") {
            if let Ok(n) = val.parse::<u8>()
                && (1..=6).contains(&n)
            {
                out.skin_tone = Some(n);
            }
        } else if key.eq_ignore_ascii_case("konami_shorts") {
            out.konami_shorts = parse_ini_bool(val);
        } else if key.eq_ignore_ascii_case("neymar_native") {
            out.neymar_native = parse_ini_bool(val);
        }
    }
    out
}

fn strip_inline_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    for (idx, b) in line.bytes().enumerate() {
        match b {
            b'"' if !in_single => in_double = !in_double,
            b'\'' if !in_double => in_single = !in_single,
            b';' | b'#' if !in_double && !in_single => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn strip_ini_quotes(s: &str) -> &str {
    let b = s.as_bytes();
    if b.len() >= 2 && ((b[0] == b'"' && b[b.len() - 1] == b'"') || (b[0] == b'\'' && b[b.len() - 1] == b'\'')) {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

fn parse_ini_bool(val: &str) -> Option<bool> {
    match val.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Decompresses a CRIWARE `"CRILAYLA"` chunk into up to `max_out` bytes.
pub fn decompress_crilayla(src: &[u8], max_out: usize) -> Option<Vec<u8>> {
    if src.len() < 16 + 256 || &src[..8] != b"CRILAYLA" {
        return None;
    }
    let uncompressed_size = u32::from_le_bytes(src[8..12].try_into().ok()?) as usize;
    let compressed_size = u32::from_le_bytes(src[12..16].try_into().ok()?) as usize;
    let total_out = 256usize.checked_add(uncompressed_size)?;
    if total_out > max_out || 16usize.checked_add(compressed_size)?.checked_add(256)? > src.len() {
        return None;
    }

    let mut out = vec![0u8; total_out];
    let header_off = 16 + compressed_size;
    out[..256].copy_from_slice(&src[header_off..header_off + 256]);

    let stream = &src[16..16 + compressed_size];
    let mut byte_cursor = stream.len();
    let mut bit_pool: u32 = 0;
    let mut bits_left: usize = 0;

    let mut get_bits = |count: usize| -> Option<usize> {
        while bits_left < count {
            if byte_cursor == 0 {
                return None;
            }
            byte_cursor -= 1;
            bit_pool = (bit_pool << 8) | u32::from(stream[byte_cursor]);
            bits_left += 8;
        }
        bits_left -= count;
        let mask = (1u32 << count) - 1;
        Some(((bit_pool >> bits_left) & mask) as usize)
    };

    let mut written = 0usize;
    let out_end = total_out - 1;
    while written < uncompressed_size {
        let flag = get_bits(1)?;
        if flag == 0 {
            let byte = get_bits(8)? as u8;
            out[out_end - written] = byte;
            written += 1;
        } else {
            let offset = get_bits(13)? + 3;
            let mut match_len = 3usize;
            let mut finished_vle = false;
            for &bits in &[2usize, 3, 5, 8] {
                let extra = get_bits(bits)?;
                match_len += extra;
                if extra != (1usize << bits) - 1 {
                    finished_vle = true;
                    break;
                }
            }
            if !finished_vle {
                loop {
                    let extra = get_bits(8)?;
                    match_len += extra;
                    if extra != 255 {
                        break;
                    }
                    if written + match_len > uncompressed_size {
                        return None;
                    }
                }
            }
            for _ in 0..match_len {
                if written >= uncompressed_size {
                    break;
                }
                let dst_idx = out_end - written;
                let src_idx = dst_idx.checked_add(offset)?;
                if src_idx >= out.len() {
                    return None;
                }
                out[dst_idx] = out[src_idx];
                written += 1;
            }
        }
    }
    Some(out)
}

#[repr(C)]
#[derive(Default)]
struct CriBinderFileInfo {
    unk0: u64,
    cpk_path_ptr: u64,
    offset: u64,
    stored_size: u64,
    extract_size: u64,
    unk5: u64,
}

fn game_exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
}

fn resolve_cpk_disk_path(raw_cpk_path: &str) -> PathBuf {
    let trimmed = raw_cpk_path.trim().trim_start_matches(".\\").trim_start_matches("./");
    let p = Path::new(trimmed);
    if p.is_absolute() {
        p.to_path_buf()
    } else if let Some(dir) = game_exe_dir() {
        dir.join(p)
    } else {
        p.to_path_buf()
    }
}

fn read_body_ini_from_cpk(host: HostRef<'_>, player_id: u32) -> Option<PlayerBodyIni> {
    let addrs = current_addrs()?.shirtless?;
    let get_binder = addrs.fn_get_cri_binder?;
    let binder_find = addrs.fn_cri_binder_find?;

    // SAFETY: `get_binder` was resolved from PES2021's zero-arg singleton getter returning the
    // global CriFsBinderHn pointer (`0` when unmounted).
    let binder = unsafe {
        let f: unsafe extern "system" fn() -> u64 = core::mem::transmute(get_binder);
        f()
    };
    if binder == 0 {
        return None;
    }

    let slash_path = format!("Asset/model/character/face/real/{player_id}/body.ini");
    let backslash_path = format!("Asset\\model\\character\\face\\real\\{player_id}\\body.ini");
    let mut info = CriBinderFileInfo::default();
    let mut exists: i32 = 0;

    for cand in [&slash_path, &backslash_path] {
        let nul = to_nul_bytes(cand);
        info = CriBinderFileInfo::default();
        exists = 0;
        // SAFETY: `binder_find` takes `(binder, cstr_path, out_info_48bytes, out_exists)` cleanly.
        unsafe {
            let f: unsafe extern "system" fn(u64, *const u8, *mut CriBinderFileInfo, *mut i32) -> i64 =
                core::mem::transmute(binder_find);
            let _ = f(binder, nul.as_ptr(), &mut info, &mut exists);
        }
        if exists != 0 && info.cpk_path_ptr != 0 {
            break;
        }
    }

    if exists == 0 || info.cpk_path_ptr == 0 || info.stored_size == 0 || info.stored_size > MAX_BODY_INI_BYTES as u64 {
        return None;
    }
    let cpk_rel = host.read_cstr(info.cpk_path_ptr, 512)?;
    let cpk_path = resolve_cpk_disk_path(&cpk_rel);
    let mut file = File::open(cpk_path).ok()?;
    file.seek(SeekFrom::Start(info.offset)).ok()?;
    let mut buf = vec![0u8; info.stored_size as usize];
    file.read_exact(&mut buf).ok()?;
    let decoded = if buf.starts_with(b"CRILAYLA") {
        decompress_crilayla(&buf, MAX_BODY_INI_BYTES)?
    } else {
        buf
    };
    let text = String::from_utf8_lossy(&decoded);
    Some(parse_body_ini_text(&text))
}

fn read_body_ini_from_disk(path_str: &str) -> Option<PlayerBodyIni> {
    let meta = std::fs::metadata(path_str).ok()?;
    if meta.len() > MAX_BODY_INI_BYTES as u64 {
        return None;
    }
    let bytes = std::fs::read(path_str).ok()?;
    if bytes.len() > MAX_BODY_INI_BYTES {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    Some(parse_body_ini_text(&text))
}

fn resolve_player_body_ini(host: HostRef<'_>, player_id: u32) -> PlayerBodyIni {
    if let Ok(guard) = state_slot().lock()
        && let Some(st) = guard.as_ref()
        && let Some(cached) = st.ini_cache.get(&player_id)
    {
        return *cached;
    }

    let rel = format!("Asset\\model\\character\\face\\real\\{player_id}\\body.ini");
    let resolved = host
        .config_v1()
        .and_then(|cfg| cfg.resolve_livecpk(&rel))
        .and_then(|disk| read_body_ini_from_disk(&disk))
        .or_else(|| read_body_ini_from_cpk(host, player_id))
        .unwrap_or_default();

    if let Ok(mut guard) = state_slot().lock()
        && let Some(st) = guard.as_mut()
    {
        let _ = st.ini_cache.insert(player_id, resolved);
    }
    resolved
}

// ---------------------------------------------------------------------------
// Drop-in path selection & native fallback logic (pure helpers for unit tests)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedAssetPlan {
    model_path: Option<String>,
    tex_path: Option<String>,
    hand_l_path: Option<String>,
    hand_r_path: Option<String>,
    torso_bsm_path: Option<String>,
    use_konami_shorts: bool,
    undershirt_branch: bool,
    source: &'static str,
}

fn resolve_shirtless_assets_with<F>(
    player_id: u32,
    mode: ShirtlessMode,
    skin_tone: u8,
    allow_konami_shorts: bool,
    mut exists: F,
) -> ResolvedAssetPlan
where
    F: FnMut(&str) -> bool,
{
    let face_dir = format!("/Assets/pes16/model/character/face/real/{player_id}/");
    let p_naked_model = format!("{face_dir}naked_body.fmdl");
    let p_under_model = format!("{face_dir}undershirt.fmdl");
    let p_naked_tex = format!("{face_dir}sourceimages/naked_bsm.ftex");
    let p_under_tex = format!("{face_dir}sourceimages/undershirt_bsm.ftex");
    let p_torso_tex = format!("{face_dir}sourceimages/torso_bsm.ftex");
    let p_naked_hl = format!("{face_dir}naked_hand_l.fmdl");
    let p_naked_hr = format!("{face_dir}naked_hand_r.fmdl");
    let p_under_hl = format!("{face_dir}undershirt_hand_l.fmdl");
    let p_under_hr = format!("{face_dir}undershirt_hand_r.fmdl");

    let g_naked_tex = format!("/Assets/pes16/model/character/parts/naked/sourceimages/naked_{skin_tone}_bsm.ftex");
    let g_naked_hl = format!("/Assets/pes16/model/character/parts/naked/scenes/naked_han{skin_tone}_l.fmdl");
    let g_naked_hr = format!("/Assets/pes16/model/character/parts/naked/scenes/naked_han{skin_tone}_r.fmdl");
    let g_torso_hl = format!("/Assets/pes16/model/character/parts/torso/scenes/torso_han{skin_tone}_l.fmdl");
    let g_torso_hr = format!("/Assets/pes16/model/character/parts/torso/scenes/torso_han{skin_tone}_r.fmdl");

    let has_player_naked_model = exists(&p_naked_model);
    let mut used_player = false;
    let mut used_global = false;

    let (model_path, tex_path, hand_l_path, hand_r_path, torso_bsm_path, undershirt_branch) = match mode {
        ShirtlessMode::Naked | ShirtlessMode::Random => {
            let model = if has_player_naked_model {
                used_player = true;
                Some(p_naked_model)
            } else if exists(PATH_SHIRTLESS_BODY) {
                used_global = true;
                Some(PATH_SHIRTLESS_BODY.to_string())
            } else {
                None
            };
            let tex = if exists(&p_naked_tex) {
                used_player = true;
                Some(p_naked_tex)
            } else if exists(&g_naked_tex) {
                used_global = true;
                Some(g_naked_tex)
            } else {
                None
            };
            let hl = if exists(&p_naked_hl) {
                used_player = true;
                Some(p_naked_hl)
            } else if exists(&g_naked_hl) {
                used_global = true;
                Some(g_naked_hl)
            } else {
                None
            };
            let hr = if exists(&p_naked_hr) {
                used_player = true;
                Some(p_naked_hr)
            } else if exists(&g_naked_hr) {
                used_global = true;
                Some(g_naked_hr)
            } else {
                None
            };
            (model, tex, hl, hr, None, false)
        }
        ShirtlessMode::Undershirt => {
            let model = if exists(&p_under_model) {
                used_player = true;
                Some(p_under_model)
            } else if exists(PATH_UNDERSHIRT_BODY) {
                used_global = true;
                Some(PATH_UNDERSHIRT_BODY.to_string())
            } else {
                None
            };
            let tex = if exists(&p_under_tex) {
                used_player = true;
                Some(p_under_tex)
            } else if exists(PATH_UNDERSHIRT_TEX) {
                used_global = true;
                Some(PATH_UNDERSHIRT_TEX.to_string())
            } else {
                None
            };
            let hl = if exists(&p_under_hl) {
                used_player = true;
                Some(p_under_hl)
            } else if exists(&p_naked_hl) {
                used_player = true;
                Some(p_naked_hl)
            } else if exists(&g_torso_hl) {
                used_global = true;
                Some(g_torso_hl)
            } else {
                None
            };
            let hr = if exists(&p_under_hr) {
                used_player = true;
                Some(p_under_hr)
            } else if exists(&p_naked_hr) {
                used_player = true;
                Some(p_naked_hr)
            } else if exists(&g_torso_hr) {
                used_global = true;
                Some(g_torso_hr)
            } else {
                None
            };
            let torso_bsm = if exists(&p_torso_tex) {
                used_player = true;
                Some(p_torso_tex)
            } else {
                None
            };
            (model, tex, hl, hr, torso_bsm, true)
        }
    };

    let source = if used_player {
        "player"
    } else if used_global {
        "global"
    } else {
        "vanilla"
    };
    let use_konami_shorts = allow_konami_shorts && !has_player_naked_model && exists(PATH_KONAMI_SHORTS);

    ResolvedAssetPlan {
        model_path,
        tex_path,
        hand_l_path,
        hand_r_path,
        torso_bsm_path,
        use_konami_shorts,
        undershirt_branch,
        source,
    }
}

fn game_virtual_exists(path: &str) -> bool {
    let nul = to_nul_bytes(path);
    game_file_exists(&nul)
}

fn neymar_has_custom_override(player_id: u32, body_ini: &PlayerBodyIni) -> bool {
    if body_ini.mode.is_some() || body_ini.skin_tone.is_some() {
        return true;
    }
    let dir = format!("/Assets/pes16/model/character/face/real/{player_id}/");
    [
        format!("{dir}naked_body.fmdl"),
        format!("{dir}undershirt.fmdl"),
        format!("{dir}sourceimages/naked_bsm.ftex"),
        format!("{dir}sourceimages/undershirt_bsm.ftex"),
        format!("{dir}sourceimages/torso_bsm.ftex"),
    ]
    .iter()
    .any(|p| game_virtual_exists(p))
}

fn select_concrete_mode(configured: ShirtlessMode, random_flip: &mut bool) -> ShirtlessMode {
    match configured {
        ShirtlessMode::Random => {
            *random_flip = !*random_flip;
            if *random_flip {
                ShirtlessMode::Naked
            } else {
                ShirtlessMode::Undershirt
            }
        }
        other => other,
    }
}

// ---------------------------------------------------------------------------
// Mid-hook handlers
// ---------------------------------------------------------------------------

pub fn handle_capture(c: &mut OreMidContext) {
    let Some(host) = current_host() else {
        return;
    };
    let Some(player_id) = host.read_u32(c.rbx + 0x0C) else {
        return;
    };

    if player_id == NEYMAR_PLAYER_ID {
        let body_ini = resolve_player_body_ini(host, player_id);
        let default_neymar_native = state_slot()
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|st| st.settings.neymar_native))
            .unwrap_or(true);
        let stay_native = body_ini.neymar_native.unwrap_or(default_neymar_native)
            && !neymar_has_custom_override(player_id, &body_ini);
        if stay_native {
            if let Ok(mut guard) = state_slot().lock()
                && let Some(st) = guard.as_mut()
            {
                if let Some(bk) = &st.backup {
                    restore_native_slots(host, bk);
                }
                st.active_undershirt_branch = false;
                st.active_tone = None;
                st.active_torso_bsm_path = None;
                st.konami_shorts_pending = false;
                st.last = Some(LastCelebration {
                    player_id,
                    skin_tone: 2,
                    mode: "native",
                    source: "neymar_native",
                });
            }
            debug_log("body_hook: shirtless Neymar (40352) native celebration preserved");
            return;
        }
    }

    // Keep the real scorer ID in `[rbx + 0x0C]` by skipping `mov dword ptr [rbx+0xC], 0x9DA0`.
    c.flags |= ORE_MIDCTX_SKIP_STOLEN;
}

pub fn handle_apply_slots(c: &OreMidContext) {
    let Some(host) = current_host() else {
        return;
    };
    let Some(case_id) = host.read_u8(c.rbx + 0x54) else {
        return;
    };
    if !(SHIRTLESS_CASE_MIN..=SHIRTLESS_CASE_MAX).contains(&case_id) {
        return;
    }
    let Some(player_id) = host.read_u32(c.rbx + 0x0C) else {
        return;
    };
    let raw_skin = host
        .read_u8(c.rsp + 0x50 + 0x2D)
        .map(|b| b & 0x07)
        .unwrap_or(0);
    let live_skin = if (1..=6).contains(&raw_skin) {
        raw_skin
    } else {
        2
    };

    let body_ini = resolve_player_body_ini(host, player_id);

    let (neymar_native, configured_mode, allow_konami_shorts, random_next) = {
        let Ok(mut guard) = state_slot().lock() else {
            return;
        };
        let Some(st) = guard.as_mut() else {
            return;
        };
        if !st.settings.enabled {
            return;
        }
        let ney = body_ini.neymar_native.unwrap_or(st.settings.neymar_native);
        if player_id == NEYMAR_PLAYER_ID && ney && !neymar_has_custom_override(player_id, &body_ini) {
            return;
        }
        let cfg_mode = body_ini
            .mode
            .unwrap_or_else(|| st.settings.effective_config_mode());
        let concrete = select_concrete_mode(cfg_mode, &mut st.random_flip);
        let allow_shorts = body_ini.konami_shorts.unwrap_or(st.settings.konami_shorts);
        (ney, concrete, allow_shorts, allow_shorts)
    };
    let _ = (neymar_native, random_next);

    let skin_tone = body_ini.skin_tone.unwrap_or(live_skin);
    let plan = resolve_shirtless_assets_with(
        player_id,
        configured_mode,
        skin_tone,
        allow_konami_shorts,
        game_virtual_exists,
    );

    if let Ok(mut guard) = state_slot().lock()
        && let Some(st) = guard.as_mut()
        && let Some(bk) = &st.backup
    {
        let model_ptr = plan
            .model_path
            .as_deref()
            .and_then(|p| st.model_buf.write_cstr(p))
            .unwrap_or(bk.orig_model_ptr);
        let tex_ptr = plan
            .tex_path
            .as_deref()
            .and_then(|p| st.tex_buf.write_cstr(p))
            .unwrap_or(bk.orig_tex_ptr);
        let hl_ptr = plan
            .hand_l_path
            .as_deref()
            .and_then(|p| st.hand_l_buf.write_cstr(p))
            .unwrap_or(bk.orig_hand_l_ptr);
        let hr_ptr = plan
            .hand_r_path
            .as_deref()
            .and_then(|p| st.hand_r_buf.write_cstr(p))
            .unwrap_or(bk.orig_hand_r_ptr);

        let _ = host.write_bytes(bk.model_slot_11, &model_ptr.to_le_bytes());
        let _ = host.write_bytes(bk.tex_slot_11, &tex_ptr.to_le_bytes());
        let _ = host.write_bytes(bk.naked_hand_l_slot, &hl_ptr.to_le_bytes());
        let _ = host.write_bytes(bk.naked_hand_r_slot, &hr_ptr.to_le_bytes());

        st.active_undershirt_branch = plan.undershirt_branch;
        st.active_tone = Some(skin_tone);
        st.active_torso_bsm_path = plan.torso_bsm_path.clone();
        st.konami_shorts_pending = plan.use_konami_shorts;
        st.last = Some(LastCelebration {
            player_id,
            skin_tone,
            mode: configured_mode.as_str(),
            source: plan.source,
        });
    }

    debug_log(&format!(
        "body_hook: shirtless celebration player={} mode={} skin={} source={}",
        player_id,
        configured_mode.as_str(),
        skin_tone,
        plan.source
    ));
}

pub fn handle_part_dispatch(c: &mut OreMidContext) {
    let Some(addrs) = current_addrs().and_then(|a| a.shirtless) else {
        return;
    };
    let esi = (c.rsi & 0xFFFF_FFFF) as u32;
    let enter_special = esi == 9
        || (esi == 11
            && state_slot()
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|st| st.active_undershirt_branch))
                .unwrap_or(false));
    c.rip = if enter_special {
        addrs.part_dispatch_special_target
    } else {
        addrs.part_dispatch_normal_target
    };
}

pub fn handle_material_tone(c: &mut OreMidContext) {
    let esi = (c.rsi & 0xFFFF_FFFF) as u32;
    if esi != 11 {
        return;
    }
    if let Ok(guard) = state_slot().lock()
        && let Some(st) = guard.as_ref()
        && let Some(tone) = st.active_tone
    {
        c.r8 = u64::from(tone);
    }
}

pub fn handle_torso_bsm_bind(c: &mut OreMidContext) {
    let esi = (c.rsi & 0xFFFF_FFFF) as u32;
    let mat_hash = (c.rbx & 0xFFFF_FFFF) as u32;
    if esi != 11 || (mat_hash != MAT_ARM_HASH && mat_hash != MAT_TORSO_HASH) {
        return;
    }
    let path = match state_slot().lock() {
        Ok(guard) => guard
            .as_ref()
            .and_then(|st| st.active_torso_bsm_path.clone()),
        Err(_) => return,
    };
    let Some(tex_path) = path else {
        return;
    };
    let cached = state_slot()
        .lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|st| st.torso_bsm_cache.get(&tex_path).copied()));
    let handle = if let Some(h) = cached {
        h
    } else {
        let nul = to_nul_bytes(&tex_path);
        let h = game_load_tex_if_exists(&nul);
        if h != 0
            && let Ok(mut guard) = state_slot().lock()
            && let Some(st) = guard.as_mut()
            && let Some(mut evicted) = st.torso_bsm_cache.insert(tex_path.clone(), h)
        {
            game_release_resource(&mut evicted);
        }
        h
    };
    if handle != 0 {
        c.r9 = handle;
        debug_log(&format!("body_hook: shirtless torso_bsm loaded `{tex_path}`"));
    }
}

pub fn handle_konami_shorts(c: &mut OreMidContext) {
    let Some(addrs) = current_addrs().and_then(|a| a.shirtless) else {
        return;
    };
    let mut ptr = addrs.native_pants_path;
    let pending_ptr = state_slot().lock().ok().and_then(|mut g| {
        let st = g.as_mut()?;
        if !st.konami_shorts_pending {
            return None;
        }
        st.konami_shorts_pending = false;
        Some(st.shorts_buf.as_ptr_u64())
    });
    if let Some(custom_ptr) = pending_ptr
        && game_virtual_exists(PATH_KONAMI_SHORTS)
    {
        ptr = custom_ptr;
        debug_log("body_hook: shirtless konami_shorts override applied");
    }
    c.rdx = ptr;
}

// ---------------------------------------------------------------------------
// `"ore.lua.v1"` registration (`body_hook.shirtless.*`)
// ---------------------------------------------------------------------------

pub fn register_lua_api(host: HostRef<'_>) -> Vec<u64> {
    let Some(lua) = host.lua_v1() else {
        return Vec::new();
    };
    let entries: &[(&str, ore_plugin_abi::OreLuaFn)] = &[
        ("body_hook.shirtless.set_mode", lua_shirtless_set_mode),
        ("body_hook.shirtless.get_mode", lua_shirtless_get_mode),
        ("body_hook.shirtless.get_last", lua_shirtless_get_last),
        ("body_hook.shirtless.is_active", lua_shirtless_is_active),
        ("body_hook.shirtless.reload", lua_shirtless_reload),
    ];
    let mut handles = Vec::with_capacity(entries.len());
    for &(path, cb) in entries {
        // SAFETY: `cb` uses static global plugin state; `user_data` is unused/null.
        if let Some(h) = unsafe { lua.register_fn(path, cb, core::ptr::null_mut()) } {
            handles.push(h);
        } else {
            host.log_warn(&format!(
                "body_hook: failed to register Lua function `{path}` (Lua disabled or conflict)"
            ));
        }
    }
    if !handles.is_empty() {
        host.log_info(&format!(
            "body_hook: registered {} Lua helper(s) under body_hook.shirtless",
            handles.len()
        ));
    }
    handles
}

fn with_lua_call(
    ctx: *mut OreLuaCallCtx,
    f: impl FnOnce(HostRef<'static>, &LuaCallRef<'_>) -> bool,
) -> u8 {
    let Some(host) = current_host() else {
        return 0;
    };
    let Some(lua) = host.lua_v1() else {
        return 0;
    };
    // SAFETY: `ctx` is provided live by `ore.lua.v1` for the synchronous duration of this call.
    let Some(call) = (unsafe { lua.wrap_call(ctx) }) else {
        return 0;
    };
    u8::from(f(host, &call))
}

unsafe extern "C" fn lua_shirtless_set_mode(ctx: *mut OreLuaCallCtx, _user: *mut c_void) -> u8 {
    with_lua_call(ctx, |_host, call| {
        let Some(raw) = call.arg_str(0) else {
            call.set_error("body_hook.shirtless.set_mode expects string argument (\"naked\", \"undershirt\", \"random\", or \"default\")");
            return false;
        };
        let norm = raw.trim().to_ascii_lowercase();
        let next_override = if norm == "default" {
            None
        } else if let Some(m) = ShirtlessMode::parse(&norm) {
            Some(m)
        } else {
            call.set_error("invalid shirtless mode (expected \"naked\", \"undershirt\", \"random\", or \"default\")");
            return false;
        };
        if let Ok(mut guard) = state_slot().lock()
            && let Some(st) = guard.as_mut()
        {
            st.settings.lua_mode_override = next_override;
        }
        call.ret_bool(true);
        true
    })
}

unsafe extern "C" fn lua_shirtless_get_mode(ctx: *mut OreLuaCallCtx, _user: *mut c_void) -> u8 {
    with_lua_call(ctx, |_host, call| {
        let mode = state_slot()
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|st| st.settings.effective_config_mode()))
            .unwrap_or(ShirtlessMode::Naked);
        call.ret_str(mode.as_str());
        true
    })
}

unsafe extern "C" fn lua_shirtless_get_last(ctx: *mut OreLuaCallCtx, _user: *mut c_void) -> u8 {
    with_lua_call(ctx, |_host, call| {
        let last = state_slot()
            .lock()
            .ok()
            .and_then(|g| g.as_ref().and_then(|st| st.last.clone()));
        match last {
            None => call.ret_nil(),
            Some(info) => {
                call.ret_table_new();
                call.ret_table_set_i64("player_id", i64::from(info.player_id));
                call.ret_table_set_i64("skin_tone", i64::from(info.skin_tone));
                call.ret_table_set_str("mode", info.mode);
                call.ret_table_set_str("source", info.source);
            }
        }
        true
    })
}

unsafe extern "C" fn lua_shirtless_is_active(ctx: *mut OreLuaCallCtx, _user: *mut c_void) -> u8 {
    with_lua_call(ctx, |_host, call| {
        call.ret_bool(is_shirtless_active());
        true
    })
}

unsafe extern "C" fn lua_shirtless_reload(ctx: *mut OreLuaCallCtx, _user: *mut c_void) -> u8 {
    with_lua_call(ctx, |host, call| {
        let fresh = host.config_v1().map(reload_config);
        if let Ok(mut guard) = state_slot().lock()
            && let Some(st) = guard.as_mut()
        {
            let _ = st.ini_cache.drain_values();
            if let Some(cfg) = fresh {
                st.settings.default_mode = cfg.shirtless_mode;
                st.settings.neymar_native = cfg.shirtless_neymar_native;
                st.settings.konami_shorts = cfg.shirtless_konami_shorts;
            }
        }
        call.ret_bool(true);
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{clear_host, init_globals};
    use crate::patterns::ResolvedAddresses;
    use ore_plugin_abi::test_support::{MockHost, MockLuaValue};
    use std::collections::HashSet;

    #[test]
    fn parse_body_ini_handles_quotes_comments_and_case() {
        let txt = r#"
[other]
mode = undershirt

[Shirtless]
; player preset
mode = "undershirt" # comment after quoted value
skin_tone = 5
konami_shorts = yes
neymar_native = false
"#;
        let parsed = parse_body_ini_text(txt);
        assert!(parsed.present);
        assert_eq!(parsed.mode, Some(ShirtlessMode::Undershirt));
        assert_eq!(parsed.skin_tone, Some(5));
        assert_eq!(parsed.konami_shorts, Some(true));
        assert_eq!(parsed.neymar_native, Some(false));

        let invalid = parse_body_ini_text("[shirtless]\nskin_tone = 9\nmode = invalid\n");
        assert_eq!(invalid.skin_tone, None);
        assert_eq!(invalid.mode, None);
    }

    #[test]
    fn crilayla_decompresses_literal_stream_and_rejects_oversized() {
        // Compress 3 bytes: [0x11, 0x22, 0x33] -> backward literals written at out[256..259]:
        // flag 0 + 0x33 (0, 0,0,1,1,0,0,1,1) -> flag 0 + 0x22 -> flag 0 + 0x11.
        let mut raw = Vec::new();
        raw.extend_from_slice(b"CRILAYLA");
        raw.extend_from_slice(&3u32.to_le_bytes()); // uncompressed_size = 3
        let mut bits = Vec::<u8>::new();
        for b in [0x33u8, 0x22u8, 0x11u8] {
            bits.push(0);
            for k in (0..8).rev() {
                bits.push((b >> k) & 1);
            }
        }
        while !bits.len().is_multiple_of(8) {
            bits.push(0);
        }
        let mut packed = Vec::new();
        for chunk in bits.chunks(8) {
            let mut v = 0u8;
            for &bit in chunk {
                v = (v << 1) | bit;
            }
            packed.push(v);
        }
        packed.reverse();
        raw.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        raw.extend_from_slice(&packed);
        raw.extend((0u16..256).map(|x| x as u8));

        let out = decompress_crilayla(&raw, 4096).expect("decompress");
        assert_eq!(out.len(), 259);
        assert_eq!(&out[..4], &[0, 1, 2, 3]);
        assert_eq!(&out[256..259], &[0x11, 0x22, 0x33]);

        assert!(decompress_crilayla(&raw, 100).is_none());
        assert!(decompress_crilayla(b"NOTCRILAYLA", 4096).is_none());
    }

    #[test]
    fn drop_in_asset_resolution_prefers_face_real_then_global_then_vanilla() {
        let mut present: HashSet<String> = [
            "/Assets/pes16/model/character/face/real/7511/naked_body.fmdl",
            "/Assets/pes16/model/character/face/real/7511/sourceimages/naked_bsm.ftex",
            "/Assets/pes16/model/character/parts/naked/scenes/shirtless_body.fmdl",
            "/Assets/pes16/model/character/parts/naked/sourceimages/naked_3_bsm.ftex",
            "/Assets/pes16/model/character/parts/naked/scenes/naked_han3_l.fmdl",
            "/Assets/pes16/model/character/parts/shirtless/shorts/pants.fmdl",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();

        // Player with custom naked_body + naked_bsm keeps player assets and skips konami_shorts even if enabled.
        let p_plan = resolve_shirtless_assets_with(7511, ShirtlessMode::Naked, 3, true, |p| {
            present.contains(p)
        });
        assert_eq!(
            p_plan.model_path.as_deref(),
            Some("/Assets/pes16/model/character/face/real/7511/naked_body.fmdl")
        );
        assert_eq!(
            p_plan.tex_path.as_deref(),
            Some("/Assets/pes16/model/character/face/real/7511/sourceimages/naked_bsm.ftex")
        );
        assert_eq!(
            p_plan.hand_l_path.as_deref(),
            Some("/Assets/pes16/model/character/parts/naked/scenes/naked_han3_l.fmdl")
        );
        assert_eq!(p_plan.hand_r_path, None);
        assert!(!p_plan.use_konami_shorts);
        assert_eq!(p_plan.source, "player");

        // Player without custom folder falls back cleanly to global skin-toned paths.
        let g_plan = resolve_shirtless_assets_with(99999, ShirtlessMode::Naked, 3, true, |p| {
            present.contains(p)
        });
        assert_eq!(g_plan.model_path.as_deref(), Some(PATH_SHIRTLESS_BODY));
        assert!(g_plan.use_konami_shorts);
        assert_eq!(g_plan.source, "global");

        // Missing LiveCPK assets cleanly yield vanilla None fallbacks.
        present.clear();
        let v_plan = resolve_shirtless_assets_with(99999, ShirtlessMode::Naked, 3, true, |p| {
            present.contains(p)
        });
        assert_eq!(v_plan.model_path, None);
        assert_eq!(v_plan.tex_path, None);
        assert!(!v_plan.use_konami_shorts);
        assert_eq!(v_plan.source, "vanilla");
    }

    #[test]
    fn lua_api_and_livecpk_body_ini_controls_work_through_mock_host() {
        let _guard = crate::game::TEST_HOST_LOCK.lock().expect("test lock");
        let mut mock = MockHost::new(r"C:\PES2021");
        let base = 0x1000u64;
        mock.add_region(base, &[0u8; 256]);
        mock.write_u64(base, 0xAAAA_0001);
        mock.write_u64(base + 0x08, 0xAAAA_0002);
        mock.write_u64(base + 0x10, 0xAAAA_0003);
        mock.write_u64(base + 0x18, 0xAAAA_0004);

        let ini_path = std::env::temp_dir().join("body_hook_test_7511_body.ini");
        std::fs::write(
            &ini_path,
            "[shirtless]\nmode = undershirt\nskin_tone = 4\nkonami_shorts = 0\n",
        )
        .expect("write temp body.ini");
        mock.set_livecpk(
            r"Asset\model\character\face\real\7511\body.ini",
            &ini_path.to_string_lossy(),
        );

        let host = mock.host_ref();
        init_globals(host.as_raw(), ResolvedAddresses::default(), false);
        let cfg = PluginConfig::default();
        let addrs = ShirtlessAddresses {
            model_slot_11: base,
            tex_slot_11: base + 0x08,
            naked_hand_l_slot: base + 0x10,
            naked_hand_r_slot: base + 0x18,
            ..ShirtlessAddresses::default()
        };
        init_shirtless(host, &cfg, Some(addrs));
        let handles = register_lua_api(host);
        assert_eq!(handles.len(), 5);

        assert_eq!(
            mock.call_lua_fn("body_hook.shirtless.is_active", &[]),
            Ok(MockLuaValue::Bool(true))
        );
        assert_eq!(
            mock.call_lua_fn("body_hook.shirtless.get_mode", &[]),
            Ok(MockLuaValue::Str("naked".into()))
        );
        assert_eq!(
            mock.call_lua_fn(
                "body_hook.shirtless.set_mode",
                &[MockLuaValue::Str("undershirt".into())],
            ),
            Ok(MockLuaValue::Bool(true))
        );
        assert_eq!(
            mock.call_lua_fn("body_hook.shirtless.get_mode", &[]),
            Ok(MockLuaValue::Str("undershirt".into()))
        );
        assert_eq!(
            mock.call_lua_fn(
                "body_hook.shirtless.set_mode",
                &[MockLuaValue::Str("default".into())],
            ),
            Ok(MockLuaValue::Bool(true))
        );
        assert_eq!(
            mock.call_lua_fn("body_hook.shirtless.get_mode", &[]),
            Ok(MockLuaValue::Str("naked".into()))
        );
        assert!(
            mock.call_lua_fn(
                "body_hook.shirtless.set_mode",
                &[MockLuaValue::Str("bogus".into())],
            )
            .is_err()
        );
        assert_eq!(
            mock.call_lua_fn("body_hook.shirtless.get_last", &[]),
            Ok(MockLuaValue::Nil)
        );
        assert_eq!(
            mock.call_lua_fn("body_hook.shirtless.reload", &[]),
            Ok(MockLuaValue::Bool(true))
        );

        let body_ini = resolve_player_body_ini(host, 7511);
        assert!(body_ini.present);
        assert_eq!(body_ini.mode, Some(ShirtlessMode::Undershirt));
        assert_eq!(body_ini.skin_tone, Some(4));
        assert_eq!(body_ini.konami_shorts, Some(false));

        let lua_ext = host.lua_v1().expect("lua_v1");
        for h in handles {
            assert!(lua_ext.unregister(h));
        }
        shutdown_shirtless(Some(host));
        clear_host();
        let _ = std::fs::remove_file(&ini_path);
    }
}
