// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{MissionCatalog, MissionDef, MissionSeriesDef, SubjectKind};

#[test]
fn mission_scope_combines_series_and_preserves_unbounded_alternatives() {
    use TriggerExpr::*;
    let series = |key: &str, potential| MissionSeriesDef {
        id: key.into(),
        slot: 0,
        generic: false,
        ai: false,
        has_country_shield: false,
        potential,
        mission_ids: vec![key.into()],
    };
    let mission = |key: &str| MissionDef {
        id: "same_mission".into(),
        series_id: key.into(),
        slot: 0,
        position: 1,
        art_key: String::new(),
        required_missions: Vec::new(),
        provinces_to_highlight: None,
        trigger: Always(true),
        effect: Vec::new(),
    };
    let mut catalog = MissionCatalog {
        series: vec![
            series(
                "first",
                And(vec![
                    HasGlobalFlag("gate".into()),
                    Or(vec![Tag("AAA".into()), Tag("BBB".into())]),
                ]),
            ),
            series("second", Tag("CCC".into())),
        ],
        missions: BTreeMap::from([
            ("first".into(), mission("first")),
            ("second".into(), mission("second")),
        ]),
        ..Default::default()
    };
    let bounds = PulseMissionBounds::new(&catalog, ["same_mission", "absent"].into_iter()).unwrap();
    let tags = bounds.tags("same_mission").unwrap();
    assert_eq!(
        tags,
        &BTreeSet::from(["AAA".to_owned(), "BBB".to_owned(), "CCC".to_owned()])
    );
    assert!(bounds.tags("absent").unwrap().is_empty());

    catalog.series[1].potential = Or(vec![Tag("CCC".into()), HasGlobalFlag("bypass".into())]);
    let bounds = PulseMissionBounds::new(&catalog, ["same_mission"].into_iter()).unwrap();
    assert!(bounds.tags("same_mission").is_none());
}

#[test]
fn subject_gate_requires_positive_mandatory_existence() {
    use TriggerExpr::*;
    let neighbor_has_colony =
        AnyNeighborCountry(Box::new(AnySubjectCountry(Box::new(IsColonialNation))));
    assert_eq!(
        required_subject_kind(&neighbor_has_colony),
        Some(SubjectKind::Colony)
    );
    assert_eq!(
        required_subject_kind(&Or(vec![neighbor_has_colony.clone(), Always(true)])),
        None
    );
    assert_eq!(
        required_subject_kind(&Not(Box::new(neighbor_has_colony))),
        None
    );
    assert_eq!(
        required_subject_kind(&AllSubjectCountry(Box::new(IsColonialNation))),
        None
    );
}
