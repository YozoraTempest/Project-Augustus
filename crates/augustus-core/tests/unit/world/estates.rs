// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::world::trade::test_fixtures::military_rules;
use crate::{
    Command, Country, LedgerPolicy, Province, ProvinceKind,
    query::{QueryRequest, QueryResponse},
    script::{EffectStmt, TriggerExpr},
    sync::SeatSyncTarget,
};

fn single_country() -> World {
    let mut country = Country::new("AAA");
    country.capital = Some(1);
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.development.tax = Some(1);
    province.development.production = Some(1);
    province.development.manpower = Some(1);
    World::new(
        [country],
        BTreeMap::from([(1, province)]),
        [1],
        [],
        military_rules(),
        [],
    )
    .unwrap()
}

#[test]
fn crown_land_gaps_apply_no_effect_to_queries_or_country_modifiers() {
    let world = single_country();
    let date = GameDate::new(1444, 11, 11).unwrap();
    let bonus = |key: &str, from, to, amount: i32| CrownLandBonusDef {
        key: key.into(),
        range_from_milli: from,
        range_to_milli: to,
        modifiers: vec![(K::MaxAbsolutism, Value::Flat(Money::from(amount)))],
    };
    let mut rules = EstateRules {
        definitions: vec![EstateDef {
            id: "guild".into(),
            trigger: crate::script::TriggerExpr::Always(true),
            ..Default::default()
        }],
        ..Default::default()
    };
    // 即使本国没有能提供同键的特权，王领档位也要独立结算。
    rules.privileges.insert(
        "unheld".into(),
        EstatePrivilegeDef {
            id: "unheld".into(),
            estate_id: "guild".into(),
            max_absolutism: -1,
            ..Default::default()
        },
    );
    rules.crown_land.bonuses = vec![
        bonus("low", 20_000, 30_000, -3),
        bonus("high", 50_000, 60_000, 7),
    ];

    for (share, key, amount) in [
        (29_999, Some("low"), -3),
        (30_000, None, 0),
        (49_999, None, 0),
        (50_000, Some("high"), 7),
    ] {
        rules.crown_land.min_distributed_crownland_milli = share;
        let world = world
            .clone()
            .with_estates(rules.clone(), Default::default());
        let QueryResponse::EstatesOverview(view) = world.execute_query(
            &SeatSyncTarget::Country("AAA".into()),
            &[],
            LedgerPolicy::Standard,
            date,
            &QueryRequest::EstatesOverview,
        ) else {
            panic!("expected estates overview");
        };
        assert_eq!(view.crown_land_milli, share);
        assert_eq!(view.crown_land_bonus_key.as_deref(), key, "{share}");
        let expected = key.map(|_| (K::MaxAbsolutism, Value::Flat(Money::from(amount))));
        assert_eq!(
            view.crown_land_modifiers.as_slice(),
            expected.as_slice(),
            "{share}"
        );
        let breakdown = world
            .country_modifier_breakdown("AAA", K::MaxAbsolutism)
            .unwrap();
        let crown_effects: Vec<_> = breakdown
            .entries
            .iter()
            .filter_map(|entry| match &entry.source {
                Source::CrownLand { level_key } => Some((level_key.as_str(), entry.value)),
                _ => None,
            })
            .collect();
        let expected = key.map(|key| (key, Value::Flat(Money::from(amount))));
        assert_eq!(crown_effects.as_slice(), expected.as_slice(), "{share}");
    }
}

