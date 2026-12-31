// SPDX-License-Identifier: GPL-3.0-only
#[path = "common/linked_policy.rs"]
mod linked_policy;
use augustus_core::{
    Command, GameDate, ModifierKey as K, ModifierSource, ModifierValue, Money, OpeningWarSpec,
    SavedGame, Simulation, World,
};
use augustus_eu4::assets::{
    dlc::{RulesPreset, assemble_rules},
    mods::ModCatalog,
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

const MID: &str = "shogunate_mechanic";

#[test]
#[ignore = "requires EU4_GAME_DIR with Mandate of Heaven"]
fn installed_shogunate() {
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::Base1375Free.selection();
    selection
        .dlcs
        .push("dlc/dlc066_mandate_of_heaven/dlc066.zip".into());
    let mounted = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let opening = mounted.opening(None, None, None).unwrap();
    let day = opening.start_date();
    let mut w = opening.into_world();
    let owner = w
        .country_tags()
        .find(|t| {
            w.has_reform(t, "shogunate") == Some(true) && w.owned_land_provinces(t).next().is_some()
        })
        .unwrap()
        .clone();
    let t = owner.as_str();
    let initial = w.clone();
    let subjects: Vec<_> = w
        .country_tags()
        .filter(|s| {
            w.diplomacy()
                .subject(s)
                .is_some_and(|r| r.overlord == t && r.script_type_id() == "daimyo_vassal")
        })
        .cloned()
        .collect();
    let k = K::StabilityCostModifier;
    let count = subjects
        .iter()
        .filter(|s| w.wars_of(s).next().is_none())
        .count();
    assert!(count > 10);
    assert_eq!(
        peace(&w, t, k),
        Some((count, ModifierValue::Permille(-200)))
    );
    assert_eq!(
        peace(&w, t, K::YearlyLegitimacy),
        Some((count, ModifierValue::Flat(Money::ONE)))
    );
    let without = w.clone().with_diplomacy(Default::default());
    assert_eq!(
        without.quote_stability(t).unwrap() - w.quote_stability(t).unwrap(),
        20
    );
    for (belligerent, expected) in [(t, count), (&subjects[0], count - 1)] {
        let war = w.clone().with_opening_wars(
            vec![OpeningWarSpec {
                started_on: day,
                casus_belli: Default::default(),
                attackers: vec![(belligerent.into(), day)],
                defenders: vec![("FRA".into(), day)],
            }],
            vec![],
        );
        assert!(war.at_war(belligerent, "FRA"));
        assert_eq!(peace(&war, t, k).unwrap().0, expected);
    }
    println!(
        "{day:?} {t} {count} stability {:?} -> {:?} monthly {:?} -> {:?}",
        without.quote_stability(t),
        w.quote_stability(t),
        without.political_changes(t),
        w.political_changes(t)
    );
    let cap = w.country(t).unwrap().capital.unwrap();
    let unit = augustus_core::UnitKind::Infantry;
    let cost = w.recruitment_terms(cap, unit).0;
    let rep = |w: &World| {
        w.country_modifier_breakdown(t, K::DiplomaticReputation)
            .unwrap()
            .flat_total
    };
    for (index, id) in ["expel_ronin", "sankin_kotai", "sword_hunt"]
        .into_iter()
        .enumerate()
    {
        let before = w.country(t).unwrap().clone();
        let old_rep = rep(&w);
        use_action(&mut w, t, day, id);
        let after = w.country(t).unwrap();
        assert_eq!(after.legitimacy_milli + 20000, before.legitimacy_milli);
        let a = &after.monarch_power;
        let b = &before.monarch_power;
        let delta = [a.adm - b.adm, a.dip - b.dip, a.mil - b.mil];
        assert_eq!(delta[index], 50);
        println!(
            "{id} {} -> {} {delta:?} rep {old_rep} -> {}",
            before.legitimacy_milli,
            after.legitimacy_milli,
            rep(&w)
        );
        let check = |side: &str, targets: &[String]| {
            let name = format!("{side}_{id}");
            let actual: Vec<_> = w
                .script_state()
                .country_modifiers
                .iter()
                .flat_map(|(tag, list)| {
                    list.iter().filter(|m| m.id == name).map(move |m| {
                        assert_eq!(m.expires_on, day.checked_add_days(3650));
                        tag.clone()
                    })
                })
                .collect();
            assert_eq!(actual, targets);
        };
        check("overlord", std::slice::from_ref(&owner));
        check("subject", &subjects);
        assert_eq!(
            w.government_cooldown(t, id, day),
            day.checked_add_months(120)
        );
        let mut catalog = w.script_catalog().clone();
        for side in ["overlord", "subject"] {
            catalog.modifiers.remove(&format!("{side}_{id}")).unwrap();
        }
        let stripped = w.clone().with_script_catalog(catalog);
        if index == 0 {
            let s = subjects
                .iter()
                .find(|s| {
                    initial
                        .liberty_desire(s)
                        .is_some_and(|n| (6..100).contains(&n))
                })
                .unwrap();
            println!(
                "{s} desire {:?} -> {:?} unrest {:?} -> {:?}",
                initial.liberty_desire(s),
                w.liberty_desire(s),
                initial.province_unrest(cap, day),
                w.province_unrest(cap, day)
            );
            assert!(w.liberty_desire(s) < initial.liberty_desire(s));
            println!(
                "without effects desire {:?} unrest {:?}",
                stripped.liberty_desire(s),
                stripped.province_unrest(cap, day)
            );
            assert_eq!(
                w.province_unrest(cap, day).unwrap() + Money::ONE,
                stripped.province_unrest(cap, day).unwrap()
            );
            assert_eq!(
                w.liberty_desire(s).unwrap() + 5,
                stripped.liberty_desire(s).unwrap()
            );
        }
        if index == 1 {
            assert_eq!(rep(&w), rep(&stripped) + Money::from(3));
            let s = &subjects[0];
            let autonomy = |w: &World| {
                w.country_modifier_breakdown(s, K::GlobalAutonomy)
                    .unwrap()
                    .flat_total
            };
            assert_eq!(autonomy(&w) - autonomy(&stripped), Money::new(25, 2));
        }
    }
    let mut control = initial.clone();
    let (s, p) = subjects
        .iter()
        .find_map(|s| {
            let p = w.country(s)?.capital?;
            w.quote_recruitment(s, p, unit, day).ok()?;
            Some((s, p))
        })
        .unwrap();
    for world in [&mut w, &mut control] {
        world.start_recruitment(s, p, unit, day).unwrap();
    }
    let recovery = |w: &World| w.country_manpower(s).unwrap().monthly_recovery;
    let price = w.recruitment_terms(cap, unit).0;
    assert!(price < cost);
    assert!(recovery(&w) < recovery(&control));
    println!(
        "{s} recovery {} -> {}, infantry {cost} -> {price}",
        recovery(&control),
        recovery(&w)
    );
    let mut buy = w.clone();
    let balance = buy.country(t).unwrap().finances.treasury();
    buy.start_recruitment(t, cap, unit, day).unwrap();
    assert_eq!(balance - buy.country(t).unwrap().finances.treasury(), price);
    let adm = w.country(t).unwrap().monarch_power.adm;
    let stability = w.quote_stability(t).unwrap();
    w.boost_stability(t).unwrap();
    assert_eq!(w.country(t).unwrap().monarch_power.adm, adm - stability);
    println!("adm {adm} paid {stability}");
    let mut sim = Simulation::new(day);
    Simulation::new(day).advance_days(&mut control, 20, None);
    sim.advance_days(&mut w, 20, None);
    println!(
        "monthly manpower {:?} -> {:?}",
        control.country_manpower(s),
        w.country_manpower(s)
    );
    assert!(
        w.country_manpower(s).unwrap().available < control.country_manpower(s).unwrap().available
    );
    let province = subjects
        .iter()
        .flat_map(|s| w.owned_land_provinces(s))
        .find(|&p| {
            w.province(p).unwrap().local_autonomy_milli
                > control.province(p).unwrap().local_autonomy_milli
        })
        .unwrap();
    println!(
        "province {province} autonomy {} -> {} legitimacy {}",
        control.province(province).unwrap().local_autonomy_milli,
        w.province(province).unwrap().local_autonomy_milli,
        w.country(t).unwrap().legitimacy_milli
    );
    let restored = SavedGame::capture(&w, &sim, t).restore(&initial).unwrap();
    assert_eq!(
        w.script_state().country_modifiers,
        restored.world.script_state().country_modifiers
    );
    assert_eq!(peace(&w, t, k), peace(&restored.world, t, k));
}

fn scenario(charge: i32, extra: &str) -> OpeningWorld {
    let dir = tempfile::tempdir().unwrap();
    let mechanic=format!("shogunate_mechanic = {{
        available = {{ always = yes }}
        interactions = {{ expel_ronin = {{
            trigger = {{ legitimacy = 35 any_subject_country = {{ is_subject_of_type = daimyo_vassal }} }}
            effect = {{
                add_legitimacy = -{charge}
                add_adm_power = 180
                add_country_modifier = {{ name = overlord_expel_ronin duration = 21 }}
                every_subject_country = {{
                    limit = {{ is_subject_of_type = daimyo_vassal }}
                    add_country_modifier = {{ name = subject_expel_ronin duration = 21 }}
                }}
                {extra}
            }}
            cooldown_years = 1
        }} }}
    }}");
    for (path, text) in [
        linked_policy::TERMS,
        (
            "common/policies/terms.txt",
            "court_policy = { monarch_power = DIP potential = { always = yes } allow = { always = yes } reduced_liberty_desire_on_same_continent = 10 effect = {} removed_effect = {} ai_will_do = { factor = 0 } }",
        ),
        (
            "common/governments/test.txt",
            "monarchy = { reform_levels = { first = { reforms = { council } } } }",
        ),
        (
            "common/government_reforms/test.txt",
            "council = { government_abilities = { shogunate_mechanic } }",
        ),
        ("common/government_mechanics/test.txt", mechanic.as_str()),
        (
            "common/subject_types/test.txt",
            "clan = { send_officers = yes gives_daimyo_bonuses = yes relative_power_class = 0 base_liberty_desire = 40 } daimyo_vassal = { copy_from = clan } other = { copy_from = clan gives_daimyo_bonuses = no }",
        ),
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt government = monarchy add_government_reform = council",
        ),
        (
            "history/diplomacy/test.txt",
            "dependency = { first = FRA second = ENG start_date = 1444.11.11 subject_type = daimyo_vassal }",
        ),
        (
            "common/static_modifiers/test.txt",
            "overlord_daimyo_at_peace = { stability_cost_modifier = -0.35 legitimacy = 6 }
        overlord_daimyo_at_peace_min = { stability_cost_modifier = -0.13 }
        overlord_daimyo_at_peace_max = { legitimacy = 3 }
        overlord_expel_ronin = { global_unrest = -2 }
        subject_expel_ronin = { liberty_desire = -7 }",
        ),
        (
            "decisions/test.txt",
            "country_decisions = { undo = { effect = { remove_country_modifier = overlord_expel_ronin every_subject_country = { remove_country_modifier = subject_expel_ronin } } } }",
        ),
    ] {
        let file = dir.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let mut layers = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .layers()
    .to_vec();
    layers.push(ContentLayer {
        id: "council".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(dir.path().into()),
        replace_paths: vec![],
    });
    OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap()
    .0
}

