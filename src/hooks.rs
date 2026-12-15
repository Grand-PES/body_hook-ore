//! Detours and `OreMidContext` mid-hook callbacks implementing PES2021 body/FMDL/BSM redirection.

use crate::game::{
    self, BodyEntry, EDIT_MODE, EDIT_TEAM_ID, ENABLE_BOOTS_LOADER, ENABLE_FMDL_LOADER,
    ENABLE_GLOVE_LOADER, ENABLE_HEAD_BSM, ENABLE_THIGH_BSM, HashHookGuard, ORIG_BODY_BUILD,
    ORIG_BODY_RENDER, ORIG_FILL_PLAYER_FILE_PATH, ORIG_HASH_CSTR1, ORIG_HASH_CSTR2,
    ORIG_SAVE_EDIT_TEAM_ID, ORIG_THIGH_BUILD, PART2_DISP, cache_eye_bsm_handle, current_host,
    decode_base_face_token, encode_base_face_id, game_file_exists, game_hash_cstr,
    game_load_fmdl_if_exists, game_load_tex_if_exists, get_body_cache, get_edit_player_id,
    get_thigh_cache, get_tls_active_body, get_tls_face_dir, get_tls_hand_face_dir,
    get_tls_player_id, insert_body_cache, insert_thigh_cache, is_in_hash_hook,
    lookup_naked_hand_name, lookup_part_name, read_cstr, read_face_path_chain, read_part3_path,
    replace_face_fpk, resolve_player_team_id, rewrite_uniform_nocloth, set_tls_active_body,
    set_tls_face_dir, set_tls_hand_face_dir, set_tls_player_id, store_tls_boots_cstr,
    strip_face_fpk_suffix, to_nul_bytes, truncate_at_sourceimages,
};
use core::ffi::c_void;
use core::sync::atomic::Ordering;
use ore_plugin_abi::{ORE_MIDCTX_SKIP_STOLEN, OreMidContext};

// ---------------------------------------------------------------------------
// Panic boundary helpers (never unwind across `extern "C"` / `"system"`)
// ---------------------------------------------------------------------------

fn guard_hook<R>(name: &'static str, fallback: R, f: impl FnOnce() -> R) -> R {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(val) => val,
        Err(_) => {
            if let Some(host) = current_host() {
                host.log_error(&format!("body_hook: panic caught in {name}"));
            }
            fallback
        }
    }
}

// ---------------------------------------------------------------------------
// 7 Full-Function Detours (`extern "system"`)
// ---------------------------------------------------------------------------

fn try_rewrite_nocloth_hash(orig_path: &str, out_hash: *mut u64) -> bool {
    if !ENABLE_FMDL_LOADER.load(Ordering::Acquire) {
        return false;
    }
    let Some(body) = get_tls_active_body() else {
        return false;
    };
    if is_in_hash_hook() {
        return false;
    }
    let Some((player_cand, team_cand)) =
        rewrite_uniform_nocloth(orig_path, &body.face_dir, body.team_id)
    else {
        return false;
    };

    let _guard = HashHookGuard::enter();

    if let Some(cand) = player_cand {
        let nul = to_nul_bytes(&cand);
        if game_file_exists(&nul) && game_hash_cstr(out_hash, &nul) {
            game::debug_log(&format!(
                "body_hook: player uniform redirect `{orig_path}` -> `{cand}`"
            ));
            return true;
        }
    }

    if let Some(cand) = team_cand {
        let nul = to_nul_bytes(&cand);
        if game_file_exists(&nul) && game_hash_cstr(out_hash, &nul) {
            game::debug_log(&format!(
                "body_hook: team uniform redirect `{orig_path}` -> `{cand}`"
            ));
            return true;
        }
    }

    false
}

