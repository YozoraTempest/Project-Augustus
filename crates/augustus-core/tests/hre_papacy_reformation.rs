// SPDX-License-Identifier: GPL-3.0-only

mod common;
use augustus_core::{
    script::{EffectStmt, TriggerExpr as T},
    *,
};

fn date(y: i16, m: u8, d: u8) -> GameDate {
    GameDate::new(y, m, d).unwrap()
}

fn realm(ia: i32, occupied: &[u32]) -> World {
    let mut countries = vec![];
    let mut land = std::collections::BTreeMap::new();
    for (id, t) in [(1, "AAA"), (2, "BBB"), (3, "CCC"), (4, "OUT"), (5, "PAP")] {
        let mut c = Country::new(t);
        c.capital = Some(id);
        c.religion = Some("catholic".into());
        if matches!(t, "AAA" | "PAP") {
            c.monarch = Some(CourtPerson {
                name: "Rex".into(),
                adm: 3,
                dip: 3,
                mil: 3,
                dynasty: None,
                birth_date: Some(date(1400, 1, 1)),
                female: false,
            });
        }
        if t == "BBB" {
            c.legitimacy_milli = 100_000;
            c.prestige_milli = 100_000;
        } else {
            c.legitimacy_milli = 0;
        }
        let mut p = Province::new(ProvinceKind::Land);
        p.hre = id <= 3;
        p.owner = Some(t.into());
        p.controller = Some(if occupied.contains(&id) { "OUT" } else { t }.into());
        p.religion = c.religion.clone();
        p.development.tax = Some(10);
        p.development.production = Some(1);
        p.development.manpower = Some(1);
        p.cores.insert(t.into());
        countries.push(c);
        land.insert(id, p);
    }
    let mut rules = HreRules {
        reform_cost_milli: 50_000,
        reform_ia_acceptance: 1,
        ..Default::default()
    };
    rules.nodlc_reforms.push(HreReformDef {
        id: "peace".into(),
        disables_internal_wars: Some(true),
        emperor_modifiers: vec![(
            ModifierKey::GlobalTaxIncome,
            ModifierValue::Flat(Money::TEN),
        )],
        ..Default::default()
    });
    rules.nodlc_reforms.push(HreReformDef {
        id: "rival".into(),
        disabled_by: Some("peace".into()),
        ..Default::default()
    });
    let h = HreState {
        emperor: Some("AAA".into()),
        dominant_religion: "catholic".into(),
        electors: ["CCC".into()].into(),
        authority_milli: ia,
        ..Default::default()
    };
    World::new(countries, land, 1..=5, [], common::military_rules(), [])
        .unwrap()
        .with_hre(rules, h)
}
fn reform(t: &str, id: &str) -> Command {
    Command::EnactImperialReform {
        country: t.into(),
        reform_id: id.into(),
    }
}

#[test]
fn emperor_death_triggers_elector_reelection_and_foreign_attack_calls_emperor() {
    let rules = PapacyRules {
        papal_tag: "PAP".into(),
        religion: "catholic".into(),
        invest_step: 10,
        max_papal_influence_milli: 200_000,
        ..Default::default()
    };
    let mut state = PapacyState::default();
    state.papal_tag = "PAP".into();
    state.controller = Some("PAP".into());
    state.active_golden_bull = Some("former".into());
    state
        .countries
        .entry("CCC".into())
        .or_default()
        .influence_milli = 10_000;
    let mut w = realm(90_000, &[]).with_papacy(rules, state);
    w.execute(
        Command::InvestPapalInfluence {
            country: "CCC".into(),
        },
        date(1500, 1, 31),
    )
    .unwrap();
    assert_eq!(w.papacy().countries["CCC"].invested_influence, 10);
    assert_eq!(w.papacy().countries["CCC"].influence_milli, 0);
    let mut events = EventSink::for_commit();
    let mut sim = Simulation::new(date(1500, 1, 31));
    sim.advance_days_with_events(&mut w, 1, None, Some(&mut events));
    assert!(
        events
            .drain()
            .any(|e| matches!(e.kind,EventKind::MonarchDied{country,..} if country=="AAA"))
    );
    assert_eq!(w.hre().emperor.as_deref(), Some("BBB"));
    assert_eq!(w.papacy().controller.as_deref(), Some("CCC"));
    assert_eq!(w.papacy().countries["CCC"].invested_influence, 0);
    assert!(w.papacy().active_golden_bull.is_none());
    let now = sim.clock().date();
    assert!(w.clone().declare_war("AAA", "CCC", now).is_ok());
    w.execute(reform("BBB", "peace"), now).unwrap();
    assert_eq!(
        w.declare_war("AAA", "CCC", now),
        Err(WarError::ImperialInternalPeace)
    );
    let war = w.declare_war("OUT", "CCC", now).unwrap();
    assert_eq!(
        w.war(war).unwrap().defenders()["BBB"].role,
        WarRole::CoBelligerent
    );
}

