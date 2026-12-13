//! Executable pattern specifications and address resolution via [`HostRef`].
//!
//! All 32 signatures were extracted from `PES21_Hook` V2 and verified against both Steam
//! `PES2021.exe` and `FL27/FL_2027.exe`. Note that `fn_release_resource` wildcards two internal
//! `E8` call displacements so the signature matches both game executables identically.

use crate::config::PluginConfig;
use ore_plugin_abi::sdk::{HostRef, ScanUniqueResult};

/// A masked byte pattern plus an offset from the match address to the target function/site.
#[derive(Debug, Clone, Copy)]
pub struct PatternSpec {
    pub name: &'static str,
    pub bytes: &'static [u8],
    pub mask: &'static [u8],
    pub offset: isize,
}

macro_rules! pat {
    ($name:expr, $bytes:expr, $mask:expr, $offset:expr) => {
        PatternSpec {
            name: $name,
            bytes: $bytes,
            mask: $mask,
            offset: $offset,
        }
    };
}

// ---------------------------------------------------------------------------
// Core engine helpers & IRenderFeature patterns
// ---------------------------------------------------------------------------

pub const PAT_MAKE_FILE_PATH: PatternSpec = pat!(
    "fn_make_file_path",
    &[
        0x48, 0x89, 0x5C, 0x24, 0x48, 0x48, 0x89, 0x6C, 0x24, 0x50, 0x48, 0x89, 0x74, 0x24, 0x58,
        0x41, 0x8B, 0xF0, 0x48, 0x8B, 0xEA, 0x48, 0x8B, 0xD9, 0x33, 0xFF, 0x48, 0x89, 0x39, 0x8D,
        0x57, 0x08, 0xB9, 0xA8, 0x00, 0x00, 0x00, 0x41, 0xB8, 0x01, 0x00, 0x01, 0x00, 0xE8,
    ],
    b"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
    -0x0F
);

pub const PAT_FILE_EXISTS: PatternSpec = pat!(
    "fn_file_exists",
    &[
        0x48, 0x89, 0x9C, 0x24, 0x80, 0x00, 0x00, 0x00, 0x48, 0x8B, 0xD9, 0x48, 0x8D, 0x4C, 0x24,
        0x30,
    ],
    b"xxxxxxxxxxxxxxxx",
    -0x0F
);

pub const PAT_HASH_CSTR: PatternSpec = pat!(
    "fn_hash_cstr",
    &[
        0x48, 0x33, 0xC4, 0x48, 0x89, 0x44, 0x24, 0x70, 0x48, 0x8B, 0xDA, 0x48, 0x8B, 0xF9, 0x48,
        0x8D, 0x4C, 0x24,
    ],
    b"xxxxxxxxxxxxxxxxxx",
    -0x21
);

pub const PAT_LOAD_TEX_RESOURCE: PatternSpec = pat!(
    "fn_load_tex_resource",
    &[
        0x4A, 0x8B, 0x54, 0x2B, 0xB8, 0x48, 0x8D, 0x4D, 0xD0, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x90,
        0x48, 0x8B, 0xD0, 0x48, 0x8D, 0x4C, 0x24, 0x68, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x90, 0x48,
        0x8B, 0x10, 0x48, 0x8D, 0x4C, 0x24, 0x40,
    ],
    b"xxxxxxxxxx????xxxxxxxxxx????xxxxxxxxx",
    23
);

pub const PAT_RELEASE_RESOURCE: PatternSpec = pat!(
    "fn_release_resource",
    &[
        0x48, 0x89, 0x5C, 0x24, 0x08, 0x57, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0xDA, 0x48, 0x8B,
        0xF9, 0x48, 0x85, 0xD2, 0x74, 0x09, 0x48, 0x8D, 0x4A, 0x08, 0xE8, 0x00, 0x00, 0x00, 0x00,
        0x48, 0x8B, 0xD3, 0x48, 0x8B, 0xCF, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x48, 0x8B, 0xD8, 0x48,
        0x85, 0xC0, 0x74, 0x17, 0x48, 0x8D, 0x48, 0x08, 0xE8,
    ],
    b"xxxxxxxxxxxxxxxxxxxxxxxxxx????xxxxxxx????xxxxxxxxxxxxx",
    0
);

pub const PAT_IRENDER_HK1: PatternSpec = pat!(
    "irender_hk1",
    &[
        0x48, 0x8B, 0x10, 0x48, 0x8D, 0x8F, 0xE0, 0x04, 0x00, 0x00, 0xE8,
    ],
    b"xxxxxxxxxxx",
    3
);

pub const PAT_IRENDER_HK2: PatternSpec = pat!(
    "irender_hk2",
    &[
        0x3C, 0x01, 0x0F, 0x85, 0x84, 0x09, 0x00, 0x00, 0x0F, 0xB6, 0x83, 0x28,
    ],
    b"xxxxxxxxxxxx",
    -0x0C
);

pub const PAT_IRENDER_HK3: PatternSpec = pat!(
    "irender_hk3",
    &[
        0x0F, 0xB6, 0x84, 0x3A, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x8C, 0x82, 0x00, 0x00, 0x00, 0x00,
        0x48, 0x03, 0xCA, 0xFF, 0xE1, 0x45, 0x8B, 0xCD, 0x4C, 0x8B, 0x43, 0x08, 0x48, 0x8D, 0x54,
        0x24, 0x20, 0x48,
    ],
    b"xxxx????xxx????xxxxxxxxxxxxxxxxxx",
    0x0F
);

pub const PAT_IRENDER_HK4_FILL_PATH: PatternSpec = pat!(
    "irender_hk4_fill_path",
    &[
        0x40, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x48, 0xC7, 0x44, 0x24, 0x20, 0xFE, 0xFF, 0xFF, 0xFF,
        0x48, 0x8B, 0xD9, 0x48, 0x8B, 0x41, 0x78, 0x48, 0x89, 0x44, 0x24, 0x40, 0xF6, 0x40, 0x14,
        0x01,
    ],
    b"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
    0
);

// ---------------------------------------------------------------------------
// FmdlLoader patterns
// ---------------------------------------------------------------------------

pub const PAT_CALLSITE_HASH_GETTER1: PatternSpec = pat!(
    "callsite_hash_getter1",
    &[
        0xE8, 0x00, 0x00, 0x00, 0x00, 0x90, 0xC7, 0x47, 0x20, 0x00, 0x00, 0x00, 0x00, 0x48, 0x8B,
        0xCB, 0xE8,
    ],
    b"x????xxxxxxxxxxxx",
    0
);

pub const PAT_CALLSITE_LOAD_FMDL: PatternSpec = pat!(
    "callsite_load_fmdl",
    &[
        0xE8, 0x00, 0x00, 0x00, 0x00, 0x90, 0x48, 0x8B, 0x0B, 0x48, 0x83, 0xC1, 0x18, 0x48,
    ],
    b"x????xxxxxxxxx",
    0
);

pub const PAT_CALLSITE_GET_MATCH_MGR: PatternSpec = pat!(
    "callsite_get_match_mgr",
    &[
        0x4C, 0x8B, 0x48, 0x48, 0x41, 0x8B, 0x81, 0x9C, 0x78, 0x83, 0x01, 0x85, 0x00, 0x0F, 0x85,
    ],
    b"xxxxxxxxxxxx?xx",
    -5
);