fn peace(w: &World, t: &str, k: K) -> Option<(usize, ModifierValue)> {
    w.country_modifier_breakdown(t, k)?
        .entries
        .into_iter()
        .find_map(|e| match e.source {
            ModifierSource::DaimyoAtPeace { count } => Some((count, e.value)),
            _ => None,
        })
}

fn use_action(w: &mut World, t: &str, day: GameDate, id: &str) {
    let q = w
        .quote_government_interaction(t, MID, id, day, None)
        .unwrap();
    assert!(q.available, "{q:?}");
    let cmd = Command::UseGovernmentInteraction {
        country: t.into(),
        mechanic_id: MID.into(),
        interaction_id: id.into(),
        expected: q.expected.unwrap(),
    };
    w.execute(cmd.clone(), day).unwrap();
    assert!(w.execute(cmd, day).is_err());
    assert!(
        !w.quote_government_interaction(t, MID, id, day, None)
            .unwrap()
            .available
    );
}

#[test]
fn peace_tracks_war_date_type_and_owner() {
    let game = scenario(35, "");
    let day = game.start_date();
    let w = game.state();
    let k = K::StabilityCostModifier;
    assert_eq!(peace(w, "FRA", k), Some((1, ModifierValue::Permille(-130))));
    assert_eq!(
        peace(w, "FRA", K::YearlyLegitimacy),
        Some((1, ModifierValue::Flat(Money::from(3))))
    );
    assert_eq!(peace(w, "ENG", k), None);
    let war = w
        .clone()
        .with_diplomacy(Default::default())
        .with_opening_wars(
            vec![OpeningWarSpec {
                started_on: day,
                casus_belli: Default::default(),
                attackers: vec![("ENG".into(), day)],
                defenders: vec![("FRA".into(), day)],
            }],
            vec![],
        );
    let war = war.with_diplomacy(w.diplomacy().clone());
    assert!(war.at_war("ENG", "FRA"));
    assert_eq!(peace(&war, "FRA", k), None);
    for (owner, target, ty, start, count) in [
        ("FRA", "ENG", "other", day, 0),
        ("FRA", "ENG", "clan", day, 1),
        ("FRA", "ENG", "clan", day.checked_add_days(1).unwrap(), 0),
        ("ENG", "FRA", "clan", day, 0),
    ] {
        let mut ties = augustus_core::DiplomacyState::default();
        ties.add_subject_type_since(
            owner,
            target,
            &w.diplomacy_rules().subject_types[ty],
            Some(start),
        );
        let changed = w.clone().with_diplomacy(ties);
        assert_eq!(peace(&changed, owner, k).is_some(), count == 1);
        assert!(
            !changed
                .quote_government_interaction(owner, MID, "expel_ronin", day, None)
                .unwrap()
                .available
        );
    }
}

