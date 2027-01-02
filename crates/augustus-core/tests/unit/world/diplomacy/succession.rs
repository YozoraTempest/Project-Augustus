// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    script::{Evaluator, ScopeContext, ScopeRef, TriBool, TriggerExpr},
    world::trade::test_fixtures::military_rules,
    *,
};
use DiplomaticAction as A;
use SuccessionOutcome as O;
fn day(y: i16) -> GameDate {
    GameDate::new(y, 1, 1).unwrap()
}
fn realm() -> World {
    let mut religion = ReligionRules::default();
    religion.faiths.insert(
        "catholic".into(),
        Faith {
            group: "christian".into(),
            ..Default::default()
        },
    );
    religion.union_groups.insert("christian".into());
    let mut government = GovernmentRules::default();
    government.governments.insert(
        "monarchy".into(),
        GovernmentDef {
            id: "monarchy".into(),
            basic_reform: Some("crown".into()),
            ..Default::default()
        },
    );
    government.reforms.insert(
        "crown".into(),
        serde_json::from_value(
            serde_json::json!({"id":"crown","flags":{"royal_marriage":true,"heir":true}}),
        )
        .unwrap(),
    );
    let tags = ["AAA", "BBB", "CCC"];
    let mut provinces = std::collections::BTreeMap::new();
    let countries = tags
        .into_iter()
        .enumerate()
        .map(|(n, t)| {
            let mut c = Country::new(t);
            let id = n as u32 + 1;
            c.capital = Some(id);
            c.religion = Some("catholic".into());
            c.government = Some(GovernmentPublic {
                kind: "monarchy".into(),
                slots: vec![],
                legacy: None,
                base_rank: 1,
            });
            c.monarch = Some(CourtPerson {
                name: t.into(),
                dynasty: Some("House".into()),
                adm: 3,
                dip: 3,
                mil: 3,
                female: false,
                birth_date: Some(day(1400)),
                culture: None,
                religion: c.religion.clone(),
            });
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some(t.into());
            p.controller = p.owner.clone();
            p.cores.insert(t.into());
            p.development.tax = Some(3);
            p.development.production = Some(3);
            p.development.manpower = Some(3);
            provinces.insert(id, p);
            c
        })
        .collect::<Vec<_>>();
    let mut w = World::new(countries, provinces, [1, 2, 3], [], military_rules(), [])
        .unwrap()
        .with_religion_rules(religion)
        .with_government_rules(government);
    w.country_mut("AAA").unwrap().prestige_milli = 50000;
    w
}
fn act(w: &mut World, a: &str, b: &str, x: A) {
    w.execute(
        Command::DynasticAction {
            actor: a.into(),
            target: b.into(),
            action: x,
        },
        day(1510),
    )
    .unwrap();
}
#[test]
fn marriage_single_slot_and_trigger() {
    use ModifierKey::{HeirChance, ImproveRelationModifier, YearlyLegitimacy};
    use augustus_engine::modifier::ModifierValue::{Flat, Permille};
    let mut w = realm().with_diplomacy_rules(DiplomacyRules {
        marriage_modifiers: std::collections::BTreeMap::from([
            (YearlyLegitimacy, Flat(Money::new(1, 1))),
            (HeirChance, Permille(50)),
            (ImproveRelationModifier, Permille(10)),
        ]),
        ..Default::default()
    });
    let gains = |w: &World, tag: &str| {
        (
            w.political_changes(tag).unwrap().2,
            w.country_rate(tag, HeirChance),
            w.country_rate(tag, ImproveRelationModifier),
        )
    };
    let base = gains(&w, "AAA");
    w.diplomacy.add_alliance("BBB", "AAA");
    act(&mut w, "AAA", "BBB", A::RoyalMarriage);
    for t in ["AAA", "BBB"] {
        assert_eq!(w.diplomacy.used_relation_slots(t), 1);
    }
    assert_eq!(gains(&w, "AAA"), (base.0 + 8, base.1 + 50, base.2 + 10));
    assert_eq!(gains(&w, "BBB"), gains(&w, "AAA"));
    assert_eq!(gains(&w, "CCC"), base);
    act(&mut w, "CCC", "AAA", A::RoyalMarriage);
    assert_eq!(gains(&w, "AAA"), (base.0 + 17, base.1 + 100, base.2 + 20));
    w.country_mut("AAA").unwrap().legitimacy_milli = 50000;
    w.settle_monthly_politics();
    assert_eq!(w.country("AAA").unwrap().legitimacy_milli, 50017);
    let expr = TriggerExpr::MarriageWith(ScopeRef::CountryTag("AAA".into()));
    let eval = |w: &World| {
        Evaluator::new(w, day(1510), None).eval_tri(&ScopeContext::country("BBB"), &expr)
    };
    assert_eq!(eval(&w), TriBool::True);
    let snapshot = w.capture_marriages_and_succession();
    let json = serde_json::to_string(&snapshot).unwrap();
    act(&mut w, "BBB", "AAA", A::BreakMarriage);
    assert_eq!(eval(&w), TriBool::False);
    assert_eq!(gains(&w, "BBB"), base);
    w.restore_marriages_and_succession(serde_json::from_str(&json).unwrap())
        .unwrap();
    assert_eq!(eval(&w), TriBool::True);
    assert_eq!(gains(&w, "AAA"), (base.0 + 17, base.1 + 100, base.2 + 20));
}
#[test]
fn marriage_without_union() {
    let mut w = realm();
    w.religion_rules.union_groups.clear();
    act(&mut w, "AAA", "BBB", A::RoyalMarriage);
    assert_eq!(
        w.succession_plan(&w.succession_actor("BBB", &[]), day(1510))
            .outcome,
        O::LocalNoble
    );
}
#[test]
fn heirs_regency_and_republic() {
    let mut w = realm();
    let input = w.succession_actor("BBB", &["BBB"]);
    let plan = |w: &World| w.succession_plan(&input, day(1500)).outcome;
    assert_eq!(plan(&w), O::Union("AAA".into()));
    assert_eq!(
        w.succession_plan(&w.succession_actor("BBB", &[]), day(1500))
            .outcome,
        O::Inherited("AAA".into())
    );
    w.diplomacy.add_historical_marriage("AAA", "BBB", day(1500));
    let mut h = w.country("BBB").unwrap().monarch.clone().unwrap();
    h.birth_date = Some(day(1490));
    w.country_mut("BBB").unwrap().heir = Some(h);
    assert_eq!(plan(&w), O::Regency);
    assert!(
        !w.quote_diplomatic_action("AAA", "BBB", A::ClaimThrone, day(1500))
            .allowed
    );
    w.set_weak_heir_claim("BBB", true);
    assert!(
        w.quote_diplomatic_action("AAA", "BBB", A::ClaimThrone, day(1500))
            .allowed
    );
    w.country_mut("BBB")
        .unwrap()
        .heir
        .as_mut()
        .unwrap()
        .birth_date = Some(day(1470));
    assert_eq!(plan(&w), O::Heir);
    let c = w.country_mut("BBB").unwrap();
    c.heir = None;
    c.government.as_mut().unwrap().kind = "republic".into();
    assert_eq!(plan(&w), O::Election);
}
fn win(w: &mut World, a: &str, b: &str) {
    let id = w.war_between(a, b).unwrap().id();
    for n in 1..=3 {
        w.set_province_controller(n, a);
    }
    w.execute(
        Command::DemandUnion {
            war_id: id,
            proposer: a.into(),
            target: b.into(),
        },
        day(1511),
    )
    .unwrap();
}
#[test]
fn throne_requires_union() {
    let mut w = realm();
    w.diplomacy.add_historical_marriage("AAA", "BBB", day(1500));
    act(&mut w, "AAA", "BBB", A::ClaimThrone);
    w.declare_war_order(
        ["AAA", "BBB"],
        Some(CasusBelli::ClaimThrone),
        vec![],
        None,
        (day(1511), None, &[]),
        None,
    )
    .unwrap();
    assert!(!w.throne_claim("AAA", "BBB"));
    w.set_province_controller(2, "AAA");
    let id = w.war_between("AAA", "BBB").unwrap().id();
    assert!(
        w.quote_peace_treaty_in_war(
            id,
            "AAA",
            "BBB",
            PeaceTerms {
                provinces: &[2],
                ..Default::default()
            },
            day(1511)
        )
        .is_err()
    );
    win(&mut w, "AAA", "BBB");
    assert!(w.diplomacy.senior_union_with("AAA", "BBB"));
}
#[test]
fn succession_contest() {
    let mut w = realm();
    let input = w.succession_actor("BBB", &[]);
    let plan = resolve_monarch_death_succession(&mut w, &input, day(1510)).unwrap();
    assert_eq!(plan.challenger.as_deref(), Some("CCC"));
    let eval = Evaluator::new(&w, day(1510), None);
    for (t, trigger) in [
        (
            "AAA",
            TriggerExpr::SeniorUnionWith(ScopeRef::CountryTag("BBB".into())),
        ),
        (
            "BBB",
            TriggerExpr::SubjectOf(
                ScopeRef::CountryTag("AAA".into()),
                Some(SubjectKind::PersonalUnion),
            ),
        ),
        ("BBB", TriggerExpr::SubjectType(SubjectKind::PersonalUnion)),
    ] {
        assert_eq!(
            eval.eval_tri(&ScopeContext::country(t), &trigger),
            TriBool::True
        );
    }
    let mut refused = w.clone();
    act(&mut refused, "CCC", "BBB", A::DeclineSuccession);
    assert!(refused.diplomacy.senior_union_with("AAA", "BBB"));
    assert!(refused.wars_of("CCC").next().is_none());
    act(&mut w, "CCC", "BBB", A::AcceptSuccession);
    let mut white = w.clone();
    white.make_peace("CCC", "AAA", &[], day(1511)).unwrap();
    assert!(white.diplomacy.senior_union_with("AAA", "BBB"));
    win(&mut w, "CCC", "AAA");
    assert!(w.diplomacy.senior_union_with("CCC", "BBB"));
}
#[test]
fn integration_fifty_years() {
    let mut w = realm();
    w.form_union("AAA", "BBB", day(1450));
    assert_eq!(
        w.annexation_start_error("AAA", "BBB", day(1499)),
        Err(DiplomacyError::SubjectTooYoung)
    );
    assert_ne!(
        w.annexation_start_error("AAA", "BBB", day(1500)),
        Err(DiplomacyError::SubjectTooYoung)
    );
    w.absorb_country_provinces("AAA", "BBB", AbsorptionCause::Inheritance, day(1500))
        .unwrap();
    assert_eq!(w.province(2).unwrap().owner.as_deref(), Some("AAA"));
    assert!(w.province(2).unwrap().cores.contains("AAA"));
    assert!(w.diplomacy.subject("BBB").is_none());
}