pub const PAT_CALLSITE_GET_DB_MGR: PatternSpec = pat!(
    "callsite_get_db_mgr",
    &[
        0xE8, 0x00, 0x00, 0x00, 0x00, 0x48, 0x83, 0x78, 0x58, 0x00, 0x74, 0x1A, 0x48, 0x8B, 0x8B,
        0xD8, 0x00, 0x00, 0x00, 0x48, 0x8D, 0x54, 0x24, 0x30,
    ],
    b"x????xxxxxxxxxxxxxxxxxxx",
    0
);

pub const PAT_SAVE_EDIT_TEAM_ID: PatternSpec = pat!(
    "fn_save_edit_team_id",
    &[
        0x44, 0x89, 0x44, 0x24, 0x18, 0x55, 0x56, 0x57, 0x48, 0x83, 0xEC, 0x30, 0x48, 0xC7, 0x44,
        0x24, 0x20, 0xFE, 0xFF, 0xFF, 0xFF, 0x48, 0x89, 0x5C, 0x24, 0x68, 0x48,
    ],
    b"xxxxxxxxxxxxxxxxxxxxxxxxxxx",
    0
);

pub const PAT_FMDL_EDIT_ENTER: PatternSpec = pat!(
    "fmdl_edit_enter",
    &[
        0x48, 0x8B, 0x4B, 0x58, 0x48, 0x8B, 0x01, 0xFF, 0x50, 0x10, 0x48, 0x8B, 0xCB,
    ],
    b"xxxxxxxxxxxxx",
    0
);

pub const PAT_FMDL_GET_EDIT_PLAYER: PatternSpec = pat!(
    "fmdl_get_edit_player",
    &[
        0x48, 0x8D, 0x55, 0xC0, 0x48, 0x8B, 0xCF, 0x41, 0xFF, 0xD0, 0xE8, 0x00, 0x00, 0x00, 0x00,
        0x48, 0x85, 0xC0, 0x74,
    ],
    b"xxxxxxxxxxx????xxxx",
    10
);

pub const PAT_FMDL_BOOTS: PatternSpec = pat!(
    "fmdl_hk_boots",
    &[
        0x48, 0x8D, 0x4C, 0x24, 0x28, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x90, 0x48, 0x8B, 0x07, 0x48,
        0x8B, 0x10, 0x48,
    ],
    b"xxxxxx????xxxxxxxx",
    0
);

pub const PAT_FMDL_GLOVE: PatternSpec = pat!(
    "fmdl_hk_glove",
    &[
        0x48, 0x8B, 0x00, 0x48, 0x8B, 0x10, 0x48, 0x8D, 0x4D, 0xB7, 0xE8,
    ],
    b"xxxxxxxxxxx",
    0
);

pub const PAT_FMDL_PART1: PatternSpec = pat!(
    "fmdl_hk_part1",
    &[
        0x48, 0x8B, 0x38, 0x48, 0x8B, 0x4D, 0xE7, 0x48, 0x85, 0xC9, 0x74
    ],
    b"xxxxxxxxxxx",
    0
);

pub const PAT_FMDL_PART2: PatternSpec = pat!(
    "fmdl_hk_part2",
    &[0x4C, 0x8B, 0x30, 0x48, 0x8B, 0x4D, 0xAF, 0x48, 0x85, 0xC9],
    b"xxxxxxxxxx",
    0
);

pub const PAT_FMDL_PART3: PatternSpec = pat!(
    "fmdl_hk_part3",
    &[0x48, 0x8B, 0x18, 0x48, 0x8B, 0x4D, 0xB0, 0x48, 0x85, 0xC9],
    b"xxxxxxxxxx",
    0
);

pub const PAT_FMDL_HAND_CAP: PatternSpec = pat!(
    "fmdl_hk_hand_cap",
    &[0x49, 0x2B, 0xC5, 0x4C, 0x8D, 0x68, 0xA0, 0x0F],
    b"xxxxxxxx",
    0
);

pub const PAT_FMDL_NAKED_HAND: PatternSpec = pat!(
    "fmdl_hk_naked_hand",
    &[
        0x48, 0x8D, 0x4C, 0x24, 0x20, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x90, 0x48, 0x8B, 0x0B,
    ],
    b"xxxxxx????xxxx",
    0
);

pub const PAT_FMDL_PART4: PatternSpec = pat!(
    "fmdl_hk_part4",
    &[
        0x48, 0x8B, 0xD0, 0x48, 0x8D, 0x8D, 0x00, 0x01, 0x00, 0x00, 0xE8, 0x00, 0x00, 0x00, 0x00,
        0x90, 0x48, 0x8D, 0x8D, 0xC0,
    ],
    b"xxxxxxxxxxx????xxxxx",
    0
);

pub const PAT_FMDL_THIGH_BUILD: PatternSpec = pat!(
    "fmdl_hk_thigh_build",
    &[
        0x40, 0x57, 0x48, 0x83, 0xEC, 0x30, 0x48, 0xC7, 0x44, 0x24, 0x20, 0xFE, 0xFF, 0xFF, 0xFF,
        0x48, 0x89, 0x5C, 0x24, 0x48, 0x48, 0x8B, 0xF9, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x48, 0x8D,
        0x54, 0x24, 0x40, 0x48, 0x8B, 0x08, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x90, 0x48, 0x8B, 0x10,
        0x48, 0x8D, 0x4F, 0x28,
    ],
    b"xxxxxxxxxxxxxxxxxxxxxxxx????xxxxxxxxx????xxxxxxxx",
    0
);

pub const PAT_FMDL_PART5_THIGH: PatternSpec = pat!(
    "fmdl_hk_part5_thigh",
    &[
        0x48, 0x8B, 0x30, 0x48, 0x8B, 0x4D, 0xD7, 0x48, 0x85, 0xC9, 0x74,
    ],
    b"xxxxxxxxxxx",
    0
);

pub const PAT_FMDL_BODY_BUILD: PatternSpec = pat!(
    "fmdl_hk_body_build",
    &[
        0x40, 0x57, 0x48, 0x83, 0xEC, 0x30, 0x48, 0xC7, 0x44, 0x24, 0x20, 0xFE, 0xFF, 0xFF, 0xFF,
        0x48, 0x89, 0x5C, 0x24, 0x48, 0x48, 0x8B, 0xF9, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x48, 0x8D,
        0x54, 0x24, 0x40, 0x48, 0x8B, 0x08, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x90, 0x48, 0x8B, 0x10,
        0x48, 0x8D, 0x4F, 0x30,
    ],
    b"xxxxxxxxxxxxxxxxxxxxxxxx????xxxxxxxxx????xxxxxxxx",
    0
);

pub const PAT_FMDL_BODY_RENDER: PatternSpec = pat!(
    "fmdl_hk_body_render",
    &[
        0x48, 0x8B, 0xC4, 0x55, 0x56, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57, 0x48,
        0x8D, 0xA8, 0x68, 0xFE, 0xFF, 0xFF, 0x48, 0x81, 0xEC, 0x60, 0x02, 0x00, 0x00, 0x48, 0xC7,
        0x85,
    ],
    b"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
    0
);

