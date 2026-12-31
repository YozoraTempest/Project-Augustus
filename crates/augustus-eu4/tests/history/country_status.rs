// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{Command, ModifierKey::*, Money, SavedGame, Simulation, World};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

fn opening(files: &[(&str, &str)]) -> OpeningWorld {
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let path = overlay.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "status".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap()
    .0
}

#[test]
fn status_crosses_zero_and_reloads_without_stale_autonomy() {
    let game = opening(&[
        ("common/static_modifiers/z_status.txt", "
            corruption = { monthly_heir_claim_increase = 0.025 min_autonomy = 50 all_power_cost = 1 global_unrest = -20 burghers_loyalty_modifier = 0.1 }
            base_values = { monthly_heir_claim_increase = 0.208 }
            prestige = { monthly_heir_claim_increase = 0.05 global_trade_power = 0.15 naval_morale = 0.1 burghers_loyalty_modifier = 0.05 }
            negative_stability = { interest = -1 global_unrest = -2 }
            positive_stability = { global_tax_modifier = 0.05 stability_cost_modifier = 0.5 }"),
        ("decisions/status.txt", "country_decisions = {
            fall = { potential = { tag = FRA } allow = { always = yes }
                effect = { add_corruption = 50 add_prestige = -50 add_stability = -2 } }
            rise = { potential = { tag = FRA } allow = { always = yes }
                effect = { add_corruption = -60 add_prestige = 100 add_stability = 4 } }
            fail = { potential = { tag = FRA } allow = { always = yes }
                effect = { add_corruption = 50 change_tag = ENG } }
        }"),
    ]);
    let date = game.start_date();
    let mut w = game.state().clone();
    let enact = |w: &mut World, name: &str| {
        w.execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: name.into(),
            },
            date,
        )
    };
    let rate = |w: &World, k| {
        w.country_modifier_breakdown("FRA", k)
            .unwrap()
            .permille_total
    };
    let heir = |w: &World| {
        w.country_modifier_breakdown("FRA", MonthlyHeirClaimIncrease)
            .unwrap()
            .flat_total
    };
    assert_eq!(heir(&w), Money::new(208, 3));
    let initial = w.province_effective_autonomy_milli(3).unwrap();
    let interest = rate(&w, InterestRate);
    let tax = rate(&w, GlobalTaxModifier);
    w.take_change_log();
    assert!(enact(&mut w, "fail").is_err());
    assert!(w.change_log().domains.is_empty());
    assert_eq!(w.corruption("FRA"), Some(Money::ZERO));
    enact(&mut w, "fall").unwrap();
    assert_eq!(
        w.province_effective_autonomy_milli(3),
        Some(initial + 25_000)
    );
    assert_eq!(heir(&w), Money::new(1955, 4));
    assert_eq!(rate(&w, GlobalTradePower), -75);
    assert_eq!(rate(&w, AllPowerCost), 500);
    assert_eq!(rate(&w, BurghersLoyaltyModifier), 25);
    assert_eq!(rate(&w, NavalMoraleModifier), -50);
    assert_eq!(rate(&w, InterestRate), interest + 20);
    let mut restored = SavedGame::capture(&w, &Simulation::new(date), "FRA")
        .restore(game.state())
        .unwrap();
    for w in [&mut w, &mut restored.world] {
        enact(w, "rise").unwrap();
        assert_eq!(w.province_effective_autonomy_milli(3), Some(initial));
        assert_eq!(heir(w), Money::new(233, 3));
        assert_eq!(rate(w, GlobalTradePower), 75);
        assert_eq!(rate(w, NavalMoraleModifier), 50);
        assert_eq!(rate(w, InterestRate), interest);
        assert_eq!(rate(w, GlobalTaxModifier), tax + 100);
        assert_eq!(rate(w, StabilityCostModifier), 1000);
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR (1.37.5)"]
fn real_bankruptcy_rates_and_recovery() {
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mounted = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let opening = mounted.opening(None, None, None).unwrap();
    let date = opening.start_date();
    let base = opening.state();
    let mut w = base.clone();
    w.take_loan("FRA", date).unwrap();
    let capital = w.country("FRA").unwrap().capital.unwrap();
    w.start_recruitment("FRA", capital, augustus_core::UnitKind::Infantry, date)
        .unwrap();
    let recovery = w.country_manpower("FRA").unwrap().monthly_recovery;
    w.declare_bankruptcy("FRA", date).unwrap();
    assert_eq!(
        w.country("FRA").unwrap().finances.bankrupt_until(),
        date.checked_add_months(60)
    );
    assert!(w.take_loan("FRA", date).is_err());
    let quote = |w: &World| {
        w.quote_technology("FRA", augustus_core::MonarchPowerKind::Adm, date)
            .unwrap()
    };
    assert_eq!(quote(&w).cost, quote(base).cost + quote(base).base_cost / 2);
    assert_eq!(
        w.idea_cost("FRA"),
        base.idea_cost("FRA") + base.idea_rules().cost / 2
    );
    for (key, n) in [
        (GlobalAutonomy, Money::new(5, 2)),
        (YearlyAbsolutism, Money::from(-2)),
    ] {
        let b = w.country_modifier_breakdown("FRA", key).unwrap();
        let actual: Vec<_> = b
            .entries
            .iter()
            .filter(|e| e.source == augustus_core::ModifierSource::Bankruptcy)
            .map(|e| e.value)
            .collect();
        assert_eq!(actual, [augustus_core::ModifierValue::Flat(n)]);
    }

    for (k, n) in [
        (InterestRate, 50),
        (LandMoraleModifier, -500),
        (NavalMoraleModifier, -500),
        (ReinforceSpeed, -250),
        (ManpowerRecoverySpeed, -1000),
        (SailorsRecoverySpeed, -1000),
        (AdvisorCost, 500),
        (GlobalInstitutionSpread, -500),
        (TechnologyCost, 500),
        (IdeaCost, 500),
    ] {
        let b = w.country_modifier_breakdown("FRA", k).unwrap();
        let actual: Vec<_> = b
            .entries
            .iter()
            .filter(|e| e.source == augustus_core::ModifierSource::Bankruptcy)
            .map(|e| e.value)
            .collect();
        assert_eq!(actual, [augustus_core::ModifierValue::Permille(n)], "{k:?}");
    }
    assert!(w.country_manpower("FRA").unwrap().monthly_recovery < recovery);
}

#[test]
fn replacement_bankruptcy_reprices_only_new_months_and_ai_uses_current_income() {
    let game = opening(&[
        (
            "common/static_modifiers/a_status.txt",
            "bankruptcy = { land_morale = -0.9 advisor_cost = 1 global_autonomy = 2 }",
        ),
        (
            "common/static_modifiers/z_status.txt",
            "
            bankruptcy = { global_autonomy = 0.25 interest = 3 idea_cost = 0.25 }
            peace = { global_autonomy = 0 }
            corruption = { min_autonomy = 80 }",
        ),
        (
            "decisions/z_status.txt",
            "country_decisions = {
            a_cost = { potential = { tag = FRA } allow = { always = yes }
                effect = { add_corruption = 100 } ai_will_do = { factor = 1 } }
            b_relief = { potential = { tag = FRA } allow = { corruption = 100 NOT = { monthly_income = 2 } }
                effect = { add_treasury = 5 } ai_will_do = { factor = 1 } }
        }",
        ),
    ]);
    let date = game.start_date();
    let base = game.state();
    let mut w = base.clone();
    let income = |w: &World| w.country_monthly_budget("FRA").unwrap().total_income();
    let original = income(base);
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut w, 20, Some("ENG"));
    let decisions = &w.script_state().enacted_decisions["FRA"];
    assert!(decisions.contains("a_cost") && decisions.contains("b_relief"));
    assert_eq!(w.province_effective_autonomy_milli(3), Some(80_000));
    assert_eq!(w.province_effective_autonomy_milli(2), Some(0));
    assert!(income(&w) < Money::TWO && original > Money::TWO);
    let mut w = base.clone();
    w.take_loan("FRA", date).unwrap();
    w.declare_bankruptcy("FRA", date).unwrap();
    for k in [LandMoraleModifier, AdvisorCost] {
        assert!(
            !w.country_modifier_breakdown("FRA", k)
                .unwrap()
                .entries
                .iter()
                .any(|e| e.source == augustus_core::ModifierSource::Bankruptcy)
        );
    }
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut w, 20, Some("FRA"));
    assert_eq!(w.province(3).unwrap().local_autonomy_milli, 250);
    let mut loaded = SavedGame::capture(&w, &sim, "FRA").restore(base).unwrap();
    sim.advance_days(&mut w, 31, Some("FRA"));
    loaded
        .simulation
        .advance_days(&mut loaded.world, 31, Some("FRA"));
    for branch in [&w, &loaded.world] {
        assert_eq!(branch.province(3).unwrap().local_autonomy_milli, 500);
        assert!(branch.country("FRA").unwrap().monarch_power.adm > 0);
        assert_eq!(
            branch.country("FRA").unwrap().finances.bankrupt_until(),
            date.checked_add_months(60)
        );
    }
}

