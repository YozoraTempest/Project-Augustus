// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn envelope_format_and_atomic_replacement() {
    let mut envelope = SaveEnvelope {
        schema_version: 2,
        module_id: "sample".to_owned(),
        content_root: "content".to_owned(),
        opening_date: GameDate::new(10, 1, 1).unwrap(),
        debug_tainted: true,
        game: 42,
    };
    let bytes = encode_json_pretty(&envelope).unwrap();
    let header = serde_json::from_slice::<serde_json::Value>(&bytes).unwrap();
    assert_eq!(header["schema_version"], 2);
    assert_eq!(header["module_id"], "sample");
    assert_eq!(header["content_root"], "content");
    assert_eq!(header["opening_date"], "10.1.1");
    assert_eq!(header["debug_tainted"], true);
    assert_eq!(header["game"], 42);
    assert!(std::str::from_utf8(&bytes).unwrap().lines().count() > 1);

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("game.json");
    write_encoded_atomic(&path, &bytes).unwrap();
    assert_eq!(read_bytes(&path).unwrap(), bytes);

    envelope.debug_tainted = false;
    let clean = encode_json_pretty(&envelope).unwrap();
    assert!(
        !clean
            .windows(b"debug_tainted".len())
            .any(|key| key == b"debug_tainted")
    );
    write_encoded_atomic(&path, &clean).unwrap();
    let restored: SaveEnvelope<u32> =
        decode_envelope_with_migration(&read_bytes(&path).unwrap(), 2, 1, |_, _| {
            panic!("current saves need no migration")
        })
        .unwrap();
    assert_eq!(restored.game, 42);
    assert!(!restored.debug_tainted);
    assert_eq!(encode_json_pretty(&restored).unwrap(), clean);
}

#[test]
fn migrates_supported_versions() {
    let bytes = br#"{"schema_version":1,"module_id":"sample","content_root":"content","opening_date":"1.1.1","game":"42"}"#;
    let restored: SaveEnvelope<u32> =
        decode_envelope_with_migration(bytes, 2, 1, |version, mut value| {
            assert_eq!(version, 1);
            value["schema_version"] = 2.into();
            value["game"] = 42.into();
            value
        })
        .unwrap();
    assert_eq!(restored.schema_version, 2);
    assert_eq!(restored.game, 42);
    assert!(matches!(
        decode_envelope_with_migration::<u32>(bytes, 2, 2, |_, _| panic!("unsupported schema")),
        Err(SaveCodecError::UnsupportedSchemaVersion {
            found: 1,
            expected: 2
        })
    ));
}