#[test]
fn guarded_payment_and_timed_benefits() {
    for (charge, extra) in [(36, ""), (35, "add_legitimacy = -1")] {
        let game = scenario(charge, extra);
        assert!(
            !game
                .state()
                .quote_government_interaction("FRA", MID, "expel_ronin", game.start_date(), None)
                .unwrap()
                .supported
        );
    }
    let game = scenario(35, "");
    let day = game.start_date();
    let initial = game.state();
    let mut w = initial.clone();
    let before = w.liberty_desire("ENG").unwrap();
    let unrest = |w: &World| w.province_unrest(2, day).unwrap();
    use_action(&mut w, "FRA", day, "expel_ronin");
    assert_eq!(w.country("FRA").unwrap().legitimacy_milli, 65000);
    assert_eq!(w.liberty_desire("ENG"), Some(before - 7));
    assert_eq!(unrest(&w), unrest(initial) - Money::from(2));
    let mut undo = w.clone();
    undo.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: "undo".into(),
        },
        day,
    )
    .unwrap();
    assert_eq!(undo.liberty_desire("ENG"), Some(before));
    assert_eq!(unrest(&undo), unrest(initial));
    let cost = w.quote_stability("FRA").unwrap();
    assert_eq!(cost, 87);
    let adm = w.country("FRA").unwrap().monarch_power.adm;
    w.boost_stability("FRA").unwrap();
    assert_eq!(w.country("FRA").unwrap().monarch_power.adm, adm - cost);
    let mut sim = Simulation::new(day);
    let monthly = w.political_changes("FRA").unwrap().2;
    sim.advance_days(&mut w, 20, None);
    assert_eq!(
        w.country("FRA").unwrap().legitimacy_milli,
        65000u32.saturating_add_signed(monthly)
    );
    let bytes = serde_json::to_vec(&SavedGame::capture(&w, &sim, "FRA")).unwrap();
    let mut loaded = serde_json::from_slice::<SavedGame>(&bytes)
        .unwrap()
        .restore(initial)
        .unwrap();
    let desire = loaded.world.liberty_desire("ENG").unwrap();
    assert_eq!(unrest(&loaded.world), unrest(&w));
    loaded.simulation.advance_days(&mut loaded.world, 1, None);
    assert_eq!(loaded.world.liberty_desire("ENG"), Some(desire + 7));
    assert_eq!(unrest(&loaded.world), unrest(&w) + Money::from(2));
    assert!(
        loaded
            .world
            .government_cooldown("FRA", "expel_ronin", loaded.simulation.clock().date())
            .is_some()
    );
    println!("cost {cost}, adm {adm}, monthly {monthly}, liberty {before} -> {desire}");
}

