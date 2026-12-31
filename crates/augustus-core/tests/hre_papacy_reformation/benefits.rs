// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use ModifierKey::*;
use espionage::NetworkKey;
use lockstep::Host;

fn empire() -> World {
    let w = realm(100_000, &[2]);
    let mut rules = w.hre_rules().clone();
    let state = w.hre().clone();
    rules.emperor_revoke_authority_cost = Money::from(30);
    rules.emperor_revoke_modifier_days = 3;
    rules.nodlc_reforms[0].off_effect = vec![EffectStmt::InternalHreCb(true)];
    rules.static_modifiers = [
        (
            "emperor".into(),
            vec![
                (SpyOffence, ModifierValue::Permille(200)),
                (YearlyPrestige, ModifierValue::Flat(Money::from(6))),
                (DiplomaticUpkeep, ModifierValue::Flat(Money::TWO)),
                (FreeLeaderPool, ModifierValue::Flat(Money::TWO)),
            ],
        ),
        (
            "states_in_hre".into(),
            vec![
                (LandForcelimitFlat, ModifierValue::Flat(Money::new(5, 1))),
                (GlobalManpower, ModifierValue::Flat(Money::new(5, 1))),
            ],
        ),
        (
            "free_cities_in_hre".into(),
            vec![
                (GlobalTaxIncome, ModifierValue::Flat(Money::from(24))),
                (GlobalManpower, ModifierValue::Flat(Money::TWO)),
                (LandForcelimitFlat, ModifierValue::Flat(Money::new(15, 1))),
            ],
        ),
        (
            "occupied_imperial".into(),
            vec![
                (YearlyPrestige, ModifierValue::Flat(-Money::from(12))),
                (YearlyLegitimacy, ModifierValue::Flat(-Money::from(6))),
            ],
        ),
        (
            "emperor_revoked_reform".into(),
            vec![(DiplomaticReputation, ModifierValue::Flat(-Money::TWO))],
        ),
    ]
    .into();
    w.with_hre(rules, state)
}

fn flat(w: &World, key: ModifierKey) -> Money {
    w.country_modifier_breakdown("AAA", key).unwrap().flat_total
}

#[test]
fn cities_switch_pools_and_pay_only_while_eligible() {
    let now = date(1444, 11, 30);
    let mut w = empire();
    let original = w.country_manpower("AAA").unwrap();
    let limit = w.country_land_force_limit("AAA").unwrap();
    assert_eq!(flat(&w, GlobalManpower), Money::ONE);
    assert_eq!(flat(&w, GlobalTaxIncome), Money::ZERO);
    let mut control = w.clone();
    w.execute(
        Command::GrantFreeCity {
            country: "AAA".into(),
            target: "BBB".into(),
        },
        now,
    )
    .unwrap();
    let pool = w.country_manpower("AAA").unwrap();
    assert_eq!(pool.capacity, original.capacity + 1500);
    assert_eq!(pool.available, original.available);
    assert_eq!(w.country_land_force_limit("AAA"), Some(limit + 1));
    let mut sim = Simulation::new(now);
    sim.clone().advance_days(&mut control, 1, None);
    sim.advance_days(&mut w, 1, None);
    let cash = |w: &World| w.country("AAA").unwrap().finances.treasury();
    assert_eq!(cash(&w) - cash(&control), Money::TWO);
    let today = sim.clock().date();
    w.execute(
        Command::LeaveHre {
            country: "BBB".into(),
        },
        today,
    )
    .unwrap();
    assert_eq!(flat(&w, GlobalTaxIncome), Money::ZERO);
    assert_eq!(flat(&w, GlobalManpower), Money::new(5, 1));
    w.execute(
        Command::JoinHre {
            country: "BBB".into(),
        },
        today,
    )
    .unwrap();
    assert_eq!(flat(&w, GlobalManpower), Money::ONE);
    assert_eq!(flat(&w, GlobalTaxIncome), Money::ZERO);
}

