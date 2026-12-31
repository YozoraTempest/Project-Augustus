// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    ModifierKey::*,
    tradition::{Branch, MICRO_PER_POINT, TraditionSource},
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

#[test]
fn naval_tradition_scales_the_loaded_trade_and_sailor_rates_once() {
    let overlay = tempfile::tempdir().unwrap();
    let dir = overlay.path().join("common/static_modifiers");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("tidal.txt"),
        "navy_tradition = {
             recover_navy_morale_speed = 0.12 blockade_efficiency = 0.88 trade_steering = 0.64 privateer_efficiency = 0.32
             sailors_recovery_speed = 0.16 naval_morale = 0 burghers_loyalty_modifier = 0.05 vaisyas_loyalty_modifier = 0.05
         }
         army_tradition = { land_morale = 0.12 nobles_loyalty_modifier = 0.05 maratha_loyalty_modifier = 0.05
            rajput_loyalty_modifier = 0.05 janissaries_loyalty_modifier = 0.05
            qizilbash_loyalty_modifier = 0.05 ghulams_loyalty_modifier = 0.05 }",
    )
    .unwrap();
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "tidal".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let stack = ContentStack::from_layers(layers);
    for scripts in [true, false] {
        let (opening, _) = OpeningWorld::load_requested_with_scripts(
            &stack,
            Some("1444.11.11"),
            None,
            None,
            scripts,
        )
        .unwrap();
        let date = opening.start_date();
        let mut world = opening.into_world();
        let rates = |w: &augustus_core::World| {
            [
                RecoverNavyMoraleSpeed,
                BlockadeEfficiency,
                TradeSteering,
                PrivateerEfficiency,
                SailorsRecoverySpeed,
                NavalMoraleModifier,
                LandMoraleModifier,
            ]
            .map(|key| {
                w.country_modifier_breakdown("FRA", key)
                    .unwrap()
                    .permille_total
            })
        };
        let before = rates(&world);
        for branch in [Branch::Navy, Branch::Army] {
            world
                .change_tradition(
                    "FRA",
                    branch,
                    25 * MICRO_PER_POINT,
                    TraditionSource::Script,
                    date,
                )
                .unwrap();
        }
        for key in [
            NoblesLoyaltyModifier,
            MarathaLoyaltyModifier,
            RajputLoyaltyModifier,
            JanissariesLoyaltyModifier,
            QizilbashLoyaltyModifier,
            GhulamsLoyaltyModifier,
            BurghersLoyaltyModifier,
            VaisyasLoyaltyModifier,
        ] {
            let breakdown = world.country_modifier_breakdown("FRA", key).unwrap();
            assert_eq!(breakdown.permille_total, 12, "{key:?} scripts={scripts}");
            assert_eq!(
                breakdown
                    .entries
                    .iter()
                    .filter(|s| matches!(s.source, augustus_core::ModifierSource::Tradition { .. }))
                    .count(),
                1
            );
        }
        let after = rates(&world);
        let delta: [i64; 7] = std::array::from_fn(|i| after[i] - before[i]);
        assert_eq!(delta, [30, 220, 160, 80, 40, 0, 30], "scripts={scripts}");
    }
}