#[test]
fn checkpoint_crosses_expiry_with_ai_subject() {
    use augustus_core::{
        EventSink,
        lockstep::{Checkpoint, Control, Host, Seat},
    };
    let game = scenario(35, "");
    let mut w = game.state().clone();
    let day = game.start_date();
    let mut sim = Simulation::new(day);
    use_action(&mut w, "FRA", day, "expel_ronin");
    let seats = [(
        1,
        Seat {
            country: "FRA".into(),
            peer: Some(3),
        },
    )]
    .into();
    let mut host = Host::new(&mut w, 1, seats, true, 8).unwrap();
    let mut sink = EventSink::for_commit();
    host.seal(
        &mut w,
        &mut sim,
        vec![Control::Pause(false)],
        true,
        &mut sink,
    )
    .unwrap();
    let data = serde_json::to_vec(&host.checkpoint(&w, &sim).unwrap()).unwrap();
    let (mut copy, mut clock, mut replica) = serde_json::from_slice::<Checkpoint>(&data)
        .unwrap()
        .restore(game.state(), 8)
        .unwrap();
    for turn in 2..=21 {
        let controls = if turn == 20 {
            vec![Control::Assign {
                seat: 1,
                peer: Some(4),
            }]
        } else {
            vec![]
        };
        let (frame, _) = host
            .seal(&mut w, &mut sim, controls, true, &mut sink)
            .unwrap();
        replica.insert(frame).unwrap();
        replica
            .apply_next(&mut copy, &mut clock, &mut sink)
            .unwrap()
            .unwrap();
        assert_eq!(copy.liberty_desire("ENG"), w.liberty_desire("ENG"));
        assert_eq!(
            copy.country_modifier_breakdown("ENG", K::LibertyDesire)
                .unwrap()
                .flat_total,
            if turn < 21 {
                Money::from(-7)
            } else {
                Money::ZERO
            }
        );
    }
    assert!(
        serde_json::to_vec(&SavedGame::capture_observing(&w, &sim)).unwrap()
            == serde_json::to_vec(&SavedGame::capture_observing(&copy, &clock)).unwrap()
    );
}

