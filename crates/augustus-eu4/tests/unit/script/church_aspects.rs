// SPDX-License-Identifier: GPL-3.0-only

use super::FaithResourceKind;
use augustus_core::{Faith, ReligionRules};

fn religions() -> ReligionRules {
    ReligionRules {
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
    }
}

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
        let real = active.then(|| {
            crate::world::OpeningWorld::load_requested(&mounted.stack, Some("1618.1.1"), None, None)
                .unwrap()
                .0
        });
        let mut world = if let Some(opening) = &real {
            opening.state().clone()
        } else {
            let (catalog, _) = crate::compile_script_catalog(&mounted.stack);
            let sample = crate::script::tests::opening(&[], "1444.11.11");
            sample
                .state()
                .clone()
                .with_script_catalog(catalog)
                .with_religion_rules(religions())
                .with_age_rules(Default::default(), sample.start_date())
        };
        let catalog = world.script_catalog();
        let rules = &catalog.faith_rules;
        let church = &rules.church;
        assert_eq!(church.aspects.len(), 16);
        assert_eq!(
            church
                .aspects
                .values()
                .filter(|d| matches!(
                    d.potential,
                    augustus_core::script::TriggerExpr::Always(true)
                ))
                .count(),
            15
        );
        for d in church.aspects.values() {
            assert_eq!(d.cost_micro, 100_000_000);
            assert!(!d.modifiers.is_empty());
            let audit = catalog.audit_effects(&d.effect);
            assert!(audit.is_supported(), "{audit:?}");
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
        use augustus_core::{AspectChange, FaithBlock, FaithChangeOrigin, FaithHistoryOp};
        let date = real.as_ref().map_or_else(
            || augustus_core::GameDate::new(1444, 11, 11).unwrap(),
            |opening| opening.start_date(),
        );
        let action = AspectChange::Add("organised_through_bishops_aspect".into());
        let Some(real) = real else {
            world
                .change_state_religion("FRA", "protestant", date, FaithChangeOrigin::Manual, None)
                .unwrap();
            assert_eq!(
                world.quote_church_aspect(
                    "FRA",
                    &action,
                    world.faith_resources("FRA").unwrap().revision(),
                    date
                ),
                Err(FaithBlock::Inactive)
            );
            continue;
        };
        let power = FaithResourceKind::ChurchPower;
        assert!(
            world
                .install_opening_faith_history(
                    "ENG",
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
        let revision = world.faith_resource("ENG", power).unwrap().revision;
        assert_eq!(
            world.quote_church_aspect(
                "ENG",
                &AspectChange::Add("anglican_aspect".into()),
                revision,
                date
            ),
            Err(FaithBlock::ConditionFailed)
        );
        world
            .change_church_aspect("ENG", action, revision, date)
            .unwrap();
        assert_eq!(
            world.faith_resource("ENG", power).unwrap().value_micro,
            100_000_000
        );
        assert!(
            world.script_state().country_modifiers["ENG"]
                .iter()
                .any(|m| m.id == "organised_through_bishops_aspect_modifier"
                    && m.expires_on == date.checked_add_days(3650))
        );
        // Supply mission availability only. Use the 1618 country, assembled
        // government and complete original effect, including the estate branch.
        use augustus_core::{Command, script::TriggerExpr};
        let mission = "eng_piety_of_the_state";
        let def = &real.state().mission_catalog().missions[mission];
        let audit = world.script_catalog().audit_effects(&def.effect);
        assert!(audit.is_supported(), "{audit:?} {:?}", def.effect);
        let missions = augustus_core::MissionCatalog {
            files: 1,
            series: vec![augustus_core::MissionSeriesDef {
                id: def.series_id.clone(),
                slot: def.slot,
                generic: false,
                ai: true,
                has_country_shield: false,
                potential: TriggerExpr::Always(true),
                mission_ids: vec![mission.into()],
            }],
            missions: [(
                mission.into(),
                augustus_core::MissionDef {
                    id: mission.into(),
                    series_id: def.series_id.clone(),
                    slot: def.slot,
                    position: def.position,
                    art_key: String::new(),
                    required_missions: vec![],
                    provinces_to_highlight: None,
                    trigger: TriggerExpr::Always(true),
                    effect: def.effect.clone(),
                },
            )]
            .into(),
        };
        let mut world = world.with_mission_catalog(missions);
        world
            .execute_with_events(
                Command::CompleteMission {
                    country: "ENG".into(),
                    mission_id: mission.into(),
                },
                date,
                None,
            )
            .unwrap();
        let flags = &world.script_state().country_flags["ENG"];
        assert!(flags.contains("unlocked_church_aspect_anglican_aspect"));
        assert!(flags.contains("unlocked_church_aspect_spread_the_book_of_common_prayer"));
        assert!(
            flags.contains("unlocked_anglican_state_church_reform")
                || flags.contains("unlocked_english_conciliarism_reform")
        );
        let balance = world.faith_resource("ENG", power).unwrap();
        assert_eq!(balance.value_micro, 200_000_000);
        let revision = balance.revision;
        world
            .execute_with_events(
                Command::ChangeChurchAspect {
                    country: "ENG".into(),
                    action: AspectChange::Replace {
                        old: "organised_through_bishops_aspect".into(),
                        new: "anglican_aspect".into(),
                    },
                    revision,
                },
                date,
                None,
            )
            .unwrap();
        assert_eq!(
            world.faith_resource("ENG", power).unwrap().value_micro,
            100_000_000
        );
        let buffs = &world.script_state().country_modifiers["ENG"];
        assert!(
            !buffs
                .iter()
                .any(|m| m.id == "organised_through_bishops_aspect_modifier")
        );
        assert!(
            buffs
                .iter()
                .any(|m| m.id == "anglican_aspect_aspect_modifier")
        );
    }
}

#[test]
fn scripted_unlock_is_independent_of_equipment_and_preview() {
    use augustus_core::Command;
    let opening = crate::script::tests::opening(
        &[
            (
                "common/scripted_effects/pledge.txt",
                r#"
            unlock_church_aspect = { hidden_effect = { pledge = { name = $church_aspect$ } } }
            pledge = { set_country_flag = charter_$name$ }
        "#,
            ),
            (
                "common/scripted_triggers/pledge.txt",
                "has_unlocked_church_aspect = { has_country_flag = charter_$church_aspect$ }",
            ),
            (
                "decisions/pledge.txt",
                r#"country_decisions = {
            pledge_a = { effect = {
                tooltip = { unlock_church_aspect = { church_aspect = preview } }
                hidden_effect = {
                    unlock_church_aspect = { church_aspect = river }
                    unlock_church_aspect = { church_aspect = hill }
                }
            } }
            ratify = { allow = {
                has_unlocked_church_aspect = { church_aspect = river }
                has_unlocked_church_aspect = { church_aspect = hill }
                NOT = { has_unlocked_church_aspect = { church_aspect = preview } }
            } effect = { set_country_flag = ratified } }
        }"#,
            ),
        ],
        "1444.11.11",
    );
    let mut w = opening.state().clone();
    let cmd = |id: &str| Command::EnactDecision {
        country: "FRA".into(),
        decision_id: id.into(),
    };
    let date = opening.start_date();
    assert!(w.execute_with_events(cmd("ratify"), date, None).is_err());
    w.execute_with_events(cmd("pledge_a"), date, None).unwrap();
    w.execute_with_events(cmd("ratify"), date, None).unwrap();
    let flags = &w.script_state().country_flags["FRA"];
    assert!(
        flags.contains("charter_river")
            && flags.contains("charter_hill")
            && flags.contains("ratified")
    );
    assert!(!flags.contains("charter_preview"));
    assert!(w.church_account("FRA").is_none());
}

