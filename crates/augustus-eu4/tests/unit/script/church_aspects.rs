// SPDX-License-Identifier: GPL-3.0-only

use super::FaithResourceKind;

#[test]
#[ignore = "requires EU4 1.37.5 and the seven bundled rule packs"]
fn real_church_aspects() {
    use crate::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::env::var_os("EU4_GAME_DIR").unwrap();
    for (preset, active) in [
        (RulesPreset::PureFiles, false),
        (RulesPreset::Base1375Free, true),
    ] {
        let mounted = assemble_rules(
            std::path::Path::new(&root),
            &ModCatalog::default(),
            preset.selection(),
        )
        .unwrap();
        let (catalog, _) = crate::compile_script_catalog(&mounted.stack);
        let rules = &catalog.faith_rules;
        let church = &rules.church;
        assert_eq!(church.aspects.len(), 16);
        assert_eq!(
            church
                .aspects
                .values()
                .filter(|d| !d.requires_unlock)
                .count(),
            15
        );
        assert!(church.aspects["anglican_aspect"].requires_unlock);
        assert_eq!(
            church.aspects["organised_through_bishops_aspect"].days,
            3650
        );
        for d in church.aspects.values() {
            assert_eq!(d.cost_micro, 100_000_000);
            assert!(!d.modifiers.is_empty());
            let buff = &catalog.modifiers[&d.buff];
            assert!(
                buff.invalid_keys.is_empty() && buff.unsupported_keys.is_empty(),
                "{buff:?}"
            );
        }
        assert_eq!(
            (
                rules.params.church_max,
                church.slots,
                church.removal_micro,
                church.rate_micro
            ),
            (Some(200_000_000), 3, 0, 100_000)
        );
        assert_eq!(
            rules.features["protestant"].active_resource() == Some(FaithResourceKind::ChurchPower),
            active
        );
        assert_ne!(
            rules.features["reformed"].active_resource(),
            Some(FaithResourceKind::ChurchPower)
        );
        for name in ["protestant", "reformed"] {
            let r = &rules.centers[name];
            assert_eq!(
                (r.distance, r.speed_micro, r.base, r.weights.len()),
                (150, 2_500_000, 2_000_000, 22)
            );
        }
        use augustus_core::{
            AspectChange, Faith, FaithBlock, FaithChangeOrigin, FaithHistoryOp, ReligionRules,
        };
        let sample = crate::script::tests::opening(&[], "1444.11.11");
        let date = sample.start_date();
        let mut world = sample
            .state()
            .clone()
            .with_script_catalog(catalog)
            .with_religion_rules(ReligionRules {
                faiths: ["protestant", "catholic"]
                    .map(|id| {
                        (
                            id.to_string(),
                            Faith {
                                group: "christian".into(),
                                ..Default::default()
                            },
                        )
                    })
                    .into(),
                ..Default::default()
            })
            .with_age_rules(Default::default(), date);
        world
            .change_state_religion("FRA", "protestant", date, FaithChangeOrigin::Manual, None)
            .unwrap();
        let action = AspectChange::Add("organised_through_bishops_aspect".into());
        if !active {
            assert_eq!(
                world.quote_church_aspect(
                    "FRA",
                    &action,
                    world.faith_resources("FRA").unwrap().revision()
                ),
                Err(FaithBlock::Inactive)
            );
            continue;
        }
        let power = FaithResourceKind::ChurchPower;
        assert!(
            world
                .install_opening_faith_history(
                    "FRA",
                    &[
                        FaithHistoryOp::SetReligion("protestant".into()),
                        FaithHistoryOp::Adjust {
                            kind: power,
                            delta_micro: 200_000_000
                        }
                    ]
                )
                .unwrap()
                .is_empty()
        );
        let revision = world.faith_resource("FRA", power).unwrap().revision;
        assert_eq!(
            world.quote_church_aspect(
                "FRA",
                &AspectChange::Add("anglican_aspect".into()),
                revision
            ),
            Err(FaithBlock::ConditionFailed)
        );
        world
            .change_church_aspect("FRA", action, revision, date)
            .unwrap();
        assert_eq!(
            world.faith_resource("FRA", power).unwrap().value_micro,
            100_000_000
        );
        assert!(
            world.script_state().country_modifiers["FRA"]
                .iter()
                .any(|m| m.id == "organised_through_bishops_aspect_modifier"
                    && m.expires_on == date.checked_add_days(3650))
        );
    }
}
