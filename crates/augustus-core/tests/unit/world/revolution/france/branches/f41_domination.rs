// SPDX-License-Identifier: GPL-3.0-only

use super::super::super::examples::*;
use crate::{
    Idea, IdeaEffect, IdeaGroupProgress, IdeaRules, MissionCatalog, MissionDef, MissionSeriesDef,
    ModifierKey, ModifierValue, NationalIdeaRules, script::TriggerExpr,
};
#[test]
fn junior_france_can_accept_new_ideas_without_opening_target_missions_or_losing_purchases() {
    let mut catalog = MissionCatalog::default();
    for slot in 1..=5 {
        let id = format!("french_rev_missions_{slot}");
        catalog.series.push(MissionSeriesDef {
            id: id.clone(),
            slot,
            generic: false,
            ai: true,
            has_country_shield: true,
            potential: TriggerExpr::Always(true),
            mission_ids: vec![id.clone()],
        });
        catalog.missions.insert(
            id.clone(),
            MissionDef {
                id: id.clone(),
                series_id: id,
                slot,
                position: 1,
                art_key: String::new(),
                required_missions: vec![],
                provinces_to_highlight: None,
                trigger: TriggerExpr::Always(true),
                effect: vec![],
            },
        );
    }
    let ideas = |name: &str, v| NationalIdeaRules {
        id: name.into(),
        ideas: vec![Idea::default()],
        traditions: vec![IdeaEffect {
            key: ModifierKey::Discipline,
            script_key: "discipline".into(),
            value: ModifierValue::Permille(v),
        }],
        ..Default::default()
    };
    let mut w = world()
        .with_mission_catalog(catalog)
        .with_idea_rules(IdeaRules {
            national: [
                ("FRA".into(), ideas("FRA_ideas", 10)),
                ("FRA_ideas_2".into(), ideas("FRA_ideas_2", 40)),
            ]
            .into(),
            ..Default::default()
        });
    let mut first = w.clone();
    embrace(&mut first, "FRA");
    assert_eq!(first.country_mission_tree("FRA", date()).len(), 5);
    embrace(&mut w, "BBB");
    embrace(&mut w, "FRA");
    assert!(w.country_mission_tree("FRA", date()).is_empty());
    w.country_mut("FRA")
        .unwrap()
        .idea_groups
        .push(IdeaGroupProgress {
            paid: vec![400; 3],
            group: "trade".into(),
            purchased: 3,
        });
    let discipline = |w: &crate::World| {
        w.country_modifier_breakdown("FRA", ModifierKey::Discipline)
            .unwrap()
            .permille_total
    };
    let old = discipline(&w);
    w.fire_revolution_event("FRA", "ideagroups.1", None, date(), None, None)
        .unwrap();
    choose(&mut w, "ideagroups.1", 1, date());
    assert_eq!(discipline(&w), old);
    w.fire_revolution_event("FRA", "ideagroups.1", None, date(), None, None)
        .unwrap();
    choose(&mut w, "ideagroups.1", 0, date());
    assert_eq!(discipline(&w), old + 30);
    assert_eq!(w.national_idea_progress("FRA"), Some((1, true)));
    assert_eq!(w.country("FRA").unwrap().idea_groups()[0].purchased, 3);
}
