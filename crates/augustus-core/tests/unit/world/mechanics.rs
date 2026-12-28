// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn serde_rejects_missing_and_duplicate_keys() {
    let valid = r#"{"powers":{},"cooldowns":{},"interaction_serial":0}"#;
    let state: GovernmentMechanicState = serde_json::from_str(valid).unwrap();
    assert!(state.is_empty());

    for bad in [
        r#"{"powers":{},"cooldowns":{}}"#,
        r#"{"powers":{},"interaction_serial":0}"#,
        r#"{"cooldowns":{},"interaction_serial":0}"#,
        r#"{"powers":{},"powers":{},"cooldowns":{},"interaction_serial":0}"#,
        r#"{"powers":{},"cooldowns":{},"cooldowns":{},"interaction_serial":0}"#,
        r#"{"powers":{},"cooldowns":{},"interaction_serial":0,"interaction_serial":1}"#,
        r#"{"powers":{},"cooldowns":{},"interaction_serial":0,"extra":1}"#,
    ] {
        assert!(
            serde_json::from_str::<GovernmentMechanicState>(bad).is_err(),
            "{bad}"
        );
    }
    let duplicates = [
        r#"{"powers":{"m":{"p":{"value_milli":1,"remainder_micro":0,"frozen":false},"p":{"value_milli":2,"remainder_micro":0,"frozen":false}}},"cooldowns":{},"interaction_serial":0}"#,
        r#"{"powers":{"m":{"p":{"value_milli":1,"remainder_micro":0,"frozen":false}},"m":{"p":{"value_milli":2,"remainder_micro":0,"frozen":false}}},"cooldowns":{},"interaction_serial":0}"#,
        r#"{"powers":{},"cooldowns":{"t":"1445.1.1","t":"1446.1.1"},"interaction_serial":0}"#,
    ];
    for bad in duplicates {
        assert!(
            serde_json::from_str::<GovernmentMechanicState>(bad).is_err(),
            "{bad}"
        );
    }
    for bad in [
        r#"{"value_milli":1,"remainder_micro":0}"#,
        r#"{"value_milli":1,"remainder_micro":0,"frozen":false,"frozen":true}"#,
        r#"{"value_milli":1,"remainder_micro":0,"frozen":false,"extra":1}"#,
    ] {
        assert!(serde_json::from_str::<PowerBalance>(bad).is_err(), "{bad}");
    }
}
