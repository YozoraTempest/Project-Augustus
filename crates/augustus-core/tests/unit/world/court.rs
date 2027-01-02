// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::{
    Country, DiplomacyState, Province, ProvinceKind,
    script::{
        CompareOp, EffectStmt as E, Evaluator, HookAction, Metric, ScopeContext, ScriptCatalog,
        TriggerExpr as T,
    },
    world::trade::test_fixtures::military_rules,
};

fn day(year: i16) -> GameDate {
    GameDate::new(year, 1, 1).unwrap()
}
fn profile(year: i16, adm: u32) -> CourtPerson {
    CourtPerson {
        name: year.to_string(),
        adm,
        dip: 1,
        mil: 2,
        dynasty: Some("Oldenburg".into()),
        birth_date: Some(day(year)),
        female: false,
        culture: None,
        religion: None,
    }
}
fn world() -> World {
    let mut diplomacy = DiplomacyState::default();
    let mut provinces = Map::new();
    let mut countries = Vec::new();
    for (id, tag) in [(1, "DAN"), (2, "SWE"), (3, "NOR")] {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country.monarch = Some(profile(1420, 1));
        countries.push(country);
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.into());
        p.controller = p.owner.clone();
        p.development.tax = Some(1);
        p.development.production = Some(1);
        p.development.manpower = Some(1);
        provinces.insert(id, p);
        if id != 1 {
            diplomacy.add_subject("DAN", tag, SubjectKind::PersonalUnion);
        }
    }
    World::new(countries, provinces, 1..=3, [], military_rules(), [])
        .unwrap()
        .with_diplomacy(diplomacy)
}

fn catalog() -> ScriptCatalog {
    let mut c = ScriptCatalog::default();
    c.enabled_dlcs.insert("Rights of Man".into());
    let yes = Chance {
        allow: T::Always(true),
        base: 1000,
        factors: vec![],
    };
    for (key, opposite) in [
        ("just_personality", "cruel_personality"),
        ("cruel_personality", "just_personality"),
    ] {
        let roles = Role::ALL
            .map(|r| {
                (
                    r,
                    Chance {
                        allow: T::Not(Box::new(T::HasPersonality(r, opposite.into()))),
                        factors: vec![(
                            T::Compare(Metric::CourtMetric(r, 0), CompareOp::Eq, 6),
                            1000,
                        )],
                        base: 1000,
                    },
                )
            })
            .into();
        c.ruler_personalities.entries.insert(
            key.into(),
            Personality {
                common: yes.clone(),
                roles,
                modifiers: Map::new(),
                national: Map::new(),
                ai: Map::new(),
                war_priority: None,
                metadata: Map::new(),
            },
        );
    }
    c
}

#[test]
fn union_rolls_once() {
    let mut w = world();
    let id = w.person_id("DAN", Role::Ruler).unwrap();
    for tag in ["NOR", "SWE"] {
        assert_eq!(w.person_id(tag, Role::Ruler), Some(id));
    }
    let before = w.monarch_rng_count();
    w.monthly_court(&[], day(1444), None);
    assert_eq!(w.monarch_rng_count() - before, 1);
}
#[test]
fn role_skill_isolation() {
    let mut w = world().with_script_catalog(catalog());
    w.appoint("DAN", Role::Heir, profile(1428, 6), Appointment::default());
    w.appoint(
        "DAN",
        Role::Consort,
        profile(1427, 2),
        Appointment::default(),
    );
    let weights =
        Role::ALL.map(|role| w.personality_weight("DAN", role, "just_personality", day(1444)));
    assert_eq!(weights, [1000, 2000, 1000]);
}

#[test]
fn opposite_traits_are_excluded() {
    let mut w = world().with_script_catalog(catalog());
    assert!(w.change_personality("DAN", Role::Ruler, "cruel_personality", true, day(1444)));
    assert_eq!(
        w.personality_weight("SWE", Role::Ruler, "just_personality", day(1444)),
        0
    );
    assert!(!w.change_personality("DAN", Role::Ruler, "just_personality", true, day(1444)));
}

