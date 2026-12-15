//! Game state, thread-local context, bounded caches, path rewriters, and PES2021 FFI wrappers.

use crate::patterns::ResolvedAddresses;
use core::cell::RefCell;
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use ore_plugin_abi::OreHostApi;
use ore_plugin_abi::sdk::{GlobalHost, HostRef};
use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::sync::{Mutex, OnceLock};

const MAX_CACHE_ENTRIES: usize = 512;
const DEBUG_MASK_BODY_HOOK: i64 = 1 << 13; // debug = 8192

// ---------------------------------------------------------------------------
// Global host & resolved address tables (populated before hooks arm)
// ---------------------------------------------------------------------------

static HOST: GlobalHost = GlobalHost::new();
static ADDRS: OnceLock<Mutex<ResolvedAddresses>> = OnceLock::new();

#[cfg(test)]
pub(crate) static TEST_HOST_LOCK: Mutex<()> = Mutex::new(());

pub static EDIT_MODE: AtomicBool = AtomicBool::new(false);
pub static EDIT_TEAM_ID: AtomicI32 = AtomicI32::new(-1);
pub static VERBOSE_LOG: AtomicBool = AtomicBool::new(false);

// Live runtime feature gates (toggled via Lua overlay or `body_hook.reload()`).
pub static ENABLE_FMDL_LOADER: AtomicBool = AtomicBool::new(true);
pub static ENABLE_BOOTS_LOADER: AtomicBool = AtomicBool::new(true);
pub static ENABLE_GLOVE_LOADER: AtomicBool = AtomicBool::new(true);
pub static ENABLE_THIGH_BSM: AtomicBool = AtomicBool::new(true);
pub static ENABLE_HEAD_BSM: AtomicBool = AtomicBool::new(true);
pub static ENABLE_SHIRTLESS: AtomicBool = AtomicBool::new(true);

// Boot-time hook availability flags (requires restart if `false`).
pub static INSTALLED_FMDL: AtomicBool = AtomicBool::new(false);
pub static INSTALLED_BOOTS: AtomicBool = AtomicBool::new(false);
pub static INSTALLED_GLOVE: AtomicBool = AtomicBool::new(false);
pub static INSTALLED_THIGH_BSM: AtomicBool = AtomicBool::new(false);
pub static INSTALLED_HEAD_BSM: AtomicBool = AtomicBool::new(false);
pub static INSTALLED_SHIRTLESS: AtomicBool = AtomicBool::new(false);

// Original trampolines populated by `HostRef::hook_install_into`
pub static ORIG_HASH_CSTR1: AtomicU64 = AtomicU64::new(0);
pub static ORIG_HASH_CSTR2: AtomicU64 = AtomicU64::new(0);
pub static ORIG_SAVE_EDIT_TEAM_ID: AtomicU64 = AtomicU64::new(0);
pub static ORIG_FILL_PLAYER_FILE_PATH: AtomicU64 = AtomicU64::new(0);
pub static ORIG_THIGH_BUILD: AtomicU64 = AtomicU64::new(0);
pub static ORIG_BODY_BUILD: AtomicU64 = AtomicU64::new(0);
pub static ORIG_BODY_RENDER: AtomicU64 = AtomicU64::new(0);

// Displacement constant used inside `cb_fmdl_part2`
pub static PART2_DISP: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyEntry {
    pub face_dir: String,
    pub team_id: i32,
}

#[derive(Debug)]
struct ThreadState {
    face_dir: String,
    hand_face_dir: String,
    boots_dir_cstr: Vec<u8>,
    player_id: i32,
    active_body: Option<BodyEntry>,
    in_hash_hook: bool,
}

impl Default for ThreadState {
    fn default() -> Self {
        Self {
            face_dir: String::new(),
            hand_face_dir: String::new(),
            boots_dir_cstr: Vec::new(),
            player_id: -1,
            active_body: None,
            in_hash_hook: false,
        }
    }
}

thread_local! {
    static TLS: RefCell<ThreadState> = RefCell::new(ThreadState::default());
}

/// FIFO-bounded key/value cache capping memory growth across long play sessions.
#[derive(Debug)]
pub struct BoundedMap<K, V> {
    cap: usize,
    map: HashMap<K, V>,
    order: VecDeque<K>,
}

