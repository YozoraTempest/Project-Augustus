// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    Country, Development, LandConnection, OpeningWarSpec, Province, ProvinceKind,
    leaders::{LeaderCondition, LeaderTrait, PersonalityWeight},
    script::ScriptCatalog,
    world::trade::test_fixtures::military_rules,
};

fn opening(date: GameDate) -> World {
    opening_with_size(date, 1)
}

fn armies_on_map(regiments: u32) -> World {
    armies_for(regiments, [(1, "AAA"), (2, "BBB"), (3, "CCC")])
}

fn armies_for<const N: usize>(regiments: u32, tags: [(u32, &str); N]) -> World {
    let countries = tags.map(|(id, tag)| {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country
    });
    let provinces = tags.map(|(id, tag)| {
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.into());
        p.controller = p.owner.clone();
        p.cores.insert(tag.into());
        p.development = Development {
            tax: Some(1),
            production: Some(1),
            manpower: Some(1),
        };
        (id, p)
    });
    let connections = [1, 3].map(|to| LandConnection {
        from: 2,
        to,
        distance: 22,
    });
    let mut rules = military_rules();
    rules.starting_army_size = Money::ONE;
    rules.base_land_forcelimit = Money::from(regiments);
    let mut w = World::new(
        countries,
        provinces.into(),
        tags.map(|(id, _)| id),
        [],
        rules,
        connections,
    )
    .unwrap();
    w.spawn_starting_armies();
    w
}

fn opening_with_size(date: GameDate, regiments: u32) -> World {
    let w = armies_on_map(regiments);
    let wars = ["AAA", "CCC"].map(|attacker| OpeningWarSpec {
        started_on: date,
        casus_belli: Default::default(),
        attackers: vec![(attacker.into(), date)],
        defenders: vec![("BBB".into(), date)],
    });
    w.with_opening_wars(wars.into(), vec![])
}

#[test]
fn later_planning_keeps_the_original_speed_but_orders_use_the_new_general() {
    let date = GameDate::new(1500, 1, 1).unwrap();
    let mut catalog = ScriptCatalog::default();
    catalog.leader_traits.entries.insert(
        "swift".into(),
        LeaderTrait {
            chance: PersonalityWeight {
                allow: LeaderCondition::default(),
                base: 1000,
                modifiers: Vec::new(),
            },
            effects: [("movement_speed".into(), 100)].into(),
        },
    );
    let mut w = opening(date).with_script_catalog(catalog);
    let tags = ["AAA", "BBB", "CCC"].map(str::to_owned);
    let index = WarArmyIndex::from_world(&w, BTreeMap::new());
    let eager = w.prepare_war_travel(tags.iter().map(String::as_str), &index);
    let mut batch = WarTravel::default();
    let none = BTreeSet::new();
    batch.take(&w, &tags, &none, &index, 1);
    assert!(batch.ready.is_empty());

    w.create_general("BBB", 0);
    w.military.generals.get_mut(&1).unwrap().personality = Some("swift".into());
    w.assign_general("BBB", 2, Some(1)).unwrap();
    let later = batch.take(&w, &tags[1..], &none, &index, 1);
    assert_eq!(later.maps, eager["BBB"].maps);
    assert_eq!(later.maps[0].get(&1), Some(&22));
    w.move_army("BBB", 2, 1, date).unwrap();
    assert_eq!(
        w.army_rows()[&2].movement.as_ref().unwrap().arrives_on(),
        date.checked_add_days(20).unwrap()
    );
}

