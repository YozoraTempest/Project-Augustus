// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{GovernmentMechanicDef, GovernmentRules};

fn test_dict() -> WireDictionary {
    let names = vec![
        "mech".to_owned(),
        "power".to_owned(),
        "other_power".to_owned(),
        "token".to_owned(),
    ];
    let index = names
        .iter()
        .enumerate()
        .map(|(index, name)| (name.clone(), index as u16))
        .collect();
    WireDictionary {
        names,
        index,
        parliament: Default::default(),
    }
}

fn state(serial: u64) -> GovernmentMechanicState {
    GovernmentMechanicState {
        powers: BTreeMap::from([(
            "mech".to_owned(),
            BTreeMap::from([
                ("power".to_owned(), PowerBalance::new(-500, -750, true)),
                (
                    "other_power".to_owned(),
                    PowerBalance::new(150_000, 999, false),
                ),
            ]),
        )]),
        cooldowns: BTreeMap::from([("token".to_owned(), GameDate::new(1449, 11, 11).unwrap())]),
        interaction_serial: serial,
    }
}

fn encode_state(dict: &WireDictionary, state: &GovernmentMechanicState) -> Vec<u8> {
    let mut w = Writer::new(dict);
    state.encode(&mut w).unwrap();
    w.bytes
}

fn decode_state(dict: &WireDictionary, bytes: &[u8]) -> Result<GovernmentMechanicState> {
    let mut r = Reader::new(dict, bytes);
    let state = GovernmentMechanicState::decode(&mut r)?;
    if !r.bytes.is_empty() {
        return Err(invalid());
    }
    Ok(state)
}

fn faith_dict() -> WireDictionary {
    let names = vec![
        "fervor_trade".to_owned(),
        "fervor_stability".to_owned(),
        "dynamic_focus".to_owned(),
    ];
    let index = names
        .iter()
        .enumerate()
        .map(|(index, name)| (name.clone(), index as u16))
        .collect();
    WireDictionary {
        names,
        index,
        parliament: Default::default(),
    }
}

fn faith_state(
    revision: u64,
    balance: Option<(FaithResourceKind, i64)>,
    foci: &[&str],
) -> FaithResourceState {
    FaithResourceState::new(
        revision,
        balance.map(|(kind, micro)| FaithBalance::new(kind, micro)),
        foci.iter().map(|id| (*id).to_owned()).collect(),
    )
}

fn encode_faith_state(dict: &WireDictionary, state: &FaithResourceState) -> Vec<u8> {
    let mut w = Writer::new(dict);
    state.encode(&mut w).unwrap();
    w.bytes
}

fn decode_faith_state(dict: &WireDictionary, bytes: &[u8]) -> Result<FaithResourceState> {
    let mut r = Reader::new(dict, bytes);
    let state = FaithResourceState::decode(&mut r)?;
    if !r.bytes.is_empty() {
        return Err(invalid());
    }
    Ok(state)
}

#[test]
fn mechanic_state_record_roundtrips_signed_values_and_dates() {
    let dict = test_dict();
    let empty = GovernmentMechanicState::default();
    assert_eq!(
        decode_state(&dict, &encode_state(&dict, &empty)).unwrap(),
        empty
    );
    for serial in [0, 7, u64::MAX] {
        let original = state(serial);
        let mut w = Writer::new(&dict);
        original.encode(&mut w).unwrap();
        assert_eq!(w.dynamic_names, 0, "content names come from dictionary");
        assert_eq!(
            decode_state(&dict, &w.bytes).unwrap(),
            original,
            "serial {serial}"
        );
    }
    // 字典之外的名称走帧内动态符号，解码后保持原样。
    let mut original = state(3);
    original
        .cooldowns
        .insert("dynamic_token".into(), GameDate::new(1450, 1, 1).unwrap());
    assert_eq!(
        decode_state(&dict, &encode_state(&dict, &original)).unwrap(),
        original
    );
}

#[test]
fn mechanic_state_record_rejects_corrupt_encodings() {
    let dict = test_dict();
    let valid = encode_state(&dict, &state(7));

    // 尾字节在调用方的记录边界被拒绝。
    let mut trailing = valid.clone();
    trailing.push(0);
    assert!(decode_state(&dict, &trailing).is_err());

    // 截断、非法计数与非法 bool。
    assert!(decode_state(&dict, &valid[..valid.len() - 1]).is_err());
    let mut count = Writer::new(&dict);
    count.var(0);
    count.var(1_000_000);
    assert!(decode_state(&dict, &count.bytes).is_err());
    let mut count = Writer::new(&dict);
    count.var(0);
    count.var(1);
    count.name("mech");
    count.var(MAX_SYNC_COLLECTION as u64 + 1);
    assert!(decode_state(&dict, &count.bytes).is_err());

    let mut bad_bool = Writer::new(&dict);
    bad_bool.var(0);
    bad_bool.var(1);
    bad_bool.name("mech");
    bad_bool.var(1);
    bad_bool.name("power");
    write_signed(&mut bad_bool, 1);
    write_signed(&mut bad_bool, 0);
    bad_bool.bytes.push(2);
    bad_bool.var(0);
    assert!(decode_state(&dict, &bad_bool.bytes).is_err());

    // 空资源子表。
    let mut empty_group = Writer::new(&dict);
    empty_group.var(0);
    empty_group.var(1);
    empty_group.name("mech");
    empty_group.var(0);
    empty_group.var(0);
    assert!(decode_state(&dict, &empty_group.bytes).is_err());

    // 重复机制、重复资源与重复冷却键。
    let mut duplicate_mechanic = Writer::new(&dict);
    duplicate_mechanic.var(0);
    duplicate_mechanic.var(2);
    for value in [1, 2] {
        duplicate_mechanic.name("mech");
        duplicate_mechanic.var(1);
        duplicate_mechanic.name("power");
        write_signed(&mut duplicate_mechanic, value);
        write_signed(&mut duplicate_mechanic, 0);
        write_bool(&mut duplicate_mechanic, false);
    }
    duplicate_mechanic.var(0);
    assert!(decode_state(&dict, &duplicate_mechanic.bytes).is_err());

    let mut duplicate_power = Writer::new(&dict);
    duplicate_power.var(0);
    duplicate_power.var(1);
    duplicate_power.name("mech");
    duplicate_power.var(2);
    for value in [1, 2] {
        duplicate_power.name("power");
        write_signed(&mut duplicate_power, value);
        write_signed(&mut duplicate_power, 0);
        write_bool(&mut duplicate_power, false);
    }
    duplicate_power.var(0);
    assert!(decode_state(&dict, &duplicate_power.bytes).is_err());

    let mut duplicate_token = Writer::new(&dict);
    duplicate_token.var(0);
    duplicate_token.var(0);
    duplicate_token.var(2);
    for _ in 0..2 {
        duplicate_token.name("token");
        write_date(&mut duplicate_token, GameDate::new(1449, 1, 1).unwrap());
    }
    assert!(decode_state(&dict, &duplicate_token.bytes).is_err());

    // 未知名称索引、非法日期与溢出的余数。
    let mut unknown_name = Writer::new(&dict);
    unknown_name.var(0);
    unknown_name.var(1);
    unknown_name.bytes.extend(99u16.to_le_bytes());
    assert!(decode_state(&dict, &unknown_name.bytes).is_err());

    let mut bad_date = Writer::new(&dict);
    bad_date.var(0);
    bad_date.var(0);
    bad_date.var(1);
    bad_date.name("token");
    bad_date.bytes.extend(1449i16.to_le_bytes());
    bad_date.bytes.extend([13, 1]);
    assert!(decode_state(&dict, &bad_date.bytes).is_err());

    let mut bad_remainder = Writer::new(&dict);
    bad_remainder.var(0);
    bad_remainder.var(1);
    bad_remainder.name("mech");
    bad_remainder.var(1);
    bad_remainder.name("power");
    write_signed(&mut bad_remainder, 1);
    write_signed(&mut bad_remainder, 40_000);
    write_bool(&mut bad_remainder, false);
    bad_remainder.var(0);
    assert!(decode_state(&dict, &bad_remainder.bytes).is_err());
}

