// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::{
    Command, Country, MonarchPowerKind, OpeningWarSpec, Province, Simulation, SubjectUpgradeRules,
    debug::protocol::{SessionEvents, SessionRead},
    espionage::{CovertKind, CovertOperation},
    script::ScopeRef,
    world::trade::test_fixtures::military_rules,
};
use serde_json::json;
fn day() -> GameDate {
    GameDate::new(1500, 1, 1).unwrap()
}
fn battle(goal: Goal) -> World {
    let mut a = Country::new("AAA");
    a.capital = Some(1);
    a.religion = Some("oak".into());
    let mut b = Country::new("BBB");
    b.capital = Some(2);
    b.religion = Some("pine".into());
    let mut c = Country::new("CCC");
    c.capital = Some(4);
    let provinces = [(1, "AAA"), (2, "BBB"), (3, "BBB"), (4, "CCC")]
        .into_iter()
        .map(|(id, owner)| {
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some(owner.into());
            p.controller = Some(owner.into());
            p.development.tax = Some(5);
            p.development.production = Some(3);
            p.development.manpower = Some(2);
            (id, p)
        })
        .collect();
    let mut w = World::new([a, b, c], provinces, 1..=4, [], military_rules(), [])
        .unwrap()
        .with_rebel_rules(Default::default())
        .with_opening_wars(
            vec![OpeningWarSpec {
                started_on: day(),
                casus_belli: CasusBelli::Covert(goal),
                attackers: vec![("AAA".into(), day())],
                defenders: vec![("BBB".into(), day())],
            }],
            vec![],
        );
    for id in [2, 3] {
        w.set_province_controller(id, "AAA");
    }
    for faith in ["oak", "pine"] {
        w.religion_rules
            .faiths
            .insert(faith.into(), crate::Faith::default());
    }
    w.government_attributes
        .insert("AAA".into(), ["has_eyalets".into()].into());
    let catalog = std::sync::Arc::make_mut(&mut w.script_catalog);
    catalog.celestial_rules.enabled = true;
    catalog.tributary_rules.voluntary = true;
    w
}
fn order(w: &World, term: T) -> CovertPeaceOrder {
    w.covert_peace_order(
        1,
        "AAA",
        "BBB",
        OwnedPeaceTerms {
            covert: vec![term],
            ..Default::default()
        },
        day(),
    )
    .unwrap()
    .1
}
fn sign(w: &mut World, o: CovertPeaceOrder) -> Result<crate::CommandOutcome, crate::CommandError> {
    w.execute(
        Command::ConcludeCovertPeace {
            proposer: "AAA".into(),
            expected: Box::new(o),
        },
        day(),
    )
}
#[test]
fn funded_uprising_executes_demands_and_rejects_a_lost_faction() {
    let mut w = battle(Goal::EnforceRebelDemands { faction: 7 });
    let mut def = w.rebel_rules.types[crate::NATIVE_RAID_KIND].clone();
    def.id = "field_workers".into();
    w.rebel_rules.types.insert(def.id.clone(), def);
    w.rebels.factions.insert(
        7,
        crate::RebelFaction {
            owner_country: "BBB".into(),
            kind: "field_workers".into(),
            provinces: [2].into(),
            ..Default::default()
        },
    );
    w.rebels.province_occupiers.insert(2, 7);
    w.espionage.serial = 1;
    w.espionage.operations.insert(
        1,
        CovertOperation {
            id: 1,
            actor: "AAA".into(),
            host: "BBB".into(),
            target: "BBB".into(),
            founded: [None; 4],
            started_on: day(),
            expires_on: day().checked_add_months(12).unwrap(),
            kind: CovertKind::SupportRebels,
            effect: CovertEffect::Support {
                faction: 7,
                kind: "field_workers".into(),
                uprising: true,
            },
            paid_milli: 30000,
            paid_gold: Money::ONE,
        },
    );
    let o = order(&w, T::EnforceRebelDemands { faction: 7 });
    assert_eq!(o.cost_milli, 25000);
    let mut stale = w.clone();
    stale.rebels.province_occupiers.clear();
    assert!(sign(&mut stale, o.clone()).is_err());
    assert!(stale.war(1).is_some());
    let stability = w.countries["BBB"].stability;
    sign(&mut w, o).unwrap();
    assert_eq!(w.countries["BBB"].stability, stability - 1);
    assert!(!w.rebels.factions.contains_key(&7));
    assert!(w.capture_espionage().operations.is_empty());
}
#[test]
fn compulsory_tribute_changes_the_live_relationship_and_cannot_take_land() {
    let mut w = battle(Goal::ForceTributary);
    let o = order(&w, T::ForceTributary);
    assert_eq!(o.cost_milli, 8800);
    let mut bad = o.clone();
    bad.terms.provinces.push(3);
    assert!(sign(&mut w, bad).is_err());
    assert_eq!(w.diplomacy().tributary_overlord("BBB"), None);
    sign(&mut w, o).unwrap();
    assert_eq!(w.diplomacy().tributary_overlord("BBB"), Some("AAA"));
    assert_eq!(w.direct_tributaries("AAA").count(), 1);
    assert!(w.diplomacy().subject("BBB").is_none());
}
#[test]
fn eyalet_requires_the_reform_and_a_surviving_subject() {
    let mut w = battle(Goal::EstablishEyalet);
    let terms = OwnedPeaceTerms {
        covert: vec![T::EstablishEyalet],
        provinces: vec![3],
        ..Default::default()
    };
    let (_, o) = w.covert_peace_order(1, "AAA", "BBB", terms, day()).unwrap();
    assert_eq!(order(&w, T::EstablishEyalet).cost_milli, 16500);
    let mut stale = w.clone();
    stale.government_attributes.clear();
    assert!(sign(&mut stale, o.clone()).is_err());
    assert_eq!(stale.provinces[&3].owner.as_deref(), Some("BBB"));
    assert!(stale.diplomacy().subject("BBB").is_none());
    sign(&mut w, o).unwrap();
    assert_eq!(w.provinces[&3].owner.as_deref(), Some("AAA"));
    let tie = w.diplomacy().subject("BBB").unwrap();
    assert_eq!(tie.overlord, "AAA");
    assert_eq!(tie.script_type_id(), "eyalet");
    assert_eq!(w.diplomacy().used_relation_slots("AAA"), 0);
    assert_eq!(w.annexation_subject_years(tie), None);
    w.declare_war("AAA", "CCC", day()).unwrap();
    assert!(!w.at_war("BBB", "CCC"));
}

