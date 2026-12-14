# Minimal `shirtless` LiveCPK Root

Companion LiveCPK root required by [`body_hook`](../../README.md) when shirtless celebrations are enabled (`shirtless_celebration = 1`), unless players already have custom shirtless files under `Asset/model/character/face/real/<id>/` or another LiveCPK root above it supplies `parts/{naked,torso,undershirt}/`.

## Why It Is Needed

Vanilla PES2021 ships only Neymar's hardcoded shirtless body/texture assets. This base root provides the shared multi-skin-tone models and textures (`1..6`) so **every player** renders with matching body and hand skin tones during naked or undershirt celebrations before/without per-player customization:

1. `Asset/model/character/parts/naked/` — shared `shirtless_body.fmdl`, 6 skin-tone `naked_{1..6}_bsm.ftex` body textures, and `naked_han{1..6}_{l,r}.fmdl` naked hand meshes.
2. `Asset/model/character/parts/torso/` — 6 skin-tone `torso_{1..6}_bsm.ftex`, fallback `torso_bsm.ftex`, and `torso_han{1..6}_{l,r}.fmdl` hand meshes for undershirt mode.
3. `Asset/model/character/parts/undershirt/` — shared `undershirt.fmdl`, `shirt_prop.fmdl`, `shirt_prop.skl`, and `undershirt_{bsm,nrm,srm}.ftex` textures.
4. `Asset/model/character/parts/shirtless/{shorts,lower}/` — isolated `pants_{001..016}.fmdl` shorts plus companion `pants_*_sub.fmdl` waistband/pelvis meshes, `socks_*.fmdl`, `tights_*.fmdl`, and split-UV Konami `thigh_*.fmdl` kept separate from normal match `uniform/nocloth/` and `common_package.fpk` assets. This prevents waist/hip gaps with body mods (`PRDX`, `Body Global`, etc.) while preserving `thigh_bsm.ftex` leg tattoos, activating automatically when:
   - the global shirtless model (`naked` or `undershirt`) is loaded for a scorer (and `shirtless_konami_shorts = 1`, the default), or
   - a player's `body.ini` explicitly sets `preserve_konami_shorts = 1`.

Per-player files in `Asset/model/character/face/real/<id>/` automatically take priority over these defaults whenever present.

## Setup

1. Copy `livecpk/shirtless` to `<sider_dir>\livecpk\shirtless`.
2. Add to `sider.ini` / `ore.ini`:

```ini
cpk.root = ".\livecpk\shirtless"
```

## Contents (77 Files, 21.50 MiB)

### `parts/naked/` (19 files)
- `Asset/model/character/parts/naked/scenes/#Win/shirtless_body.fmdl`
- `Asset/model/character/parts/naked/scenes/#Win/naked_han{1..6}_l.fmdl`
- `Asset/model/character/parts/naked/scenes/#Win/naked_han{1..6}_r.fmdl`
- `Asset/model/character/parts/naked/sourceimages/#windx11/naked_{1..6}_bsm.ftex`

### `parts/torso/` (19 files)
- `Asset/model/character/parts/torso/scenes/#Win/torso_han{1..6}_l.fmdl`
- `Asset/model/character/parts/torso/scenes/#Win/torso_han{1..6}_r.fmdl`
- `Asset/model/character/parts/torso/sourceimages/#windx11/torso_{1..6}_bsm.ftex`
- `Asset/model/character/parts/torso/sourceimages/#windx11/torso_bsm.ftex`

### `parts/undershirt/` (6 files)
- `Asset/model/character/parts/undershirt/scenes/#Win/shirt_prop.fmdl`
- `Asset/model/character/parts/undershirt/scenes/#Win/undershirt.fmdl`
- `Asset/model/character/parts/undershirt/scenes/shirt_prop.skl`
- `Asset/model/character/parts/undershirt/sourceimages/#windx11/undershirt_bsm.ftex`
- `Asset/model/character/parts/undershirt/sourceimages/#windx11/undershirt_nrm.ftex`
- `Asset/model/character/parts/undershirt/sourceimages/#windx11/undershirt_srm.ftex`

### `parts/shirtless/shorts/` (16 files)
- `Asset/model/character/parts/shirtless/shorts/#Win/pants_{001..016}.fmdl`

### `parts/shirtless/lower/` (17 files)
- `Asset/model/character/parts/shirtless/lower/#Win/pants_{in,out,out_tight,out_inner}_sub.fmdl`
- `Asset/model/character/parts/shirtless/lower/#Win/socks_{long,middle,noguard,short}.fmdl`
- `Asset/model/character/parts/shirtless/lower/#Win/thigh_{long,middle,short}{,_classic}.fmdl`
- `Asset/model/character/parts/shirtless/lower/#Win/tights_{long,middle,short}.fmdl`

> Note: `Asset/` is gitignored from source history (`plugins/body_hook/.gitignore`) and populated locally / packaged into binary release archives alongside `body_hook.dll`.