impl<K: Eq + Hash + Clone, V> BoundedMap<K, V> {
    /// Creates a bounded map retaining at most `cap` entries.
    pub fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            map: HashMap::with_capacity(cap.min(256)),
            order: VecDeque::with_capacity(cap.min(256)),
        }
    }

    /// Returns a cloned value by key if present.
    pub fn get(&self, key: &K) -> Option<&V> {
        self.map.get(key)
    }

    /// Inserts or updates `(key, value)` as most-recently-used. Returns replaced or evicted value.
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        if let Some(existing) = self.map.get_mut(&key) {
            if let Some(pos) = self.order.iter().position(|k| k == &key) {
                self.order.remove(pos);
            }
            self.order.push_back(key);
            let old = core::mem::replace(existing, value);
            return Some(old);
        }

        let evicted = if self.map.len() >= self.cap {
            self.order
                .pop_front()
                .and_then(|oldest| self.map.remove(&oldest))
        } else {
            None
        };

        self.order.push_back(key.clone());
        self.map.insert(key, value);
        evicted
    }

    /// Drains all values so callers can release handles safely outside locks.
    pub fn drain_values(&mut self) -> Vec<V> {
        self.order.clear();
        self.map.drain().map(|(_, v)| v).collect()
    }

    /// Returns current number of stored items.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.map.len()
    }
}

static THIGH_CACHE: Mutex<Option<BoundedMap<u64, String>>> = Mutex::new(None);
static BODY_CACHE: Mutex<Option<BoundedMap<u64, BodyEntry>>> = Mutex::new(None);
static EYE_BSM_CACHE: Mutex<Option<BoundedMap<String, u64>>> = Mutex::new(None);

/// Stores the host API pointer and resolved addresses prior to arming hooks.
pub fn init_globals(host_ptr: *const OreHostApi, resolved: ResolvedAddresses, verbose: bool) {
    // SAFETY: Caller verified `host_ptr` via `HostRef::from_raw` prior to init and keeps it live
    // until `ore_plugin_shutdown` clears `HOST`.
    let _ = unsafe { HOST.store(host_ptr) };

    let addr_store = ADDRS.get_or_init(|| Mutex::new(resolved));
    if let Ok(mut guard) = addr_store.lock() {
        *guard = resolved;
    }

    EDIT_MODE.store(false, Ordering::Release);
    EDIT_TEAM_ID.store(-1, Ordering::Release);
    VERBOSE_LOG.store(verbose, Ordering::Release);

    if let Some(fmdl) = resolved.fmdl {
        PART2_DISP.store(fmdl.part2_disp, Ordering::Release);
    }
}

/// Returns the active [`HostRef`] if initialized and valid.
pub fn current_host() -> Option<HostRef<'static>> {
    HOST.get()
}

/// Clears the global [`HostRef`] handle during shutdown.
pub fn clear_host() {
    let _ = HOST.clear();
}

/// Applies live-toggleable feature gates and verbose logging from [`crate::config::PluginConfig`].
pub fn apply_runtime_config(cfg: &crate::config::PluginConfig) {
    ENABLE_FMDL_LOADER.store(cfg.fmdl_loader, Ordering::Release);
    ENABLE_BOOTS_LOADER.store(cfg.boots_loader, Ordering::Release);
    ENABLE_GLOVE_LOADER.store(cfg.glove_loader, Ordering::Release);
    ENABLE_THIGH_BSM.store(cfg.thigh_bsm, Ordering::Release);
    ENABLE_HEAD_BSM.store(cfg.head_bsm, Ordering::Release);
    ENABLE_SHIRTLESS.store(cfg.shirtless_celebration, Ordering::Release);
    VERBOSE_LOG.store(cfg.verbose, Ordering::Release);
}

/// Records which feature hook groups were installed at plugin initialization.
pub fn set_installed_flags(resolved: &ResolvedAddresses) {
    INSTALLED_FMDL.store(resolved.fmdl.is_some(), Ordering::Release);
    INSTALLED_BOOTS.store(
        resolved.fmdl.and_then(|f| f.boots).is_some(),
        Ordering::Release,
    );
    INSTALLED_GLOVE.store(
        resolved.fmdl.and_then(|f| f.glove).is_some(),
        Ordering::Release,
    );
    INSTALLED_THIGH_BSM.store(
        resolved.bsm.and_then(|b| b.thigh_bsm_hk).is_some(),
        Ordering::Release,
    );
    INSTALLED_HEAD_BSM.store(
        resolved.bsm.and_then(|b| b.head_bsm_hk).is_some(),
        Ordering::Release,
    );
    INSTALLED_SHIRTLESS.store(resolved.shirtless.is_some(), Ordering::Release);
}

