//! Native shirtless goal celebration support for PES2021 & Football Life.
//!
//! Replaces hardcoded RVA Lua/x64 caves with cross-EXE AoB mid-hooks, live in-engine skin-tone
//! capture, drop-in `Asset/model/character/face/real/<id>/` probing, `ore.config.v1` LiveCPK
//! resolution for per-player `body.ini`, and direct `"ore.lua.v1"` script controls
//! (`body_hook.shirtless.*`).

use crate::config::{PluginConfig, ShirtlessMode, parse_bool, reload_config};
use crate::game::{
    BoundedMap, current_addrs, current_host, debug_log, game_file_exists,
    game_load_tex_if_exists, game_release_resource, to_nul_bytes,
};
use crate::patterns::ShirtlessAddresses;
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, Ordering};
use ore_plugin_abi::sdk::{HostRef, LuaCallRef};
use ore_plugin_abi::{ORE_MIDCTX_SKIP_STOLEN, OreLuaCallCtx, OreMidContext};
use std::sync::{Mutex, OnceLock};

const MAX_INI_CACHE_ENTRIES: usize = 512;
const MAX_TEX_CACHE_ENTRIES: usize = 128;
const SHIRTLESS_CASE_MIN: u8 = 0x0E;
const SHIRTLESS_CASE_MAX: u8 = 0x11;
const MAT_ARM_HASH: u32 = 0x5794_8546;
const MAT_TORSO_HASH: u32 = 0xB5BE_0C46;

