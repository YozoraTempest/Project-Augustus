// SPDX-License-Identifier: GPL-3.0-only

use super::GraphicsDefines;
use std::path::Path;

#[test]
fn camera_limits_follow_the_frontend_define_overlay() {
    let base = b"NDefines = { NFrontend = { CAMERA_MIN_HEIGHT = 50, CAMERA_MAX_HEIGHT = 3000 } }";
    let patch = b"NDefines.NFrontend.CAMERA_MIN_HEIGHT = 75";
    let defines = crate::Defines::parse_base_and_patches(
        (Path::new("common/defines.lua"), base),
        &[(Path::new("common/defines/camera.lua"), patch)],
    )
    .unwrap();

    assert_eq!(
        GraphicsDefines::from_defines(&defines).camera_height,
        [75., 3000.]
    );
}

#[test]
fn naval_departure_speed_follows_the_graphics_define_overlay() {
    let base = b"NDefines = { NGraphics = { NAVAL_UNIT_MOVEMENT_SPEED = 12 } }";
    let patch = b"NDefines.NGraphics.NAVAL_UNIT_MOVEMENT_SPEED = 24";
    let defines = crate::Defines::parse_base_and_patches(
        (Path::new("common/defines.lua"), base),
        &[(Path::new("common/defines/navy.lua"), patch)],
    )
    .unwrap();

    assert_eq!(
        GraphicsDefines::from_defines(&defines).naval_unit_movement_speed,
        24.
    );
}
