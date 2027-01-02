// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::world::trade::test_fixtures::military_rules;
use crate::{
    Country, DiplomacyState, FaithGroupDef, FaithSwitchState, Province, ProvinceKind, SubjectKind,
    script::ScriptCatalog,
};

fn opening() -> GameDate {
    GameDate::new(1500, 1, 31).unwrap()
}

fn world() -> World {
    let mut catalog = ScriptCatalog::default();
    let rules = &mut catalog.faith_rules;
    for religion in ["sun", "moon", "stars"] {
        let group = if religion == "stars" { "closed" } else { "sky" };
        rules.groups.insert(
            group.into(),
            FaithGroupDef {
                id: group.into(),
                defender_of_faith: Some(group == "sky"),
                ..Default::default()
            },
        );
        rules.features.insert(
            religion.into(),
            FaithFeatures {
                religion: religion.into(),
                group: group.into(),
                ..Default::default()
            },
        );
    }
    rules
        .features
        .get_mut("sun")
        .unwrap()
        .switches
        .insert(FaithResourceKind::Fervor, FaithSwitchState::Yes);
    rules.params.fervor.max_micro = Some(100_000_000);
    let defender = rules.defender_of_faith.get_or_insert_default();
    defender.cost = Money::from(23);
    defender.protection_months = 1;
    for (index, tier) in defender.tiers.iter_mut().enumerate() {
        tier.level = index as u8 + 1;
        tier.id = format!("rank_{}", tier.level);
        tier.range_from = [0, 5, 10, 20, 50][index];
        tier.range_to = [5, 10, 20, 50].get(index).copied();
        tier.modifiers.push((
            ModifierKey::YearlyPrestige,
            ModifierValue::Flat(Money::from(tier.level)),
        ));
    }
    defender.tiers[0].modifiers.push((
        ModifierKey::MonthlyFervorIncrease,
        ModifierValue::Flat(Money::ONE),
    ));
    defender.tiers[4]
        .same_faith_modifiers
        .push((ModifierKey::LandMoraleModifier, ModifierValue::Permille(20)));
    let mut provinces = std::collections::BTreeMap::new();
    let mut countries = Vec::new();
    for i in 1..=53 {
        let tag = format!("A{i:02}");
        let mut country = Country::new(&tag);
        country.religion = Some(
            match i {
                5..=50 => "moon",
                52 => "stars",
                _ => "sun",
            }
            .into(),
        );
        country
            .finances
            .refund(Money::from(if i == 4 { 22 } else { 46 }));
        country.prestige_milli = if i == 2 { 1001 } else { 1000 };
        if i <= 52 {
            country.capital = Some(i);
            let mut province = Province::new(ProvinceKind::Land);
            province.owner = Some(tag);
            province.development.tax = Some(1);
            province.development.production = Some(1);
            province.development.manpower = Some(1);
            provinces.insert(i, province);
        }
        countries.push(country);
    }
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject("A01", "A51", SubjectKind::Vassal);
    let mut world = World::new(countries, provinces, 1..=52, [], military_rules(), [])
        .unwrap()
        .with_diplomacy(diplomacy)
        .with_script_catalog(catalog);
    world.initialize_religions(opening());
    world
}

fn prestige(world: &World, tag: &str) -> Money {
    world
        .country_modifier_breakdown(tag, ModifierKey::YearlyPrestige)
        .unwrap()
        .flat_total
}

