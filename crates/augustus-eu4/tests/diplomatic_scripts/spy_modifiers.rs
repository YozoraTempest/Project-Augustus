// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{
    Command, ModifierKey, Money, World,
    espionage::{CovertKind, CovertPrivileges, CovertSelection, NetworkKey, SpyModifiers},
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn active_spy_sources_stack_only_in_their_network_direction() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        ("common/static_modifiers/intelligence.txt","merchants_slandered = { global_trade_power = -0.1 }"),
        (
            "common/defines/spy.lua",
            "NDefines.NDiplomacy = {
                BUILD_SPY_NETWORK_SPEED = 1, BASE_SPY_DISCOVERY_CHANCE = 0.12,
                RIVAL_SPY_OFFENCE = 0.13, SPY_NETWORK_DISTANCE_EFFECT = 0,
                SLANDER_MERCHANTS_COST = 40,
            }",
        ),
        (
            "common/technologies/dip.txt",
            "technology = { year = 1444 may_slander_merchants = yes }",
        ),
        (
            "common/ideas/intelligence.txt",
            "couriers = { free = yes trigger = { tag = FRA } start = {
                spy_offence = 0.12 spy_action_cost_modifier = -0.12 rebel_support_efficiency = 0.2
             } }
             sentries = { free = yes trigger = { tag = ENG } start = { global_spy_defence = 0.21 } }",
        ),
        (
            "common/governments/registry.txt",
            "monarchy = { reform_levels = { first = { reforms = { registry } } } }",
        ),
        (
            "common/government_reforms/registry.txt",
            "registry = { modifiers = { can_claim_states = yes fabricate_claims_cost = -0.17 } }",
        ),
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt government = monarchy
             add_government_reform = registry
             add_country_modifier = { name = archives duration = -1 }",
        ),
        (
            "common/event_modifiers/archives.txt",
            "archives = { no_claim_cost_increasement = yes spy_offence = 0.04
                spy_action_cost_modifier = -0.05 rebel_support_efficiency = 0.15 }",
        ),
        (
            "common/ages/registry.txt",
            "charters = { start = 1400 abilities = {
                survey = { modifier = { can_chain_claim = yes } }
            } }",
        ),
    ] {
        let file = overlay.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "intelligence".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let (opening, _) = OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap();
    let date = opening.start_date();
    let mut world = opening
        .state()
        .clone()
        .with_visibility_map([(3, 4)], [("FRA".into(), vec![4])].into());
    let network = NetworkKey::new("FRA", "ENG");
    let mut pair = SpyModifiers {
        offence_permille: -10,
        targeted_offence_permille: 200,
        defence_permille: 50,
        ..Default::default()
    };
    world.set_spy_modifiers(network.clone(), pair);
    let rates = world.spy_rate_breakdown(&network);
    assert_eq!(rates.growth_micro, 1_090_000);
    assert_eq!(rates.monthly_discovery_ppm, 12_600);
    world.change_rival("FRA", "", "ENG", date).unwrap();
    assert_eq!(world.spy_rate_breakdown(&network).growth_micro, 1_220_000);
    pair.rival_permille = 130;
    world.set_spy_modifiers(network.clone(), pair);
    assert_eq!(world.spy_rate_breakdown(&network).growth_micro, 1_220_000);
    let reverse = world.spy_rate_breakdown(&NetworkKey::new("ENG", "FRA"));
    assert_eq!(reverse.growth_micro, 1_000_000);
    assert_eq!(reverse.monthly_discovery_ppm, 10_000);

    let active = |world: &World, key| world.country_modifier_breakdown("FRA", key).unwrap();
    assert_eq!(
        active(&world, ModifierKey::FabricateClaimsCost).permille_total,
        -170
    );
    assert_eq!(
        active(&world, ModifierKey::CanClaimStates).flat_total,
        Money::ONE
    );
    assert_eq!(
        active(&world, ModifierKey::NoClaimCostIncreasement).flat_total,
        Money::ONE
    );
    assert_eq!(
        active(&world, ModifierKey::CanChainClaim).flat_total,
        Money::ZERO
    );
    world
        .execute(
            Command::UnlockAgeAbility {
                country: "FRA".into(),
                ability_id: "survey".into(),
            },
            date,
        )
        .unwrap();
    assert_eq!(
        active(&world, ModifierKey::CanChainClaim).flat_total,
        Money::ONE
    );
    assert_eq!(
        active(&world, ModifierKey::RebelSupportEfficiency).permille_total,
        350
    );
    world
        .set_covert_privileges(
            "FRA",
            CovertPrivileges {
                action_cost_permille: -30,
                ..Default::default()
            },
        )
        .unwrap();
    world.adjust_spy_network(&network, 40_000).unwrap();
    let order = world
        .quote_covert(
            "FRA",
            "ENG",
            CovertKind::SlanderMerchants,
            CovertSelection::None,
            date,
        )
        .unwrap();
    assert_eq!(order.quote().network_milli, 32_000);
    world.execute_covert("FRA", &order, date, None).unwrap();
    assert_eq!(world.spy_network(&network).balance_milli, 8_000);
}