#[test]
fn existing_union_and_death_snapshot() {
    let mut w = realm();
    w.form_union("AAA", "BBB", day(1400));
    w.form_union("AAA", "CCC", day(1440));
    let mut h = w.country("AAA").unwrap().monarch.clone().unwrap();
    h.name = "Next".into();
    w.appoint(
        "AAA",
        crate::court::Role::Heir,
        h.clone(),
        Default::default(),
    );
    let input = w.succession_actor("AAA", &["CCC"]);
    let before = w.capture_marriages_and_succession();
    let plan = w.succession_plan(&input, day(1500));
    assert_eq!(plan.juniors["BBB"], O::Inherited("AAA".into()));
    assert_eq!(plan.juniors["CCC"], O::Continue);
    assert_eq!(before, w.capture_marriages_and_succession());
    assert_eq!(
        resolve_monarch_death_succession(&mut w, &input, day(1500)).unwrap(),
        plan
    );
    assert_eq!(w.country("CCC").unwrap().monarch.as_ref(), Some(&h));
    assert_eq!(w.province(2).unwrap().owner.as_deref(), Some("AAA"));
    assert!(resolve_monarch_death_succession(&mut w, &input, day(1500)).is_err());
}
#[test]
fn expiry_and_claim_invalidation() {
    let mut w = realm();
    w.diplomacy.add_historical_marriage("AAA", "BBB", day(1500));
    act(&mut w, "AAA", "BBB", A::ClaimThrone);
    assert_eq!(w.diplomacy.throne_trust_delta("BBB", "AAA"), -25);
    assert_eq!(w.country("AAA").unwrap().prestige_milli, 30000);
    let input = w.succession_actor("BBB", &[]);
    resolve_monarch_death_succession(&mut w, &input, day(1510)).unwrap();
    assert_eq!(
        w.pending_succession("CCC", "BBB", day(1510))
            .unwrap()
            .original_claims
            .len(),
        1
    );
    assert!(w.pending_succession("CCC", "BBB", day(1511)).is_none());
    w.expire_succession(day(1511));
    assert!(w.diplomacy.senior_union_with("AAA", "BBB"));
    assert!(w.diplomacy.succession.pending.is_empty());
    assert!(!w.throne_claim("AAA", "BBB"));
}