#[test]
fn defender_tiers_follow_state_religion_land_and_independence() {
    let mut w = world();
    let date = opening();
    assert_eq!(w.defender_tier_for_religion("sun"), None);
    let mut catalog = w.script_catalog().clone();
    let id = "defender_of_faith";
    catalog.country_power_modifiers.insert(id.into());
    catalog
        .country_power_bases
        .insert(id.into(), crate::script::CountryPowerBasis::DefenderOfFaith);
    catalog.modifiers.insert(
        id.into(),
        crate::script::ModifierDef {
            id: id.into(),
            values: Default::default(),
            unsupported_keys: vec![],
            invalid_keys: vec![],
            power_values: vec![crate::PowerModifierValue {
                power_id: "wisdom".into(),
                kind: crate::PowerModifierValueKind::Monthly,
                amount: 250_000,
            }],
        },
    );
    let mut ordinary = w.clone().with_script_catalog(catalog.clone());
    ordinary.claim_defender_of_faith("A01", date).unwrap();
    assert_eq!(
        ordinary.country_power_inputs("A01", "wisdom", date).count(),
        1
    );
    assert_eq!(
        ordinary.country_power_inputs("A02", "wisdom", date).count(),
        0
    );
    catalog.enabled_dlcs.insert("Emperor".into());
    w = w.with_script_catalog(catalog);
    assert_eq!(w.defender_tier_for_religion("stars"), None);
    assert_eq!(w.defender_tier_for_religion("sun"), Some(1));
    assert_eq!(w.defender_of_faith_tier("A01"), Ok(None));
    w.claim_defender_of_faith("A01", date).unwrap();
    w.claim_defender_of_faith("A05", date).unwrap();
    assert_eq!(w.country_power_inputs("A01", "wisdom", date).count(), 0);
    assert_eq!(w.defender_of_faith_tier("A05"), Ok(Some(4)));
    assert_eq!(w.defender_of_faith_tier("A01"), Ok(Some(1)));
    let mut previous = 4;
    for (count, expected) in [(5, 2), (10, 3), (20, 4), (50, 5)] {
        for i in previous + 1..=count {
            w.change_state_religion(
                &format!("A{i:02}"),
                "sun",
                date,
                FaithChangeOrigin::Manual,
                None,
            )
            .unwrap();
        }
        previous = count;
        assert_eq!(w.defender_tier_for_religion("sun"), Some(expected));
        assert_eq!(w.defender_of_faith_tier("A01"), Ok(Some(expected)));
        assert_eq!(prestige(&w, "A01"), Money::from(expected));
    }
    let morale = |world: &World, tag| {
        world
            .country_modifier_breakdown(tag, ModifierKey::LandMoraleModifier)
            .unwrap()
            .permille_total
    };
    assert_eq!(morale(&w, "A01"), 20);
    assert_eq!(morale(&w, "A03"), 20);
    assert_eq!(prestige(&w, "A03"), Money::ZERO);
    w.transfer_debug_province(50, "A02", true, date, None);
    assert_eq!(w.defender_of_faith_tier("A01"), Ok(Some(4)));
    assert_eq!(morale(&w, "A03"), 0);
}

#[test]
fn defender_claim_respects_protection_and_removes_replaced_converted_and_landless_holders() {
    let mut w = world();
    let date = opening();
    let until = GameDate::new(1500, 2, 28).unwrap();
    let treasury = |world: &World, tag| world.country(tag).unwrap().finances.treasury();
    assert_eq!(w.is_defender_of_faith("A01"), Ok(false));
    assert_eq!(
        w.is_defender_of_faith("A52"),
        Err(DefenderError::NotAllowed)
    );
    assert_eq!(
        w.clone()
            .with_script_catalog(ScriptCatalog::default())
            .is_defender_of_faith("A01"),
        Err(DefenderError::MissingRules)
    );
    assert_eq!(
        w.claim_defender_of_faith("A51", date),
        Err(DefenderError::Subject)
    );
    assert_eq!(
        w.claim_defender_of_faith("A53", date),
        Err(DefenderError::Landless)
    );
    assert_eq!(
        w.claim_defender_of_faith("A04", date),
        Err(DefenderError::InsufficientFunds)
    );
    w.claim_defender_of_faith("A01", date).unwrap();
    assert_eq!(treasury(&w, "A01"), Money::from(23));
    assert_eq!(w.is_defender_of_faith("A01"), Ok(true));
    assert_eq!(w.is_defender_of_faith("A02"), Ok(false));
    assert_eq!(w.defender_of_faith_tier("A02"), Ok(None));
    assert_eq!(
        w.claim_defender_of_faith("A02", GameDate::new(1500, 2, 27).unwrap()),
        Err(DefenderError::Protected)
    );
    assert_eq!(
        w.claim_defender_of_faith("A03", until),
        Err(DefenderError::InsufficientPrestige)
    );
    assert_eq!(treasury(&w, "A02"), Money::from(46));
    w.claim_defender_of_faith("A02", until).unwrap();
    assert_eq!(w.is_defender_of_faith("A01"), Ok(false));
    assert_eq!(prestige(&w, "A01"), Money::ZERO);
    assert_eq!(prestige(&w, "A02"), Money::ONE);
    assert_eq!(
        w.defender_of_faith_holder("sun")
            .unwrap()
            .unwrap()
            .generation,
        2
    );
    w.change_state_religion("A02", "moon", until, FaithChangeOrigin::Manual, None)
        .unwrap();
    assert_eq!(w.defender_of_faith_holder("sun"), Ok(None));
    assert_eq!(w.is_defender_of_faith("A02"), Ok(false));
    assert_eq!(prestige(&w, "A02"), Money::ZERO);
    w.claim_defender_of_faith("A01", until).unwrap();
    w.transfer_debug_province(1, "A03", true, until, None);
    assert_eq!(w.defender_of_faith_holder("sun"), Ok(None));
    w.transfer_debug_province(1, "A01", true, until, None);
    assert_eq!(w.is_defender_of_faith("A01"), Ok(false));
    assert_eq!(
        w.capture_defender_of_faith()
            .terms
            .iter()
            .map(|t| t.lost_on)
            .collect::<Vec<_>>(),
        [Some(until); 3]
    );
}