/// Detour for `hashGetter1` (`callsite_hash_getter1`), receiving nested `**str_obj` C-string.
pub extern "system" fn hk_hash_cstr1(
    out_hash: *mut u64,
    str_obj: *const *const *const u8,
) -> *mut u64 {
    let rewritten = guard_hook("hk_hash_cstr1", false, || {
        !out_hash.is_null()
            && current_host()
                .and_then(|host| {
                    let p1 = host.read_u64(str_obj as u64)?;
                    let cstr_ptr = host.read_u64(p1)?;
                    let path = read_cstr(host, cstr_ptr, 512)?;
                    Some(try_rewrite_nocloth_hash(&path, out_hash))
                })
                .unwrap_or(false)
    });
    if rewritten {
        return out_hash;
    }

    let orig = ORIG_HASH_CSTR1.load(Ordering::Acquire);
    // SAFETY: `ORIG_HASH_CSTR1` was written before patching and preserves the exact `hashGetter1`
    // signature `(out_hash, str_obj) -> *mut u64`.
    unsafe {
        let func: unsafe extern "system" fn(*mut u64, *const *const *const u8) -> *mut u64 =
            core::mem::transmute(orig);
        func(out_hash, str_obj)
    }
}

/// Detour for `hashGetter2` (`fn_hash_cstr2`), receiving raw NUL-terminated path `cstr`.
pub extern "system" fn hk_hash_cstr2(out_hash: *mut u64, cstr: *const u8) -> *mut u64 {
    let rewritten = guard_hook("hk_hash_cstr2", false, || {
        !out_hash.is_null()
            && !cstr.is_null()
            && current_host()
                .and_then(|host| {
                    let path = read_cstr(host, cstr as u64, 512)?;
                    Some(try_rewrite_nocloth_hash(&path, out_hash))
                })
                .unwrap_or(false)
    });
    if rewritten {
        return out_hash;
    }

    let orig = ORIG_HASH_CSTR2.load(Ordering::Acquire);
    // SAFETY: `ORIG_HASH_CSTR2` was written before patching and preserves `hashGetter2`.
    unsafe {
        let func: unsafe extern "system" fn(*mut u64, *const u8) -> *mut u64 =
            core::mem::transmute(orig);
        func(out_hash, cstr)
    }
}

/// Detour for `fn_save_edit_team_id` recording the edited team ID shifted by 14 bits.
pub extern "system" fn hk_save_edit_team_id(p1: u64, p2: u32, p3: u64) -> u64 {
    guard_hook("hk_save_edit_team_id", (), || {
        let tid = (p3 as i32) / 0x4000;
        EDIT_TEAM_ID.store(tid, Ordering::Release);
    });

    let orig = ORIG_SAVE_EDIT_TEAM_ID.load(Ordering::Acquire);
    // SAFETY: `ORIG_SAVE_EDIT_TEAM_ID` is the original trampoline preserving all Win64 args.
    unsafe {
        let func: unsafe extern "system" fn(u64, u32, u64) -> u64 = core::mem::transmute(orig);
        func(p1, p2, p3)
    }
}

/// Detour for `IRender_hk4_fillPath`, decoding synthetic `0xEE` player-ID tokens back to `"base"`.
pub extern "system" fn hk_fill_player_file_path(p1: u64, p2: u64) -> u64 {
    guard_hook("hk_fill_player_file_path", (), || {
        if p1 != 0
            && let Some(host) = current_host()
            && let Some(pu) = host.read_u64(p1 + 0x88)
            && pu >= 0x10000
            && let Some(str_ptr) = host.read_u64(pu)
            && let Some(len_byte) = host.read_u8(pu + 8)
            && let Some(tok) = host.read_u32(str_ptr)
        {
            if len_byte == 4
                && let Some(pid) = decode_base_face_token(tok)
            {
                set_tls_player_id(pid);
                let _ = host.write_bytes(str_ptr, b"base\0");
            } else if let Some(s) = read_cstr(host, str_ptr, 32) {
                let pid = s.trim().parse::<i32>().unwrap_or(-1);
                set_tls_player_id(pid);
            }
        }
    });

    let orig = ORIG_FILL_PLAYER_FILE_PATH.load(Ordering::Acquire);
    // SAFETY: `ORIG_FILL_PLAYER_FILE_PATH` is the original `fillPlayerFilePath` trampoline.
    unsafe {
        let func: unsafe extern "system" fn(u64, u64) -> u64 = core::mem::transmute(orig);
        func(p1, p2)
    }
}