#[test]
fn imperial_reform_and_dismantle_enforce_prerequisites_and_clear_empire() {
    let now = date(1499, 1, 1);
    assert!(matches!(
        realm(49_999, &[]).execute(reform("AAA", "peace"), now),
        Err(CommandError::Hre(HreError::InsufficientAuthority))
    ));
    let mut w = realm(100_000, &[1]);
    w.execute(reform("AAA", "peace"), now).unwrap();
    assert_eq!(w.hre().authority_milli, 50_000);
    assert_eq!(
        w.country_modifier_breakdown("AAA", ModifierKey::GlobalTaxIncome)
            .unwrap()
            .flat_total,
        Money::TEN
    );
    assert!(matches!(
        w.execute(reform("AAA", "rival"), now),
        Err(CommandError::Hre(HreError::ReformBranchLocked))
    ));
    let cmd = Command::DismantleHre {
        country: "OUT".into(),
    };
    w.declare_war("OUT", "CCC", now).unwrap();
    assert!(matches!(
        w.execute(cmd.clone(), now),
        Err(CommandError::Hre(HreError::CannotDismantle))
    ));
    assert!(w.province(3).unwrap().hre);
    let mut occupied = realm(100_000, &[1, 3]);
    occupied.declare_war("OUT", "CCC", now).unwrap();
    occupied.execute(cmd, now).unwrap();
    assert!(occupied.hre().dissolved && occupied.hre().emperor.is_none());
    assert!(occupied.province_entries().all(|(_, p)| !p.hre));
}

#[test]
fn reform_desire_enables_protestant_dynamically_and_scales_papal_influence_by_age() {
    let opening = date(1517, 10, 30);
    let mut religions = ReligionRules::default();
    religions.faiths.insert(
        "protestant".into(),
        Faith {
            enable_date: Some(date(1517, 10, 31)),
            ..Default::default()
        },
    );
    let mut ages = common::age_rules();
    ages.usher_in_months = 120;
    let mut next = ages.definitions[0].clone();
    next.id = "age_of_reformation".into();
    next.can_start = T::IsReligionEnabled("protestant".into());
    next.papacy_factor_permille = 500;
    ages.definitions.push(next);
    let mut rules = PapacyRules {
        papal_tag: "PAP".into(),
        religion: "catholic".into(),
        min_cardinal_dev: 10,
        yearly_influence_base_milli: 11_875,
        max_papal_influence_milli: 200_000,
        ..Default::default()
    };
    rules.actions.push(PapalActionDef {
        id: "investigate_heresy".into(),
        influence_cost: 0,
        curia_treasury_cost: 500,
        potential: T::IsPapalController,
        allow: T::Always(true),
        effect: vec![EffectStmt::AddReformDesire(-5000)],
        ai_will_do: Default::default(),
    });
    let mut w = realm(0, &[])
        .with_religion_rules(religions)
        .with_age_rules(ages, opening);
    let mut state = PapacyState::default();
    state.papal_tag = "PAP".into();
    state.controller = Some("PAP".into());
    state.curia_treasury = Money::from(500);
    state.reform_desire_milli = 99_999;
    w = w.with_papacy(rules, state);
    let mut sim = Simulation::new(opening);
    sim.advance_days(&mut w, 1, None);
    assert!(!w.enabled_religions().contains("protestant"));
    sim.advance_days(&mut w, 1, None);
    assert!(w.enabled_religions().contains("protestant"));
    assert_eq!(w.ages().transition_started_on, Some(date(1517, 11, 1)));
    let (&origin, faith) = w.papacy().reformation_centers.first_key_value().unwrap();
    assert_eq!(faith, "protestant");
    assert_eq!(w.province(origin).unwrap().religion.as_ref(), Some(faith));
    let influence = |w: &World| w.papacy().countries["BBB"].influence_milli;
    let first = influence(&w);
    assert!(first > 0);
    let desire = w.papacy().reform_desire_milli;
    w.execute(
        Command::TriggerPapalAction {
            country: "PAP".into(),
            action_id: "investigate_heresy".into(),
        },
        sim.clock().date(),
    )
    .unwrap();
    assert_eq!(w.papacy().curia_treasury, Money::ZERO);
    assert_eq!(w.papacy().reform_desire_milli, desire - 5000);
    let end = date(1527, 11, 1);
    sim.advance_days(&mut w, sim.clock().date().days_until(end) as u32, None);
    assert_eq!(w.ages().current_age, "age_of_reformation");
    let before = influence(&w);
    sim.advance_days(&mut w, 30, None);
    assert_eq!(influence(&w) - before, first / 2);
}
