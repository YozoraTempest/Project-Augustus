// SPDX-License-Identifier: GPL-3.0-only

use crate::revolution_types::{CountryInstance, MilliPoints, Progress, RevolutionRules};

use crate::{
    Command, Country, CourtPerson, Development, GameDate, GovernmentDef, GovernmentPublic,
    Province, ProvinceKind, ReformDef, ReformTier, World,
    script::{EventDef, EventOptionDef, ProvinceGeography, ScopeKind, ScriptCatalog, TriggerExpr},
    world::trade::test_fixtures::military_rules,
};
pub fn date() -> GameDate {
    GameDate::new(1799, 1, 1).unwrap()
}
pub fn world() -> World {
    let mut catalog = ScriptCatalog::default();
    catalog
        .enabled_dlcs
        .extend(["Emperor".into(), "Domination".into()]);
    catalog
        .celestial_rules
        .parameters
        .strengthen_government_cost = Some(100);
    for (kind, names) in [
        ("monarchy", vec!["revolutionary_empire_reform"]),
        (
            "republic",
            vec![
                "revolutionary_republic_reform",
                "junior_revolutionary_republic_reform",
            ],
        ),
    ] {
        let mut def = GovernmentDef {
            id: kind.into(),
            ..Default::default()
        };
        def.tiers.push(ReformTier {
            name: "constitution".into(),
            reforms: names.iter().map(|s| s.to_string()).collect(),
        });
        for name in names {
            let reform:ReformDef=serde_json::from_value(serde_json::json!({"id":name,"flags":{"revolutionary":true,"uses_revolutionary_zeal":true}})).unwrap();
            def.reform_tiers.insert(name.into(), 0);
            catalog.government_rules.reforms.insert(name.into(), reform);
        }
        catalog
            .government_rules
            .governments
            .insert(kind.into(), def);
    }
    for (id, n) in [
        ("center_of_revolution.1000", 1),
        ("french_revolution.1", 3),
        ("french_revolution.2", 1),
        ("french_revolution.3", 2),
        ("french_revolution.4", 3),
        ("french_revolution.5", 2),
        ("french_revolution.6", 1),
        ("french_revolution.7", 2),
        ("french_revolution.8", 2),
        ("french_revolution.9", 2),
        ("french_revolution.18", 4),
        ("napoleon.2", 5),
        ("ideagroups.1", 2),
    ] {
        catalog.events.insert(
            id.into(),
            EventDef {
                id: id.into(),
                kind: if id.starts_with("center") {
                    ScopeKind::Province
                } else {
                    ScopeKind::Country
                },
                title_key: id.into(),
                desc_key: id.into(),
                picture_key: None,
                trigger: TriggerExpr::Always(true),
                mtth: None,
                is_triggered_only: true,
                fire_only_once: !id.starts_with("napoleon") && id != "ideagroups.1",
                hidden: false,
                immediate: vec![],
                after: vec![],
                options: (0..n)
                    .map(|_| EventOptionDef {
                        label_key: id.into(),
                        trigger: TriggerExpr::Always(true),
                        ai_chance: Default::default(),
                        effect: vec![],
                    })
                    .collect(),
            },
        );
    }
    let nations = [("FRA", 1), ("BBB", 4)].map(|(t, p)| {
        let mut c = Country::new(t);
        c.capital = Some(p);
        c.monarch_power.mil = 300;
        c.monarch = Some(CourtPerson {
            name: "Alex".into(),
            adm: 1,
            dip: 2,
            mil: 3,
            dynasty: None,
            birth_date: GameDate::new(1750, 1, 1),
            female: false,
            culture: None,
            religion: None,
        });
        c.government = Some(GovernmentPublic {
            kind: "monarchy".into(),
            base_rank: 1,
            slots: vec![None],
            legacy: None,
        });
        c
    });
    let mut geo = std::collections::BTreeMap::new();
    let provinces = (1..=4)
        .map(|id| {
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some(if id == 4 { "BBB" } else { "FRA" }.into());
            p.controller = p.owner.clone();
            p.development = Development {
                tax: Some(10),
                production: Some(10),
                manpower: Some(10),
            };
            if id == 3 {
                p.cores.insert("FRA".into());
            }
            geo.insert(
                id,
                ProvinceGeography {
                    area: Some(if id < 3 { "capital" } else { "bay" }.into()),
                    continent: Some("europe".into()),
                    ..Default::default()
                },
            );
            (id, p)
        })
        .collect();
    let mut w = World::new(nations, provinces, 1..=4, [], military_rules(), [])
        .unwrap()
        .with_script_geography(geo)
        .with_script_catalog(catalog)
        .with_opening_states()
        .with_great_powers(Default::default(), vec![], date())
        .with_revolution(rules(), Default::default(), 19);
    let histories = w
        .country_entries()
        .filter_map(|(tag, c)| {
            Some((
                tag.clone(),
                crate::default_government_history(w.government_rules(), c.government.as_ref()?),
            ))
        })
        .collect();
    w = w.with_government_history(histories);
    let quote = w.quote_area_status("FRA", "bay", false, date()).unwrap();
    w.set_area_status("FRA", quote, date()).unwrap();
    w.ages.current_age = "age_of_revolutions".into();
    w.institutions
        .province_progress
        .insert(1, [("enlightenment".into(), 100000)].into());
    w.institutions
        .country_embraced
        .insert("FRA".into(), ["enlightenment".into()].into());
    w
}
pub fn choose(w: &mut World, id: &str, index: usize, day: GameDate) {
    let p = w
        .script_state
        .pending_events
        .iter()
        .find(|p| p.event_id == id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .clone();
    w.script_command(
        Command::ResolveEventOption {
            country: p.target_country.clone(),
            instance_id: p.instance_id,
            option_index: index,
        },
        day,
        None,
        None,
    )
    .unwrap();
}
pub fn embrace(w: &mut World, tag: &str) {
    for p in w.owned_state_provinces(tag).collect::<Vec<_>>() {
        w.set_revolution_in_province(p, true, None);
    }
    w.embrace_revolution(tag, date()).unwrap();
}
pub fn disaster(id: &str) -> crate::DisasterDef {
    use crate::script::TriggerExpr::Always;
    crate::DisasterDef {
        id: id.into(),
        potential: Always(true),
        can_start: Always(true),
        can_stop: Always(false),
        can_end: Always(false),
        progress: vec![],
        down_progress: vec![],
        modifiers: vec![],
        on_start_event: None,
        on_end_event: None,
        on_start_effect: vec![],
        on_progress_effect: vec![],
        monthly_events: vec![],
        monthly_random_events: vec![],
        ended_by_rebel_break: false,
        stability_hit_on_war: false,
    }
}
pub fn country(tag: &str) -> CountryInstance {
    CountryInstance {
        tag: tag.into(),
        generation: 1,
    }
}

pub fn rules() -> RevolutionRules {
    RevolutionRules {
        spread_slots: 3,
        daily_spread: MilliPoints::ONE,
        embrace_min_spread: Progress::COMPLETE,
        embrace_min_development: 0,
        zeal_per_spread_development: MilliPoints(100),
        zeal_per_strengthening: MilliPoints(5000),
        zeal_per_lost_war: MilliPoints(-20000),
        zeal_per_wartime_rebel_development: MilliPoints(50),
        zeal_per_rebel_development: MilliPoints(10),
        claim_min_zeal: MilliPoints(20000),
        claim_cooldown_months: 12,
    }
}
