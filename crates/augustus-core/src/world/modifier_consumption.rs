// SPDX-License-Identifier: GPL-3.0-only
use super::trade::test_fixtures::coast;
use crate::{
    espionage::NetworkKey,
    script::{ModifierDef, ScriptCatalog},
    *,
};
use ModifierKey as K;

fn modified(w: World, values: impl IntoIterator<Item = (ModifierKey, ModifierValue)>) -> World {
    let mut catalog = ScriptCatalog::default();
    catalog.modifiers.insert(
        "active".into(),
        ModifierDef {
            id: "active".into(),
            values: values.into_iter().collect(),
            power_values: vec![],
            unsupported_keys: vec![],
            invalid_keys: vec![],
        },
    );
    w.with_script_catalog(catalog)
        .with_initial_country_modifiers([("AAA".into(), vec![("active".into(), None)])].into())
}

#[test]
fn d4_prices_spies_limits_and_land_conditions() {
    let mut w = coast::maritime(coast::realm());
    w.country_mut("AAA")
        .unwrap()
        .finances
        .refund(Money::from(100));
    let mut rules = (*w.naval_rules).clone();
    let light = rules.ships.get_mut(ShipKind::Light.id()).unwrap();
    light.cost = Money::from(20);
    light.days = 100;
    let domestic = w.country_land_force_limit("AAA").unwrap();
    let mut ties = DiplomacyState::default();
    ties.add_subject("AAA", "BBB", SubjectKind::Vassal);
    let w = w.with_naval_rules(rules).with_diplomacy(ties);
    assert_eq!(w.country_land_force_limit("AAA"), Some(domestic));
    let mut boosted = modified(
        w.clone(),
        [
            (K::InfantryCost, ModifierValue::Permille(-100)),
            (K::CavalryCost, ModifierValue::Permille(-200)),
            (K::GlobalRegimentCost, ModifierValue::Permille(-100)),
            (K::GlobalShipCost, ModifierValue::Permille(-250)),
            (K::GlobalShipRecruitSpeed, ModifierValue::Permille(-100)),
            (K::SpyOffence, ModifierValue::Permille(200)),
            (K::GlobalSpyDefence, ModifierValue::Permille(100)),
            (K::VassalForcelimitBonus, ModifierValue::Permille(1000)),
            (
                K::LocalMonthlyDevastation,
                ModifierValue::Flat(Money::new(5, 1)),
            ),
        ],
    );
    assert_eq!(
        boosted.recruitment_terms(1, UnitKind::Infantry).0,
        Money::new(8, 1)
    );
    assert_eq!(
        boosted.recruitment_terms(1, UnitKind::Cavalry).0,
        Money::new(7, 1)
    );
    let q = boosted
        .quote_ship("AAA", 1, ShipKind::Light, coast::date())
        .unwrap();
    assert_eq!(q.cost, Money::from(15));
    assert_eq!(q.task.progress(coast::date()).total_days, 90);
    assert_eq!(boosted.country_land_force_limit("AAA"), Some(domestic + 1));
    let outbound = NetworkKey::new("AAA", "BBB");
    let inbound = NetworkKey::new("BBB", "AAA");
    assert!(
        boosted.spy_rate_breakdown(&outbound).growth_micro
            > w.spy_rate_breakdown(&outbound).growth_micro
    );
    assert!(
        boosted.spy_rate_breakdown(&inbound).monthly_discovery_ppm
            > w.spy_rate_breakdown(&inbound).monthly_discovery_ppm
    );
    boosted.settle_land_conditions(None);
    assert_eq!(boosted.province_devastation(1), Some(Money::new(5, 1)));
    assert_eq!(boosted.province_devastation(3), Some(Money::ZERO));
}

