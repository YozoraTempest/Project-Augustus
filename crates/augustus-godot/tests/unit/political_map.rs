// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::World;

#[test]
fn recoloring_without_a_border_change_updates_land_and_occupation_stripes() {
    let mut world = OpeningWorld::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .unwrap();
    let ids = BTreeMap::from([("FRA".to_owned(), 1), ("ENG".to_owned(), 2)]);
    let mut provinces = world.state().provinces().clone();
    provinces.get_mut(&4).unwrap().controller = Some("FRA".into());
    let countries = ["FRA", "ENG"].map(|tag| world.state().country(tag).unwrap().clone());
    let rules = world.state().military_rules().clone();
    let state = |color| {
        let [mut france, england] = countries.clone();
        france.override_color = color;
        World::new(
            [france, england],
            provinces.clone(),
            1..=6,
            [],
            rules.clone(),
            [],
        )
        .unwrap()
    };
    *world.state_mut() = state(None);
    let mut palette = PoliticalPalette::new(&world, &ids);
    let rgb = [19, 48, 97];
    *world.state_mut() = state(Some(rgb));
    let diff = palette.refresh_with_diff(&world, &ids, [1, 2, 3, 4]);
    assert!(!diff.ownership_changed);
    assert_eq!(diff.provinces_updated, 4);
    assert_eq!(palette.raster_colors(&[1]), [19, 48, 97, 255]);
    let (_, occupied) = diff.changed.iter().find(|(id, _)| *id == 4).unwrap();
    assert_eq!(&occupied[8..], &[19, 48, 97, 255]);
}
