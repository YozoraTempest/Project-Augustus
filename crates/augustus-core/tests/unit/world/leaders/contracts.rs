// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::{
    Command,
    leaders::*,
    script::{HookAction, OnAction},
};
fn catalog() -> ScriptCatalog {
    let mut c = ScriptCatalog::default();
    c.leader_traits.entries.insert(
        "swift".into(),
        LeaderTrait {
            chance: PersonalityWeight {
                allow: LeaderCondition {
                    admiral: Some(false),
                    ..Default::default()
                },
                base: 1000,
                modifiers: vec![],
            },
            effects: BTreeMap::from([
                ("movement_speed".into(), 100),
                ("land_attrition".into(), -200),
            ]),
        },
    );
    c
}
#[test]
fn wartime_general_keeps_ties_and_spends_only_when_recruiting() {
    let mut catalog = catalog();
    catalog.on_actions.insert(
        OnAction::LeaderRecruited.key().into(),
        vec![HookAction::Effects(vec![EffectStmt::AddPrestige(1)])],
    );
    let mut w = war().with_script_catalog(catalog);
    let second = w.split_army("AAA", 1, 3).unwrap();
    assert_eq!(
        w.army_rows()[&1].strength(),
        w.army_rows()[&second].strength()
    );
    let before = w.country("AAA").unwrap().monarch_power.mil;
    let cost = w.quote_general("AAA").unwrap();
    w.commission_wartime_general("AAA", date(), &[1, second]);
    let general = w.army_rows()[&1].general_id().unwrap();
    assert_eq!(w.army_rows()[&second].general_id(), None);
    assert_eq!(w.country("AAA").unwrap().monarch_power.mil, before - cost);
    w.assign_general("AAA", 1, None).unwrap();
    let draws = w.military.general_random.count();
    w.commission_wartime_general("AAA", date(), &[1, second]);
    assert_eq!(w.army_rows()[&1].general_id(), Some(general));
    assert_eq!(w.military.general_random.count(), draws);
    assert_eq!(w.country("AAA").unwrap().monarch_power.mil, before - cost);
    assert_eq!(w.country("AAA").unwrap().prestige_milli, 1);
}

#[test]
fn wartime_drill_stops_for_ai_and_preserves_the_human_order() {
    let mut w = war();
    w.guard_rules_mut().cradle = true;
    for (tag, id) in [("AAA", 1), ("BBB", 2)] {
        w.create_general(tag, 0);
        w.assign_general(tag, id, Some(id)).unwrap();
        let expected = w.quote_army_drill(tag, id, true, date()).unwrap();
        w.set_army_drill(tag, id, true, expected, date()).unwrap();
    }
    let player = w.army_drill(2);
    let decisions = w.direct_war_ai_observed(&["BBB"], date(), None);
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0].country, "AAA");
    assert!(!w.army_drill(1).drilling());
    assert!(player.drilling());
    assert_eq!(w.army_drill(2), player);
}

#[test]
fn leader_local_march_follows_assignment() {
    let mut w = world().with_script_catalog(catalog());
    let second = w.split_army("AAA", 1, 3).unwrap();
    w.create_general("AAA", 0);
    w.military.generals.get_mut(&1).unwrap().personality = Some("swift".into());
    let speed = |w: &World, id| w.army_march_speed(&w.army_rows()[&id]);
    let base = [speed(&w, 1), speed(&w, second)];
    w.assign_general("AAA", 1, Some(1)).unwrap();
    assert_eq!(speed(&w, 1), base[0] * Money::new(11, 1));
    assert_eq!(speed(&w, second), base[1]);
    assert_eq!(w.army_leader_rate(second, "land_attrition"), 0);
    w.assign_general("AAA", 1, None).unwrap();
    w.assign_general("AAA", second, Some(1)).unwrap();
    assert_eq!(speed(&w, 1), base[0]);
    assert_eq!(speed(&w, second), base[1] * Money::new(11, 1));
    assert_eq!(w.army_leader_rate(second, "land_attrition"), -200);
    assert!(w.script_catalog.modifiers.is_empty());
}
#[test]
fn leader_rights_and_single_trait_no_reroll() {
    let mut w = world().with_script_catalog(catalog());
    w.create_general("AAA", 0);
    w.assign_general("AAA", 1, Some(1)).unwrap();
    let ctx = w.army_context(1).unwrap();
    let before = w.military.general_random.count();
    let gain = 5 * MICRO_PER_POINT;
    assert_eq!(w.grant_battle_trait(&ctx, gain), None);
    assert_eq!(w.military.general_random.count(), before);
    let mut c = catalog();
    c.enabled_dlcs.insert("Rights of Man".into());
    w = w.with_script_catalog(c);
    assert_eq!(w.grant_battle_trait(&ctx, gain).as_deref(), Some("swift"));
    let saved = w.capture_leader_traits_and_admirals();
    let after = w.military.general_random.count();
    w.restore_leader_traits_and_admirals(saved).unwrap();
    assert_eq!(w.grant_battle_trait(&ctx, gain), None);
    assert_eq!(w.military.general_random.count(), after);
}

