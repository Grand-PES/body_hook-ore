//! Configuration loader for the `body_hook` native Ore plugin.
//!
//! Depends strictly on the host's `"ore.config.v1"` extension, which resolves `body_hook.ini`
//! exclusively inside the `body_hook.dll` directory.

use ore_plugin_abi::sdk::ConfigExtRef;
use std::path::PathBuf;

const INI_FILE: &str = "body_hook.ini";
const INI_SECTION: &str = "body_hook";

/// Runtime feature toggles matching `PES21_Hook` V2 (`fmdlLoader` + `bsmLoader`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PluginConfig {
    /// Enable per-player/per-team `.fmdl` body part redirection and uniform/nocloth regex rewriting.
    pub fmdl_loader: bool,
    /// Enable per-player boots `.fpk` probing (subset of `fmdl_loader`).
    pub boots_loader: bool,
    /// Enable per-player glove `.fpk` probing (subset of `fmdl_loader`).
    pub glove_loader: bool,
    /// Enable per-player `sourceimages/thigh_bsm.ftex` substitution.
    pub thigh_bsm: bool,
    /// Enable per-player `sourceimages/eye_bsm.ftex` substitution.
    pub head_bsm: bool,
    /// Log redirected asset paths at INFO level without enabling sider's global debug bitmask.
    pub verbose: bool,
}

impl Default for PluginConfig {
    fn default() -> Self {
        Self {
            fmdl_loader: true,
            boots_loader: true,
            glove_loader: true,
            thigh_bsm: true,
            head_bsm: true,
            verbose: false,
        }
    }
}

fn parse_bool(val: &str) -> Option<bool> {
    match val.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Loads `body_hook.ini` via `"ore.config.v1"`, querying each key at most once.
///
/// Returns `(config, Some(display_path))` when at least one key was found in `[body_hook]`, or
/// `(PluginConfig::default(), None)` when no `body_hook.ini` keys are present.
pub fn load_config(cfg_ext: ConfigExtRef<'_>) -> (PluginConfig, Option<PathBuf>) {
    let mut cfg = PluginConfig::default();
    let mut any_found = false;

    let mut read_key = |key: &str| -> Option<bool> {
        let raw = cfg_ext.read_ini_str(INI_FILE, INI_SECTION, key)?;
        any_found = true;
        parse_bool(&raw)
    };

    if let Some(v) = read_key("fmdl_loader") {
        cfg.fmdl_loader = v;
    }
    if let Some(v) = read_key("boots_loader") {
        cfg.boots_loader = v;
    }
    if let Some(v) = read_key("glove_loader") {
        cfg.glove_loader = v;
    }
    if let Some(v) = read_key("bsm_loader") {
        cfg.thigh_bsm = v;
        cfg.head_bsm = v;
    }
    if let Some(v) = read_key("thigh_bsm") {
        cfg.thigh_bsm = v;
    }
    if let Some(v) = read_key("head_bsm") {
        cfg.head_bsm = v;
    }
    if let Some(v) = read_key("verbose") {
        cfg.verbose = v;
    }

    if !any_found {
        return (cfg, None);
    }

    let display_path = cfg_ext
        .plugin_dir()
        .or_else(|| cfg_ext.module_dir(crate::ore_plugin_abi_version as *const () as u64))
        .map(|d| PathBuf::from(d).join(INI_FILE))
        .unwrap_or_else(|| PathBuf::from(INI_FILE));

    (cfg, Some(display_path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn defaults_all_enabled() {
        let cfg = PluginConfig::default();
        assert!(cfg.fmdl_loader);
        assert!(cfg.boots_loader);
        assert!(cfg.glove_loader);
        assert!(cfg.thigh_bsm);
        assert!(cfg.head_bsm);
        assert!(!cfg.verbose);
    }

    #[test]
    fn load_config_reads_via_config_v1_with_override_precedence() {
        let mut mock = ore_plugin_abi::test_support::MockHost::new(r"C:\PES2021");
        mock.set_plugin_dir(r"D:\CustomMods\body_hook");
        mock.set_ini("body_hook.ini", "body_hook", "fmdl_loader", "1");
        mock.set_ini("body_hook.ini", "body_hook", "boots_loader", "off");
        mock.set_ini("body_hook.ini", "body_hook", "bsm_loader", "0");
        mock.set_ini("body_hook.ini", "body_hook", "head_bsm", "yes");
        mock.set_ini("body_hook.ini", "body_hook", "verbose", "true");

        let cfg_ext = mock.host_ref().config_v1().expect("ore.config.v1");
        let (cfg, path) = load_config(cfg_ext);
        assert_eq!(
            path,
            Some(Path::new(r"D:\CustomMods\body_hook").join("body_hook.ini"))
        );
        assert!(cfg.fmdl_loader);
        assert!(!cfg.boots_loader);
        assert!(cfg.glove_loader);
        assert!(!cfg.thigh_bsm);
        assert!(cfg.head_bsm);
        assert!(cfg.verbose);
    }

    #[test]
    fn load_config_returns_defaults_when_ini_absent() {
        let mock = ore_plugin_abi::test_support::MockHost::new(r"C:\PES2021");
        let cfg_ext = mock.host_ref().config_v1().expect("ore.config.v1");
        let (cfg, path) = load_config(cfg_ext);
        assert_eq!(cfg, PluginConfig::default());
        assert!(path.is_none());
    }
}
