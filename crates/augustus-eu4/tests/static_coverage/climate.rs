// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{
    Command, DevelopmentKind, SavedGame, Simulation, World,
    sync::{SeatFrame, SeatSyncTarget},
};

fn weather(extra: &str) -> OpeningWorld {
    scenario(extra, true)
}

fn scenario(extra: &str, dharma: bool) -> OpeningWorld {
    let map = include_str!("../../../../tests/fixtures/mini_eu4/map/default.map");
    let (layer, _root) = layer("seasons", &[

        ("map/default.map",&format!("{map}\nclimate = climate_mod.txt seasons = seasons_mod.txt")),
        ("map/area.txt","home = { 1 2 } wet = { 3 } outer = { 4 5 6 }"),
        ("map/region.txt","delta = { areas = { wet } monsoon = { 00.11.11 00.11.12 } monsoon = { 00.01.01 00.01.15 } }"),
        ("map/climate_mod.txt","tropical = { 3 } severe_winter = { 3 } mild_monsoon = { 1 3 }"),
        ("map/seasons_mod.txt","winter = { start_date = 00.01.01 end_date = 00.02.28 }"),
        ("common/static_modifiers/a.txt","tropical = { supply_limit_modifier = -0.3 local_hostile_attrition = 2 local_development_cost = 0.1 }
 severe_winter = { supply_limit_modifier = -0.4 local_hostile_attrition = 3 }
 mild_monsoon = { local_hostile_attrition = 0.5 local_friendly_movement_speed = -0.2 local_hostile_movement_speed = -0.5 }"),
        ("common/static_modifiers/z.txt",extra),
        ("decisions/weather.txt","country_decisions = { fund = { ai_will_do = { factor = 0 } effect = { add_adm_power = 200 } } }")
    ]);
    let (mut expansion, _dlc) = super::layer("Dharma", &[]);
    expansion.kind = LayerKind::Dlc;
    let mut layers = Vec::new();
    if dharma {
        layers.push(expansion);
    }
    layers.push(layer);
    opening(&stack(&layers)).unwrap()
}

#[test]
fn seasonal_routes_and_month_start_losses_use_distinct_dates() {
    let game = weather("");
    let d = game.start_date();
    let mut w = game.state().clone();
    let army = |w: &World, tag: &str| w.armies().values().find(|a| a.country == tag).unwrap().id();
    let eng = army(&w, "ENG");
    let dry = weather("mild_monsoon = { } tropical = { local_development_cost = 0 }");
    let price = |w: &World| {
        w.quote_develop_province("FRA", 3, DevelopmentKind::Tax)
            .unwrap()
    };
    assert_eq!(price(&w), price(dry.state()) + 5);
    let free = scenario("", false);
    assert_eq!(free.state().land_leg_days("FRA", 3, 20, Money::ONE), 20);
    assert_eq!(
        free.state().province_supply_limit(3),
        w.province_supply_limit(3)
    );
    let mut paid = w.clone();
    paid.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: "fund".into(),
        },
        d,
    )
    .unwrap();
    let adm = paid.country("FRA").unwrap().monarch_power.adm;
    paid.execute(
        Command::DevelopProvince {
            country: "FRA".into(),
            province: 3,
            kind: DevelopmentKind::Tax,
        },
        d,
    )
    .unwrap();
    assert_eq!(
        adm - paid.country("FRA").unwrap().monarch_power.adm,
        price(&w)
    );
    assert_eq!(w.land_leg_days("FRA", 1, 20, Money::ONE), 20);
    assert_eq!(w.land_leg_days("FRA", 3, 20, Money::ONE), 25);
    assert_eq!(dry.state().land_leg_days("FRA", 3, 20, Money::ONE), 20);
    assert_eq!(w.land_leg_days("ENG", 3, 20, Money::ONE), 20);
    w.declare_war("ENG", "FRA", d).unwrap();
    assert_eq!(w.land_leg_days("ENG", 3, 20, Money::ONE), 40);
    let march = w
        .quote_movement("ENG", eng, 3, d)
        .unwrap()
        .days_remaining(d);
    assert_eq!(march, 48);
    w.move_army("ENG", eng, 3, d).unwrap();
    let mut sim = Simulation::new(d);
    sim.advance_days(&mut w, 2, None);
    assert_eq!(w.land_leg_days("ENG", 3, 20, Money::ONE), 20);
    let mut resumed = SavedGame::capture(&w, &sim, "ENG")
        .restore(game.state())
        .unwrap();
    resumed
        .simulation
        .advance_days(&mut resumed.world, march - 3, None);
    assert_ne!(resumed.world.armies()[&eng].province, 3);
    resumed.simulation.advance_days(&mut resumed.world, 1, None);
    assert_eq!(resumed.world.armies()[&eng].province, 3);
    let w = &mut resumed.world;
    let now = resumed.simulation.clock().date();
    let forecast = w.supply_forecast(eng, now).unwrap();
    use augustus_core::lockstep::{Host, Seat};
    let host = Host::new(
        w,
        1,
        [(
            1,
            Seat {
                country: "ENG".into(),
                peer: Some(1),
            },
        )]
        .into(),
        false,
        8,
    )
    .unwrap();
    let (replica, _, _) = host
        .checkpoint(w, &resumed.simulation)
        .unwrap()
        .restore(game.state(), 8)
        .unwrap();
    assert_eq!(replica.supply_forecast(eng, now), Some(forecast));
    let men = w.armies()[&eng].strength();
    let refill = w.army_reinforcement(eng, now).unwrap().men;
    eprintln!(
        "march {march}, men {men}, supply {:?} -> {forecast:?}, refill {refill}",
        w.province_supply_limit(3)
    );
    assert!(forecast.supply_limit < w.province_supply_limit(3).unwrap());
    assert_eq!(u64::from(forecast.loss), men * 55 / 1000);
    resumed
        .simulation
        .advance_days(w, now.days_until(forecast.on) as u32, None);
    assert_eq!(
        w.armies()[&eng].strength(),
        men - u64::from(forecast.loss) + refill
    );
    assert_eq!(w.province_supply_limit(3), Some(forecast.supply_limit));
}