#[test]
fn tradition_prestige_and_corruption_share_estate_targets_with_the_outliner() {
    use augustus_core::{EstateDef, EstateRules, script::TriggerExpr};
    let game = opening(&[
        ("common/static_modifiers/loyalty.txt", "
            corruption = { nobles_loyalty_modifier = 0.1 burghers_loyalty_modifier = 0.1 }
            prestige = { nobles_loyalty_modifier = 0.05 burghers_loyalty_modifier = 0.05 }
            army_tradition = { nobles_loyalty_modifier = 0.05 }
            navy_tradition = { burghers_loyalty_modifier = 0.05 }"),
        ("decisions/loyalty.txt", "country_decisions = {
            rally = { potential = { tag = FRA } allow = { always = yes }
                effect = { add_corruption = 50 add_prestige = -50 add_army_tradition = 50 add_navy_tradition = 80 } }
        }"),
    ]);
    let rules = EstateRules {
        definitions: ["estate_nobles", "estate_burghers"]
            .map(|id| EstateDef {
                id: id.into(),
                trigger: TriggerExpr::Always(true),
                ..Default::default()
            })
            .into(),
        default_loyalty_milli: 50_000,
        loyalty_decay_min_milli: 1_200,
        loyalty_decay_max_milli: 1_200,
        ..Default::default()
    };
    let mut w = game.state().clone().with_estates(rules, Default::default());
    let date = game.start_date();
    let rows = |w: &World, day| w.estate_outliner_rows("FRA", day);
    assert_eq!(rows(&w, date).len(), 2);
    for row in rows(&w, date) {
        assert_eq!(row.loyalty_equilibrium_milli, 50_000);
    }
    w.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: "rally".into(),
        },
        date,
    )
    .unwrap();
    for row in rows(&w, date) {
        let target = if row.estate_id == "estate_nobles" {
            55_000
        } else {
            56_500
        };
        assert_eq!(
            w.estate_loyalty_equilibrium_milli("FRA", &row.estate_id, date),
            Some(target)
        );
        assert_eq!(
            (row.loyalty_equilibrium_milli, row.loyalty_milli),
            (target, 50_000)
        );
    }
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut w, 20, Some("FRA"));
    for row in rows(&w, sim.clock().date()) {
        assert_eq!(row.loyalty_milli, 50_100);
        assert_eq!(
            w.estate_loyalty_equilibrium_milli("FRA", &row.estate_id, sim.clock().date()),
            Some(row.loyalty_equilibrium_milli)
        );
    }
}
