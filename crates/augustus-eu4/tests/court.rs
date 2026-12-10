// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::GameDate;
use augustus_eu4::{content::ContentStack, world::OpeningWorld};

#[test]
fn court_across_vanilla_bookmarks() {
    let Ok(dir) = std::env::var("AUGUSTUS_EU4_DIR") else {
        return;
    };
    let opening = OpeningWorld::load(&dir).unwrap();
    let france = opening.state().country("FRA").unwrap();
    let marie = france.consort.as_ref().unwrap();
    assert_eq!(marie.name, "Marie");
    assert_eq!(marie.dynasty.as_deref(), Some("d'Anjou"));
    assert_eq!(marie.age_at(GameDate::new(1444, 10, 13).unwrap()), Some(39));
    assert_eq!(marie.age_at(GameDate::new(1444, 10, 14).unwrap()), Some(40));
    assert_eq!(marie.age_at(opening.start_date()), Some(40));
    assert_eq!(
        opening.state().monthly_monarch_power("TUR"),
        Some([9, 7, 9])
    );

    let stack = ContentStack::single_base(&dir);
    assert_eq!(
        opening
            .state()
            .country("CAS")
            .and_then(|country| country.consort.as_ref())
            .map(|consort| consort.name.as_str()),
        Some("Maria")
    );
    let after_death =
        OpeningWorld::from_geography(&stack, opening.shared_geography(), "1445.2.18").unwrap();
    assert!(
        after_death
            .state()
            .country("CAS")
            .unwrap()
            .consort
            .is_none()
    );

    let later =
        OpeningWorld::from_geography(&stack, opening.shared_geography(), "1474.12.11").unwrap();
    let castile = later.state().country("CAS").unwrap();
    let ruler = castile.monarch.as_ref().unwrap();
    assert_eq!(ruler.name, "Isabel I");
    assert_eq!(ruler.age_at(later.start_date()), Some(23));
    assert!(ruler.female);
    assert!(castile.heir.is_none());
    let consort = castile.consort.as_ref().unwrap();
    assert_eq!(consort.name, "Ferran");
    assert!(!consort.female);

    let later =
        OpeningWorld::from_geography(&stack, opening.shared_geography(), "1492.1.1").unwrap();
    let amago = later.state().country("AMA").unwrap();
    assert_eq!(amago.monarch.as_ref().unwrap().name, "Tsunehisa");
    assert!(amago.heir.is_none());

    let later =
        OpeningWorld::from_geography(&stack, opening.shared_geography(), "1655.4.1").unwrap();
    let nassau = later.state().country("NSA").unwrap();
    let ruler = nassau.monarch.as_ref().unwrap();
    let heir = nassau.heir.as_ref().unwrap();
    assert_eq!(ruler.name, "Friedrich");
    assert_eq!(heir.name, ruler.name);
    assert_eq!(ruler.birth_date, GameDate::new(1607, 11, 15));
    assert_eq!(heir.birth_date, GameDate::new(1640, 4, 26));
}
