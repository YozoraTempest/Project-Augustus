// SPDX-License-Identifier: GPL-3.0-only
use std::{fs, path::Path};

pub const COURT: &str = "dlc/a/court.zip";
pub const COUNCIL: &str = "dlc/b/council.zip";
pub const SPECIAL: &str = "dlc/c/special.zip";

pub fn installation() -> tempfile::TempDir {
    fn copy(src: &Path, dst: &Path) {
        fs::create_dir_all(dst).unwrap();
        for entry in fs::read_dir(src).unwrap() {
            let entry = entry.unwrap();
            let target = dst.join(entry.file_name());
            if entry.path().is_dir() {
                copy(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }
    let root = tempfile::tempdir().unwrap();
    copy(
        Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/mini_eu4"
        )),
        root.path(),
    );
    let write = |file: &str, text: &str| {
        let path = root.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    for (id, name) in [
        (COURT, "Mandate of Heaven"),
        (COUNCIL, "Common Sense"),
        (SPECIAL, "Domination"),
        ("builtin_dlc/art.zip", "Portraits"),
    ] {
        write(
            &id.replace(".zip", ".dlc"),
            &format!(r#"name = "Expansion - {name}" archive = "{id}""#),
        );
        // Original empty ZIP. All gameplay gates are in the base declarations.
        write(id, "PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0");
    }
    write(
        "dlc_load.json",
        r#"{"enabled_dlcs":["Common Sense","Mandate of Heaven"],"enabled_mods":[]}"#,
    );
    write(
        "history/countries/FRA - Fen.txt",
        "capital = 2 technology_group = belt government = monarchy add_government_reform = assembly",
    );
    write(
        "history/countries/ENG - Ember.txt",
        "capital = 5 technology_group = belt government = monarchy add_government_reform = court",
    );
    write(
        "history/diplomacy/celestial_empire.txt",
        "1444.1.1 = { celestial_emperor = ENG }",
    );
    write(
        "common/governments/order.txt",
        "monarchy = { basic_reform = throne reform_levels = { tier = { reforms = { court assembly } } } }",
    );
    write(
        "common/government_reforms/order.txt",
        r#"
        throne = { basic_reform = yes monarchy = yes }
        court = { has_meritocracy = yes }
        assembly = {
            conditional = { allow = { has_dlc = "Common Sense" NOT = { has_dlc = "Domination" } } has_parliament = yes }
            conditional = { allow = { has_dlc = "Domination" } has_parliament = yes custom_attributes = { english_parliament = yes } }
        }
    "#,
    );
    write(
        "common/defines/mandate.lua",
        "NDefines.NDiplomacy.CELESTIAL_EMPIRE_DEFAULT_INFLUENCE = 57",
    );
    write(
        "common/decrees/order.txt",
        "fund_new_centers_of_education_decree = { cost = 12 duration = 40 modifier = { technology_cost = -0.01 } }",
    );
    let map = fs::read_to_string(root.path().join("map/default.map")).unwrap();
    write(
        "map/default.map",
        &format!("{map}\ncontinent = \"continent.txt\""),
    );
    write("map/continent.txt", "island = { 1 2 3 4 5 6 }");
    write(
        "common/parliament_issues/island.txt",
        "roads = { category = 2 allow = {} }",
    );
    write(
        "common/static_modifiers/assembly.txt",
        "seat_in_parliament = { local_tax_modifier = 0.07 }",
    );
    write(
        "common/scripted_triggers/assembly.txt",
        "has_reached_seat_threshold = { current_size_of_parliament = 2 }",
    );
    root
}
