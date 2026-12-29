// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{ModifierKey, ModifierValue, Money, ParliamentGapCode};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

fn opening(overlays: &[(&str, &str, bool)]) -> Result<OpeningWorld, augustus_eu4::Error> {
    let root = tempfile::tempdir().unwrap();
    let mut layers = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .layers()
    .to_vec();
    for (index, &(file, text, replace)) in overlays.iter().enumerate() {
        let path = root.path().join(index.to_string());
        let dir = path.join("common/static_modifiers");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(file), text).unwrap();
        if index == 0 {
            let issues = path.join("common/parliament_issues");
            std::fs::create_dir_all(&issues).unwrap();
            std::fs::write(
                issues.join("a.txt"),
                "river = { category = 2 allow = {} backing_percentage = 0 }",
            )
            .unwrap();
        }
        layers.push(ContentLayer {
            id: format!("overlay_{index}"),
            kind: LayerKind::Mod,
            source: MountSource::Directory(path),
            replace_paths: if replace {
                vec!["common/static_modifiers".into()]
            } else {
                vec![]
            },
        });
    }
    OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .map(|(game, _)| game)
}

#[test]
fn capacity_bases_do_not_reenter_country_modifiers() {
    let game = opening(&[(
        "z.txt",
        "base_values = {
        missionaries = 3 num_of_parliament_issues = 7
        max_absolutism = 71 monthly_splendor = 6 num_accepted_cultures = 4
        global_missionary_strength = 0.03 local_missionary_strength = 0.09
    }",
        false,
    )])
    .unwrap();
    let world = game.state();
    assert_eq!(world.religion_rules().base_missionaries, 3);
    assert_eq!(
        world.script_catalog().parliament_rules.params.issue_base,
        Some(7)
    );
    assert_eq!(world.age_rules().base_max_absolutism, 71);
    assert_eq!(world.age_rules().base_monthly_splendor, 6);
    assert_eq!(world.culture_rules().base_max_accepted_cultures, 4);
    assert_eq!(
        world
            .country_modifier_breakdown("FRA", ModifierKey::GlobalMissionaryStrength)
            .unwrap()
            .permille_total,
        30
    );
    let totals = [
        ModifierKey::Missionaries,
        ModifierKey::NumOfParliamentIssues,
    ]
    .map(|key| {
        world
            .country_modifier_breakdown("FRA", key)
            .unwrap()
            .flat_total
    });
    assert_eq!(totals, [Money::ZERO; 2]);
}

#[test]
fn capacity_overrides_keep_legacy_path_order_separate_from_current_layers() {
    use ModifierKey::{GlobalTaxIncome, Missionaries, NumOfParliamentIssues};
    let z = (
        "z.txt",
        "base_values = { missionaries = 3 num_of_parliament_issues = 7 global_tax_income = 4 }",
        false,
    );
    let a = (
        "a.txt",
        "base_values = { missionaries = 0 num_of_parliament_issues = 2 global_tax_income = -1.5 }
        base_values = { merchants = 3 }",
        false,
    );
    for (layers, missionaries, issues, tax) in
        [([z, a], 0, None, "-1.5"), ([a, z], 3, Some(7), "4")]
    {
        let game = opening(&layers).unwrap();
        let world = game.state();
        assert_eq!(world.religion_rules().base_missionaries, missionaries);
        assert_eq!(
            world.script_catalog().parliament_rules.params.issue_base,
            issues
        );
        assert_eq!(
            world
                .country_modifier_breakdown("FRA", GlobalTaxIncome)
                .unwrap()
                .flat_total,
            tax.parse::<Money>().unwrap()
        );
        for (key, legacy) in [(Missionaries, 3), (NumOfParliamentIssues, 7)] {
            assert_eq!(
                world.economy_rules().legacy_capacity_modifiers.get(&key),
                Some(&ModifierValue::Flat(Money::from(legacy)))
            );
            assert!(
                world
                    .country_modifier_breakdown("FRA", key)
                    .unwrap()
                    .entries
                    .is_empty()
            );
        }
    }
}

#[test]
fn capacity_removal_zero_and_invalid_parameters_have_distinct_results() {
    let low = (
        "z.txt",
        "base_values = { missionaries = 5 num_of_parliament_issues = 8 }",
        false,
    );
    for high in [
        ("z.txt", "base_values = { merchants = 1 }", false),
        (
            "a.txt",
            "base_values = { global_manpower = 8 } all_nations = { land_forcelimit = 4 } development = { land_forcelimit = 0.2 }",
            true,
        ),
    ] {
        let game = opening(&[low, high]).unwrap();
        let world = game.state();
        assert_eq!(world.religion_rules().base_missionaries, 1);
        assert_eq!(
            world.script_catalog().parliament_rules.params.issue_base,
            None
        );
        assert!(world.economy_rules().legacy_capacity_modifiers.is_empty());
    }
    for (raw, count) in [("0", Some(0)), ("-1.25", None), ("invalid", None)] {
        let text = format!("base_values = {{ missionaries = 0 num_of_parliament_issues = {raw} }}");
        let game = opening(&[low, ("zz.txt", &text, false)]).unwrap();
        let world = game.state();
        assert_eq!(world.religion_rules().base_missionaries, 0);
        let parliament = &world.script_catalog().parliament_rules;
        assert_eq!(parliament.params.issue_base, count);
        assert_eq!(
            parliament
                .support
                .gaps
                .iter()
                .any(|gap| gap.code == ParliamentGapCode::InvalidParameter
                    && gap.key == "num_of_parliament_issues"),
            count.is_none()
        );
        assert_eq!(
            world.economy_rules().legacy_capacity_modifiers[&ModifierKey::NumOfParliamentIssues],
            ModifierValue::Flat(Money::from(count.unwrap_or(8)))
        );
    }
    let Err(error) = opening(&[("z.txt", "base_values = { missionaries = invalid }", false)])
    else {
        panic!("invalid missionary base accepted")
    };
    assert!(error.to_string().contains("missionaries"), "{error}");
}