#[test]
fn country_own_patch_uses_bit_four_and_rejects_unknown_bits() {
    let dict = test_dict();
    let original = CountryOwnPatch {
        government_mechanics: Some(state(5)),
        ..Default::default()
    };
    let mut w = Writer::new(&dict);
    original.encode(&mut w).unwrap();
    let mask = u32::from_le_bytes(w.bytes[..4].try_into().unwrap());
    assert_eq!(mask, 1 << 4);
    let encoded = w.bytes;
    let mut r = Reader::new(&dict, &encoded);
    let decoded = CountryOwnPatch::decode(&mut r).unwrap();
    assert!(r.bytes.is_empty());
    assert_eq!(decoded, original);

    let mut unknown_bit = encoded.clone();
    unknown_bit[..4].copy_from_slice(&(1u32 << 31).to_le_bytes());
    assert!(CountryOwnPatch::decode(&mut Reader::new(&dict, &unknown_bit)).is_err());
    assert!(CountryOwnPatch::decode(&mut Reader::new(&dict, &encoded[..4])).is_err());

    let mut base = original.clone();
    let next = CountryOwnPatch {
        government_mechanics: Some(GovernmentMechanicState::default()),
        ..Default::default()
    };
    Merge::merge(&mut base, next.clone());
    assert_eq!(base, next);
}

#[test]
fn country_appearance_follows_contact_and_clears_after_coalescing() {
    use augustus_core::{Country, Province, ProvinceKind, SightDelta};

    let game = augustus_eu4::world::OpeningWorld::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .unwrap();
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some("BBB".into());
    province.controller = province.owner.clone();
    province.development = game.state().province(2).unwrap().development;
    let mut subject = Country::new("BBB");
    subject.capital = Some(1);
    subject.override_name = Some("river_charter".into());
    subject.override_color = Some([0, 123, 255]);
    let host = World::new(
        [Country::new("AAA"), subject],
        BTreeMap::from([(1, province)]),
        [1],
        [],
        game.state().military_rules().clone(),
        [],
    )
    .unwrap();
    let dict = WireDictionary::new(&host).unwrap();
    let frame = || SeatFrame {
        date: game.start_date(),
        humans: &["AAA", "BBB"],
        events: &[],
    };
    let mut client = host.clone();
    for target in [
        SeatSyncTarget::Country("BBB".into()),
        SeatSyncTarget::Observer { focus: None },
    ] {
        let (base, _) = host.extract_seat_baseline(target, &[0, 0], frame());
        let base = decode_baseline(&dict, &encode_baseline(&dict, &base).unwrap()).unwrap();
        client.apply_authoritative_baseline(&host, &base).unwrap();
        assert_eq!(
            client.country("BBB").unwrap().override_color,
            Some([0, 123, 255])
        );
    }
    let (base, mut cursor) =
        host.extract_seat_baseline(SeatSyncTarget::Country("AAA".into()), &[0, 0], frame());
    assert!(!base.initial.countries.contains_key("BBB"));
    client.apply_authoritative_baseline(&host, &base).unwrap();
    assert_eq!(client.country("BBB").unwrap().override_name, None);
    assert_eq!(client.country("BBB").unwrap().override_color, None);
    let mut forged = base;
    let hidden = forged.initial.countries.entry("BBB".into()).or_default();
    hidden.override_color = Some(Some([1; 3]));
    assert!(client.apply_authoritative_baseline(&host, &forged).is_err());
    for sight in [1, 0, 2] {
        let delta = host.extract_seat_delta(
            &mut cursor,
            frame(),
            &Default::default(),
            Some(&SightDelta {
                revision: 1,
                changes: vec![(1, sight)],
                discovered: vec![],
            }),
        );
        let delta = decode_delta(&dict, &encode_delta(&dict, &delta).unwrap()).unwrap();
        client.apply_authoritative_patch(&host, &delta).unwrap();
        let country = client.country("BBB").unwrap();
        assert_eq!(
            country.override_name.as_deref(),
            (sight > 0).then_some("river_charter")
        );
        assert_eq!(country.override_color, (sight > 0).then_some([0, 123, 255]));
    }
    let mut delta = host.extract_seat_delta(&mut cursor, frame(), &Default::default(), None);
    assert!(delta.countries.is_empty());
    let patch = delta.countries.entry("BBB".into()).or_default();
    patch.override_name = Some(Some("new_charter".into()));
    patch.override_color = Some(Some([42; 3]));
    patch.merge(CountryPublicPatch {
        override_name: Some(None),
        override_color: Some(None),
        ..Default::default()
    });
    let delta = decode_delta(&dict, &encode_delta(&dict, &delta).unwrap()).unwrap();
    client.take_change_log();
    client.apply_authoritative_patch(&host, &delta).unwrap();
    assert_eq!(client.country("BBB").unwrap().override_name, None);
    assert_eq!(client.country("BBB").unwrap().override_color, None);
    assert!(client.change_log().map_control_provinces.contains(&1));
}