#[test]
fn m7c_monthly_contest_and_rebinding() {
    use crate::court::Role;
    let mut w = realm();
    for t in ["AAA", "CCC"] {
        let mut young = w.country(t).unwrap().monarch.clone().unwrap();
        young.birth_date = Some(day(1490));
        w.appoint(t, Role::Ruler, young, Default::default());
    }
    let old = w.monarch_identity("BBB");
    w.monthly_court(&["CCC"], day(1510), None);
    assert_ne!(w.monarch_identity("BBB"), old);
    assert_eq!(w.monarch_identity("BBB"), w.monarch_identity("AAA"));
    assert!(w.pending_succession("CCC", "BBB", day(1510)).is_some());
    act(&mut w, "CCC", "BBB", A::AcceptSuccession);
    win(&mut w, "CCC", "AAA");
    assert_eq!(w.monarch_identity("BBB"), w.monarch_identity("CCC"));
}
#[test]
fn m7c_weak_heir_and_regency() {
    use crate::court::{Appointment, Role};
    let mut w = realm();
    for t in ["AAA", "CCC"] {
        let mut young = w.country(t).unwrap().monarch.clone().unwrap();
        young.birth_date = Some(day(1490));
        w.appoint(t, Role::Ruler, young, Default::default());
    }
    let mut heir = w.country("BBB").unwrap().monarch.clone().unwrap();
    heir.birth_date = Some(day(1505));
    let id = w.appoint(
        "BBB",
        Role::Heir,
        heir,
        Appointment {
            claim: Some(20),
            ..Default::default()
        },
    );
    assert!(
        w.capture_marriages_and_succession()
            .weak_heirs
            .contains("BBB")
    );
    assert!(w.set_heir_claim("BBB", 75));
    assert!(
        !w.capture_marriages_and_succession()
            .weak_heirs
            .contains("BBB")
    );
    assert!(w.set_heir_claim("BBB", 20));
    w.monthly_court(&["BBB"], day(1510), None);
    assert_eq!(w.person_id("BBB", Role::Ruler), Some(id));
    assert!(w.has_regency("BBB"));
    assert!(
        !w.capture_marriages_and_succession()
            .weak_heirs
            .contains("BBB")
    );
}