// ---------------------------------------------------------------------------
// BSM loader patterns
// ---------------------------------------------------------------------------

pub const PAT_THIGH_BSM_HK: PatternSpec = pat!(
    "thigh_bsm_hk",
    &[
        0x48, 0x8B, 0xC8, 0x45, 0x8B, 0x46, 0x50, 0x48, 0x8D, 0x55, 0xBF, 0xE8,
    ],
    b"xxxxxxxxxxxx",
    0x0B
);

pub const PAT_THIGH_BSM_ORIG_CALL: PatternSpec = pat!(
    "thigh_bsm_orig_call",
    &[0x41, 0x0F, 0x42, 0xC0, 0x48, 0x8B, 0x54, 0xC1, 0x58, 0x48],
    b"xxxxxxxxxx",
    -0x1B
);

pub const PAT_HEAD_BSM_HK: PatternSpec = pat!(
    "head_bsm_hk",
    &[
        0x48, 0x89, 0x44, 0x24, 0x20, 0x41, 0xB9, 0x87, 0xF6, 0x9B, 0x21, 0x41,
    ],
    b"xxxxxxxxxxxx",
    0
);

// ---------------------------------------------------------------------------
// Shirtless celebration & CriFsBinder patterns (verified on Steam & FL27)
// ---------------------------------------------------------------------------

pub const PAT_SHIRTLESS_STATUS_ID0_BOOKING: PatternSpec = pat!(
    "shirtless_status_id0_booking",
    &[
        0x41, 0xBC, 0x01, 0x00, 0x00, 0x00, 0x84, 0xDB, 0x75, 0x1F, 0x3D, 0xA0, 0x9D, 0x00, 0x00,
        0x75, 0x18, 0x8B, 0xD7, 0x49, 0x8B, 0xCD, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x32, 0xC9, 0x84,
        0xC0, 0x0F, 0xB6, 0xC9, 0x41, 0x0F, 0x44, 0xCC, 0x88, 0x4D, 0xC3,
    ],
    b"xxxxxxxxxxxxxxxxxxxxxxx????xxxxxxxxxxxxxx",
    0
);

pub const PAT_SHIRTLESS_ID_CMP_1_2: PatternSpec = pat!(
    "shirtless_id_cmp_1_2",
    &[
        0x48, 0x8B, 0xCF, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x3D, 0xA0, 0x9D, 0x00, 0x00, 0x74, 0x00,
        0xBA, 0x03, 0x00, 0x00, 0x00,
    ],
    b"xxxx????xxxxxx?xxxxx",
    0
);

pub const PAT_SHIRTLESS_ID_CMP_3: PatternSpec = pat!(
    "shirtless_id_cmp_3",
    &[
        0x48, 0x8B, 0xCE, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x3D, 0xA0, 0x9D, 0x00, 0x00, 0x0F, 0x84,
        0x00, 0x00, 0x00, 0x00, 0x48, 0x8B, 0xCE, 0xE8, 0x00, 0x00, 0x00, 0x00,
    ],
    b"xxxx????xxxxxxx????xxxx????",
    0
);

pub const PAT_SHIRTLESS_ID_CMP_4: PatternSpec = pat!(
    "shirtless_id_cmp_4",
    &[
        0xBB, 0x07, 0x00, 0x00, 0x00, 0x25, 0xFF, 0xFF, 0x0F, 0x80, 0xC6, 0x44, 0x24, 0x30, 0x00,
        0x3D, 0xA0, 0x9D, 0x00, 0x00, 0xC6, 0x44, 0x24, 0x28, 0x01, 0x8D, 0x51, 0x14,
    ],
    b"xxxxxxxxxxxxxxxxxxxxxxxxxxxx",
    0
);

pub const PAT_SHIRTLESS_CAPTURE_1_2: PatternSpec = pat!(
    "shirtless_capture_1_2",
    &[
        0xC7, 0x43, 0x0C, 0xA0, 0x9D, 0x00, 0x00, 0xEB, 0x0A, 0xC7, 0x43, 0x0C, 0xA0, 0x9D, 0x00,
        0x00, 0x45, 0x8B, 0xEF,
    ],
    b"xxxxxxxxxxxxxxxxxxx",
    0
);

pub const PAT_SHIRTLESS_APPLY_SLOTS: PatternSpec = pat!(
    "shirtless_apply_slots",
    &[
        0x49, 0x8B, 0xD7, 0x48, 0x8D, 0x4D, 0xA0, 0xE8, 0x00, 0x00, 0x00, 0x00, 0xE8, 0x00, 0x00,
        0x00, 0x00, 0x48, 0x85, 0xC0, 0x74, 0x1B,
    ],
    b"xxxxxxxx????x????xxxxx",
    0
);

pub const PAT_SHIRTLESS_MODEL_TEX_TABLES: PatternSpec = pat!(
    "shirtless_model_tex_tables",
    &[
        0x49, 0x8D, 0x5E, 0x48, 0x4C, 0x8D, 0x2D, 0x00, 0x00, 0x00, 0x00, 0x4D, 0x2B, 0xEE, 0x4C,
        0x8D, 0x25, 0x00, 0x00, 0x00, 0x00, 0x4D, 0x2B, 0xE6,
    ],
    b"xxxxxxx????xxxxxx????xxx",
    0
);

pub const PAT_SHIRTLESS_PART_DISPATCH: PatternSpec = pat!(
    "shirtless_part_dispatch",
    &[
        0x48, 0x8B, 0x1F, 0x83, 0xFE, 0x09, 0x0F, 0x85, 0x00, 0x00, 0x00, 0x00, 0x4C, 0x89, 0x64,
        0x24, 0x38,
    ],
    b"xxxxxxxx????xxxxx",
    0
);

pub const PAT_SHIRTLESS_ARM_MATERIAL: PatternSpec = pat!(
    "shirtless_arm_material",
    &[
        0x81, 0xFB, 0x46, 0x85, 0x94, 0x57, 0x75, 0x31, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x48, 0x8B,
        0xC8, 0x45, 0x8B, 0xC6, 0x48, 0x8D, 0x55, 0x00, 0xE8, 0x00, 0x00, 0x00, 0x00,
    ],
    b"xxxxxxxxx????xxxxxxxxxxx????",
    0
);

pub const PAT_SHIRTLESS_TORSO_MATERIAL: PatternSpec = pat!(
    "shirtless_torso_material",
    &[
        0x81, 0xFB, 0x46, 0x0C, 0xBE, 0xB5, 0x75, 0x2F, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x48, 0x8B,
        0xC8, 0x45, 0x8B, 0xC6, 0x48, 0x8D, 0x55, 0x10, 0xE8, 0x00, 0x00, 0x00, 0x00,
    ],
    b"xxxxxxxxx????xxxxxxxxxxx????",
    0
);