/// Resets installed-hook availability flags during shutdown or rollback.
pub fn clear_installed_flags() {
    INSTALLED_FMDL.store(false, Ordering::Release);
    INSTALLED_BOOTS.store(false, Ordering::Release);
    INSTALLED_GLOVE.store(false, Ordering::Release);
    INSTALLED_THIGH_BSM.store(false, Ordering::Release);
    INSTALLED_HEAD_BSM.store(false, Ordering::Release);
    INSTALLED_SHIRTLESS.store(false, Ordering::Release);
}

/// Logs path redirection messages when `verbose = 1` or `debug = 8192` is active.
pub fn debug_log(msg: &str) {
    if let Some(host) = current_host() {
        if VERBOSE_LOG.load(Ordering::Acquire) {
            host.log_info(msg);
        } else if host.debug_enabled(DEBUG_MASK_BODY_HOOK) {
            host.log_debug(msg);
        }
    }
}

pub fn current_addrs() -> Option<ResolvedAddresses> {
    ADDRS.get()?.lock().ok().map(|g| *g)
}

/// Clears cached handles (releasing any cached eye BSM textures) during shutdown.
pub fn shutdown_caches() {
    if let Ok(mut g) = THIGH_CACHE.lock()
        && let Some(map) = g.as_mut()
    {
        let _ = map.drain_values();
    }
    if let Ok(mut g) = BODY_CACHE.lock()
        && let Some(map) = g.as_mut()
    {
        let _ = map.drain_values();
    }
    let handles = if let Ok(mut g) = EYE_BSM_CACHE.lock()
        && let Some(map) = g.as_mut()
    {
        map.drain_values()
    } else {
        Vec::new()
    };
    for mut handle in handles {
        game_release_resource(&mut handle);
    }
}

// ---------------------------------------------------------------------------
// Thread-local accessors & RAII guards
// ---------------------------------------------------------------------------

pub fn set_tls_face_dir(dir: String) {
    TLS.with(|cell| {
        if let Ok(mut st) = cell.try_borrow_mut() {
            st.face_dir = dir;
        }
    });
}

pub fn get_tls_face_dir() -> String {
    TLS.with(|cell| {
        cell.try_borrow()
            .map(|st| st.face_dir.clone())
            .unwrap_or_default()
    })
}

pub fn set_tls_hand_face_dir(dir: String) {
    TLS.with(|cell| {
        if let Ok(mut st) = cell.try_borrow_mut() {
            st.hand_face_dir = dir;
        }
    });
}

pub fn get_tls_hand_face_dir() -> String {
    TLS.with(|cell| {
        cell.try_borrow()
            .map(|st| st.hand_face_dir.clone())
            .unwrap_or_default()
    })
}

pub fn set_tls_player_id(id: i32) {
    TLS.with(|cell| {
        if let Ok(mut st) = cell.try_borrow_mut() {
            st.player_id = id;
        }
    });
}

pub fn get_tls_player_id() -> i32 {
    TLS.with(|cell| cell.try_borrow().map(|st| st.player_id).unwrap_or(-1))
}

pub fn get_tls_active_body() -> Option<BodyEntry> {
    TLS.with(|cell| cell.try_borrow().ok().and_then(|st| st.active_body.clone()))
}

pub fn is_in_hash_hook() -> bool {
    TLS.with(|cell| cell.try_borrow().map(|st| st.in_hash_hook).unwrap_or(false))
}

pub struct HashHookGuard {
    prev: bool,
}

impl HashHookGuard {
    pub fn enter() -> Self {
        let prev = TLS.with(|cell| {
            if let Ok(mut st) = cell.try_borrow_mut() {
                let p = st.in_hash_hook;
                st.in_hash_hook = true;
                p
            } else {
                true
            }
        });
        Self { prev }
    }
}

impl Drop for HashHookGuard {
    fn drop(&mut self) {
        TLS.with(|cell| {
            if let Ok(mut st) = cell.try_borrow_mut() {
                st.in_hash_hook = self.prev;
            }
        });
    }
}

pub fn set_tls_active_body(entry: Option<BodyEntry>) {
    TLS.with(|cell| {
        if let Ok(mut st) = cell.try_borrow_mut() {
            st.active_body = entry;
        }
    });
}

