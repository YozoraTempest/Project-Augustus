// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{ModifierKey, ModifierValue, Money, SubjectKind, script::TriggerExpr};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn history_keeps_custom_type_and_uses_its_inherited_relation_slot_rule() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "common/subject_types/00_subjects.txt",
            "harbor_charter = {}
             harbor_charter = { copy_from = coastal_guard annex_cost_per_development = 2.5 }
             coastal_guard = {
                 copy_from = default count = vassal
                 modifier_overlord = clear
                 modifier_overlord = { modifier = port_dues }
                 modifier_overlord = { modifier = war_dues trigger = { always = no } }
                 takes_diplo_slot = no can_be_annexed = yes
                 diplomacy_overlord_sprite = GFX_test_overlord
                 diplomacy_subject_sprite = GFX_test_subject
                 sprite = GFX_test_coastal_guard is_potential_overlord = { always = no }
             }
             default = {
                 joins_overlords_wars = no
                 modifier_overlord = { modifier = war_dues }
             }",
        ),
        (
            "common/subject_types/01_charter_override.txt",
            "harbor_charter = {
                diplomacy_subject_sprite = GFX_test_charter
                base_liberty_desire = 17
                modifier_overlord = { modifier = port_dues }
                modifier_overlord = { modifier = harbor_register }
            }",
        ),
        (
            "common/static_modifiers/coastal.txt",
            "port_dues = { pronoia_amount_check_influence = 2 }
             war_dues = { pronoia_amount_check_influence = 17 }
             harbor_register = { soyurghals_amount_check_influence = 3 num_of_pronoiars = 7 }",
        ),
        (
            "history/diplomacy/charter.txt",
            "dependency = { first = FRA second = ENG start_date = 1444.11.11
                            subject_type = harbor_charter }",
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
        id: "subject-test".into(),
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
    let world = opening.state();
    let tie = world.diplomacy().subject("ENG").unwrap();
    assert_eq!(tie.overlord, "FRA");
    assert_eq!(tie.kind, SubjectKind::Vassal);
    assert_eq!(tie.script_type_id(), "harbor_charter");
    assert_eq!(world.diplomacy().used_relation_slots("FRA"), 0);
    let total = |tag, key| {
        world
            .country_modifier_breakdown(tag, key)
            .unwrap()
            .flat_total
    };
    assert_eq!(
        total("FRA", ModifierKey::PronoiaAmountCheckInfluence),
        Money::from(4)
    );
    assert_eq!(
        total("FRA", ModifierKey::SoyurghalsAmountCheckInfluence),
        Money::from(3)
    );
    assert_eq!(
        total("ENG", ModifierKey::PronoiaAmountCheckInfluence),
        Money::ZERO
    );
    assert!(
        world
            .country_modifier_breakdown("FRA", ModifierKey::NumOfPronoiars)
            .unwrap()
            .entries
            .iter()
            .any(|entry| entry.value == ModifierValue::Flat(Money::from(7)))
    );
    let rules = &world.diplomacy_rules().subject_types[tie.script_type_id()];
    assert!(rules.can_be_annexed);
    assert!(!rules.joins_overlords_wars);
    assert_eq!(rules.base_liberty_desire, Money::from(17));
    assert_eq!(rules.annex_cost_per_development, Money::new(25, 1));
    assert_eq!(rules.count, None);
    assert_eq!(rules.is_potential_overlord, None::<TriggerExpr>);
    assert_eq!(
        opening.subject_type_sprite(tie.script_type_id()),
        Some("GFX_test_coastal_guard")
    );
    for (tag, other, icon) in [
        ("FRA", "ENG", "GFX_test_overlord"),
        ("ENG", "FRA", "GFX_test_charter"),
    ] {
        assert!(
            opening
                .country_presentation(tag)
                .unwrap()
                .diplomacy
                .iter()
                .any(|tie| tie.other == other && tie.icon == icon)
        );
    }
}