#[test]
fn timed_country_effects_follow_catalog_regency_and_shared_ruler() {
    use crate::{ModifierKey, ModifierSource, SavedGame, Simulation};
    use augustus_engine::modifier::ModifierValue::Permille;
    let date = day(1444);
    let key = ModifierKey::AdministrativeEfficiency;
    let read = |w: &World, tag: &str| {
        // 先读限时行，再读可能带有特质的键，最后复用行。摄政只屏蔽特质。
        let rows = crate::world::script::TimedInputs::new();
        for k in [
            ModifierKey::PlacedMerchantPower,
            key,
            ModifierKey::PlacedMerchantPowerModifier,
        ] {
            let mut values = crate::ModifierAccumulator::new(k);
            let input = crate::world::ModifierCountry::new(w, tag);
            w.collect_country_modifiers_for(&input, k, &mut values, Some(&rows));
            if k == ModifierKey::PlacedMerchantPower {
                assert_eq!(rows.get().is_some(), w.modifier_sources(k).timed);
            }
            assert_eq!(
                values.finish(),
                w.country_modifier_breakdown(tag, k).unwrap()
            );
        }
        w.country_modifier_breakdown(tag, key).unwrap()
    };
    let mut w = world();
    assert!(read(&w, "DAN").entries.is_empty());

    let mut rules = catalog();
    let personality = "just_personality";
    rules
        .ruler_personalities
        .entries
        .get_mut(personality)
        .unwrap()
        .modifiers
        .insert(key, Permille(30));
    w = w.with_script_catalog(rules.clone());
    assert!(w.change_personality("DAN", Role::Ruler, personality, true, date));
    // 没有任何限时列表项，仍有共享君主的特质。
    assert_eq!(read(&w, "SWE").permille_total, 30);
    let id = "mandate";
    rules.modifiers.insert(
        id.into(),
        crate::script::ModifierDef {
            id: id.into(),
            values: [
                (key, Permille(-7)),
                (
                    ModifierKey::PlacedMerchantPower,
                    crate::ModifierValue::Flat(crate::Money::ONE),
                ),
                (ModifierKey::PlacedMerchantPowerModifier, Permille(-125)),
            ]
            .into(),
            power_values: vec![],
            unsupported_keys: vec![],
            invalid_keys: vec![],
        },
    );
    w = w
        .with_script_catalog(rules)
        .with_initial_country_modifiers([("DAN".into(), vec![(id.into(), None)])].into());
    let grant = |w: &mut World| {
        w.country_effects(
            "DAN",
            &[E::RulerModifier(id.into(), 1)],
            date,
            None,
            None,
            |_| {},
        )
        .unwrap()
    };
    grant(&mut w);
    let active = read(&w, "DAN");
    assert_eq!(active.permille_total, 16);
    assert_eq!(active.entries.len(), 3);
    assert_eq!(
        active
            .entries
            .iter()
            .filter(
                |e| matches!(&e.source, ModifierSource::TimedModifier { id } if id == "mandate")
            )
            .count(),
        2
    );
    assert_eq!(read(&w, "SWE").permille_total, 23);
    let restored = SavedGame::capture(&w, &Simulation::new(date), "DAN")
        .restore(&w)
        .unwrap()
        .world;
    assert_eq!(read(&restored, "DAN"), active);

    w.appoint(
        "DAN",
        Role::Ruler,
        profile(1410, 2),
        Appointment {
            regent: true,
            traits: [(personality.into(), date)].into(),
            ..Default::default()
        },
    );
    assert_eq!(read(&w, "DAN").permille_total, -7);
    grant(&mut w);
    assert_eq!(read(&w, "DAN").permille_total, -14);
    w.expire_script_modifiers(date.checked_add_days(1).unwrap(), None);
    assert_eq!(read(&w, "DAN").permille_total, -7);
    assert_eq!(read(&w, "SWE").permille_total, 30);
    assert_eq!(read(&restored, "DAN"), active);
}

