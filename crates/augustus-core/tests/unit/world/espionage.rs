// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::world::trade::test_fixtures::military_rules;
use crate::{Command, Country, Province, ProvinceKind, Simulation, SpyMission::*};

fn day(month: u8) -> GameDate {
    GameDate::new(1500, month, 1).unwrap()
}

fn month_start(world: &mut World, month: u8) {
    Simulation::new(day(month).previous_day().unwrap()).advance_days(world, 1, None);
}

fn world() -> World {
    let tags = ["AAA", "BBB", "CCC"];
    let provinces = (1..)
        .zip(tags)
        .map(|(id, tag)| {
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some(tag.into());
            p.controller = p.owner.clone();
            p.development.tax = Some(1);
            p.development.production = Some(1);
            p.development.manpower = Some(1);
            (id, p)
        })
        .collect();
    World::new(
        tags.map(Country::new),
        provinces,
        [1, 2, 3],
        [],
        military_rules(),
        [],
    )
    .unwrap()
    .with_visibility_map([(1, 2), (1, 3), (2, 3)], BTreeMap::new())
}

#[test]
fn network_distance_wraps_and_divides_the_net_offence() {
    let mut w = world().with_diplomat_travel(
        6000,
        [(1, [5500, 0]), (2, [500, 0])].into(),
        std::num::NonZeroU32::new(2000).unwrap(),
    );
    w.countries.get_mut("AAA").unwrap().capital = Some(1);
    w.countries.get_mut("BBB").unwrap().capital = Some(2);
    let ab = NetworkKey::new("AAA", "BBB");
    w.set_spy_modifiers(
        ab.clone(),
        SpyModifiers {
            offence_permille: 300,
            defence_permille: 200,
            ..Default::default()
        },
    );
    let rate = w.spy_rate_breakdown(&ab);
    assert_eq!(rate.modifiers.distance_penalty_permille, 100);
    assert_eq!(rate.growth_micro, 1_500_000);
}

#[test]
fn postings_share_slots_and_only_modify_the_directed_network() {
    let mut w = world();
    let ab = NetworkKey::new("AAA", "BBB");
    let ac = NetworkKey::new("AAA", "CCC");
    let ba = NetworkKey::new("BBB", "AAA");
    let cb = NetworkKey::new("CCC", "BBB");
    w.start_spy_mission("BBB", "AAA", Counterespionage, day(1))
        .unwrap();
    for key in [&ac, &cb, &ba, &ab] {
        w.start_spy_mission(&key.actor, &key.host, BuildSpyNetwork, day(1))
            .unwrap();
    }
    assert_eq!(
        w.start_spy_mission("AAA", "BBB", BuildSpyNetwork, day(1)),
        Err(SpyError::Duplicate)
    );
    assert!(
        !w.quote_diplomatic_action(
            "AAA",
            "BBB",
            crate::DiplomaticAction::SendImproveRelations,
            day(1)
        )
        .allowed
    );
    w.set_spy_modifiers(
        ab.clone(),
        SpyModifiers {
            targeted_offence_permille: 250,
            ..Default::default()
        },
    );
    let base = w.spy_rate_breakdown(&ac);
    assert!(w.spy_rate_breakdown(&ab).monthly_discovery_ppm > base.monthly_discovery_ppm);
    month_start(&mut w, 2);
    assert_eq!(w.spy_network(&ab).balance_milli, 1125);
    for key in [&ba, &cb, &ac] {
        assert_eq!(w.spy_rate_breakdown(key), base);
        assert_eq!(w.spy_network(key).balance_milli, 1500);
    }
    w.recall_spy_mission("BBB", "AAA", Counterespionage, day(2))
        .unwrap();
    assert_eq!(w.spy_rate_breakdown(&ab).growth_micro, 1_875_000);
    w.set_spy_modifiers(
        ab.clone(),
        SpyModifiers {
            targeted_offence_permille: 330,
            ..Default::default()
        },
    );
    month_start(&mut w, 3);
    assert_eq!(w.spy_network(&ab).balance_milli, 3120);
    let arrival = w
        .recall_spy_mission("AAA", "BBB", BuildSpyNetwork, day(3))
        .unwrap();
    assert_eq!(w.spy_network(&ab).balance_milli, 3120);
    assert_eq!(
        w.start_spy_mission("AAA", "BBB", BuildSpyNetwork, day(3)),
        Err(SpyError::NoDiplomat)
    );
    month_start(&mut w, 4);
    assert_eq!(w.spy_network(&ab).balance_milli, 2120);
    assert!(arrival < day(4));
    w.start_spy_mission("AAA", "BBB", BuildSpyNetwork, day(4))
        .unwrap();
    w.set_spy_modifiers(
        ab.clone(),
        SpyModifiers {
            targeted_offence_permille: 1,
            ..Default::default()
        },
    );
    month_start(&mut w, 5);
    assert_eq!(w.spy_network(&ab).remainder_micro, 500);
    month_start(&mut w, 6);
    assert_eq!(w.spy_network(&ab).balance_milli, 5123);
    w.adjust_spy_network(&ab, -10_000).unwrap();
    assert_eq!(w.spy_network(&ab).balance_milli, 0);
}

#[test]
fn discovery_replays_after_spending_and_failed_detection_does_not_shift_loss() {
    let rules = SpyRules {
        monthly_discovery_ppm: 1_000_000,
        ..Default::default()
    };
    let mut w = world().with_spy_rules(rules);
    // Advance both streams before saving, so resetting either on load changes the replay.
    w.start_spy_mission("BBB", "CCC", BuildSpyNetwork, day(1))
        .unwrap();
    w.adjust_spy_network(&NetworkKey::new("BBB", "CCC"), 50_000)
        .unwrap();
    let ab = NetworkKey::new("AAA", "BBB");
    let ac = NetworkKey::new("AAA", "CCC");
    w.start_spy_mission("AAA", "CCC", BuildSpyNetwork, day(1))
        .unwrap();
    w.adjust_spy_network(&ac, 23_500).unwrap();
    month_start(&mut w, 2);
    assert_eq!(w.spy_network(&ac).balance_milli, 25_000);
    w.adjust_spy_network(&ac, 100_000).unwrap();
    assert_eq!(
        w.spend_spy_network(&ac, 100_001),
        Err(SpyError::InsufficientBalance)
    );
    w.spend_spy_network(&ac, 20_000).unwrap();
    assert_eq!(w.spy_network(&ac).balance_milli, 80_000);
    let cb = NetworkKey::new("CCC", "BBB");
    w.start_spy_mission("CCC", "BBB", BuildSpyNetwork, day(2))
        .unwrap();
    w.adjust_spy_network(&cb, 60_000).unwrap();
    let snapshot = serde_json::to_vec(&w.capture_espionage()).unwrap();
    let diplomacy = serde_json::to_vec(w.diplomacy()).unwrap();
    let mut restored = world()
        .with_spy_rules(rules)
        .with_diplomacy(serde_json::from_slice(&diplomacy).unwrap());
    restored
        .restore_espionage(serde_json::from_slice(&snapshot).unwrap(), day(2))
        .unwrap();
    for _ in 0..10 {
        let _ = w.spy_rate_breakdown(&ac);
    }
    assert_eq!(
        serde_json::to_vec(&w.capture_espionage()).unwrap(),
        snapshot
    );
    let mut extra = w.clone();
    extra
        .start_spy_mission("AAA", "BBB", BuildSpyNetwork, day(2))
        .unwrap();
    extra.adjust_spy_network(&ab, 30_000).unwrap();
    extra.set_spy_modifiers(
        ab.clone(),
        SpyModifiers {
            defence_permille: -999,
            ..Default::default()
        },
    );
    for run in [&mut w, &mut restored, &mut extra] {
        month_start(run, 3);
    }
    // 防御减去 99.9% 后本月增长 1.5 × 1.999，未满千分之一的部分留到下月。
    assert_eq!(extra.spy_network(&ab).balance_milli, 32_998);
    assert_eq!(extra.spy_network(&ab).remainder_micro, 500);
    assert_eq!(extra.spy_network(&ac), w.spy_network(&ac));
    assert_eq!(extra.spy_network(&cb), w.spy_network(&cb));
    assert_eq!(
        serde_json::to_vec(&restored.capture_espionage()).unwrap(),
        serde_json::to_vec(&w.capture_espionage()).unwrap()
    );
    let spy = crate::espionage::CovertWarGoal::SpyDiscovered;
    assert!(
        restored
            .covert_war_goals("CCC", "AAA", day(3))
            .contains(&spy)
    );
    assert!(
        !restored
            .covert_war_goals("CCC", "AAA", day(3).checked_add_months(12).unwrap())
            .contains(&spy)
    );
    let after = w.spy_network(&ac).balance_milli;
    assert!((51_500..=71_500).contains(&after));
    let until = GameDate::new(1501, 3, 1).unwrap();
    assert_eq!(
        w.start_spy_mission("AAA", "CCC", BuildSpyNetwork, until.previous_day().unwrap()),
        Err(SpyError::Blocked(until))
    );
    assert!(
        matches!(w.diplomacy().diplomat_pool("AAA").tasks()[0], DiplomatTask::Returning { arrives_on } if arrives_on > day(3))
    );
    w.spend_spy_network(&ac, 1000).unwrap();
    month_start(&mut w, 4);
    assert_eq!(w.spy_network(&ac).balance_milli, after - 2000);
    w.start_spy_mission("AAA", "CCC", BuildSpyNetwork, until)
        .unwrap();
    let mut invalid = w.capture_espionage();
    invalid.networks.push(invalid.networks[0].clone());
    assert_eq!(
        w.restore_espionage(invalid, until),
        Err(SpyError::InvalidState)
    );
    assert_eq!(w.spy_network(&ac).balance_milli, after - 2000);
}