#[test]
fn season_boundaries_follow_received_dates_after_switching_seats() {
    let game = weather("");
    let mut w = game.state().clone();
    let mut sim = Simulation::new(game.start_date());
    let frame = |date| SeatFrame {
        date,
        humans: &["FRA", "ENG"],
        events: &[],
    };
    let mut mirror = w.clone();
    for (tag, days, rate, speed) in [
        ("FRA", 51, -700, 25),
        ("ENG", 15, -700, 20),
        ("FRA", 44, -300, 20),
    ] {
        let (base, mut cursor) = w.extract_seat_baseline(
            SeatSyncTarget::Country(tag.into()),
            &w.visibility_for(Some(tag)),
            frame(sim.clock().date()),
        );
        mirror
            .apply_authoritative_baseline(game.state(), &base)
            .unwrap();
        let supply = |w: &World| {
            w.province_modifier_breakdown(3, ModifierKey::SupplyLimitModifier)
                .unwrap()
                .permille_total
        };
        assert_eq!(supply(&mirror), supply(&w));
        w.take_change_log();
        sim.advance_days(&mut w, days, None);
        let delta =
            w.extract_seat_delta(&mut cursor, frame(sim.clock().date()), w.change_log(), None);
        mirror
            .apply_authoritative_patch(game.state(), &delta)
            .unwrap();
        assert_eq!(supply(&w), rate);
        assert_eq!(supply(&mirror), rate);
        assert_eq!(w.land_leg_days("FRA", 3, 20, Money::ONE), speed);
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR (1.37.5) and Dharma"]
fn real_climate_bands_and_capital_charges() {
    use ModifierKey::*;
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::Base1375Free.selection();
    selection.dlcs.push("dlc/dlc090_dharma/dlc090.zip".into());
    let rules = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let game = opening(&rules.stack).unwrap();
    let mut sim = Simulation::new(game.start_date());
    let mut w = game.into_world();
    let charge = w.state_maintenance_breakdown("FRA").unwrap();
    assert_eq!(
        w.state_maintenance_rules().unwrap().capital_state,
        Money::new(-5, 1)
    );
    let check = |w: &World, id, name: &str, key, value| {
        let detail = w.province_modifier_breakdown(id, key).unwrap();
        assert_eq!(
            detail
                .entries
                .iter()
                .filter(|e| matches!(&e.source,ModifierSource::Climate{id} if id==name))
                .map(|e| e.value)
                .collect::<Vec<_>>(),
            [value],
            "{id} {name} {key:?}"
        );
    };
    let weather = &w.economy_rules().weather;
    for (name, limit, loss, development) in [
        ("arctic", -400, 1, 500),
        ("tropical", -300, 2, 50),
        ("arid", -200, 1, 100),
    ] {
        let (&id, _) = weather
            .climate
            .iter()
            .find(|(id, n)| *n == name && w.is_city(**id))
            .unwrap();
        check(
            &w,
            id,
            name,
            SupplyLimitModifier,
            ModifierValue::Permille(limit),
        );
        check(
            &w,
            id,
            name,
            HostileAttrition,
            ModifierValue::Flat(Money::from(loss)),
        );
        check(
            &w,
            id,
            name,
            LocalDevelopmentCost,
            ModifierValue::Permille(development),
        );
        eprintln!("{name} {id} supply {:?}", w.province_supply_limit(id));
    }
    for (name, rate, loss) in [
        ("mild_monsoon", -200, 5),
        ("normal_monsoon", -250, 10),
        ("severe_monsoon", -500, 15),
    ] {
        let (&id, _) = weather
            .monsoon
            .iter()
            .find(|(id, (n, windows))| {
                n == name
                    && w.is_city(**id)
                    && windows
                        .iter()
                        .any(|range| range.start <= [11, 11] && range.end >= [11, 11])
            })
            .unwrap();
        check(
            &w,
            id,
            name,
            LocalHostileMovementSpeed,
            ModifierValue::Permille(rate),
        );
        check(
            &w,
            id,
            name,
            LocalFriendlyMovementSpeed,
            ModifierValue::Permille(rate),
        );
        check(
            &w,
            id,
            name,
            HostileAttrition,
            ModifierValue::Flat(Money::new(loss, 1)),
        );
        let owner = w.province(id).unwrap().owner.as_deref().unwrap();
        eprintln!(
            "{name} {id} {owner} days {}",
            w.land_leg_days(owner, id, 30, Money::ONE)
        );
    }
    let before = w.clone();
    sim.advance_days(&mut w, 20, None);
    for (name, limit, loss) in [
        ("mild_winter", -100, 1),
        ("normal_winter", -200, 2),
        ("severe_winter", -300, 3),
    ] {
        let (&id, _) = w
            .economy_rules()
            .weather
            .winter
            .iter()
            .find(|(id, n)| *n == name && w.is_city(**id))
            .unwrap();
        check(
            &w,
            id,
            name,
            SupplyLimitModifier,
            ModifierValue::Permille(limit),
        );
        check(
            &w,
            id,
            name,
            HostileAttrition,
            ModifierValue::Flat(Money::from(loss)),
        );
        let old = before.province_supply_limit(id);
        let new = w.province_supply_limit(id);
        eprintln!("{name} {id} supply {old:?} -> {new:?}");
        assert!(new < old);
    }
    let paid = w.state_maintenance_breakdown("FRA").unwrap();
    eprintln!(
        "FRA maintenance {} -> {:?}, remainder {}",
        charge.monthly, paid.last_payment, paid.annual_remainder
    );
    assert_eq!(paid.last_payment, Some(charge.next_payment));
}