const PATH_SHIRTLESS_BODY: &str = "/Assets/pes16/model/character/parts/naked/scenes/shirtless_body.fmdl";
const PATH_UNDERSHIRT_BODY: &str = "/Assets/pes16/model/character/parts/undershirt/scenes/undershirt.fmdl";
const PATH_UNDERSHIRT_TEX: &str = "/Assets/pes16/model/character/parts/undershirt/sourceimages/undershirt_bsm.ftex";
const PATH_KONAMI_SHORTS: &str = "/Assets/pes16/model/character/parts/shirtless/shorts/pants.fmdl";
const PATH_KONAMI_SHORTS_PROBE: &str = "/Assets/pes16/model/character/parts/shirtless/shorts/pants_001.fmdl";
const LOWER_PARTS_PREFIX: &str = "/Assets/pes16/model/character/parts/shirtless/lower/";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlayerBodyIni {
    pub present: bool,
    pub mode: Option<ShirtlessMode>,
    pub skin_tone: Option<u8>,
    pub konami_shorts: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastCelebration {
    pub player_id: u32,
    pub skin_tone: u8,
    pub mode: &'static str,
    pub source: &'static str,
    pub konami_shorts: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShirtlessSettings {
    pub enabled: bool,
    pub default_mode: ShirtlessMode,
    pub lua_mode_override: Option<ShirtlessMode>,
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
    lower_override_player: Option<u32>,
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
                konami_shorts: cfg.shirtless_konami_shorts,
            },
            backup: None,
            active_undershirt_branch: false,
            active_tone: None,
            active_torso_bsm_path: None,
            konami_shorts_pending: false,
            lower_override_player: None,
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
    crate::game::INSTALLED_SHIRTLESS.store(addrs.is_some(), Ordering::Release);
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
// Per-player `body.ini` resolution via `ore.config.v1`
// ---------------------------------------------------------------------------

const BODY_INI_SECTION: &str = "shirtless";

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
        .and_then(|cfg| {
            let disk = cfg.resolve_livecpk(&rel)?;
            let mode = cfg
                .read_ini_str(&disk, BODY_INI_SECTION, "mode")
                .and_then(|s| ShirtlessMode::parse(&s));
            let skin_tone = cfg
                .read_ini_str(&disk, BODY_INI_SECTION, "skin_tone")
                .or_else(|| cfg.read_ini_str(&disk, BODY_INI_SECTION, "skin"))
                .and_then(|s| s.trim().parse::<u8>().ok())
                .filter(|&n| (1..=6).contains(&n));
            let konami_shorts = cfg
                .read_ini_str(&disk, BODY_INI_SECTION, "preserve_konami_shorts")
                .or_else(|| cfg.read_ini_str(&disk, BODY_INI_SECTION, "perserve_konami_shorts"))
                .or_else(|| cfg.read_ini_str(&disk, BODY_INI_SECTION, "konami_shorts"))
                .and_then(|s| parse_bool(&s));
            Some(PlayerBodyIni {
                present: true,
                mode,
                skin_tone,
                konami_shorts,
            })
        })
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
    global_konami_shorts: bool,
    player_konami_shorts: Option<bool>,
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
    let mut used_global_model = false;

    let (model_path, tex_path, hand_l_path, hand_r_path, torso_bsm_path, undershirt_branch) = match mode {
        ShirtlessMode::Naked | ShirtlessMode::Random => {
            let model = if has_player_naked_model {
                used_player = true;
                Some(p_naked_model)
            } else if exists(PATH_SHIRTLESS_BODY) {
                used_global = true;
                used_global_model = true;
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
                used_global_model = true;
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
    let want_konami_shorts = match player_konami_shorts {
        Some(explicit) => explicit,
        None => used_global_model && global_konami_shorts,
    };
    let use_konami_shorts = want_konami_shorts && exists(PATH_KONAMI_SHORTS_PROBE);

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

fn is_shirtless_lower_part(part_name: &str) -> bool {
    matches!(
        part_name,
        "pants_in_sub"
            | "pants_out_sub"
            | "pants_out_sub_tight"
            | "pants_out_inner_sub"
            | "socks_long"
            | "socks_middle"
            | "socks_noguard"
            | "socks_short"
            | "thigh_long"
            | "thigh_middle"
            | "thigh_short"
            | "thigh_long_classic"
            | "thigh_middle_classic"
            | "thigh_short_classic"
            | "tights_long"
            | "tights_middle"
            | "tights_short"
    )
}

/// Extracts a numeric player ID from a `/face/real/<id>/` directory path, if present.
pub fn extract_face_real_player_id(face_dir: &str) -> Option<u32> {
    let norm = face_dir.replace('\\', "/").to_ascii_lowercase();
    let idx = norm.find("/face/real/")?;
    let rest = &norm[idx + "/face/real/".len()..];
    let seg = rest.split('/').next()?;
    if seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    seg.parse().ok()
}

/// Returns the isolated lower-body path when a shirtless event's shorts override is active for
/// `face_dir`, closing the window on player mismatch or once the final thigh/tights mesh loads.
pub fn take_lower_override_path(part_name: &str, face_dir: &str) -> Option<String> {
    if !is_shirtless_active() || !is_shirtless_lower_part(part_name) {
        return None;
    }
    if face_dir.to_ascii_lowercase().contains("referee") {
        return None;
    }
    let mut guard = state_slot().lock().ok()?;
    let st = guard.as_mut()?;
    let active_pid = st.lower_override_player?;
    if let Some(other) = extract_face_real_player_id(face_dir)
        && other != active_pid
    {
        st.lower_override_player = None;
        return None;
    }
    if part_name.starts_with("thigh_") || part_name.starts_with("tights_") {
        st.lower_override_player = None;
    }
    Some(format!("{LOWER_PARTS_PREFIX}{part_name}.fmdl"))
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
    if is_shirtless_active() {
        // Keep the real scorer ID in `[rbx + 0x0C]` by skipping `mov dword ptr [rbx+0xC], 0x9DA0`.
        c.flags |= ORE_MIDCTX_SKIP_STOLEN;
    }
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

    let (configured_mode, global_konami_shorts) = {
        let Ok(mut guard) = state_slot().lock() else {
            return;
        };
        let Some(st) = guard.as_mut() else {
            return;
        };
        if !st.settings.enabled {
            return;
        }
        let cfg_mode = body_ini
            .mode
            .unwrap_or_else(|| st.settings.effective_config_mode());
        let concrete = select_concrete_mode(cfg_mode, &mut st.random_flip);
        (concrete, st.settings.konami_shorts)
    };

    let skin_tone = body_ini.skin_tone.unwrap_or(live_skin);
    let plan = resolve_shirtless_assets_with(
        player_id,
        configured_mode,
        skin_tone,
        global_konami_shorts,
        body_ini.konami_shorts,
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
        st.lower_override_player = if plan.use_konami_shorts {
            Some(player_id)
        } else {
            None
        };
        st.last = Some(LastCelebration {
            player_id,
            skin_tone,
            mode: configured_mode.as_str(),
            source: plan.source,
            konami_shorts: plan.use_konami_shorts,
        });
    }

    debug_log(&format!(
        "body_hook: shirtless celebration player={} mode={} skin={} source={} konami_shorts={}",
        player_id,
        configured_mode.as_str(),
        skin_tone,
        plan.source,
        plan.use_konami_shorts
    ));
}

pub fn handle_part_dispatch(c: &mut OreMidContext) {
    let Some(addrs) = current_addrs().and_then(|a| a.shirtless) else {
        return;
    };
    let esi = (c.rsi & 0xFFFF_FFFF) as u32;
    let enter_special = esi == 9
        || (esi == 11
            && is_shirtless_active()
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
    if !is_shirtless_active() {
        return;
    }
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
    if !is_shirtless_active() {
        return;
    }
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
    if !is_shirtless_active() {
        c.rdx = addrs.native_pants_path;
        return;
    }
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
        && game_virtual_exists(PATH_KONAMI_SHORTS_PROBE)
    {
        ptr = custom_ptr;
        debug_log(&format!(
            "body_hook: shirtless shorts override applied (variant={})",
            c.r8 & 0xFFFF_FFFF
        ));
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
        ("body_hook.get_state", lua_body_hook_get_state),
        ("body_hook.set_feature", lua_body_hook_set_feature),
        ("body_hook.reload", lua_body_hook_reload),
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
            "body_hook: registered {} Lua helper(s) under body_hook",
            handles.len()
        ));
    }
    handles
}

fn apply_shirtless_enabled(enabled: bool) {
    let installed = crate::game::INSTALLED_SHIRTLESS.load(Ordering::Acquire);
    let effective = enabled && installed;
    crate::game::ENABLE_SHIRTLESS.store(enabled, Ordering::Release);
    ACTIVE_FLAG.store(effective, Ordering::Release);
    if let Ok(mut guard) = state_slot().lock()
        && let Some(st) = guard.as_mut()
    {
        st.settings.enabled = effective;
        if !effective {
            st.konami_shorts_pending = false;
            st.lower_override_player = None;
            st.active_undershirt_branch = false;
            st.active_tone = None;
            st.active_torso_bsm_path = None;
            if let (Some(h), Some(bk)) = (current_host(), &st.backup) {
                restore_native_slots(h, bk);
            }
        }
    }
}

fn reload_all_settings(host: HostRef<'_>) -> bool {
    let fresh = host.config_v1().map(reload_config);
    if let Some(cfg) = fresh {
        crate::game::apply_runtime_config(&cfg);
        if !crate::game::INSTALLED_FMDL.load(Ordering::Acquire) {
            crate::game::ENABLE_FMDL_LOADER.store(false, Ordering::Release);
        }
        if !crate::game::INSTALLED_BOOTS.load(Ordering::Acquire) {
            crate::game::ENABLE_BOOTS_LOADER.store(false, Ordering::Release);
        }
        if !crate::game::INSTALLED_GLOVE.load(Ordering::Acquire) {
            crate::game::ENABLE_GLOVE_LOADER.store(false, Ordering::Release);
        }
        if !crate::game::INSTALLED_THIGH_BSM.load(Ordering::Acquire) {
            crate::game::ENABLE_THIGH_BSM.store(false, Ordering::Release);
        }
        if !crate::game::INSTALLED_HEAD_BSM.load(Ordering::Acquire) {
            crate::game::ENABLE_HEAD_BSM.store(false, Ordering::Release);
        }
        apply_shirtless_enabled(cfg.shirtless_celebration);
    }
    if let Ok(mut guard) = state_slot().lock()
        && let Some(st) = guard.as_mut()
    {
        let _ = st.ini_cache.drain_values();
        if let Some(cfg) = fresh {
            st.settings.default_mode = cfg.shirtless_mode;
            st.settings.konami_shorts = cfg.shirtless_konami_shorts;
        }
    }
    fresh.is_some()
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
                call.ret_table_set_bool("konami_shorts", info.konami_shorts);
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
        call.ret_bool(reload_all_settings(host));
        true
    })
}

unsafe extern "C" fn lua_body_hook_get_state(ctx: *mut OreLuaCallCtx, _user: *mut c_void) -> u8 {
    with_lua_call(ctx, |_host, call| {
        let (konami_shorts, shirtless_mode) = state_slot()
            .lock()
            .ok()
            .and_then(|g| {
                g.as_ref().map(|st| {
                    (
                        st.settings.konami_shorts,
                        st.settings.effective_config_mode().as_str(),
                    )
                })
            })
            .unwrap_or((false, ShirtlessMode::Naked.as_str()));

        let has_fmdl = crate::game::INSTALLED_FMDL.load(Ordering::Acquire);
        let has_boots = has_fmdl && crate::game::INSTALLED_BOOTS.load(Ordering::Acquire);
        let has_glove = has_fmdl && crate::game::INSTALLED_GLOVE.load(Ordering::Acquire);
        let has_thigh_bsm = crate::game::INSTALLED_THIGH_BSM.load(Ordering::Acquire);
        let has_head_bsm = crate::game::INSTALLED_HEAD_BSM.load(Ordering::Acquire);
        let has_shirtless = crate::game::INSTALLED_SHIRTLESS.load(Ordering::Acquire);

        call.ret_table_new();
        call.ret_table_set_bool(
            "fmdl_loader",
            has_fmdl && crate::game::ENABLE_FMDL_LOADER.load(Ordering::Acquire),
        );
        call.ret_table_set_bool(
            "boots_loader",
            has_boots && crate::game::ENABLE_BOOTS_LOADER.load(Ordering::Acquire),
        );
        call.ret_table_set_bool(
            "glove_loader",
            has_glove && crate::game::ENABLE_GLOVE_LOADER.load(Ordering::Acquire),
        );
        call.ret_table_set_bool(
            "thigh_bsm",
            has_thigh_bsm && crate::game::ENABLE_THIGH_BSM.load(Ordering::Acquire),
        );
        call.ret_table_set_bool(
            "head_bsm",
            has_head_bsm && crate::game::ENABLE_HEAD_BSM.load(Ordering::Acquire),
        );
        call.ret_table_set_bool("shirtless", is_shirtless_active());
        call.ret_table_set_bool("konami_shorts", konami_shorts);
        call.ret_table_set_bool("verbose", crate::game::VERBOSE_LOG.load(Ordering::Acquire));
        call.ret_table_set_str("shirtless_mode", shirtless_mode);
        call.ret_table_set_bool("has_fmdl", has_fmdl);
        call.ret_table_set_bool("has_boots", has_boots);
        call.ret_table_set_bool("has_glove", has_glove);
        call.ret_table_set_bool("has_thigh_bsm", has_thigh_bsm);
        call.ret_table_set_bool("has_head_bsm", has_head_bsm);
        call.ret_table_set_bool("has_shirtless", has_shirtless);
        true
    })
}

unsafe extern "C" fn lua_body_hook_set_feature(ctx: *mut OreLuaCallCtx, _user: *mut c_void) -> u8 {
    with_lua_call(ctx, |_host, call| {
        let Some(name) = call.arg_str(0) else {
            call.set_error("body_hook.set_feature expects (string, boolean)");
            return false;
        };
        let Some(enabled) = call.arg_bool(1) else {
            call.set_error("body_hook.set_feature expects (string, boolean)");
            return false;
        };
        let norm = name.trim().to_ascii_lowercase();
        let applied = match norm.as_str() {
            "fmdl_loader" => {
                let installed = crate::game::INSTALLED_FMDL.load(Ordering::Acquire);
                crate::game::ENABLE_FMDL_LOADER.store(enabled && installed, Ordering::Release);
                installed
            }
            "boots_loader" => {
                let installed = crate::game::INSTALLED_FMDL.load(Ordering::Acquire)
                    && crate::game::INSTALLED_BOOTS.load(Ordering::Acquire);
                crate::game::ENABLE_BOOTS_LOADER.store(enabled && installed, Ordering::Release);
                installed
            }
            "glove_loader" => {
                let installed = crate::game::INSTALLED_FMDL.load(Ordering::Acquire)
                    && crate::game::INSTALLED_GLOVE.load(Ordering::Acquire);
                crate::game::ENABLE_GLOVE_LOADER.store(enabled && installed, Ordering::Release);
                installed
            }
            "thigh_bsm" => {
                let installed = crate::game::INSTALLED_THIGH_BSM.load(Ordering::Acquire);
                crate::game::ENABLE_THIGH_BSM.store(enabled && installed, Ordering::Release);
                installed
            }
            "head_bsm" => {
                let installed = crate::game::INSTALLED_HEAD_BSM.load(Ordering::Acquire);
                crate::game::ENABLE_HEAD_BSM.store(enabled && installed, Ordering::Release);
                installed
            }
            "shirtless" => {
                let installed = crate::game::INSTALLED_SHIRTLESS.load(Ordering::Acquire);
                apply_shirtless_enabled(enabled);
                installed
            }
            "konami_shorts" => {
                let installed = crate::game::INSTALLED_SHIRTLESS.load(Ordering::Acquire);
                if let Ok(mut guard) = state_slot().lock()
                    && let Some(st) = guard.as_mut()
                {
                    st.settings.konami_shorts = enabled && installed;
                }
                installed
            }
            "verbose" => {
                crate::game::VERBOSE_LOG.store(enabled, Ordering::Release);
                true
            }
            _ => {
                call.set_error("unknown body_hook feature key");
                return false;
            }
        };
        call.ret_bool(applied);
        true
    })
}

unsafe extern "C" fn lua_body_hook_reload(ctx: *mut OreLuaCallCtx, _user: *mut c_void) -> u8 {
    with_lua_call(ctx, |host, call| {
        call.ret_bool(reload_all_settings(host));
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
    fn drop_in_asset_resolution_prefers_face_real_then_global_then_vanilla() {
        let mut present: HashSet<String> = [
            "/Assets/pes16/model/character/face/real/7511/naked_body.fmdl",
            "/Assets/pes16/model/character/face/real/7511/sourceimages/naked_bsm.ftex",
            "/Assets/pes16/model/character/parts/naked/scenes/shirtless_body.fmdl",
            "/Assets/pes16/model/character/parts/naked/sourceimages/naked_3_bsm.ftex",
            "/Assets/pes16/model/character/parts/naked/scenes/naked_han3_l.fmdl",
            "/Assets/pes16/model/character/parts/undershirt/scenes/undershirt.fmdl",
            "/Assets/pes16/model/character/parts/undershirt/sourceimages/undershirt_bsm.ftex",
            "/Assets/pes16/model/character/parts/shirtless/shorts/pants_001.fmdl",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();

        // Player with custom naked_body.fmdl + player_konami_shorts = None keeps match shorts.
        let p_plan = resolve_shirtless_assets_with(7511, ShirtlessMode::Naked, 3, true, None, |p| {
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

        // Case 2: custom player model + preserve_konami_shorts = 1 in body.ini uses isolated shorts.
        let p_forced = resolve_shirtless_assets_with(7511, ShirtlessMode::Naked, 3, true, Some(true), |p| {
            present.contains(p)
        });
        assert!(p_forced.use_konami_shorts);

        // Case 1a: global naked model + player_konami_shorts = None uses isolated shorts.
        let g_naked = resolve_shirtless_assets_with(99999, ShirtlessMode::Naked, 3, true, None, |p| {
            present.contains(p)
        });
        assert_eq!(g_naked.model_path.as_deref(), Some(PATH_SHIRTLESS_BODY));
        assert!(g_naked.use_konami_shorts);
        assert_eq!(g_naked.source, "global");

        // Case 1b: global undershirt model + player_konami_shorts = None uses isolated shorts.
        let g_under = resolve_shirtless_assets_with(99999, ShirtlessMode::Undershirt, 3, true, None, |p| {
            present.contains(p)
        });
        assert_eq!(g_under.model_path.as_deref(), Some(PATH_UNDERSHIRT_BODY));
        assert!(g_under.use_konami_shorts);
        assert_eq!(g_under.source, "global");

        // Case 1c: player with custom torso texture ONLY still loads global shirtless_body.fmdl -> isolated shorts.
        present.insert("/Assets/pes16/model/character/face/real/88888/sourceimages/naked_bsm.ftex".into());
        let tex_only = resolve_shirtless_assets_with(88888, ShirtlessMode::Naked, 3, true, None, |p| {
            present.contains(p)
        });
        assert_eq!(tex_only.model_path.as_deref(), Some(PATH_SHIRTLESS_BODY));
        assert!(tex_only.use_konami_shorts);
        assert_eq!(tex_only.source, "player");

        // Explicit preserve_konami_shorts = 0 opts out even on global model.
        let opt_out = resolve_shirtless_assets_with(99999, ShirtlessMode::Naked, 3, true, Some(false), |p| {
            present.contains(p)
        });
        assert!(!opt_out.use_konami_shorts);

        // Missing pants_001.fmdl never enables isolated shorts.
        present.remove(PATH_KONAMI_SHORTS_PROBE);
        let no_shorts_pack = resolve_shirtless_assets_with(99999, ShirtlessMode::Naked, 3, true, None, |p| {
            present.contains(p)
        });
        assert!(!no_shorts_pack.use_konami_shorts);

        // Missing LiveCPK assets cleanly yield vanilla None fallbacks.
        present.clear();
        let v_plan = resolve_shirtless_assets_with(99999, ShirtlessMode::Naked, 3, true, None, |p| {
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

        let disk_ini = r"C:\LiveCPK\Asset\model\character\face\real\7511\body.ini";
        mock.set_livecpk(
            r"Asset\model\character\face\real\7511\body.ini",
            disk_ini,
        );
        mock.set_ini(disk_ini, "shirtless", "mode", "undershirt");
        mock.set_ini(disk_ini, "shirtless", "skin_tone", "4");
        mock.set_ini(disk_ini, "shirtless", "preserve_konami_shorts", "1");

        let disk_alias = r"C:\LiveCPK\Asset\model\character\face\real\12345\body.ini";
        mock.set_livecpk(
            r"Asset\model\character\face\real\12345\body.ini",
            disk_alias,
        );
        mock.set_ini(disk_alias, "shirtless", "skin", "5");
        mock.set_ini(disk_alias, "shirtless", "perserve_konami_shorts", "0");

        let disk_invalid = r"C:\LiveCPK\Asset\model\character\face\real\99999\body.ini";
        mock.set_livecpk(
            r"Asset\model\character\face\real\99999\body.ini",
            disk_invalid,
        );
        mock.set_ini(disk_invalid, "shirtless", "skin_tone", "9");
        mock.set_ini(disk_invalid, "shirtless", "mode", "bogus");

        let host = mock.host_ref();
        init_globals(host.as_raw(), ResolvedAddresses::default(), false);
        let cfg = PluginConfig {
            fmdl_loader: true,
            boots_loader: true,
            glove_loader: false,
            thigh_bsm: true,
            head_bsm: false,
            shirtless_celebration: true,
            shirtless_konami_shorts: true,
            ..PluginConfig::default()
        };
        crate::game::apply_runtime_config(&cfg);
        crate::game::INSTALLED_FMDL.store(true, Ordering::Release);
        crate::game::INSTALLED_BOOTS.store(true, Ordering::Release);
        crate::game::INSTALLED_GLOVE.store(false, Ordering::Release);
        crate::game::INSTALLED_THIGH_BSM.store(true, Ordering::Release);
        crate::game::INSTALLED_HEAD_BSM.store(false, Ordering::Release);
        let addrs = ShirtlessAddresses {
            model_slot_11: base,
            tex_slot_11: base + 0x08,
            naked_hand_l_slot: base + 0x10,
            naked_hand_r_slot: base + 0x18,
            ..ShirtlessAddresses::default()
        };
        init_shirtless(host, &cfg, Some(addrs));
        let handles = register_lua_api(host);
        assert_eq!(handles.len(), 8);

        // Verify `body_hook.get_state()`, `body_hook.set_feature(...)`, and `body_hook.reload()`.
        let state_res = mock.call_lua_fn("body_hook.get_state", &[]).expect("get_state");
        let MockLuaValue::Table(tbl) = state_res else {
            panic!("expected table from body_hook.get_state");
        };
        let field = |key: &str| tbl.iter().find(|(k, _)| k == key).map(|(_, v)| v);
        assert_eq!(field("fmdl_loader"), Some(&MockLuaValue::Bool(true)));
        assert_eq!(field("boots_loader"), Some(&MockLuaValue::Bool(true)));
        assert_eq!(field("glove_loader"), Some(&MockLuaValue::Bool(false)));
        assert_eq!(field("thigh_bsm"), Some(&MockLuaValue::Bool(true)));
        assert_eq!(field("head_bsm"), Some(&MockLuaValue::Bool(false)));
        assert_eq!(field("shirtless"), Some(&MockLuaValue::Bool(true)));
        assert_eq!(field("konami_shorts"), Some(&MockLuaValue::Bool(true)));
        assert_eq!(field("has_fmdl"), Some(&MockLuaValue::Bool(true)));
        assert_eq!(field("has_glove"), Some(&MockLuaValue::Bool(false)));
        assert_eq!(field("has_head_bsm"), Some(&MockLuaValue::Bool(false)));
        assert_eq!(field("has_shirtless"), Some(&MockLuaValue::Bool(true)));
        assert_eq!(
            field("shirtless_mode"),
            Some(&MockLuaValue::Str("naked".into()))
        );

        assert_eq!(
            mock.call_lua_fn(
                "body_hook.set_feature",
                &[MockLuaValue::Str("fmdl_loader".into()), MockLuaValue::Bool(false)],
            ),
            Ok(MockLuaValue::Bool(true))
        );
        assert!(!crate::game::ENABLE_FMDL_LOADER.load(Ordering::Acquire));
        assert_eq!(
            mock.call_lua_fn(
                "body_hook.set_feature",
                &[MockLuaValue::Str("fmdl_loader".into()), MockLuaValue::Bool(true)],
            ),
            Ok(MockLuaValue::Bool(true))
        );
        assert!(crate::game::ENABLE_FMDL_LOADER.load(Ordering::Acquire));

        // Feature whose hook was not installed at boot returns `false` and stays off.
        assert_eq!(
            mock.call_lua_fn(
                "body_hook.set_feature",
                &[MockLuaValue::Str("glove_loader".into()), MockLuaValue::Bool(true)],
            ),
            Ok(MockLuaValue::Bool(false))
        );
        assert!(!crate::game::ENABLE_GLOVE_LOADER.load(Ordering::Acquire));
        assert!(
            mock.call_lua_fn(
                "body_hook.set_feature",
                &[MockLuaValue::Str("unknown_flag".into()), MockLuaValue::Bool(true)],
            )
            .is_err()
        );
        assert_eq!(
            mock.call_lua_fn("body_hook.reload", &[]),
            Ok(MockLuaValue::Bool(true))
        );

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
        assert_eq!(body_ini.konami_shorts, Some(true));

        let alias_ini = resolve_player_body_ini(host, 12345);
        assert!(alias_ini.present);
        assert_eq!(alias_ini.skin_tone, Some(5));
        assert_eq!(alias_ini.konami_shorts, Some(false));

        // Verify lower-body override window tracks scorer ID and closes on thigh/mismatch.
        assert_eq!(
            extract_face_real_player_id("/Assets/pes16/model/character/face/real/60241/"),
            Some(60241)
        );
        assert_eq!(
            extract_face_real_player_id("/Assets/pes16/model/character/face/real/referee010/"),
            None
        );
        if let Ok(mut guard) = state_slot().lock()
            && let Some(st) = guard.as_mut()
        {
            st.lower_override_player = Some(60241);
        }
        assert_eq!(
            take_lower_override_path("arm", "/Assets/pes16/model/character/face/real/60241/"),
            None
        );
        assert_eq!(
            take_lower_override_path(
                "pants_out_sub",
                "/Assets/pes16/model/character/face/real/referee010/"
            ),
            None
        );
        assert_eq!(
            take_lower_override_path(
                "pants_out_sub",
                "/Assets/pes16/model/character/face/real/60241/"
            )
            .as_deref(),
            Some("/Assets/pes16/model/character/parts/shirtless/lower/pants_out_sub.fmdl")
        );
        // Base-face player (empty face_dir) still matches while active.
        assert_eq!(
            take_lower_override_path("socks_short", "").as_deref(),
            Some("/Assets/pes16/model/character/parts/shirtless/lower/socks_short.fmdl")
        );
        // Thigh closes the window cleanly.
        assert_eq!(
            take_lower_override_path(
                "thigh_short",
                "/Assets/pes16/model/character/face/real/60241/"
            )
            .as_deref(),
            Some("/Assets/pes16/model/character/parts/shirtless/lower/thigh_short.fmdl")
        );
        assert_eq!(
            take_lower_override_path(
                "pants_in_sub",
                "/Assets/pes16/model/character/face/real/60241/"
            ),
            None
        );
        // Mismatched player ID also closes the window cleanly.
        if let Ok(mut guard) = state_slot().lock()
            && let Some(st) = guard.as_mut()
        {
            st.lower_override_player = Some(60241);
        }
        assert_eq!(
            take_lower_override_path(
                "pants_in_sub",
                "/Assets/pes16/model/character/face/real/7511/"
            ),
            None
        );
        assert_eq!(take_lower_override_path("pants_in_sub", ""), None);

        let invalid_ini = resolve_player_body_ini(host, 99999);
        assert!(invalid_ini.present);
        assert_eq!(invalid_ini.mode, None);
        assert_eq!(invalid_ini.skin_tone, None);

        let absent_ini = resolve_player_body_ini(host, 1);
        assert!(!absent_ini.present);

        let lua_ext = host.lua_v1().expect("lua_v1");
        for h in handles {
            assert!(lua_ext.unregister(h));
        }
        shutdown_shirtless(Some(host));
        clear_host();
    }
}