#[test]
fn death_cleans_personal_effects_and_preserves_heir() {
    let mut w = world().with_script_catalog(catalog());
    let date = day(1444);
    let heir = w.appoint("DAN", Role::Heir, profile(1429, 6), Appointment::default());
    w.award_personalities("DAN", Role::Heir, day(1443));
    assert!(w.person(heir).unwrap().office.traits.is_empty());
    w.award_personalities("DAN", Role::Heir, date);
    let traits = w.person(heir).unwrap().office.traits.clone();
    assert_eq!(traits.len(), 1);
    let key = if traits.contains_key("just_personality") {
        "cruel_personality"
    } else {
        "just_personality"
    };
    w.country_effects(
        "DAN",
        &[
            E::RulerFlag("old".into(), true),
            E::RulerModifier("local".into(), 30),
            E::ChangePersonality(Role::Ruler, key.into(), true),
        ],
        date,
        None,
        None,
        |_| {},
    )
    .unwrap();
    let check =
        |w: &World, t| Evaluator::new(w, date, None).eval_bool(&ScopeContext::country("DAN"), &t);
    let ancestor = T::AncestorPersonality(key.trim_end_matches("_personality").into());
    assert!(!check(&w, ancestor.clone()));
    assert!(check(&w, T::HasRulerFlag("old".into())));
    assert!(check(&w, T::HasRulerModifier("local".into())));
    let result = w.resolve_monarch_death("DAN", date, None).unwrap();
    assert_eq!(result.successor, heir);
    assert_eq!(w.person_id("SWE", Role::Ruler), Some(heir));
    assert_eq!(w.person(heir).unwrap().office.traits, traits);
    assert!(check(&w, ancestor));
    assert!(!w.has_personality("DAN", Role::Ruler, key));
    let old = w.person(result.deceased).unwrap();
    assert!(old.office.flags.is_empty());
    assert!(old.modifiers.is_empty());
    let saved = w.capture_court();
    let mut loaded = world();
    assert!(
        loaded.restore_court(serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap())
    );
    assert_eq!(loaded.capture_court(), saved);
    assert_eq!(
        loaded.country("NOR").unwrap().monarch,
        w.country("DAN").unwrap().monarch
    );
}

#[test]
fn death_hook_reselects_and_regency_ends() {
    let mut c = catalog();
    c.on_actions.insert(
        "on_monarch_death".into(),
        vec![HookAction::Effects(vec![E::DefinePerson(
            Role::Heir,
            Box::new(Definition {
                age: Some(14),
                claim: Some(30),
                ..Default::default()
            }),
        )])],
    );
    let mut w = world().with_script_catalog(c);
    let old = w.appoint("DAN", Role::Heir, profile(1420, 5), Appointment::default());
    let next = w
        .resolve_monarch_death("DAN", day(1444), None)
        .unwrap()
        .successor;
    assert_ne!(old, next);
    assert_eq!(w.person(next).unwrap().office.claim, Some(30));
    assert!(w.has_regency("NOR"));
    w.monthly_court(&[], day(1445), None);
    assert!(!w.has_regency("NOR"));
}

#[test]
fn anniversaries_count_once_even_after_removal() {
    let mut c = catalog();
    let mut free = c.ruler_personalities.entries["just_personality"].clone();
    for chance in free.roles.values_mut() {
        chance.allow = T::Always(true);
    }
    let rules = &mut c.ruler_personalities;
    rules.extra = 2;
    rules.first = 10;
    rules.interval = 15;
    rules.entries.clear();
    for key in ["a", "b", "c"] {
        rules.entries.insert(key.into(), free.clone());
    }
    let mut w = world().with_script_catalog(c);
    let date = |year| GameDate::new(year, 2, 12).unwrap();
    let mut ruler = profile(1429, 2);
    ruler.birth_date = Some(date(1429));
    let id = w.appoint(
        "DAN",
        Role::Ruler,
        ruler,
        Appointment {
            since: Some(date(1444)),
            ..Default::default()
        },
    );
    w.unite_courts();
    for (year, count) in [(1444, 1), (1453, 1), (1454, 2), (1468, 2), (1469, 3)] {
        w.court_anniversaries(date(year));
        w.court_anniversaries(date(year));
        assert_eq!(w.person(id).unwrap().office.traits.len(), count);
    }
    assert!(w.change_personality("DAN", Role::Ruler, "b", false, date(1469)));
    w.award_personalities("DAN", Role::Ruler, date(1470));
    assert_eq!(w.person(id).unwrap().trait_changes.len(), 4);
    assert_eq!(w.person(id).unwrap().office.traits.len(), 2);
}