#[test]
fn diplomacy_improvement_follows_the_posting_and_updates_only_the_observer() {
    let mut w = world();
    for (actor, target) in [("AAA", "BBB"), ("AAA", "CCC"), ("BBB", "AAA")] {
        w.execute(
            Command::SendImproveRelations {
                actor: actor.into(),
                target: target.into(),
            },
            day(1),
        )
        .unwrap();
    }
    w.set_improve_relation_bonus("AAA", "BBB", 200);
    month_start(&mut w, 2);
    assert_eq!(w.opinion_milli("BBB", "AAA"), Some(3600));
    assert_eq!(w.opinion_milli("AAA", "BBB"), Some(3000));
    assert_eq!(w.opinion_milli("CCC", "AAA"), Some(3000));
    assert_eq!(w.opinion_milli("AAA", "CCC"), Some(0));
    w.set_improve_relation_bonus("AAA", "BBB", 0);
    month_start(&mut w, 3);
    assert_eq!(w.opinion_milli("BBB", "AAA"), Some(6600));
}
#[test]
fn networks_discount_only_the_besieger_observer_and_unlocked_research() {
    use crate::{MonarchPowerKind::Adm, TechnologyLevel, TechnologyRules};
    let mut w = world()
        .with_province_regions([(2, 1), (3, 1)])
        .with_opening_wars(
            vec![crate::OpeningWarSpec {
                started_on: day(1),
                casus_belli: crate::CasusBelli::NoCb,
                attackers: vec![("AAA".into(), day(1))],
                defenders: vec![("BBB".into(), day(1))],
            }],
            vec![],
        );
    let cost = |w: &World| {
        w.quote_peace("AAA", "BBB", &[2], day(1))
            .unwrap()
            .ae_impacts
    };
    let base = cost(&w);
    let ab = NetworkKey::new("AAA", "BBB");
    w.adjust_spy_network(&NetworkKey::new("BBB", "AAA"), 100_000)
        .unwrap();
    assert_eq!(cost(&w), base);
    assert_eq!(w.siege_context(Some("AAA"), 2, 0).siege_ability_permille, 0);
    w.adjust_spy_network(&ab, 50_000).unwrap();
    assert_eq!(
        w.siege_context(Some("AAA"), 2, 0).siege_ability_permille,
        100
    );
    assert_eq!(cost(&w)["BBB"], 2295);
    assert_eq!(cost(&w)["CCC"], base["CCC"]);
    let mut rules = TechnologyRules {
        base_cost: 600,
        ..Default::default()
    };
    rules.levels[0] = vec![
        TechnologyLevel {
            year: 1450,
            idea_slots: 0,
            colonial_range: 0,
            modifiers: Default::default(),
            expects_institution: Default::default()
        };
        8
    ];
    w = w.with_technology_rules(rules);
    let a = w.country_mut("AAA").unwrap();
    a.dip_tech = Some(8);
    a.adm_tech = Some(0);
    a.monarch_power.adm = 700;
    w.country_mut("BBB").unwrap().adm_tech = Some(6);
    w.country_mut("CCC").unwrap().adm_tech = Some(1);
    w.adjust_spy_network(&NetworkKey::new("AAA", "CCC"), 100_000)
        .unwrap();
    assert_eq!(w.quote_technology("AAA", Adm, day(1)).unwrap().cost, 600);
    w.country_mut("AAA").unwrap().dip_tech = Some(9);
    assert_eq!(w.study_technology("AAA", Adm), Some(("BBB", 150)));
    assert_eq!(w.quote_technology("AAA", Adm, day(1)).unwrap().cost, 510);
    w.advance_technology("AAA", Adm, 1, 510, day(1)).unwrap();
    assert_eq!(w.country("AAA").unwrap().monarch_power.adm, 190);
    assert_eq!(w.spy_network(&ab).balance_milli, 50_000);
}

use crate::{
    Money, MultiSeatFog, SeatViewKind, WorldChangeLog,
    espionage::{
        CovertClause, CovertKind as K, CovertPrivileges, CovertScript, CovertSelection as S,
    },
};
fn frontier() -> World {
    frontier_with_roads(&[])
}

fn frontier_with_roads(extra: &[(u32, u32)]) -> World {
    let tags = ["AAA", "BBB", "CCC", "DDD"];
    let mut countries = tags.map(Country::new);
    for country in &mut countries {
        country.dip_tech = Some(30);
        country.adm_tech = Some(3);
        country.finances.refund(Money::from(1000));
    }
    let provinces = (1..)
        .zip(["AAA", "BBB", "CCC", "BBB", "BBB", "CCC", "DDD", "DDD"])
        .map(|(id, t)| {
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some(t.into());
            p.controller = p.owner.clone();
            p.development.tax = Some(1);
            p.development.production = Some(1);
            p.development.manpower = Some(1);
            (id, p)
        })
        .collect();
    let edges = [(1, 2), (1, 4), (3, 2), (3, 4)]
        .into_iter()
        .chain(extra.iter().copied())
        .map(|(from, to)| crate::LandConnection {
            from,
            to,
            distance: 10,
        });
    let mut rules = military_rules();
    rules.starting_army_size = Money::ONE;
    let mut w = World::new(countries, provinces, 1..=8, [], rules, edges)
        .unwrap()
        .with_visibility_map(
            [(1, 2), (4, 8)],
            BTreeMap::from([
                ("AAA".into(), vec![3, 4]),
                ("BBB".into(), vec![5, 7]),
                ("CCC".into(), vec![2, 4]),
            ]),
        )
        .with_script_geography(
            (2..=8)
                .map(|p| {
                    (
                        p,
                        crate::script::ProvinceGeography {
                            area: Some("plain".into()),
                            region: Some("coast".into()),
                            ..Default::default()
                        },
                    )
                })
                .collect(),
        );
    w.adjust_spy_network(&NetworkKey::new("AAA", "BBB"), 100_000)
        .unwrap();
    w
}

fn act(w: &mut World, kind: K, s: S) -> u64 {
    let order = w.quote_covert("AAA", "BBB", kind, s, day(1)).unwrap();
    w.execute_covert("AAA", &order, day(1), None).unwrap()
}