#[test]
fn election_transfers_emperor_benefits_and_network_growth() {
    let mut w = empire();
    let now = date(1500, 1, 31);
    let slots = w.relation_slots("AAA");
    let key = NetworkKey::new("AAA", "OUT");
    let rate = w.spy_rate_breakdown(&key).growth_micro;
    assert_eq!(w.free_leader_pool("AAA"), 2);
    Simulation::new(now).advance_days(&mut w, 1, None);
    assert_eq!(w.hre().emperor.as_deref(), Some("BBB"));
    assert_eq!(w.relation_slots("AAA"), slots - 2);
    assert_eq!(w.relation_slots("BBB"), slots);
    assert_eq!(w.free_leader_pool("AAA"), 0);
    assert_eq!(w.free_leader_pool("BBB"), 2);
    assert!(rate > w.spy_rate_breakdown(&key).growth_micro);
    assert_eq!(flat(&w, YearlyPrestige), Money::ZERO);
    assert_eq!(flat(&w, GlobalManpower), Money::ZERO);
}

#[test]
fn network_and_prestige_are_credited_at_month_start() {
    let mut w = empire().with_visibility_map([(1, 4)], Default::default());
    let now = date(1444, 11, 30);
    let key = NetworkKey::new("AAA", "OUT");
    w.start_spy_mission("AAA", "OUT", SpyMission::BuildSpyNetwork, now)
        .unwrap();
    let rate = w.spy_rate_breakdown(&key).growth_micro;
    Simulation::new(now).advance_days(&mut w, 1, None);
    assert_eq!(i64::from(w.spy_network(&key).balance_milli), rate / 1000);
    assert_eq!(w.country("AAA").unwrap().prestige_milli, 500);
    assert_eq!(w.country("BBB").unwrap().legitimacy_milli, 100_000);
}

fn revoke() -> Command {
    Command::RevokeImperialReform {
        country: "AAA".into(),
        reform_id: "peace".into(),
    }
}

#[test]
fn revocation_survives_checkpoint_and_expires_independently_of_ruler() {
    let now = date(1444, 11, 30);
    let mut initial = empire();
    let state = initial.hre().clone();
    let mut rules = initial.hre_rules().clone();
    rules.reform_cost_milli = 0;
    initial = initial.with_hre(rules, state);
    let mut w = initial.clone();
    let sim = Simulation::new(now);
    w.execute(reform("AAA", "peace"), now).unwrap();
    let score = |w: &World| elector_vote_score(w, "CCC", "AAA").0;
    let before = score(&w);
    assert!(w.hre().internal_peace);
    assert_eq!(flat(&w, GlobalTaxIncome), Money::TEN);
    w.execute(revoke(), now).unwrap();
    assert_eq!(score(&w), before - 20);
    assert!(!w.hre().internal_peace);
    assert_eq!(flat(&w, GlobalTaxIncome), Money::ZERO);
    assert_eq!(w.hre().authority_milli, 70_000);
    let host = Host::local(&mut w, 1, Some("AAA")).unwrap();
    let cp = host.checkpoint(&w, &sim).unwrap();
    let (resumed, _, _) = cp.restore(&initial, 8).unwrap();
    assert_eq!(score(&resumed), before - 20);
    let save = SavedGame::capture(&w, &sim, "AAA");
    let mut invalid = serde_json::to_value(&save).unwrap();
    invalid["script"]["country_modifiers"]["AAA"][0]["expires_on"] = serde_json::Value::Null;
    assert!(
        serde_json::from_value::<SavedGame>(invalid)
            .unwrap()
            .restore(&initial)
            .is_err()
    );
    let saved = save.restore(&initial).unwrap();
    let mut w = saved.world;
    let mut sim = saved.simulation;
    sim.advance_days(&mut w, 2, None);
    assert_eq!(flat(&w, DiplomaticReputation), -Money::TWO);
    sim.advance_days(&mut w, 1, None);
    assert_eq!(flat(&w, DiplomaticReputation), Money::ZERO);
    let today = sim.clock().date();
    w.execute(reform("AAA", "peace"), today).unwrap();
    assert_eq!(
        w.execute(revoke(), today),
        Err(CommandError::Hre(HreError::AlreadyRevoked))
    );
}