pub const PAT_SHIRTLESS_KONAMI_SHORTS: PatternSpec = pat!(
    "shirtless_konami_shorts",
    &[
        0x89, 0x85, 0xF0, 0x00, 0x00, 0x00, 0x45, 0x8B, 0xC7, 0x48, 0x8D, 0x15, 0x00, 0x00, 0x00,
        0x00, 0x48, 0x8D, 0x4D, 0xA0, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x90, 0x48, 0x8B, 0x00, 0x48,
        0x8B, 0x10,
    ],
    b"xxxxxxxxxxxx????xxxxx????xxxxxxx",
    0
);

pub const PAT_CRI_BINDER_HELPER: PatternSpec = pat!(
    "cri_binder_helper",
    &[
        0x40, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0xD9, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x48,
        0x85, 0xC0, 0x75, 0x06, 0x48, 0x83, 0xC4, 0x20, 0x5B, 0xC3, 0x48, 0x83, 0x7B, 0x28, 0x10,
        0x48, 0x8D, 0x53, 0x10, 0x72, 0x03, 0x48, 0x8B, 0x12, 0x4C, 0x8D, 0x4C, 0x24, 0x38, 0x45,
        0x33, 0xC0, 0x48, 0x8B, 0xC8, 0xE8, 0x00, 0x00, 0x00, 0x00,
    ],
    b"xxxxxxxxxx????xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx????",
    0
);

/// Compile-time check ensuring every pattern slice matches its mask length.
pub const ALL_SPECS: &[&PatternSpec] = &[
    &PAT_MAKE_FILE_PATH,
    &PAT_FILE_EXISTS,
    &PAT_HASH_CSTR,
    &PAT_LOAD_TEX_RESOURCE,
    &PAT_RELEASE_RESOURCE,
    &PAT_IRENDER_HK1,
    &PAT_IRENDER_HK2,
    &PAT_IRENDER_HK3,
    &PAT_IRENDER_HK4_FILL_PATH,
    &PAT_CALLSITE_HASH_GETTER1,
    &PAT_CALLSITE_LOAD_FMDL,
    &PAT_CALLSITE_GET_MATCH_MGR,
    &PAT_CALLSITE_GET_DB_MGR,
    &PAT_SAVE_EDIT_TEAM_ID,
    &PAT_FMDL_EDIT_ENTER,
    &PAT_FMDL_GET_EDIT_PLAYER,
    &PAT_FMDL_BOOTS,
    &PAT_FMDL_GLOVE,
    &PAT_FMDL_PART1,
    &PAT_FMDL_PART2,
    &PAT_FMDL_PART3,
    &PAT_FMDL_HAND_CAP,
    &PAT_FMDL_NAKED_HAND,
    &PAT_FMDL_PART4,
    &PAT_FMDL_THIGH_BUILD,
    &PAT_FMDL_PART5_THIGH,
    &PAT_FMDL_BODY_BUILD,
    &PAT_FMDL_BODY_RENDER,
    &PAT_THIGH_BSM_HK,
    &PAT_THIGH_BSM_ORIG_CALL,
    &PAT_HEAD_BSM_HK,
    &PAT_SHIRTLESS_STATUS_ID0_BOOKING,
    &PAT_SHIRTLESS_ID_CMP_1_2,
    &PAT_SHIRTLESS_ID_CMP_3,
    &PAT_SHIRTLESS_ID_CMP_4,
    &PAT_SHIRTLESS_CAPTURE_1_2,
    &PAT_SHIRTLESS_APPLY_SLOTS,
    &PAT_SHIRTLESS_MODEL_TEX_TABLES,
    &PAT_SHIRTLESS_PART_DISPATCH,
    &PAT_SHIRTLESS_ARM_MATERIAL,
    &PAT_SHIRTLESS_TORSO_MATERIAL,
    &PAT_SHIRTLESS_KONAMI_SHORTS,
    &PAT_CRI_BINDER_HELPER,
];

const _: () = {
    let mut i = 0;
    while i < ALL_SPECS.len() {
        assert!(ALL_SPECS[i].bytes.len() == ALL_SPECS[i].mask.len());
        let mut j = 0;
        while j < ALL_SPECS[i].mask.len() {
            let m = ALL_SPECS[i].mask[j];
            assert!(m == b'x' || m == b'?');
            j += 1;
        }
        i += 1;
    }
};

/// Resolved FMDL loader targets (absent when `fmdl_loader = 0` or optional sub-patterns fail).
#[derive(Debug, Clone, Copy, Default)]
pub struct FmdlAddresses {
    pub fn_hash_cstr1: u64,
    pub fn_load_fmdl: u64,
    pub fn_get_match_mgr: u64,
    pub fn_get_db_mgr: u64,
    pub fn_save_edit_team_id: u64,
    pub edit_enter: u64,
    pub edit_exit: u64,
    pub fn_get_edit_player: u64,
    pub boots: Option<u64>,
    pub glove: Option<u64>,
    pub part1: u64,
    pub part2: u64,
    pub part2_disp: u64,
    pub part3: u64,
    pub hand_cap: u64,
    pub naked_hand: u64,
    pub part4: u64,
    pub part5_thigh: u64,
    pub body_build: u64,
    pub body_render: u64,
}

/// Resolved BSM loader targets.
#[derive(Debug, Clone, Copy, Default)]
pub struct BsmAddresses {
    pub fn_load_tex_resource: u64,
    pub fn_release_resource: Option<u64>,
    pub thigh_bsm_hk: Option<u64>,
    pub head_bsm_hk: Option<u64>,
}

/// Resolved shirtless celebration hooks, patch sites, global asset pointer slots, and CPK helper.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShirtlessAddresses {
    pub status_jump: u64,
    pub id_cmp_0: u64,
    pub id_cmp_1: u64,
    pub id_cmp_2: u64,
    pub id_cmp_3: u64,
    pub id_cmp_4: u64,
    pub booking_guard: u64,
    pub capture_1: u64,
    pub capture_2: u64,
    pub apply_slots: u64,
    pub model_slot_11: u64,
    pub tex_slot_11: u64,
    pub naked_hand_l_slot: u64,
    pub naked_hand_r_slot: u64,
    pub part_dispatch: u64,
    pub part_dispatch_special_target: u64,
    pub part_dispatch_normal_target: u64,
    pub arm_material_tone: u64,
    pub torso_material_tone: u64,
    pub torso_bsm_bind: u64,
    pub konami_shorts: u64,
    pub native_pants_path: u64,
    pub fn_load_tex_resource: u64,
    pub fn_release_resource: Option<u64>,
    pub fn_get_cri_binder: Option<u64>,
    pub fn_cri_binder_find: Option<u64>,
}

/// Complete set of resolved virtual addresses needed by enabled plugin features.
#[derive(Debug, Clone, Copy, Default)]
pub struct ResolvedAddresses {
    pub fn_make_file_path: u64,
    pub fn_file_exists: u64,
    pub fn_hash_cstr2: u64,
    pub irender_hk1: u64,
    pub irender_hk2: u64,
    pub irender_hk3: u64,
    pub irender_hk4_fill_path: u64,
    pub thigh_build: Option<u64>,
    pub fmdl: Option<FmdlAddresses>,
    pub bsm: Option<BsmAddresses>,
    pub shirtless: Option<ShirtlessAddresses>,
}