#[test]
fn aspect_macros_follow_layer_order_and_fail_closed_after_replacement() {
    use crate::content::{ContentLayer, ContentStack, LayerKind, MountSource};
    use augustus_core::{AspectChange, Command, FaithChangeOrigin, FaithHistoryOp};
    use std::fs;
    let temp = tempfile::tempdir().unwrap();
    let file = |layer: &str, path: &str, source: &str| {
        let path = temp.path().join(layer).join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    };
    file(
        "base",
        "common/defines.lua",
        "NDefines = { NReligion = { MAX_CHURCH_POWER = 200, MAX_UNLOCKED_ASPECTS = 2, ASPECT_REMOVE_COST = 5, CHURCH_POWER_RATE_SCALE = 0.1, }, }",
    );
    file(
        "base",
        "common/religions/river.txt",
        "christian = { protestant = { icon = 1 uses_church_power = yes aspects_name = river aspects = { ferry bridge } } }",
    );
    file(
        "base",
        "common/static_modifiers/river.txt",
        "wake = { discipline = 0.01 } toll = { discipline = 0.02 }",
    );
    file(
        "base",
        "decisions/river.txt",
        "country_decisions = {
            charter = { effect = { unlock_church_aspect = { church_aspect = bridge } } }
            appoint = { effect = { remove_church_aspect = random add_church_aspect = bridge } }
        }",
    );
    file(
        "base",
        "common/church_aspects/river.txt",
        r#"
        ferry = { cost = 10 modifier = { discipline = 0.01 } effect = { add_country_modifier = { name = wake duration = 20 } } }
        bridge = { cost = 30 modifier = { discipline = 0.02 }
            potential = { has_unlocked_church_aspect = { church_aspect = bridge } NOT = { has_country_flag = closed } }
            effect = { hidden_effect = {
                add_country_modifier = { name = toll duration = 11 }
                clr_protestant_aspects_buffs = yes
            } }
        }
    "#,
    );
    for (name, path, remove) in [("east", "z", "wake"), ("west", "a", "toll")] {
        file(
            name,
            &format!("common/scripted_effects/{path}.txt"),
            &format!(
                r#"
            unlock_church_aspect = {{ set_country_flag = {name}_$church_aspect$ }}
            clr_protestant_aspects_buffs = {{
                if = {{ limit = {{ has_church_aspect = bridge NOT = {{ has_church_aspect = ferry }} }}
                    remove_country_modifier = {remove}
                }}
            }}
        "#
            ),
        );
        file(
            name,
            "common/scripted_triggers/gate.txt",
            &format!(
                "has_unlocked_church_aspect = {{ has_country_flag = {name}_$church_aspect$ }}"
            ),
        );
    }
    let stack = |names: &[&str], replace: bool| {
        ContentStack::from_layers(
            names
                .iter()
                .map(|&id| ContentLayer {
                    id: id.into(),
                    kind: if id == "Common Sense" {
                        LayerKind::Dlc
                    } else {
                        LayerKind::Mod
                    },
                    source: MountSource::Directory(temp.path().join(id)),
                    replace_paths: if replace && id == "last" {
                        vec![
                            "common/scripted_effects".into(),
                            "common/scripted_triggers".into(),
                        ]
                    } else {
                        vec![]
                    },
                })
                .collect(),
        )
    };
    for id in ["Common Sense", "last"] {
        fs::create_dir_all(temp.path().join(id)).unwrap();
    }
    let opening = crate::script::tests::opening(&[], "1444.11.11");
    let date = opening.start_date();
    let power = FaithResourceKind::ChurchPower;
    for (low, high, retained) in [("east", "west", "wake"), ("west", "east", "toll")] {
        let (catalog, _) =
            crate::compile_script_catalog(&stack(&["Common Sense", "base", low, high], false));
        let mut world = opening
            .state()
            .clone()
            .with_script_catalog(catalog)
            .with_religion_rules(religions())
            .with_age_rules(Default::default(), date);
        world
            .change_state_religion("FRA", "protestant", date, FaithChangeOrigin::Manual, None)
            .unwrap();
        world
            .install_opening_faith_history(
                "FRA",
                &[
                    FaithHistoryOp::SetReligion("protestant".into()),
                    FaithHistoryOp::Adjust {
                        kind: power,
                        delta_micro: 100_000_000,
                    },
                ],
            )
            .unwrap();
        let rev = |w: &augustus_core::World| w.faith_resource("FRA", power).unwrap().revision;
        let bridge = AspectChange::Add("bridge".into());
        assert_eq!(
            world.quote_church_aspect("FRA", &bridge, rev(&world), date),
            Err(augustus_core::FaithBlock::ConditionFailed)
        );
        world
            .execute_with_events(
                Command::EnactDecision {
                    country: "FRA".into(),
                    decision_id: "charter".into(),
                },
                date,
                None,
            )
            .unwrap();
        assert!(world.script_state().country_flags["FRA"].contains(&format!("{high}_bridge")));
        world
            .change_church_aspect("FRA", AspectChange::Add("ferry".into()), rev(&world), date)
            .unwrap();
        // Compare script assignment with a paid replacement from the same state.
        let mut scripted = world.clone();
        scripted
            .execute(
                Command::EnactDecision {
                    country: "FRA".into(),
                    decision_id: "appoint".into(),
                },
                date,
            )
            .unwrap();
        let account = scripted.church_account("FRA").unwrap();
        assert!(account.selected.contains("bridge") && !account.selected.contains("ferry"));
        assert_eq!(
            scripted.faith_resource("FRA", power).unwrap().value_micro,
            90_000_000
        );
        assert_eq!(
            scripted.script_state().country_modifiers["FRA"],
            world.script_state().country_modifiers["FRA"]
        );
        let action = AspectChange::Replace {
            old: "ferry".into(),
            new: "bridge".into(),
        };
        assert_eq!(
            world.quote_church_aspect("FRA", &action, rev(&world), date),
            Ok(35_000_000)
        );
        world
            .change_church_aspect("FRA", action, rev(&world), date)
            .unwrap();
        assert_eq!(
            world.faith_resource("FRA", power).unwrap().value_micro,
            55_000_000
        );
        assert_eq!(
            world.script_state().country_modifiers["FRA"]
                .iter()
                .map(|m| m.id.as_str())
                .collect::<Vec<_>>(),
            [retained]
        );
    }
    let (synthetic, _) = crate::compile_script_catalog(&stack(&["Common Sense", "base"], false));
    let mut w = opening.state().clone().with_script_catalog(synthetic);
    let grant = || Command::EnactDecision {
        country: "FRA".into(),
        decision_id: "charter".into(),
    };
    w.execute(grant(), date).unwrap();
    assert!(w.script_state().country_flags["FRA"].contains("unlocked_church_aspect_bridge"));
    for body in [
        "",
        "set_country_flag = $absent$",
        "set_country_flag = leaked unlock_church_aspect = yes",
        &"set_country_flag = too_many ".repeat(4097),
    ] {
        if !body.is_empty() {
            file(
                "last",
                "common/scripted_effects/broken.txt",
                &format!("unlock_church_aspect = {{ {body} }}"),
            );
        }
        let (catalog, _) =
            crate::compile_script_catalog(&stack(&["Common Sense", "base", "east", "last"], true));
        assert!(!catalog.audit_decision("charter").unwrap().is_supported());
        let bridge = &catalog.faith_rules.church.aspects["bridge"];
        assert!(!catalog.audit_effects(&bridge.effect).is_supported());
        assert_eq!(
            bridge.potential.support_status(),
            augustus_core::script::TriggerSupport::Blocked
        );
        let mut w = opening.state().clone().with_script_catalog(catalog);
        assert!(w.execute(grant(), date).is_err());
        assert!(
            !w.script_state()
                .country_flags
                .get("FRA")
                .is_some_and(|flags| flags.contains("unlocked_church_aspect_bridge")
                    || flags.contains("too_many")
                    || flags.contains("leaked"))
        );
        assert!(w.church_account("FRA").is_none());
    }
}