#[test]
fn failed_and_signed_peace_both_restart_travel_for_remaining_wars() {
    let date = GameDate::new(1500, 1, 1).unwrap();
    let mut w = opening(date);
    let tags = ["AAA", "BBB", "CCC"].map(str::to_owned);
    let none = BTreeSet::new();
    let mut cache = WarAiCache::default();
    for (target, succeeds) in [("CCC", false), ("BBB", true)] {
        let index = cache.armies.insert(WarArmyIndex::from_world(
            &w,
            std::mem::take(&mut cache.empty_rosters),
        ));
        let batch = cache.travel.get_or_insert_with(WarTravel::default);
        batch.take(&w, &tags, &none, index, 2);
        assert!(batch.ready["BBB"].maps[0].get(&1).is_some());
        assert!(batch.origin.is_some());
        let command = Command::MakePeace {
            proposer: "AAA".into(),
            target: target.into(),
            provinces: vec![],
        };
        let result = w.execute_ai_peace(command, date, None, &mut cache, &[]);
        assert_eq!(result.is_ok(), succeeds);
        assert!(cache.travel.is_none());
        assert!(cache.armies.is_none());
        assert_eq!(w.at_war("AAA", "BBB"), !succeeds);
    }
    assert!(w.at_war("BBB", "CCC"));
    let index = WarArmyIndex::from_world(&w, cache.empty_rosters);
    assert_eq!(index.owned_by("BBB"), &[2]);
    let batch = cache.travel.get_or_insert_with(WarTravel::default);
    let later = batch.take(&w, &tags[1..], &none, &index, 2);
    assert!(batch.origin.is_none());
    assert!(later.maps[0].get(&1).is_none());
    assert_eq!(later.maps[0].get(&3), Some(&22));
    assert!(w.move_army("BBB", 2, 1, date).is_err());
    assert!(w.army_rows()[&2].movement.is_none());
    w.move_army("BBB", 2, 3, date).unwrap();
    assert_eq!(
        w.army_rows()[&2].movement.as_ref().unwrap().destination(),
        3
    );
}

#[test]
fn grouped_routes_keep_army_order_and_recheck_a_cancelled_first_leg() {
    let date = GameDate::new(1500, 1, 1).unwrap();
    let mut w = opening_with_size(date, 4);
    let left = w.split_army("BBB", 2, 1).unwrap();
    let locked = w.split_army("BBB", 2, 1).unwrap();
    let right = w.split_army("BBB", 2, 1).unwrap();
    w.military.armies.get_mut(&locked).unwrap().exiled = true;
    w.move_army("BBB", 2, 3, date).unwrap();
    let index = WarArmyIndex::from_world(&w, BTreeMap::new());
    let powers = w.army_powers(&["AAA", "CCC"], &BTreeSet::new(), &index);
    let first = w.prepare_war_travel(["AAA", "BBB", "CCC"].into_iter(), &index);
    let travel = &first["BBB"];
    // 最小军号正在行军，改道起点排在后面。中间的流放军队没有路表。
    let snaps = w.own_snaps("BBB", &powers, date, travel);
    assert_eq!(
        snaps.iter().map(|row| row.id).collect::<Vec<_>>(),
        [2, left, locked, right]
    );
    assert_eq!(travel.maps.len(), 2);
    assert_eq!(snaps[0].days_to(1), Some(66));
    assert_eq!(snaps[1].days_to(1), Some(22));
    assert_eq!(snaps[2].days_to(1), None);
    assert_eq!(snaps[3].days_to(1), Some(22));
    let picture = w.war_picture(
        "BBB",
        &["AAA", "CCC"],
        &["AAA", "CCC"].into(),
        &powers,
        &index,
    );
    let safe = w.safe_assembly_days(
        &Plan {
            country: "BBB",
            transit: Transit::Diplomatic,
            snaps: &snaps,
            old: &w.military.war_plans,
            picture: &picture,
            assignments: &mut BTreeMap::new(),
        },
        &[1].into(),
    );
    assert_eq!(safe_days(&safe, left, 1), None);
    assert_eq!(safe_days(&safe, locked, 3), None);
    assert_eq!(safe_days(&safe, right, 3), Some(22));

    w.move_army("BBB", 2, 2, date).unwrap();
    assert!(w.army_rows()[&2].movement.is_none());
    let mut next = w.prepare_war_travel(std::iter::once("BBB"), &index);
    let travel = next.remove("BBB").unwrap();
    assert_eq!(travel.maps.len(), 1);
    let orders = w.order_armies("BBB", &["AAA", "CCC"], date, &powers, travel, &index);
    assert_eq!(
        orders.iter().map(|order| order.id).collect::<Vec<_>>(),
        [2, left, locked, right]
    );
    assert_eq!(orders[2].reason, "army is exiled");
}