#[path = "../examples/static_coverage/scan.rs"]
mod scan;

// 仅对照明确输入下的年率及既有月结，不为开局国家推断锁国等级。
#[test]
#[ignore = "requires EU4_GAME_DIR"]
fn explicit_isolation_levels_are_a_control_only() {
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let base = ContentStack::single_base(root);
    let read_rates = |stack: &ContentStack| {
        let blocks = scan::scan(stack).unwrap();
        let rate = |suffix: &str| {
            let id = format!("overlord_daimyo_{suffix}");
            let block = blocks.iter().rev().find(|b| b.name == id).unwrap();
            assert!(
                !block.event_collision
                    && block.subject_types.is_empty()
                    && block.overlord_types.is_empty()
            );
            block
                .fields
                .iter()
                .find(|f| f.raw_key == "prestige")
                .unwrap()
                .raw
                .as_ref()
                .unwrap()
                .parse::<Money>()
                .unwrap()
        };
        let same = rate("same_isolationism");
        let different = rate("different_isolationism");
        let max = rate("isolationism_max");
        let min = rate("isolationism_min");
        [same, different, min, max]
    };
    let rates = read_rates(&base);
    let [same, different, min, max] = rates;
    #[derive(Clone, Copy)]
    enum Level {
        Ineligible,
        Unknown,
        Known(u8),
    }
    use Level::*;
    let aggregate = |[same, different, min, max]: [Money; 4], owner: Level, subjects: &[Level]| {
        let Known(owner) = owner else {
            return (None, matches!(owner, Unknown));
        };
        let mut known = subjects
            .iter()
            .filter_map(|s| match s {
                Known(value) => Some(*value),
                _ => None,
            })
            .peekable();
        let incomplete = subjects.iter().any(|s| matches!(s, Unknown));
        let value = known.peek().is_some().then(|| {
            known
                .map(|s| if s == owner { same } else { different })
                .sum::<Money>()
                .clamp(min, max)
        });
        (value, incomplete)
    };
    let annual = |owner, subjects: &[Level]| aggregate(rates, owner, subjects);
    assert_eq!(annual(Known(0), &[Known(0)]), (Some(same), false));
    assert_eq!(annual(Known(0), &[Known(4)]), (Some(different), false));
    assert_eq!(annual(Unknown, &[Known(0)]), (None, true));
    assert_eq!(annual(Known(0), &[Unknown]), (None, true));
    assert_eq!(annual(Unknown, &[Unknown]), (None, true));
    assert_eq!(annual(Ineligible, &[Known(0)]), (None, false));
    assert_eq!(annual(Known(0), &[Ineligible]), (None, false));
    let subjects = [Known(0), Known(1), Unknown, Ineligible];
    assert_eq!(annual(Known(0), &subjects), (Some(same + different), true));
    assert_eq!(
        annual(Known(2), &subjects),
        (Some(different + different), true)
    );
    let mut mixed = vec![Known(1); 12];
    mixed.extend([Known(2); 6]);
    assert_eq!(
        annual(Known(1), &mixed),
        (
            Some(same * Money::from(12) + different * Money::from(6)),
            false
        )
    );
    let mut group = vec![Known(0); 11];
    group.extend([Known(4); 2]);
    let upper = annual(Known(0), &group).0.unwrap();
    assert_eq!(upper, Money::ONE);
    assert_ne!(upper, max + different * Money::TWO);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("common/static_modifiers");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(
        path.join("zz_control.txt"),
        "
        overlord_daimyo_same_isolationism = { prestige = 0.06 }
        overlord_daimyo_different_isolationism = { prestige = -0.12 }
        overlord_daimyo_isolationism_min = { prestige = -1.2 }
    ",
    )
    .unwrap();
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "opposite".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(dir.path().into()),
        replace_paths: vec![],
    });
    let changed = read_rates(&ContentStack::from_layers(layers));
    let lower = aggregate(changed, Known(4), &group).0.unwrap();
    assert_eq!(lower, Money::new(-12, 1));
    assert_ne!(lower, changed[2] + changed[0] * Money::TWO);
    let game = scenario(35, "");
    for (amount, expected) in [
        (annual(Known(1), &[Known(1); 32]).0.unwrap(), max),
        (annual(Known(2), &[Known(1); 32]).0.unwrap(), min),
        (upper, Money::ONE),
        (lower, Money::new(-12, 1)),
    ] {
        assert_eq!(amount, expected);
        let mut catalog = game.state().script_catalog().clone();
        let id = "control";
        catalog.modifiers.insert(
            id.into(),
            augustus_core::script::ModifierDef {
                id: id.into(),
                values: [(K::YearlyPrestige, ModifierValue::Flat(amount))].into(),
                power_values: vec![],
                unsupported_keys: vec![],
                invalid_keys: vec![],
            },
        );
        let mut w = game
            .state()
            .clone()
            .with_script_catalog(catalog)
            .with_initial_country_modifiers([("FRA".into(), vec![(id.into(), None)])].into());
        let before = w.country("FRA").unwrap().prestige_milli;
        let delta = w.political_changes("FRA").unwrap().1;
        Simulation::new(game.start_date()).advance_days(&mut w, 20, None);
        assert_eq!(w.country("FRA").unwrap().prestige_milli, before + delta);
        assert_eq!(
            delta,
            i32::try_from((amount * Money::from(1000) / Money::from(12)).round()).unwrap()
        );
        println!("controlled prestige {amount} -> {delta}");
    }
}