/// Detour for `Fmdl_hk_thigh_build`, caching `obj -> tls_face_dir` for async thigh builds.
pub extern "system" fn hk_thigh_build(obj: u64, p2: u64, p3: u64, p4: u64) -> u64 {
    guard_hook("hk_thigh_build", (), || {
        let dir = get_tls_face_dir();
        insert_thigh_cache(obj, dir);
    });

    let orig = ORIG_THIGH_BUILD.load(Ordering::Acquire);
    // SAFETY: `ORIG_THIGH_BUILD` is the original 4-arg thigh builder trampoline.
    unsafe {
        let func: unsafe extern "system" fn(u64, u64, u64, u64) -> u64 = core::mem::transmute(orig);
        func(obj, p2, p3, p4)
    }
}

/// Detour for `Fmdl_hk_body_build`, binding `obj -> (tls_face_dir, team_id)` for render time.
pub extern "system" fn hk_body_build(obj: u64, p2: u64, p3: u64, p4: u64) -> u64 {
    guard_hook("hk_body_build", (), || {
        let face_dir = get_tls_face_dir();
        let pid = get_tls_player_id();
        let team_id = resolve_player_team_id(pid);
        insert_body_cache(obj, BodyEntry { face_dir, team_id });
    });

    let orig = ORIG_BODY_BUILD.load(Ordering::Acquire);
    // SAFETY: `ORIG_BODY_BUILD` is the original 4-arg body builder trampoline.
    unsafe {
        let func: unsafe extern "system" fn(u64, u64, u64, u64) -> u64 = core::mem::transmute(orig);
        func(obj, p2, p3, p4)
    }
}

/// Detour for `Fmdl_hk_body_render`, binding the object's body entry onto TLS (`FUN_180043650`).
pub extern "system" fn hk_body_render(obj: u64, p2: u64) -> u64 {
    guard_hook("hk_body_render", (), || {
        set_tls_active_body(get_body_cache(obj));
    });

    let orig = ORIG_BODY_RENDER.load(Ordering::Acquire);
    // SAFETY: `ORIG_BODY_RENDER` is the original 2-arg body render trampoline.
    unsafe {
        let func: unsafe extern "system" fn(u64, u64) -> u64 = core::mem::transmute(orig);
        func(obj, p2)
    }
}

// ---------------------------------------------------------------------------
// Mid-Function Rust Callbacks (invoked from naked stubs)
// ---------------------------------------------------------------------------

pub extern "system" fn cb_irender_face(base: u64, offset: u64) {
    let Some(host) = current_host() else {
        return;
    };
    let dir = read_face_path_chain(host, base, offset)
        .and_then(|s| strip_face_fpk_suffix(&s))
        .unwrap_or_default();
    set_tls_face_dir(dir);
}

pub extern "system" fn cb_irender_hk3(r15: u64, rbx: u64) {
    let Some(host) = current_host() else {
        return;
    };
    if r15 == 0 || rbx == 0 {
        return;
    }
    let Some(p1) = host.read_u64(r15 + 0x10) else {
        return;
    };
    if p1 == 0 {
        return;
    }
    let Some(p2) = host.read_u64(p1 + 0x88) else {
        return;
    };
    if p2 == 0 {
        return;
    }
    let Some(dst) = host.read_u64(p2) else {
        return;
    };
    if dst == 0 {
        return;
    }
    let Some(player_id) = host.read_u32(rbx + 0x0C) else {
        return;
    };
    let encoded = encode_base_face_id(player_id);
    // SAFETY: `dst` points to a 4+ byte player folder name buffer checked non-null by `host.read_u64`;
    // writing 4 bytes restores `0xEE`-prefixed ID decoded cleanly in `hk_fill_player_file_path`.
    unsafe {
        core::ptr::write_unaligned(dst as *mut u32, encoded);
    }
}