#[test]
fn defender_term_ends_on_vassalization_even_if_released_same_month() {
    let mut w = world();
    let date = GameDate::new(1500, 2, 1).unwrap();
    w.claim_defender_of_faith("A01", opening()).unwrap();
    assert_eq!(w.is_defender_of_faith("A01"), Ok(true));
    assert_eq!(w.is_defender_of_faith("A53"), Ok(false));

    w.set_yesman(true);
    for action in [
        crate::DiplomaticAction::DemandVassalization,
        crate::DiplomaticAction::ReleaseSubject,
    ] {
        w.issue_diplomatic_action(("A02", "A01"), action, date, None, &[], None)
            .unwrap();
        assert_eq!(w.is_defender_of_faith("A01"), Ok(false));
        assert_eq!(
            w.refuse_defender_call("A01", date),
            Err(DefenderError::NotHolder)
        );
    }
    assert!(w.diplomacy().subject("A01").is_none());
    assert_eq!(w.capture_defender_of_faith().terms[0].lost_on, Some(date));
    assert_eq!(prestige(&w, "A01"), Money::ZERO);
}

#[test]
fn defender_history_restores_without_charging_and_rejects_conflicts_atomically() {
    let mut w = world();
    let date = opening();
    w.claim_defender_of_faith("A01", date).unwrap();
    let state = w.capture_defender_of_faith();
    let mut restored = world();
    restored
        .restore_defender_of_faith(state.clone(), date)
        .unwrap();
    assert_eq!(
        restored.country("A01").unwrap().finances.treasury(),
        Money::from(46)
    );
    assert_eq!(prestige(&restored, "A01"), Money::ONE);
    restored.settle_monthly_faith(date, None, None);
    let fervor = |tag| {
        restored
            .faith_resource(tag, FaithResourceKind::Fervor)
            .unwrap()
            .value_micro
    };
    assert_eq!((fervor("A01"), fervor("A02")), (1_000_000, 0));
    let mut conflict = state.clone();
    let mut other = conflict.terms[0].clone();
    other.generation = 2;
    other.holder = "A02".into();
    conflict.terms.push(other);
    assert!(restored.restore_defender_of_faith(conflict, date).is_err());
    let mut invalid = state.clone();
    invalid.terms[0].protected_until = date;
    assert!(restored.restore_defender_of_faith(invalid, date).is_err());
    assert_eq!(restored.capture_defender_of_faith(), state);
    restored
        .restore_defender_of_faith(Default::default(), date)
        .unwrap();
    assert_eq!(prestige(&restored, "A01"), Money::ZERO);
}

