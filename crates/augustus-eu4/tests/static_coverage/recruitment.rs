// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{Command, GameDate, SavedGame, Simulation, World};

fn toggle(enabled: bool) -> Command {
    Command::SetSlackenRecruitment {
        country: "FRA".into(),
        enabled,
    }
}
fn decision(w: &mut World, d: GameDate, id: &str) {
    w.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: id.into(),
        },
        d,
    )
    .unwrap();
}

const ACTIONS: &str =
    "on_slacken_start = { add_country_modifier = { name = slackening_modifier duration = -1 } }
on_slacken_stop = { remove_country_modifier = slackening_modifier }";
const DECISIONS:&str="country_decisions = {
    train = { effect = { add_army_professionalism = 0.25 add_manpower = -5 } ai_will_do = { factor = 0 } }
    permit = { effect = { set_country_flag = reed_flag } ai_will_do = { factor = 0 } }
    revoke = { effect = { clr_country_flag = reed_flag } ai_will_do = { factor = 0 } }
    cede_fort = { effect = { 3 = { cede_province = ENG } } ai_will_do = { factor = 0 } }
}";

fn game(cradle: bool, actions: &str) -> OpeningWorld {
    let (mut l, _dir) = layer(
        "Cradle of Civilization",
        &[
            (
                "common/defines/z.lua",
                "NDefines.NMilitary.FORT_PER_DEV_RATIO = 19
NDefines.NMilitary.SLACKEN_AP_DROP = 0.02
NDefines.NMilitary.SLACKEN_MIN_AP = 0
NDefines.NMilitary.SLACKEN_MAX_MP_PERCENTAGE = 0.95",
            ),
            ("common/on_actions/levy.txt", actions),
            (
                "common/estates_preload/fort.txt",
                "estate_nobles = { modifier_definition = { type = loyalty key = nobles_loyalty_modifier_forts trigger = { has_country_flag = reed_flag } } }",
            ),
            (
                "common/static_modifiers/levy.txt",
                "maintained_forts = { army_tradition = 3 nobles_loyalty_modifier_forts = 0.15 }
slackening_modifier = { yearly_army_professionalism = -0.06 manpower_recovery_speed = 1.5 }",
            ),
            (
                "common/buildings/levy.txt",
                "fort_15th = { cost = 10 time = 1 modifier = { fort_level = 2 } }",
            ),
            (
                "history/provinces/3 - Gale.txt",
                "owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed fort_15th = yes",
            ),
            ("decisions/levy.txt", DECISIONS),
        ],
    );
    if cradle {
        l.kind = LayerKind::Dlc;
    }
    opening(&stack(&[l])).unwrap()
}

fn army(w: &World) -> Money {
    w.country_modifier_breakdown("FRA", ModifierKey::ArmyTradition)
        .unwrap()
        .flat_total
}
fn loyalty(w: &World) -> i64 {
    w.country_modifier_breakdown("FRA", ModifierKey::NoblesLoyaltyModifier)
        .unwrap()
        .permille_total
}
fn pool(w: &World) -> augustus_core::ManpowerSummary {
    w.country_manpower("FRA").unwrap()
}

#[test]
fn maintenance_removes_only_the_active_building() {
    let g = game(false, ACTIONS);
    let d = g.start_date();
    let mut w = g.state().clone();
    assert_eq!(w.maintained_forts("FRA"), (1, 57));
    assert_eq!(w.maintained_forts("XXX"), (0, 0));
    let base = loyalty(&w);
    let annual = army(&w);
    decision(&mut w, d, "permit");
    assert_eq!(loyalty(&w) - base, 50);
    let mut active = w.clone();
    w.set_country_fort_mothballed("FRA", 3, true).unwrap();
    assert_eq!(w.maintained_forts("FRA"), (0, 57));
    assert_eq!(loyalty(&w), base);
    assert_eq!(annual - army(&w), Money::ONE);
    let mut dormant = w.clone();
    w.set_country_fort_mothballed("FRA", 3, false).unwrap();
    assert_eq!(army(&w), annual);
    assert_eq!(w.province_garrison(3), Some(0));
    decision(&mut w, d, "revoke");
    assert_eq!(loyalty(&w), base);
    decision(&mut w, d, "cede_fort");
    assert_eq!(w.maintained_forts("FRA"), (0, 38));
    assert_eq!(w.maintained_forts("ENG").0, 1);
    for world in [&mut active, &mut dormant] {
        Simulation::new(d).advance_days(world, 51, Some("FRA"));
    }
    let month = |w: &World| w.traditions("FRA").unwrap().army.last_month.unwrap();
    assert_eq!(
        month(&active).annual_income_micro - month(&dormant).annual_income_micro,
        1_000_000
    );
    assert_eq!(
        month(&active).decay_permille,
        month(&dormant).decay_permille
    );
}