pub extern "system" fn cb_fmdl_set_edit_mode(enabled: u8) {
    EDIT_MODE.store(enabled != 0, Ordering::Release);
}

pub extern "system" fn cb_fmdl_boots(orig_rdx: u64, rdi: u64) -> u64 {
    if !ENABLE_FMDL_LOADER.load(Ordering::Acquire) || !ENABLE_BOOTS_LOADER.load(Ordering::Acquire) {
        return orig_rdx;
    }
    let Some(host) = current_host() else {
        return orig_rdx;
    };
    if rdi == 0 {
        return orig_rdx;
    }
    let Some(p1) = host.read_u64(rdi) else {
        return orig_rdx;
    };
    let Some(cstr_ptr) = host.read_u64(p1) else {
        return orig_rdx;
    };
    let Some(boots_name) = read_cstr(host, cstr_ptr, 256) else {
        return orig_rdx;
    };
    if boots_name.is_empty() {
        return orig_rdx;
    }
    let face_dir = get_tls_face_dir();
    if face_dir.is_empty() {
        return orig_rdx;
    }
    let dir_prefix = format!("{face_dir}boots/");
    let probe_path = format!("{dir_prefix}{boots_name}/boots.fpk");
    let probe_nul = to_nul_bytes(&probe_path);
    if game_file_exists(&probe_nul) {
        let ret_ptr = store_tls_boots_cstr(&dir_prefix);
        if ret_ptr != 0 {
            game::debug_log(&format!("body_hook: boots redirect -> `{probe_path}`"));
            return ret_ptr;
        }
    }
    orig_rdx
}

pub extern "system" fn cb_fmdl_glove(hash_slot: u64, r13: u64, orig_rdx: u64) {
    if !ENABLE_FMDL_LOADER.load(Ordering::Acquire) || !ENABLE_GLOVE_LOADER.load(Ordering::Acquire) {
        return;
    }
    let Some(host) = current_host() else {
        return;
    };
    if hash_slot == 0 || r13 == 0 || orig_rdx == 0 {
        return;
    }
    let Some(face_fpk) = read_face_path_chain(host, r13, 0x50) else {
        return;
    };
    let Some(glove_name) = read_cstr(host, orig_rdx, 256) else {
        return;
    };
    if glove_name.is_empty() {
        return;
    }
    let glove_dir = replace_face_fpk(&face_fpk, "glove/");
    let probe_path = format!("{glove_dir}{glove_name}/glove.fpk");
    let probe_nul = to_nul_bytes(&probe_path);
    if game_file_exists(&probe_nul) {
        let dir_nul = to_nul_bytes(&glove_dir);
        game_hash_cstr(hash_slot as *mut u64, &dir_nul);
        game::debug_log(&format!("body_hook: glove redirect -> `{probe_path}`"));
    }
}

fn try_load_part(out_res: u64, part_hash: u64, dir_override: Option<&str>) {
    if out_res == 0 || !ENABLE_FMDL_LOADER.load(Ordering::Acquire) {
        return;
    }
    let Some(part_name) = lookup_part_name(part_hash) else {
        return;
    };

    let candidate = if EDIT_MODE.load(Ordering::Acquire) {
        let Some(pid) = get_edit_player_id() else {
            return;
        };
        format!("/Assets/pes16/model/character/face/real/{pid}/{part_name}.fmdl")
    } else if let Some(dir) = dir_override {
        if dir.is_empty() {
            return;
        }
        format!("{dir}{part_name}.fmdl")
    } else {
        let dir = get_tls_face_dir();
        if dir.is_empty() {
            return;
        }
        format!("{dir}{part_name}.fmdl")
    };

    let nul = to_nul_bytes(&candidate);
    if game_load_fmdl_if_exists(&nul, out_res) {
        game::debug_log(&format!("body_hook: loaded `{candidate}`"));
    }
}

