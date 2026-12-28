// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn multimesh_trade_instance_preserves_transform_and_shader_ids() {
    let pose = Transform3D::new(
        Basis::from_cols(Vector3::BACK, Vector3::UP, Vector3::LEFT),
        Vector3::new(11.0, 22.0, 33.0),
    );
    let mut instance = [0.0; STRIDE];
    write_instance(&mut instance, pose, 515, 19.0);
    assert_eq!(
        instance,
        [
            0.0, 0.0, -1.0, 11.0, 0.0, 1.0, 0.0, 22.0, 1.0, 0.0, 0.0, 33.0, 3.0, 2.0, 19.0, 0.0,
        ]
    );
}