#[test]
fn discontent_overlay_replays_across_month_and_expires_on_the_quoted_day() {
    use augustus_core::{
        EventSink, SavedGame, Simulation,
        lockstep::{FrameError, Host, Proposal, Seat},
    };
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "common/defines/court.lua",
            "NDefines.NDiplomacy.SOW_DISCONTENT_COST = 37.125
         NDefines.NDiplomacy.SOW_DISCONTENT_DURATION = 23",
        ),
        (
            "common/technologies/dip.txt",
            "technology = { year = 1444 may_sow_discontent = yes }",
        ),
        (
            "common/static_modifiers/a.txt",
            "discontent_sowed = { global_unrest = 7 legitimacy = -5 }",
        ),
        (
            "common/static_modifiers/b.txt",
            "discontent_sowed = { legitimacy = -1.2 }",
        ),
    ] {
        let file = overlay.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "court".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let open = || {
        OpeningWorld::load_requested(
            &ContentStack::from_layers(layers.clone()),
            Some("1444.11.11"),
            None,
            None,
        )
        .unwrap()
        .0
    };
    let game = open();
    let date = game.start_date();
    let setup = |game: &OpeningWorld| {
        let mut w = game
            .state()
            .clone()
            .with_visibility_map([(3, 4)], [("FRA".into(), vec![4])].into());
        w.adjust_spy_network(&NetworkKey::new("FRA", "ENG"), 50000)
            .unwrap();
        w
    };
    let opening = setup(&game);
    let mut w = opening.clone();
    let mut sim = Simulation::new(date);
    let seats = [(1, "FRA"), (2, "ENG")].map(|(id, tag)| {
        (
            id,
            Seat {
                country: tag.into(),
                peer: Some(id),
            },
        )
    });
    let mut host = Host::new(&mut w, 1, seats.into(), false, 0).unwrap();
    let quote = |w: &World| {
        w.quote_covert(
            "FRA",
            "ENG",
            CovertKind::SowDiscontent,
            CovertSelection::None,
            date,
        )
    };
    let order = quote(&w).unwrap();
    assert_eq!(order.quote().network_milli, 37125);
    assert_eq!(order.quote().expires_on, date.checked_add_days(23));
    let proposal = |seat| Proposal {
        generation: 1,
        seat,
        sequence: 1,
        command: Command::CovertOrder {
            country: "FRA".into(),
            expected: order.confirmation(),
        },
    };
    assert!(matches!(
        host.submit(2, proposal(2)),
        Err(FrameError::Actor(2))
    ));
    host.submit(1, proposal(1)).unwrap();
    let mut sink = EventSink::for_commit();
    let base = w.political_changes("ENG").unwrap().2;
    let (_, result) = host
        .seal(&mut w, &mut sim, vec![], false, &mut sink)
        .unwrap();
    result.receipts[0].result.as_ref().unwrap();
    assert_eq!(
        w.spy_network(&NetworkKey::new("FRA", "ENG")).balance_milli,
        12875
    );
    assert_eq!(w.political_changes("ENG").unwrap().2, base - 100);
    assert_eq!(
        w.country_modifier_breakdown("ENG", ModifierKey::GlobalUnrest),
        opening.country_modifier_breakdown("ENG", ModifierKey::GlobalUnrest)
    );
    let (mut replica_world, mut replica_sim, mut replica) = host
        .checkpoint(&w, &sim)
        .unwrap()
        .restore(&opening, 4)
        .unwrap();
    sim.set_paused(false);
    replica_sim.set_paused(false);
    for n in 1..=23 {
        let (frame, result) = host
            .seal(&mut w, &mut sim, vec![], true, &mut sink)
            .unwrap();
        assert_eq!(result.days, 1);
        replica.insert(frame).unwrap();
        replica
            .apply_next(&mut replica_world, &mut replica_sim, &mut sink)
            .unwrap()
            .unwrap();
        if n == 21 {
            let saved = SavedGame::capture(&w, &sim, "FRA")
                .restore(&opening)
                .unwrap();
            assert_eq!(saved.world.political_changes("ENG").unwrap().2, base - 100);
        }
        assert_eq!(
            w.political_changes("ENG").unwrap().2,
            if n < 23 { base - 100 } else { base }
        );
        assert_eq!(
            w.political_changes("ENG"),
            replica_world.political_changes("ENG")
        );
        assert_eq!(
            w.country("ENG").unwrap().legitimacy_milli,
            replica_world.country("ENG").unwrap().legitimacy_milli
        );
    }
    fs::write(
        overlay.path().join("common/static_modifiers/b.txt"),
        "discontent_sowed = {}",
    )
    .unwrap();
    assert!(quote(&setup(&open())).is_err());
}

