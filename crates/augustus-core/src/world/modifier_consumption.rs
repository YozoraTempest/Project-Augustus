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
            w.attrition_rates(&army, 1),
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
