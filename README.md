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

## Bundled LiveCPK Roots (`leg-uv`, `shirtless`)

### `leg-uv`

Per-player `thigh_bsm.ftex` leg tattoos require split left/right thigh UVs and matching default thigh textures (bundled cleanly without unpack tools or extra folders in [`livecpk/leg-uv/`](livecpk/leg-uv/README.md)):

1. Copy `livecpk/leg-uv` to `<sider_dir>\livecpk\leg-uv`.
2. Add to `sider.ini` / `ore.ini`:

```ini
cpk.root = ".\livecpk\leg-uv"
```

Place it above any vanilla/unmodified `common_package.fpk` (or omit it only if another body-mod `cpk.root` above it already provides split leg UVs and remapped `thigh_{1..6}_bsm.ftex`).

### `shirtless`

Shirtless celebrations (`shirtless_celebration = 1`) use the shared 6-skin-tone base body, hand, torso, and undershirt models/textures in [`livecpk/shirtless/`](livecpk/shirtless/README.md) for any player without custom shirtless files in `face/real/<id>/`:

1. Copy `livecpk/shirtless` to `<sider_dir>\livecpk\shirtless`.
2. Add to `sider.ini` / `ore.ini`:

```ini
cpk.root = ".\livecpk\shirtless"
```

## Optional Configuration (`body_hook.ini`)

Place `body_hook.ini` in the **same directory as `body_hook.dll`** (no matter what path you set in `plugin.module`). All loaders default to enabled (`1`):

```ini
[body_hook]
fmdl_loader = 1
boots_loader = 1
glove_loader = 1
thigh_bsm = 1
head_bsm = 1
shirtless_celebration = 1
shirtless_mode = naked          ; naked | undershirt | random
shirtless_konami_shorts = 1     ; 1 = use isolated parts/shirtless/{shorts,lower} when global naked/undershirt body loads (0 = keep body-mod match shorts)
verbose = 0
; bsm_loader = 1                ; optional alias setting both thigh_bsm and head_bsm
```

## Shirtless Celebrations & Unified `face/real/<id>/` Layout

