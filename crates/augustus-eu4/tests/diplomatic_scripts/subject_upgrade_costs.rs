// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{
    Command, GameDate, LedgerPolicy, Money, QueryRequest, QueryResponse, SubjectUpgradeError,
    script::ScriptError, sync::SeatSyncTarget,
};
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
            "open_grant = { cost = 8.5 }
            survey_harbor = {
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
            "common/static_modifiers/charters.txt",
            "base_values = { colonial_subject_type_upgrade_cost_modifier = -0.1 }
             inflation = { colonial_subject_type_upgrade_cost_modifier = 0.01 colony_cost_modifier = 1 }",
        ),
        (
            "decisions/charters.txt",
            "country_decisions = {
                leave_short = { effect = { add_treasury = -62.139 } }
                coin = { effect = { add_treasury = 0.001 } }
                change_prices = { effect = { add_inflation = 2.56 } }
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

    let rows = |w: &augustus_core::World, tag: &str| {
        let QueryResponse::SubjectUpgrades(rows) = w.execute_query(
            &SeatSyncTarget::Country(tag.into()),
            &w.visibility_for(Some(tag)),
            LedgerPolicy::Standard,
            date,
            &QueryRequest::SubjectUpgrades,
        ) else {
            panic!("missing upgrade query")
        };
        rows
    };
    let preview = |w: &augustus_core::World| {
        rows(w, "FRA")["ENG"]
            .iter()
            .find(|r| r.id == survey)
            .unwrap()
            .clone()
    };
    assert_eq!(preview(&world).cost, Money::new(765, 2));
    for tag in ["ENG", "FRA"] {
        world
            .execute(
                Command::EnactDecision {
                    country: tag.into(),
                    decision_id: "change_prices".into(),
                },
                date,
            )
            .unwrap();
        if tag == "ENG" {
            assert_eq!(preview(&world).cost, Money::new(765, 2));
            assert!(rows(&world, tag).is_empty());
        }
    }
    let parent = world.country("FRA").unwrap();
    let treasury = parent.finances.treasury();
    let power = parent.monarch_power.clone();
    let subject_power = world.country("ENG").unwrap().monarch_power.clone();
    // 8.5 * (1 - 0.1 + 0.025) = 7.8625 before truncation.
    let cost = Money::new(7862, 3);
    assert_eq!(preview(&world).cost, cost);
    let mut ties = world.diplomacy().clone();
    ties.add_subject("FRA", "ENG", augustus_core::SubjectKind::Vassal);
    assert_eq!(
        world.clone().with_diplomacy(ties).quote_subject_upgrade(
            "FRA",
            "ENG",
            "open_grant",
            date,
            None
        ),
        Ok(Money::new(85, 1))
    );
    let mut short = world.clone();
    let enact = |id: &str| Command::EnactDecision {
        country: "FRA".into(),
        decision_id: id.into(),
    };
    short.execute(enact("leave_short"), date).unwrap();
    assert_eq!(
        short.country("FRA").unwrap().finances.treasury(),
        cost - Money::new(1, 3)
    );
    let row = preview(&short);
    assert_eq!(row.cost, cost);
    assert_eq!(
        row.reason.as_deref(),
        Some(SubjectUpgradeError::InsufficientTreasury.error_code())
    );
    assert_eq!(
        short.apply_subject_upgrade("FRA", "ENG", survey, date, None, None),
        Err(SubjectUpgradeError::InsufficientTreasury)
    );
    short.execute(enact("coin"), date).unwrap();
    short
        .apply_subject_upgrade("FRA", "ENG", survey, date, None, None)
        .unwrap();
    assert_eq!(
        short.country("FRA").unwrap().finances.treasury(),
        Money::ZERO
    );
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
    let active = preview(&world);
    assert!(active.active);
    assert_eq!(active.cost, Money::ZERO);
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