#[test]
#[ignore = "requires local EU4 1.37.5 with Golden Century, King of Kings and Winds of Change"]
fn privateering_and_subject_exports_read_live_declarations() {
    use augustus_core::{
        Command, DiplomacyState, Money, Simulation,
        script::{Evaluator, ScopeContext, TriBool},
    };
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::Base1375Free.selection();
    selection.dlcs.extend(
        [
            "dlc/dlc095_golden_century/dlc095.zip",
            "dlc/dlc128_king_of_kings/dlc128.zip",
            "dlc/dlc136_winds_of_change/dlc136.zip",
        ]
        .map(str::to_owned),
    );
    let rules = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let overlay = tempfile::tempdir().unwrap();
    let dir = overlay.path().join("common/new_diplomatic_actions");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("quota.txt"),
        "check_space = { category = influence require_acceptance = no
        is_visible = { BYZ_reached_pronia_slot_limit = yes }
        is_allowed = { TIM_enough_soyurghal_slots = yes }
        on_accept = {} }",
    )
    .unwrap();
    let mut layers = rules.stack.layers().to_vec();
    layers.push(ContentLayer {
        id: "quota".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let game = OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap()
    .0;
    let date = game.start_date();
    let mut w = game.into_world();
    let r = w.economy_rules().privateering.as_ref().unwrap();
    assert_eq!(
        (r.power, r.monopoly, r.collection, r.truce_threshold),
        (
            Money::new(15, 1),
            Money::ONE,
            Money::new(5, 1),
            Money::new(2, 1)
        )
    );
    assert_eq!(
        w.script_catalog().political_rates
            [w.script_catalog().privateering_source.as_ref().unwrap()]["pr_captains_influence"],
        Money::new(1, 1)
    );
    assert_eq!(w.economy_rules().pronoiars_per_hundred, Money::ONE);
    assert_eq!(
        w.economy_rules().soyurghals_per_reputation,
        Money::new(5, 1)
    );
    for (kind, key) in [
        ("pronoia_subject_type", PronoiaAmountCheckInfluence),
        (
            "hereditary_pronoia_subject_type",
            PronoiaAmountCheckInfluence,
        ),
        ("soyurghal_subject_type", SoyurghalsAmountCheckInfluence),
    ] {
        let mut ties = DiplomacyState::default();
        ties.add_subject_type_since(
            "BYZ",
            "ATH",
            &w.diplomacy_rules().subject_types[kind],
            Some(date),
        );
        let branch = w.clone().with_diplomacy(ties);
        let read = |tag, key| {
            branch
                .country_modifier_breakdown(tag, key)
                .unwrap()
                .flat_total
        };
        assert_eq!(read("BYZ", key), Money::ONE, "{kind}");
        assert_eq!(read("ATH", key), Money::ZERO);
        let action = &branch.script_catalog().scripted_diplomatic_actions["check_space"];
        let scope = ScopeContext::country("BYZ");
        let eval = Evaluator::new(&branch, date, None);
        let truth = |yes| if yes { TriBool::True } else { TriBool::False };
        assert_eq!(
            eval.eval_tri(&scope, &action.is_visible),
            truth(read("BYZ", PronoiaAmountCheckInfluence) >= read("BYZ", NumOfPronoiars))
        );
        assert_eq!(
            eval.eval_tri(&scope, &action.is_allowed),
            truth(read("BYZ", SoyurghalsAmountCheckInfluence) < read("BYZ", NumOfSoyurghals))
        );
    }
    let (&fleet_id, f) = w
        .fleets()
        .iter()
        .find(|(_, f)| {
            f.country == "ENG"
                && f.ships
                    .values()
                    .any(|id| w.ship_definition(id).unwrap().kind == augustus_core::ShipKind::Light)
        })
        .unwrap();
    let node_id = w
        .trade_graph()
        .province_node(f.province)
        .unwrap()
        .to_owned();
    w.execute(
        Command::AssignFleetPrivateer {
            country: "ENG".into(),
            fleet_id,
            node_id: node_id.clone(),
        },
        date,
    )
    .unwrap();
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut w, 8, None);
    let power =
        |w: &augustus_core::World| w.trade_projection().nodes[&node_id].privateer_power["ENG"];
    let old = power(&w);
    let before = w
        .country_modifier_breakdown("ENG", PrivateerEfficiency)
        .unwrap()
        .permille_total;
    w.change_tradition(
        "ENG",
        Branch::Navy,
        40 * MICRO_PER_POINT,
        TraditionSource::Script,
        sim.clock().date(),
    )
    .unwrap();
    assert_eq!(
        w.country_modifier_breakdown("ENG", PrivateerEfficiency)
            .unwrap()
            .permille_total
            - before,
        100
    );
    assert!(power(&w) > old);
    eprintln!("ENG {node_id} privateer power {old} -> {}", power(&w));
    w.execute(
        Command::CancelFleetMission {
            country: "ENG".into(),
            fleet_id,
        },
        sim.clock().date(),
    )
    .unwrap();
    assert!(
        w.trade_projection().nodes[&node_id]
            .privateer_power
            .is_empty()
    );
}
