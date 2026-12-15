//! Native Ore (`ore-plugin-abi` v2 + `ore.hooks.v1`) plugin reimplementing PES2021 `PES21_Hook` V2.
//!
//! Enables per-player and per-team `.fmdl` body part loading (shirt, shorts, socks, thighs,
//! arms, hands, tights, spats, boots, gloves, naked hands) plus per-player `thigh_bsm.ftex` and
//! `eye_bsm.ftex` substitution using Ore's host-managed detours and mid-function hooks.

mod config;
mod game;
mod hooks;
mod patterns;
mod shirtless;

use crate::config::PluginConfig;
use crate::game::{
    ORIG_BODY_BUILD, ORIG_BODY_RENDER, ORIG_FILL_PLAYER_FILE_PATH, ORIG_HASH_CSTR1,
    ORIG_HASH_CSTR2, ORIG_SAVE_EDIT_TEAM_ID, ORIG_THIGH_BUILD, apply_runtime_config, clear_host,
    clear_installed_flags, current_host, init_globals, set_installed_flags, shutdown_caches,
};
use crate::patterns::{BsmAddresses, FmdlAddresses, ResolvedAddresses, ShirtlessAddresses, resolve_all};
use crate::shirtless::{init_shirtless, register_lua_api, shutdown_shirtless};
use core::sync::atomic::AtomicU64;
use ore_plugin_abi::sdk::{HooksExtRef, HostRef};
use ore_plugin_abi::{
    ORE_MIDHOOK_NONE, ORE_MIDHOOK_SKIP_STOLEN, ORE_PLUGIN_ABI_VERSION, OreHostApi,
    OreMidHookCallback,
};
use std::sync::Mutex;

struct PluginState {
    handles: Vec<u64>,
    lua_handles: Vec<u64>,
}

impl PluginState {
    fn new() -> Self {
        Self {
            handles: Vec::new(),
            lua_handles: Vec::new(),
        }
    }

    fn install_detour(
        &mut self,
        host: HostRef<'_>,
        site: u64,
        detour_fn: u64,
        out_orig: &AtomicU64,
        name: &'static str,
    ) -> Result<(), &'static str> {
        // SAFETY: `out_orig` is a static `AtomicU64` whose backing pointer remains valid forever,
        // and `HostRef::hook_install_into` writes `*out_orig` before arming the detour at `site`.
        let handle =
            unsafe { host.hook_install_into(site, detour_fn, out_orig.as_ptr()) }.ok_or(name)?;
        self.handles.push(handle);
        Ok(())
    }

    fn install_mid(
        &mut self,
        hooks: HooksExtRef<'_>,
        site: u64,
        cb: OreMidHookCallback,
        flags: u32,
        name: &'static str,
    ) -> Result<(), &'static str> {
        // SAFETY: `site` is a verified instruction boundary matching `cb`'s `OreMidContext` expectations.
        let handle =
            unsafe { hooks.midhook_install(site, cb, core::ptr::null_mut(), flags) }.ok_or(name)?;
        self.handles.push(handle);
        Ok(())
    }

    fn install_patch(
        &mut self,
        hooks: HooksExtRef<'_>,
        addr: u64,
        bytes: &[u8],
        name: &'static str,
    ) -> Result<(), &'static str> {
        // SAFETY: `addr` and `bytes` are verified PES2021/FL27 instruction sequences.
        let handle = unsafe { hooks.patch_install(addr, bytes) }.ok_or(name)?;
        self.handles.push(handle);
        Ok(())
    }

    fn uninstall_all(mut self, host: Option<HostRef<'_>>) {
        if let Some(h) = host {
            if let Some(lua_ext) = h.lua_v1() {
                for lh in self.lua_handles.drain(..).rev() {
                    let _ = lua_ext.unregister(lh);
                }
            } else {
                self.lua_handles.clear();
            }
            let hooks_opt = h.hooks_v1();
            for handle in self.handles.drain(..).rev() {
                if let Some(hooks) = hooks_opt {
                    let _ = hooks.remove(handle);
                } else {
                    let _ = h.hook_remove(handle);
                }
            }
        } else {
            self.handles.clear();
            self.lua_handles.clear();
        }
        shutdown_shirtless(host);
        shutdown_caches();
    }
}