#[test]
fn eyalet_uses_the_loaded_subject_rules_for_slots_annexation_and_wars() {
    let mut w = battle(Goal::EstablishEyalet);
    let rule = SubjectTypeRules {
        type_id: "eyalet".into(),
        can_be_annexed: true,
        joins_overlords_wars: true,
        takes_diplo_slot: true,
        ..Default::default()
    };
    w.diplomacy_rules
        .subject_types
        .insert(rule.type_id.clone(), rule);
    let o = order(&w, T::EstablishEyalet);
    sign(&mut w, o).unwrap();
    let tie = w.diplomacy().subject("BBB").unwrap();
    assert_eq!(tie.script_type_id(), "eyalet");
    assert_eq!(w.diplomacy().used_relation_slots("AAA"), 1);
    assert!(w.annexation_subject_years(tie).is_some());
    w.declare_war("AAA", "CCC", day()).unwrap();
    assert!(w.at_war("BBB", "CCC"));
}

#[test]
fn releasing_a_vassal_rolls_back_failed_upgrade_removal_and_keeps_the_overlord_in_scope() {
    let mut w = battle(Goal::SpreadFaith);
    w.diplomacy.add_subject("AAA", "CCC", SubjectKind::Vassal);
    w.diplomacy_rules.subject_upgrades.insert(
        "watch".into(),
        SubjectUpgradeRules {
            effect: vec![EffectStmt::SetCountryFlag("on_watch".into())],
            removed_effect: vec![
                EffectStmt::ClrCountryFlag("on_watch".into()),
                EffectStmt::Scope(
                    ScopeRef::Overlord,
                    vec![EffectStmt::MonarchPowerCost(MonarchPowerKind::Mil, 1)],
                ),
            ],
            ..Default::default()
        },
    );
    w.apply_subject_upgrade("AAA", "CCC", "watch", day(), None, None)
        .unwrap();
    let terms = OwnedPeaceTerms {
        offer: true,
        covert: vec![T::ReleaseVassal {
            subject: "CCC".into(),
        }],
        ..Default::default()
    };
    let (_, o) = w.covert_peace_order(1, "AAA", "BBB", terms, day()).unwrap();
    let on_watch = |w: &World| {
        w.script_state()
            .country_flags
            .get("CCC")
            .is_some_and(|flags| flags.contains("on_watch"))
    };
    let mut events = EventSink::for_commit();
    assert!(matches!(
        w.sign_covert_peace("AAA", &o, day(), None, &[], Some(&mut events)),
        Err(TreatyError::Peace(PeaceError::InvalidSubjugation))
    ));
    assert!(w.at_war("AAA", "BBB"));
    assert!(w.truce_between("AAA", "BBB").is_none());
    assert!(events.drain().next().is_none());
    assert!(on_watch(&w));
    assert_eq!(
        w.quote_revoke_subject_upgrade("AAA", "CCC", "watch"),
        Ok(())
    );

    w.country_mut("AAA").unwrap().monarch_power.mil = 1;
    sign(&mut w, o).unwrap();
    assert!(!w.at_war("AAA", "BBB"));
    assert!(w.diplomacy().subject("CCC").is_none());
    assert!(!on_watch(&w));
    assert_eq!(w.countries["AAA"].monarch_power.mil, 0);
}

