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