fn admiral_fleet(country: &str, province: u32, ship: u32) -> Fleet {
    Fleet {
        flagships: Default::default(),
        country: country.into(),
        province,
        mission: None,
        admiral: None,
        explorer: false,
        ships: BTreeMap::from([(ship, "cutter".into())]),
        movement: None,
        condition: Default::default(),
        retreating: false,
    }
}

#[test]
fn naval_ai_assigns_in_country_order_and_retries_unfunded_ports() {
    let mut catalog = catalog();
    catalog.on_actions.insert(
        OnAction::LeaderRecruited.key().into(),
        vec![HookAction::Effects(vec![EffectStmt::AddPrestige(1)])],
    );
    let mut w = war().with_script_catalog(catalog);
    w.military_rules.officers.admiral_cost = Some(50);
    w.naval_rules.ships.insert("cutter".into(), cutter());
    w.naval_rules.ports.extend([(1, 5), (2, 5)]);
    w.country_mut("AAA").unwrap().monarch_power.dip = 50;
    w.country_mut("BBB").unwrap().monarch_power.dip = 50;
    w.naval.fleets.insert(1, admiral_fleet("BBB", 2, 2));
    w.naval.fleets.insert(3, admiral_fleet("AAA", 1, 4));
    w.naval.fleets.insert(5, admiral_fleet("AAA", 1, 6));
    w.naval.last_id = 6;

    // 先检查同日招募失败与玩家席位，不消耗外交点或随机数。
    let mut poor = w.clone();
    poor.country_mut("BBB").unwrap().monarch_power.dip = 49;
    let draws = poor.military.general_random.count();
    poor.direct_admirals(&["AAA"], date());
    assert!(poor.generals().is_empty());
    assert_eq!(poor.country("BBB").unwrap().monarch_power.dip, 49);
    assert_eq!(poor.military.general_random.count(), draws);
    poor.country_mut("BBB").unwrap().monarch_power.dip = 50;
    poor.direct_admirals(&["AAA"], date());
    assert!(poor.fleet_admiral(1).is_some());
    assert_eq!(poor.country("AAA").unwrap().monarch_power.dip, 50);

    w.direct_admirals(&[], date());
    assert_eq!(w.fleets()[&3].admiral, None);
    let first = w.fleets()[&5].admiral.unwrap();
    let second = w.fleets()[&1].admiral.unwrap();
    assert!(first < second);
    for tag in ["AAA", "BBB"] {
        assert_eq!(w.country(tag).unwrap().prestige_milli, 1);
        assert_eq!(w.country(tag).unwrap().monarch_power.dip, 0);
    }
}

#[test]
fn admiral_leader_commands_and_pips() {
    let mut w = world();
    w.military_rules.officers.admiral_cost = Some(50);
    w.country_mut("AAA").unwrap().monarch_power.dip = 100;
    w.naval_rules.ports.insert(1, 5);
    w.naval.fleets.insert(7, admiral_fleet("AAA", 1, 8));
    let country = "AAA".to_string();
    w.execute(
        Command::RecruitAdmiral {
            country: country.clone(),
        },
        date(),
    )
    .unwrap();
    assert_eq!(w.country("AAA").unwrap().monarch_power.dip, 50);
    assert_eq!(w.country("AAA").unwrap().monarch_power.mil, 100);
    assert!(w.quote_general_assignment("AAA", 1, Some(1)).is_err());
    w.execute(
        Command::AssignAdmiral {
            country: country.clone(),
            fleet: 7,
            admiral: Some(1),
        },
        date(),
    )
    .unwrap();
    let l = w.military.generals.get_mut(&1).unwrap();
    [l.fire, l.shock, l.maneuver, l.siege] = [1, 2, 3, 4];
    assert_eq!(
        w.naval_leader_damage_factor(7, 0, ShipKind::Heavy),
        Money::new(117, 2)
    );
    assert_eq!(w.admiral_blockade_bonus(7), Money::new(4, 1));
    let saved = w.capture_leader_traits_and_admirals();
    w.execute(
        Command::DismissAdmiral {
            country,
            admiral: 1,
        },
        date(),
    )
    .unwrap();
    assert_eq!(w.fleets()[&7].admiral, None);
    assert!(w.generals().is_empty());
    w.restore_leader_traits_and_admirals(saved).unwrap();
    assert_eq!(w.fleet_admiral(7).unwrap().siege, 4);
}
#[test]
fn leader_hook_once_after_battle() {
    let mut c = catalog();
    c.enabled_dlcs.insert("Rights of Man".into());
    c.leader_traits.gain_permille = 1_000_000;
    for (action, amount) in [
        (OnAction::LeaderRecruited, 1),
        (OnAction::BattleWonCountry, 10),
        (OnAction::BattleLostCountry, 100),
        (OnAction::BattleWonUnit, 1000),
    ] {
        c.on_actions.insert(
            action.key().into(),
            vec![HookAction::Effects(vec![EffectStmt::AddPrestige(amount)])],
        );
    }
    let mut w = war().with_script_catalog(c);
    w.execute(
        Command::RecruitGeneral {
            country: "AAA".into(),
        },
        date(),
    )
    .unwrap();
    w.assign_general("AAA", 1, Some(1)).unwrap();
    let prestige = |w: &World| {
        w.country("AAA").unwrap().prestige_milli + w.country("BBB").unwrap().prestige_milli
    };
    assert_eq!(prestige(&w), 1);
    for id in [1, 2] {
        w.military.armies.get_mut(&id).unwrap().province = 4;
    }
    for days in 0..120 {
        w.resolve_battles(date().checked_add_days(days).unwrap(), None);
        if w.battle_report(4).is_some() {
            break;
        }
        assert_eq!(prestige(&w), 1);
    }
    assert!(w.battle_report(4).is_some());
    let report = w.battle_report(4).unwrap();
    assert_eq!(
        report.earned_traits.get(&1).map(String::as_str),
        Some("swift")
    );
    assert_eq!(
        report
            .commanders
            .unwrap()
            .into_iter()
            .flatten()
            .collect::<Vec<_>>(),
        [1]
    );
    // record_finished_battle also awards the winner 100 milli-prestige.
    assert_eq!(prestige(&w), 100 + 1 + 10 + 100 + 1000);
}