#[test]
fn unknown_birthday_and_expiration() {
    let mut w = world().with_script_catalog(catalog());
    let mut heir = profile(1429, 2);
    heir.birth_date = None;
    let id = w.appoint("DAN", Role::Heir, heir, Appointment::default());
    let date = day(1444);
    w.resolve_monarch_death("DAN", date, None).unwrap();
    assert_eq!(w.person(id).unwrap().profile().age_at(date), None);
    assert!(w.person(id).unwrap().office.traits.is_empty());
    w.ruler_modifier(
        "DAN",
        TimedModifier {
            id: "expires".into(),
            expires_on: Some(day(1445)),
            hidden: false,
        },
    );
    w.expire_court_modifiers(day(1445));
    assert!(w.person(id).unwrap().modifiers.is_empty());
}

#[test]
fn natural_heir_reads_ruler_bonus_and_can_die_before_accession() {
    use crate::{ModifierKey, ModifierValue};
    let mut c = catalog();
    c.ruler_personalities
        .entries
        .get_mut("just_personality")
        .unwrap()
        .modifiers
        .insert(ModifierKey::HeirChance, ModifierValue::Permille(60_000));
    c.ruler_personalities
        .entries
        .get_mut("cruel_personality")
        .unwrap()
        .modifiers
        .insert(ModifierKey::HeirChance, ModifierValue::Permille(-1000));
    for (hook, flag) in [
        ("on_new_heir", "born"),
        ("on_heir_death", "died"),
        ("on_queen_death", "widowed"),
    ] {
        c.on_actions.insert(
            hook.into(),
            vec![HookAction::Effects(vec![E::RulerFlag(flag.into(), true)])],
        );
    }
    let mut w = world().with_script_catalog(c);
    w.government_attributes
        .entry("DAN".into())
        .or_default()
        .insert("heir".into());
    let date = day(1444);
    assert!(w.change_personality("DAN", Role::Ruler, "just_personality", true, date));
    w.monthly_court(&[], date, None);
    let baby = w.officeholder("DAN", Role::Heir).unwrap();
    assert_eq!(baby.profile().birth_date, Some(date));
    assert!(baby.office.traits.is_empty());
    assert!(w.change_personality("DAN", Role::Ruler, "just_personality", false, date));
    assert!(w.change_personality("DAN", Role::Ruler, "cruel_personality", true, date));
    for role in [Role::Heir, Role::Consort] {
        w.appoint("DAN", role, profile(1340, 3), Appointment::default());
    }
    w.monthly_court(&[], day(1445), None);
    assert!(w.person_id("DAN", Role::Heir).is_none());
    assert!(w.person_id("DAN", Role::Consort).is_none());
    for key in ["born", "died", "widowed"] {
        assert!(
            w.officeholder("SWE", Role::Ruler)
                .unwrap()
                .office
                .flags
                .contains(key)
        );
    }
}

#[test]
fn m7c_shared_mortality_and_regency() {
    let mut w = world();
    w.diplomacy_rules.succession.breakable = false;
    let old = w.appoint("DAN", Role::Ruler, profile(1300, 3), Default::default());
    w.unite_courts();
    let mut sink = crate::EventSink::default();
    let before = w.monarch_rng_count();
    w.monthly_court(&["DAN"], day(1444), Some(&mut sink));
    assert_eq!(w.monarch_rng_count() - before, 4);
    assert_eq!(w.person(old).unwrap().died, Some(day(1444)));
    let next = w.person_id("DAN", Role::Ruler).unwrap();
    assert_ne!(old, next);
    for t in ["SWE", "NOR"] {
        assert_eq!(w.person_id(t, Role::Ruler), Some(next));
        assert!(w.resolve_monarch_death(t, day(1444), None).is_none());
    }
    assert_eq!(
        sink.drain()
            .filter(|e| matches!(e.kind, crate::EventKind::MonarchDied { .. }))
            .count(),
        3
    );
}
#[test]
fn shared_ruler_and_court_are_restored_from_current_save() {
    use crate::{SaveCodec, SaveEnvelope, SavedGame, Simulation};
    use serde_json::{Value, json};
    let w = world();
    let date = day(1444);
    let current = json!(SaveEnvelope {
        schema_version: crate::SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        opening_date: date,
        rules_selection: Default::default(),
        debug_tainted: false,
        game: SavedGame::capture(&w, &Simulation::new(date), "DAN")
    });
    let decode = |v: &Value| SaveCodec::decode_json(&serde_json::to_vec(v).unwrap());
    let restored = decode(&current).unwrap().game.restore(&w).unwrap().world;
    let id = restored.person_id("DAN", Role::Ruler).unwrap();
    assert_eq!(restored.person_id("SWE", Role::Ruler), Some(id));
    assert_eq!(restored.person_id("NOR", Role::Ruler), Some(id));
    assert_eq!(restored.person(id).unwrap().profile(), &profile(1420, 1));
    for (parent, key) in [
        ("/game", "court"),
        ("/game", "church"),
        ("/game/diplomacy", "succession"),
    ] {
        let mut bad = current.clone();
        bad.pointer_mut(parent)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove(key);
        assert!(decode(&bad).is_err(), "{key}");
    }
}