#[test]
fn missionary_automation_follows_control_while_projects_reach_both_parties() {
    use crate::v4::coalesce::CoalescedDelta;
    use augustus_core::{Conversion, Country, Province, ProvinceKind};

    let game = augustus_eu4::world::OpeningWorld::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .unwrap();
    let date = game.start_date();
    let mut sender = Country::new("AAA");
    sender.automatic_missionaries = 2;
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some("BBB".into());
    province.controller = province.owner.clone();
    province.development = game.state().province(2).unwrap().development;
    province.conversion = Some(Conversion {
        country: "AAA".into(),
        target: "faith".into(),
        task: TimedTask::new(date, date.checked_add_days(30).unwrap()).unwrap(),
        paid: Money::ZERO,
        maintenance_settled: false,
    });
    let host = World::new(
        [sender, Country::new("BBB"), Country::new("CCC")],
        BTreeMap::from([(1, province)]),
        [1],
        [],
        game.state().military_rules().clone(),
        [],
    )
    .unwrap();
    let dict = WireDictionary::new(&host).unwrap();
    let frame = |controlled| SeatFrame {
        date,
        humans: if controlled { &["AAA"] } else { &[] },
        events: &[],
    };
    let baseline = |target| {
        let (base, cursor) = host.extract_seat_baseline(target, &[0, 2], frame(true));
        let bytes = encode_baseline(&dict, &base).unwrap();
        (decode_baseline(&dict, &bytes).unwrap(), cursor)
    };
    let (base, mut cursor) = baseline(SeatSyncTarget::Country("AAA".into()));
    let mut client = host.clone();
    client.apply_authoritative_baseline(&host, &base).unwrap();
    assert_eq!(client.country("AAA").unwrap().automatic_missionaries, 2);
    assert!(client.province(1).unwrap().conversion.is_some());

    let mut update = |controlled| {
        host.extract_seat_delta(&mut cursor, frame(controlled), &Default::default(), None)
    };
    let mut queue = CoalescedDelta {
        server_tick: 1,
        clock: Default::default(),
        delta: update(true),
    };
    for (controlled, expected) in [(false, 0), (true, 2), (false, 0)] {
        queue.merge(update(controlled));
        let bytes = encode_delta(&dict, &queue.delta).unwrap();
        let delta = decode_delta(&dict, &bytes).unwrap();
        client.apply_authoritative_patch(&host, &delta).unwrap();
        assert_eq!(
            client.country("AAA").unwrap().automatic_missionaries,
            expected
        );
    }

    for (target, sees_project) in [
        (SeatSyncTarget::Country("BBB".into()), true),
        (SeatSyncTarget::Country("CCC".into()), false),
        (SeatSyncTarget::Observer { focus: None }, false),
    ] {
        let (base, _) = baseline(target);
        client.apply_authoritative_baseline(&host, &base).unwrap();
        assert_eq!(client.country("AAA").unwrap().automatic_missionaries, 0);
        assert_eq!(
            client.province(1).unwrap().conversion.is_some(),
            sees_project
        );
    }
    let (watch, mut watcher) = baseline(SeatSyncTarget::Observer {
        focus: Some("AAA".into()),
    });
    client.apply_authoritative_baseline(&host, &watch).unwrap();
    assert_eq!(watch.initial.own.unwrap().automatic_missionaries, None);
    let mut forged = host.extract_seat_delta(&mut watcher, frame(true), &Default::default(), None);
    forged.own.get_or_insert_default().automatic_missionaries = Some(2);
    assert!(client.apply_authoritative_patch(&host, &forged).is_err());
}

#[test]
fn government_balances_roundtrip_and_clear_after_coalescing() {
    let dict = test_dict();
    let mut merged = CountryOwnPatch::default();
    for balances in [Some([(0, 0), (95_500, -11), (100_000, 0)]), None] {
        let patch = CountryOwnPatch {
            government_balances: Some(balances),
            ..Default::default()
        };
        let mut w = Writer::new(&dict);
        patch.encode(&mut w).unwrap();
        assert_eq!(w.bytes[..4], (1u32 << 10).to_le_bytes());
        let mut r = Reader::new(&dict, &w.bytes);
        merged.merge(CountryOwnPatch::decode(&mut r).unwrap());
        assert_eq!(merged, patch);
        assert!(r.bytes.is_empty());
    }
}

#[test]
fn faith_state_record_roundtrips_signed_values_kinds_and_foci() {
    let dict = faith_dict();
    let empty = FaithResourceState::default();
    assert_eq!(
        decode_faith_state(&dict, &encode_faith_state(&dict, &empty)).unwrap(),
        empty
    );
    for (revision, balance, foci) in [
        (0, Some((FaithResourceKind::Piety, -1_000_000)), &[][..]),
        (
            7,
            Some((FaithResourceKind::Karma, -25_000_000)),
            &["fervor_trade"][..],
        ),
        (
            u64::MAX,
            Some((FaithResourceKind::Harmony, 0)),
            &["fervor_stability", "fervor_trade"][..],
        ),
        (3, None, &["fervor_trade"][..]),
        (4, Some((FaithResourceKind::Fervor, -1)), &[][..]),
        (
            5,
            Some((FaithResourceKind::ChurchPower, 100_000_000)),
            &[][..],
        ),
    ] {
        let original = faith_state(revision, balance, foci);
        let mut w = Writer::new(&dict);
        original.encode(&mut w).unwrap();
        assert_eq!(
            w.dynamic_names, 0,
            "content focus names come from the dictionary"
        );
        assert_eq!(decode_faith_state(&dict, &w.bytes).unwrap(), original);
    }
    let mut original = faith_state(9, None, &["unlisted_focus"]);
    let mut w = Writer::new(&dict);
    original.encode(&mut w).unwrap();
    assert_eq!(w.dynamic_names, 1);
    assert_eq!(decode_faith_state(&dict, &w.bytes).unwrap(), original);
    original = faith_state(9, None, &[]);
    assert_eq!(
        decode_faith_state(&dict, &encode_faith_state(&dict, &original)).unwrap(),
        original
    );
}

