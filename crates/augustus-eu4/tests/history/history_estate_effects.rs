// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{CountryEstateState, World};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

fn scenario(replay: &str, files: &[(&str, &str)]) -> (ContentStack, tempfile::TempDir) {
    let overlay = tempfile::tempdir().unwrap();
    let write = |path: &str, text: &str| {
        let path = overlay.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    for (path, text) in [
        (
            "common/defines/history.lua",
            "NDefines.NCountry.ESTATE_MIN_DISTRIBUTED_CROWNLAND = 30",
        ),
        (
            "common/governments/charters.txt",
            "monarchy = { reform_levels = { first = { reforms = { crown steward } } } }",
        ),
        (
            "common/government_reforms/charters.txt",
            "crown = {} steward = { custom_attributes = { fen_charter = yes } }",
        ),
        (
            "common/estates/charters.txt",
            "estate_guild = { trigger = { always = yes } privileges = { reed_charter } }
          estate_stewards = { trigger = { has_government_attribute = fen_charter } }",
        ),
        ("common/estate_privileges/charters.txt", "reed_charter = {}"),
    ] {
        write(path, text);
    }
    for &(path, text) in files {
        write(path, text);
    }
    write(
        "history/countries/FRA - Fen.txt",
        &format!(
            "capital = 2 technology_group = belt government = monarchy
                  add_government_reform = steward {replay}"
        ),
    );
    write(
        "history/countries/ENG - Ember.txt",
        &format!(
            "capital = 5 technology_group = belt government = monarchy
                  add_government_reform = crown {replay}"
        ),
    );
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "estate_history".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    (ContentStack::from_layers(layers), overlay)
}

fn open(stack: &ContentStack, date: &str) -> World {
    OpeningWorld::load_requested(stack, Some(date), None, None)
        .unwrap()
        .0
        .into_world()
}

fn estate<'a>(world: &'a World, tag: &str) -> &'a CountryEstateState {
    &world.estates().countries[tag]
}

#[test]
fn opening_estate_land_uses_the_first_matching_macro_branch_in_history_order() {
    let (stack, overlay) = scenario(
        "1444.11.12 = {
             award_charter_land = { amount = 40 }
             change_estate_land_share = { estate = estate_guild share = -3 }
         }",
        &[(
            "common/scripted_effects/charters.txt",
            r#"
             award_charter_land = {
                 if = { limit = { has_dlc = Winter } }
                 else_if = {
                     limit = { has_estate = estate_stewards }
                     change_estate_land_share = { estate = estate_stewards share = $amount$ }
                 }
                 else = {
                     change_estate_land_share = { estate = estate_guild share = $amount$ }
                 }
             }
        "#,
        )],
    );
    let before = open(&stack, "1444.11.11");
    assert_eq!(
        estate(&before, "FRA").slots["estate_stewards"].land_share_milli,
        35_000
    );
    let active = open(&stack, "1444.11.12");
    assert_eq!(
        estate(&active, "FRA").slots["estate_stewards"].land_share_milli,
        65_000
    );
    assert_eq!(estate(&active, "FRA").crown_land_milli, 3_000);
    assert_eq!(
        estate(&active, "ENG").slots["estate_guild"].land_share_milli,
        97_000
    );
    assert!(!estate(&active, "ENG").slots.contains_key("estate_stewards"));

    let dlc = tempfile::tempdir().unwrap();
    let mut layers = stack.layers().to_vec();
    layers.insert(
        1,
        ContentLayer {
            id: "Winter".into(),
            kind: LayerKind::Dlc,
            source: MountSource::Directory(dlc.path().into()),
            replace_paths: vec![],
        },
    );
    let winter = open(&ContentStack::from_layers(layers), "1444.11.12");
    assert_eq!(
        estate(&winter, "FRA").slots["estate_stewards"].land_share_milli,
        35_000
    );
    assert_eq!(estate(&winter, "FRA").crown_land_milli, 33_000);

    fs::write(
        overlay.path().join("common/scripted_effects/charters.txt"),
        "award_charter_land = {
             change_estate_land_share = { estate = estate_guild share = 5 }
         }",
    )
    .unwrap();
    let rebound = open(&stack, "1444.11.12");
    assert_eq!(
        estate(&rebound, "FRA").slots["estate_guild"].land_share_milli,
        37_000
    );
    assert_eq!(
        estate(&rebound, "FRA").slots["estate_stewards"].land_share_milli,
        35_000
    );
}