#[test]
fn fractional_claim_follows_the_heir_across_save_and_checkpoint() {
    use crate::{
        ModifierKey, ModifierValue, Money, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame,
        Simulation,
    };
    let date = day(1444);
    let mut rules = catalog();
    rules.enabled_dlcs.insert("Leviathan".into());
    let mut w = world().with_script_catalog(rules);
    let mut economy = w.economy_rules().clone();
    economy.prestige_modifiers.insert(
        ModifierKey::MonthlyHeirClaimIncrease,
        ModifierValue::Flat(Money::new(6, 1)),
    );
    w = w.with_economy_rules(economy);
    w.countries.get_mut("DAN").unwrap().prestige_milli = 100_000;
    let appoint = |w: &mut World| {
        w.appoint(
            "DAN",
            Role::Heir,
            profile(1440, 2),
            Appointment {
                claim: Some(32),
                ..Default::default()
            },
        )
    };
    let id = appoint(&mut w);
    let read = |w: &World| {
        let o = &w.officeholder("DAN", Role::Heir).unwrap().office;
        (o.claim.unwrap(), o.claim_remainder_micro)
    };
    let origin = w.clone();
    let sim = Simulation::new(date);
    let encode = |w: &World| {
        SaveCodec::encode_json(&SaveEnvelope {
            rules_selection: Default::default(),
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "test".into(),
            content_root: "test".into(),
            debug_tainted: false,
            opening_date: date,
            game: SavedGame::capture(w, &sim, "DAN"),
        })
        .unwrap()
    };
    let decode = |bytes: &[u8]| {
        SaveCodec::decode_current_json(bytes)
            .unwrap()
            .game
            .restore(&origin)
            .unwrap()
            .world
    };
    let bytes = encode(&w);
    assert!(
        !std::str::from_utf8(&bytes)
            .unwrap()
            .contains("claim_remainder_micro")
    );
    assert_eq!(read(&decode(&bytes)), (32, 0));
    w.monthly_court(&[], date, None);
    assert_eq!(read(&w), (32, 600_000));
    let mut loaded = decode(&encode(&w));
    let host = crate::lockstep::Host::local(&mut w, 1, Some("DAN")).unwrap();
    let check = host.checkpoint(&w, &sim).unwrap();
    let (mut replica, _, _) = check.restore(&origin, 1).unwrap();
    for branch in [&mut w, &mut loaded, &mut replica] {
        assert_eq!(read(branch), (32, 600_000));
        branch.monthly_court(&[], date.checked_add_months(1).unwrap(), None);
        assert_eq!(read(branch), (33, 200_000));
        branch.set_heir_claim("DAN", 99);
        for m in 2..=3 {
            branch.monthly_court(&[], date.checked_add_months(m).unwrap(), None);
        }
        assert_eq!(read(branch), (100, 0));
        branch.countries.get_mut("DAN").unwrap().prestige_milli = -100_000;
        branch.monthly_court(&[], date.checked_add_months(4).unwrap(), None);
        assert_eq!(read(branch), (100, -600_000));
        branch.monthly_court(&[], date.checked_add_months(5).unwrap(), None);
        assert_eq!(read(branch), (99, -200_000));
    }
    for (claim, rem) in [
        (Some(100), 1),
        (Some(0), -1),
        (Some(50), 1_000_000),
        (None, 1),
    ] {
        let mut data = w.capture_court();
        let office = &mut data.people.get_mut(&id).unwrap().office;
        office.claim = claim;
        office.claim_remainder_micro = rem;
        assert!(!w.restore_court(data));
    }
    w.bind_person("DAN", Role::Heir, None);
    assert_ne!(appoint(&mut w), id);
    assert_eq!(read(&w), (32, 0));
}