#[test]
fn true_faith_discount_rechecks_religion_and_reconciles_the_loser() {
    let mut w = battle(Goal::SpreadFaith);
    let o = order(&w, T::ChangeReligion);
    assert_eq!(o.cost_milli, 4400);
    let mut stale = w.clone();
    stale.country_mut("BBB").unwrap().religion = Some("oak".into());
    assert!(sign(&mut stale, o.clone()).is_err());
    assert!(stale.war(1).is_some());
    assert!(w.covert_peace_choice("AAA", "BBB", 1, day()).is_some());
    sign(&mut w, o).unwrap();
    assert_eq!(w.countries["BBB"].religion.as_deref(), Some("oak"));
    assert!(w.war(1).is_none());
}
#[test]
fn blockade_denies_land_and_the_mcp_order_transfers_real_trade_power() {
    let mut w = battle(Goal::BlockadePorts);
    assert!(
        w.quote_peace_treaty(
            "AAA",
            "BBB",
            PeaceTerms {
                provinces: &[2],
                ..Default::default()
            },
            day()
        )
        .is_err()
    );
    let sim = Simulation::new(day());
    let read = SessionRead {
        world: &w,
        simulation: &sim,
        player: Some("AAA"),
        events: None,
        status: json!({}),
        country_name: &str::to_owned,
        province_name: &|p| p.to_string(),
    };
    let request = json!({"target":"BBB","war_id":1});
    let data = read
        .query("covert_peace", request.as_object().unwrap())
        .unwrap();
    assert_eq!(data["summary"]["land"], false);
    let legal = read
        .legal("covert_peace", request.as_object().unwrap())
        .unwrap();
    let row = legal["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["quote"]["terms"]["covert"][0]["id"] == "po_trade_power")
        .unwrap();
    assert_eq!(row["quote"]["cost_milli"], 15000);
    let mut events = SessionEvents::default();
    let args = row["args"].as_object().unwrap();
    events
        .execute(&mut w, &sim, Some("AAA"), "conclude_covert_peace", args)
        .unwrap();
    assert!(
        events
            .execute(&mut w, &sim, Some("AAA"), "conclude_covert_peace", args)
            .is_err()
    );
    let mut power = BTreeMap::from([("BBB", 100)]);
    w.apply_node_trade_power_factors("bay", &mut power);
    assert_eq!(power.get("AAA"), Some(&50));
    assert_eq!(power.get("BBB"), Some(&50));
}
#[test]
fn discovery_uses_battles_not_capitals_and_discounted_concession() {
    let mut w = battle(Goal::SpyDiscovered);
    w.tick_capital_goals();
    assert_eq!(w.war_score("AAA", 1).unwrap().goal_milli, 0);
    w.war_state
        .active
        .get_mut(&1)
        .unwrap()
        .record_battle(BattleScore::new(
            2,
            day(),
            10000,
            "BBB".into(),
            50,
            ["AAA".into(), "BBB".into()].into(),
        ));
    w.tick_capital_goals();
    assert_eq!(w.war_score("AAA", 1).unwrap().goal_milli, 400);
    assert!(w.quote_peace("AAA", "BBB", &[2], day()).is_err());
    let o = order(&w, T::ConcedeDefeat);
    assert_eq!(o.cost_milli, 7500);
    sign(&mut w, o).unwrap();
    assert_eq!(w.countries["AAA"].prestige_milli, 20000);
}

#[test]
fn conceding_defeat_excludes_gold_and_other_covert_tribute() {
    let w = battle(Goal::BlockadePorts);
    let quote = |covert, ducats_loans| {
        w.covert_peace_order(
            1,
            "AAA",
            "BBB",
            OwnedPeaceTerms {
                covert,
                ducats_loans,
                ..Default::default()
            },
            day(),
        )
    };
    assert!(quote(vec![T::ConcedeDefeat], 0).is_ok());
    assert!(quote(vec![T::TransferTrade], 1).is_ok());
    for mixed in [
        quote(vec![T::ConcedeDefeat], 1),
        quote(vec![T::TransferTrade, T::ConcedeDefeat], 0),
    ] {
        assert!(matches!(
            mixed,
            Err(TreatyError::Peace(PeaceError::InvalidCovertTreaty))
        ));
    }
}

#[test]
fn defender_can_demand_discounted_land_but_cannot_force_conversion() {
    let w = battle(Goal::SpreadFaith);
    let sheet = w
        .peace_negotiation_sheet(1, "BBB", "AAA", false, day())
        .unwrap();
    let terms = PeaceTerms {
        provinces: &[1],
        ..Default::default()
    };
    let price = w.quote_peace_treaty("BBB", "AAA", terms, day()).unwrap();
    assert_eq!(price.cost_milli, sheet.sheet.provinces[0].cost_milli);
    assert_eq!(
        price.cost_milli,
        crate::province_cost_milli(10, true, false) / 2
    );
    assert!(
        w.quote_peace_treaty(
            "BBB",
            "AAA",
            PeaceTerms {
                covert: &[T::ChangeReligion],
                ..Default::default()
            },
            day()
        )
        .is_err()
    );
}

#[test]
fn a_signed_offer_is_bound_to_the_war_and_the_recipient() {
    let mut w = battle(Goal::BlockadePorts);
    w.set_province_controller(3, "BBB");
    let terms = OwnedPeaceTerms {
        offer: true,
        covert: vec![T::SteerTrade, T::TransferTrade],
        ..Default::default()
    };
    let (quote, order) = w.covert_peace_order(1, "BBB", "AAA", terms, day()).unwrap();
    assert_eq!(quote.cost_milli, 75000);
    assert!(
        w.sign_covert_peace("AAA", &order, day(), None, &[], None)
            .is_err()
    );
    assert!(
        w.sign_covert_peace(
            "BBB",
            &order,
            day().checked_add_months(1).unwrap(),
            None,
            &[],
            None
        )
        .is_err()
    );
    let cmd = Command::ConcludeCovertPeace {
        proposer: "BBB".into(),
        expected: Box::new(order),
    };
    let cmd = serde_json::from_value(serde_json::to_value(cmd).unwrap()).unwrap();
    assert!(quote.accepted);
    w.execute(cmd, day()).unwrap();
    assert_eq!(w.steering_beneficiary("BBB"), "AAA");
}

#[test]
fn failed_conversion_after_ordinary_settlement_rolls_back_the_whole_treaty() {
    let mut w = battle(Goal::SpreadFaith);
    w.country_mut("BBB").unwrap().faith_resources =
        crate::FaithResourceState::new(u64::MAX, None, Default::default());
    let (_, o) = w
        .covert_peace_order(
            1,
            "AAA",
            "BBB",
            OwnedPeaceTerms {
                covert: vec![T::ChangeReligion],
                ducats_loans: 1,
                ..Default::default()
            },
            day(),
        )
        .unwrap();
    let countries =
        |w: &World| ["AAA", "BBB"].map(|tag| serde_json::to_value(&w.countries[tag]).unwrap());
    let before = countries(&w);
    let mut events = EventSink::for_commit();
    assert!(matches!(
        w.sign_covert_peace("AAA", &o, day(), None, &[], Some(&mut events)),
        Err(TreatyError::Peace(PeaceError::InvalidConversion))
    ));
    assert_eq!(before, countries(&w));
    assert!(w.war(1).is_some());
    assert!(w.truce_between("AAA", "BBB").is_none());
    assert!(events.drain().next().is_none());
}
