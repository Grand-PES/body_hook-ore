# body_hook

Native Ore (`ore-plugin-abi` v2 + `ore.hooks.v1` / `ore.scan.v1` / `ore.config.v1`) plugin reimplementing the PES2021 `PES21_Hook` mod (per-player `.fmdl` body parts, boots, gloves, naked hands, `thigh_bsm.ftex`, and `eye_bsm.ftex` loaders) without UPX packing, `dinput8.dll` proxying, hardcoded executable name checks, or per-plugin relay allocators.

## Building

```powershell
cargo build --release --manifest-path plugins/body_hook/Cargo.toml
```

Output DLL: `plugins/body_hook/target/x86_64-pc-windows-msvc/release/body_hook.dll`

## Enabling in `sider.ini` / `ore.ini`

Copy `body_hook.dll` to `<sider_dir>\plugins\body_hook.dll` and add to `sider.ini` inside `[sider]`:

```ini
plugin.module = "body_hook.dll"
```

## Bundled LiveCPK Root (`leg-uv`)

Per-player `thigh_bsm.ftex` leg tattoos require split left/right thigh UVs and matching default thigh textures (bundled cleanly without unpack tools or extra folders in [`livecpk/leg-uv/`](livecpk/leg-uv/README.md)):

1. Copy `livecpk/leg-uv` to `<sider_dir>\livecpk\leg-uv`.
2. Add to `sider.ini` / `ore.ini`:

```ini
cpk.root = ".\livecpk\leg-uv"
```

Place it above any vanilla/unmodified `common_package.fpk` (or omit it only if another body-mod `cpk.root` above it already provides split leg UVs and remapped `thigh_{1..6}_bsm.ftex`).

## Optional Configuration (`body_hook.ini`)

Place `body_hook.ini` in the **same directory as `body_hook.dll`** (no matter what path you set in `plugin.module`). All loaders default to enabled (`1`):

```ini
[body_hook]
fmdl_loader = 1
boots_loader = 1
glove_loader = 1
thigh_bsm = 1
head_bsm = 1
verbose = 0
; bsm_loader = 1  ; optional alias setting both thigh_bsm and head_bsm
```