#[test]
fn opening_privilege_requires_the_active_government_attribute() {
    let (stack, _overlay) = scenario(
        "1444.11.12 = {
             if = {
                 limit = { has_government_attribute = fen_charter NOT = { has_dlc = Winter } }
                 set_estate_privilege = reed_charter
             }
         }",
        &[],
    );
    let before = open(&stack, "1444.11.11");
    let active = open(&stack, "1444.11.12");
    assert!(
        estate(&before, "FRA").slots["estate_guild"]
            .privileges
            .is_empty()
    );
    let held = &estate(&active, "FRA").slots["estate_guild"].privileges;
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].id, "reed_charter");
    assert!(
        estate(&active, "ENG").slots["estate_guild"]
            .privileges
            .is_empty()
    );
}

#[test]
fn opening_privilege_applies_and_revokes_province_effects_by_religion_group() {
    use augustus_core::ModifierKey::{GlobalMissionaryStrength, LocalReligiousUnityContribution};

    let (stack, _overlay) = scenario(
        "religion = dawn
         1444.10.1 = { if = { limit = { tag = FRA } set_estate_privilege = reed_charter } }
         1444.11.12 = { remove_estate_privilege = reed_charter }",
        &[
            (
                "common/religions/sky.txt",
                "day = { dawn = { icon = 1 } noon = { icon = 2 } } night = { moon = { icon = 3 } }",
            ),
            (
                "history/provinces/1 - Dawn.txt",
                "owner = FRA base_tax = 3 base_production = 1 base_manpower = 1 religion = moon",
            ),
            (
                "history/provinces/2 - Lark.txt",
                "owner = FRA base_tax = 3 base_production = 1 base_manpower = 1 religion = dawn",
            ),
            (
                "history/provinces/3 - Gale.txt",
                "owner = FRA base_tax = 3 base_production = 1 base_manpower = 1 religion = noon",
            ),
            (
                "history/provinces/4 - Rose.txt",
                "owner = ENG base_tax = 3 base_production = 1 base_manpower = 1 religion = moon",
            ),
            (
                "common/event_modifiers/charters.txt",
                "reed_sanctuary = { local_missionary_strength = -0.37 local_religious_unity_contribution = -1 }",
            ),
            (
                "common/estate_privileges/charters.txt",
                "reed_charter = {
                 on_granted_province = {
                     if = {
                         limit = { NOT = { religion_group = root } }
                         add_province_modifier = { name = reed_sanctuary duration = -1 }
                     }
                 }
                 on_revoked_province = { remove_province_modifier = reed_sanctuary }
             }",
            ),
        ],
    );
    let rate = |world: &World, id, key| {
        let owner = world.province(id).unwrap().owner.as_deref().unwrap();
        world
            .province_modifier_breakdown(id, key)
            .unwrap()
            .permille_total
            - world
                .country_modifier_breakdown(owner, key)
                .unwrap()
                .permille_total
    };
    let active = open(&stack, "1444.11.11");
    assert_eq!(rate(&active, 1, GlobalMissionaryStrength), -370);
    assert_eq!(rate(&active, 1, LocalReligiousUnityContribution), -1000);
    for id in [2, 3, 4] {
        assert_eq!(rate(&active, id, GlobalMissionaryStrength), 0);
    }
    let revoked = open(&stack, "1444.11.12");
    assert_eq!(rate(&revoked, 1, GlobalMissionaryStrength), 0);
    assert!(
        active.religious_unity_permille("FRA").unwrap()
            > revoked.religious_unity_permille("FRA").unwrap()
    );
}
