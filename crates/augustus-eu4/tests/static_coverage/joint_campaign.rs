// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{
    Command, DevelopmentKind, GameDate, SavedGame, Simulation, UnitKind::Infantry, World,
};
use serde_json::{Value, json};
use std::sync::LazyLock;

static CAMPAIGN: LazyLock<OpeningWorld> = LazyLock::new(campaign);

fn campaign() -> OpeningWorld {
    campaign_with(&[])
}

fn campaign_with(extra: &[ContentLayer]) -> OpeningWorld {
    let (mut land, _dir) = layer("Mandate of Heaven", &[
        ("map/area.txt", "delta = { 1 2 3 } coast = { 4 5 6 }"),
        ("history/provinces/2 - Lark.txt", "owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed wall = yes"),
        ("history/provinces/3 - Gale.txt", "owner = FRA controller = ENG add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed"),
        ("common/buildings/wall.txt", "wall = { cost = 10 time = 1 modifier = { fort_level = 1 } }"),
        ("common/mercenary_companies/reed.txt", "reed = { min_size = 4 cost_modifier = 0.75 }"),
        ("common/defines/land.lua", "NDefines.NMilitary.CONTROL_DEVASTATION_IMPACT = -60"),
        ("common/static_modifiers/ports.txt", "
          base_values = { embracement_cost = -0.2 }
          inflation = { infantry_cost = 0.01 light_ship_cost = 0.01 mercenary_cost = 0.01 embracement_cost = 0.01 fort_maintenance_modifier = 0.01 }
          war_exhaustion = { global_regiment_recruit_speed = 0.05 global_ship_recruit_speed = 0.05 core_creation = 0.02 siege_ability = -0.01 }
          occupied = { local_institution_spread = -0.125 }
          under_siege = { local_institution_spread = -0.25 }
          devastation = { local_institution_spread = -2 local_development_cost = 0.4 supply_limit_modifier = -0.5 local_hostile_movement_speed = -0.25 local_friendly_movement_speed = -0.4 }
          prosperity = { local_development_cost = -0.1 local_autonomy = -0.05 }"),
        ("common/institutions/press.txt", "press = {
           history = { is_year = 1400 province_id = 4 }
           can_embrace = { always = yes }
           bonus = { mercenary_cost = -0.1 }
           embracement_speed = { modifier = { factor = 12.011 any_neighbor_province = { press = 100 } } }
        }"),
        ("decisions/press.txt", "country_decisions = {
          damage = { ai_will_do = { factor = 0 } effect = { add_adm_power = 300 3 = { add_devastation = 25 add_institution_embracement = { which = press value = 99.874 } } } }
          prices = { ai_will_do = { factor = 0 } effect = { add_inflation = 10 add_treasury = 500 } }
          strain = { ai_will_do = { factor = 0 } effect = { add_war_exhaustion = 5 } }
          relief = { ai_will_do = { factor = 0 } effect = { add_war_exhaustion = -5 add_inflation = -10 } }
          fail = { ai_will_do = { factor = 0 } effect = { add_inflation = 7 add_war_exhaustion = 5 3 = { add_devastation = 25 add_institution_embracement = { which = press value = 1 } } change_tag = ENG } }
        }"),
    ]);
    land.kind = LayerKind::Dlc;
    opening(&stack(&[&[land], extra].concat())).unwrap()
}

fn act(name: &str) -> Command {
    Command::EnactDecision {
        country: "FRA".into(),
        decision_id: name.into(),
    }
}

fn buy() -> Command {
    Command::EmbraceInstitution {
        country: "FRA".into(),
        institution: "press".into(),
    }
}

fn cash(w: &World) -> Money {
    w.country("FRA").unwrap().finances.treasury()
}

fn save(w: &World, s: &Simulation) -> Value {
    serde_json::to_value(SavedGame::capture(w, s, "FRA")).unwrap()
}

fn growth(w: &World, date: GameDate) -> u32 {
    w.institution_monthly_growth(3, "press", date)
}

#[test]
fn relief_precedes_the_next_frontier_and_only_uncovered_land_is_billed() {
    let start = CAMPAIGN.start_date();
    let initial = CAMPAIGN.state().clone();
    let mut w = initial.clone();
    let mut s = Simulation::new(start);
    for d in ["prices", "damage"] {
        w.execute(act(d), start).unwrap();
    }
    assert_eq!(growth(&w, start), 500);
    w.declare_war("ENG", "FRA", start).unwrap();
    assert_eq!(growth(&w, start), 375);
    let army = w
        .armies()
        .values()
        .find(|a| a.country == "FRA")
        .unwrap()
        .id();
    let days = w
        .quote_movement("FRA", army, 3, start)
        .unwrap()
        .days_remaining(start);
    assert!(days < 20, "arrival after {days} days");
    w.move_army("FRA", army, 3, start).unwrap();
    s.advance_days(&mut w, days - 1, None);
    assert_eq!(growth(&w, s.clock().date()), 375);
    s.advance_days(&mut w, 1, None);
    assert!(w.province(3).unwrap().under_siege());
    assert_eq!(growth(&w, s.clock().date()), 125);
    s.advance_days(&mut w, 20 - days, None);
    assert_eq!(w.institutions().progress(3, "press"), 99999);
    assert_eq!(
        w.quote_embrace_institution("FRA", "press", s.clock().date()),
        Err(augustus_core::InstitutionError::Threshold)
    );
    let before = save(&w, &s);
    assert!(w.execute(act("fail"), s.clock().date()).is_err());
    assert_eq!(save(&w, &s), before);
    let mut loaded = serde_json::from_value::<SavedGame>(before)
        .unwrap()
        .restore(&initial)
        .unwrap();
    for (world, sim) in [
        (&mut w, &mut s),
        (&mut loaded.world, &mut loaded.simulation),
    ] {
        for _ in 0..30 {
            if !world.province(3).unwrap().under_siege() {
                break;
            }
            sim.advance_days(world, 1, None);
        }
        let now = sim.clock().date();
        assert_eq!(
            world.province(3).unwrap().controller.as_deref(),
            Some("FRA")
        );
        assert_eq!(growth(world, now), 500);
        let mut paid = world.clone();
        assert_eq!(
            paid.development_institution_gain(3),
            Some(("press".into(), 1))
        );
        let adm = paid.country("FRA").unwrap().monarch_power.adm;
        let cost = paid
            .quote_develop_province("FRA", 3, DevelopmentKind::Tax)
            .unwrap();
        paid.execute(
            Command::DevelopProvince {
                country: "FRA".into(),
                province: 3,
                kind: DevelopmentKind::Tax,
            },
            now,
        )
        .unwrap();
        assert_eq!(paid.country("FRA").unwrap().monarch_power.adm, adm - cost);
        assert_eq!(paid.institutions().progress(3, "press"), 100000);
        assert!(!paid.institutions().embraced("FRA", "press"));
        assert_eq!(now.month(), 12);
        let january = start.checked_add_days(51).unwrap();
        sim.advance_days(world, now.days_until(january) as u32, None);
        assert_eq!(sim.clock().date(), january);
        let now = sim.clock().date();
        assert_eq!(world.province_devastation(3), Some(Money::from(20)));
        assert_eq!(world.institutions().progress(3, "press"), 100000);
        assert_eq!(world.institutions().progress(2, "press"), 0);
        let cost = world
            .quote_embrace_institution("FRA", "press", now)
            .unwrap();
        assert_eq!(cost, Money::new(855, 1));
        let contract = world.quote_mercenary("FRA", "reed", 2, now).unwrap();
        assert_eq!(
            contract.cost,
            paid.quote_mercenary("FRA", "reed", 2, now).unwrap().cost
        );
        let old = cash(world);
        world.execute(buy(), now).unwrap();
        assert!(world.execute(buy(), now).is_err());
        assert_eq!(cash(world), old - cost);
        let discounted = world.quote_mercenary("FRA", "reed", 2, now).unwrap();
        assert_eq!(discounted.cost * Money::new(11, 1), contract.cost);
        assert_eq!(discounted.monthly, contract.monthly);
        assert!(world.hire_mercenary("FRA", &contract, now).is_err());
        sim.advance_days(world, 31, None);
        assert_eq!(world.institutions().progress(2, "press"), 1000);
    }
    assert_eq!(save(&w, &s), save(&loaded.world, &loaded.simulation));
}

#[test]
fn peace_ai_uses_the_same_post_recovery_price_down_to_the_last_milli() {
    let date = CAMPAIGN.start_date();
    let initial = CAMPAIGN.state().clone();
    let mut w = initial.clone();
    let mut s = Simulation::new(date);
    for d in ["prices", "damage"] {
        w.execute(act(d), date).unwrap();
    }
    // The mini scenario otherwise awards the AI 25 gold before it considers embracing.
    w.execute(act("ratify_charter"), date).unwrap();
    s.advance_days(&mut w, 19, None);
    let mut tomorrow = w.clone();
    let mut next = s.clone();
    next.advance_days(&mut tomorrow, 1, None);
    let bill = tomorrow
        .quote_embrace_institution("FRA", "press", next.clock().date())
        .unwrap();
    assert_eq!(bill, Money::new(855, 1));
    let income = cash(&tomorrow) - cash(&w);
    assert!(income > Money::ZERO);
    for short in [Money::new(1, 3), Money::ZERO] {
        let mut v = save(&w, &s);
        let fra = v["countries"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|c| c["tag"] == "FRA")
            .unwrap();
        fra["finances"]["treasury"] = json!(bill - income - short);
        let mut ai = serde_json::from_value::<SavedGame>(v)
            .unwrap()
            .restore(&initial)
            .unwrap();
        assert_eq!(cash(&ai.world), bill - income - short);
        ai.simulation.advance_days(&mut ai.world, 1, Some("ENG"));
        // Count any infantry bought after the embrace decision at the actual refundable price.
        let mut recruiting = Money::ZERO;
        for (&id, queue) in ai.world.recruitments() {
            for order in queue.iter().filter(|r| r.country == "FRA") {
                recruiting += ai
                    .world
                    .quote_cancel_recruitment("FRA", id, order.id(), next.clock().date())
                    .unwrap()
                    .cost;
            }
        }
        assert_eq!(
            ai.world.institutions().embraced("FRA", "press"),
            short.is_zero()
        );
        assert_eq!(
            cash(&ai.world) + recruiting,
            if short.is_zero() {
                Money::ZERO
            } else {
                bill - short
            }
        );
    }
}

#[test]
fn paid_orders_keep_their_own_terms_after_wartime_relief() {
    use augustus_core::{NavalRules, ShipDefinition, ShipKind::Light};
    let (port, _dir) = layer(
        "frontier",
        &[
            (
                "history/provinces/2 - Lark.txt",
                "owner = FRA controller = FRA base_tax = 8 base_production = 6 base_manpower = 6 trade_goods = reed wall = yes",
            ),
            (
                "common/defines/frontier.lua",
                "NDefines.NCountry.MONTHS_TO_CORE = 40
           NDefines.NCountry.MONTHS_TO_CORE_MINIMUM = 25
           NDefines.NCountry.MONTHS_TO_CORE_MAXIMUM = 48",
            ),
        ],
    );
    let game = campaign_with(&[port]);
    let date = game.start_date();
    let initial = game.into_world().with_naval_rules(NavalRules {
        ports: [(2, 5)].into(),
        sailors_per_development: 100,
        recovery_months: 10,
        ships: [(
            "cutter".into(),
            ShipDefinition {
                id: "cutter".into(),
                kind: Light,
                dip_tech: 0,
                cost: Money::TEN,
                days: 40,
                sailors: 50,
                speed: Money::ONE,
                annual_maintenance: Money::ZERO,
                hull: 100,
                cannons: 10,
                trade_power: Money::ZERO,
            },
        )]
        .into(),
        ..Default::default()
    });
    let mut w = initial.clone();
    w.declare_war("ENG", "FRA", date).unwrap();
    let merc = |w: &World| w.quote_mercenary("FRA", "reed", 2, date).unwrap();
    let ship = |w: &World| w.quote_ship("FRA", 2, Light, date).unwrap();
    let wall = |w: &World| w.province_monthly_fort_maintenance(2).unwrap();
    w.execute(act("damage"), date).unwrap();
    let core = w.quote_coring("FRA", 2, date).unwrap();
    assert_eq!(core.paid_adm, 200);
    assert_eq!(core.task.completes_on, date.checked_add_months(40).unwrap());
    let company = merc(&w);
    let original = wall(&w);
    w.execute(act("prices"), date).unwrap();
    assert_eq!(w.quote_coring("FRA", 2, date).unwrap(), core);
    let fresh = merc(&w);
    assert_eq!(fresh.cost, company.cost * Money::new(11, 1));
    assert_eq!(fresh.monthly, company.monthly);
    assert_eq!(wall(&w), original * Money::new(11, 1));
    assert!(w.hire_mercenary("FRA", &company, date).is_err());
    let early = w.quote_recruitment("FRA", 1, Infantry, date).unwrap();
    assert_eq!(ship(&w).cost, Money::from(11));
    assert_eq!(ship(&w).task.progress(date).total_days, 40);
    w.execute(act("strain"), date).unwrap();
    assert_eq!(merc(&w), fresh);
    let project = w.quote_coring("FRA", 2, date).unwrap();
    assert_eq!(project.paid_adm, 220);
    assert_eq!(
        project.task.completes_on,
        date.checked_add_months(44).unwrap()
    );
    w.start_coring("FRA", 2, date).unwrap();
    assert_eq!(
        w.siege_context(Some("FRA"), 3, 0).siege_ability_permille,
        -50
    );
    assert_eq!(w.siege_context(Some("ENG"), 3, 0).siege_ability_permille, 0);
    let late = ship(&w);
    assert_eq!(late.task.progress(date).total_days, 50);
    assert_eq!(late.cost, Money::from(11));
    assert_eq!(w.recruitment_terms(1, Infantry), (early.cost, 30));
    let start = cash(&w);
    assert!(w.start_quoted_regiment("FRA", &early, date).is_err());
    let id = w.hire_mercenary("FRA", &fresh, date).unwrap();
    w.start_recruitment("FRA", 1, Infantry, date).unwrap();
    w.execute(
        Command::BuildShip {
            country: "FRA".into(),
            province: 2,
            kind: Light,
        },
        date,
    )
    .unwrap();
    assert_eq!(cash(&w), start - early.cost - fresh.cost - late.cost);
    w.execute(act("relief"), date).unwrap();
    assert_eq!(wall(&w), original);
    w.set_country_fort_mothballed("FRA", 2, true).unwrap();
    assert_eq!(wall(&w), original / Money::TWO);
    let regiment = w.recruitment(1).unwrap().id();
    let mut cancel = w.clone();
    let old = cash(&cancel);
    cancel.cancel_recruitment("FRA", 1, regiment, date).unwrap();
    assert_eq!(cash(&cancel) - old, early.cost);
    assert!(cancel.cancel_recruitment("FRA", 1, regiment, date).is_err());
    let mut restored = SavedGame::capture(&w, &Simulation::new(date), "FRA")
        .restore(&initial)
        .unwrap();
    restored
        .simulation
        .advance_days(&mut restored.world, 20, None);
    let w = &restored.world;
    assert_eq!(w.capture_mercenaries().contracts[&id].quote, fresh);
    assert_eq!(
        w.recruitment(1).unwrap().completes_on,
        date.checked_add_days(30).unwrap()
    );
    assert_eq!(w.ship_queue(2)[0].task, late.task);
    assert_eq!(w.province(2).unwrap().coring.as_ref(), Some(&project));
}

#[test]
fn joint_sources_are_unique_on_the_owner_and_private_across_seats() {
    use ModifierKey::*;
    use ModifierSource::{
        Devastation, Inflation, Occupied, Prosperity, UnderSiege, WarExhaustion as Exhaustion,
    };
    use augustus_core::sync::{SeatFrame, SeatSyncTarget};
    let date = CAMPAIGN.start_date();
    let initial = CAMPAIGN.state().clone();
    let mut v = save(&initial, &Simulation::new(date));
    v["land_conditions"]["states"]["FRA"]["delta"] = json!("100");
    let mut loaded = serde_json::from_value::<SavedGame>(v)
        .unwrap()
        .restore(&initial)
        .unwrap();
    let w = &mut loaded.world;
    w.declare_war("ENG", "FRA", date).unwrap();
    for d in ["prices", "strain", "damage"] {
        w.execute(act(d), date).unwrap();
    }
    let army = w
        .armies()
        .values()
        .find(|a| a.country == "FRA")
        .unwrap()
        .id();
    let days = w
        .quote_movement("FRA", army, 3, date)
        .unwrap()
        .days_remaining(date);
    w.move_army("FRA", army, 3, date).unwrap();
    loaded.simulation.advance_days(w, days, None);
    let now = loaded.simulation.clock().date();
    let frame = || SeatFrame {
        date: now,
        humans: &["FRA", "ENG"],
        events: &[],
    };
    let seat =
        |tag: &str| w.extract_seat_baseline(SeatSyncTarget::Country(tag.into()), &[2; 7], frame());
    let (base, mut own) = seat("FRA");
    let (foreign, mut other) = seat("ENG");
    assert!(
        foreign
            .initial
            .extensions()
            .is_none_or(|e| !e.devastation_units.contains_key(&3)
                && !e.prosperous_goods.contains_key(&3)
                && !e.mercenary_quote_version.contains_key("FRA"))
    );
    let mut mirror = initial.clone();
    mirror
        .apply_authoritative_baseline(&initial, &base)
        .unwrap();
    for state in [&*w, &mirror] {
        for (key, source, amount) in [
            (MercenaryCost, Inflation, 100),
            (EmbracementCost, Inflation, 100),
            (FortMaintenanceModifier, Inflation, 100),
            (GlobalRegimentRecruitSpeed, Exhaustion, 250),
            (GlobalShipRecruitSpeed, Exhaustion, 250),
            (CoreCreationCost, Exhaustion, 100),
            (SiegeAbility, Exhaustion, -50),
        ] {
            let detail = state.country_modifier_breakdown("FRA", key).unwrap();
            assert_eq!(
                detail
                    .entries
                    .iter()
                    .filter(|e| e.source == source)
                    .map(|e| e.value)
                    .collect::<Vec<_>>(),
                [ModifierValue::Permille(amount)],
                "{key:?}"
            );
        }
        for (key, source, value) in [
            (
                LocalInstitutionSpread,
                Occupied,
                ModifierValue::Permille(-125),
            ),
            (
                LocalInstitutionSpread,
                UnderSiege,
                ModifierValue::Permille(-250),
            ),
            (
                LocalInstitutionSpread,
                Devastation,
                ModifierValue::Permille(-500),
            ),
            (
                LocalDevelopmentCost,
                Devastation,
                ModifierValue::Permille(100),
            ),
            (
                SupplyLimitModifier,
                Devastation,
                ModifierValue::Permille(-125),
            ),
            (
                LocalHostileMovementSpeed,
                Devastation,
                ModifierValue::Permille(-62),
            ),
            (
                LocalFriendlyMovementSpeed,
                Devastation,
                ModifierValue::Permille(-100),
            ),
            (
                LocalDevelopmentCost,
                Prosperity,
                ModifierValue::Permille(-100),
            ),
            (
                MonthlyAutonomyChange,
                Prosperity,
                ModifierValue::Flat(Money::new(-5, 2)),
            ),
        ] {
            let detail = state.province_modifier_breakdown(3, key).unwrap();
            assert_eq!(
                detail
                    .entries
                    .iter()
                    .filter(|e| e.source == source)
                    .map(|e| e.value)
                    .collect::<Vec<_>>(),
                [value],
                "{key:?}"
            );
        }
        assert_eq!(growth(state, now), 125);
    }
    w.take_change_log();
    w.execute(act("relief"), now).unwrap();
    let update = w.extract_seat_delta(&mut own, frame(), w.change_log(), None);
    let hidden = w.extract_seat_delta(&mut other, frame(), w.change_log(), None);
    assert!(
        hidden
            .extensions()
            .is_none_or(|e| !e.mercenary_quote_version.contains_key("FRA"))
    );
    mirror.apply_authoritative_patch(&initial, &update).unwrap();
    for state in [&*w, &mirror] {
        assert_eq!(growth(state, now), 125);
        assert_eq!(
            state.recruitment_terms(1, Infantry),
            initial.recruitment_terms(1, Infantry)
        );
        assert_eq!(
            state.quote_mercenary("FRA", "reed", 2, now).unwrap().cost,
            initial.quote_mercenary("FRA", "reed", 2, now).unwrap().cost
        );
    }
}

#[test]
fn parallel_campaign_replays_preserve_the_entire_month_end_save() {
    use augustus_engine::compute::{BatchSize, map_batch};
    let start = CAMPAIGN.start_date();
    let initial = CAMPAIGN.state().clone();
    let mut w = initial.clone();
    for id in ["prices", "strain", "damage"] {
        w.execute(act(id), start).unwrap();
    }
    w.declare_war("ENG", "FRA", start).unwrap();
    let mut sim = Simulation::new(start);
    sim.advance_days(&mut w, 19, None);
    let saved = SavedGame::capture(&w, &sim, "FRA");
    let replay = |days: &u32| {
        let mut restored = saved.clone().restore(&initial).unwrap();
        restored
            .simulation
            .advance_days(&mut restored.world, *days, None);
        save(&restored.world, &restored.simulation)
    };
    let durations = [1, 32, 63, 91];
    let serial = map_batch(&durations, usize::MAX, BatchSize::Ordinary, replay);
    let parallel = map_batch(&durations, 1, BatchSize::Ordinary, replay);
    assert_eq!(serial, parallel);
}