#[test]
fn dishonour_applies_only_to_the_refusing_defensive_ally() {
    let id = "dishonoured_alliance";
    let key = ModifierKey::DiplomaticReputation;
    let mut w = realm().with_covert_modifiers(std::collections::BTreeMap::from([(
        id.into(),
        script::ModifierDef {
            id: id.into(),
            values: std::collections::BTreeMap::from([(key, ModifierValue::Flat(-Money::ONE))]),
            power_values: vec![],
            unsupported_keys: vec![],
            invalid_keys: vec![],
        },
    )]));
    w.diplomacy.add_alliance("BBB", "CCC");
    w.diplomacy.add_opinion_modifier(
        "CCC",
        "BBB",
        crate::diplomacy::OpinionModifier {
            kind: crate::diplomacy::OpinionModifierKind::Insulted,
            value_milli: -200000,
            yearly_decay_milli: 0,
            max_abs_milli: 200000,
        },
    );
    let date = day(1510);
    let before = w.country_flat("CCC", key);
    let plan = w.quote_declaration("AAA", "BBB", None, &[], date).unwrap();
    assert_eq!(plan.defender_refusals, ["CCC"]);
    assert_eq!(w.country_flat("CCC", key), before);
    w.declare_war("AAA", "BBB", date).unwrap();
    assert!(!w.diplomacy.allied("BBB", "CCC"));
    assert_eq!(w.country_flat("CCC", key), before - Money::ONE);
    for tag in ["AAA", "BBB"] {
        assert!(!w.script_state().country_modifiers.contains_key(tag));
    }
    let end = date.checked_add_days(1800).unwrap();
    w.expire_script_modifiers(end.previous_day().unwrap(), None);
    assert_eq!(w.country_flat("CCC", key), before - Money::ONE);
    w.expire_script_modifiers(end, None);
    assert_eq!(w.country_flat("CCC", key), before);
}