pub extern "system" fn cb_fmdl_part1(out_res: u64, r13: u64, rdi: u64) {
    let Some(host) = current_host() else {
        return;
    };
    let Some(slot) = r13.checked_add(rdi.wrapping_mul(8)) else {
        return;
    };
    let Some(part_hash) = host.read_u64(slot) else {
        return;
    };
    try_load_part(out_res, part_hash, None);
}

pub extern "system" fn cb_fmdl_part2(out_res: u64, r14: u64, rbx: u64, r15: u64) {
    if !ENABLE_FMDL_LOADER.load(Ordering::Acquire) {
        return;
    }
    let Some(host) = current_host() else {
        return;
    };
    let disp = PART2_DISP.load(Ordering::Acquire);
    let slot = disp.wrapping_add(r14).wrapping_add(rbx.wrapping_mul(8));
    let Some(part_hash) = host.read_u64(slot) else {
        return;
    };
    let Some(part_name) = lookup_part_name(part_hash) else {
        return;
    };
    let Some(face_fpk) = read_face_path_chain(host, r15, 0x50) else {
        return;
    };
    let dir = replace_face_fpk(&face_fpk, "");
    let candidate = format!("{dir}{part_name}.fmdl");
    let nul = to_nul_bytes(&candidate);
    if game_load_fmdl_if_exists(&nul, out_res) {
        game::debug_log(&format!("body_hook: part2 loaded `{candidate}`"));
    }
}

pub extern "system" fn cb_fmdl_part3(out_res: u64, part_hash: u64, rdi: u64) {
    if !ENABLE_FMDL_LOADER.load(Ordering::Acquire) {
        return;
    }
    let Some(host) = current_host() else {
        return;
    };
    let Some(part_name) = lookup_part_name(part_hash) else {
        return;
    };
    let Some(raw_path) = read_part3_path(host, rdi) else {
        return;
    };
    let Some(prefix) = truncate_at_sourceimages(&raw_path) else {
        return;
    };
    let candidate = format!("{prefix}{part_name}.fmdl");
    let nul = to_nul_bytes(&candidate);
    if game_load_fmdl_if_exists(&nul, out_res) {
        game::debug_log(&format!("body_hook: part3 loaded `{candidate}`"));
    }
}

pub extern "system" fn cb_fmdl_hand_cap(r13: u64) {
    let Some(host) = current_host() else {
        return;
    };
    let dir = read_face_path_chain(host, r13, 0x50)
        .and_then(|s| strip_face_fpk_suffix(&s))
        .unwrap_or_default();
    set_tls_hand_face_dir(dir);
}

pub extern "system" fn cb_fmdl_naked_hand(hash_slot: u64) {
    if !ENABLE_FMDL_LOADER.load(Ordering::Acquire) {
        return;
    }
    let Some(host) = current_host() else {
        return;
    };
    let dir = get_tls_hand_face_dir();
    if dir.is_empty() || hash_slot == 0 {
        return;
    }
    let Some(part_hash) = host.read_u64(hash_slot) else {
        return;
    };
    let Some(part_name) = lookup_naked_hand_name(part_hash) else {
        return;
    };
    let candidate = format!("{dir}{part_name}.fmdl");
    let nul = to_nul_bytes(&candidate);
    if game_file_exists(&nul) {
        game_hash_cstr(hash_slot as *mut u64, &nul);
        game::debug_log(&format!("body_hook: naked_hand redirect -> `{candidate}`"));
    }
}

pub fn resolve_part4_dir() -> String {
    get_tls_active_body()
        .map(|b| b.face_dir)
        .filter(|d| !d.is_empty())
        .unwrap_or_else(get_tls_face_dir)
}

