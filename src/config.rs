//! Configuration loader for the `body_hook` native Ore plugin.
//!
//! Depends strictly on the host's `"ore.config.v1"` extension, which resolves `body_hook.ini`
//! exclusively inside the `body_hook.dll` directory.

use ore_plugin_abi::sdk::ConfigExtRef;
use std::path::PathBuf;

const INI_FILE: &str = "body_hook.ini";
const INI_SECTION: &str = "body_hook";

/// Configured body mode for shirtless goal celebrations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShirtlessMode {
    #[default]
    Naked,
    Undershirt,
    Random,
}

impl ShirtlessMode {
    /// Parses `"naked"`, `"undershirt"`, or `"random"` (case-insensitive).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "naked" => Some(Self::Naked),
            "undershirt" => Some(Self::Undershirt),
            "random" => Some(Self::Random),
            _ => None,
        }
    }

    /// Canonical lowercase Lua/INI representation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Naked => "naked",
            Self::Undershirt => "undershirt",
            Self::Random => "random",
        }
    }
}

/// Runtime feature toggles matching `PES21_Hook` V2 (`fmdlLoader` + `bsmLoader`) plus shirtless support.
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
    /// Enable shirtless celebration unlock, live skin-tone routing, and per-player torso overrides.
    pub shirtless_celebration: bool,
    /// Default shirtless celebration mode (`naked`, `undershirt`, or `random`).
    pub shirtless_mode: ShirtlessMode,
    /// Preserve Neymar (`40352`) native celebration unless custom files exist in `face/real/40352/`.
    pub shirtless_neymar_native: bool,
    /// Opt-in Konami `pants.fmdl` fallback during shirtless celebration (disabled by default to preserve leg tattoos).
    pub shirtless_konami_shorts: bool,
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
            shirtless_celebration: true,
            shirtless_mode: ShirtlessMode::Naked,
            shirtless_neymar_native: true,
            shirtless_konami_shorts: true,
            verbose: false,
        }
    }
}

/// Strips inline `;` / `#` comments and surrounding whitespace or quotes from an INI value.
pub(crate) fn strip_ini_comment(raw: &str) -> &str {
    raw.split([';', '#'])
        .next()
        .unwrap_or(raw)
        .trim_matches([' ', '\t', '\r', '\n', '"', '\''])
}

pub(crate) fn parse_bool(val: &str) -> Option<bool> {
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
    load_config_at(cfg_ext, INI_FILE)
}

/// Reloads `body_hook.ini` from an explicit or DLL-adjacent path at runtime (post-init).
pub fn reload_config(cfg_ext: ConfigExtRef<'_>) -> PluginConfig {
    if let Some(dir) = cfg_ext.module_dir(crate::ore_plugin_abi_version as *const () as u64) {
        let abs = PathBuf::from(dir).join(INI_FILE);
        let abs_str = abs.to_string_lossy().into_owned();
        return load_config_at(cfg_ext, &abs_str).0;
    }
    load_config_at(cfg_ext, INI_FILE).0
}

fn load_config_at(cfg_ext: ConfigExtRef<'_>, ini_spec: &str) -> (PluginConfig, Option<PathBuf>) {
    let mut cfg = PluginConfig::default();
    let mut any_found = false;

    let mut read_raw = |key: &str| -> Option<String> {
        let raw = cfg_ext.read_ini_str(ini_spec, INI_SECTION, key)?;
        any_found = true;
        Some(strip_ini_comment(&raw).to_string())
    };

    if let Some(v) = read_raw("fmdl_loader").and_then(|s| parse_bool(&s)) {
        cfg.fmdl_loader = v;
    }
    if let Some(v) = read_raw("boots_loader").and_then(|s| parse_bool(&s)) {
        cfg.boots_loader = v;
    }
    if let Some(v) = read_raw("glove_loader").and_then(|s| parse_bool(&s)) {
        cfg.glove_loader = v;
    }
    if let Some(v) = read_raw("bsm_loader").and_then(|s| parse_bool(&s)) {
        cfg.thigh_bsm = v;
        cfg.head_bsm = v;
    }
    if let Some(v) = read_raw("thigh_bsm").and_then(|s| parse_bool(&s)) {
        cfg.thigh_bsm = v;
    }
    if let Some(v) = read_raw("head_bsm").and_then(|s| parse_bool(&s)) {
        cfg.head_bsm = v;
    }
    if let Some(v) = read_raw("shirtless_celebration").and_then(|s| parse_bool(&s)) {
        cfg.shirtless_celebration = v;
    }
    if let Some(v) = read_raw("shirtless_mode").and_then(|s| ShirtlessMode::parse(&s)) {
        cfg.shirtless_mode = v;
    }
    if let Some(v) = read_raw("shirtless_neymar_native").and_then(|s| parse_bool(&s)) {
        cfg.shirtless_neymar_native = v;
    }
    if let Some(v) = read_raw("shirtless_konami_shorts")
        .or_else(|| read_raw("shirtless_preserve_konami_shorts"))
        .and_then(|s| parse_bool(&s))
    {
        cfg.shirtless_konami_shorts = v;
    }
    if let Some(v) = read_raw("verbose").and_then(|s| parse_bool(&s)) {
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
        assert!(cfg.shirtless_celebration);
        assert_eq!(cfg.shirtless_mode, ShirtlessMode::Naked);
        assert!(cfg.shirtless_neymar_native);
        assert!(cfg.shirtless_konami_shorts);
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
        mock.set_ini("body_hook.ini", "body_hook", "shirtless_celebration", "1");
        mock.set_ini(
            "body_hook.ini",
            "body_hook",
            "shirtless_mode",
            "undershirt ; naked | undershirt | random",
        );
        mock.set_ini("body_hook.ini", "body_hook", "shirtless_neymar_native", "no # override");
        mock.set_ini(
            "body_hook.ini",
            "body_hook",
            "shirtless_konami_shorts",
            "0 ; opt out globally",
        );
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
        assert!(cfg.shirtless_celebration);
        assert_eq!(cfg.shirtless_mode, ShirtlessMode::Undershirt);
        assert!(!cfg.shirtless_neymar_native);
        assert!(!cfg.shirtless_konami_shorts);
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