#[test]
fn d4_missionaries_and_religious_unity() {
    let mut w = coast::realm();
    w.country_mut("AAA").unwrap().religion = Some("sky".into());
    w.provinces.get_mut(&1).unwrap().religion = Some("leaf".into());
    let w = w.with_religion_rules(ReligionRules {
        faiths: ["sky", "leaf"]
            .map(|id| {
                (
                    id.into(),
                    Faith {
                        group: id.into(),
                        ..Default::default()
                    },
                )
            })
            .into(),
        ..Default::default()
    });
    let boosted = modified(
        w.clone(),
        [
            (K::Missionaries, ModifierValue::Flat(Money::ONE)),
            (K::ReligiousUnity, ModifierValue::Permille(100)),
        ],
    );
    assert_eq!(
        boosted.missionaries("AAA").unwrap().0,
        w.missionaries("AAA").unwrap().0 + 1
    );
    assert_eq!(
        boosted.religious_unity_permille("AAA").unwrap(),
        w.religious_unity_permille("AAA").unwrap() + 100
    );
}

#[test]
fn d4_march_and_supply_use_the_same_army_rates() {
    let w = coast::realm();
    let army = Army {
        country_number: 1,
        home_province: 1,
        id: 1,
        country: "AAA".into(),
        province: 1,
        regiments: vec![Regiment::fresh(UnitKind::Infantry, 1000)],
        movement: None,
        battle_id: None,
        retreating: false,
        landing: None,
        retreat_shattered: None,
        exiled: false,
        retreat_previous: None,
        retreat_return: None,
        general: None,
    };
    let boosted = modified(
        w.clone(),
        [
            (K::MovementSpeed, ModifierValue::Permille(250)),
            (K::LandAttrition, ModifierValue::Permille(-200)),
        ],
    );
    let days = |w: &World| MilitaryRules::travel_days(10, w.army_march_speed(&army));
    assert_eq!((days(&w), days(&boosted)), (10, 8));
    let loss = |w: &World| {
        super::supply::scoped_regiment_loss(
            &army.regiments[0],
            10,
            1,
            Money::ZERO,
            w.attrition_rates(&army, 1, None),
        )
    };
    assert_eq!((loss(&w), loss(&boosted)), (50, 40));
}

#[test]
fn d4_local_prosperity_respects_the_state_feature() {
    let mut w = modified(
        coast::realm(),
        [(
            K::LocalProsperityGrowth,
            ModifierValue::Flat(Money::new(25, 2)),
        )],
    )
    .with_script_geography(
        [(
            1,
            script::ProvinceGeography {
                area: Some("bay".into()),
                ..Default::default()
            },
        )]
        .into(),
    )
    .with_opening_states();
    assert_eq!(w.state_prosperity("AAA", "bay"), None);
    let mut catalog = w.script_catalog().clone();
    catalog.celestial_rules.enabled = true;
    w = w.with_script_catalog(catalog);
    let before = w.state_prosperity("AAA", "bay").unwrap();
    w.settle_land_conditions(None);
    assert_eq!(
        w.state_prosperity("AAA", "bay"),
        Some(before + Money::new(25, 2))
    );
}