pub extern "system" fn cb_fmdl_part4(out_res: u64, part_hash: u64) {
    if out_res == 0 {
        return;
    }
    let Some(part_name) = lookup_part_name(part_hash) else {
        return;
    };
    let dir = resolve_part4_dir();
    if let Some(lower_path) = crate::shirtless::take_lower_override_path(part_name, &dir) {
        let nul = to_nul_bytes(&lower_path);
        if game_load_fmdl_if_exists(&nul, out_res) {
            game::debug_log(&format!("body_hook: shirtless lower loaded `{lower_path}`"));
            return;
        }
    }
    if !ENABLE_FMDL_LOADER.load(Ordering::Acquire) || dir.is_empty() {
        return;
    }
    let candidate = format!("{dir}{part_name}.fmdl");
    let nul = to_nul_bytes(&candidate);
    if game_load_fmdl_if_exists(&nul, out_res) {
        game::debug_log(&format!("body_hook: part4 loaded `{candidate}`"));
    }
}

pub extern "system" fn cb_fmdl_part5_thigh(out_res: u64, part_hash: u64, obj: u64) {
    if out_res == 0 || obj == 0 {
        return;
    }
    let Some(part_name) = lookup_part_name(part_hash) else {
        return;
    };
    let face_dir = get_thigh_cache(obj).unwrap_or_default();
    if let Some(lower_path) = crate::shirtless::take_lower_override_path(part_name, &face_dir) {
        let nul = to_nul_bytes(&lower_path);
        if game_load_fmdl_if_exists(&nul, out_res) {
            game::debug_log(&format!("body_hook: shirtless thigh loaded `{lower_path}`"));
            return;
        }
    }
    if !ENABLE_FMDL_LOADER.load(Ordering::Acquire) || face_dir.is_empty() {
        return;
    }
    let candidate = format!("{face_dir}{part_name}.fmdl");
    let nul = to_nul_bytes(&candidate);
    if game_load_fmdl_if_exists(&nul, out_res) {
        game::debug_log(&format!("body_hook: part5_thigh loaded `{candidate}`"));
    }
}

pub fn resolve_thigh_bsm_dir(thigh_obj: u64) -> String {
    if thigh_obj != 0
        && let Some(dir) = get_thigh_cache(thigh_obj)
        && !dir.is_empty()
    {
        return dir;
    }
    get_tls_face_dir()
}

pub extern "system" fn cb_thigh_bsm(thigh_obj: u64) -> u64 {
    if !ENABLE_THIGH_BSM.load(Ordering::Acquire) {
        return 0;
    }
    let dir = resolve_thigh_bsm_dir(thigh_obj);
    if dir.is_empty() {
        return 0;
    }
    let candidate = format!("{dir}sourceimages/thigh_bsm.ftex");
    let nul = to_nul_bytes(&candidate);
    let handle = game_load_tex_if_exists(&nul);
    if handle != 0 {
        game::debug_log(&format!("body_hook: thigh_bsm loaded `{candidate}`"));
    }
    handle
}

pub extern "system" fn cb_head_bsm(rbp: u64, slot_addr: u64) {
    if !ENABLE_HEAD_BSM.load(Ordering::Acquire) {
        return;
    }
    let Some(host) = current_host() else {
        return;
    };
    let Some(face_fpk) = read_face_path_chain(host, rbp, 0x4E0) else {
        return;
    };
    if face_fpk.is_empty() {
        return;
    }
    let tex_path = replace_face_fpk(&face_fpk, "sourceimages/eye_bsm.ftex");
    let nul = to_nul_bytes(&tex_path);
    let handle = game_load_tex_if_exists(&nul);
    if handle != 0 {
        cache_eye_bsm_handle(tex_path.clone(), handle);
        // SAFETY: `slot_addr` equals `orig_rsp + 0x20` inside the active game stack frame.
        unsafe {
            *(slot_addr as *mut u64) = handle;
        }
        game::debug_log(&format!("body_hook: eye_bsm loaded `{tex_path}`"));
    }
}