#[test]
fn estate_breakdown_keeps_duplicate_values_and_uses_current_loyalty_and_rules() {
    let bundle = |values: &[i64]| EstateModifierBundle {
        modifiers: values
            .iter()
            .map(|&value| (K::TradeEfficiency, Value::Permille(value)))
            .collect(),
        ..Default::default()
    };
    let date = GameDate::new(1444, 11, 11).unwrap();
    let mut rules = EstateRules {
        definitions: vec![
            EstateDef {
                id: "guild".into(),
                trigger: TriggerExpr::Always(true),
                base_influence_milli: 50_000,
                country_modifier_happy: bundle(&[80]),
                land_ownership_modifier: bundle(&[80]),
                ..Default::default()
            },
            EstateDef {
                id: "guild".into(),
                country_modifier_neutral: bundle(&[900]),
                ..Default::default()
            },
        ],
        angry_threshold_milli: 30_000,
        happy_threshold_milli: 60_000,
        influence_levels_milli: [10_000, 40_000, 60_000],
        privileges: BTreeMap::from([(
            "charter".into(),
            EstatePrivilegeDef {
                id: "charter".into(),
                estate_id: "guild".into(),
                benefits: bundle(&[10, 10]),
                penalties: bundle(&[-5]),
                modifier_by_land_ownership: bundle(&[20]),
                conditional_modifiers: vec![ConditionalModifier {
                    trigger: TriggerExpr::EstateLoyalty {
                        estate: "guild".into(),
                        value_milli: 60_000,
                    },
                    bundle: bundle(&[50, 50]),
                    scale: ConditionalScale::Loyalty,
                    is_bad: false,
                }],
                ..Default::default()
            },
        )]),
        ..Default::default()
    };
    rules.crown_land.interactions.push(CrownLandInteractionDef {
        id: "festival".into(),
        cooldown_months: 60,
        trigger: TriggerExpr::Always(true),
        effect: vec![EffectStmt::AddEstateLoyalty {
            estate: "guild".into(),
            value_milli: 25_000,
        }],
        ai_will_do: Default::default(),
    });
    let mut state = EstateState::default();
    state.countries.insert(
        "AAA".into(),
        CountryEstateState {
            crown_land_milli: 75_000,
            slots: BTreeMap::from([(
                "guild".into(),
                CountryEstateSlot {
                    loyalty_milli: 50_000,
                    land_share_milli: 25_000,
                    privileges: vec![GrantedPrivilege {
                        id: "charter".into(),
                        granted_on: date,
                        cooldown_until: None,
                    }],
                    ..Default::default()
                },
            )]),
            ..Default::default()
        },
    );
    let mut world = single_country().with_estates(rules.clone(), state);
    let values = |world: &World| {
        let mut status = Vec::new();
        let mut privilege = Vec::new();
        let breakdown = world
            .country_modifier_breakdown("AAA", K::TradeEfficiency)
            .unwrap();
        for entry in breakdown.entries {
            match (entry.source, entry.value) {
                (Source::EstateStatus { estate_id }, Value::Permille(v))
                    if estate_id == "guild" =>
                {
                    status.push(v);
                }
                (Source::EstatePrivilege { privilege_id }, Value::Permille(v))
                    if privilege_id == "charter" =>
                {
                    privilege.push(v);
                }
                _ => {}
            }
        }
        (status, privilege)
    };
    assert_eq!(values(&world), (vec![20], vec![-5, 5, 10, 10]));
    world
        .execute(
            Command::TriggerCrownLandInteraction {
                country: "AAA".into(),
                interaction_id: "festival".into(),
            },
            date,
        )
        .unwrap();
    assert_eq!(values(&world), (vec![20, 60], vec![-5, 5, 10, 10, 37, 37]));
    rules.privileges.clear();
    let replacement = world.clone().with_estates(rules, world.estates().clone());
    assert_eq!(values(&replacement), (vec![20, 60], vec![]));
    assert_eq!(values(&world), (vec![20, 60], vec![-5, 5, 10, 10, 37, 37]));
}

fn guild_rules() -> EstateRules {
    let key = K::TradeEfficiency;
    let mut rules = EstateRules {
        max_concurrent_privileges: 3,
        definitions: vec![EstateDef {
            id: "guild".into(),
            trigger: TriggerExpr::Always(true),
            privileges: vec!["a".into(), "z".into(), "other".into()],
            ..Default::default()
        }],
        ..Default::default()
    };
    for (name, values) in [("a", vec![0]), ("z", vec![-8, -8]), ("other", vec![])] {
        let mut privilege = EstatePrivilegeDef {
            id: name.into(),
            estate_id: "guild".into(),
            is_valid: TriggerExpr::Always(true),
            can_select: TriggerExpr::Always(true),
            can_revoke: TriggerExpr::Always(true),
            ..Default::default()
        };
        for value in values {
            privilege
                .benefits
                .modifiers
                .push((key, Value::Permille(value)));
        }
        rules.privileges.insert(name.into(), privilege);
    }
    rules
}

