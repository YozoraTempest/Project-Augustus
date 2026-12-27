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