// ---------------------------------------------------------------------------
// 16 `OreMidContext` Mid-Hook Entry Points (`ore.hooks.v1`)
// ---------------------------------------------------------------------------

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_irender_hk1(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_irender_hk1", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&OreMidContext`.
        let c = unsafe { &*ctx };
        cb_irender_face(c.rax, 0);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_irender_hk2(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_irender_hk2", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&OreMidContext`.
        let c = unsafe { &*ctx };
        cb_irender_face(c.rbx, 0x4e0);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_irender_hk3(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_irender_hk3", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&OreMidContext`.
        let c = unsafe { &*ctx };
        cb_irender_hk3(c.r15, c.rbx);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_fmdl_edit_enter(_ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_fmdl_edit_enter", (), || {
        cb_fmdl_set_edit_mode(1);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_fmdl_edit_exit(_ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_fmdl_edit_exit", (), || {
        cb_fmdl_set_edit_mode(0);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_fmdl_boots(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_fmdl_boots", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&mut OreMidContext`.
        let c = unsafe { &mut *ctx };
        c.rdx = cb_fmdl_boots(c.rdx, c.rdi);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_fmdl_glove(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_fmdl_glove", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&OreMidContext`.
        let c = unsafe { &*ctx };
        let rdx_after = current_host()
            .and_then(|h| h.read_ptr_chain(c.rax, &[0, 0]))
            .unwrap_or(0);
        cb_fmdl_glove(c.rbp.wrapping_sub(0x49), c.r13, rdx_after);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_fmdl_part1(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_fmdl_part1", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&OreMidContext`.
        let c = unsafe { &*ctx };
        cb_fmdl_part1(c.rax, c.r13, c.rdi);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_fmdl_part2(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_fmdl_part2", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&OreMidContext`.
        let c = unsafe { &*ctx };
        cb_fmdl_part2(c.rax, c.r14, c.rbx, c.r15);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_fmdl_part3(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_fmdl_part3", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&OreMidContext`.
        let c = unsafe { &*ctx };
        cb_fmdl_part3(c.rax, c.rbx, c.rdi);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_fmdl_hand_cap(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_fmdl_hand_cap", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&OreMidContext`.
        let c = unsafe { &*ctx };
        cb_fmdl_hand_cap(c.r13);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_fmdl_naked_hand(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_fmdl_naked_hand", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&OreMidContext`.
        let c = unsafe { &*ctx };
        cb_fmdl_naked_hand(c.rdx);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_fmdl_part4(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_fmdl_part4", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&OreMidContext`.
        let c = unsafe { &*ctx };
        cb_fmdl_part4(c.rax, c.rbx);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_fmdl_part5_thigh(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_fmdl_part5_thigh", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&OreMidContext`.
        let c = unsafe { &*ctx };
        cb_fmdl_part5_thigh(c.rax, c.rbx, c.r14);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_thigh_bsm(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_thigh_bsm", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&mut OreMidContext`.
        let c = unsafe { &mut *ctx };
        let handle = cb_thigh_bsm(c.r14);
        if handle != 0 && c.rdx != 0 {
            // SAFETY: `c.rdx` points to the game's out-handle slot at the hooked `thigh_bsm` call.
            unsafe {
                *(c.rdx as *mut u64) = handle;
            }
            c.rax = c.rdx;
            c.flags |= ORE_MIDCTX_SKIP_STOLEN;
        }
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher;
/// must be installed with `ORE_MIDHOOK_SKIP_STOLEN`.
pub unsafe extern "C" fn mid_head_bsm(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_head_bsm", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&OreMidContext`.
        let c = unsafe { &*ctx };
        if c.rsp == 0 {
            return;
        }
        let slot_addr = c.rsp + 0x20;
        // SAFETY: replicates the skipped `mov qword ptr [rsp + 0x20], rax` before probing `eye_bsm`.
        unsafe {
            *(slot_addr as *mut u64) = c.rax;
        }
        cb_head_bsm(c.rbp, slot_addr);
    });
}

// ---------------------------------------------------------------------------
// Shirtless Celebration `OreMidContext` Entry Points
// ---------------------------------------------------------------------------

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_shirtless_capture(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_shirtless_capture", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&mut OreMidContext`.
        let c = unsafe { &mut *ctx };
        crate::shirtless::handle_capture(c);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_shirtless_apply_slots(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_shirtless_apply_slots", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&OreMidContext`.
        let c = unsafe { &*ctx };
        crate::shirtless::handle_apply_slots(c);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher;
/// must be installed with `ORE_MIDHOOK_SKIP_STOLEN`.
pub unsafe extern "C" fn mid_shirtless_part_dispatch(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_shirtless_part_dispatch", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&mut OreMidContext`.
        let c = unsafe { &mut *ctx };
        crate::shirtless::handle_part_dispatch(c);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_shirtless_material_tone(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_shirtless_material_tone", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&mut OreMidContext`.
        let c = unsafe { &mut *ctx };
        crate::shirtless::handle_material_tone(c);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher.
pub unsafe extern "C" fn mid_shirtless_torso_bsm_bind(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_shirtless_torso_bsm_bind", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&mut OreMidContext`.
        let c = unsafe { &mut *ctx };
        crate::shirtless::handle_torso_bsm_bind(c);
    });
}

/// # Safety
/// `ctx` must point to a valid [`OreMidContext`] prepared by the host mid-hook dispatcher;
/// must be installed with `ORE_MIDHOOK_SKIP_STOLEN`.
pub unsafe extern "C" fn mid_shirtless_konami_shorts(ctx: *mut OreMidContext, _user: *mut c_void) {
    guard_hook("mid_shirtless_konami_shorts", (), || {
        // SAFETY: host mid-hook dispatcher supplies a valid `&mut OreMidContext`.
        let c = unsafe { &mut *ctx };
        crate::shirtless::handle_konami_shorts(c);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part3_and_part5_accept_direct_hash_values() {
        let arm_hash: u64 = 0x0000_c3aa_1ea0_bf53;
        let thigh_hash: u64 = 0x0000_9d26_6d63_06e4;
        assert_eq!(lookup_part_name(arm_hash), Some("arm"));
        assert_eq!(lookup_part_name(thigh_hash), Some("thigh_long"));

        // Safe no-op when out_res/obj are 0, and raw hash doesn't crash attempting pointer read.
        cb_fmdl_part3(0, arm_hash, 0);
        cb_fmdl_part5_thigh(1, thigh_hash, 0);
    }

    #[test]
    fn resolve_thigh_bsm_dir_prefers_thigh_cache_over_tls() {
        let obj: u64 = 0xDEAD_BEEF_1234_5678;
        let stale_tls = "/Assets/pes16/model/character/face/real/9999/".to_string();
        let cached_messi = "/Assets/pes16/model/character/face/real/7511/".to_string();

        set_tls_face_dir(stale_tls.clone());
        assert_eq!(resolve_thigh_bsm_dir(obj), stale_tls);

        insert_thigh_cache(obj, cached_messi.clone());
        assert_eq!(resolve_thigh_bsm_dir(obj), cached_messi);

        // Falls back cleanly when thigh_obj is 0 or not cached.
        assert_eq!(resolve_thigh_bsm_dir(0), stale_tls);
    }

    #[test]
    fn resolve_part4_dir_prefers_active_body_over_tls() {
        let stale_tls = "/Assets/pes16/model/character/face/real/9999/".to_string();
        let active_messi = "/Assets/pes16/model/character/face/real/7511/".to_string();

        set_tls_active_body(None);
        set_tls_face_dir(stale_tls.clone());
        assert_eq!(resolve_part4_dir(), stale_tls);

        set_tls_active_body(Some(BodyEntry {
            face_dir: active_messi.clone(),
            team_id: 108,
        }));
        assert_eq!(resolve_part4_dir(), active_messi);
        set_tls_active_body(None);
    }
}