#[test]
fn occupation_exhaustion_follows_the_owner_until_liberation() {
    let mut w = realm().with_diplomacy_rules(DiplomacyRules {
        occupation_exhaustion_per_percent: Money::new(5, 3),
        ..Default::default()
    });
    w.declare_war("AAA", "BBB", day(1510)).unwrap();
    w.set_province_controller(2, "CCC");
    w.settle_monthly_politics();
    assert_eq!(w.country("BBB").unwrap().war_exhaustion_milli, 0);
    w.set_province_controller(2, "AAA");
    w.settle_monthly_politics();
    assert_eq!(w.country("BBB").unwrap().war_exhaustion_milli, 500);
    assert_eq!(w.country("AAA").unwrap().war_exhaustion_milli, 0);
    w.set_province_controller(2, "BBB");
    w.settle_monthly_politics();
    assert_eq!(w.country("BBB").unwrap().war_exhaustion_milli, 500);
}

#[test]
fn marriage_feeds_posted_diplomats_and_heir_rolls_until_death() {
    use crate::court::Role;
    let mut w = realm();
    for tag in ["AAA", "BBB", "CCC"] {
        let mut young = w.country(tag).unwrap().monarch.clone().unwrap();
        young.birth_date = Some(day(1485));
        w.appoint(tag, Role::Ruler, young, Default::default());
    }
    assert_eq!(w.government_flag_at("AAA", "heir", day(1510)), Some(true));
    w.diplomacy_rules.marriage_modifiers.insert(
        ModifierKey::ImproveRelationModifier,
        ModifierValue::Permille(10),
    );
    act(&mut w, "AAA", "BBB", A::RoyalMarriage);
    let prior = w.opinion_milli("CCC", "AAA").unwrap();
    w.execute(
        Command::SendImproveRelations {
            actor: "AAA".into(),
            target: "CCC".into(),
        },
        day(1510),
    )
    .unwrap();
    w.settle_monthly_diplomacy(day(1510).checked_add_months(1).unwrap(), None);
    assert_eq!(w.opinion_milli("CCC", "AAA"), Some(prior + 3030));

    // 同一月、同一随机流，仅改变联姻段内继承人几率。
    for (rate, born) in [(-1000, false), (60000, true)] {
        let mut branch = w.clone();
        branch
            .diplomacy_rules
            .marriage_modifiers
            .insert(ModifierKey::HeirChance, ModifierValue::Permille(rate));
        branch.monthly_court(&[], day(1510), None);
        assert_eq!(branch.person_id("AAA", Role::Heir).is_some(), born);
    }
    let input = w.succession_actor("BBB", &[]);
    resolve_monarch_death_succession(&mut w, &input, day(1511)).unwrap();
    assert!(!w.diplomacy.married("AAA", "BBB"));
    assert_eq!(
        w.country_rate("AAA", ModifierKey::ImproveRelationModifier),
        0
    );
}

#[test]
fn union_transfer_settles_agitation_on_the_previous_overlord() {
    use crate::espionage::{CovertKind, CovertSelection, NetworkKey};

    let mut control = realm().with_visibility_map([(1, 2), (1, 3)], Default::default());
    control.country_mut("AAA").unwrap().dip_tech = Some(30);
    control
        .diplomacy
        .add_subject("BBB", "CCC", SubjectKind::Vassal);
    control
        .adjust_spy_network(&NetworkKey::new("AAA", "BBB"), 100_000)
        .unwrap();
    let mut active = control.clone();
    let order = active
        .quote_covert(
            "AAA",
            "CCC",
            CovertKind::AgitateForLiberty,
            CovertSelection::None,
            day(1510),
        )
        .unwrap();
    active
        .execute_covert("AAA", &order, day(1510), None)
        .unwrap();
    active.settle_covert_operations(day(1510).checked_add_months(1).unwrap(), true);
    assert_eq!(active.diplomacy().subject("CCC").unwrap().liberty_delta, 1);
    for state in [&mut control, &mut active] {
        state
            .diplomacy
            .add_historical_marriage("AAA", "BBB", day(1500));
        act(state, "AAA", "BBB", A::ClaimThrone);
        state
            .declare_war_order(
                ["AAA", "BBB"],
                Some(CasusBelli::ClaimThrone),
                vec![],
                None,
                (day(1511), None, &[]),
                None,
            )
            .unwrap();
        win(state, "AAA", "BBB");
        assert!(state.diplomacy().senior_union_with("AAA", "BBB"));
        assert_eq!(state.diplomacy().subject("CCC").unwrap().overlord, "AAA");
        assert!(state.capture_espionage().operations.is_empty());
    }
    assert_eq!(
        active.diplomacy().subject("CCC"),
        control.diplomacy().subject("CCC")
    );
}