#[test]
fn infiltration_is_revocable_and_stolen_maps_only_commit_permanent_differences() {
    let mut w = frontier();
    let mut fog = MultiSeatFog::default();
    let a = SeatViewKind::Country("AAA".into());
    fog.add_seat(&mut w, a.clone());
    let before = w.exploration_memory().clone();
    let id = act(&mut w, K::InfiltrateAdministration, S::None);
    let changes = fog.sync(&mut w, &WorldChangeLog::default());
    assert!(changes[&a].discovered.is_empty());
    let seat = &fog.seats()[&a];
    assert!(!seat.sight_providers.contains("BBB"));
    assert_eq!(seat.states[4], 1);
    assert!(seat.military_visible(4));
    assert!(!seat.military_visible(5));
    assert!(!seat.military_visible(6));
    assert_eq!(w.exploration_memory(), &before);
    let mut expired = w.clone();
    let end = day(1).checked_add_months(60).unwrap();
    Simulation::new(end.previous_day().unwrap()).advance_days(&mut expired, 1, None);
    assert!(
        expired
            .infiltration_sight("AAA", &seat.states, end)
            .is_empty()
    );
    assert!(expired.capture_espionage().operations.is_empty());

    // Two grants can overlap after a rejoin. Removing one must not erase the other.
    let mut saved = w.capture_espionage();
    let mut second = saved.operations[0].clone();
    saved.serial += 1;
    second.id = saved.serial;
    let second_id = second.id;
    saved.operations.push(second);
    w.restore_espionage(saved, day(1)).unwrap();
    act(&mut w, K::Cancel, S::Operation(id));
    fog.sync(&mut w, &WorldChangeLog::default());
    assert!(fog.seats()[&a].military_visible(4));
    w.adjust_spy_network(&NetworkKey::new("BBB", "DDD"), 40_000)
        .unwrap();
    let bd = w
        .quote_covert("BBB", "DDD", K::InfiltrateAdministration, S::None, day(1))
        .unwrap();
    w.execute_covert("BBB", &bd, day(1), None).unwrap();
    let steal = || S::Region("coast".into());
    assert!(
        w.quote_covert("AAA", "BBB", K::StealMaps, steal(), day(1))
            .is_err()
    );
    w.spawn_starting_armies();
    let order = w
        .quote_covert("AAA", "BBB", K::StealMaps, steal(), day(1))
        .unwrap();
    assert_eq!(order.quote().count, 2);
    assert_eq!(w.exploration_memory(), &before);
    assert_eq!(
        w.execute_covert("CCC", &order, day(1), None),
        Err(SpyError::Stale)
    );
    w.execute_covert("AAA", &order, day(1), None).unwrap();
    assert!(
        w.quote_covert("AAA", "BBB", K::StealMaps, steal(), day(1))
            .is_err()
    );
    let delta = fog.sync(&mut w, &WorldChangeLog::default());
    assert_eq!(delta[&a].discovered, vec![5, 7]);
    act(&mut w, K::Cancel, S::Operation(second_id));
    fog.sync(&mut w, &WorldChangeLog::default());
    let seat = &fog.seats()[&a];
    assert!(seat.military_visible(2));
    assert!(!seat.military_visible(4));
    assert!(!seat.military_visible(5));
    assert_eq!(&seat.states[4..], &[1, 1, 0, 1, 0]);
    assert_eq!(
        w.spy_network(&NetworkKey::new("AAA", "BBB")).balance_milli,
        10_000
    );
}