#[test]
fn ai_grants_city_and_invalid_offices_do_not_displace_princes() {
    let w = empire();
    let mut rules = w.hre_rules().clone();
    rules.desired_electors = 1;
    let mut state = w.hre().clone();
    state.authority_milli = 0;
    state.free_cities.insert("OUT".into());
    let mut w = w.with_hre(rules, state);
    assert_eq!(flat(&w, GlobalManpower), Money::ONE);
    assert_eq!(flat(&w, GlobalTaxIncome), Money::ZERO);
    Simulation::new(date(1444, 11, 30)).advance_days_observe_with_events(&mut w, 1, None);
    assert!(w.hre().free_cities.contains("BBB"));
    assert_eq!(flat(&w, GlobalTaxIncome), Money::from(24));
}

#[test]
fn unlawful_land_follows_non_core_ownership_not_military_control() {
    use script::{DecisionDef, ScopeRef, ScriptCatalog};
    let now = date(1444, 11, 30);
    let mut catalog = ScriptCatalog::default();
    let transfer = |tag: &str| {
        EffectStmt::Scope(
            ScopeRef::ProvinceId(3),
            vec![EffectStmt::CedeProvince(ScopeRef::CountryTag(tag.into()))],
        )
    };
    for (name, effect) in [
        ("transfer", transfer("BBB")),
        ("return", transfer("CCC")),
        ("lose", EffectStmt::RemoveCore(ScopeRef::ProvinceId(2))),
        ("restore", EffectStmt::AddCore(ScopeRef::ProvinceId(2))),
    ] {
        catalog.decisions.insert(
            name.into(),
            DecisionDef {
                id: name.into(),
                title_key: name.into(),
                desc_key: name.into(),
                major: false,
                potential: T::Always(true),
                allow: T::Always(true),
                effect: vec![effect],
                ai_will_do: Default::default(),
            },
        );
    }
    let mut w = empire().with_script_catalog(catalog);
    let decision = |name: &str| Command::EnactDecision {
        country: "BBB".into(),
        decision_id: name.into(),
    };
    let mut control = w.clone();
    w.execute(decision("lose"), now).unwrap();
    assert_eq!(w.political_changes("OUT"), control.political_changes("OUT"));
    let mut sim = Simulation::new(now);
    sim.clone().advance_days(&mut control, 1, None);
    sim.advance_days(&mut w, 1, None);
    let c = w.country("BBB").unwrap();
    let base = control.country("BBB").unwrap();
    assert_eq!(
        (
            c.prestige_milli - base.prestige_milli,
            base.legitimacy_milli - c.legitimacy_milli
        ),
        (-1000, 500)
    );
    let penalty = w.political_changes("BBB").unwrap();
    let normal = (penalty.0, penalty.1 + 1000, penalty.2 + 500);
    let today = sim.clock().date();
    w.execute(
        Command::LeaveHre {
            country: "BBB".into(),
        },
        today,
    )
    .unwrap();
    assert_eq!(w.political_changes("BBB").unwrap(), normal);
    w.execute(
        Command::JoinHre {
            country: "BBB".into(),
        },
        today,
    )
    .unwrap();
    assert_eq!(w.political_changes("BBB").unwrap(), penalty);
    w.execute(decision("restore"), today).unwrap();
    assert_eq!(w.political_changes("BBB").unwrap(), normal);
    w.execute(decision("transfer"), today).unwrap();
    assert_eq!(w.province(3).unwrap().owner.as_deref(), Some("BBB"));
    assert_eq!(w.political_changes("BBB").unwrap(), penalty);
    w.execute(decision("return"), today).unwrap();
    assert_eq!(w.province(3).unwrap().owner.as_deref(), Some("CCC"));
    assert_eq!(w.political_changes("BBB").unwrap(), normal);
}