static PLUGIN_STATE: Mutex<Option<PluginState>> = Mutex::new(None);

/// Reports the `ore-plugin-abi` version implemented by this DLL (`2`).
#[unsafe(no_mangle)]
pub extern "C" fn ore_plugin_abi_version() -> u32 {
    ORE_PLUGIN_ABI_VERSION
}

/// Initializes `body_hook`, resolves patterns, and installs active detours and mid-hooks.
///
/// # Safety
///
/// Caller must pass either null or a valid, properly aligned [`OreHostApi`] pointer for the
/// lifetime of the plugin session.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ore_plugin_init(host_ptr: *const OreHostApi) -> u8 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: Caller (`ore.dll` host or harness) guarantees `host_ptr` is either null or points
        // to a valid `OreHostApi` struct for initialization.
        unsafe { init_plugin_inner(host_ptr) }
    }))
    .unwrap_or(0)
}

unsafe fn init_plugin_inner(host_ptr: *const OreHostApi) -> u8 {
    // SAFETY: Caller (`ore.dll` host or harness) guarantees `host_ptr` is either null or points to
    // a valid `OreHostApi` struct for initialization.
    let Some(host) = (unsafe { HostRef::from_raw(host_ptr) }) else {
        return 0;
    };

    if let Ok(guard) = PLUGIN_STATE.lock()
        && guard.is_some()
    {
        host.log_warn("body_hook: ore_plugin_init called while already initialized");
        return 1;
    }

    let Some(cfg_ext) = host.config_v1() else {
        host.log_warn("body_hook: host does not expose ore.config.v1; update ore.dll");
        return 0;
    };

    let (cfg, cfg_path) = config::load_config(cfg_ext);
    if let Some(path) = &cfg_path {
        host.log_info(&format!(
            "body_hook: loaded config `{}` (fmdl={}, boots={}, glove={}, thigh_bsm={}, head_bsm={}, shirtless={}, mode={}, konami_shorts={}, verbose={})",
            path.display(),
            cfg.fmdl_loader,
            cfg.boots_loader,
            cfg.glove_loader,
            cfg.thigh_bsm,
            cfg.head_bsm,
            cfg.shirtless_celebration,
            cfg.shirtless_mode.as_str(),
            cfg.shirtless_konami_shorts,
            cfg.verbose,
        ));
    } else {
        host.log_info(
            "body_hook: no body_hook.ini found; using defaults (fmdl=true, boots=true, glove=true, thigh_bsm=true, head_bsm=true, shirtless=true, mode=naked, konami_shorts=true, verbose=false)",
        );
    }

    if !cfg.fmdl_loader && !cfg.thigh_bsm && !cfg.head_bsm && !cfg.shirtless_celebration {
        host.log_info("body_hook: all features disabled in config; standby mode");
        init_globals(host_ptr, ResolvedAddresses::default(), cfg.verbose);
        apply_runtime_config(&cfg);
        clear_installed_flags();
        init_shirtless(host, &cfg, None);
        let mut state = PluginState::new();
        state.lua_handles = register_lua_api(host);
        if let Ok(mut guard) = PLUGIN_STATE.lock() {
            *guard = Some(state);
        }
        return 1;
    }

    let Some(hooks_ext) = host.hooks_v1() else {
        host.log_warn("body_hook: host does not expose ore.hooks.v1; update ore.dll");
        return 0;
    };

    let resolved = match resolve_all(host, &cfg) {
        Ok(r) => r,
        Err(missing) => {
            host.log_warn(&format!(
                "body_hook: required signature `{missing}` not found in target executable; plugin disabled"
            ));
            return 0;
        }
    };

    init_globals(host_ptr, resolved, cfg.verbose);
    apply_runtime_config(&cfg);
    set_installed_flags(&resolved);
    init_shirtless(host, &cfg, resolved.shirtless);

    match install_all(host, hooks_ext, &cfg, &resolved) {
        Ok(mut state) => {
            state.lua_handles = register_lua_api(host);
            let total = state.handles.len();
            if let Ok(mut guard) = PLUGIN_STATE.lock() {
                *guard = Some(state);
            }
            host.log_info(&format!(
                "body_hook: initialized ({total} hooks installed via ore.hooks.v1)"
            ));
            1
        }
        Err(err) => {
            clear_installed_flags();
            shutdown_shirtless(Some(host));
            clear_host();
            host.log_error(&format!(
                "body_hook: hook installation failed at `{err}`; rolled back"
            ));
            0
        }
    }
}