#[test]
fn only_a_live_defense_invitation_can_end_the_original_term() {
    use crate::{
        Command, DiplomaticOfferKind,
        script::{ModifierDef, ProvinceGeography},
    };
    let date = opening();
    let mut religions = ReligionRules::default();
    for id in ["sun", "moon", "stars"] {
        religions.faiths.insert(id.into(), crate::Faith::default());
    }
    let mut w = world()
        .with_religion_rules(religions)
        .with_age_rules(crate::world::trade::test_fixtures::age_rules(), date);
    let mut catalog = w.script_catalog().clone();
    let rules = catalog.faith_rules.defender_of_faith.as_mut().unwrap();
    rules.refusal_penalty_days = Some(30);
    rules.refusal_trust_milli = -15000;
    let id = FaithResourceRules::DEFENDER_REFUSAL;
    catalog.modifiers.insert(
        id.into(),
        ModifierDef {
            id: id.into(),
            values: [(
                ModifierKey::DiplomaticReputation,
                ModifierValue::Flat(-Money::ONE),
            )]
            .into(),
            power_values: vec![],
            unsupported_keys: vec![],
            invalid_keys: vec![],
        },
    );
    w = w.with_script_catalog(catalog).with_script_geography(
        [1, 2]
            .map(|p| {
                (
                    p,
                    ProvinceGeography {
                        continent: Some("west".into()),
                        ..Default::default()
                    },
                )
            })
            .into(),
    );
    w.claim_defender_of_faith("A01", date).unwrap();
    let declaration = Command::DeclareWar {
        attacker: "A05".into(),
        defender: "A02".into(),
    };
    let mut same = w.clone();
    same.execute_order(
        Command::DeclareWar {
            attacker: "A03".into(),
            defender: "A02".into(),
        },
        date,
        None,
        None,
        None,
        &["A01"],
    )
    .unwrap();
    assert!(same.diplomatic_inbox("A01", date).next().is_none());
    assert_eq!(same.is_defender_of_faith("A01"), Ok(true));
    let mut ai = w.clone();
    ai.execute(declaration.clone(), date).unwrap();
    assert!(ai.at_war("A01", "A05"));
    assert!(ai.diplomatic_inbox("A01", date).next().is_none());
    w.execute_order(declaration, date, None, None, None, &["A01"])
        .unwrap();
    assert!(!w.at_war("A01", "A05"));
    let offer = w.diplomatic_inbox("A01", date).next().unwrap();
    assert!(matches!(
        offer.kind,
        DiplomaticOfferKind::DefenderCall { generation: 1, .. }
    ));
    let offer_id = offer.id;
    let reply = |actor: &str, accept| Command::RespondDiplomaticOffer {
        actor: actor.into(),
        offer_id,
        accept,
    };
    assert!(w.execute(reply("A02", false), date).is_err());
    let saved = crate::SavedGame::capture(&w, &crate::Simulation::new(date), "A01");
    let mut accepted = saved.restore(&w).unwrap().world;
    accepted.execute(reply("A01", true), date).unwrap();
    assert!(accepted.at_war("A01", "A05"));
    assert_eq!(accepted.is_defender_of_faith("A01"), Ok(true));
    let mut ended = w.clone();
    ended.make_peace("A05", "A02", &[], date).unwrap();
    assert!(ended.execute(reply("A01", false), date).is_err());
    assert_eq!(ended.is_defender_of_faith("A01"), Ok(true));
    let mut expired = w.clone();
    expired.settle_diplomat_tasks(date.checked_add_months(1).unwrap(), None);
    assert!(expired.diplomatic_inbox("A01", date).next().is_none());
    assert_eq!(expired.is_defender_of_faith("A01"), Ok(true));
    let mut subject = w.clone();
    subject.set_yesman(true);
    subject
        .execute(
            Command::DiplomaticMission {
                actor: "A03".into(),
                target: "A01".into(),
                action: crate::DiplomaticAction::DemandVassalization,
            },
            date,
        )
        .unwrap();
    assert!(subject.diplomatic_inbox("A01", date).next().is_none());
    assert!(subject.execute(reply("A01", false), date).is_err());
    assert_eq!(
        subject
            .country_modifier_breakdown("A01", ModifierKey::DiplomaticReputation)
            .unwrap()
            .flat_total,
        Money::ZERO
    );
    let mut changed = w.clone();
    changed.refuse_defender_call("A01", date).unwrap();
    changed.claim_defender_of_faith("A01", date).unwrap();
    assert!(changed.execute(reply("A01", false), date).is_err());
    assert_eq!(changed.is_defender_of_faith("A01"), Ok(true));
    w.execute(reply("A01", false), date).unwrap();
    assert_eq!(w.is_defender_of_faith("A01"), Ok(false));
    assert_eq!(
        w.diplomacy().scripted_trust_delta_milli("A02", "A01"),
        -15000
    );
    assert_eq!(w.diplomacy().scripted_trust_delta_milli("A01", "A02"), 0);
    assert_eq!(
        w.country_modifier_breakdown("A01", ModifierKey::DiplomaticReputation)
            .unwrap()
            .flat_total,
        -Money::ONE
    );
    assert!(w.execute(reply("A01", false), date).is_err());
}