#[test]
#[ignore = "requires EU4_GAME_DIR 1.37.5"]
fn late_bookmark_covert_actions_apply_once_to_the_foreign_country() {
    use augustus_core::{ModifierSource, ModifierValue};
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let game = rules.opening(Some("1804.5.18"), None, None).unwrap();
    let date = game.start_date();
    let mut w = game.into_world();
    let pair = NetworkKey::new("FRA", "HAB");
    for (kind, id, base, key, value, expires) in [
        (
            CovertKind::SowDiscontent,
            "discontent_sowed",
            80000,
            ModifierKey::GlobalUnrest,
            ModifierValue::Flat(Money::from(2)),
            date.checked_add_days(1825),
        ),
        (
            CovertKind::SabotageRecruitment,
            "recruitment_sabotaged",
            80000,
            ModifierKey::ManpowerRecoverySpeed,
            ModifierValue::Permille(-200),
            date.checked_add_months(60),
        ),
        (
            CovertKind::SabotageReputation,
            "reputation_sabotaged",
            60000,
            ModifierKey::DiplomaticReputation,
            ModifierValue::Flat(Money::from(-3)),
            date.checked_add_days(1825),
        ),
    ] {
        w.adjust_spy_network(&pair, 100000).unwrap();
        let order = w
            .quote_covert("FRA", "HAB", kind.clone(), CovertSelection::None, date)
            .unwrap();
        let price = order.quote().network_milli;
        assert!(price > 0 && price <= base);
        assert_eq!(order.quote().expires_on, expires);
        w.execute_covert("FRA", &order, date, None).unwrap();
        assert_eq!(w.spy_network(&pair).balance_milli, 100000 - price);
        let rows = |tag: &str| {
            w.country_modifier_breakdown(tag, key)
                .unwrap()
                .entries
                .into_iter()
                .filter(|m| matches!(&m.source,ModifierSource::TimedModifier{id:name} if name==id))
                .map(|m| m.value)
                .collect::<Vec<_>>()
        };
        assert_eq!(rows("HAB"), [value]);
        assert!(rows("FRA").is_empty());
        assert!(
            w.quote_covert("FRA", "HAB", kind, CovertSelection::None, date)
                .is_err()
        );
        println!("{id} {price} {expires:?}");
    }
}