/// Restores all hooked sites, detours, and cached handles cleanly.
#[unsafe(no_mangle)]
pub extern "C" fn ore_plugin_shutdown() {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let host = current_host();
        if let Ok(mut guard) = PLUGIN_STATE.lock()
            && let Some(state) = guard.take()
        {
            state.uninstall_all(host);
        }
        clear_installed_flags();
        if let Some(h) = host {
            h.log_info("body_hook: shutdown complete");
        }
        clear_host();
    }));
}

fn install_all(
    host: HostRef<'_>,
    hooks_ext: HooksExtRef<'_>,
    _cfg: &PluginConfig,
    resolved: &ResolvedAddresses,
) -> Result<PluginState, &'static str> {
    let mut state = PluginState::new();

    if let Err(err) = install_inner(host, hooks_ext, resolved, &mut state) {
        state.uninstall_all(Some(host));
        return Err(err);
    }

    Ok(state)
}

fn install_inner(
    host: HostRef<'_>,
    hooks_ext: HooksExtRef<'_>,
    resolved: &ResolvedAddresses,
    state: &mut PluginState,
) -> Result<(), &'static str> {
    // Core IRender hooks (needed by both FmdlLoader and BsmLoader for face dir & player ID TLS).
    state.install_mid(
        hooks_ext,
        resolved.irender_hk1,
        hooks::mid_irender_hk1,
        ORE_MIDHOOK_NONE,
        "irender_hk1",
    )?;
    state.install_mid(
        hooks_ext,
        resolved.irender_hk2,
        hooks::mid_irender_hk2,
        ORE_MIDHOOK_NONE,
        "irender_hk2",
    )?;
    state.install_mid(
        hooks_ext,
        resolved.irender_hk3,
        hooks::mid_irender_hk3,
        ORE_MIDHOOK_NONE,
        "irender_hk3",
    )?;
    state.install_detour(
        host,
        resolved.irender_hk4_fill_path,
        hooks::hk_fill_player_file_path as *const () as u64,
        &ORIG_FILL_PLAYER_FILE_PATH,
        "irender_hk4_fill_path",
    )?;

    if let Some(thigh_build) = resolved.thigh_build {
        state.install_detour(
            host,
            thigh_build,
            hooks::hk_thigh_build as *const () as u64,
            &ORIG_THIGH_BUILD,
            "fmdl_hk_thigh_build",
        )?;
    }

    if let Some(fmdl) = resolved.fmdl {
        install_fmdl(host, hooks_ext, resolved.fn_hash_cstr2, &fmdl, state)?;
    }

    if let Some(bsm) = resolved.bsm {
        install_bsm(hooks_ext, &bsm, state)?;
    }

    if let Some(shirtless) = resolved.shirtless {
        install_shirtless(hooks_ext, &shirtless, state)?;
    }

    Ok(())
}