pub fn store_tls_boots_cstr(path: &str) -> u64 {
    TLS.with(|cell| {
        if let Ok(mut st) = cell.try_borrow_mut() {
            st.boots_dir_cstr.clear();
            st.boots_dir_cstr.extend_from_slice(path.as_bytes());
            st.boots_dir_cstr.push(0);
            st.boots_dir_cstr.as_ptr() as u64
        } else {
            0
        }
    })
}

// ---------------------------------------------------------------------------
// Body-part StringId hash lookup tables (`FUN_180004730` + `FUN_180045d50`)
// ---------------------------------------------------------------------------

pub const PART_HASH_MAP: &[(u64, &str)] = &[
    (0x0000_c3aa_1ea0_bf53, "arm"),
    (0x0000_001a_962a_5a10, "arm_cap"),
    (0x0000_e257_a221_bc51, "arm_glove"),
    (0x0000_f522_d97f_4720, "arm_glove_cap"),
    (0x0000_d4d4_77e6_e22c, "glove_pl_long_l"),
    (0x0000_f078_b635_3063, "glove_pl_long_r"),
    (0x0000_dc40_23f6_73aa, "glove_pl_short_l"),
    (0x0000_34c8_7c78_2266, "glove_pl_short_r"),
    (0x0000_8073_beb9_a1dd, "inner"),
    (0x0000_934b_e3a8_f073, "inner_cap"),
    (0x0000_7466_4117_044c, "inner_glove_cap"),
    (0x0000_8f7d_825e_c93e, "spats"),
    (0x0000_ea31_2049_dc00, "tights_long"),
    (0x0000_7943_3006_86a9, "tights_middle"),
    (0x0000_dbb7_61f5_9d2b, "tights_short"),
    (0x0000_3627_61b8_1fce, "taping"),
    (0x0000_dcd5_bb1b_0fc0, "hand_l"),
    (0x0000_d555_4f09_ecd5, "hand_r"),
    (0x0000_ec56_9109_7bd5, "wristtaping_l"),
    (0x0000_caad_1b43_6900, "wristtaping_r"),
    (0x0000_29ef_f266_bf0a, "socks_long"),
    (0x0000_89d5_e0ef_2e0f, "socks_middle"),
    (0x0000_7565_1658_94d6, "socks_noguard"),
    (0x0000_b6d5_bf47_440b, "socks_short"),
    (0x0000_236e_eb4c_f878, "highneck"),
    (0x0000_f51d_9424_57c3, "pants_in_sub"),
    (0x0000_4254_cfba_25a7, "pants_out_sub"),
    (0x0000_4b95_cb0b_15dc, "pants_out_sub_tight"),
    (0x0000_172c_5f32_0ca3, "pants_out_inner_sub"),
    (0x0000_9d26_6d63_06e4, "thigh_long"),
    (0x0000_e9cf_26de_04ec, "thigh_short"),
    (0x0000_b998_1df3_685d, "thigh_middle"),
];

pub const NAKED_HAND_MAP: &[(u64, &str)] = &[
    (0x0330_ee0b_21b5_adee, "naked_hand_l"),
    (0x0330_c7a1_564a_a885, "naked_hand_r"),
];

pub fn lookup_part_name(hash: u64) -> Option<&'static str> {
    PART_HASH_MAP
        .iter()
        .find_map(|&(k, v)| (k == hash).then_some(v))
}

pub fn lookup_naked_hand_name(hash: u64) -> Option<&'static str> {
    NAKED_HAND_MAP
        .iter()
        .find_map(|&(k, v)| (k == hash).then_some(v))
}

// ---------------------------------------------------------------------------
// Pure path-rewriting and token helpers
// ---------------------------------------------------------------------------

/// Trims trailing 8 bytes (`"face.fpk"`) from a face path (`FUN_18003cba0`).
pub fn strip_face_fpk_suffix(path: &str) -> Option<String> {
    if path.len() < 8 {
        return None;
    }
    let cut = path.len() - 8;
    path.is_char_boundary(cut).then(|| path[..cut].to_string())
}

/// Replaces every `"face.fpk"` occurrence in `path` with `replacement`.
pub fn replace_face_fpk(path: &str, replacement: &str) -> String {
    path.replace("face.fpk", replacement)
}

/// Returns the prefix before the last `"sourceimages/"` segment (`FUN_1800457b0`).
pub fn truncate_at_sourceimages(path: &str) -> Option<&str> {
    path.rfind("sourceimages/").map(|idx| &path[..idx])
}