#[test]
fn refusal_preserves_authority_reforms_and_ruler_right() {
    let now = date(1444, 11, 30);
    let mut w = empire();
    assert_eq!(
        w.execute(revoke(), now),
        Err(CommandError::Hre(HreError::ReformNotEnacted))
    );
    w.execute(reform("AAA", "peace"), now).unwrap();
    let current = w.hre().clone();
    let mut rules = w.hre_rules().clone();
    rules.emperor_revoke_authority_cost = Money::from(51);
    let mut poor = w.clone().with_hre(rules.clone(), current.clone());
    assert_eq!(
        poor.execute(revoke(), now),
        Err(CommandError::Hre(HreError::InsufficientAuthority))
    );
    assert_eq!(poor.hre(), &current);
    rules.emperor_revoke_authority_cost = Money::from(30);
    rules.nodlc_reforms[0].off_effect = vec![EffectStmt::AddModifier {
        id: "missing".into(),
        duration: Some(1),
        hidden: false,
    }];
    let mut broken = w.clone().with_hre(rules, current.clone());
    assert_eq!(
        broken.execute(revoke(), now),
        Err(CommandError::Hre(HreError::CannotRevoke))
    );
    assert_eq!(broken.hre(), &current);
    assert_eq!(flat(&broken, DiplomaticReputation), Money::ZERO);
    broken
        .with_hre(w.hre_rules().clone(), current)
        .execute(revoke(), now)
        .unwrap();
}

#[test]
fn succession_resets_the_ruler_right_but_does_not_move_the_penalty() {
    let now = date(1500, 1, 31);
    let mut w = empire();
    w.execute(reform("AAA", "peace"), now).unwrap();
    w.execute(revoke(), now).unwrap();
    let mut state = w.hre().clone();
    state.inheritable = true;
    state.authority_milli = 100_000;
    let mut dynastic = w.clone().with_hre(w.hre_rules().clone(), state);
    let mut sim = Simulation::new(now);
    sim.clone().advance_days(&mut w, 1, None);
    assert_eq!(w.hre().emperor.as_deref(), Some("BBB"));
    for t in ["AAA", "BBB"] {
        assert_eq!(
            w.country_modifier_breakdown(t, DiplomaticReputation)
                .unwrap()
                .flat_total,
            Money::ZERO
        );
    }
    sim.advance_days(&mut dynastic, 1, None);
    let today = sim.clock().date();
    assert_eq!(dynastic.hre().emperor.as_deref(), Some("AAA"));
    assert_eq!(flat(&dynastic, DiplomaticReputation), -Money::TWO);
    dynastic.execute(reform("AAA", "peace"), today).unwrap();
    dynastic.execute(revoke(), today).unwrap();
    assert_eq!(flat(&dynastic, DiplomaticReputation), -Money::TWO);
}

#[test]
fn imperial_and_policy_slots_reduce_actual_diplomatic_overage() {
    let day = date(1444, 11, 30);
    let mut diplomacy = DiplomacyState::default();
    for ally in ["BBB", "CCC", "OUT"] {
        diplomacy.add_alliance("AAA", ally);
    }
    let mut economy = EconomyRules::default();
    economy.opening_modifiers.insert(
        "AAA".into(),
        vec![(
            DiplomaticUpkeep,
            ModifierSource::BaseRule,
            ModifierValue::Flat(Money::from(-4)),
        )],
    );
    let mut w = economic_policy::with_policy(
        empire()
            .with_diplomacy(diplomacy)
            .with_economy_rules(economy),
        &[(DiplomaticUpkeep, ModifierValue::Flat(Money::ONE))],
    );
    let mut rules = w.hre_rules().clone();
    rules
        .static_modifiers
        .get_mut("emperor")
        .unwrap()
        .retain(|(key, _)| *key != DiplomaticUpkeep);
    let plain = w.clone().with_hre(rules, w.hre().clone());
    let paid = |mut world: World| {
        let start = world.country("AAA").unwrap().monarch_power.dip;
        Simulation::new(day).advance_days(&mut world, 1, None);
        world.country("AAA").unwrap().monarch_power.dip - start
    };
    assert_eq!(plain.relation_slot_penalty("AAA"), 3);
    assert_eq!(w.relation_slot_penalty("AAA"), 1);
    let ordinary = paid(plain);
    assert_eq!(paid(w.clone()), ordinary + 2);
    economic_policy::set(&mut w, day, true);
    assert_eq!(w.relation_slot_penalty("AAA"), 0);
    assert_eq!(paid(w.clone()), ordinary + 3);
    economic_policy::set(&mut w, day, false);
    assert_eq!(paid(w), ordinary + 2);
}