#[test]
fn admiral_leader_trait_and_death_clear_binding() {
    let mut c = catalog();
    c.enabled_dlcs.insert("Rights of Man".into());
    c.leader_traits.entries.insert(
        "prize".into(),
        LeaderTrait {
            chance: PersonalityWeight {
                allow: LeaderCondition {
                    admiral: Some(true),
                    ..Default::default()
                },
                base: 1000,
                modifiers: vec![],
            },
            effects: BTreeMap::from([
                ("capture_ship_chance".into(), 200),
                ("ship_durability".into(), 50),
            ]),
        },
    );
    let ship = cutter();
    let mut w = world().with_script_catalog(c).with_naval_rules(NavalRules {
        ships: [(ship.id.clone(), ship)].into(),
        ..Default::default()
    });
    w.military_rules.officers.admiral_cost = Some(50);
    w.country_mut("AAA").unwrap().monarch_power.dip = 50;
    w.naval_rules.ports.insert(1, 5);
    w.naval.fleets.insert(
        7,
        Fleet {
            flagships: Default::default(),
            country: "AAA".into(),
            province: 1,
            mission: None,
            admiral: None,
            explorer: false,
            ships: [(8, "cutter".into())].into(),
            movement: None,
            condition: Default::default(),
            retreating: false,
        },
    );
    w.recruit_leader("AAA", true, date()).unwrap();
    w.assign_admiral("AAA", 7, Some(1)).unwrap();
    let ctx = w.naval_leader_context(7).unwrap();
    assert_eq!(
        try_grant_naval_battle_leader_trait(&mut w, 7, 5 * MICRO_PER_POINT, &ctx).as_deref(),
        Some("prize")
    );
    assert_eq!(w.leader_capture_ship_chance(7), Money::new(2, 1));
    assert_eq!(w.leader_capture_ship_chance(9), Money::ZERO);
    assert_eq!(w.fleet_leader_rate(7, "ship_durability"), 50);
    w.retire_admirals(GameDate::new(1700, 1, 1).unwrap());
    assert!(w.generals().is_empty());
    assert!(w.fleets()[&7].admiral.is_none());
}

#[test]
fn leader_save_preserves_legacy_generals_and_admiral_service() {
    use crate::{SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame};

    let content = world().with_script_catalog(catalog());
    let mut w = content.clone();
    w.military_rules.officers.admiral_cost = Some(50);
    w.country_mut("AAA").unwrap().monarch_power.dip = 50;
    w.recruit_leader("AAA", false, date()).unwrap();
    w.recruit_leader("AAA", true, date()).unwrap();
    w.create_general("AAA", 0);
    w.military.generals.get_mut(&3).unwrap().personality = Some("swift".into());

    let bytes = SaveCodec::encode_json(&SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: String::new(),
        opening_date: date(),
        rules_selection: Default::default(),
        debug_tainted: false,
        game: SavedGame::capture(&w, &Simulation::new(date()), "AAA"),
    })
    .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let general = &json["game"]["military"]["generals"]["1"];
    // A plain general keeps the original v22 fields.
    assert_eq!(general.as_object().unwrap().len(), 5);
    let restored = SaveCodec::decode_current_json(&bytes)
        .unwrap()
        .game
        .restore(&content)
        .unwrap()
        .world;
    assert_eq!(restored.generals(), w.generals());
    assert_eq!(restored.generals()[&1].commissioned, None);
    assert_eq!(restored.generals()[&2].commissioned, Some(date()));
}