/// Matches `/Assets/pes16/model/character/uniform/nocloth/.+\.fmdl` and produces `(player_path, team_path)`.
pub fn rewrite_uniform_nocloth(
    path: &str,
    face_dir: &str,
    team_id: i32,
) -> Option<(Option<String>, Option<String>)> {
    const UNIFORM_PREFIX: &str = "/Assets/pes16/model/character/uniform/";
    const NOCLOTH_SUB: &str = "nocloth/";
    const FULL_PREFIX: &str = "/Assets/pes16/model/character/uniform/nocloth/";

    if !path.starts_with(FULL_PREFIX) || !path.ends_with(".fmdl") {
        return None;
    }
    let tail = &path[FULL_PREFIX.len()..];
    if tail.len() <= ".fmdl".len() {
        return None;
    }

    let player_candidate = if !face_dir.is_empty() {
        let rest = &path[UNIFORM_PREFIX.len()..];
        Some(format!("{face_dir}{rest}"))
    } else {
        None
    };

    let team_candidate = if team_id >= 0 {
        Some(format!("{UNIFORM_PREFIX}{NOCLOTH_SUB}{team_id}/{tail}"))
    } else {
        None
    };

    Some((player_candidate, team_candidate))
}

/// Encodes base player ID into a 4-byte token (`0xEE` sentinel byte at top, `IRender_hk3`).
pub fn encode_base_face_id(player_id: u32) -> u32 {
    player_id.wrapping_add(0xEE01_0101)
}

/// Decodes a 4-byte `0xEE` sentinel token back into player ID (`IRender_hk4_fillPath`).
pub fn decode_base_face_token(token: u32) -> Option<i32> {
    if (token >> 24) == 0xEE {
        Some(token.wrapping_add(0x11FE_FEFF) as i32)
    } else {
        None
    }
}

pub fn to_nul_bytes(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() + 1);
    out.extend_from_slice(s.as_bytes());
    out.push(0);
    out
}

// ---------------------------------------------------------------------------
// Safe memory & game struct readers
// ---------------------------------------------------------------------------

pub fn read_cstr(host: HostRef<'_>, ptr: u64, max_len: usize) -> Option<String> {
    if ptr < 0x10000 {
        return None;
    }
    host.read_cstr(ptr, max_len)
}

/// Follows `[base + offset] -> [+0x18] -> [+0x18] -> [+0x10] -> [0]` (`FUN_18003cae0`).
pub fn read_face_path_chain(host: HostRef<'_>, base: u64, offset: u64) -> Option<String> {
    let ptr = host.read_ptr_chain(base, &[offset, 0x18, 0x18, 0x10, 0x0])?;
    read_cstr(host, ptr, 512)
}

/// Follows `[obj + 0x58] -> [0]` (`FUN_1800457b0`).
pub fn read_part3_path(host: HostRef<'_>, obj: u64) -> Option<String> {
    let ptr = host.read_ptr_chain(obj, &[0x58, 0x0])?;
    read_cstr(host, ptr, 512)
}

/// Resolves player's active team ID during match or edit mode (`FUN_180043420` + `FUN_18003c0c0`).
pub fn resolve_player_team_id(player_id: i32) -> i32 {
    let Some(host) = current_host() else {
        return -1;
    };
    let Some(addrs) = current_addrs() else {
        return -1;
    };
    let Some(fmdl) = addrs.fmdl else {
        return -1;
    };

    if let Some(match_mgr_root) = call_get_mgr(fmdl.fn_get_match_mgr)
        && let Some(match_mgr) = host.read_u64(match_mgr_root + 0x50)
        && match_mgr != 0
        && let Some(home_raw) = host.read_u32(match_mgr + 0x35A80)
    {
        // Edit / non-match mode sets high bits to `0xFFFF_C000`.
        if (home_raw & 0xFFFF_C000) == 0xFFFF_C000 {
            return EDIT_TEAM_ID.load(Ordering::Acquire);
        }

        let home_team = (home_raw >> 14) as i32;
        if let Some(db_root) = call_get_mgr(fmdl.fn_get_db_mgr)
            && let Some(db_mgr) = host.read_u64(db_root + 0x48)
            && db_mgr != 0
            && is_player_on_team(host, db_mgr, home_team, player_id)
        {
            return home_team;
        }

        if let Some(away_raw) = host.read_u32(match_mgr + 0x35A84) {
            return (away_raw >> 14) as i32;
        }
    }

    -1
}