#[test]
fn privilege_only_key_keeps_held_order_and_rechecks_after_revoke() {
    let day = GameDate::new(1444, 11, 11).unwrap();
    let key = K::TradeEfficiency;
    let read = |w: &World| {
        let mut out = ModifierAccumulator::new(key);
        w.collect_estate_modifiers("AAA", key, &mut out);
        out.entries()
            .iter()
            .map(|entry| {
                let (Source::EstatePrivilege { privilege_id }, Value::Permille(value)) =
                    (&entry.source, entry.value)
                else {
                    panic!("unexpected modifier")
                };
                (privilege_id.clone(), value)
            })
            .collect::<Vec<_>>()
    };
    let grant = |id: &str| Command::GrantEstatePrivilege {
        country: "AAA".into(),
        estate_id: "guild".into(),
        privilege_id: id.into(),
    };
    let mut w = single_country().with_estates(guild_rules(), Default::default());
    assert!(read(&w).is_empty());
    w.execute(grant("other"), day).unwrap();
    assert!(read(&w).is_empty());
    w.execute(grant("z"), day).unwrap();
    w.execute(grant("a"), day).unwrap();
    let before = w.clone();
    w.execute(
        Command::RevokeEstatePrivilege {
            country: "AAA".into(),
            estate_id: "guild".into(),
            privilege_id: "z".into(),
        },
        day,
    )
    .unwrap();
    assert_eq!(read(&w), [("a".into(), 0)]);
    assert_eq!(
        read(&before),
        [("z".into(), -8), ("z".into(), -8), ("a".into(), 0)]
    );
}

