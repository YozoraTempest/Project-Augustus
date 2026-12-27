// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{content::LayerKind, script::trade_investments::trade_overlay};
use augustus_core::{Command, CompanyError};

#[test]
fn trade_company_overlay_runs_scoped_hooks_once_per_company_and_per_member() {
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut map = base.read("map/default.map").unwrap().bytes;
    map.extend_from_slice(b"\nsuperregion = super.txt");
    let (_dir, stack) = trade_overlay(
        &base,
        &[
            ("map/default.map", std::str::from_utf8(&map).unwrap()),
            ("map/area.txt", "bay = { 1 3 } ridge = { 2 4 5 6 }"),
            (
                "map/region.txt",
                "shoal = { areas = { bay } } summit = { areas = { ridge } }",
            ),
            ("map/super.txt", "south = { shoal } north = { summit }"),
            (
                "common/tradenodes/port.txt",
                "harbor = { members = { 1 2 3 } }",
            ),
            (
                "common/trade_companies/port.txt",
                "pier = { provinces = { 1 3 } }",
            ),
            (
                "common/on_actions/port.txt",
                r#"
            on_added_to_trade_company = { if = { limit = { is_owned_by_trade_company = yes } add_base_production = 1 } }
            on_removed_from_company = { if = { limit = { is_owned_by_trade_company = no } add_base_production = -1 } }
            on_company_formed = { FROM = { add_mercantilism = 1 } }
            on_company_disolved = { owner = { add_mercantilism = -1 } }
        "#,
            ),
        ],
    );
    let mut layers = stack.layers().to_vec();
    let overlay = layers.last_mut().unwrap();
    overlay.kind = LayerKind::Dlc;
    overlay.id = "Dharma".into();
    let stack = ContentStack::from_layers(layers);
    for scripts in [true, false] {
        run_company_hooks(&stack, scripts);
    }
}

fn run_company_hooks(stack: &ContentStack, scripts: bool) {
    let (opening, _) =
        OpeningWorld::load_requested_with_scripts(stack, None, None, None, scripts).unwrap();
    let date = opening.start_date();
    let mut world = opening.into_world();
    let country = "FRA".to_string();
    let original = world.country(&country).unwrap().mercantilism_milli;
    let expected = world
        .quote_area_status(&country, "bay", false, date)
        .unwrap();
    world
        .execute(
            Command::SetAreaStatus {
                country: country.clone(),
                expected,
            },
            date,
        )
        .unwrap();
    assert_eq!(
        world.quote_trade_company_province(&country, 2, true, date),
        Err(CompanyError::State)
    );
    let expected = world
        .quote_trade_company_area(&country, "bay", true, date)
        .unwrap();
    world
        .execute(
            Command::AddTradeCompanyArea {
                country: country.clone(),
                expected,
            },
            date,
        )
        .unwrap();
    assert_eq!(
        world.country(&country).unwrap().mercantilism_milli,
        original + if scripts { 1000 } else { 0 }
    );
    for id in [1, 3] {
        assert_eq!(
            world.province(id).unwrap().development.production,
            Some(if scripts { 7 } else { 6 })
        );
    }
    let expected = world
        .quote_trade_company_area(&country, "bay", false, date)
        .unwrap();
    world
        .execute(
            Command::RemoveTradeCompanyArea {
                country: country.clone(),
                expected,
            },
            date,
        )
        .unwrap();
    assert_eq!(
        world.country(&country).unwrap().mercantilism_milli,
        original
    );
    for id in [1, 3] {
        assert_eq!(world.province(id).unwrap().development.production, Some(6));
    }
}