#[test]
fn faith_state_record_rejects_corrupt_encodings() {
    let dict = faith_dict();
    let valid = encode_faith_state(
        &dict,
        &faith_state(
            7,
            Some((FaithResourceKind::Fervor, 4_000_000)),
            &["fervor_stability", "fervor_trade"],
        ),
    );
    let mut trailing = valid.clone();
    trailing.push(0);
    assert!(decode_faith_state(&dict, &trailing).is_err());
    assert!(decode_faith_state(&dict, &valid[..valid.len() - 1]).is_err());

    // 非法余额标签。
    let mut bad_tag = Writer::new(&dict);
    bad_tag.var(1);
    bad_tag.bytes.push(6);
    assert!(decode_faith_state(&dict, &bad_tag.bytes).is_err());

    // 重复焦点、非稳定排序、未知名称索引与超限数量。
    let mut duplicate = Writer::new(&dict);
    duplicate.var(1);
    duplicate.bytes.push(0);
    duplicate.var(2);
    duplicate.name("fervor_trade");
    duplicate.name("fervor_trade");
    assert!(decode_faith_state(&dict, &duplicate.bytes).is_err());

    let mut unsorted = Writer::new(&dict);
    unsorted.var(1);
    unsorted.bytes.push(0);
    unsorted.var(2);
    unsorted.name("fervor_trade");
    unsorted.name("fervor_stability");
    assert!(decode_faith_state(&dict, &unsorted.bytes).is_err());

    let mut unknown_name = Writer::new(&dict);
    unknown_name.var(1);
    unknown_name.bytes.push(0);
    unknown_name.var(1);
    unknown_name.bytes.extend(99u16.to_le_bytes());
    assert!(decode_faith_state(&dict, &unknown_name.bytes).is_err());

    let mut count = Writer::new(&dict);
    count.var(0);
    count.bytes.push(0);
    count.var(MAX_SYNC_COLLECTION as u64 + 1);
    assert!(decode_faith_state(&dict, &count.bytes).is_err());
}

#[test]
fn country_own_patch_uses_bit_five_for_faith_whole_row_replacement() {
    let dict = faith_dict();
    let first = faith_state(
        1,
        Some((FaithResourceKind::Fervor, 3_000_000)),
        &["fervor_trade"],
    );
    let original = CountryOwnPatch {
        government_mechanics: Some(state(5)),
        faith_resources: Some(first.clone()),
        ..Default::default()
    };
    let mut w = Writer::new(&dict);
    original.encode(&mut w).unwrap();
    let mask = u32::from_le_bytes(w.bytes[..4].try_into().unwrap());
    assert_eq!(mask, (1 << 4) | (1 << 5));
    let mut r = Reader::new(&dict, &w.bytes);
    assert_eq!(CountryOwnPatch::decode(&mut r).unwrap(), original);
    assert!(r.bytes.is_empty());
    // 仅信仰行时 own 位图严格为 bit5，不牵连 B 的 bit4。
    let faith_only = CountryOwnPatch {
        faith_resources: Some(first.clone()),
        ..Default::default()
    };
    let mut w_only = Writer::new(&dict);
    faith_only.encode(&mut w_only).unwrap();
    let only_mask = u32::from_le_bytes(w_only.bytes[..4].try_into().unwrap());
    assert_eq!(only_mask, 1 << 5);
    assert_eq!(
        CountryOwnPatch::decode(&mut Reader::new(&dict, &w_only.bytes)).unwrap(),
        faith_only
    );

    // 拒绝未知位。
    let mut unknown = w.bytes.clone();
    unknown[..4].copy_from_slice(&(1u32 << 31).to_le_bytes());
    assert!(CountryOwnPatch::decode(&mut Reader::new(&dict, &unknown)).is_err());
    // bit5 置位但行载荷截断必须拒绝。
    assert!(CountryOwnPatch::decode(&mut Reader::new(&dict, &w_only.bytes[..5])).is_err());

    // 整行替换：清空余额与焦点仍保留修订号，且不保留旧焦点。
    let cleared = faith_state(2, None, &[]);
    let mut merged = original.clone();
    Merge::merge(
        &mut merged,
        CountryOwnPatch {
            faith_resources: Some(cleared.clone()),
            ..Default::default()
        },
    );
    assert_eq!(merged.faith_resources, Some(cleared));
    assert_eq!(merged.government_mechanics, original.government_mechanics);
    // 仅 B 行更新不覆盖信仰行。
    let mut kept = original.clone();
    Merge::merge(
        &mut kept,
        CountryOwnPatch {
            government_mechanics: Some(state(6)),
            ..Default::default()
        },
    );
    assert_eq!(kept.faith_resources, Some(first));
    assert_eq!(kept.government_mechanics, Some(state(6)));
}

#[test]
fn faith_state_record_preserves_signed_and_varint_boundaries() {
    let dict = faith_dict();
    for (revision, kind, micro, foci) in [
        (0, FaithResourceKind::Piety, i64::MIN, &[][..]),
        (
            u64::MAX,
            FaithResourceKind::Karma,
            i64::MAX,
            &["fervor_trade"][..],
        ),
        (7, FaithResourceKind::Harmony, -1, &[][..]),
        (7, FaithResourceKind::Fervor, 0, &[][..]),
        (1, FaithResourceKind::Fervor, 1, &["fervor_stability"][..]),
    ] {
        let original = faith_state(revision, Some((kind, micro)), foci);
        let mut w = Writer::new(&dict);
        original.encode(&mut w).unwrap();
        assert_eq!(w.dynamic_names, 0);
        let decoded = decode_faith_state(&dict, &w.bytes).unwrap();
        assert_eq!(decoded, original, "{kind:?} {micro} {revision}");
    }
    // 变长整数第 10 字节超过 1 视为溢出，不得回绕。
    let mut overflow = Writer::new(&dict);
    overflow.bytes.extend([0x80; 9]);
    overflow.bytes.push(0x02);
    overflow.bytes.extend([0, 0]);
    assert!(decode_faith_state(&dict, &overflow.bytes).is_err());
    // 负余额 zigzag 边界编码后长度有限且可逆。
    let min = faith_state(0, Some((FaithResourceKind::Piety, i64::MIN)), &[]);
    let wire = encode_faith_state(&dict, &min);
    assert!(wire.len() <= 16);
    assert_eq!(decode_faith_state(&dict, &wire).unwrap(), min);
    // 压缩/展开边界拒绝超限与截断输入（与帧载荷共用）。
    let small = compress(&[1, 2, 3, 4], 64).unwrap();
    assert_eq!(expand(&small, 64).unwrap(), vec![1, 2, 3, 4]);
    assert!(compress(&[0; 128], 8).is_err());
    assert!(expand(&small[..small.len() - 1], 64).is_err());
    assert!(expand(&small, 2).is_err());
}