#[test]
fn revoke_hook_reads_new_privileges_before_commit_and_rolls_back_on_failure() {
    use crate::script::{CompareOp, EventDef, Metric, ScopeKind, ScriptCatalog};
    let mut rules = guild_rules();
    let day = GameDate::new(1444, 11, 30).unwrap();
    let key = K::TradeEfficiency;
    let read = |w: &World| w.country_modifier_breakdown("AAA", key).unwrap();
    let script = |w: &World| {
        let state = w.script_state();
        assert!(state.pending_events.is_empty());
        (
            state.scheduled_events.clone(),
            state.next_scheduled_seq,
            state.next_event_instance_id,
            state.rng.state(),
            state.rng.count(),
        )
    };
    let mut catalog = ScriptCatalog::default();
    let event = EventDef {
        id: "guild_notice".into(),
        kind: ScopeKind::Country,
        title_key: "title".into(),
        desc_key: "desc".into(),
        picture_key: None,
        trigger: TriggerExpr::Always(true),
        mtth: None,
        is_triggered_only: true,
        fire_only_once: false,
        hidden: true,
        immediate: vec![],
        options: vec![],
        after: vec![],
    };
    let schedule = |days, random| EffectStmt::ScheduleEvent {
        kind: ScopeKind::Country,
        id: event.id.clone(),
        days,
        random,
    };
    // 撤销回调先读空键，再授予同日生效的特权，并在回调内重新查询。
    let check = |op, body| EffectStmt::If {
        branches: vec![(
            TriggerExpr::Compare(Metric::GlobalModifierValue(key), op, 0),
            body,
        )],
        otherwise: vec![EffectStmt::Unsupported],
    };
    let other = rules.privileges.get_mut("other").unwrap();
    // 已有远期事件，回调成功时新事件应插到队首。
    other.on_granted = vec![schedule(30, 0)];
    other.on_revoked = vec![
        check(
            CompareOp::Eq,
            vec![EffectStmt::SetEstatePrivilege("z".into())],
        ),
        check(CompareOp::Lt, vec![]),
        schedule(2, 3),
    ];
    catalog.events.insert(event.id.clone(), event);
    let template = single_country();
    let mut w = World::new(
        [
            template.country("AAA").unwrap().clone(),
            Country::new("ZZZ"),
        ],
        template.provinces().clone(),
        [1],
        [],
        military_rules(),
        [],
    )
    .unwrap()
    .with_script_catalog(catalog)
    .with_estates(rules, Default::default());
    w.execute(
        Command::GrantEstatePrivilege {
            country: "AAA".into(),
            estate_id: "guild".into(),
            privilege_id: "other".into(),
        },
        day,
    )
    .unwrap();
    let before = read(&w);
    assert_eq!(before.permille_total, 0);
    let previous = w.estates().countries.clone();
    let original = script(&w);
    assert_eq!(original.0.len(), 1);
    let revoke = Command::RevokeEstatePrivilege {
        country: "AAA".into(),
        estate_id: "guild".into(),
        privilege_id: "other".into(),
    };
    let mut branch = w.clone();
    branch.execute(revoke.clone(), day).unwrap();
    assert_eq!(read(&branch).permille_total, -16);
    let committed = branch.script_state();
    assert_eq!(committed.scheduled_events[1..], original.0);
    assert_eq!(committed.scheduled_events[0].sequence, original.1);
    assert_eq!(committed.next_scheduled_seq, original.1 + 1);
    assert_eq!(committed.rng.count(), w.script_state().rng.count() + 1);
    let mut restored = crate::SavedGame::capture(&branch, &crate::Simulation::new(day), "AAA")
        .restore(&w)
        .unwrap()
        .world;
    assert_eq!(read(&restored), read(&branch));
    assert_eq!(script(&restored), script(&branch));
    let frame = || crate::sync::SeatFrame {
        date: day,
        humans: &["AAA"],
        events: &[],
    };
    let (public, _) = restored.extract_seat_baseline(
        SeatSyncTarget::Observer {
            focus: Some("AAA".into()),
        },
        &[2; 2],
        frame(),
    );
    let mut shadow = w.clone();
    shadow.apply_authoritative_baseline(&w, &public).unwrap();
    assert_eq!(read(&shadow), read(&branch));
    restored.change_tag_atomic("AAA", "ZZZ", day).unwrap();
    assert_eq!(read(&restored), before);
    assert_eq!(
        restored.country_modifier_breakdown("ZZZ", key).unwrap(),
        read(&branch)
    );
    let mut broken = w.estate_rules().clone();
    broken
        .privileges
        .get_mut("other")
        .unwrap()
        .on_revoked
        .push(EffectStmt::Unsupported);
    let mut failed = w.clone().with_estates(broken, w.estates().clone());
    assert_eq!(read(&failed), before);
    assert_eq!(script(&failed), original);
    let old = failed.clone();
    let mut sink = crate::EventSink::for_commit();
    let result = failed.execute_with_events(revoke, day, Some(&mut sink));
    assert!(result.is_err());
    assert_eq!(
        result.unwrap_err(),
        crate::CommandError::Script(ScriptError::Unavailable)
    );
    assert_eq!(sink.latest_seq(), 0);
    assert!(sink.drain().next().is_none());
    assert_eq!(failed.estates().countries, w.estates().countries);
    assert_eq!(read(&failed), before);
    assert_eq!(script(&failed), original);

    // 月初先移除明确失效项，再尝试回调。以无回调的同日结算隔离其他日结消息和随机消耗。
    let held = |w: &World| {
        w.estates().countries["AAA"].slots["guild"]
            .privileges
            .clone()
    };
    let month = |valid, callback| {
        let mut rules = failed.estate_rules().clone();
        let other = rules.privileges.get_mut("other").unwrap();
        other.is_valid = valid;
        other.on_invalid = callback;
        let mut next = failed.clone().with_estates(rules, failed.estates().clone());
        assert_eq!(read(&next), before);
        assert_eq!(script(&next), original);
        let mut events = crate::EventSink::for_commit();
        let advance = crate::Simulation::new(day).advance_days_with_events(
            &mut next,
            1,
            None,
            Some(&mut events),
        );
        assert_eq!(advance.days, 1);
        (next, events.drain().collect::<Vec<_>>())
    };
    let successful = w.estate_rules().privileges["other"].on_revoked.clone();
    let broken = failed.estate_rules().privileges["other"].on_revoked.clone();
    let (applied, _) = month(TriggerExpr::Always(false), successful.clone());
    assert_eq!(read(&applied).permille_total, -16);
    assert_eq!(applied.script_state().next_scheduled_seq, original.1 + 1);
    for valid in [TriggerExpr::Always(false), TriggerExpr::Unsupported] {
        let (reference, messages) = month(valid.clone(), vec![]);
        let (next, actual) = month(valid.clone(), broken.clone());
        assert_eq!(actual, messages);
        assert_eq!(script(&next), script(&reference));
        assert_eq!(read(&next), read(&reference));
        if matches!(valid, TriggerExpr::Always(false)) {
            assert!(held(&next).is_empty());
        } else {
            assert_eq!(held(&next), held(&w));
            // 换成可提交的回调，确认未知条件下根本没有执行。
            let (unknown, _) = month(valid, successful.clone());
            assert_eq!(script(&unknown), script(&reference));
            assert_eq!(held(&unknown), held(&w));
        }
    }
    let saved = crate::SavedGame::capture(&failed, &crate::Simulation::new(day), "AAA")
        .restore(&old)
        .unwrap()
        .world;
    assert_eq!(script(&saved), original);
    assert_eq!(held(&saved), held(&w));
    assert_eq!(read(&saved), before);
    let (owner, _) =
        saved.extract_seat_baseline(SeatSyncTarget::Country("AAA".into()), &[2; 2], frame());
    shadow.apply_authoritative_baseline(&old, &owner).unwrap();
    assert_eq!(held(&shadow), held(&w));
    assert_eq!(read(&shadow), before);
    assert!(shadow.script_state().scheduled_events.is_empty());
    assert_eq!(old.estates().countries, previous);
    assert_eq!(w.estates().countries, previous);
    assert_eq!(read(&old), before);
    assert_eq!(script(&old), original);
    assert_eq!(script(&w), original);
    assert_eq!(read(&w), before);
}