fn call_get_mgr(fn_addr: u64) -> Option<u64> {
    if fn_addr == 0 {
        return None;
    }
    // SAFETY: `fn_addr` was resolved from PES2021 `callsite_get_match_mgr` / `callsite_get_db_mgr`
    // and returns a singleton pointer (or 0) taking zero arguments under Win64 ABI.
    let func: unsafe extern "system" fn() -> u64 = unsafe { core::mem::transmute(fn_addr) };
    let val = unsafe { func() };
    (val != 0).then_some(val)
}

fn is_player_on_team(host: HostRef<'_>, db_mgr: u64, team_id: i32, player_id: i32) -> bool {
    if player_id < 0 || team_id < 0 {
        return false;
    }
    let Some(team_count) = host.read_i32(db_mgr + 0x00D0_BCEC) else {
        return false;
    };
    let count = team_count.clamp(0, 4096) as u64;
    let table_base = db_mgr + 0x00AD_F4BC;
    const ENTRY_STRIDE: u64 = 0x690;

    for idx in 0..count {
        let entry = table_base + idx * ENTRY_STRIDE;
        let Some(raw_tid) = host.read_i32(entry) else {
            break;
        };
        let tid = raw_tid / 0x4000;
        if tid == team_id {
            let Some(flags) = host.read_u8(entry + 0x426) else {
                return false;
            };
            let squad_len = (flags & 0x7F) as u64;
            for k in 0..squad_len {
                if host.read_i32(entry + 0x150 + k * 8) == Some(player_id) {
                    return true;
                }
            }
            return false;
        }
    }
    false
}

/// Returns active edit-mode player ID via `Fmdl_getEditPlayer` (`FUN_180045030`).
pub fn get_edit_player_id() -> Option<u32> {
    let host = current_host()?;
    let addrs = current_addrs()?;
    let fmdl = addrs.fmdl?;
    if fmdl.fn_get_edit_player == 0 {
        return None;
    }
    // SAFETY: `fn_get_edit_player` returns a pointer to the active edit player object (or 0).
    let func: unsafe extern "system" fn() -> u64 =
        unsafe { core::mem::transmute(fmdl.fn_get_edit_player) };
    let obj = unsafe { func() };
    if obj == 0 {
        return None;
    }
    host.read_u32(obj + 0xD4)
}

// ---------------------------------------------------------------------------
// Game FFI wrappers (all hashing routed through ORIG_HASH_CSTR2)
// ---------------------------------------------------------------------------

/// Checks whether a virtual CPK/LiveCPK path exists via `fn_make_file_path` + `fn_file_exists`.
pub fn game_file_exists(cstr_nul: &[u8]) -> bool {
    if cstr_nul.len() <= 1 || cstr_nul[0] == 0 {
        return false;
    }
    let Some(addrs) = current_addrs() else {
        return false;
    };
    if addrs.fn_make_file_path == 0 || addrs.fn_file_exists == 0 {
        return false;
    }

    let mut path_desc = [0u64; 2];
    // SAFETY: `fn_make_file_path` initializes `path_desc` from a valid NUL-terminated ASCII C string,
    // and `fn_file_exists` reads `&path_desc` and returns non-zero when the virtual file exists.
    unsafe {
        let make_path: unsafe extern "system" fn(*mut [u64; 2], *const u8, u32) =
            core::mem::transmute(addrs.fn_make_file_path);
        let file_exists: unsafe extern "system" fn(*const [u64; 2]) -> u8 =
            core::mem::transmute(addrs.fn_file_exists);
        make_path(&mut path_desc, cstr_nul.as_ptr(), 0);
        file_exists(&path_desc) != 0
    }
}

/// Computes Fox StringId hash into `out_hash` calling `ORIG_HASH_CSTR2` (bypasses hook).
pub fn game_hash_cstr(out_hash: *mut u64, cstr_nul: &[u8]) -> bool {
    if out_hash.is_null() || cstr_nul.is_empty() || cstr_nul[0] == 0 {
        return false;
    }
    let orig = ORIG_HASH_CSTR2.load(Ordering::Acquire);
    let target = if orig != 0 {
        orig
    } else {
        current_addrs().map_or(0, |a| a.fn_hash_cstr2)
    };
    if target == 0 {
        return false;
    }
    // SAFETY: `target` is the unhooked trampoline of `fn_hash_cstr` (`extern "system"` taking
    // `(out_hash: *mut u64, cstr: *const u8) -> *mut u64`) with valid pointers.
    unsafe {
        let hash_fn: unsafe extern "system" fn(*mut u64, *const u8) -> *mut u64 =
            core::mem::transmute(target);
        hash_fn(out_hash, cstr_nul.as_ptr());
    }
    true
}