#[test]
fn recruitment_requires_content_and_both_actions() {
    for g in [
        game(false, ACTIONS),
        game(
            true,
            "on_slacken_start = { add_country_modifier = { name = slackening_modifier duration = -1 } }",
        ),
    ] {
        let mut w = g.state().clone();
        let d = g.start_date();
        decision(&mut w, d, "train");
        assert!(w.execute(toggle(true), d).is_err());
        assert_eq!(w.army_professionalism("FRA"), Money::new(25, 2));
    }
}

#[test]
fn recruitment_recovery_and_repeal() {
    let g = game(true, ACTIONS);
    let d = g.start_date();
    let mut w = g.state().clone();
    decision(&mut w, d, "train");
    let ordinary = pool(&w);
    w.execute(toggle(true), d).unwrap();
    assert!(w.execute(toggle(true), d).is_err());
    assert_eq!(w.army_professionalism("FRA"), Money::new(23, 2));
    let first = pool(&w);
    assert_eq!(
        (ordinary.available, ordinary.capacity),
        (first.available, first.capacity)
    );
    assert!(first.monthly_recovery > ordinary.monthly_recovery);
    let mut sim = Simulation::new(d);
    sim.advance_days(&mut w, 20, Some("FRA"));
    assert_eq!(w.army_professionalism("FRA"), Money::new(225, 3));
    assert_eq!(pool(&w).available, first.available + first.monthly_recovery);
    let save = SavedGame::capture(&w, &sim, "FRA");
    let mut restored = serde_json::from_slice::<SavedGame>(&serde_json::to_vec(&save).unwrap())
        .unwrap()
        .restore(g.state())
        .unwrap();
    assert!(restored.world.slackening("FRA"));
    let dec = GameDate::new(1444, 12, 1).unwrap();
    w.settle_army_drill(dec);
    w.execute(toggle(false), dec).unwrap();
    assert!(w.execute(toggle(false), dec).is_err());
    let next = pool(&w);
    let continued = pool(&restored.world);
    sim.advance_days(&mut w, 31, Some("FRA"));
    restored
        .simulation
        .advance_days(&mut restored.world, 31, Some("FRA"));
    assert_eq!(w.army_professionalism("FRA"), Money::new(225, 3));
    assert_eq!(
        restored.world.army_professionalism("FRA"),
        Money::new(22, 2)
    );
    assert_eq!(pool(&w).available, next.available + next.monthly_recovery);
    assert_eq!(
        pool(&restored.world).available,
        continued.available + continued.monthly_recovery
    );
    println!(
        "ordinary={ordinary:?}, first={first:?}, stopped={next:?}, continued={continued:?}, final={:?}/{:?}",
        pool(&w),
        pool(&restored.world)
    );
}

