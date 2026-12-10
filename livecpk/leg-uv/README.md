# Minimal `leg-uv` LiveCPK Root

Companion LiveCPK root required by [`body_hook`](../../README.md) when loading per-player leg tattoos (`thigh_bsm = 1`), unless another body mod above it in `cpk.root` already supplies split left/right leg UVs.

## Why It Is Needed

Vanilla PES2021 thigh meshes mirror left and right legs onto overlapping UV coordinates. `thigh_bsm.ftex` leg tattoos expect a **split two-half UV layout** (`R` leg in `U [0.011, 0.495]`, `L` leg in `U [0.504, 0.989]`):

1. `Asset/model/character/#Win/common_package.fpk` — re-unwrapped default `thigh_{long,middle,short}.fmdl` models using split left/right leg UVs.
2. `Asset/model/character/common/sourceimages/#windx11/thigh_{1..6}_bsm.ftex` & `thigh_{nrm,srm,trm}.ftex` — matching remapped base skin/normal/specular/translucent thigh textures so players without a custom `thigh_bsm.ftex` render cleanly on the split-UV mesh.

## Contents (10 Files, 19.71 MiB)

- `Asset/model/character/#Win/common_package.fpk`
- `Asset/model/character/common/sourceimages/#windx11/thigh_1_bsm.ftex`
- `Asset/model/character/common/sourceimages/#windx11/thigh_2_bsm.ftex`
- `Asset/model/character/common/sourceimages/#windx11/thigh_3_bsm.ftex`
- `Asset/model/character/common/sourceimages/#windx11/thigh_4_bsm.ftex`
- `Asset/model/character/common/sourceimages/#windx11/thigh_5_bsm.ftex`
- `Asset/model/character/common/sourceimages/#windx11/thigh_6_bsm.ftex`
- `Asset/model/character/common/sourceimages/#windx11/thigh_nrm.ftex`
- `Asset/model/character/common/sourceimages/#windx11/thigh_srm.ftex`
- `Asset/model/character/common/sourceimages/#windx11/thigh_trm.ftex`

> Note: `Asset/` is gitignored from source history (`plugins/body_hook/.gitignore`) and populated locally / packaged into binary release archives alongside `body_hook.dll`.