/// Probes `cstr_nul` with `game_file_exists`, hashes it, and loads `.fmdl` into `out_res`.
pub fn game_load_fmdl_if_exists(cstr_nul: &[u8], out_res: u64) -> bool {
    if out_res == 0 || !game_file_exists(cstr_nul) {
        return false;
    }
    let Some(addrs) = current_addrs() else {
        return false;
    };
    let Some(fmdl) = addrs.fmdl else {
        return false;
    };
    if fmdl.fn_load_fmdl == 0 {
        return false;
    }

    let mut hash: [u64; 2] = [0; 2];
    if !game_hash_cstr(hash.as_mut_ptr(), cstr_nul) {
        return false;
    }

    // SAFETY: `fmdl.fn_load_fmdl` expects `(out_res: *mut u64, hash_ptr: *const u64) -> *mut u64`
    // as observed at PES2021 `0x141a9bf03` (`call 0x14169c720`).
    unsafe {
        let load_fmdl: unsafe extern "system" fn(*mut u64, *const u64) -> *mut u64 =
            core::mem::transmute(fmdl.fn_load_fmdl);
        load_fmdl(out_res as *mut u64, hash.as_ptr());
    }
    true
}

/// Probes `cstr_nul` `.ftex` file, hashes it, and loads texture resource handle.
pub fn game_load_tex_if_exists(cstr_nul: &[u8]) -> u64 {
    if !game_file_exists(cstr_nul) {
        return 0;
    }
    let Some(addrs) = current_addrs() else {
        return 0;
    };
    let load_fn = addrs
        .bsm
        .map(|b| b.fn_load_tex_resource)
        .filter(|&p| p != 0)
        .or_else(|| addrs.shirtless.map(|s| s.fn_load_tex_resource).filter(|&p| p != 0));
    let Some(load_fn) = load_fn else {
        return 0;
    };

    let mut hash: [u64; 2] = [0; 2];
    if !game_hash_cstr(hash.as_mut_ptr(), cstr_nul) {
        return 0;
    }

    let mut res: u64 = 0;
    // SAFETY: `fn_load_tex_resource` takes `(out_res: *mut u64, hash_ptr: *const u64) -> *mut u64`.
    unsafe {
        let load_tex: unsafe extern "system" fn(*mut u64, *const u64) -> *mut u64 =
            core::mem::transmute(load_fn);
        load_tex(&mut res, hash.as_ptr());
    }
    res
}

/// Releases an `.ftex` resource handle via `fn_release_resource` (`FUN_1800482a0`).
pub fn game_release_resource(handle: &mut u64) {
    if *handle == 0 {
        return;
    }
    let Some(addrs) = current_addrs() else {
        return;
    };
    let Some(rel_fn) = addrs
        .bsm
        .and_then(|b| b.fn_release_resource)
        .or_else(|| addrs.shirtless.and_then(|s| s.fn_release_resource))
    else {
        return;
    };
    // SAFETY: `rel_fn` (`0x1403cf4d0`) takes `(handle_slot: *mut u64, zero: u64)` cleanly.
    unsafe {
        let release: unsafe extern "system" fn(*mut u64, u64) = core::mem::transmute(rel_fn);
        release(handle as *mut u64, 0);
    }
}

// ---------------------------------------------------------------------------
// Cache operations
// ---------------------------------------------------------------------------

pub fn insert_thigh_cache(obj: u64, face_dir: String) {
    if let Ok(mut guard) = THIGH_CACHE.lock() {
        let map = guard.get_or_insert_with(|| BoundedMap::new(MAX_CACHE_ENTRIES));
        let _ = map.insert(obj, face_dir);
    }
}

pub fn get_thigh_cache(obj: u64) -> Option<String> {
    THIGH_CACHE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().and_then(|m| m.get(&obj).cloned()))
}

pub fn insert_body_cache(obj: u64, entry: BodyEntry) {
    if let Ok(mut guard) = BODY_CACHE.lock() {
        let map = guard.get_or_insert_with(|| BoundedMap::new(MAX_CACHE_ENTRIES));
        let _ = map.insert(obj, entry);
    }
}

pub fn get_body_cache(obj: u64) -> Option<BodyEntry> {
    BODY_CACHE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().and_then(|m| m.get(&obj).cloned()))
}