#[test]
fn timed_grants_survive_loss_of_qualification_but_new_targets_do_not_inherit() {
    let game = scenario(35, "");
    let mut w = game.state().clone();
    let day = game.start_date();
    use_action(&mut w, "FRA", day, "expel_ronin");
    let mut rules = w.government_rules().clone();
    rules
        .reforms
        .get_mut("council")
        .unwrap()
        .government_abilities
        .clear();
    let inactive = w.clone().with_government_rules(rules);
    assert_eq!(peace(&inactive, "FRA", K::YearlyLegitimacy), None);
    assert_eq!(
        inactive
            .quote_government_interaction("FRA", MID, "expel_ronin", day, None)
            .unwrap()
            .eligible,
        Some(false)
    );
    let independent = w.clone().with_diplomacy(Default::default());
    assert_eq!(peace(&independent, "FRA", K::YearlyLegitimacy), None);
    assert_eq!(independent.liberty_desire("ENG"), None);
    for world in [&inactive, &independent] {
        assert_eq!(
            world
                .country_modifier_breakdown("ENG", K::LibertyDesire)
                .unwrap()
                .flat_total,
            Money::from(-7)
        );
        assert_eq!(world.province_unrest(2, day), w.province_unrest(2, day));
    }
    let mut ties = augustus_core::DiplomacyState::default();
    ties.add_subject_type_since(
        "ENG",
        "FRA",
        &w.diplomacy_rules().subject_types["daimyo_vassal"],
        Some(day),
    );
    let reversed = independent.with_diplomacy(ties);
    assert_eq!(
        reversed
            .country_modifier_breakdown("FRA", K::LibertyDesire)
            .unwrap()
            .flat_total,
        Money::ZERO
    );
}