fn install_shirtless(
    hooks_ext: HooksExtRef<'_>,
    s: &ShirtlessAddresses,
    state: &mut PluginState,
) -> Result<(), &'static str> {
    // Unlock R3 trigger and preserve yellow-card booking while allowing already-booked scorers.
    state.install_patch(hooks_ext, s.status_jump, &[0x90, 0x90], "shirtless_status_jump")?;
    let cmp_eax_eax = &[0x39, 0xC0, 0x90, 0x90, 0x90];
    state.install_patch(hooks_ext, s.id_cmp_0, cmp_eax_eax, "shirtless_id_cmp_0")?;
    state.install_patch(hooks_ext, s.id_cmp_1, cmp_eax_eax, "shirtless_id_cmp_1")?;
    state.install_patch(hooks_ext, s.id_cmp_2, cmp_eax_eax, "shirtless_id_cmp_2")?;
    state.install_patch(hooks_ext, s.id_cmp_3, cmp_eax_eax, "shirtless_id_cmp_3")?;
    state.install_patch(hooks_ext, s.id_cmp_4, cmp_eax_eax, "shirtless_id_cmp_4")?;
    state.install_patch(
        hooks_ext,
        s.booking_guard,
        &[0x44, 0x89, 0xE1, 0x90],
        "shirtless_booking_guard",
    )?;

    state.install_mid(
        hooks_ext,
        s.capture_1,
        hooks::mid_shirtless_capture,
        ORE_MIDHOOK_NONE,
        "shirtless_capture_1",
    )?;
    state.install_mid(
        hooks_ext,
        s.capture_2,
        hooks::mid_shirtless_capture,
        ORE_MIDHOOK_NONE,
        "shirtless_capture_2",
    )?;
    state.install_mid(
        hooks_ext,
        s.apply_slots,
        hooks::mid_shirtless_apply_slots,
        ORE_MIDHOOK_NONE,
        "shirtless_apply_slots",
    )?;
    state.install_mid(
        hooks_ext,
        s.part_dispatch,
        hooks::mid_shirtless_part_dispatch,
        ORE_MIDHOOK_SKIP_STOLEN,
        "shirtless_part_dispatch",
    )?;
    state.install_mid(
        hooks_ext,
        s.arm_material_tone,
        hooks::mid_shirtless_material_tone,
        ORE_MIDHOOK_NONE,
        "shirtless_arm_material_tone",
    )?;
    state.install_mid(
        hooks_ext,
        s.torso_material_tone,
        hooks::mid_shirtless_material_tone,
        ORE_MIDHOOK_NONE,
        "shirtless_torso_material_tone",
    )?;
    state.install_mid(
        hooks_ext,
        s.torso_bsm_bind,
        hooks::mid_shirtless_torso_bsm_bind,
        ORE_MIDHOOK_NONE,
        "shirtless_torso_bsm_bind",
    )?;
    state.install_mid(
        hooks_ext,
        s.konami_shorts,
        hooks::mid_shirtless_konami_shorts,
        ORE_MIDHOOK_SKIP_STOLEN,
        "shirtless_konami_shorts",
    )?;

    Ok(())
}

