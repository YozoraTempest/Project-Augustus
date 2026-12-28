// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{Command, GameDate, Money, SubjectUpgradeError, script::ScriptError};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn colonial_upgrade_charges_the_parent_and_rolls_back_an_unpayable_effect() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, script) in [
        (
            "common/subject_types/charters.txt",
            "harbor_charter = {
                has_colonial_parent = yes upgrade_subject_type = yes
                is_potential_overlord = { tag = FRA }
            }",
        ),
        (
            "history/diplomacy/charters.txt",
            "dependency = { first = FRA second = ENG start_date = 1444.11.11
                            subject_type = harbor_charter }",
        ),
        (
            "common/scripted_triggers/charters.txt",
            "can_fund_harbor_charter = {
                colonial_parent = { adm_power_cost = $ADMIN$ dip_power_cost = 19 mil_power_cost = 41 }
            }",
        ),
        (
            "common/scripted_effects/charters.txt",
            "fund_harbor_charter = {
                colonial_parent = { adm_power_cost = $ADMIN$ dip_power_cost = 19 mil_power_cost = 41 }
            }",
        ),
        (
            "common/subject_type_upgrades/charters.txt",
            "survey_harbor = {
                can_upgrade_trigger = {
                    is_subject_of_type = harbor_charter
                    FROM = { can_be_overlord = harbor_charter }
                    can_fund_harbor_charter = { ADMIN = 25 }
                }
                cost = 8.5
                effect = { fund_harbor_charter = { ADMIN = 25 } }
                modifier_subject = { liberty_desire = 3 }
            }
            build_second_harbor = {
                can_upgrade_trigger = { can_fund_harbor_charter = { ADMIN = 25 } }
                cost = 8.5
                effect = {
                    fund_harbor_charter = { ADMIN = 25 }
                    colonial_parent = { adm_power_cost = 1 }
                }
            }",
        ),
        (
            "decisions/charters.txt",
            "country_decisions = {
                spend_opening_reserves = {
                    potential = { tag = FRA }
                    effect = { add_adm_power = -999 add_dip_power = -999 add_mil_power = -999 }
                }
                fund_harbor_budget = {
                    potential = { tag = FRA }
                    effect = { add_treasury = 20 add_adm_power = 25 add_dip_power = 19 add_mil_power = 41 }
                }
            }",
        ),
    ] {
        let file = overlay.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, script).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "upgrade-cost-test".into(),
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
    let date = GameDate::new(1444, 11, 11).unwrap();
    let mut world = opening.into_world();
    let survey = "survey_harbor";
    let second = "build_second_harbor";
    world
        .execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: "spend_opening_reserves".into(),
            },
            date,
        )
        .unwrap();
    assert_eq!(world.country("FRA").unwrap().monarch_power.adm, 0);
    assert_eq!(
        world.quote_subject_upgrade("FRA", "ENG", survey, date, None),
        Err(SubjectUpgradeError::Requirements),
    );
    world
        .execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: "fund_harbor_budget".into(),
            },
            date,
        )
        .unwrap();

    let parent = world.country("FRA").unwrap();
    let treasury = parent.finances.treasury();
    let power = parent.monarch_power.clone();
    let subject_power = world.country("ENG").unwrap().monarch_power.clone();
    let cost = Money::new(85, 1);
    assert_eq!(
        world.quote_subject_upgrade("FRA", "ENG", survey, date, None),
        Ok(cost),
    );
    assert_eq!(
        world.apply_subject_upgrade("FRA", "ENG", second, date, None, None),
        Err(SubjectUpgradeError::Script(ScriptError::Unavailable)),
    );
    assert_eq!(world.country("FRA").unwrap().finances.treasury(), treasury);
    assert_eq!(world.country("FRA").unwrap().monarch_power, power);
    assert!(
        !world
            .diplomacy()
            .subject("ENG")
            .unwrap()
            .upgrades
            .contains(second)
    );

    world
        .apply_subject_upgrade("FRA", "ENG", survey, date, None, None)
        .unwrap();
    let parent = world.country("FRA").unwrap();
    assert_eq!(parent.finances.treasury(), treasury - cost);
    assert_eq!(parent.monarch_power.adm, power.adm - 25);
    assert_eq!(parent.monarch_power.dip, power.dip - 19);
    assert_eq!(parent.monarch_power.mil, power.mil - 41);
    assert_eq!(world.country("ENG").unwrap().monarch_power, subject_power);
    assert_eq!(
        world.apply_subject_upgrade("FRA", "ENG", survey, date, None, None),
        Err(SubjectUpgradeError::AlreadyApplied),
    );
}