#[test]
fn privilege_lengths_follow_catalog_keys_and_preserve_exact_matches_after_reload() {
    let mut rules = EstateRules {
        definitions: vec![EstateDef {
            id: "old".into(),
            trigger: TriggerExpr::Always(true),
            ..Default::default()
        }],
        ..Default::default()
    };
    // Existing holdings can outlive their former owner and declaration metadata.
    let privilege = EstatePrivilegeDef {
        id: "renamed".into(),
        estate_id: "new".into(),
        max_absolutism: -2,
        ..Default::default()
    };
    rules.privileges.insert("市".into(), privilege.clone());
    let long = "港".repeat(u64::BITS as usize);
    let other_long = "x".repeat(u64::BITS as usize);
    let mut state = single_country()
        .with_estates(rules.clone(), EstateState::default())
        .estates()
        .clone();
    let slots = &mut state.countries.get_mut("AAA").unwrap().slots;
    for id in ["abc", "é", long.as_str(), "市", other_long.as_str()] {
        slots
            .get_mut("old")
            .unwrap()
            .privileges
            .push(GrantedPrivilege {
                id: id.into(),
                granted_on: GameDate::new(1444, 11, 11).unwrap(),
                cooldown_until: None,
            });
    }
    let read = |w: &World| {
        let mut out = ModifierAccumulator::new(K::MaxAbsolutism);
        w.collect_estate_modifiers("AAA", K::MaxAbsolutism, &mut out);
        out.entries()
            .iter()
            .map(|entry| {
                let Source::EstatePrivilege { privilege_id } = &entry.source else {
                    panic!("unexpected source")
                };
                assert_eq!(entry.value, Value::Flat(Money::from(-2)));
                privilege_id.clone()
            })
            .collect::<Vec<_>>()
    };
    let before = single_country().with_estates(rules.clone(), state.clone());
    assert_eq!(read(&before), ["市"]);
    // 旧目录缺少部分声明。补齐映射但不提供该键，读一次后再换入真正的贡献。
    for id in ["abc", "é", long.as_str(), other_long.as_str()] {
        rules
            .privileges
            .insert(id.into(), EstatePrivilegeDef::default());
    }
    let mut inactive = rules.clone();
    inactive.privileges.get_mut("市").unwrap().max_absolutism = 0;
    inactive
        .privileges
        .insert("not_held".into(), privilege.clone());
    let empty = before.clone().with_estates(inactive, state.clone());
    assert!(read(&empty).is_empty());
    rules.privileges.insert(long.clone(), privilege);
    let after = empty.with_estates(rules, state);
    assert_eq!(read(&after), [long.as_str(), "市"]);
    assert_eq!(read(&before), ["市"]);
}