/// Scans executable image sections (preferring `"ore.scan.v1"` uniqueness diagnostics) and
/// applies `spec.offset`.
pub fn scan_spec(host: HostRef<'_>, spec: &PatternSpec) -> Result<u64, &'static str> {
    let hit = if let Some(scan) = host.scan_v1() {
        match scan.pattern_scan_unique(spec.bytes, Some(spec.mask)) {
            ScanUniqueResult::Unique(addr) => addr,
            ScanUniqueResult::Ambiguous(addr) => {
                host.log_warn(&format!(
                    "body_hook: signature `{}` matched multiple locations; using first at 0x{addr:016x}",
                    spec.name
                ));
                addr
            }
            ScanUniqueResult::NotFound => return Err(spec.name),
        }
    } else {
        host.pattern_scan_exec(spec.bytes, Some(spec.mask))
            .ok_or(spec.name)?
    };
    hit.checked_add_signed(spec.offset as i64).ok_or(spec.name)
}

fn resolve_call_target(host: HostRef<'_>, spec: &PatternSpec) -> Result<u64, &'static str> {
    let call_site = scan_spec(host, spec)?;
    host.resolve_call_target(call_site).ok_or(spec.name)
}

/// Resolves all required patterns for the requested [`PluginConfig`].
///
/// Optional sub-features (`boots_loader`, `glove_loader`, and individual BSM loaders when the other
/// features still resolve) log warnings if their specific signature fails, while core prerequisites
/// return `Err(pattern_name)`.
pub fn resolve_all(
    host: HostRef<'_>,
    cfg: &PluginConfig,
) -> Result<ResolvedAddresses, &'static str> {
    let fn_make_file_path = scan_spec(host, &PAT_MAKE_FILE_PATH)?;
    let fn_file_exists = scan_spec(host, &PAT_FILE_EXISTS)?;
    let fn_hash_cstr2 = scan_spec(host, &PAT_HASH_CSTR)?;
    let irender_hk1 = scan_spec(host, &PAT_IRENDER_HK1)?;
    let irender_hk2 = scan_spec(host, &PAT_IRENDER_HK2)?;
    let irender_hk3 = scan_spec(host, &PAT_IRENDER_HK3)?;
    let irender_hk4_fill_path = scan_spec(host, &PAT_IRENDER_HK4_FILL_PATH)?;

    let thigh_build = if cfg.fmdl_loader || cfg.thigh_bsm {
        Some(scan_spec(host, &PAT_FMDL_THIGH_BUILD)?)
    } else {
        None
    };

    let fmdl = if cfg.fmdl_loader {
        Some(resolve_fmdl(host, cfg)?)
    } else {
        None
    };

    let bsm = if cfg.thigh_bsm || cfg.head_bsm {
        Some(resolve_bsm(host, cfg)?)
    } else {
        None
    };

    let shirtless = if cfg.shirtless_celebration {
        match resolve_shirtless(host, fmdl.as_ref(), bsm.as_ref()) {
            Ok(s) => Some(s),
            Err(name) => {
                host.log_warn(&format!(
                    "body_hook: optional pattern `{name}` not found or invalid; shirtless_celebration disabled"
                ));
                None
            }
        }
    } else {
        None
    };

    Ok(ResolvedAddresses {
        fn_make_file_path,
        fn_file_exists,
        fn_hash_cstr2,
        irender_hk1,
        irender_hk2,
        irender_hk3,
        irender_hk4_fill_path,
        thigh_build,
        fmdl,
        bsm,
        shirtless,
    })
}

fn resolve_fmdl(host: HostRef<'_>, cfg: &PluginConfig) -> Result<FmdlAddresses, &'static str> {
    let fn_hash_cstr1 = resolve_call_target(host, &PAT_CALLSITE_HASH_GETTER1)?;
    let fn_load_fmdl = resolve_call_target(host, &PAT_CALLSITE_LOAD_FMDL)?;
    let fn_get_match_mgr = resolve_call_target(host, &PAT_CALLSITE_GET_MATCH_MGR)?;
    let fn_get_db_mgr = resolve_call_target(host, &PAT_CALLSITE_GET_DB_MGR)?;
    let fn_save_edit_team_id = scan_spec(host, &PAT_SAVE_EDIT_TEAM_ID)?;
    let edit_enter = scan_spec(host, &PAT_FMDL_EDIT_ENTER)?;
    let edit_exit = edit_enter + 0x12;

    // Verify edit_exit starts with `48 8B 4B 58 48 8B 01 FF 50 18` (`mov rcx, [rbx+0x58]; ...`).
    let mut exit_probe = [0u8; 10];
    if !host.read_bytes(edit_exit, &mut exit_probe)
        || exit_probe != [0x48, 0x8B, 0x4B, 0x58, 0x48, 0x8B, 0x01, 0xFF, 0x50, 0x18]
    {
        return Err("fmdl_edit_exit");
    }

    let fn_get_edit_player = resolve_call_target(host, &PAT_FMDL_GET_EDIT_PLAYER)?;
    let boots = if cfg.boots_loader {
        match scan_spec(host, &PAT_FMDL_BOOTS) {
            Ok(addr) => Some(addr),
            Err(name) => {
                host.log_warn(&format!(
                    "body_hook: optional pattern `{name}` not found; boots loader disabled"
                ));
                None
            }
        }
    } else {
        None
    };
    let glove = if cfg.glove_loader {
        match scan_spec(host, &PAT_FMDL_GLOVE) {
            Ok(addr) => Some(addr),
            Err(name) => {
                host.log_warn(&format!(
                    "body_hook: optional pattern `{name}` not found; glove loader disabled"
                ));
                None
            }
        }
    } else {
        None
    };

    let part1 = scan_spec(host, &PAT_FMDL_PART1)?;
    let part2 = scan_spec(host, &PAT_FMDL_PART2)?;
    let part2_disp = host.read_u32(part2 - 0x0D).ok_or("fmdl_part2_disp")? as u64;
    let part3 = scan_spec(host, &PAT_FMDL_PART3)?;
    let hand_cap = scan_spec(host, &PAT_FMDL_HAND_CAP)?;
    let naked_hand = scan_spec(host, &PAT_FMDL_NAKED_HAND)?;
    let part4 = scan_spec(host, &PAT_FMDL_PART4)?;
    let part5_thigh = scan_spec(host, &PAT_FMDL_PART5_THIGH)?;
    let body_build = scan_spec(host, &PAT_FMDL_BODY_BUILD)?;
    let body_render = scan_spec(host, &PAT_FMDL_BODY_RENDER)?;

    Ok(FmdlAddresses {
        fn_hash_cstr1,
        fn_load_fmdl,
        fn_get_match_mgr,
        fn_get_db_mgr,
        fn_save_edit_team_id,
        edit_enter,
        edit_exit,
        fn_get_edit_player,
        boots,
        glove,
        part1,
        part2,
        part2_disp,
        part3,
        hand_cap,
        naked_hand,
        part4,
        part5_thigh,
        body_build,
        body_render,
    })
}

fn resolve_bsm(host: HostRef<'_>, cfg: &PluginConfig) -> Result<BsmAddresses, &'static str> {
    let fn_load_tex_resource = resolve_call_target(host, &PAT_LOAD_TEX_RESOURCE)?;
    let thigh_bsm_hk = if cfg.thigh_bsm {
        match (
            scan_spec(host, &PAT_THIGH_BSM_HK),
            scan_spec(host, &PAT_THIGH_BSM_ORIG_CALL),
        ) {
            (Ok(hk), Ok(orig)) => {
                // Verify the `E8 rel32` call target at `hk` matches `orig`.
                if host.resolve_call_target(hk) != Some(orig) {
                    host.log_warn("body_hook: thigh_bsm call target mismatch; thigh_bsm disabled");
                    None
                } else {
                    Some(hk)
                }
            }
            (Err(name), _) | (_, Err(name)) => {
                host.log_warn(&format!(
                    "body_hook: optional pattern `{name}` not found; thigh_bsm disabled"
                ));
                None
            }
        }
    } else {
        None
    };

    let (fn_release_resource, head_bsm_hk) = if cfg.head_bsm {
        match (
            scan_spec(host, &PAT_RELEASE_RESOURCE),
            scan_spec(host, &PAT_HEAD_BSM_HK),
        ) {
            (Ok(rel), Ok(hk)) => (Some(rel), Some(hk)),
            (Err(name), _) | (_, Err(name)) => {
                host.log_warn(&format!(
                    "body_hook: optional pattern `{name}` not found; head_bsm disabled"
                ));
                (None, None)
            }
        }
    } else {
        (None, None)
    };

    Ok(BsmAddresses {
        fn_load_tex_resource,
        fn_release_resource,
        thigh_bsm_hk,
        head_bsm_hk,
    })
}

fn scan_id_cmp_pair(host: HostRef<'_>) -> Result<(u64, u64), &'static str> {
    let spec = &PAT_SHIRTLESS_ID_CMP_1_2;
    let scan = host.scan_v1().ok_or(spec.name)?;
    let hit1 = scan
        .pattern_scan_next(spec.bytes, Some(spec.mask), 0)
        .ok_or(spec.name)?;
    let hit2 = scan
        .pattern_scan_next(spec.bytes, Some(spec.mask), hit1)
        .ok_or(spec.name)?;
    if scan
        .pattern_scan_next(spec.bytes, Some(spec.mask), hit2)
        .is_some()
        || hit2.saturating_sub(hit1) >= 0x200
    {
        return Err(spec.name);
    }
    Ok((hit1 + 8, hit2 + 8))
}

fn resolve_rip_lea(
    host: HostRef<'_>,
    insn_addr: u64,
    opcode_prefix: &[u8; 3],
) -> Option<u64> {
    let mut prefix = [0u8; 3];
    if !host.read_bytes(insn_addr, &mut prefix) || &prefix != opcode_prefix {
        return None;
    }
    host.resolve_rel32_target(insn_addr, 3, 7)
}

fn resolve_shirtless(
    host: HostRef<'_>,
    fmdl: Option<&FmdlAddresses>,
    bsm: Option<&BsmAddresses>,
) -> Result<ShirtlessAddresses, &'static str> {
    let status_base = scan_spec(host, &PAT_SHIRTLESS_STATUS_ID0_BOOKING)?;
    let status_jump = status_base + 8;
    let id_cmp_0 = status_base + 10;
    let booking_guard = status_base + 34;

    let (id_cmp_1, id_cmp_2) = scan_id_cmp_pair(host)?;
    let id_cmp_3 = scan_spec(host, &PAT_SHIRTLESS_ID_CMP_3)? + 8;
    let id_cmp_4 = scan_spec(host, &PAT_SHIRTLESS_ID_CMP_4)? + 15;

    let capture_base = scan_spec(host, &PAT_SHIRTLESS_CAPTURE_1_2)?;
    let capture_1 = capture_base;
    let capture_2 = capture_base + 9;

    let apply_base = scan_spec(host, &PAT_SHIRTLESS_APPLY_SLOTS)?;
    let apply_slots = apply_base + 0x36;
    let mut apply_probe = [0u8; 7];
    if !host.read_bytes(apply_slots, &mut apply_probe)
        || apply_probe != [0x48, 0x89, 0x83, 0xC0, 0x00, 0x00, 0x00]
    {
        return Err("shirtless_apply_slots");
    }

    let tables_base = scan_spec(host, &PAT_SHIRTLESS_MODEL_TEX_TABLES)?;
    let tex_table_base =
        resolve_rip_lea(host, tables_base + 4, &[0x4C, 0x8D, 0x2D]).ok_or("shirtless_tex_table")?;
    let model_table_base = resolve_rip_lea(host, tables_base + 14, &[0x4C, 0x8D, 0x25])
        .ok_or("shirtless_model_table")?;
    let tex_slot_11 = tex_table_base + 11 * 8;
    let model_slot_11 = model_table_base + 11 * 8;

    let hand_cap = match fmdl {
        Some(f) => f.hand_cap,
        None => scan_spec(host, &PAT_FMDL_HAND_CAP)?,
    };
    let naked_hand_l_slot =
        resolve_rip_lea(host, hand_cap - 0x07, &[0x48, 0x8D, 0x05]).ok_or("naked_hand_l_slot")?;
    let _torso_hand_l_slot =
        resolve_rip_lea(host, hand_cap - 0x11, &[0x4C, 0x8D, 0x25]).ok_or("torso_hand_l_slot")?;
    let naked_hand_r_slot = naked_hand_l_slot + 8;

    let part_base = scan_spec(host, &PAT_SHIRTLESS_PART_DISPATCH)?;
    let part_dispatch = part_base + 3;
    let part_dispatch_special_target = part_base + 12;
    let part_dispatch_normal_target = host
        .resolve_rel32_target(part_base + 6, 2, 6)
        .ok_or("shirtless_part_dispatch")?;

    let arm_base = scan_spec(host, &PAT_SHIRTLESS_ARM_MATERIAL)?;
    let arm_material_tone = arm_base + 19;

    let torso_base = scan_spec(host, &PAT_SHIRTLESS_TORSO_MATERIAL)?;
    let torso_material_tone = torso_base + 19;
    let torso_bsm_bind = torso_base + 60;
    let mut torso_bind_probe = [0u8; 6];
    if !host.read_bytes(torso_bsm_bind, &mut torso_bind_probe)
        || torso_bind_probe != [0x41, 0xB8, 0x61, 0x1B, 0xE8, 0x7B]
    {
        return Err("shirtless_torso_bsm_bind");
    }

    let konami_base = scan_spec(host, &PAT_SHIRTLESS_KONAMI_SHORTS)?;
    let konami_shorts = konami_base + 9;
    let native_pants_path =
        resolve_rip_lea(host, konami_shorts, &[0x48, 0x8D, 0x15]).ok_or("shirtless_konami_shorts")?;

    let fn_load_tex_resource = match bsm {
        Some(b) => b.fn_load_tex_resource,
        None => resolve_call_target(host, &PAT_LOAD_TEX_RESOURCE)?,
    };
    let fn_release_resource = match bsm.and_then(|b| b.fn_release_resource) {
        Some(r) => Some(r),
        None => scan_spec(host, &PAT_RELEASE_RESOURCE).ok(),
    };

    let (fn_get_cri_binder, fn_cri_binder_find) = match scan_spec(host, &PAT_CRI_BINDER_HELPER) {
        Ok(addr) => (
            host.resolve_call_target(addr + 9),
            host.resolve_call_target(addr + 50),
        ),
        Err(_) => {
            host.log_warn("body_hook: optional CriFsBinder helper not found; CPK body.ini fallback disabled");
            (None, None)
        }
    };

    Ok(ShirtlessAddresses {
        status_jump,
        id_cmp_0,
        id_cmp_1,
        id_cmp_2,
        id_cmp_3,
        id_cmp_4,
        booking_guard,
        capture_1,
        capture_2,
        apply_slots,
        model_slot_11,
        tex_slot_11,
        naked_hand_l_slot,
        naked_hand_r_slot,
        part_dispatch,
        part_dispatch_special_target,
        part_dispatch_normal_target,
        arm_material_tone,
        torso_material_tone,
        torso_bsm_bind,
        konami_shorts,
        native_pants_path,
        fn_load_tex_resource,
        fn_release_resource,
        fn_get_cri_binder,
        fn_cri_binder_find,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ore_plugin_abi::test_support::MockHost;

    #[test]
    fn specs_match_release_resource_with_wildcards() {
        // Test exact mock scan with `fn_release_resource` and two distinct E8 call displacements.
        let mut image = vec![0xCCu8; 256];
        let start = 32usize;
        let sample = [
            0x48, 0x89, 0x5C, 0x24, 0x08, 0x57, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0xDA, 0x48,
            0x8B, 0xF9, 0x48, 0x85, 0xD2, 0x74, 0x09, 0x48, 0x8D, 0x4A, 0x08, 0xE8, 0x11, 0x22,
            0x33, 0x44, 0x48, 0x8B, 0xD3, 0x48, 0x8B, 0xCF, 0xE8, 0x55, 0x66, 0x77, 0x88, 0x48,
            0x8B, 0xD8, 0x48, 0x85, 0xC0, 0x74, 0x17, 0x48, 0x8D, 0x48, 0x08, 0xE8,
        ];
        image[start..start + sample.len()].copy_from_slice(&sample);

        let mut mock = MockHost::new("");
        mock.add_region(0x0001_4000_0000, &image);
        let host = mock.host_ref();
        let found = scan_spec(host, &PAT_RELEASE_RESOURCE).expect("release_resource match");
        assert_eq!(found, 0x0001_4000_0000 + start as u64);
    }

    #[test]
    fn part2_disp_extracts_unsigned_offset() {
        let mut buf = [0u8; 64];
        // At index 32 (`part2`), index 32 - 0x0D = 19 holds `0x0352_5D90u32`.
        buf[19..23].copy_from_slice(&0x0352_5D90u32.to_le_bytes());
        buf[32..42].copy_from_slice(PAT_FMDL_PART2.bytes);

        let mut mock = MockHost::new("");
        mock.add_region(0x0001_4000_0000, &buf);
        let host = mock.host_ref();
        let part2 = 0x0001_4000_0000 + 32;
        let disp = host.read_u32(part2 - 0x0D).expect("disp") as u64;
        assert_eq!(disp, 0x0352_5D90u64);
    }

    #[test]
    fn ambiguous_signature_logs_warning_and_returns_first() {
        let mut buf = [0u8; 64];
        buf[4..14].copy_from_slice(PAT_FMDL_PART2.bytes);
        buf[32..42].copy_from_slice(PAT_FMDL_PART2.bytes);

        let mut mock = MockHost::new("");
        mock.add_region(0x0001_4000_0000, &buf);
        let host = mock.host_ref();
        let hit = scan_spec(host, &PAT_FMDL_PART2).expect("first match");
        assert_eq!(hit, 0x0001_4000_0000 + 4);
        assert!(
            mock.logs()
                .iter()
                .any(|(_, msg)| msg.contains("matched multiple locations")),
            "expected ambiguity warning, got {:?}",
            mock.logs()
        );
    }

    #[test]
    fn tight_callsite_patterns_resolve_uniquely() {
        assert_eq!(
            PAT_FMDL_GET_EDIT_PLAYER.bytes.len(),
            PAT_FMDL_GET_EDIT_PLAYER.mask.len()
        );
        assert_eq!(
            PAT_LOAD_TEX_RESOURCE.bytes.len(),
            PAT_LOAD_TEX_RESOURCE.mask.len()
        );

        let mut code = vec![0x90u8; 256];
        let base = 0x0001_4000_0000u64;

        // Place `PAT_FMDL_GET_EDIT_PLAYER` at offset 16 (E8 at +26, next ip at +31, target = base+160 => disp = 129).
        code[16..35].copy_from_slice(PAT_FMDL_GET_EDIT_PLAYER.bytes);
        code[27..31].copy_from_slice(&(129i32).to_le_bytes());

        // Place `PAT_LOAD_TEX_RESOURCE` at offset 64 (inner hash E8 at +74, tex E8 at +87, next ip at +92, target = base+200 => disp = 108).
        code[64..101].copy_from_slice(PAT_LOAD_TEX_RESOURCE.bytes);
        code[74..78].copy_from_slice(&(-10i32).to_le_bytes());
        code[88..92].copy_from_slice(&(108i32).to_le_bytes());

        let mut mock = MockHost::new("");
        mock.add_region(base, &code);
        let host = mock.host_ref();

        assert_eq!(
            resolve_call_target(host, &PAT_FMDL_GET_EDIT_PLAYER).expect("edit player"),
            base + 160
        );
        assert_eq!(
            resolve_call_target(host, &PAT_LOAD_TEX_RESOURCE).expect("load tex"),
            base + 200
        );
        assert!(
            mock.logs().is_empty(),
            "unexpected warnings: {:?}",
            mock.logs()
        );
    }

    #[test]
    fn shirtless_patterns_and_rip_tables_resolve_from_mock() {
        let base = 0x0001_4000_0000u64;
        let mut img = vec![0xCCu8; 0x4000];

        // 1. status/id0/booking at +0x0100
        img[0x0100..0x0100 + PAT_SHIRTLESS_STATUS_ID0_BOOKING.bytes.len()]
            .copy_from_slice(PAT_SHIRTLESS_STATUS_ID0_BOOKING.bytes);
        // 2. id_cmp_1_2 pair at +0x0200 and +0x0260
        img[0x0200..0x0200 + PAT_SHIRTLESS_ID_CMP_1_2.bytes.len()]
            .copy_from_slice(PAT_SHIRTLESS_ID_CMP_1_2.bytes);
        img[0x0260..0x0260 + PAT_SHIRTLESS_ID_CMP_1_2.bytes.len()]
            .copy_from_slice(PAT_SHIRTLESS_ID_CMP_1_2.bytes);
        // 3. id_cmp_3 at +0x0300
        img[0x0300..0x0300 + PAT_SHIRTLESS_ID_CMP_3.bytes.len()]
            .copy_from_slice(PAT_SHIRTLESS_ID_CMP_3.bytes);
        // 4. id_cmp_4 at +0x0400
        img[0x0400..0x0400 + PAT_SHIRTLESS_ID_CMP_4.bytes.len()]
            .copy_from_slice(PAT_SHIRTLESS_ID_CMP_4.bytes);
        // 5. capture_1_2 at +0x0500
        img[0x0500..0x0500 + PAT_SHIRTLESS_CAPTURE_1_2.bytes.len()]
            .copy_from_slice(PAT_SHIRTLESS_CAPTURE_1_2.bytes);
        // 6. apply_slots at +0x0600, plus +0x36 = MOV [RBX+0xC0], RAX
        img[0x0600..0x0600 + PAT_SHIRTLESS_APPLY_SLOTS.bytes.len()]
            .copy_from_slice(PAT_SHIRTLESS_APPLY_SLOTS.bytes);
        img[0x0636..0x0636 + 7].copy_from_slice(&[0x48, 0x89, 0x83, 0xC0, 0x00, 0x00, 0x00]);
        // 7. model_tex_tables at +0x0700:
        //    TEX_TABLE at +0x2000 (disp from +0x070B => 0x2000 - 0x070B = 0x18F5)
        //    MODEL_TABLE at +0x2100 (disp from +0x0715 => 0x2100 - 0x0715 = 0x19EB)
        img[0x0700..0x0700 + PAT_SHIRTLESS_MODEL_TEX_TABLES.bytes.len()]
            .copy_from_slice(PAT_SHIRTLESS_MODEL_TEX_TABLES.bytes);
        img[0x0707..0x070B].copy_from_slice(&(0x18F5_i32).to_le_bytes());
        img[0x0711..0x0715].copy_from_slice(&(0x19EB_i32).to_le_bytes());
        // 8. hand_cap at +0x0820 with TORSO_HAND_L_SLOT at +0x2200 (at +0x080F) and NAKED_HAND_L_SLOT at +0x2220 (at +0x0819)
        img[0x080F..0x0812].copy_from_slice(&[0x4C, 0x8D, 0x25]);
        img[0x0812..0x0816].copy_from_slice(&((0x2200i32) - 0x0816).to_le_bytes());
        img[0x0819..0x081C].copy_from_slice(&[0x48, 0x8D, 0x05]);
        img[0x081C..0x0820].copy_from_slice(&((0x2220i32) - 0x0820).to_le_bytes());
        img[0x0820..0x0820 + PAT_FMDL_HAND_CAP.bytes.len()]
            .copy_from_slice(PAT_FMDL_HAND_CAP.bytes);
        // 9. part_dispatch at +0x0900 (JNZ rel32 = +0xAF from +0x090C => +0x09BB)
        img[0x0900..0x0900 + PAT_SHIRTLESS_PART_DISPATCH.bytes.len()]
            .copy_from_slice(PAT_SHIRTLESS_PART_DISPATCH.bytes);
        img[0x0908..0x090C].copy_from_slice(&(0xAF_i32).to_le_bytes());
        // 10. arm_material at +0x0A00
        img[0x0A00..0x0A00 + PAT_SHIRTLESS_ARM_MATERIAL.bytes.len()]
            .copy_from_slice(PAT_SHIRTLESS_ARM_MATERIAL.bytes);
        // 11. torso_material at +0x0B00 + torso_bsm_bind at +0x0B3C (+60)
        img[0x0B00..0x0B00 + PAT_SHIRTLESS_TORSO_MATERIAL.bytes.len()]
            .copy_from_slice(PAT_SHIRTLESS_TORSO_MATERIAL.bytes);
        img[0x0B3C..0x0B42].copy_from_slice(&[0x41, 0xB8, 0x61, 0x1B, 0xE8, 0x7B]);
        // 12. konami_shorts at +0x0C00 (LEA RDX at +0x0C09 pointing to +0x2300)
        img[0x0C00..0x0C00 + PAT_SHIRTLESS_KONAMI_SHORTS.bytes.len()]
            .copy_from_slice(PAT_SHIRTLESS_KONAMI_SHORTS.bytes);
        img[0x0C0C..0x0C10].copy_from_slice(&((0x2300i32) - 0x0C10).to_le_bytes());
        // 13. cri_binder_helper at +0x0D00 (calls at +0x0D09 -> +0x1500, +0x0D32 -> +0x1600)
        img[0x0D00..0x0D00 + PAT_CRI_BINDER_HELPER.bytes.len()]
            .copy_from_slice(PAT_CRI_BINDER_HELPER.bytes);
        img[0x0D0A..0x0D0E].copy_from_slice(&((0x1500i32) - 0x0D0E).to_le_bytes());
        img[0x0D33..0x0D37].copy_from_slice(&((0x1600i32) - 0x0D37).to_le_bytes());
        // 14. PAT_LOAD_TEX_RESOURCE at +0x0E00 (call at +0x0E17 -> +0x1700)
        img[0x0E00..0x0E00 + PAT_LOAD_TEX_RESOURCE.bytes.len()]
            .copy_from_slice(PAT_LOAD_TEX_RESOURCE.bytes);
        img[0x0E18..0x0E1C].copy_from_slice(&((0x1700i32) - 0x0E1C).to_le_bytes());
        // 15. PAT_RELEASE_RESOURCE at +0x0F00
        img[0x0F00..0x0F00 + PAT_RELEASE_RESOURCE.bytes.len()]
            .copy_from_slice(PAT_RELEASE_RESOURCE.bytes);

        let mut mock = MockHost::new("");
        mock.add_region(base, &img);
        let host = mock.host_ref();
        let res = resolve_shirtless(host, None, None).expect("resolve_shirtless");
        assert_eq!(res.status_jump, base + 0x0108);
        assert_eq!(res.id_cmp_0, base + 0x010A);
        assert_eq!(res.booking_guard, base + 0x0122);
        assert_eq!(res.id_cmp_1, base + 0x0208);
        assert_eq!(res.id_cmp_2, base + 0x0268);
        assert_eq!(res.id_cmp_3, base + 0x0308);
        assert_eq!(res.id_cmp_4, base + 0x040F);
        assert_eq!(res.capture_1, base + 0x0500);
        assert_eq!(res.capture_2, base + 0x0509);
        assert_eq!(res.apply_slots, base + 0x0636);
        assert_eq!(res.tex_slot_11, base + 0x2000 + 11 * 8);
        assert_eq!(res.model_slot_11, base + 0x2100 + 11 * 8);
        assert_eq!(res.naked_hand_l_slot, base + 0x2220);
        assert_eq!(res.naked_hand_r_slot, base + 0x2228);
        assert_eq!(res.part_dispatch, base + 0x0903);
        assert_eq!(res.part_dispatch_special_target, base + 0x090C);
        assert_eq!(res.part_dispatch_normal_target, base + 0x09BB);
        assert_eq!(res.arm_material_tone, base + 0x0A13);
        assert_eq!(res.torso_material_tone, base + 0x0B13);
        assert_eq!(res.torso_bsm_bind, base + 0x0B3C);
        assert_eq!(res.konami_shorts, base + 0x0C09);
        assert_eq!(res.native_pants_path, base + 0x2300);
        assert_eq!(res.fn_load_tex_resource, base + 0x1700);
        assert_eq!(res.fn_release_resource, Some(base + 0x0F00));
        assert_eq!(res.fn_get_cri_binder, Some(base + 0x1500));
        assert_eq!(res.fn_cri_binder_find, Some(base + 0x1600));
    }
}