#[test]
fn dictionary_includes_all_content_mechanic_names_deterministically() {
    let opening = augustus_eu4::world::OpeningWorld::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .unwrap();
    let rules = GovernmentRules {
        mechanics: BTreeMap::from([(
            "mech_x".to_owned(),
            serde_json::from_value::<GovernmentMechanicDef>(serde_json::json!({
                "id": "mech_x",
                "powers": [{"id": "power_x", "max": 1000}],
                "interactions": [
                    {"id": "action_x", "cooldown_years": 5, "cooldown_token": "token_x"},
                    {"id": "action_y", "cooldown_years": 0}
                ]
            }))
            .unwrap(),
        )]),
        ..GovernmentRules::default()
    };
    let world = opening.state().clone().with_government_rules(rules);
    let first = WireDictionary::new(&world).unwrap();
    let second = WireDictionary::new(&world).unwrap();
    assert_eq!(first.names, second.names);
    for name in ["mech_x", "power_x", "action_x", "token_x", "action_y"] {
        assert!(first.index.contains_key(name), "missing {name}");
    }
}

#[test]
fn dictionary_includes_all_declared_faith_names_beyond_current_state() {
    use augustus_core::script::{ScriptCatalog, TriggerExpr, WeightSpec};
    use augustus_core::{
        FaithFeatures, FaithResourceRules, FaithSupport, FaithSupportScope, FervorFocusDef,
    };
    let opening = augustus_eu4::world::OpeningWorld::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .unwrap();
    let focus = |id: &str| FervorFocusDef {
        id: id.to_owned(),
        cost_micro: Some(3_000_000),
        cost_declared: true,
        potential: TriggerExpr::Always(true),
        potential_declared: true,
        trigger: TriggerExpr::Always(true),
        trigger_declared: true,
        trigger_empty: true,
        effect_modifiers: vec![],
        effect_declared: true,
        effect_empty: false,
        unsupported_effect_keys: vec![],
        invalid_effect_keys: vec![],
        ai_will_do: WeightSpec::default(),
        ai_will_do_declared: false,
        unsupported_keys: vec![],
        unknown_keys: vec![],
        potential_false: false,
        support: FaithSupport::new(FaithSupportScope::Action),
        blocking: vec![],
    };
    let mut rules = FaithResourceRules::default();
    rules.features.insert(
        "unused_religion".to_owned(),
        FaithFeatures {
            religion: "unused_religion".to_owned(),
            group: "unused_group".to_owned(),
            ..FaithFeatures::default()
        },
    );
    rules
        .foci
        .insert("unused_focus_a".to_owned(), focus("unused_focus_a"));
    rules
        .foci
        .insert("unused_focus_b".to_owned(), focus("unused_focus_b"));
    let catalog = ScriptCatalog {
        faith_rules: rules,
        ..ScriptCatalog::default()
    };
    let world = opening.state().clone().with_script_catalog(catalog);
    let first = WireDictionary::new(&world).unwrap();
    let second = WireDictionary::new(&world).unwrap();
    assert_eq!(first.names, second.names);
    let unique: BTreeSet<_> = first.names.iter().collect();
    assert_eq!(unique.len(), first.names.len());
    for name in ["unused_religion", "unused_focus_a", "unused_focus_b"] {
        assert!(first.index.contains_key(name), "missing {name}");
    }
    // 未活跃或未持有也不影响字典内容。
    assert!(
        world
            .country_entries()
            .all(|(_, c)| c.faith_resources().is_empty())
    );
}