#[test]
fn war_strengths_include_embarked_group_members_and_recheck_live_liberty() {
    use crate::script::{EffectStmt, ModifierDef, ScopeContext, ScopeTarget};
    use crate::{
        DiplomacyRules, DiplomacyState, LibertyRules, ModifierKey, ModifierValue, SubjectTypeRules,
    };

    let date = GameDate::new(1500, 1, 1).unwrap();
    let mut diplomacy = DiplomacyState::default();
    let kind = SubjectTypeRules {
        type_id: "cohort".into(),
        relative_power_class: 2,
        ..Default::default()
    };
    for tag in ["AAA", "CCC"] {
        diplomacy.add_subject_type_since("BBB", tag, &kind, None);
    }
    let rules = DiplomacyRules {
        subject_types: [(kind.type_id.clone(), kind)].into(),
        liberty: LibertyRules {
            relative_power: Money::from(25),
            positive_opinion: Money::ZERO,
            negative_opinion: Money::ZERO,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut catalog = ScriptCatalog::default();
    catalog.modifiers.insert(
        "relief".into(),
        ModifierDef {
            id: "relief".into(),
            values: [(
                ModifierKey::ReducedLibertyDesire,
                ModifierValue::Flat(Money::ONE),
            )]
            .into(),
            power_values: vec![],
            unsupported_keys: vec![],
            invalid_keys: vec![],
        },
    );
    let mut w = armies_on_map(2)
        .with_diplomacy(diplomacy)
        .with_diplomacy_rules(rules)
        .with_script_catalog(catalog);
    let embarked = w.military.armies.remove(&3).unwrap();
    w.naval.cargo.entry(1).or_default().insert(3, embarked);
    let index = WarArmyIndex::from_world(&w, BTreeMap::new());
    let expected: SubjectArmyStrengths<String> = w
        .diplomatic_army_strength()
        .into_iter()
        .map(|(tag, value)| (tag.to_owned(), value))
        .collect();
    // 军号未变时走索引，仍须计入舰上部队。分兵后走实时回退，总人数不变。
    assert_eq!(index.diplomatic_strengths(&w), expected);
    w.split_army("AAA", 1, 1).unwrap();
    assert_eq!(index.diplomatic_strengths(&w), expected);

    let check = |w: &World, desire, allowed| {
        assert_eq!(w.liberty_desire("AAA"), Some(desire));
        let travel = w.prepare_war_travel(std::iter::once("AAA"), &index);
        assert_eq!(travel["AAA"].maps[0].get(&2).is_some(), allowed);
        assert_eq!(w.quote_movement("AAA", 1, 2, date).is_ok(), allowed);
    };
    check(&w, 50, false);
    let context = ScopeContext::new(ScopeTarget::Country("BBB".into()));
    w.script_change(
        &context,
        &EffectStmt::AddModifier {
            id: "relief".into(),
            duration: None,
            hidden: false,
        },
        date,
        None,
    )
    .unwrap();
    check(&w, 49, true);
    w.script_change(
        &context,
        &EffectStmt::RemoveModifier("relief".into()),
        date,
        None,
    )
    .unwrap();
    check(&w, 50, false);
    assert!(w.move_army("AAA", 1, 2, date).is_err());
    assert!(w.army_rows()[&1].movement.is_none());
}

#[test]
fn war_picture_rechecks_rebel_hostility_and_land_after_transfer() {
    let mut w = armies_on_map(1);
    let mut cache = WarAiCache::default();
    let mut first = WarArmyIndex::from_world(&w, BTreeMap::new());
    first.leader_hook_ran = true;
    first
        .subject_strengths
        .get_or_init(|| first.diplomatic_strengths(&w));
    cache.armies = Some(first);
    let peace = Command::MakePeace {
        proposer: "AAA".into(),
        target: "CCC".into(),
        provinces: vec![],
    };
    let date = GameDate::new(1500, 1, 1).unwrap();
    assert!(
        w.execute_ai_peace(peace, date, None, &mut cache, &[])
            .is_err()
    );
    // 同日重建前军数不变，原两国不再有军队，叛军按实时省份和军号顺序入列。
    for id in [1, 3] {
        w.military.armies.get_mut(&id).unwrap().country = crate::REBEL_TAG.into();
        w.rebels.army_factions.insert(id, id);
        w.rebels.factions.insert(
            id,
            crate::RebelFaction {
                owner_country: "AAA".into(),
                ..Default::default()
            },
        );
    }
    // 控制权不是所有权。第三省的军队尚不威胁 AAA。
    w.provinces.get_mut(&3).unwrap().controller = Some("AAA".into());
    assert!(cache.army_ids(&w, "AAA").is_empty());
    let index = WarArmyIndex::from_world(&w, cache.empty_rosters);
    assert!(!index.leader_hook_ran);
    assert!(index.subject_strengths.get().is_none());
    assert_eq!(index.by_country.len(), 2);
    assert_eq!(index.owned_by("BBB"), &[2]);
    assert_eq!(index.owned_by(crate::REBEL_TAG), &[1, 3]);
    let powers = [(1, 10), (3, 30)].into();
    let picture = |w: &World| w.war_picture("AAA", &[], &BTreeSet::new(), &powers, &index);
    assert_eq!(picture(&w).hostile_power, [(1, 10)].into());
    w.rebels.factions.get_mut(&1).unwrap().friend = Some("AAA".into());
    assert!(picture(&w).hostile_power.is_empty());

    // 同日易主，军号和位置不变，按另一侧查交集也必须得到当前敌军。
    w.provinces.get_mut(&3).unwrap().owner = Some("AAA".into());
    w.reindex_owned_land();
    assert_eq!(picture(&w).hostile_power, [(3, 30)].into());
    w.rebels.factions.get_mut(&1).unwrap().friend = None;
    assert_eq!(picture(&w).hostile_power, [(1, 10), (3, 30)].into());
    let formal = w.war_picture("AAA", &[], &[crate::REBEL_TAG].into(), &powers, &index);
    assert_eq!(formal.hostile_power, picture(&w).hostile_power);
}

fn commission_inheritance_war(
    date: GameDate,
    size: u32,
    mut catalog: ScriptCatalog,
    rollback: bool,
) -> World {
    use crate::script::{EffectStmt, HookAction, OnAction, ScopeRef};
    let mut effects = vec![EffectStmt::Inherit(ScopeRef::CountryTag("DDD".into()))];
    if rollback {
        // BBB 正在参战，第二次继承失败，整个征将钩子回滚。
        effects.push(EffectStmt::Inherit(ScopeRef::CountryTag("BBB".into())));
    }
    catalog.on_actions.insert(
        OnAction::LeaderRecruited.key().into(),
        vec![HookAction::Effects(vec![EffectStmt::Scope(
            ScopeRef::CountryTag("CCC".into()),
            effects,
        )])],
    );
    armies_for(size, [(1, "AAA"), (2, "BBB"), (3, "CCC"), (4, "DDD")])
        .with_script_catalog(catalog)
        .with_opening_wars(
            vec![OpeningWarSpec {
                started_on: date,
                casus_belli: Default::default(),
                attackers: vec![("AAA".into(), date), ("CCC".into(), date)],
                defenders: vec![("BBB".into(), date)],
            }],
            vec![],
        )
}

#[test]
fn wartime_mercenaries_use_live_regiments_after_commission_and_rollback() {
    use crate::world::mercenaries::Template;
    let date = GameDate::new(1500, 1, 1).unwrap();
    let mut catalog = ScriptCatalog::default();
    catalog.mercenaries.rules.months = Money::from(12);
    catalog.mercenaries.templates.insert(
        "company".into(),
        Template {
            home_province: Some(3),
            min_size: 1,
            max_size: 1,
            cost_modifier: Money::ONE,
            counts_towards_force_limit: true,
            ..Default::default()
        },
    );
    // 无军时签约；继承后若有非自控领地，仍须留出一团军限。
    for (rollback, occupied, limit, hire) in [
        (true, false, 2, true),
        (false, false, 2, false),
        (false, true, 1, false),
        (false, true, 2, true),
    ] {
        let mut w = commission_inheritance_war(date, 1, catalog.clone(), rollback)
            .with_state_maintenance(
                Default::default(),
                10,
                (1..=4).map(|id| (id, [id, 0])).collect(),
            )
            .unwrap();
        let mut rules = w.military_rules().clone();
        rules.land_maintenance_factor = Money::new(25, 2);
        rules.base_land_forcelimit = Money::from(limit);
        w.military_rules = rules.into();
        w.disband_army("CCC", 3).unwrap();
        w.create_general("AAA", 0);
        w.create_general("CCC", 0);
        w.country_mut("BBB").unwrap().monarch_power.mil = 100;
        let ally = w.country_mut("CCC").unwrap();
        ally.manpower.as_mut().unwrap().available = 0;
        ally.finances.refund(Money::from(100));
        if occupied {
            w.set_province_controller(4, "AAA");
        }

        // 对照下方没有和谈的原局。AAA 先下令，BBB 索地时无外交官，随后付费征将。
        // CCC 起初无军，重建若早于征将，就会漏掉继承的第 4 军。
        if !occupied {
            let mut rules = w.economy_rules().clone();
            rules.base_modifiers.insert(
                crate::ModifierKey::Diplomats,
                crate::ModifierValue::Flat(Money::ZERO),
            );
            let mut retry = w.clone().with_economy_rules(rules);
            retry.set_province_controller(1, "BBB");
            retry.country_mut("BBB").unwrap().monarch_power.dip = 100;
            let cost = retry.quote_general("BBB").unwrap();
            assert!(cost > 0);
            let decisions = retry.direct_war_ai_observed(&[], date, None);
            let [a, b, c] = decisions.as_slice() else {
                panic!("expected three belligerents")
            };
            assert_eq!(
                [a.country.as_str(), b.country.as_str(), c.country.as_str()],
                ["AAA", "BBB", "CCC"]
            );
            assert_eq!(a.armies[0].id, 1);
            assert_eq!(b.peace[0].reason, "diplomacy_no_diplomat");
            assert_eq!(retry.country("BBB").unwrap().monarch_power.mil, 100 - cost);
            assert_eq!(retry.army_rows().len(), w.army_rows().len());
            assert!(retry.army_rows()[&2].general_id().is_some());
            assert_eq!(retry.army_rows()[&4].general_id(), (!rollback).then_some(2));
            assert_eq!(
                retry.army_rows()[&4].country,
                if rollback { "DDD" } else { "CCC" }
            );
            assert_eq!(
                c.armies.iter().map(|a| a.id).collect::<Vec<_>>(),
                if rollback { vec![] } else { vec![4] }
            );
        }

        // 对照按预期只执行一次征将和应有的签约，不调用 AI 选兵逻辑。
        let mut expected = w.clone();
        expected
            .execute(
                Command::RecruitGeneral {
                    country: "BBB".into(),
                },
                date,
            )
            .unwrap();
        let quote = expected.quote_mercenary("CCC", "company", 3, date).unwrap();
        assert!(quote.cost > Money::ZERO && quote.leader);
        let next = w.military.next_army_id;
        if hire {
            assert_eq!(expected.hire_mercenary("CCC", &quote, date).unwrap(), next);
        }

        let decisions = w.direct_war_ai_observed(&[], date, None);
        let c = decisions.iter().find(|d| d.country == "CCC").unwrap();
        assert!(c.armies.is_empty());
        assert_eq!(w.country_land_force_limit("CCC"), Some(limit));
        assert_eq!(
            w.army_rows()[&4].country,
            if rollback { "DDD" } else { "CCC" }
        );
        assert_eq!(
            c.recruit.action,
            if hire { "hire_mercenary" } else { "skip" }
        );
        assert_eq!(
            c.recruit.reason,
            if hire {
                "low_manpower"
            } else {
                "no_eligible_recruitment"
            }
        );
        assert_eq!(w.capture_mercenaries(), expected.capture_mercenaries());
        assert_eq!(w.military.next_army_id, next + u32::from(hire));
        assert_eq!(
            w.country("CCC").unwrap().finances.treasury(),
            expected.country("CCC").unwrap().finances.treasury()
        );
        for world in [&mut w, &mut expected] {
            world.settle_mercenaries(quote.task.completes_on);
        }
        assert_eq!(w.capture_mercenaries(), expected.capture_mercenaries());
        assert_eq!(w.army_rows().contains_key(&next), hire);
        assert_eq!(w.officer_counts("CCC"), [1, 0]);
        assert_eq!(
            w.military.general_random.clone().next_u64(),
            expected.military.general_random.clone().next_u64()
        );
        assert_eq!(
            w.script_state().rng.clone().next_u64(),
            expected.script_state().rng.clone().next_u64()
        );
    }
}

#[test]
fn wartime_commission_observes_armies_inherited_by_the_next_ally() {
    let date = GameDate::new(1500, 1, 1).unwrap();
    let mut w = commission_inheritance_war(date, 6, ScriptCatalog::default(), false);
    // AAA 使用已有将领。BBB 付费征将时，CCC 继承中立国的五团军和一支操练军。
    for tag in ["AAA", "CCC", "DDD"] {
        w.create_general(tag, 0);
    }
    let second = w.split_army("CCC", 3, 3).unwrap();
    let drilling = w.split_army("DDD", 4, 1).unwrap();
    w.guard_rules_mut().cradle = true;
    w.assign_general("DDD", drilling, Some(3)).unwrap();
    let expected = w.quote_army_drill("DDD", drilling, true, date).unwrap();
    w.set_army_drill("DDD", drilling, true, expected, date)
        .unwrap();
    w.country_mut("BBB").unwrap().monarch_power.mil = 100;
    let cost = w.quote_general("BBB").unwrap();

    let decisions = w.direct_war_ai_observed(&[], date, None);
    assert_eq!(w.country("BBB").unwrap().monarch_power.mil, 100 - cost);
    assert_eq!(w.army_rows()[&4].country, "CCC");
    assert_eq!(w.army_rows()[&4].general_id(), Some(2));
    assert_eq!(w.generals()[&3].country, "CCC");
    assert!(!w.army_drill(drilling).drilling());
    // 停训与委任按当前军队处理，下令仍沿用本轮最初的军号名单。
    let ally = decisions.iter().find(|d| d.country == "CCC").unwrap();
    assert_eq!(
        ally.armies.iter().map(|a| a.id).collect::<Vec<_>>(),
        [3, second]
    );
}

#[test]
fn siege_orders_recheck_the_lead_attacker_and_break_capped_ties_by_army_id() {
    use crate::{NodeSiegeModifiers, TradeGraph, TradeNode};
    let date = GameDate::new(1500, 1, 1).unwrap();
    let graph = TradeGraph::new(
        [(
            "bay".into(),
            TradeNode {
                members: [2].into(),
                ..Default::default()
            },
        )]
        .into(),
    )
    .unwrap();
    let mut w = opening_with_size(date, 24).with_trade_graph(graph);
    w.military_rules.war_costs.capital_level = Some(2);
    w.ensure_garrisons();
    w.military.armies.get_mut(&2).unwrap().province = 3;
    let second = w.split_army("AAA", 1, 12).unwrap();
    for (id, guns) in [(1, 10), (second, 12)] {
        for regiment in &mut w.military.armies.get_mut(&id).unwrap().regiments[..guns] {
            regiment.kind = UnitKind::Artillery;
        }
    }
    let policy = || {
        [(
            "bay".into(),
            NodeSiegeModifiers {
                artillery_levels: 1,
                ..Default::default()
            },
        )]
        .into()
    };
    let check = |source: &World, expected| {
        let mut w = source.clone();
        let index = WarArmyIndex::from_world(&w, BTreeMap::new());
        let travel = w
            .prepare_war_travel(std::iter::once("AAA"), &index)
            .remove("AAA")
            .unwrap();
        let orders = w.order_armies("AAA", &[], date, &BTreeMap::new(), travel, &index);
        let selected: Vec<_> = orders
            .iter()
            .filter(|a| a.role.as_deref() == Some(ROLE_SIEGE))
            .map(|a| a.id)
            .collect();
        assert_eq!(selected, [expected]);
        assert_eq!(
            w.army_rows()[&expected]
                .movement
                .as_ref()
                .unwrap()
                .destination(),
            2
        );
    };
    // 二级要塞前两军分别可得五、六级加成，默认上限五级。
    check(&w, 1);
    w.set_node_siege_modifiers("AAA", policy());
    check(&w, second);
    w.military.armies.get_mut(&3).unwrap().province = 2;
    w.tick_sieges(date, None);
    assert_eq!(w.province_siege(2).unwrap().besieger, "CCC");
    check(&w, 1);
    w.set_node_siege_modifiers("CCC", policy());
    check(&w, second);
}