#[test]
fn inflation_regiment_ai_and_paid_contracts_use_the_same_price() {
    let date = coast::date();
    for (kind, key) in [
        (UnitKind::Cavalry, K::CavalryCost),
        (UnitKind::Artillery, K::ArtilleryCost),
    ] {
        let mut w = coast::realm();
        let mut army = CountryMilitary::from_shared(&w.military_rules().combat);
        army.artillery = Some(army.infantry.clone());
        w.country_mut("AAA").unwrap().military = Some(army);
        let mut rules = w.economy_rules().clone();
        rules.unit_cost_per_inflation.insert(key, 10);
        let mut w = w.with_economy_rules(rules);
        let cost = Money::new(11, 1);
        w.country_mut("AAA").unwrap().finances.refund(cost);
        let old = w.quote_recruitment("AAA", 1, kind, date).unwrap();
        w.country_mut("AAA").unwrap().finances.inflation = Money::TEN;
        assert_eq!(
            w.start_quoted_regiment("AAA", &old, date),
            Err(RecruitmentError::StaleQuote)
        );
        assert_eq!(w.country("AAA").unwrap().finances.treasury(), cost);
        assert!(w.recruitment_queue(1).is_empty());
        let mut budget = w.country_monthly_budget("AAA").unwrap();
        budget.tax = Money::ONE;
        for war in [false, true] {
            let choose = |w: &World| w.ai_regiment("AAA", 1, kind, date, || &budget, war);
            let mut short = w.clone();
            short
                .country_mut("AAA")
                .unwrap()
                .finances
                .spend(Money::new(1, 3));
            assert!(choose(&short).is_none());
            let fresh = choose(&w).unwrap();
            assert_eq!(fresh.cost, cost);
            assert_eq!(fresh.completes_on, old.completes_on);
        }
        w.start_recruitment("AAA", 1, kind, date).unwrap();
        assert_eq!(w.country("AAA").unwrap().finances.treasury(), Money::ZERO);
        let id = w.recruitment(1).unwrap().id();
        w.country_mut("AAA").unwrap().finances.inflation = Money::ZERO;
        assert_eq!(w.cancel_recruitment("AAA", 1, id, date).unwrap().cost, cost);
        assert_eq!(w.country("AAA").unwrap().finances.treasury(), cost);
        let discounted = modified(w, [(key, ModifierValue::Permille(-1200))]);
        assert_eq!(
            discounted.national_recruitment_cost("AAA", kind),
            Money::new(2, 1)
        );
    }
}

#[test]
fn inflation_ship_ai_keeps_two_quotes_in_cash_and_orders_keep_their_terms() {
    let date = GameDate::new(1450, 1, 1).unwrap();
    for (kind, key) in [
        (ShipKind::Light, K::LightShipCost),
        (ShipKind::Heavy, K::HeavyShipCost),
        (ShipKind::Transport, K::TransportCost),
        (ShipKind::Galley, K::GalleyCost),
    ] {
        let base = coast::maritime(coast::realm());
        let mut ships = (*base.naval_rules).clone();
        let mut model = ships.ships.remove("light").unwrap();
        model.kind = kind;
        model.id = kind.id().into();
        model.cost = Money::TEN;
        ships.ships = [(model.id.clone(), model)].into();
        let mut economy = base.economy_rules().clone();
        economy.unit_cost_per_inflation.insert(key, 10);
        let mut w = modified(
            base.with_naval_rules(ships).with_economy_rules(economy),
            [
                (key, ModifierValue::Permille(-200)),
                (K::GlobalShipCost, ModifierValue::Permille(-100)),
            ],
        );
        w.country_mut("AAA")
            .unwrap()
            .finances
            .refund(Money::from(16));
        let quote = |w: &World| w.quote_ship("AAA", 1, kind, date).unwrap();
        let old = quote(&w);
        assert_eq!(old.cost, Money::from(7));
        w.country_mut("AAA").unwrap().finances.inflation = Money::TEN;
        let fresh = quote(&w);
        assert_eq!(fresh.cost, Money::from(8));
        assert_eq!(old.task, fresh.task);
        let mut short = w.clone();
        short
            .country_mut("AAA")
            .unwrap()
            .finances
            .spend(Money::new(1, 3));
        short.direct_naval_ai(&[], date);
        assert!(short.ship_queue(1).is_empty());
        w.direct_naval_ai(&[], date);
        assert_eq!(w.country("AAA").unwrap().finances.treasury(), fresh.cost);
        assert_eq!(w.ship_queue(1)[0].task, fresh.task);
        w.country_mut("AAA").unwrap().finances.inflation = Money::ZERO;
        assert_eq!(quote(&w).cost, old.cost);
        assert_eq!(w.ship_queue(1)[0].task, fresh.task);
        let free = modified(w, [(key, ModifierValue::Permille(-1200))]);
        assert_eq!(quote(&free).cost, Money::ZERO);
    }
}