#[test]
fn parliament_own_row_preserves_order_and_rejects_noncanonical_seats_and_wrong_domains() {
    let mut dict = policy_dict();
    dict.parliament = DictionaryDomains {
        provinces: [1, 3, 7].into(),
        issues: ["adm_a".into(), "adm_b".into()].into(),
        bribes: ["adm_b".into(), "dip_a".into()].into(),
        ..Default::default()
    };
    let day = GameDate::new(1450, 1, 1).unwrap();
    let mut last = CountryOwnPatch::default();
    for phase in [
        ParliamentPhase::Idle,
        ParliamentPhase::Offered {
            drawn_on: day,
            issues: vec!["adm_b".into(), "adm_a".into()],
        },
        ParliamentPhase::Enacted {
            issue_id: "adm_b".into(),
            passed_on: day,
            until: day.checked_add_months(12).unwrap(),
        },
        ParliamentPhase::Debating {
            issue_id: "adm_a".into(),
            started_on: day,
            votes: [
                (1, SeatVote::Backing),
                (3, SeatVote::Opposed { bribe_id: None }),
                (
                    7,
                    SeatVote::Opposed {
                        bribe_id: Some("dip_a".into()),
                    },
                ),
            ]
            .into(),
        },
    ] {
        let row = CountryOwnPatch {
            parliament: Some(ParliamentState {
                revision: 8,
                seats: [1, 3, 7].into(),
                phase,
            }),
            ..Default::default()
        };
        let mut writer = Writer::new(&dict);
        row.encode(&mut writer).unwrap();
        let bytes = writer.bytes;
        assert_eq!(&bytes[..4], &(1u32 << 7).to_le_bytes());
        let decode = |data: &[u8]| CountryOwnPatch::decode(&mut Reader::new(&dict, data));
        assert_eq!(decode(&bytes).unwrap(), row);
        for end in 4..bytes.len() {
            assert!(decode(&bytes[..end]).is_err())
        }
        for (index, value) in [(7, 1), (7, 9), (9, 4)] {
            let mut bad = bytes.clone();
            bad[index] = value;
            assert!(decode(&bad).is_err());
        }
        if bytes[9] == 2 {
            let mut bad = bytes.clone();
            bad[10..12].copy_from_slice(&dict.index["dip_a"].to_le_bytes());
            assert!(decode(&bad).is_err());
        }
        last.merge(row);
    }
    let cleared = ParliamentState {
        revision: 9,
        ..Default::default()
    };
    last.merge(CountryOwnPatch {
        parliament: Some(cleared.clone()),
        ..Default::default()
    });
    assert_eq!(last.parliament, Some(cleared));
    assert!(serde_json::from_str::<CountryOwnPatch>(r#"{"parliament":null}"#).is_err());
}

fn policy_dict() -> WireDictionary {
    let names = vec![
        "FRA".to_owned(),
        "adm_a".to_owned(),
        "adm_b".to_owned(),
        "dip_a".to_owned(),
    ];
    let index = names
        .iter()
        .enumerate()
        .map(|(index, name)| (name.clone(), index as u16))
        .collect();
    WireDictionary {
        names,
        index,
        parliament: Default::default(),
    }
}

fn policy_state(revision: u64, entries: &[(&str, (i16, u8, u8))]) -> PolicyState {
    PolicyState::new(
        revision,
        entries
            .iter()
            .map(|(id, (year, month, day))| {
                (
                    (*id).to_owned(),
                    ActivePolicy::new(GameDate::new(*year, *month, *day).unwrap()),
                )
            })
            .collect(),
    )
}

fn encode_policy_state(dict: &WireDictionary, state: &PolicyState) -> Vec<u8> {
    let mut w = Writer::new(dict);
    state.encode(&mut w).unwrap();
    w.bytes
}

fn decode_policy_state(dict: &WireDictionary, bytes: &[u8]) -> Result<PolicyState> {
    let mut r = Reader::new(dict, bytes);
    let state = PolicyState::decode(&mut r)?;
    if !r.bytes.is_empty() {
        return Err(invalid());
    }
    Ok(state)
}

#[test]
fn policy_state_record_roundtrips_revisions_and_rejects_corrupt_rows() {
    let dict = policy_dict();
    for (revision, entries) in [
        (0, &[][..]),
        (7, &[][..]),
        (u64::MAX, &[("adm_a", (1444, 11, 11))][..]),
        (
            300,
            &[("adm_a", (1444, 11, 11)), ("adm_b", (1450, 1, 1))][..],
        ),
        (1, &[("dip_a", (1444, 11, 11))][..]),
    ] {
        let original = policy_state(revision, entries);
        let mut w = Writer::new(&dict);
        original.encode(&mut w).unwrap();
        assert_eq!(w.dynamic_names, 0);
        assert_eq!(
            decode_policy_state(&dict, &w.bytes).unwrap(),
            original,
            "revision {revision}"
        );
    }

    let valid = encode_policy_state(&dict, &policy_state(7, &[("adm_a", (1444, 11, 11))]));
    // 截断、尾随字节、非法计数与越界字典名称。
    assert!(decode_policy_state(&dict, &valid[..valid.len() - 1]).is_err());
    let mut trailing = valid.clone();
    trailing.push(0);
    assert!(decode_policy_state(&dict, &trailing).is_err());
    let mut count = Writer::new(&dict);
    count.var(0);
    count.var(MAX_SYNC_COLLECTION as u64 + 1);
    assert!(decode_policy_state(&dict, &count.bytes).is_err());
    let mut unknown_name = Writer::new(&dict);
    unknown_name.var(0);
    unknown_name.var(1);
    unknown_name.bytes.extend(99u16.to_le_bytes());
    assert!(decode_policy_state(&dict, &unknown_name.bytes).is_err());
    let mut bad_date = Writer::new(&dict);
    bad_date.var(0);
    bad_date.var(1);
    bad_date.name("adm_a");
    bad_date.bytes.extend(1444i16.to_le_bytes());
    bad_date.bytes.extend([13, 1]);
    assert!(decode_policy_state(&dict, &bad_date.bytes).is_err());
    // 非规范 varint（过长编码与第 10 字节溢出）拒绝。
    assert!(decode_policy_state(&dict, &[0x80, 0x00, 0x00]).is_err());
    assert!(decode_policy_state(&dict, &[0x00, 0x80, 0x00]).is_err());
    let mut overflow = vec![0x80; 9];
    overflow.push(0x02);
    overflow.extend([0, 0]);
    assert!(decode_policy_state(&dict, &overflow).is_err());
    // 重复与乱序 ID 拒绝。
    let mut duplicate = Writer::new(&dict);
    duplicate.var(1);
    duplicate.var(2);
    for _ in 0..2 {
        duplicate.name("adm_a");
        write_date(&mut duplicate, GameDate::new(1444, 11, 11).unwrap());
    }
    assert!(decode_policy_state(&dict, &duplicate.bytes).is_err());
    let mut unsorted = Writer::new(&dict);
    unsorted.var(1);
    unsorted.var(2);
    unsorted.name("adm_b");
    write_date(&mut unsorted, GameDate::new(1444, 11, 11).unwrap());
    unsorted.name("adm_a");
    write_date(&mut unsorted, GameDate::new(1444, 11, 11).unwrap());
    assert!(decode_policy_state(&dict, &unsorted.bytes).is_err());
}

#[test]
fn country_own_patch_uses_bit_six_for_policy_whole_row_replacement() {
    let dict = policy_dict();
    let first = policy_state(1, &[("adm_a", (1444, 11, 11))]);
    let original = CountryOwnPatch {
        policies: Some(first.clone()),
        ..Default::default()
    };
    let mut w = Writer::new(&dict);
    original.encode(&mut w).unwrap();
    let mask = u32::from_le_bytes(w.bytes[..4].try_into().unwrap());
    assert_eq!(mask, 1 << 6);
    let encoded = w.bytes;
    let mut r = Reader::new(&dict, &encoded);
    assert_eq!(CountryOwnPatch::decode(&mut r).unwrap(), original);
    assert!(r.bytes.is_empty());

    let mut unknown_bit = encoded.clone();
    unknown_bit[..4].copy_from_slice(&(1u32 << 31).to_le_bytes());
    assert!(CountryOwnPatch::decode(&mut Reader::new(&dict, &unknown_bit)).is_err());
    assert!(CountryOwnPatch::decode(&mut Reader::new(&dict, &encoded[..5])).is_err());
    assert!(CountryOwnPatch::decode(&mut Reader::new(&dict, &encoded[..4])).is_err());

    // Other private rows do not carry bit 6; null is not a valid row value.
    let other = CountryOwnPatch {
        faith_resources: Some(FaithResourceState::default()),
        ..Default::default()
    };
    let mut w_other = Writer::new(&dict);
    other.encode(&mut w_other).unwrap();
    assert_eq!(
        u32::from_le_bytes(w_other.bytes[..4].try_into().unwrap()),
        1 << 5
    );
    assert!(serde_json::from_str::<CountryOwnPatch>(r#"{"policies":null}"#).is_err());
    let absent: CountryOwnPatch = serde_json::from_str("{}").unwrap();
    assert!(absent.policies.is_none());
    let present: CountryOwnPatch = serde_json::from_str(
        r#"{"policies":{"revision":1,"active":{"adm_a":{"started_on":"1444.11.11"}}}}"#,
    )
    .unwrap();
    assert_eq!(present.policies, Some(first.clone()));

    // Whole-row replacement: clear keeps a new revision and does not union.
    let cleared = policy_state(2, &[]);
    let mut merged = original.clone();
    Merge::merge(
        &mut merged,
        CountryOwnPatch {
            policies: Some(cleared.clone()),
            ..Default::default()
        },
    );
    assert_eq!(merged.policies, Some(cleared));
    let mut kept = original;
    Merge::merge(
        &mut kept,
        CountryOwnPatch {
            faith_resources: Some(FaithResourceState::default()),
            ..Default::default()
        },
    );
    assert_eq!(kept.policies, Some(first));
}

#[test]
fn policy_wire_payload_rejects_unknown_dictionary_targets_and_keeps_own_roundtrip() {
    let dict = policy_dict();
    let delta = |policies: PolicyState| AuthoritativeDelta {
        target: SeatSyncTarget::Country("FRA".into()),
        date: GameDate::new(1444, 11, 11).unwrap(),
        month_ticked: false,
        visibility: vec![],
        provinces: Default::default(),
        province_progress: Default::default(),
        countries: Default::default(),
        forgotten: Default::default(),
        bankrupt_until: Default::default(),
        own: Some(CountryOwnPatch {
            policies: Some(policies),
            ..Default::default()
        }),
        budget: None,
        monthly_power: None,
        tables: Default::default(),
        lists: Default::default(),
        events: vec![],
    };
    let state = policy_state(3, &[("adm_a", (1444, 11, 11))]);
    let wire = encode_delta(&dict, &delta(state.clone())).unwrap();
    let decoded = decode_delta(&dict, &wire).unwrap();
    assert_eq!(decoded.own.unwrap().policies, Some(state));

    // 未列入字典的未知政策 ID 在编码期拒绝。
    let ghost = policy_state(4, &[("ghost_act", (1444, 11, 11))]);
    assert!(encode_delta(&dict, &delta(ghost)).is_err());
    // 解码侧越界字典索引拒绝：用含 ghost 的字典编码，再用缺少该名的字典解码。
    let mut extended = policy_dict();
    extended.index.insert("ghost_act".into(), 4);
    extended.names.push("ghost_act".into());
    let ghost = policy_state(4, &[("ghost_act", (1444, 11, 11))]);
    let ghost_wire = encode_delta(&extended, &delta(ghost)).unwrap();
    assert!(decode_delta(&dict, &ghost_wire).is_err());
}

#[test]
fn dictionary_includes_all_declared_policy_names_beyond_current_state() {
    use augustus_core::script::{ScriptCatalog, TriggerExpr};
    use augustus_core::{
        MonarchPowerKind, PolicyClass, PolicyDef, PolicyDisabledDef, PolicyParams, PolicyRules,
        PolicySupport,
    };
    let opening = augustus_eu4::world::OpeningWorld::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .unwrap();
    let def = |id: &str| PolicyDef {
        id: id.to_owned(),
        power: MonarchPowerKind::Adm,
        potential: TriggerExpr::Always(true),
        allow: TriggerExpr::Always(true),
        modifiers: vec![],
        effect: vec![],
        removed_effect: vec![],
        effect_declared: true,
        removed_effect_declared: true,
        class: PolicyClass::FirstBatch,
        support: PolicySupport::new(),
    };
    let rules = PolicyRules {
        params: PolicyParams::default(),
        definitions: BTreeMap::from([
            ("unused_policy_a".to_owned(), def("unused_policy_a")),
            ("unused_policy_b".to_owned(), def("unused_policy_b")),
            ("FRA".to_owned(), def("FRA")),
        ]),
        disabled: BTreeMap::from([(
            "disabled_policy".to_owned(),
            PolicyDisabledDef {
                id: "disabled_policy".to_owned(),
                power: None,
                missing_fields: BTreeSet::new(),
                support: PolicySupport::new(),
            },
        )]),
        slot_value_issues: vec![],
    };
    let catalog = ScriptCatalog {
        policy_rules: rules,
        ..ScriptCatalog::default()
    };
    let world = opening.state().clone().with_script_catalog(catalog);
    let first = WireDictionary::new(&world).unwrap();
    let second = WireDictionary::new(&world).unwrap();
    assert_eq!(first.names, second.names);
    let unique: BTreeSet<_> = first.names.iter().collect();
    assert_eq!(unique.len(), first.names.len());
    for name in [
        "unused_policy_a",
        "unused_policy_b",
        "disabled_policy",
        "FRA",
    ] {
        assert!(first.index.contains_key(name), "missing {name}");
    }
    assert_eq!(
        first.names.iter().filter(|name| *name == "FRA").count(),
        1,
        "cross-domain duplicate string shares one code"
    );
    assert!(world.country("FRA").is_some());
}

#[test]
fn province_wire_merges_great_projects_without_overwriting_map_markers() {
    let dict = test_dict();
    let mut patch = ProvinceSyncPatch {
        trade_company_member: Some(true),
        revolution: Some(RevolutionMarker {
            center: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    patch.merge(ProvinceSyncPatch {
        great_projects: Some(BTreeMap::from([(
            "test_project".into(),
            augustus_core::GreatProjectState {
                tier: Some(2),
                task: None,
            },
        )])),
        ..Default::default()
    });
    let mut w = Writer::new(&dict);
    patch.encode(&mut w).unwrap();
    assert_eq!(&w.bytes[..4], &(0b111u32 << 22).to_le_bytes());
    let mut r = Reader::new(&dict, &w.bytes);
    assert_eq!(ProvinceSyncPatch::decode(&mut r).unwrap(), patch);
    assert!(r.bytes.is_empty());
}

#[test]
fn repeated_mechanic_rows_roundtrip_in_less_space_than_fast_deflate() {
    let dict = test_dict();
    let raw: Vec<_> = (1..=512)
        .flat_map(|serial| encode_state(&dict, &state(serial)))
        .collect();
    let mut fast = DeflateEncoder::new(Vec::new(), Compression::fast());
    fast.write_all(&raw).unwrap();
    let fast = fast.finish().unwrap();
    let encoded = compress(&raw, MAX_FRAME).unwrap();
    assert_eq!(expand(&fast, MAX_FRAME).unwrap(), raw);
    assert_eq!(expand(&encoded, MAX_FRAME).unwrap(), raw);
    assert!(
        encoded.len() < fast.len(),
        "{} >= {}",
        encoded.len(),
        fast.len()
    );
}

#[test]
fn infrastructure_merge_distinguishes_unchanged_zero_and_redaction() {
    let dict = test_dict();
    let mut patch = ProvinceSyncPatch::default();
    for (revision, levels) in [(1, 1), (2, 0), (3, 1), (4, 0)] {
        let state = Some(augustus_core::Infrastructure { revision, levels });
        patch.merge(ProvinceSyncPatch {
            infrastructure: Some(state),
            ..Default::default()
        });
        patch.merge(ProvinceSyncPatch::default());
        assert_eq!(patch.infrastructure, Some(state));
        let mut w = Writer::new(&dict);
        patch.encode(&mut w).unwrap();
        assert_eq!(&w.bytes[..4], &(1_u32 << 25).to_le_bytes());
        assert_eq!(
            ProvinceSyncPatch::decode(&mut Reader::new(&dict, &w.bytes)).unwrap(),
            patch
        );
    }
    patch.merge(ProvinceSyncPatch {
        infrastructure: Some(None),
        ..Default::default()
    });
    let mut w = Writer::new(&dict);
    patch.encode(&mut w).unwrap();
    assert_eq!(
        ProvinceSyncPatch::decode(&mut Reader::new(&dict, &w.bytes))
            .unwrap()
            .infrastructure,
        Some(None)
    );
}

#[test]
fn flagship_fleet_requires_the_ship_and_the_original_builder() {
    let dict = test_dict();
    let fleet = Fleet {
        country: "AAA".into(),
        province: 4,
        ships: [(11, "light".into()), (23, "heavy".into())].into(),
        mission: None,
        condition: Default::default(),
        movement: None,
        admiral: Some(1),
        retreating: false,
        explorer: false,
        flagships: [(11, "AAA".into()), (23, "BBB".into())].into(),
    };
    let mut writer = Writer::new(&dict);
    fleet.encode(&mut writer).unwrap();
    let mut reader = Reader::new(&dict, &writer.bytes);
    assert_eq!(Fleet::decode(&mut reader).unwrap(), fleet);
    assert!(reader.bytes.is_empty());
    for end in 0..writer.bytes.len() {
        assert!(Fleet::decode(&mut Reader::new(&dict, &writer.bytes[..end])).is_err());
    }
    let mut invalid = fleet;
    invalid.flagships = [(99, "BBB".into())].into();
    let mut writer = Writer::new(&dict);
    invalid.encode(&mut writer).unwrap();
    assert!(Fleet::decode(&mut Reader::new(&dict, &writer.bytes)).is_err());
}

#[test]
fn faith_state_record_preserves_doom_and_rejects_an_invalid_balance() {
    let dict = test_dict();
    let state = FaithResourceState::new_doom(2, 5_000_001).unwrap();
    let bytes = encode_faith_state(&dict, &state);
    assert_eq!(bytes[1], 6);
    let mut mixed = serde_json::to_value(&state).unwrap();
    mixed["balance"] =
        serde_json::to_value(FaithBalance::new(FaithResourceKind::Piety, 1)).unwrap();
    let mixed: FaithResourceState = serde_json::from_value(mixed).unwrap();
    assert!(mixed.encode(&mut Writer::new(&dict)).is_err());
    assert_eq!(decode_faith_state(&dict, &bytes).unwrap(), state);
    for (revision, value, foci) in [(0, 1, 0), (1, 0, 0), (1, 1_200_000_001, 0), (1, 1, 1)] {
        let mut w = Writer::new(&dict);
        w.var(revision);
        w.bytes.push(6);
        w.var(value);
        w.var(foci);
        assert!(decode_faith_state(&dict, &w.bytes).is_err());
    }
}

#[test]
fn isolationism_preserves_zero_and_rejects_mixed_rows() {
    let dict = test_dict();
    let state = FaithResourceState::new_isolation(3, 0).unwrap();
    let bytes = encode_faith_state(&dict, &state);
    assert_eq!(bytes, [3, 7, 0, 0]);
    assert_eq!(decode_faith_state(&dict, &bytes).unwrap(), state);
    for bytes in [
        &[0, 7, 0, 0][..],
        &[3, 7, 1, 1],
        &[3, 7, 128, 0, 0],
        &[3, 7],
        &[3, 7, 255, 255, 255, 255, 16, 0],
    ] {
        assert!(decode_faith_state(&dict, bytes).is_err());
    }
    let mut mixed = serde_json::to_value(state).unwrap();
    mixed["doom_twelfths"] = 1.into();
    let mixed: FaithResourceState = serde_json::from_value(mixed).unwrap();
    assert!(mixed.encode(&mut Writer::new(&dict)).is_err());
}
