// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{
    SAVE_SCHEMA_VERSION,
    lockstep::{PROTOCOL_VERSION, RANDOM_VERSION, RULES_VERSION},
};

#[test]
fn default_versions_keep_tcp_and_reject_old_combinations() {
    let versions = Versions::default();
    assert_eq!(TCP_PROTOCOL_VERSION_V4, 4);
    assert_eq!(versions.transport, TCP_PROTOCOL_VERSION_V4);
    assert_eq!(versions.protocol, PROTOCOL_VERSION);
    assert_eq!(versions.rules, RULES_VERSION);
    assert_eq!(versions.rng, RANDOM_VERSION);
    assert_eq!(versions.schema, SAVE_SCHEMA_VERSION);
    let previous = Versions {
        transport: 4,
        protocol: 15,
        rules: 14,
        rng: 1,
        schema: 15,
    };
    for old in [
        Versions {
            protocol: previous.protocol,
            ..versions
        },
        Versions {
            rules: previous.rules,
            ..versions
        },
        Versions {
            schema: previous.schema,
            ..versions
        },
        Versions {
            transport: versions.transport - 1,
            ..versions
        },
        Versions {
            rng: versions.rng - 1,
            ..versions
        },
        previous,
    ] {
        assert!(
            versions
                != serde_json::from_value::<Versions>(serde_json::to_value(old).unwrap())
                    .unwrap()
        );
    }
}