#[test]
fn prestige_selects_one_brahmin_rate_and_caps_equilibrium_only() {
    let date = GameDate::new(1444, 11, 11).unwrap();
    let mut w = single_country();
    let c = w.countries.get_mut("AAA").unwrap();
    c.religion = Some("hinduism".into());
    c.prestige_milli = 100_000;
    let mut rules = w.economy_rules().clone();
    rules.prestige_modifiers = BTreeMap::from([
        (K::BrahminsHinduLoyaltyModifier, Value::Permille(50)),
        (K::BrahminsOtherLoyaltyModifier, Value::Permille(80)),
        (K::BrahminsMuslimLoyaltyModifier, Value::Permille(70)),
        (K::BurghersLoyaltyModifier, Value::Permille(600)),
    ]);
    let mut w = w.with_economy_rules(rules).with_estates(
        EstateRules {
            default_loyalty_milli: 50_000,
            loyalty_decay_min_milli: 100,
            loyalty_decay_max_milli: 100,
            definitions: ["estate_brahmins", "estate_burghers", "estate_nobles"]
                .into_iter()
                .map(|id| EstateDef {
                    id: id.into(),
                    trigger: TriggerExpr::Always(id != "estate_nobles"),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        },
        Default::default(),
    );
    let eq = |w: &World, id| w.estate_loyalty_equilibrium_milli("AAA", id, date);
    assert_eq!(eq(&w, "estate_nobles"), None);
    assert_eq!(eq(&w, "estate_brahmins"), Some(55_000));
    let QueryResponse::EstatesOverview(view) = w.execute_query(
        &SeatSyncTarget::Country("AAA".into()),
        &[],
        LedgerPolicy::Standard,
        date,
        &QueryRequest::EstatesOverview,
    ) else {
        panic!("missing estate overview")
    };
    let brahmins = view
        .estates
        .iter()
        .find(|row| row.estate_id == "estate_brahmins")
        .unwrap();
    assert_eq!(brahmins.loyalty_equilibrium_milli, 55_000);
    assert_eq!(brahmins.loyalty_milli, 50_000);
    assert!(
        brahmins
            .loyalty_breakdown
            .iter()
            .any(|b| b.desc_key == "brahmins_hindu_loyalty_modifier" && b.value_milli == 5000)
    );
    assert_eq!(eq(&w, "estate_burghers"), Some(100_000));
    w.countries.get_mut("AAA").unwrap().prestige_milli = -100_000;
    assert_eq!(eq(&w, "estate_brahmins"), Some(45_000));
    assert_eq!(eq(&w, "estate_burghers"), Some(0));
    assert_eq!(
        w.estates.countries["AAA"].slots["estate_burghers"].loyalty_milli,
        50_000
    );
    w.settle_estates(date, None, None);
    assert!(w.estates.countries["AAA"].slots["estate_burghers"].loyalty_milli < 50_000);
}

#[test]
fn diet_keeps_slot_and_declaration_order_after_interaction_effects() {
    let date = GameDate::new(1444, 11, 11).unwrap();
    let mut rules = EstateRules::default();
    let interaction = "summon_the_diet";
    rules.crown_land.interactions.push(CrownLandInteractionDef {
        id: interaction.into(),
        cooldown_months: 1,
        trigger: TriggerExpr::Always(true),
        effect: vec![EffectStmt::SetCountryFlag("assembled".into())],
        ai_will_do: Default::default(),
    });
    // Slot order differs from declaration order. Only the interaction unlocks the choices.
    for estate in ["town", "abbey", "guild", "court"] {
        let mut def = EstateDef {
            id: estate.into(),
            trigger: TriggerExpr::Always(true),
            ..Default::default()
        };
        for suffix in ["z", "blocked", "a"] {
            let id = format!("{estate}_{suffix}");
            def.agendas.push(id.clone());
            rules.agendas.insert(
                id.clone(),
                EstateAgendaDef {
                    id,
                    estate_id: estate.into(),
                    max_days_active: 30,
                    can_select: if suffix == "blocked" {
                        TriggerExpr::Always(false)
                    } else {
                        TriggerExpr::HasCountryFlag("assembled".into())
                    },
                    selection_weight: Default::default(),
                    pre_effect: vec![],
                    immediate_effect: vec![],
                    task_requirements: TriggerExpr::Always(false),
                    fail_if: TriggerExpr::Always(false),
                    invalid_trigger: TriggerExpr::Always(false),
                    task_completed_effect: vec![],
                    failing_effect: vec![],
                    on_invalid: vec![],
                },
            );
        }
        rules.definitions.push(def);
    }
    assert_diet_choices(rules.clone(), date, interaction);
    // Repeating ineligible entries across a large catalog must not change the draw.
    // Read income only after the interaction flag becomes visible.
    for def in &mut rules.definitions {
        let blocked = format!("{}_blocked", def.id);
        // A missing privilege remains unknown under negation, even alongside a true income check.
        rules.agendas.get_mut(&blocked).unwrap().can_select = TriggerExpr::Not(Box::new(
            TriggerExpr::HasEstatePrivilege("undeclared".into()),
        ));
        def.agendas.resize(24, blocked);
    }
    for agenda in rules.agendas.values_mut() {
        agenda.can_select = TriggerExpr::And(vec![
            agenda.can_select.clone(),
            TriggerExpr::Compare(
                crate::script::Metric::MonthlyIncome,
                crate::script::CompareOp::Ge,
                0,
            ),
        ]);
    }
    assert_diet_choices(rules, date, interaction);
}

fn assert_diet_choices(rules: EstateRules, date: GameDate, interaction: &str) {
    let mut world = single_country().with_estates(rules, Default::default());
    let mut ai = world.clone();
    let mut rng = world.estates().rng.clone();
    let mut slots = vec!["abbey", "court", "guild", "town"];
    let mut expected = Vec::new();
    for remaining in [4, 3, 2] {
        let estate = slots.remove(rng.next_bounded(remaining) as usize);
        let suffix = if rng.next_bounded(2000) < 1000 {
            "z"
        } else {
            "a"
        };
        expected.push(format!("{estate}_{suffix}"));
    }
    expected.sort();
    let command = Command::TriggerCrownLandInteraction {
        country: "AAA".into(),
        interaction_id: interaction.into(),
    };
    world.execute(command.clone(), date).unwrap();
    let offers = &world.estates().countries["AAA"].pending_diet_offers;
    assert_eq!(
        offers
            .iter()
            .map(|o| o.agenda_id.clone())
            .collect::<Vec<_>>(),
        expected
    );
    ai.execute_in_batch(
        command,
        date,
        None,
        Some(&[]),
        Some(&mut crate::world::TradeLedger::default()),
    )
    .unwrap();
    let state = &ai.estates().countries["AAA"];
    assert!(state.pending_diet_offers.is_empty());
    assert_eq!(state.active_agenda.as_ref().unwrap().agenda_id, expected[0]);
    for result in [&world, &ai] {
        assert_eq!(result.estates().rng_state(), rng.state());
        assert_eq!(result.estates().rng_count(), rng.count());
    }
}