`body_hook` unlocks R3 shirtless goal celebrations across both Steam `PES2021.exe` and `FL_2027.exe`, reads each scorer's live skin tone `1..6` directly from the game's appearance state, **preserves `thigh_bsm.ftex` leg tattoos**, and ships isolated shorts (`Asset\model\character\parts\shirtless\shorts\#Win\pants_{001..016}.fmdl`) plus matching lower-body sub-meshes (`Asset\model\character\parts\shirtless\lower\#Win\`) inside [`livecpk/shirtless/`](livecpk/shirtless/README.md) away from normal match `uniform/nocloth/` and `common_package.fpk` assets. Those isolated shorts and lower-body meshes activate together in two cases:

1. A **global shirtless model** (`naked` or `undershirt`) was loaded for the scorer and `shirtless_konami_shorts = 1` (default).
2. A player's `body.ini` explicitly sets `preserve_konami_shorts = 1` (even when using a custom per-player `face/real/<id>/` shirtless model).

Creators can drop shirtless assets straight into the player's normal `face/real/<id>/` folder alongside face, arms, thighs, and kit files:

```text
Asset\model\character\face\real\<id>\
├── body.ini                          (optional [shirtless] overrides)
├── #Win\
│   ├── naked_body.fmdl               (optional: custom shirtless torso)
│   ├── undershirt.fmdl               (optional: custom undershirt torso)
│   ├── naked_hand_l.fmdl / _r.fmdl   (optional: custom naked hands)
│   └── undershirt_hand_l.fmdl / _r.fmdl
└── sourceimages\#windx11\
    ├── naked_bsm.ftex                (optional: torso skin + chest/arm tattoos)
    ├── undershirt_bsm.ftex           (optional: undershirt texture)
    └── torso_bsm.ftex                (optional: undershirt arm/torso skin)
```

Optional per-player `Asset\model\character\face\real\<id>\body.ini` is resolved via LiveCPK (`cpk.root`) through `ore.config.v1` and read directly with Ore's built-in INI parser:

```ini
[shirtless]
mode = naked                     ; optional: force naked | undershirt | random
skin_tone = 3                    ; optional: force 1..6 (overrides live engine tone)
preserve_konami_shorts = 1       ; optional: force isolated parts/shirtless/{shorts,lower} (or 0 to opt out)
```

When a player folder does not supply shirtless files, `body_hook` falls back via `game_file_exists` to global `Asset\model\character\parts\{naked,torso,undershirt}\` using the scorer's live skin tone `1..6`, and safely to vanilla PES2021 if shared shirtless assets are not installed.

## Companion Lua Module (`modules/body_hook.lua`)

Copy [`modules/body_hook.lua`](modules/body_hook.lua) to `<sider_dir>\modules\body_hook.lua` and enable it in `sider.ini` / `ore.ini`:

```ini
lua.module = "body_hook.lua"
```

What the companion module provides:

- **Seasonal auto-switching**: In `season` mode (default), automatically calls `body_hook.shirtless.set_mode("naked")` for Summer matches (`ctx.season == 0`) and `"undershirt"` for Winter matches (`ctx.season == 1`), resetting back to `body_hook.ini`'s default on `context_reset`.
- **Module INI persistence**: Generates and maintains `<sider_dir>\modules\body_hook.ini` separately from `plugins\body_hook.ini` (`shirtless_mode = season | naked | undershirt | random`).
- **Live Sider overlay**:
  - `[9]` / `[0]` (or Gamepad `RS` Up/Down) — select setting
  - `[-]` / `[+]` (or Gamepad `RS` Left/Right) — cycle `Shirtless Mode` or toggle `body_hook.dll` features live (`Shirtless Celebration`, `Isolated Shorts & Lower`, `FMDL Body Loader`, `Boots Loader`, `Gloves Loader`, `Leg Tattoos`, `Custom Eyes`, `Verbose Logging`). Features disabled at startup in `plugins\body_hook.ini` show `OFF (restart)`
  - `[8]` — reload `plugins\body_hook.ini` (plus cached per-player `body.ini` entries) and `modules\body_hook.ini` (Sider `Shift+R` module reload also flushes Ore's plugin INI cache automatically)

## Lua Script API (`body_hook` & `body_hook.shirtless`)

`body_hook.dll` registers `body_hook.*` directly into every Sider/Ore Lua module environment via `"ore.lua.v1"`:

- `body_hook.get_state()` — returns `{ fmdl_loader, boots_loader, glove_loader, thigh_bsm, head_bsm, shirtless, konami_shorts, verbose, shirtless_mode, has_fmdl, has_boots, has_glove, has_thigh_bsm, has_head_bsm, has_shirtless }`
- `body_hook.set_feature(name, enabled)` — toggles `"shirtless"`, `"konami_shorts"`, `"fmdl_loader"`, `"boots_loader"`, `"glove_loader"`, `"thigh_bsm"`, `"head_bsm"`, or `"verbose"` at runtime (returns `false` without enabling if the feature's hooks were not installed at boot)
- `body_hook.reload()` — clears cached per-player `body.ini` entries and reloads `plugins\body_hook.ini`
- `body_hook.shirtless.set_mode(mode)` — `"naked"`, `"undershirt"`, `"random"`, or `"default"` (reverts to `body_hook.ini`)
- `body_hook.shirtless.get_mode()` — returns current configured mode string
- `body_hook.shirtless.get_last()` — returns `{ player_id, skin_tone, mode, source, konami_shorts }` or `nil`
- `body_hook.shirtless.is_active()` — returns boolean
- `body_hook.shirtless.reload()` — alias for `body_hook.reload()`

## Migrating Legacy V4.2 `ShirtlessCelebration` Packs

Place [`tools/migrate-shirtless-pack.ps1`](tools/migrate-shirtless-pack.ps1) next to your legacy `Asset\` folder (or legacy `Shirtless Celebration` pack folder) and double-click / **Run with PowerShell** to generate `.\Shirtless\Asset\` with unified `face\real\<id>\` + `body.ini` paths.

You can also run it from PowerShell with explicit paths or `-WhatIf`:

```powershell
.\plugins\body_hook\tools\migrate-shirtless-pack.ps1 -Source "path\to\Shirtless Celebration" -Destination "E:\PES21 Sider\livecpk\Shirtless" -WhatIf
```