#[test]
fn recruitment_seat_and_checkpoint() {
    use augustus_core::{
        EventSink,
        lockstep::{Host, Proposal, Seat},
        sync::{SeatFrame, SeatSyncTarget},
    };
    let g = game(true, ACTIONS);
    let date = g.start_date();
    let mut w = g.state().clone();
    decision(&mut w, date, "train");
    let mut host = Host::new(
        &mut w,
        1,
        [(
            1,
            Seat {
                country: "FRA".into(),
                peer: Some(1),
            },
        )]
        .into(),
        false,
        8,
    )
    .unwrap();
    let mut sim = Simulation::new(date);
    let (mut replica, mut clock, mut reader) = host
        .checkpoint(&w, &sim)
        .unwrap()
        .restore(g.state(), 8)
        .unwrap();
    let proposal = |sequence| Proposal {
        generation: 1,
        seat: 1,
        sequence,
        command: toggle(true),
    };
    assert!(host.submit(2, proposal(1)).is_err());
    host.submit(1, proposal(1)).unwrap();
    host.submit(1, proposal(2)).unwrap();
    let (sealed, report) = host
        .seal(
            &mut w,
            &mut sim,
            vec![],
            false,
            &mut EventSink::for_commit(),
        )
        .unwrap();
    assert!(report.receipts[0].result.is_ok());
    assert!(report.receipts[1].result.is_err());
    reader.insert(sealed).unwrap();
    assert_eq!(
        reader
            .apply_next(&mut replica, &mut clock, &mut EventSink::for_commit())
            .unwrap(),
        Some(report)
    );
    let (resumed, _, _) = host
        .checkpoint(&w, &sim)
        .unwrap()
        .restore(g.state(), 8)
        .unwrap();
    for other in [&replica, &resumed] {
        assert!(other.slackening("FRA"));
        assert_eq!(other.army_professionalism("FRA"), Money::new(23, 2));
        assert_eq!(pool(other), pool(&w));
    }
    for tag in ["FRA", "ENG"] {
        let frame = SeatFrame {
            date,
            humans: &["FRA", "ENG"],
            events: &[],
        };
        let (base, _) = w.extract_seat_baseline(
            SeatSyncTarget::Country(tag.into()),
            &w.visibility_for(Some(tag)),
            frame,
        );
        let mut view = g.state().clone();
        view.apply_authoritative_baseline(g.state(), &base).unwrap();
        assert_eq!(
            view.projected_authority("FRA").map(|a| a.professionalism),
            (tag == "FRA").then_some(230)
        );
        assert!(!view.slackening("FRA"));
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR with 1.37.5 and Cradle of Civilization"]
fn real_recruitment() {
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    for cradle in [false, true] {
        let mut selection = RulesPreset::Base1375Free.selection();
        if cradle {
            selection
                .dlcs
                .push("dlc/dlc077_cradle_of_civilization/dlc077.zip".into());
        }
        let rules = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
        let decisions = DECISIONS
            .replace("reed_flag", "TIM_nobility_loyalty_with_forts_flag")
            .replace("add_manpower = -5", "add_manpower = -999");
        let (extra, _dir) = layer("forts", &[("decisions/recruitment.txt", &decisions)]);
        let g = opening(&ContentStack::from_layers(
            [rules.stack.layers(), &[extra]].concat(),
        ))
        .unwrap();
        let d = g.start_date();
        let mut w = g.state().clone();
        let (n, dev) = w.maintained_forts("FRA");
        let id = w
            .owned_land_provinces("FRA")
            .find(|&id| {
                w.building_fort_levels(id) > 0
                    && !w.province(id).unwrap().fort_mothballed
                    && w.province(id).unwrap().controller.as_deref() == Some("FRA")
            })
            .unwrap();
        let eq = |w: &World| {
            w.estate_loyalty_equilibrium_milli("FRA", "estate_nobles", d)
                .unwrap()
        };
        let actual = |w: &World| w.estates().countries["FRA"].slots["estate_nobles"].loyalty_milli;
        let start = actual(&w);
        let initial = eq(&w);
        let maintained = army(&w);
        let fee = |w: &World| w.country_monthly_budget("FRA").unwrap().fort_maintenance;
        let cost = fee(&w);
        decision(&mut w, d, "permit");
        let boosted = eq(&w);
        assert!(boosted > initial);
        assert_eq!(actual(&w), start);
        w.set_country_fort_mothballed("FRA", id, true).unwrap();
        println!(
            "cradle={cradle} forts={n}/{dev} id={id} fee={cost}/{} annual={maintained}/{} eq={initial}/{boosted}/{}",
            fee(&w),
            army(&w),
            eq(&w)
        );
        assert_eq!(w.maintained_forts("FRA"), (n - 1, dev));
        assert!(cost > fee(&w));
        assert!(maintained >= army(&w));
        w.set_country_fort_mothballed("FRA", id, false).unwrap();
        decision(&mut w, d, "revoke");
        assert_eq!((eq(&w), fee(&w), army(&w)), (initial, cost, maintained));
        decision(&mut w, d, "train");
        let prior = pool(&w);
        let ap = w.army_professionalism("FRA");
        assert_eq!(w.execute(toggle(true), d).is_ok(), cradle);
        if !cradle {
            continue;
        }
        decision(&mut w, d, "permit");
        let before = pool(&w);
        assert_eq!(w.army_professionalism("FRA"), ap - Money::new(1, 2));
        assert_eq!(
            (before.capacity, before.available),
            (prior.capacity, prior.available)
        );
        assert!(before.monthly_recovery > prior.monthly_recovery);
        let mut sim = Simulation::new(d);
        for days in [20, 31] {
            sim.advance_days(&mut w, days - 1, None);
            let opening = pool(&w);
            let mut other = w.clone();
            let end = GameDate::new(
                1444,
                if days == 20 { 11 } else { 12 },
                if days == 20 { 30 } else { 31 },
            )
            .unwrap();
            other.execute(toggle(days == 31), end).unwrap();
            let control = pool(&other);
            assert_eq!(
                (control.capacity, control.available),
                (opening.capacity, opening.available)
            );
            sim.clone().advance_days(&mut other, 1, None);
            sim.advance_days(&mut w, 1, None);
            assert_eq!(
                pool(&other).available,
                control.available + control.monthly_recovery
            );
            assert_eq!(pool(&w).capacity, pool(&other).capacity);
            let paid = |w: &World| {
                w.country("FRA")
                    .unwrap()
                    .finances
                    .last_settlement()
                    .unwrap()
                    .fort_maintenance
            };
            assert_eq!(paid(&w), paid(&other));
            println!("control={:?} paid={}", pool(&other), paid(&w));
            println!(
                "day={days} prior={prior:?} opening={opening:?} actual={:?} ap={} tradition={:?}",
                pool(&w),
                w.army_professionalism("FRA"),
                w.traditions("FRA").unwrap().army.last_month
            );
            assert_eq!(w.army_professionalism("FRA"), ap - Money::new(14167, 6));
            assert_eq!(
                pool(&w).available,
                opening.available + opening.monthly_recovery
            );
            assert_eq!(w.slackening("FRA"), days == 20);
            println!(
                "loyalty={start}/{} eq={} fee={}",
                actual(&w),
                eq(&w),
                fee(&w)
            );
            if days == 20 {
                decision(&mut w, GameDate::new(1444, 12, 1).unwrap(), "revoke");
                w.execute(toggle(false), GameDate::new(1444, 12, 1).unwrap())
                    .unwrap();
            }
        }
    }
}