#[test]
#[ignore = "requires EU4_GAME_DIR with all rule packs"]
fn historical_pack_selection_controls_the_shogunate() {
    use augustus_eu4::assets::dlc::rule_packs;
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut all = RulesPreset::PureFiles.selection();
    all.dlcs = rule_packs(&root)
        .unwrap()
        .into_iter()
        .map(|pack| pack.id)
        .collect();
    for (selection, enabled) in [(RulesPreset::Base1375Free.selection(), false), (all, true)] {
        let mounted = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
        let game = mounted.opening(Some("1444.11.11"), None, None).unwrap();
        let w = game.state();
        let k = K::StabilityCostModifier;
        let owner = w
            .country_tags()
            .find(|s| {
                w.has_reform(s, "shogunate") == Some(true)
                    && w.owned_land_provinces(s).next().is_some()
            })
            .unwrap();
        println!(
            "packs {} {owner} {:?}",
            mounted.features.len(),
            peace(w, owner, k)
        );
        assert_eq!(peace(w, owner, k).is_some(), enabled);
        for id in ["sankin_kotai", "expel_ronin", "sword_hunt"] {
            assert_eq!(
                w.quote_government_interaction(owner, MID, id, game.start_date(), None)
                    .unwrap()
                    .available,
                enabled
            );
        }
        if enabled {
            let mut ties = w.diplomacy().clone();
            let subject = w
                .country_tags()
                .find(|s| {
                    w.diplomacy().subject(s).is_some_and(|r| {
                        r.overlord == *owner && r.script_type_id() == "daimyo_vassal"
                    })
                })
                .unwrap();
            let day = game.start_date();
            ties.add_subject_type_since(
                "FRA",
                subject,
                &w.diplomacy_rules().subject_types["daimyo_vassal"],
                Some(day),
            );
            let mut changed = w.clone().with_diplomacy(ties.clone());
            assert_eq!(
                peace(&changed, owner, k).unwrap().0 + 1,
                peace(w, owner, k).unwrap().0
            );
            assert_eq!(peace(&changed, "FRA", k), None);
            use_action(&mut changed, owner, day, "expel_ronin");
            let flat = |w: &World| {
                w.country_modifier_breakdown(subject, K::LibertyDesire)
                    .unwrap()
                    .flat_total
            };
            assert_eq!(flat(&changed), Money::ZERO);
            let mut prior = w.clone();
            use_action(&mut prior, owner, day, "expel_ronin");
            assert_eq!(flat(&prior.with_diplomacy(ties)), Money::from(-5));
        }
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR with Mandate of Heaven"]
fn later_bookmark_uses_current_shogun() {
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::Base1375Free.selection();
    selection
        .dlcs
        .push("dlc/dlc066_mandate_of_heaven/dlc066.zip".into());
    let mounted = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let game = mounted.opening(Some("1600.10.21"), None, None).unwrap();
    let w = game.state();
    let k = K::YearlyLegitimacy;
    let count = w
        .country_tags()
        .filter(|s| {
            w.diplomacy()
                .subject(s)
                .is_some_and(|r| r.overlord == "TKG" && r.script_type_id() == "daimyo_vassal")
                && w.wars_of(s).next().is_none()
                && w.owned_land_provinces(s).next().is_some()
        })
        .count();
    println!(
        "later TKG {count} {:?}, ASK {:?}, ODA {:?}",
        peace(w, "TKG", k),
        peace(w, "ASK", k),
        peace(w, "ODA", k)
    );
    assert!(count > 0);
    assert_eq!(peace(w, "TKG", k).unwrap().0, count);
    assert_eq!(peace(w, "ASK", k), None);
    assert_eq!(peace(w, "ODA", k), None);
}

#[test]
#[ignore = "requires EU4_GAME_DIR with Mandate of Heaven"]
fn historical_isolation_eligibility_does_not_supply_a_level() {
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::Base1375Free.selection();
    selection
        .dlcs
        .push("dlc/dlc066_mandate_of_heaven/dlc066.zip".into());
    let mounted = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    for (date, religion, eligible) in [
        ("1579.1.23", "catholic", false),
        ("1587.6.11", "shinto", true),
    ] {
        let game = mounted.opening(Some(date), None, None).unwrap();
        let w = game.state();
        let tag = "OTM";
        let faith = w.country(tag).unwrap().religion.as_deref().unwrap();
        let tie = w.diplomacy().subject(tag).unwrap();
        let feature = w.script_catalog().faith_rules.features[faith]
            .special_switches
            .get("uses_isolationism")
            .copied()
            .unwrap_or(false);
        println!(
            "{date} {tag} {faith} {feature} {} {}",
            tie.overlord,
            tie.script_type_id()
        );
        assert_eq!(faith, religion);
        assert_eq!(feature, eligible);
        assert!(w.owned_land_provinces(tag).next().is_some());
        assert_eq!(tie.overlord, "ODA");
        assert_eq!(tie.script_type_id(), "daimyo_vassal");
    }
}

#[test]
fn daimyo_desire_stacks_with_officers_and_same_continent_but_not_tributaries() {
    use augustus_core::script::ProvinceGeography;
    let g = scenario(35, "");
    let d = g.start_date();
    let mut economy = g.state().economy_rules().clone();
    economy.officer_liberty = Money::from(-5);
    let mut w = g
        .state()
        .clone()
        .with_economy_rules(economy)
        .with_script_geography(
            (1..=6)
                .map(|id| {
                    (
                        id,
                        ProvinceGeography {
                            continent: Some("home".into()),
                            ..Default::default()
                        },
                    )
                })
                .collect(),
        );
    let mut ties = augustus_core::DiplomacyState::default();
    assert!(ties.add_opening_tributary("FRA", "ENG"));
    let tribute = w.clone().with_diplomacy(ties);
    assert_eq!(peace(&tribute, "FRA", K::YearlyLegitimacy), None);
    assert!(
        !tribute
            .quote_government_interaction("FRA", MID, "expel_ronin", d, None)
            .unwrap()
            .available
    );
    let before = w.liberty_desire("ENG").unwrap();
    let send = |enabled| Command::SetSendOfficers {
        actor: "FRA".into(),
        subject: "ENG".into(),
        enabled,
    };
    use_action(&mut w, "FRA", d, "expel_ronin");
    w.execute(send(true), d).unwrap();
    linked_policy::set(&mut w, d, "court_policy", true);
    assert_eq!(w.liberty_desire("ENG"), Some(before - 22));
    linked_policy::set(&mut w, d, "court_policy", false);
    assert_eq!(w.liberty_desire("ENG"), Some(before - 12));
    w.execute(send(false), d).unwrap();
    assert_eq!(w.liberty_desire("ENG"), Some(before - 7));
}