fn install_fmdl(
    host: HostRef<'_>,
    hooks_ext: HooksExtRef<'_>,
    fn_hash_cstr2: u64,
    fmdl: &FmdlAddresses,
    state: &mut PluginState,
) -> Result<(), &'static str> {
    state.install_mid(
        hooks_ext,
        fmdl.edit_enter,
        hooks::mid_fmdl_edit_enter,
        ORE_MIDHOOK_NONE,
        "fmdl_edit_enter",
    )?;
    state.install_mid(
        hooks_ext,
        fmdl.edit_exit,
        hooks::mid_fmdl_edit_exit,
        ORE_MIDHOOK_NONE,
        "fmdl_edit_exit",
    )?;

    if let Some(boots) = fmdl.boots {
        state.install_mid(
            hooks_ext,
            boots,
            hooks::mid_fmdl_boots,
            ORE_MIDHOOK_NONE,
            "fmdl_hk_boots",
        )?;
    }
    if let Some(glove) = fmdl.glove {
        state.install_mid(
            hooks_ext,
            glove,
            hooks::mid_fmdl_glove,
            ORE_MIDHOOK_NONE,
            "fmdl_hk_glove",
        )?;
    }

    state.install_mid(
        hooks_ext,
        fmdl.part1,
        hooks::mid_fmdl_part1,
        ORE_MIDHOOK_NONE,
        "fmdl_hk_part1",
    )?;
    state.install_mid(
        hooks_ext,
        fmdl.part2,
        hooks::mid_fmdl_part2,
        ORE_MIDHOOK_NONE,
        "fmdl_hk_part2",
    )?;
    state.install_mid(
        hooks_ext,
        fmdl.part3,
        hooks::mid_fmdl_part3,
        ORE_MIDHOOK_NONE,
        "fmdl_hk_part3",
    )?;
    state.install_mid(
        hooks_ext,
        fmdl.hand_cap,
        hooks::mid_fmdl_hand_cap,
        ORE_MIDHOOK_NONE,
        "fmdl_hk_hand_cap",
    )?;
    state.install_mid(
        hooks_ext,
        fmdl.naked_hand,
        hooks::mid_fmdl_naked_hand,
        ORE_MIDHOOK_NONE,
        "fmdl_hk_naked_hand",
    )?;
    state.install_mid(
        hooks_ext,
        fmdl.part4,
        hooks::mid_fmdl_part4,
        ORE_MIDHOOK_NONE,
        "fmdl_hk_part4",
    )?;
    state.install_mid(
        hooks_ext,
        fmdl.part5_thigh,
        hooks::mid_fmdl_part5_thigh,
        ORE_MIDHOOK_NONE,
        "fmdl_hk_part5_thigh",
    )?;

    state.install_detour(
        host,
        fmdl.fn_save_edit_team_id,
        hooks::hk_save_edit_team_id as *const () as u64,
        &ORIG_SAVE_EDIT_TEAM_ID,
        "fn_save_edit_team_id",
    )?;
    state.install_detour(
        host,
        fmdl.body_build,
        hooks::hk_body_build as *const () as u64,
        &ORIG_BODY_BUILD,
        "fmdl_hk_body_build",
    )?;
    state.install_detour(
        host,
        fmdl.body_render,
        hooks::hk_body_render as *const () as u64,
        &ORIG_BODY_RENDER,
        "fmdl_hk_body_render",
    )?;

    state.install_detour(
        host,
        fmdl.fn_hash_cstr1,
        hooks::hk_hash_cstr1 as *const () as u64,
        &ORIG_HASH_CSTR1,
        "fn_hash_cstr1",
    )?;
    if fn_hash_cstr2 != fmdl.fn_hash_cstr1 {
        state.install_detour(
            host,
            fn_hash_cstr2,
            hooks::hk_hash_cstr2 as *const () as u64,
            &ORIG_HASH_CSTR2,
            "fn_hash_cstr2",
        )?;
    }

    Ok(())
}