pub fn cache_eye_bsm_handle(path: String, handle: u64) {
    if handle == 0 {
        return;
    }
    let displaced = if let Ok(mut guard) = EYE_BSM_CACHE.lock() {
        let map = guard.get_or_insert_with(|| BoundedMap::new(MAX_CACHE_ENTRIES));
        map.insert(path, handle)
    } else {
        None
    };
    if let Some(mut old_handle) = displaced {
        game_release_resource(&mut old_handle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_hash_table_has_32_parts_and_2_naked_hands() {
        assert_eq!(PART_HASH_MAP.len(), 32);
        assert_eq!(NAKED_HAND_MAP.len(), 2);
        assert_eq!(lookup_part_name(0x0000_c3aa_1ea0_bf53), Some("arm"));
        assert_eq!(
            lookup_part_name(0x0000_b998_1df3_685d),
            Some("thigh_middle")
        );
        assert_eq!(lookup_part_name(0xDEAD_BEEF), None);
        assert_eq!(
            lookup_naked_hand_name(0x0330_ee0b_21b5_adee),
            Some("naked_hand_l")
        );
        assert_eq!(
            lookup_naked_hand_name(0x0330_c7a1_564a_a885),
            Some("naked_hand_r")
        );
    }

    #[test]
    fn path_helpers_match_cpp_behavior() {
        assert_eq!(
            strip_face_fpk_suffix("/Assets/pes16/model/character/face/real/1234/face.fpk")
                .as_deref(),
            Some("/Assets/pes16/model/character/face/real/1234/")
        );
        assert_eq!(strip_face_fpk_suffix("short"), None);

        assert_eq!(
            replace_face_fpk(
                "/Assets/pes16/model/character/face/real/1234/face.fpk",
                "sourceimages/eye_bsm.ftex"
            ),
            "/Assets/pes16/model/character/face/real/1234/sourceimages/eye_bsm.ftex"
        );

        assert_eq!(
            truncate_at_sourceimages(
                "/Assets/pes16/model/character/face/real/1234/sourceimages/u0001_thigh.dds"
            ),
            Some("/Assets/pes16/model/character/face/real/1234/")
        );
        assert_eq!(truncate_at_sourceimages("/no/marker/here.dds"), None);
    }

    #[test]
    fn uniform_nocloth_rewrite_generates_player_and_team_candidates() {
        let face_dir = "/Assets/pes16/model/character/face/real/115640/";
        let (p, t) = rewrite_uniform_nocloth(
            "/Assets/pes16/model/character/uniform/nocloth/u0001p_shirt.fmdl",
            face_dir,
            101,
        )
        .expect("should match");
        assert_eq!(
            p.as_deref(),
            Some("/Assets/pes16/model/character/face/real/115640/nocloth/u0001p_shirt.fmdl")
        );
        assert_eq!(
            t.as_deref(),
            Some("/Assets/pes16/model/character/uniform/nocloth/101/u0001p_shirt.fmdl")
        );

        assert!(
            rewrite_uniform_nocloth(
                "/Assets/pes16/model/character/uniform/shirt.fmdl",
                face_dir,
                1
            )
            .is_none()
        );
        assert!(
            rewrite_uniform_nocloth(
                "/Assets/pes16/model/character/uniform/nocloth/.fmdl",
                face_dir,
                1
            )
            .is_none()
        );
    }

    #[test]
    fn base_face_token_round_trip() {
        for pid in [0u32, 1, 1234, 65535, 16_000_000] {
            let tok = encode_base_face_id(pid);
            assert_eq!(tok >> 24, 0xEE);
            assert_eq!(decode_base_face_token(tok), Some(pid as i32));
        }
        // Standard ASCII `"1234"` (`0x34333231`) does not have top byte `0xEE`.
        assert_eq!(decode_base_face_token(0x3433_3231), None);
    }

    #[test]
    fn bounded_map_evicts_oldest_and_returns_displaced() {
        let mut map = BoundedMap::new(2);
        assert_eq!(map.insert("a", 10), None);
        assert_eq!(map.insert("b", 20), None);
        assert_eq!(map.insert("a", 15), Some(10));
        assert_eq!(map.insert("c", 30), Some(20)); // "b" evicted as oldest non-updated
        assert_eq!(map.len(), 2);
        assert_eq!(map.get(&"a"), Some(&15));
        assert_eq!(map.get(&"c"), Some(&30));
        assert_eq!(map.get(&"b"), None);
    }
}