#[test]
fn paid_claims_bind_the_beneficiary_and_fail_atomically_on_balance_or_seat_changes() {
    let mut w = frontier();
    let mut dip = w.diplomacy().clone();
    dip.add_subject("AAA", "CCC", crate::SubjectKind::Vassal);
    w = w.with_diplomacy(dip);
    let key = NetworkKey::new("AAA", "BBB");
    let area = |tag: &str| S::Area {
        area: "plain".into(),
        beneficiary: tag.into(),
    };
    assert!(
        w.quote_covert("AAA", "BBB", K::ClaimState, area("CCC"), day(1))
            .is_err()
    );
    w.set_covert_privileges(
        "AAA",
        CovertPrivileges {
            claim_states: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        w.quote_covert("AAA", "BBB", K::ClaimState, area("DDD"), day(1))
            .is_err()
    );
    let order = w
        .quote_covert("AAA", "BBB", K::ClaimState, area("CCC"), day(1))
        .unwrap();
    assert_eq!(order.quote().network_milli, 30_000);
    w.spend_spy_network(&key, 1000).unwrap();
    assert_eq!(
        w.execute_covert("AAA", &order, day(1), None),
        Err(SpyError::Stale)
    );
    assert!(!w.diplomacy().has_claim("CCC", 2));
    assert_eq!(w.spy_network(&key).balance_milli, 99_000);
    w.adjust_spy_network(&key, 1000).unwrap();
    assert_eq!(
        w.execute_covert("AAA", &order, day(1), None),
        Err(SpyError::Stale)
    );
    act(&mut w, K::ClaimState, area("CCC"));
    assert!(w.diplomacy().has_claim("CCC", 2) && w.diplomacy().has_claim("CCC", 4));
    assert!(!w.diplomacy().has_claim("AAA", 2));
    let province = |id| S::Province {
        province: id,
        beneficiary: "AAA".into(),
    };
    act(&mut w, K::FabricateClaim, province(2));
    let next = w
        .quote_covert("AAA", "BBB", K::FabricateClaim, province(4), day(1))
        .unwrap();
    assert_eq!(next.quote().network_milli, 25_000);
    assert!(
        w.quote_covert("AAA", "BBB", K::FabricateClaim, province(2), day(1))
            .is_err()
    );
}

#[test]
fn claim_quote_ignores_inactive_branches_and_rolls_back_a_late_failure() {
    use crate::script::{DiplomaticActionScript, EffectStmt, TriggerExpr};
    let mut w = frontier();
    let key = NetworkKey::new("AAA", "BBB");
    let quote = |w: &World| {
        w.quote_covert(
            "AAA",
            "BBB",
            K::FabricateClaim,
            S::Province {
                province: 2,
                beneficiary: "AAA".into(),
            },
            day(1),
        )
    };
    let install = |w: &mut World, limit, effect| {
        let catalog = std::sync::Arc::make_mut(&mut w.script_catalog);
        catalog.government_rules.governments.insert(
            "sample".into(),
            crate::GovernmentDef {
                id: "sample".into(),
                ..Default::default()
            },
        );
        catalog.diplomatic_action_scripts.insert(
            "fabricate_claim".into(),
            DiplomaticActionScript {
                effect: vec![EffectStmt::If {
                    branches: vec![(limit, vec![effect])],
                    otherwise: vec![],
                }],
                ..Default::default()
            },
        );
    };
    let cost = EffectStmt::MonarchPowerCost(crate::MonarchPowerKind::Adm, i32::MAX);
    install(
        &mut w,
        TriggerExpr::HasGovernmentMechanic("unused".into()),
        cost.clone(),
    );
    assert!(w.claim_effect_inactive(
        "AAA",
        "BBB",
        day(1),
        &w.script_catalog.diplomatic_action_scripts["fabricate_claim"],
    ));
    let order = quote(&w).unwrap();
    install(
        &mut w,
        TriggerExpr::Always(false),
        EffectStmt::InvalidGovernmentEffect("bad".into()),
    );
    assert_eq!(quote(&w).unwrap(), order);
    let mut accepted = w.clone();
    accepted
        .execute_covert("AAA", &order, day(1), None)
        .unwrap();
    assert!(accepted.diplomacy().has_claim("AAA", 2));
    assert_eq!(accepted.spy_network(&key).balance_milli, 80_000);
    install(&mut w, TriggerExpr::Always(true), cost);
    assert_eq!(quote(&w), Err(SpyError::Script));
    assert_eq!(
        w.execute_covert("AAA", &order, day(1), None),
        Err(SpyError::Script)
    );
    assert_eq!(w.spy_network(&key).balance_milli, 100_000);
    assert!(!w.diplomacy().has_claim("AAA", 2));
    install(
        &mut w,
        TriggerExpr::Always(true),
        EffectStmt::SetCountryFlag("claimed".into()),
    );
    w.execute_covert("AAA", &order, day(1), None).unwrap();
    assert_eq!(w.spy_network(&key).balance_milli, 80_000);
    assert!(
        w.script_state
            .country_flags
            .get("AAA")
            .unwrap()
            .contains("claimed")
    );
}

#[test]
fn free_claims_still_work_without_network_balance_or_idle_diplomats() {
    let mut w = frontier();
    w.start_spy_mission("AAA", "BBB", Counterespionage, day(1))
        .unwrap();
    w.start_spy_mission("AAA", "CCC", BuildSpyNetwork, day(1))
        .unwrap();
    let selection = S::Province {
        province: 2,
        beneficiary: "AAA".into(),
    };
    assert_eq!(
        w.start_spy_mission("AAA", "BBB", BuildSpyNetwork, day(1)),
        Err(SpyError::NoDiplomat)
    );
    assert!(
        w.quote_covert("AAA", "BBB", K::FabricateClaim, selection.clone(), day(1))
            .is_ok()
    );
    w.spend_spy_network(&NetworkKey::new("AAA", "BBB"), 100_000)
        .unwrap();
    assert_eq!(
        w.quote_covert("AAA", "BBB", K::FabricateClaim, selection.clone(), day(1)),
        Err(SpyError::InsufficientBalance)
    );
    w.set_covert_privileges(
        "AAA",
        CovertPrivileges {
            action_cost_permille: -1000,
            ..Default::default()
        },
    )
    .unwrap();
    act(&mut w, K::FabricateClaim, selection);
    assert!(w.diplomacy().has_claim("AAA", 2));
}

#[test]
fn rebel_support_and_agitation_charge_the_host_and_end_without_permanent_bonuses() {
    let mut w = frontier();
    w.rebels.factions.insert(
        1,
        crate::RebelFaction {
            owner_country: "BBB".into(),
            kind: "locals".into(),
            provinces: [2].into(),
            ..Default::default()
        },
    );
    w.country_mut("AAA").unwrap().adm_tech = Some(2);
    let quote = |w: &World| w.quote_covert("AAA", "BBB", K::SupportRebels, S::Faction(1), day(1));
    assert!(quote(&w).is_err());
    w.country_mut("AAA").unwrap().adm_tech = Some(3);
    let gold = |w: &World| w.country("AAA").unwrap().finances.treasury();
    let before = gold(&w);
    let price = quote(&w).unwrap().quote().treasury;
    assert!(price > Money::ZERO);
    let id = act(&mut w, K::SupportRebels, S::Faction(1));
    assert_eq!(gold(&w), before - price);
    assert_eq!(w.rebel_support_bonus_bp(1, day(1)), 1000);
    assert!(quote(&w).is_err());
    act(&mut w, K::Cancel, S::Operation(id));
    assert_eq!(w.rebel_support_bonus_bp(1, day(1)), 0);
    assert_eq!(gold(&w), before - price);

    let mut w = frontier();
    let mut d = w.diplomacy().clone();
    d.add_subject("BBB", "CCC", crate::SubjectKind::Vassal);
    w = w.with_diplomacy(d);
    let base = w.liberty_desire("CCC").unwrap();
    let order = w
        .quote_covert("AAA", "CCC", K::AgitateForLiberty, S::None, day(1))
        .unwrap();
    let id = w.execute_covert("AAA", &order, day(1), None).unwrap();
    assert_eq!(
        w.spy_network(&NetworkKey::new("AAA", "BBB")).balance_milli,
        10_000
    );
    month_start(&mut w, 2);
    assert_eq!(w.liberty_desire("CCC"), Some(base + 1));
    let cancel = w
        .quote_covert("AAA", "CCC", K::Cancel, S::Operation(id), day(2))
        .unwrap();
    w.execute_covert("AAA", &cancel, day(2), None).unwrap();
    month_start(&mut w, 3);
    assert_eq!(w.liberty_desire("CCC"), Some(base));
}

#[test]
fn sabotage_changes_actual_recovery_and_ai_ignores_foreign_networks_and_humans() {
    let mut w = frontier();
    let ai = |w: &World| w.plan_covert_ai("AAA", day(1), Some(&["CCC"])).unwrap();
    let choice = ai(&w);
    w.adjust_spy_network(&NetworkKey::new("BBB", "AAA"), 100_000)
        .unwrap();
    assert_eq!(ai(&w), choice);
    let incoming = w
        .quote_covert("BBB", "AAA", K::SlanderMerchants, S::None, day(1))
        .unwrap();
    let trade = |w: &World| {
        w.country_modifier_breakdown("AAA", crate::ModifierKey::GlobalTradePower)
            .unwrap()
    };
    let before_trade = trade(&w);
    assert!(w.script_catalog().modifiers.is_empty());
    w.execute_covert("BBB", &incoming, day(1), None).unwrap();
    let after_trade = trade(&w);
    assert_eq!(
        after_trade.permille_total,
        before_trade.permille_total - 100
    );
    assert_eq!(after_trade.entries.len(), before_trade.entries.len() + 1);
    assert_eq!(ai(&w), choice);
    assert!(w.plan_covert_ai("AAA", day(1), Some(&["AAA"])).is_none());
    assert!(w.plan_covert_ai("AAA", day(1), None).is_none());
    let recovery = |w: &World| {
        w.country_modifier_breakdown("BBB", crate::ModifierKey::ManpowerRecoverySpeed)
            .unwrap()
            .permille_total
    };
    let before = recovery(&w);
    w = w.with_naval_rules(crate::NavalRules {
        ports: BTreeMap::from([(2, 9)]),
        sailors_per_development: 1000,
        recovery_months: 10,
        ..Default::default()
    });
    w.naval.sailors.insert("BBB".into(), 0);
    w.country_mut("BBB")
        .unwrap()
        .manpower
        .as_mut()
        .unwrap()
        .available = 0;
    let mut control = w.clone();
    let order = w
        .quote_covert("AAA", "BBB", K::SabotageRecruitment, S::None, day(1))
        .unwrap();
    assert_eq!(order.quote().network_milli, 80000);
    assert_eq!(order.quote().expires_on, day(1).checked_add_months(60));
    w.execute_covert("AAA", &order, day(1), None).unwrap();
    assert_eq!(
        w.spy_network(&NetworkKey::new("AAA", "BBB")).balance_milli,
        20000
    );
    for world in [&mut w, &mut control] {
        world.recover_monthly_manpower();
        world.recover_sailors();
    }
    assert!(
        w.country_manpower("BBB").unwrap().available
            < control.country_manpower("BBB").unwrap().available
    );
    assert_eq!(w.sailors("BBB").0, control.sailors("BBB").0 * 4 / 5);
    assert!(w.sailors("BBB").0 > 0);
    assert_eq!(recovery(&w), before - 200);
    assert_eq!(
        w.quote_covert("AAA", "BBB", K::SabotageRecruitment, S::None, day(1)),
        Err(SpyError::Duplicate)
    );
    let end = day(1).checked_add_months(60).unwrap();
    Simulation::new(end.previous_day().unwrap()).advance_days(&mut w, 1, None);
    assert_eq!(recovery(&w), before);
}

#[test]
fn scripted_payment_occurs_once_and_late_unknown_effect_rolls_everything_back() {
    let id = "fabricate_tributary_cb";
    let scalar = |key: &str, value: &str| CovertClause {
        key: key.into(),
        value: Some(value.into()),
        ..Default::default()
    };
    let block = |key: &str, children| CovertClause {
        key: key.into(),
        children,
        ..Default::default()
    };
    let mut script = CovertScript {
        visible: vec![scalar("has_country_flag", "mission_grant")],
        allowed: vec![block(
            "has_spy_network_in",
            vec![scalar("who", "FROM"), scalar("value", "80")],
        )],
        accept: vec![
            block(
                "add_spy_network_in",
                vec![scalar("who", "FROM"), scalar("value", "-80")],
            ),
            block(
                "add_casus_belli",
                vec![
                    scalar("target", "FROM"),
                    scalar("type", "cb_force_tributary_mission"),
                    scalar("months", "60"),
                ],
            ),
        ],
        ..Default::default()
    };
    let mut w = frontier().with_covert_scripts(BTreeMap::from([(id.into(), script.clone())]));
    let quote = |w: &World| w.quote_covert("AAA", "BBB", K::Scripted(id.into()), S::None, day(1));
    assert!(quote(&w).is_err());
    w = w.with_initial_country_flags(BTreeMap::from([(
        "AAA".into(),
        ["mission_grant".into()].into(),
    )]));
    w.set_covert_privileges(
        "AAA",
        CovertPrivileges {
            action_cost_permille: -200,
            ..Default::default()
        },
    )
    .unwrap();
    let order = quote(&w).unwrap();
    assert_eq!(order.quote().network_milli, 80_000);
    let key = NetworkKey::new("AAA", "BBB");
    script.accept.push(scalar("unrecognized", "yes"));
    let mut broken = w
        .clone()
        .with_covert_scripts(BTreeMap::from([(id.into(), script)]));
    let mut events = crate::EventSink::for_commit();
    assert_eq!(
        broken.execute_covert("AAA", &order, day(1), Some(&mut events)),
        Err(SpyError::Script)
    );
    assert!(events.drain().next().is_none());
    assert_eq!(broken.spy_network(&key).balance_milli, 100_000);
    assert!(broken.covert_casus_belli("AAA", "BBB", day(1)).is_empty());
    w.execute_covert("AAA", &order, day(1), None).unwrap();
    assert_eq!(w.spy_network(&key).balance_milli, 20_000);
    assert_eq!(
        w.covert_casus_belli("AAA", "BBB", day(1)),
        vec!["cb_force_tributary_mission"]
    );
    assert_eq!(
        w.execute_covert("AAA", &order, day(1), None),
        Err(SpyError::Stale)
    );
    assert!(
        w.covert_casus_belli("AAA", "BBB", day(1).checked_add_months(60).unwrap())
            .is_empty()
    );
}

#[test]
fn wartime_intelligence_tracks_participation_without_sharing_ordinary_sight() {
    let mut w = frontier().with_spy_rules(SpyRules {
        share_wartime_infiltration: true,
        ..Default::default()
    });
    let mut fog = MultiSeatFog::default();
    let view = SeatViewKind::Country("CCC".into());
    fog.add_seat(&mut w, view.clone());
    act(&mut w, K::InfiltrateAdministration, S::None);
    fog.sync(&mut w, &WorldChangeLog::default());
    assert!(!fog.seats()[&view].military_visible(4));
    let ordinary = fog.seats()[&view].states.clone();
    w = w.with_opening_wars(
        vec![crate::OpeningWarSpec {
            started_on: day(1),
            casus_belli: crate::CasusBelli::NoCb,
            attackers: vec![("AAA".into(), day(1)), ("CCC".into(), day(1))],
            defenders: vec![("BBB".into(), day(1))],
        }],
        vec![],
    );
    let added = fog.sync(&mut w, &WorldChangeLog::default());
    assert!(added[&view].discovered.is_empty());
    assert_eq!(
        fog.seats()[&view].military_changes,
        vec![(2, true), (4, true)]
    );
    assert_eq!(fog.seats()[&view].states, ordinary);
    w.force_white_peace("AAA", "BBB", day(1)).unwrap();
    fog.sync(&mut w, &WorldChangeLog::default());
    assert_eq!(
        fog.seats()[&view].military_changes,
        vec![(2, false), (4, false)]
    );
    assert_eq!(fog.seats()[&view].states, ordinary);
}

fn trade_conflict_world() -> World {
    let graph = crate::TradeGraph::new(BTreeMap::from([(
        "market".into(),
        crate::TradeNode {
            members: [1, 2].into(),
            outgoing: Default::default(),
        },
    )]))
    .unwrap();
    frontier().with_trade_graph(graph)
}

#[test]
fn covert_ai_prices_trade_conflicts_after_discounts_and_rechecks_same_day_changes() {
    let mut w = trade_conflict_world();
    w.country_mut("AAA")
        .unwrap()
        .merchants
        .insert("market".into(), crate::MerchantAssignment::Collect);
    let rules = SpyRules {
        trade_conflict_cost_milli: 10_001,
        ..w.espionage.rules
    };
    w = w.with_spy_rules(rules);
    let key = NetworkKey::new("AAA", "BBB");
    w.spend_spy_network(&key, 95_000).unwrap();
    let plan = |w: &World| w.plan_covert_ai("AAA", day(1), Some(&["BBB"]));
    let quote = |w: &World| {
        w.quote_covert(
            "AAA",
            "BBB",
            K::JustifyTradeConflict,
            S::Node("market".into()),
            day(1),
        )
    };
    let discount = |w: &mut World, rate| {
        w.set_covert_privileges(
            "AAA",
            CovertPrivileges {
                action_cost_permille: rate,
                ..Default::default()
            },
        )
        .unwrap();
    };
    assert_eq!(quote(&w), Err(SpyError::InsufficientBalance));
    let blocked = w.clone().with_spy_rules(SpyRules {
        trade_actor_permille: 1000,
        ..rules
    });
    assert_eq!(quote(&blocked), Err(SpyError::Unavailable));
    discount(&mut w, -500);
    let old = plan(&w).unwrap();
    assert_eq!(old, quote(&w).unwrap());
    assert_eq!(old.quote().network_milli, 5000);
    discount(&mut w, 0);
    assert!(plan(&w).is_none());
    assert_eq!(
        w.execute_covert("AAA", &old, day(1), None),
        Err(SpyError::Stale)
    );
    assert_eq!(w.spy_network(&key).balance_milli, 5000);
    discount(&mut w, -500);
    let order = plan(&w).unwrap();
    w.execute_covert("AAA", &order, day(1), None).unwrap();
    assert_eq!(w.spy_network(&key).balance_milli, 0);
    assert_eq!(
        w.covert_war_goals("AAA", "BBB", day(1)),
        [crate::espionage::CovertWarGoal::BlockadePorts]
    );
}

#[test]
fn trade_conflict_requires_a_merchant_and_excludes_conquest_terms() {
    let mut w = trade_conflict_world();
    let node = || S::Node("market".into());
    assert!(
        w.quote_covert("AAA", "BBB", K::JustifyTradeConflict, node(), day(1))
            .is_err()
    );
    w.country_mut("AAA")
        .unwrap()
        .merchants
        .insert("market".into(), crate::MerchantAssignment::Collect);
    act(&mut w, K::JustifyTradeConflict, node());
    let goals = w.covert_war_goals("AAA", "BBB", day(1));
    assert_eq!(goals, [crate::espionage::CovertWarGoal::BlockadePorts]);
    assert!(goals[0].allows_attacker_terms(&["po_gold", "po_trade_power"]));
    assert!(!goals[0].allows_attacker_terms(&["po_demand_provinces"]));
    assert!(
        w.covert_war_goals("AAA", "BBB", day(1).checked_add_months(24).unwrap())
            .is_empty()
    );
    assert_eq!(
        w.spy_network(&NetworkKey::new("AAA", "BBB")).balance_milli,
        90_000
    );
}

#[test]
fn release_20_covert_commands_save_and_revoke_only_the_authorized_overlay() {
    use crate::{
        SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame,
        debug::protocol::{SessionEvents, SessionRead},
        sync::{SeatFrame, SeatSyncTarget as Target},
    };
    use serde_json::json;
    let opening = frontier();
    let mut w = opening.clone();
    let date = day(1);
    let simulation = Simulation::new(date);
    let query = json!({"target":"BBB"});
    let args = query.as_object().unwrap();
    let player = Some("AAA");
    let session = SessionRead {
        world: &w,
        simulation: &simulation,
        player,
        events: None,
        status: json!({}),
        country_name: &str::to_owned,
        province_name: &|p| p.to_string(),
    };
    let overview = session.query("espionage_overview", args).unwrap();
    assert_eq!(overview["summary"]["balance_milli"], 100000);
    assert!(!overview.to_string().contains("streams"));
    assert!(
        session
            .query(
                "espionage_overview",
                json!({"target":"BBB","actor":"CCC"}).as_object().unwrap()
            )
            .is_err()
    );
    let legal = session.legal("espionage_overview", args).unwrap();
    let row = legal["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["args"]["expected"]["kind"] == "InfiltrateAdministration")
        .unwrap();
    let order = row["args"].as_object().unwrap();
    let mut events = SessionEvents::default();
    let mut fake = order.clone();
    fake.insert("country".into(), json!("BBB"));
    assert!(
        events
            .execute(&mut w, &simulation, player, "covert_order", &fake)
            .is_err()
    );
    events
        .execute(&mut w, &simulation, player, "covert_order", order)
        .unwrap();
    assert!(
        events
            .execute(&mut w, &simulation, player, "covert_order", order)
            .is_err()
    );
    let id = w.capture_espionage().operations[0].id;
    w.start_spy_mission("AAA", "BBB", Counterespionage, date)
        .unwrap();
    let save = SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        rules_selection: Default::default(),
        module_id: "eu4".into(),
        content_root: "mini".into(),
        opening_date: date,
        debug_tainted: false,
        game: SavedGame::capture(&w, &simulation, "AAA"),
    };
    let bytes = SaveCodec::encode_json(&save).unwrap();
    let restored = SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(&opening)
        .unwrap()
        .world;
    assert_eq!(
        json!(w.capture_espionage()),
        json!(restored.capture_espionage())
    );
    let mut bad = json!(save);
    bad["game"]["espionage"]["streams"]["loss"]
        .as_object_mut()
        .unwrap()
        .remove("count");
    assert!(SaveCodec::decode_json(&serde_json::to_vec(&bad).unwrap()).is_err());
    let frame = || SeatFrame {
        date,
        humans: &["AAA"],
        events: &[],
    };
    let vis = w.visibility_for(player);
    let (base, mut cursor) = w.extract_seat_baseline(Target::Country("AAA".into()), &vis, frame());
    let mut shadow = opening.clone();
    shadow
        .apply_authoritative_baseline(&opening, &base)
        .unwrap();
    assert_eq!(shadow.projected_military_intel().get(&4), Some(&0));
    assert!(!shadow.projected_military_intel().contains_key(&5));
    assert!(shadow.projected_covert_effects().contains_key(&id));
    assert_eq!(shadow.player_visibility()[4], 1);
    let observer = Target::Observer {
        focus: Some("AAA".into()),
    };
    let (focus, _) = w.extract_seat_baseline(observer.clone(), &vis, frame());
    let mut public = focus.initial.extensions().unwrap().clone();
    assert!(!public.identity_generations.is_empty());
    public.identity_generations.clear();
    assert_eq!(public, Default::default());
    assert!(matches!(
        w.execute_query(
            &observer,
            &vis,
            crate::LedgerPolicy::Limited,
            date,
            &crate::QueryRequest::Commerce(crate::query::CommerceQuery::EspionageOverview {
                target: "BBB".into()
            })
        ),
        crate::QueryResponse::Error(_)
    ));
    act(&mut w, K::Cancel, S::Operation(id));
    let delta = w.extract_seat_delta(&mut cursor, frame(), &w.change_log().clone(), None);
    assert_eq!(delta.extensions().unwrap().military_intel[&4], None);
    shadow.apply_authoritative_patch(&opening, &delta).unwrap();
    assert!(shadow.projected_military_intel().is_empty());
    shadow
        .apply_authoritative_baseline(&opening, &base)
        .unwrap();
    shadow
        .apply_authoritative_baseline(&opening, &focus)
        .unwrap();
    assert!(shadow.projected_military_intel().is_empty());
    assert!(shadow.projected_covert_effects().is_empty());
}

#[test]
fn economic_policy_prices_claims_for_the_actor_and_checks_the_beneficiary() {
    use crate::{ModifierKey::*, policy::economic_tests::*};
    use augustus_engine::modifier::ModifierValue::*;
    let mut w = with_policy(
        frontier_with_roads(&[(2, 5)])
            .with_visibility_map([], [("AAA".into(), vec![1, 2, 3, 4, 5])].into()),
        &[
            (FabricateClaimsCost, Permille(-250)),
            (CanChainClaim, Flat(Money::ONE)),
            (RebelSupportEfficiency, Permille(500)),
        ],
    );
    let key = NetworkKey::new("AAA", "BBB");
    let mut dip = w.diplomacy().clone();
    dip.add_subject("AAA", "CCC", crate::SubjectKind::Vassal);
    w = w.with_diplomacy(dip);
    let claim = S::Province {
        province: 2,
        beneficiary: "CCC".into(),
    };
    let old = w
        .quote_covert("AAA", "BBB", K::FabricateClaim, claim.clone(), day(1))
        .unwrap();
    assert_eq!(old.quote().network_milli, 20000);
    set(&mut w, day(1), true);
    assert_eq!(
        w.execute_covert("AAA", &old, day(1), None),
        Err(SpyError::Stale)
    );
    act(&mut w, K::FabricateClaim, claim);
    assert_eq!(w.spy_network(&key).balance_milli, 85000);
    assert!(w.diplomacy().has_claim("CCC", 2));
    assert!(!w.diplomacy().has_claim("AAA", 2));
    let chain = |tag: &str| S::Province {
        province: 5,
        beneficiary: tag.into(),
    };
    assert!(
        w.quote_covert("AAA", "BBB", K::FabricateClaim, chain("CCC"), day(1))
            .is_err()
    );
    act(
        &mut w,
        K::FabricateClaim,
        S::Province {
            province: 2,
            beneficiary: "AAA".into(),
        },
    );
    let mut without = w.clone();
    set(&mut without, day(1), false);
    assert!(
        without
            .quote_covert("AAA", "BBB", K::FabricateClaim, chain("AAA"), day(1))
            .is_err()
    );
    act(&mut w, K::FabricateClaim, chain("AAA"));
    assert!(w.diplomacy().has_claim("AAA", 5));
    w.rebels.factions.insert(
        1,
        crate::RebelFaction {
            owner_country: "BBB".into(),
            kind: "locals".into(),
            provinces: [2].into(),
            ..Default::default()
        },
    );
    act(&mut w, K::SupportRebels, S::Faction(1));
    assert_eq!(w.rebel_support_bonus_bp(1, day(1)), 1500);
    set(&mut w, day(1), false);
    assert!(w.diplomacy().has_claim("CCC", 2));
}

#[test]
fn covert_modifier_quotes_bind_host_payment_duration_and_recipient() {
    use crate::ModifierKey::*;
    for (kind, price, key, delta) in [
        (K::SowDiscontent, 60000, GlobalUnrest, Money::from(2)),
        (
            K::SabotageReputation,
            45000,
            DiplomaticReputation,
            Money::from(-3),
        ),
    ] {
        let mut w = frontier();
        let mut ties = w.diplomacy().clone();
        ties.add_subject("BBB", "CCC", crate::SubjectKind::Vassal);
        w = w.with_diplomacy(ties);
        let host = NetworkKey::new("AAA", "BBB");
        let quote = |w: &World| w.quote_covert("AAA", "CCC", kind.clone(), S::None, day(1));
        let old = quote(&w).unwrap();
        w.set_covert_privileges(
            "AAA",
            crate::espionage::CovertPrivileges {
                action_cost_permille: -250,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            w.execute_covert("AAA", &old, day(1), None),
            Err(SpyError::Stale)
        );
        let order = quote(&w).unwrap();
        let end = day(1).checked_add_days(1825).unwrap();
        assert_eq!(order.quote().network_milli, price);
        assert_eq!(order.quote().expires_on, Some(end));
        assert!(w.execute_covert("CCC", &order, day(1), None).is_err());
        assert_eq!(w.spy_network(&host).balance_milli, 100000);
        let before = w.country_flat("CCC", key);
        let host_before = w.country_flat("BBB", key);
        w.execute_covert("AAA", &order, day(1), None).unwrap();
        assert_eq!(w.spy_network(&host).balance_milli, 100000 - price);
        assert_eq!(w.country_flat("CCC", key), before + delta);
        assert_eq!(w.country_flat("BBB", key), host_before);
        assert_eq!(quote(&w), Err(SpyError::Duplicate));
        if kind == K::SowDiscontent {
            w.country_mut("CCC").unwrap().legitimacy_milli = 50000;
            w.settle_monthly_politics();
            assert_eq!(w.country("CCC").unwrap().legitimacy_milli, 49917);
        }
        let snapshot = w.capture_espionage();
        w.restore_espionage(snapshot.clone(), day(2)).unwrap();
        let mut bad = snapshot.clone();
        bad.operations[0].started_on = day(2);
        assert_eq!(
            w.restore_espionage(bad, day(2)),
            Err(SpyError::InvalidState)
        );
        let mut bad = snapshot;
        let mut duplicate = bad.operations[0].clone();
        bad.serial += 1;
        duplicate.id = bad.serial;
        bad.operations.push(duplicate);
        assert_eq!(
            w.restore_espionage(bad, day(2)),
            Err(SpyError::InvalidState)
        );
        w.expire_script_modifiers(end.previous_day().unwrap(), None);
        assert_eq!(w.country_flat("CCC", key), before + delta);
        w.expire_script_modifiers(end, None);
        w.settle_covert_operations(end, false);
        assert_eq!(w.country_flat("CCC", key), before);
        assert!(w.capture_espionage().operations.is_empty());
    }
}

#[test]
fn missing_covert_declaration_cannot_spend_a_network() {
    let w = frontier().with_covert_modifiers(BTreeMap::new());
    assert_eq!(
        w.quote_covert("AAA", "BBB", K::SowDiscontent, S::None, day(1)),
        Err(SpyError::Unavailable)
    );
}

#[test]
fn reputation_sabotage_changes_the_overlords_monthly_annexation_payment() {
    let mut w = frontier();
    w.diplomacy
        .add_subject("BBB", "CCC", crate::SubjectKind::Vassal);
    w.diplomacy.add_opinion_modifier(
        "CCC",
        "BBB",
        crate::diplomacy::OpinionModifier {
            kind: crate::diplomacy::OpinionModifierKind::ImprovedRelations,
            value_milli: 200000,
            yearly_decay_milli: 0,
            max_abs_milli: 200000,
        },
    );
    w.country_mut("BBB").unwrap().monarch_power.dip = 60;
    w.execute(
        Command::StartAnnexation {
            actor: "BBB".into(),
            target: "CCC".into(),
        },
        day(1),
    )
    .unwrap();
    let mut control = w.clone();
    act(&mut w, K::SabotageReputation, S::None);
    let settle = |world: &mut World| {
        world.settle_monthly_annexations(day(2), None);
        (
            world.country("BBB").unwrap().monarch_power.dip,
            world.diplomacy().annexations()["CCC"].progress_dip_milli,
        )
    };
    assert_eq!(settle(&mut control), (58, 2000));
    assert_eq!(settle(&mut w), (60, 0));
}

#[test]
fn discontent_debits_only_the_active_government_asset() {
    use crate::{GovernmentDef, GovernmentPublic, ModifierKey::*};
    for (kind, key, closing) in [
        ("republic", YearlyRepublicanTradition, 99800),
        ("theocracy", YearlyDevotion, 99000),
        ("tribal", YearlyHordeUnity, 99000),
        ("court", YearlyMeritocracy, 99500),
    ] {
        let mut w = frontier();
        let mut catalog = crate::script::ScriptCatalog::default();
        catalog.celestial_rules.enabled = true;
        catalog.government_rules.governments.insert(
            kind.into(),
            GovernmentDef {
                id: kind.into(),
                basic_reform: Some("office".into()),
                ..Default::default()
            },
        );
        catalog.government_rules.reforms.insert("office".into(),serde_json::from_value(serde_json::json!({
            "id":"office","flags":{"has_meritocracy":kind=="court"},"custom_attributes":[["is_horde",kind=="tribal"]]
        })).unwrap());
        w.country_mut("BBB").unwrap().government = Some(GovernmentPublic {
            kind: kind.into(),
            base_rank: 1,
            slots: vec![],
            legacy: None,
        });
        w = w
            .with_script_catalog(catalog)
            .with_celestial_opening(day(1));
        let unrest = w.province_unrest(2, day(1)).unwrap();
        let legitimacy = w.country("BBB").unwrap().legitimacy_milli;
        act(&mut w, K::SowDiscontent, S::None);
        assert_eq!(w.province_unrest(2, day(1)), Some(unrest + Money::from(2)));
        for n in 1..=12 {
            w.settle_monthly_politics();
            w.settle_monthly_celestial(day(1).checked_add_months(n).unwrap());
        }
        if key == YearlyMeritocracy {
            assert_eq!(w.meritocracy("BBB"), Some(Money::new(closing, 3)));
        } else {
            assert_eq!(
                w.active_government_balance("BBB"),
                Some((key, closing as u32))
            );
        }
        assert_eq!(w.country("BBB").unwrap().legitimacy_milli, legitimacy);
    }
}

fn espionage_decisions() -> World {
    use crate::script::{DecisionDef, EffectStmt as E, ScopeRef, ScriptCatalog, TriggerExpr};
    let mut catalog = ScriptCatalog::default();
    let cede = |tag: &str| {
        E::Scope(
            ScopeRef::ProvinceId(2),
            vec![E::CedeProvince(ScopeRef::CountryTag(tag.into()))],
        )
    };
    let form = E::ChangeTag("BBB".into());
    for (id, effect) in [
        ("lose", vec![cede("AAA")]),
        ("revive", vec![cede("BBB")]),
        ("round_trip", vec![cede("AAA"), cede("BBB")]),
        ("form", vec![cede("AAA"), form.clone()]),
        (
            "fail",
            vec![
                cede("AAA"),
                form,
                E::InvalidGovernmentEffect("broken".into()),
            ],
        ),
    ] {
        catalog.decisions.insert(
            id.into(),
            DecisionDef {
                id: id.into(),
                title_key: String::new(),
                desc_key: String::new(),
                major: false,
                potential: TriggerExpr::Always(true),
                allow: TriggerExpr::Always(true),
                effect,
                ai_will_do: Default::default(),
            },
        );
    }
    world().with_script_catalog(catalog)
}

fn decide(id: &str) -> Command {
    Command::EnactDecision {
        country: "CCC".into(),
        decision_id: id.into(),
    }
}

#[test]
fn landless_spies_only_retire_at_a_successful_command_boundary() {
    let opening = espionage_decisions();
    let mut w = opening.clone();
    let date = day(1).checked_add_days(2).unwrap();
    let ab = NetworkKey::new("AAA", "BBB");
    w.adjust_spy_network(&ab, 12345).unwrap();
    w.set_covert_privileges(
        "BBB",
        CovertPrivileges {
            claim_states: true,
            ..Default::default()
        },
    )
    .unwrap();
    let slot = w
        .start_spy_mission("AAA", "BBB", BuildSpyNetwork, day(1))
        .unwrap();
    let before = w.clone();
    let mut same = w.clone();
    same.execute(decide("round_trip"), date).unwrap();
    assert!(same.is_playable_country("BBB"));
    assert_eq!(same.spy_network(&ab), before.spy_network(&ab));
    assert_eq!(same.spy_slot("AAA", "BBB", BuildSpyNetwork), Some(slot));
    assert_eq!(same.covert_revision("AAA"), before.covert_revision("AAA"));
    assert!(same.capture_espionage().privileges["BBB"].claim_states);

    w.execute(decide("lose"), date).unwrap();
    assert!(!w.is_playable_country("BBB"));
    let sim = Simulation::new(date);
    let mut resumed = crate::SavedGame::capture(&w, &sim, "AAA")
        .restore(&opening)
        .unwrap()
        .world;
    for state in [&mut w, &mut resumed] {
        state.execute(decide("revive"), date).unwrap();
        assert!(state.is_playable_country("BBB"));
        assert_ne!(
            state.country_instance("BBB"),
            before.country_instance("BBB")
        );
        assert!(state.capture_espionage().networks.is_empty());
        assert!(!state.capture_espionage().privileges.contains_key("BBB"));
        assert_eq!(state.spy_slot("AAA", "BBB", BuildSpyNetwork), None);
        assert_eq!(
            state.covert_revision("AAA"),
            before.covert_revision("AAA") + 2
        );
        assert_eq!(
            state.diplomacy.diplomat_pool("AAA").tasks()[slot],
            DiplomatTask::Returning {
                arrives_on: date.checked_add_days(crate::DIPLOMAT_RETURN_DAYS).unwrap(),
            }
        );
    }
    assert_eq!(before.spy_network(&ab).balance_milli, 12345);
}

#[test]
fn landless_spies_follow_the_surviving_identity_and_roll_back_with_effects() {
    let mut w = espionage_decisions();
    let date = day(1);
    for (actor, target, value) in [
        ("AAA", "BBB", 1000),
        ("BBB", "AAA", 2000),
        ("AAA", "CCC", 3000),
        ("CCC", "AAA", 4000),
    ] {
        w.adjust_spy_network(&NetworkKey::new(actor, target), value)
            .unwrap();
        w.start_spy_mission(actor, target, BuildSpyNetwork, date)
            .unwrap();
    }
    w.set_covert_privileges("BBB", CovertPrivileges::default())
        .unwrap();
    w.set_covert_privileges(
        "CCC",
        CovertPrivileges {
            claim_states: true,
            ..Default::default()
        },
    )
    .unwrap();
    let before = serde_json::to_value(w.capture_espionage()).unwrap();
    assert!(w.execute(decide("fail"), date).is_err());
    assert_eq!(serde_json::to_value(w.capture_espionage()).unwrap(), before);
    assert!(w.is_playable_country("BBB"));
    assert!(w.identity_events().is_empty());
    w.execute(decide("form"), date).unwrap();
    assert!(w.was_tag("BBB", "CCC"));
    assert!(w.capture_espionage().privileges["BBB"].claim_states);
    assert_eq!(w.capture_espionage().networks.len(), 2);
    assert_eq!(w.capture_espionage().assignments.len(), 2);
    for (actor, target, value) in [("AAA", "BBB", 3000), ("BBB", "AAA", 4000)] {
        assert_eq!(
            w.spy_network(&NetworkKey::new(actor, target)).balance_milli,
            value
        );
        assert!(w.spy_slot(actor, target, BuildSpyNetwork).is_some());
    }
}

#[test]
fn landless_spies_leave_returning_and_reassigned_diplomats_alone() {
    let mut w = espionage_decisions();
    let mut slots = Vec::new();
    for actor in ["AAA", "CCC"] {
        let slot = w
            .start_spy_mission(actor, "BBB", BuildSpyNetwork, day(1))
            .unwrap();
        let arrival = w
            .recall_spy_mission(actor, "BBB", BuildSpyNetwork, day(1))
            .unwrap();
        slots.push((slot, arrival));
    }
    let mut early = w.clone();
    early
        .execute(decide("lose"), day(1).checked_add_days(1).unwrap())
        .unwrap();
    assert_eq!(
        early.diplomacy.diplomat_pool("AAA").tasks()[slots[0].0],
        DiplomatTask::Returning {
            arrives_on: slots[0].1
        }
    );
    let date = slots[1].1;
    let reused = w
        .start_spy_mission("CCC", "AAA", Counterespionage, date)
        .unwrap();
    assert_eq!(reused, slots[1].0);
    w.execute(decide("lose"), date).unwrap();
    assert_eq!(w.spy_slot("CCC", "AAA", Counterespionage), Some(reused));
    assert!(w.capture_espionage().networks.is_empty());
}

#[test]
fn landless_spies_do_not_recreate_an_absorbed_diplomat_pool() {
    let mut w = world();
    w.start_spy_mission("AAA", "BBB", BuildSpyNetwork, day(1))
        .unwrap();
    let slot = w
        .start_spy_mission("BBB", "AAA", Counterespionage, day(1))
        .unwrap();
    w.absorb_country_provinces("CCC", "AAA", crate::AbsorptionCause::Inheritance, day(1))
        .unwrap();
    assert!(!w.diplomacy.diplomats.contains_key("AAA"));
    assert!(matches!(
        w.diplomacy.diplomat_pool("BBB").tasks()[slot],
        DiplomatTask::Returning { .. }
    ));
    assert!(w.capture_espionage().networks.is_empty());
}

#[test]
fn landless_spies_restore_with_covert_rights_or_an_active_operation() {
    for privileges in [false, true] {
        let mut w = frontier();
        if privileges {
            w.set_covert_privileges(
                "AAA",
                CovertPrivileges {
                    claim_states: true,
                    ..Default::default()
                },
            )
            .unwrap();
        } else {
            act(&mut w, K::InfiltrateAdministration, S::None);
        }
        w.set_covert_privileges(
            "DDD",
            CovertPrivileges {
                claim_states: true,
                ..Default::default()
            },
        )
        .unwrap();
        let mut invalid = w.capture_espionage();
        invalid.networks.clear();
        w.restore_espionage(invalid.clone(), day(1)).unwrap();
        w.absorb_country_provinces("CCC", "AAA", crate::AbsorptionCause::Inheritance, day(1))
            .unwrap();
        let snapshot = w.capture_espionage();
        assert!(snapshot.privileges["DDD"].claim_states);
        assert_eq!(
            w.restore_espionage(invalid, day(1)),
            Err(SpyError::InvalidState)
        );
        assert!(snapshot.networks.is_empty());
        assert!(snapshot.assignments.is_empty());
        assert_eq!(
            w.restore_espionage(snapshot, day(1)),
            Ok(()),
            "privileges={privileges}"
        );
    }
}

#[test]
fn landless_spies_cannot_leave_agitation_on_an_unrelated_subject() {
    let mut w = frontier();
    let mut diplomacy = w.diplomacy().clone();
    diplomacy.add_subject("BBB", "CCC", crate::SubjectKind::Vassal);
    w = w.with_diplomacy(diplomacy);
    let order = w
        .quote_covert("AAA", "CCC", K::AgitateForLiberty, S::None, day(1))
        .unwrap();
    w.execute_covert("AAA", &order, day(1), None).unwrap();
    month_start(&mut w, 2);
    let raised = w.diplomacy.subject("CCC").unwrap().liberty_delta;
    let date = day(2).checked_add_days(1).unwrap();
    w.restore_espionage(w.capture_espionage(), date).unwrap();
    w.absorb_country_provinces("DDD", "AAA", crate::AbsorptionCause::Inheritance, date)
        .unwrap();
    w.restore_espionage(w.capture_espionage(), date).unwrap();
    assert_eq!(
        w.diplomacy.subject("CCC").unwrap().liberty_delta,
        raised - 1
    );
}

#[test]
fn landless_spies_preserve_other_claim_sources() {
    use crate::espionage::CovertEffect;
    let mut w = frontier();
    let mut d = w.diplomacy().clone();
    d.add_subject("AAA", "CCC", crate::SubjectKind::Vassal);
    w = w.with_diplomacy(d);
    w.set_covert_privileges(
        "AAA",
        CovertPrivileges {
            claim_states: true,
            ..Default::default()
        },
    )
    .unwrap();
    act(
        &mut w,
        K::ClaimState,
        S::Area {
            area: "plain".into(),
            beneficiary: "CCC".into(),
        },
    );
    let mut lost_beneficiary = w.clone();
    lost_beneficiary
        .absorb_country_provinces("DDD", "CCC", crate::AbsorptionCause::Inheritance, day(1))
        .unwrap();
    assert!(lost_beneficiary.capture_espionage().operations.is_empty());
    assert!(lost_beneficiary.capture_espionage().privileges["AAA"].claim_states);
    lost_beneficiary
        .restore_espionage(lost_beneficiary.capture_espionage(), day(1))
        .unwrap();
    let mut expired = w.clone();
    expired
        .absorb_country_provinces("DDD", "AAA", crate::AbsorptionCause::Inheritance, day(1))
        .unwrap();
    assert!(!expired.diplomacy.has_claim("CCC", 2));
    let mut saved = w.capture_espionage();
    let mut overlap = saved.operations[0].clone();
    let CovertEffect::Claims { provinces, .. } = &mut overlap.effect else {
        unreachable!()
    };
    assert!(provinces.contains(&2) && provinces.contains(&4));
    provinces.retain(|&p| p == 2);
    saved.serial += 1;
    overlap.id = saved.serial;
    overlap.actor = "DDD".into();
    saved.operations.push(overlap);
    w.restore_espionage(saved, day(1)).unwrap();
    w.diplomacy
        .permanent_claims
        .entry("CCC".into())
        .or_default()
        .insert(4);
    w.absorb_country_provinces("DDD", "AAA", crate::AbsorptionCause::Inheritance, day(1))
        .unwrap();
    assert!(w.diplomacy.has_claim("CCC", 2));
    assert!(w.diplomacy.has_claim("CCC", 4));
    assert_eq!(w.capture_espionage().operations.len(), 1);
    w.restore_espionage(w.capture_espionage(), day(1)).unwrap();
}

#[test]
fn landless_spies_remove_only_the_recorded_agitation_after_script_changes() {
    use crate::script::{EffectStmt, ScopeContext};
    let mut w = frontier();
    let mut d = w.diplomacy().clone();
    d.add_subject("BBB", "CCC", crate::SubjectKind::Vassal);
    w = w.with_diplomacy(d);
    let order = w
        .quote_covert("AAA", "CCC", K::AgitateForLiberty, S::None, day(1))
        .unwrap();
    w.execute_covert("AAA", &order, day(1), None).unwrap();
    // An accepted snapshot can have overlapping sources even though a second order is refused.
    let mut saved = w.capture_espionage();
    let mut second = saved.operations[0].clone();
    saved.serial += 1;
    second.id = saved.serial;
    second.actor = "DDD".into();
    saved.operations.push(second);
    w.restore_espionage(saved, day(1)).unwrap();
    month_start(&mut w, 2);
    assert_eq!(w.diplomacy.subject("CCC").unwrap().liberty_delta, 2);
    let date = day(2).checked_add_days(1).unwrap();
    for (add, expected) in [(7, 8), (100, 99), (-110, -100)] {
        let mut branch = w.clone();
        branch
            .script_change(
                &ScopeContext::country("CCC"),
                &EffectStmt::AddLibertyDesire(add),
                date,
                None,
            )
            .unwrap();
        branch
            .absorb_country_provinces("DDD", "AAA", crate::AbsorptionCause::Inheritance, date)
            .unwrap();
        assert_eq!(
            branch.diplomacy.subject("CCC").unwrap().liberty_delta,
            expected
        );
        let state = branch.capture_espionage();
        assert_eq!(state.operations.len(), 1);
        assert_eq!(state.operations[0].actor, "DDD");
        branch.restore_espionage(state, date).unwrap();
        branch.reconcile_spy_targets(date);
        let restored = crate::SavedGame::capture(&branch, &Simulation::new(date), "DDD")
            .restore(&w)
            .unwrap();
        assert_eq!(
            restored
                .world
                .diplomacy
                .subject("CCC")
                .unwrap()
                .liberty_delta,
            expected
        );
    }
}

#[test]
fn agitation_respects_script_bounds_on_growth_and_cancellation() {
    use crate::script::{EffectStmt, ScopeContext};
    let w = frontier();
    let mut d = w.diplomacy().clone();
    d.add_subject("BBB", "CCC", crate::SubjectKind::Vassal);
    let opening = w.with_diplomacy(d);
    let mut w = opening.clone();
    let order = w
        .quote_covert("AAA", "CCC", K::AgitateForLiberty, S::None, day(1))
        .unwrap();
    let id = w.execute_covert("AAA", &order, day(1), None).unwrap();
    month_start(&mut w, 2);
    for (cancel, delta, expected) in [
        (false, 100, 100),
        (true, -110, -100),
        (false, 7, 9),
        (true, 7, 7),
    ] {
        let mut branch = w.clone();
        if cancel {
            let order = branch
                .quote_covert("AAA", "CCC", K::Cancel, S::Operation(id), day(2))
                .unwrap();
            branch.execute_covert("AAA", &order, day(2), None).unwrap();
        }
        branch
            .script_change(
                &ScopeContext::country("CCC"),
                &EffectStmt::AddLibertyDesire(delta),
                day(2),
                None,
            )
            .unwrap();
        month_start(&mut branch, 3);
        let restored = crate::SavedGame::capture(&branch, &Simulation::new(day(3)), "AAA")
            .restore(&opening)
            .unwrap();
        assert_eq!(
            restored
                .world
                .diplomacy
                .subject("CCC")
                .unwrap()
                .liberty_delta,
            expected
        );
        assert_eq!(
            restored.world.capture_espionage().operations.is_empty(),
            cancel
        );
    }
}

#[path = "espionage_relations.rs"]
mod relations;