fn install_bsm(
    hooks_ext: HooksExtRef<'_>,
    bsm: &BsmAddresses,
    state: &mut PluginState,
) -> Result<(), &'static str> {
    if let Some(thigh_hk) = bsm.thigh_bsm_hk {
        state.install_mid(
            hooks_ext,
            thigh_hk,
            hooks::mid_thigh_bsm,
            ORE_MIDHOOK_NONE,
            "thigh_bsm_hk",
        )?;
    }
    if let Some(head_hk) = bsm.head_bsm_hk {
        state.install_mid(
            hooks_ext,
            head_hk,
            hooks::mid_head_bsm,
            ORE_MIDHOOK_SKIP_STOLEN,
            "head_bsm_hk",
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ffi::c_void;
    use ore_plugin_abi::OreMidContext;
    use ore_plugin_abi::test_support::MockHost;
    use std::sync::atomic::Ordering;

    fn empty_mid_context() -> OreMidContext {
        OreMidContext {
            xmm: [0u128; 16],
            rax: 0,
            rbx: 0,
            rcx: 0,
            rdx: 0,
            rsi: 0,
            rdi: 0,
            rbp: 0,
            rsp: 0,
            r8: 0,
            r9: 0,
            r10: 0,
            r11: 0,
            r12: 0,
            r13: 0,
            r14: 0,
            r15: 0,
            rflags: 0,
            rip: 0,
            flags: 0,
            _pad: 0,
            _reserved: 0,
        }
    }

    #[test]
    fn abi_version_is_2() {
        assert_eq!(ore_plugin_abi_version(), 2);
    }

    #[test]
    fn init_disabled_via_ini_and_shutdown_cleanly() {
        let _guard = crate::game::TEST_HOST_LOCK.lock().expect("test lock");

        let mut mock = MockHost::new("Z:\\decoy_sider_dir");
        mock.set_plugin_dir(r"D:\Mods\body_hook");
        mock.set_ini("body_hook.ini", "body_hook", "fmdl_loader", "0");
        mock.set_ini("body_hook.ini", "body_hook", "bsm_loader", "0");
        mock.set_ini("body_hook.ini", "body_hook", "shirtless_celebration", "0");
        // SAFETY: `mock.as_ptr()` is valid for the duration of this test.
        assert_eq!(unsafe { ore_plugin_init(mock.as_ptr()) }, 1);
        assert!(
            mock.logs()
                .iter()
                .any(|(_, m)| m.contains("loaded config") && m.contains("body_hook.ini")),
            "logs: {:?}",
            mock.logs()
        );
        ore_plugin_shutdown();
    }

    #[test]
    fn init_requires_hooks_v1_when_features_enabled() {
        let _guard = crate::game::TEST_HOST_LOCK.lock().expect("test lock");
        let mock = MockHost::new("Z:\\nonexistent_body_hook_test");
        // `MockHost` does not expose live process `ore.hooks.v1` detours, so init refuses cleanly.
        // SAFETY: `mock.as_ptr()` is valid for this test.
        assert_eq!(unsafe { ore_plugin_init(mock.as_ptr()) }, 0);
        assert!(
            mock.logs().iter().any(|(_, m)| m.contains("ore.hooks.v1")),
            "logs: {:?}",
            mock.logs()
        );
    }

    #[test]
    fn mid_callbacks_update_edit_mode_and_head_slot() {
        let _guard = crate::game::TEST_HOST_LOCK.lock().expect("test lock");
        game::EDIT_MODE.store(false, Ordering::Release);

        let mut ctx = empty_mid_context();
        // SAFETY: valid `&mut OreMidContext` pointer passed for unit test.
        unsafe { hooks::mid_fmdl_edit_enter(&mut ctx, core::ptr::null_mut::<c_void>()) };
        assert!(game::EDIT_MODE.load(Ordering::Acquire));
        // SAFETY: valid `&mut OreMidContext` pointer passed for unit test.
        unsafe { hooks::mid_fmdl_edit_exit(&mut ctx, core::ptr::null_mut::<c_void>()) };
        assert!(!game::EDIT_MODE.load(Ordering::Acquire));

        // Verify `mid_head_bsm` writes `ctx.rax` into `[ctx.rsp + 0x20]` before calling `cb_head_bsm`.
        let mut fake_stack = [0u64; 8];
        ctx.rsp = fake_stack.as_mut_ptr() as u64;
        ctx.rax = 0x1234_5678_9ABC_DEF0;
        ctx.rbp = 0;
        // SAFETY: `ctx.rsp + 0x20` points to `fake_stack[4]`.
        unsafe { hooks::mid_head_bsm(&mut ctx, core::ptr::null_mut::<c_void>()) };
        assert_eq!(fake_stack[4], 0x1234_5678_9ABC_DEF0);
    }
}
