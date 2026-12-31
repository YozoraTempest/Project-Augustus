// SPDX-License-Identifier: GPL-3.0-only

#[path = "script/military_policies.rs"]
mod military_policies;
use crate::{
    ScriptDiagnostic,
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use augustus_core::{
    AbsolutismAction, ModifierKey, ModifierValue,
    script::{EffectStmt, Evaluator, ScopeContext},
};
use std::collections::BTreeSet;
use std::fs;

pub(super) fn opening(files: &[(&str, &str)], date: &str) -> OpeningWorld {
    opening_with_dlcs(files, date, &[])
}

fn opening_with_dlcs(files: &[(&str, &str)], date: &str, dlcs: &[&str]) -> OpeningWorld {
    let overlay = tempfile::tempdir().unwrap();
    for (relative, text) in files {
        let file = overlay.path().join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:chronicle".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    for dlc in dlcs {
        let dir = overlay.path().join("dlc_layers").join(dlc);
        fs::create_dir_all(&dir).unwrap();
        layers.push(ContentLayer {
            id: (*dlc).into(),
            kind: LayerKind::Dlc,
            source: MountSource::Directory(dir),
            replace_paths: vec![],
        });
    }
    OpeningWorld::load_requested(&ContentStack::from_layers(layers), Some(date), None, None)
        .unwrap()
        .0
}

#[test]
fn ages_preserve_order_and_valid_rewards_alongside_unknown_modifiers() {
    let opening = opening(
        &[
            (
                "common/ages/season.txt",
                r#"
zenith = {
    start = 1400
    religious_conflicts = yes
    papacy = 1.25
    absolutism = { harsh_treatment = 3 increase_autonomy_command = -4 }
    objectives = { orchard = {
        exclude_from_progress = { tag = FRA }
        any_owned_province = { colonial_region = valley }
    } }
    abilities = { harvest = {
        modifier = { num_of_age_rewards = 1 rare_fruit = 6 all_power_cost = -0.03 }
        effect = { add_splendor = 9 }
        ai_will_do = { factor = 3 modifier = { factor = 2 tag = FRA } }
    } }
}
autumn = { start = 1420 can_start = { always = no } }
"#,
            ),
            (
                "common/colonial_regions/valley.txt",
                "valley = { provinces = { 1 } }",
            ),
            (
                "common/defines/seasons.lua",
                "NDefines.NGame = { AGE_USHER_IN_TIME = 7 }\nNDefines.NCountry.GOLDEN_ERA_YEARS = 12\nNDefines.NCountry.SPLENDOR_ABILITY_COST = 44",
            ),
            (
                "common/static_modifiers/season.txt",
                "base_values = { max_absolutism = 41 monthly_splendor = 3 } num_objectives_fullfilled = { monthly_splendor = 5 }",
            ),
            (
                "common/static_modifiers/winter.txt",
                "base_values = { global_tax_modifier = 0.1 } num_objectives_fullfilled = { discipline = 0.02 }",
            ),
        ],
        "1444.11.11",
    );
    let world = opening.state();
    let rules = world.age_rules();
    assert_eq!(
        (
            rules.usher_in_months,
            rules.golden_era_years,
            rules.ability_cost
        ),
        (7, 12, 44)
    );
    assert_eq!(
        (
            rules.base_max_absolutism,
            rules.base_monthly_splendor,
            rules.objective_monthly_splendor
        ),
        (41, 3, 5)
    );
    assert_eq!(
        rules
            .definitions
            .iter()
            .map(|a| a.id.as_str())
            .collect::<Vec<_>>(),
        ["zenith", "autumn"]
    );
    let age = &rules.definitions[0];
    assert_eq!(world.ages().current_age, "zenith");
    assert!(age.religious_conflicts);
    assert_eq!(world.max_absolutism("FRA"), 41);
    assert_eq!(age.papacy_factor_permille, 1250);
    assert_eq!(
        age.absolutism_actions[&AbsolutismAction::IncreaseAutonomy],
        -4
    );
    assert!(
        world.ages().countries["FRA"]
            .completed_objectives
            .contains("orchard")
    );
    let reward = &age.abilities[0];
    assert_eq!(reward.id, "harvest");
    assert_eq!(
        reward.modifiers,
        [(ModifierKey::AllPowerCost, ModifierValue::Permille(-30))]
    );
    assert_eq!(reward.effects, [EffectStmt::AddSplendor(9)]);
    assert_eq!(
        Evaluator::new(world, opening.start_date(), None)
            .eval_weight_milli(&ScopeContext::country("FRA"), &reward.ai_will_do),
        6000
    );
    let unknown = |name: &str| {
        opening
            .script_diagnostics()
            .iter()
            .any(|d| matches!(d,ScriptDiagnostic::UnknownStatement{key,..} if key==name))
    };
    assert!(unknown("rare_fruit"));
    assert!(!unknown("num_of_age_rewards"));
}

#[test]
fn disasters_keep_fractional_progress_and_weighted_empty_events() {
    let mut opening = opening(
        &[
            (
                "decisions/weather.txt",
                r#"
country_decisions = {
    freeze = {
        effect = {
            add_disaster_progress = { disaster = frost value = 2.5 }
            add_splendor = 7
            enable_religion = winter
        }
    }
}
"#,
            ),
            (
                "common/disasters/weather.txt",
                r#"
frost = {
    progress = { modifier = { factor = 1.5 } modifier = { factor = 2 tag = ENG } }
    down_progress = { modifier = { factor = 0.25 } }
    can_end = {
        has_disaster_progress = { disaster = frost value = 2.5 }
        is_religion_enabled = winter
        splendor = 7
    }
    can_stop = { has_disaster_progress = { disaster = frost value = 2.501 } }
    on_monthly = { events = { frost.1 } random_events = { 8 = 0 2 = frost.2 2 = frost.3 } }
    on_start_effect = { add_disaster_progress = { disaster = frost value = 2.5 } }
}
"#,
            ),
        ],
        "1444.11.11",
    );
    let world = opening.state();
    let d = &world.disaster_rules().definitions[0];
    assert_eq!(d.id, "frost");
    let eval = Evaluator::new(world, opening.start_date(), None);
    assert_eq!(
        eval.eval_disaster_progress_milli(&ScopeContext::country("FRA"), &d.progress),
        1500
    );
    assert_eq!(
        eval.eval_disaster_progress_milli(&ScopeContext::country("ENG"), &d.progress),
        3500
    );
    assert_eq!(d.down_progress[0].monthly_milli, 250);
    assert_eq!(d.monthly_events, ["frost.1"]);
    assert_eq!(
        d.monthly_random_events,
        [
            (8, None),
            (2, Some("frost.2".into())),
            (2, Some("frost.3".into()))
        ]
    );
    assert_eq!(
        d.on_start_effect,
        [EffectStmt::AddDisasterProgress {
            id: "frost".into(),
            value_milli: 2500
        }]
    );
    let scope = ScopeContext::country("FRA");
    assert!(!eval.eval_bool(&scope, &d.can_end));
    let date = opening.start_date();
    opening
        .state_mut()
        .execute(
            augustus_core::Command::EnactDecision {
                country: "FRA".into(),
                decision_id: "freeze".into(),
            },
            date,
        )
        .unwrap();
    let world = opening.state();
    let d = &world.disaster_rules().definitions[0];
    let eval = Evaluator::new(world, date, None);
    assert!(eval.eval_bool(&scope, &d.can_end));
    assert!(!eval.eval_bool(&scope, &d.can_stop));
}

#[test]
fn dated_religions_unlock_on_time_or_when_already_present() {
    let files = [
        (
            "common/religions/sky.txt",
            r#"
sky = {
    dawn = { icon = 1 }
    noon = { icon = 2 date = 1517.10.31 }
    dusk = { icon = 3 date = 1600.1.1 }
}
"#,
        ),
        (
            "history/provinces/1 - Dawn.txt",
            "owner = FRA controller = FRA add_core = FRA religion = dusk base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed",
        ),
    ];
    for (date, enabled) in [("1444.11.11", false), ("1520.1.1", true)] {
        let world = opening(&files, date);
        let faiths = world.state().enabled_religions();
        assert!(faiths.contains("dawn"));
        assert!(faiths.contains("dusk"));
        assert_eq!(faiths.contains("noon"), enabled);
    }
}

#[test]
fn static_modifiers_override_only_declared_age_values() {
    let opening = opening(
        &[
            (
                "common/static_modifiers/a.txt",
                "base_values = { max_absolutism = 42 monthly_splendor = 3 } num_objectives_fullfilled = { monthly_splendor = 4 }",
            ),
            (
                "common/static_modifiers/b.txt",
                "base_values = { monthly_splendor = 0 } num_objectives_fullfilled = { monthly_splendor = 0 }",
            ),
        ],
        "1444.11.11",
    );
    let rules = opening.state().age_rules();
    assert_eq!(rules.base_max_absolutism, 42);
    assert_eq!(rules.base_monthly_splendor, 0);
    assert_eq!(rules.objective_monthly_splendor, 0);
}

#[test]
fn disaster_end_events_publish_only_after_the_decision_commits() {
    use augustus_core::{
        ActiveDisaster, Command, CommandError, DisasterState, EventKind, EventSink,
        script::{MAX_EFFECT_STEPS, ScriptError},
    };
    let decisions = format!(
        "country_decisions = {{
        overflow = {{ effect = {{ end_disaster = frost {} }} }}
        thaw = {{ effect = {{ end_disaster = frost }} }}
    }}",
        "add_splendor = 1 ".repeat(MAX_EFFECT_STEPS)
    );
    let opening = opening(
        &[
            ("decisions/thaw.txt", &decisions),
            ("common/disasters/frost.txt", "frost = { }"),
        ],
        "1444.11.11",
    );
    let date = opening.start_date();
    let mut state = DisasterState::default();
    state.active.insert(
        "FRA".into(),
        ActiveDisaster {
            id: "frost".into(),
            started_on: date,
        },
    );
    let mut world = opening
        .state()
        .clone()
        .with_disasters(opening.state().disaster_rules().clone(), state);
    let decision = |id: &str| Command::EnactDecision {
        country: "FRA".into(),
        decision_id: id.into(),
    };
    let mut sink = EventSink::default();
    assert_eq!(
        world.execute_with_events(decision("overflow"), date, Some(&mut sink)),
        Err(CommandError::Script(ScriptError::StepLimit))
    );
    assert!(world.disasters().active.contains_key("FRA"));
    assert_eq!(sink.latest_seq(), 0);
    world
        .execute_with_events(decision("thaw"), date, Some(&mut sink))
        .unwrap();
    assert!(!world.disasters().active.contains_key("FRA"));
    assert_eq!(
        sink.drain().map(|e| e.kind).collect::<Vec<_>>(),
        [
            EventKind::DisasterEnded {
                country: "FRA".into(),
                disaster_id: "frost".into()
            },
            EventKind::DecisionEnacted {
                country: "FRA".into(),
                decision_id: "thaw".into()
            },
        ]
    );
}

#[test]
fn disaster_candidates_follow_subject_and_faith_rules_before_eruption() {
    use augustus_core::{
        DiplomacyState, LedgerPolicy, QueryRequest, QueryResponse, Simulation, SubjectKind,
        SubjectTypeRules, World, sync::SeatSyncTarget,
    };
    let scenario = opening_with_dlcs(
        &[
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2 technology_group = belt religion = sky",
            ),
            (
                "history/countries/ENG - Ember.txt",
                "capital = 5 technology_group = belt religion = nahuatl",
            ),
            (
                "common/religions/sky.txt",
                "heavens = { sky = { icon = 1 } nahuatl = { icon = 2 doom = yes religious_reforms = yes } }",
            ),
            (
                "common/disasters/weather.txt",
                r#"
        frost = {
            potential = { is_free_or_tributary_trigger = yes uses_doom = no is_force_converted = no is_tutorial_active = no }
            can_start = { always = yes }
            can_stop = { always = no }
            can_end = { always = no }
            progress = { modifier = { factor = 50 } }
        }
        eclipse = { potential = { uses_doom = yes } }
        revolt = { potential = { OR = {
            is_subject_of_type = crown_colony
            is_subject_of_type = private_enterprise
            is_subject_of_type = self_governing_colony
        } } }
        mist = { potential = { OR = { is_force_converted = yes is_tutorial_active = yes } } }
        fog = { potential = { NOT = { has_estate_privilege = imaginary } } }
        "#,
            ),
        ],
        "1444.11.11",
        &["El Dorado"],
    );
    let mut world = scenario.state().clone();
    let date = scenario.start_date();
    let candidates = |w: &World, tag: &str| {
        let QueryResponse::DisastersOverview(rows) = w.execute_query(
            &SeatSyncTarget::Country(tag.into()),
            &[],
            LedgerPolicy::Standard,
            date,
            &QueryRequest::DisastersOverview,
        ) else {
            panic!("expected country overview")
        };
        rows.candidates
            .into_iter()
            .map(|r| r.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(candidates(&world, "FRA"), ["frost"]);
    assert_eq!(candidates(&world, "ENG"), ["eclipse"]);
    let mut relations = DiplomacyState::default();
    relations.add_subject("ENG", "FRA", SubjectKind::Vassal);
    assert!(candidates(&world.clone().with_diplomacy(relations), "FRA").is_empty());
    for id in [
        "crown_colony",
        "private_enterprise",
        "self_governing_colony",
    ] {
        let mut colonies = DiplomacyState::default();
        let rules = SubjectTypeRules {
            type_id: id.into(),
            kind: SubjectKind::Colony,
            ..Default::default()
        };
        colonies.add_subject_type_since("ENG", "FRA", &rules, None);
        assert_eq!(
            candidates(&world.clone().with_diplomacy(colonies), "FRA"),
            ["revolt"],
            "{id}"
        );
    }
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut world, 20, Some("FRA"));
    assert_eq!(world.disasters().progress["FRA"]["frost"], 50_000);
    sim.advance_days(&mut world, 31, Some("FRA"));
    assert_eq!(world.disasters().active["FRA"].id, "frost");
}

#[test]
fn estate_rules_parse_conditional_and_scaled_modifiers_with_safe_fallback() {
    use augustus_core::{ConditionalScale, Money, script::TriBool};
    let opening = opening(
        &[
            (
                "common/estates/orchard.txt",
                r#"
estate_growers = {
 color = { 7 18 29 }
 trigger = {
   NOT = { has_government_attribute = disables_estate_growers }
   NOT = { has_disabled_estate = { estate = estate_growers } }
   NOT = { has_enabled_estate = { estate = estate_growers } }
   NOT = { has_unlocked_estate = { estate = estate_growers } }
 }
 privileges = { seed_bank }
 agendas = { plant_rows }
 land_ownership_modifier = { growers_loyalty_modifier = 0.07 }
}"#,
            ),
            (
                "common/estate_privileges/orchard.txt",
                r#"
seed_bank = {
 mechanics = { fruit_market }
 can_select = { NOT = { has_enabled_estate = { estate = estate_missing } } }
 can_revoke = { NOT = { has_unlocked_estate = { estate = estate_missing } } }
 benefits = { country_admin_power = 2 }
 conditional_modifier = {
  trigger = { NOT = { has_dlc = "Pear Fair" } }
  modifier = { unknown_fruit = 9 country_military_power = invalid global_ship_trade_power = 0.12 }
 }
 influence_scaled_conditional_modifier = {
  trigger = { has_absolutism_reduction_for_estate_privileges = no }
  modifier = { growers_influence_modifier = -0.03 }
 }
 loyalty_scaled_conditional_modifier = {
  trigger = { tag = FRA }
  modifier = { country_diplomatic_power = 3 }
 }
 modifier_by_land_ownership = { growers_loyalty_modifier = 0.11 }
}"#,
            ),
            (
                "common/estate_agendas/orchard.txt",
                "plant_rows = { max_days_active = 81 task_requirements = { has_estate_privilege = seed_bank } }",
            ),
            (
                "common/scripted_effects/harvest.txt",
                "offer_rows = { change_estate_land_share = { estate = $target$ share = 7 } }",
            ),
            (
                "common/estate_crown_land/early.txt",
                "bonus = { key = fall range_from = 1 range_to = 9 } interaction = { key = harvest cooldown_months = 2 }",
            ),
            (
                "common/estate_crown_land/orchard.txt",
                r#"
bonus = { key = fall range_from = 9.5 range_to = 41 modifier = { max_absolutism = 3 } }
interaction = { key = harvest cooldown_months = 19 effect = { offer_rows = { target = all } } }
"#,
            ),
            (
                "common/static_modifiers/orchard.txt",
                "accepted_culture_demoted = { local_unrest = 2.5 } base_values = { num_accepted_cultures = 4 }",
            ),
        ],
        "1444.11.11",
    );
    let world = opening.state();
    let r = world.estate_rules();
    let eval = Evaluator::new(world, opening.start_date(), None);
    let scope = ScopeContext::country("FRA");
    let d = &r.definitions[0];
    assert_eq!(eval.eval_tri(&scope, &d.trigger), TriBool::True);
    assert_eq!(d.color_rgb, [7, 18, 29]);
    assert_eq!(d.land_ownership_modifier.estate_loyalty_milli[&d.id], 7000);
    let p = &r.privileges["seed_bank"];
    assert_eq!(p.estate_id, d.id);
    assert!(p.mechanics.contains("fruit_market"));
    assert_eq!(
        p.benefits.modifiers,
        [(
            ModifierKey::CountryAdminPower,
            ModifierValue::Flat(Money::from(2))
        )]
    );
    assert_eq!(
        p.modifier_by_land_ownership.estate_loyalty_milli[&d.id],
        11000
    );
    let m = &p.conditional_modifiers;
    assert_eq!(m.len(), 3);
    assert_eq!(m[0].scale, ConditionalScale::None);
    assert_eq!(eval.eval_tri(&scope, &m[0].trigger), TriBool::Unknown);
    assert_eq!(
        m[0].bundle.modifiers,
        [(
            ModifierKey::GlobalShipTradePower,
            ModifierValue::Permille(120)
        )]
    );
    assert_eq!(m[1].scale, ConditionalScale::Influence);
    assert_eq!(m[1].bundle.estate_influence_milli[&d.id], -3000);
    assert!(eval.eval_bool(&scope, &m[1].trigger));
    assert_eq!(m[2].scale, ConditionalScale::Loyalty);
    assert!(eval.eval_bool(&scope, &m[2].trigger));
    assert_eq!(r.agendas["plant_rows"].estate_id, d.id);
    assert_eq!(r.agendas["plant_rows"].max_days_active, 81);
    assert_eq!(r.crown_land.bonuses.len(), 1);
    assert_eq!(r.crown_land.interactions.len(), 1);
    assert_eq!(r.crown_land.bonuses[0].range_from_milli, 9500);
    assert_eq!(r.crown_land.interactions[0].cooldown_months, 19);
    assert_eq!(
        r.crown_land.interactions[0].effect,
        [EffectStmt::ChangeEstateLandShare {
            estate: "all".into(),
            share_milli: 7000
        }]
    );
    assert_eq!(world.culture_rules().demote_local_unrest, Money::new(25, 1));
    assert_eq!(world.culture_rules().base_max_accepted_cultures, 4);
    for gate in [&p.can_select, &p.can_revoke] {
        assert_eq!(eval.eval_tri(&scope, gate), TriBool::Unknown);
    }
    assert!(opening.script_diagnostics().iter().any(
        |d| matches!(d, ScriptDiagnostic::InvalidValue { key, .. } if key == "country_military_power")
    ));
    assert!(opening.script_diagnostics().iter().any(
        |d| matches!(d, ScriptDiagnostic::UnknownStatement { key, .. } if key == "unknown_fruit")
    ));
}

#[test]
fn light_ship_definition_loads_trade_power_from_unit_script() {
    use augustus_core::Money;
    let opening = opening(
        &[
            (
                "common/defines/port.lua",
                r#"
NDefines.NMilitary.LIGHT_SHIP_COST = 8
NDefines.NMilitary.LIGHT_SHIP_TIME = 22
NDefines.NMilitary.HEAVY_SHIP_COST = 13
NDefines.NMilitary.HEAVY_SHIP_TIME = 38
NDefines.NMilitary.GALLEY_BONUS_INLAND_SEA = 0.1
NDefines.NMilitary.MAX_SAILORS = 4
NDefines.NMilitary.MIN_MONTHLY_SAILORS = 1
NDefines.NMilitary.SAILOR_MAINTAINANCE = 0.1
NDefines.NEconomy.LIGHT_SHIP_MAINT_FACTOR = 0.3
NDefines.NEconomy.HEAVY_SHIP_MAINT_FACTOR = 0.4
NDefines.NEconomy.NAVAL_TECH_MAINTENANCE_IMPACT = 0.1
"#,
            ),
            (
                "common/technologies/dip.txt",
                "technology = { year = 1444 enable = dart enable = boulder }",
            ),
            (
                "common/units/dart.txt",
                "type = light_ship sail_speed = 4 hull_size = 5 base_cannons = 2 sailors = 9 trade_power = 3.75",
            ),
            (
                "common/units/boulder.txt",
                "type = heavy_ship sail_speed = 2 hull_size = 10 base_cannons = 7 sailors = 15",
            ),
        ],
        "1444.11.11",
    );
    let world = opening.state();
    assert_eq!(
        world.ship_definition("dart").unwrap().trade_power,
        Money::new(375, 2)
    );
    assert_eq!(
        world.ship_definition("boulder").unwrap().trade_power,
        Money::ZERO
    );
}

#[test]
fn privilege_hooks_move_land_once_and_share_rounding_across_estates() {
    use augustus_core::{Command, EstateState};
    let opening = opening(
        &[
            (
                "common/estates/guilds.txt",
                "estate_a = { privileges = { charter } } estate_b = {} estate_c = {}",
            ),
            (
                "common/estate_privileges/guilds.txt",
                r#"
            charter = {
                on_granted = { change_estate_land_share = { estate = all share = 0.002 } }
                on_revoked = { change_estate_land_share = { estate = all share = -0.005 } }
            }
        "#,
            ),
            (
                "decisions/guilds.txt",
                r#"
            country_decisions = {
                open_guild = { effect = { set_estate_privilege = charter set_estate_privilege = charter } }
                close_guild = { effect = { remove_estate_privilege = charter remove_estate_privilege = charter } }
            }
        "#,
            ),
        ],
        "1444.11.11",
    );
    let mut state = EstateState::default();
    let country = state.countries.entry("FRA".into()).or_default();
    country.crown_land_milli = 90_000;
    for (id, share) in [("estate_a", 1000), ("estate_b", 1000), ("estate_c", 8000)] {
        country.slots.entry(id.into()).or_default().land_share_milli = share;
    }
    let mut world = opening
        .state()
        .clone()
        .with_estates(opening.state().estate_rules().clone(), state);
    let mut enact = |decision: &str| {
        world
            .execute(
                Command::EnactDecision {
                    country: "FRA".into(),
                    decision_id: decision.into(),
                },
                opening.start_date(),
            )
            .unwrap();
        let country = &world.estates().countries["FRA"];
        [
            country.crown_land_milli,
            country.slots["estate_a"].land_share_milli,
            country.slots["estate_b"].land_share_milli,
            country.slots["estate_c"].land_share_milli,
        ]
    };
    assert_eq!(enact("open_guild"), [89_998, 1001, 1001, 8000]);
    assert_eq!(enact("close_guild"), [90_003, 1000, 1001, 7996]);
}

#[test]
fn hre_and_papacy_rules_parse_reforms_actions_and_golden_bulls() {
    let world = opening(
        &[
            (
                "history/diplomacy/hre.txt",
                "1400.1.1 = { emperor = ENG } 1444.11.11 = { emperor = FRA } 1445.1.1 = { emperor = --- }",
            ),
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2 technology_group = belt 1444.11.11 = { elector = yes }",
            ),
            (
                "history/countries/ENG - Ember.txt",
                "capital = 5 technology_group = belt add_government_reform = free_city 1500.1.1 = { elector = yes }",
            ),
            (
                "history/provinces/2 - Lark.txt",
                "owner = FRA controller = FRA base_tax = 3 base_production = 1 base_manpower = 2 trade_goods = reed hre = yes 1500.1.1 = { hre = no }",
            ),
            (
                "common/imperial_reforms/charters.txt",
                "oak = { empire = hre gui_container = nodlc }
                 elm = { empire = hre gui_container = left_branch required_reform = seed disabled_by = fir emperor = { max_electors = 2 } }",
            ),
            (
                "common/imperial_reforms/other.txt",
                "pine = { empire = celestial_empire gui_container = nodlc }",
            ),
            (
                "common/religions/chapel.txt",
                "circle = { dawn = { icon = 1 hre_religion = yes papacy = { papal_tag = ENG election_cost = 6 seat_of_papacy = 5 blessing = { cost = 13 effect = { add_mercantilism = 2 } } grant = { cost = 7 effect = { add_prestige = 1 } } } } }",
            ),
            (
                "common/religions/patch.txt",
                "circle = { dawn = { papacy = {
                    grant = { cost = 9 }
                    council = { cost = 4 effect = { add_stability = 1 } }
                } } }",
            ),
            ("map/area.txt", "orchard = { 1 2 }"),
            (
                "common/golden_bulls/accord.txt",
                "peace = { trigger = { orchard = { owned_by = FRA } } mechanics = { concord } modifier = { curia_powers_cost = -0.25 } }",
            ),
        ],
        "1444.11.11",
    ).into_world();
    let h = world.hre();
    assert_eq!(h.emperor.as_deref(), Some("FRA"));
    assert_eq!(h.electors, ["FRA".to_owned()].into());
    assert!(h.free_cities.contains("ENG"));
    assert!(world.province(2).unwrap().hre);
    assert_eq!(h.dominant_religion, "dawn");
    let rules = world.hre_rules();
    assert_eq!(rules.nodlc_reforms.len(), 1);
    assert_eq!(rules.nodlc_reforms[0].id, "oak");
    let [elm] = rules.emperor_reforms.as_slice() else {
        panic!("expected one branch reform")
    };
    assert_eq!(elm.required_reform.as_deref(), Some("seed"));
    assert_eq!(elm.disabled_by.as_deref(), Some("fir"));
    assert_eq!(elm.max_electors_bonus, 2);
    let p = world.papacy_rules();
    assert_eq!(p.papal_tag, "ENG");
    assert_eq!((p.election_cost, p.seat_of_papacy), (6, 5));
    assert_eq!(
        p.actions
            .iter()
            .map(|a| (a.id.as_str(), a.influence_cost))
            .collect::<Vec<_>>(),
        [("blessing", 13), ("grant", 9), ("council", 4)]
    );
    assert!(!p.actions[1].effect.is_empty());
    let date = augustus_core::GameDate::new(1444, 11, 11).unwrap();
    assert!(
        Evaluator::new(&world, date, None)
            .eval_bool(&ScopeContext::country("FRA"), &p.golden_bulls[0].trigger)
    );

    assert!(p.golden_bulls[0].mechanics.contains("concord"));
    assert_eq!(
        p.golden_bulls[0].modifiers,
        [(ModifierKey::CuriaPowersCost, ModifierValue::Permille(-250))]
    );
}

#[test]
fn hre_and_papacy_script_triggers_evaluate_and_mutate_empire_state() {
    use augustus_core::{
        Command, CommandError, DirtyDomains,
        script::{MAX_EFFECT_STEPS, ScriptError, TriBool},
    };
    let decisions = format!(
        "country_decisions = {{
            concord = {{
                potential = {{ is_emperor = yes ENG = {{ is_papal_controller = yes }} }}
                effect = {{ add_imperial_influence = 12 set_in_empire = yes add_reform_desire = 0.05 }}
            }}
            result = {{
                allow = {{
                    is_part_of_hre = yes
                    2 = {{ is_part_of_hre = yes }}
                    imperial_influence = 12
                    reform_desire = 0.05
                }}
            }}
            uncertain = {{ allow = {{ NOT = {{ has_dlc = unknown_expansion }} }} }}
            overflow = {{
                effect = {{ add_imperial_influence = 9 set_in_empire = yes add_reform_desire = 0.01 {} }}
            }}
        }}",
        "add_splendor = 1 ".repeat(MAX_EFFECT_STEPS)
    );
    let opening = opening(
        &[
            ("history/diplomacy/hre.txt", "1444.1.1 = { emperor = FRA }"),
            (
                "common/religions/chapel.txt",
                "circle = { dawn = { icon = 1 papacy = { papal_tag = ENG } } }",
            ),
            ("decisions/accord.txt", &decisions),
        ],
        "1444.11.11",
    );
    let date = opening.start_date();
    let mut world = opening.into_world();
    let enact = |id: &str| Command::EnactDecision {
        country: "FRA".into(),
        decision_id: id.into(),
    };
    let scope = ScopeContext::country("FRA");
    let eval = |w: &augustus_core::World, id: &str| {
        Evaluator::new(w, date, None).eval_tri(&scope, &w.script_catalog().decisions[id].allow)
    };
    assert_eq!(eval(&world, "uncertain"), TriBool::Unknown);
    assert_eq!(eval(&world, "result"), TriBool::False);
    assert_eq!(
        world.execute(enact("overflow"), date),
        Err(CommandError::Script(ScriptError::StepLimit))
    );
    assert_eq!(world.hre().authority_milli, 0);
    assert_eq!(world.papacy().reform_desire_milli, 0);
    assert!(!world.province(2).unwrap().hre);
    world.take_change_log();
    world.execute(enact("concord"), date).unwrap();
    assert_eq!(world.hre().authority_milli, 12_000);
    assert_eq!(world.papacy().reform_desire_milli, 5_000);
    assert!(world.province(2).unwrap().hre);
    assert_eq!(eval(&world, "result"), TriBool::True);
    assert!(
        world
            .change_log()
            .domains
            .contains(DirtyDomains::HRE | DirtyDomains::PAPACY | DirtyDomains::MAP_CONTROL)
    );
}

#[test]
fn administration_building_reads_bonus_goods_from_a_bare_list() {
    let world = opening(
        &[(
            "common/buildings/council.txt",
            r#"
            council_hall = {
                cost = 120 time = 4
                bonus_manufactory = { paper glass gems }
                modifier = { statewide_governing_cost = -0.12 }
                bonus_modifier = { statewide_governing_cost = -0.08 }
            }
        "#,
        )],
        "1444.11.11",
    )
    .into_world();
    let rule = &world.administration_rules().buildings["council_hall"];
    assert_eq!(
        rule.bonus_goods,
        ["paper".into(), "glass".into(), "gems".into()].into()
    );
    assert_eq!((rule.area_permille, rule.bonus_area_permille), (-120, -80));
}

#[test]
fn province_cost_modifiers_discount_only_the_target_province() {
    use augustus_core::{Command, DevelopmentKind, Money};
    let opening = opening(
        &[
            (
                "common/buildings/workshop.txt",
                "loft = { cost = 100 time = 3 }",
            ),
            (
                "common/event_modifiers/builder.txt",
                "builder = { local_build_cost = -0.25 local_development_cost = -0.20 }",
            ),
            (
                "decisions/builder.txt",
                "country_decisions = {
            hire = { effect = { 1 = { add_province_modifier = { name = builder duration = 90 } } } }
        }",
            ),
        ],
        "1444.11.11",
    );
    let date = opening.start_date();
    let mut world = opening.into_world();
    let quote = |w: &augustus_core::World, id| {
        let def = &w.building_definitions()["loft"];
        (
            w.construction_terms(id, def, date).unwrap().0,
            w.quote_develop_province("FRA", id, DevelopmentKind::Tax)
                .unwrap(),
        )
    };
    let before = quote(&world, 1);
    assert_eq!(quote(&world, 2), before);
    world
        .execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: "hire".into(),
            },
            date,
        )
        .unwrap();
    assert_eq!(quote(&world, 2), before);
    assert_eq!(quote(&world, 1), (Money::from(75), 55));
}

#[test]
fn dated_country_history_excludes_disputed_electors_and_future_trade_changes() {
    let a = "capital = 5 technology_group = belt elector = yes";
    let b = "capital = 5 technology_group = belt elector = no";
    for (first, second) in [(a, b), (b, a)] {
        let opening = opening(
            &[
                ("history/countries/ENG - Ember.txt", first),
                ("history/countries/ENG - River.txt", second),
                (
                    "history/countries/FRA - Fen.txt",
                    "capital = 2 technology_group = belt elector = yes
                     mercantilism = 12 1444.11.11 = { mercantilism = 23.5 }
                     1445.1.1 = { mercantilism = 40 }",
                ),
            ],
            "1444.11.11",
        );
        let w = opening.state();
        assert_eq!(w.country("FRA").unwrap().mercantilism_milli, 23_500);
        assert!(opening.country_history_has_conflicts("ENG"));
        assert_eq!(w.hre().electors, ["FRA".to_owned()].into());
        assert_eq!(w.country("ENG").unwrap().mercantilism_milli, 10_000);
    }
}

#[test]
fn emperor_track_and_reformation_date_survive_script_free_loading() {
    use augustus_core::{GameDate, HreReformTrack};
    let overlay = tempfile::tempdir().unwrap();
    fs::create_dir_all(overlay.path().join("common/religions")).unwrap();
    fs::write(
        overlay.path().join("common/religions/sun.txt"),
        "sun = {
        dawn = { icon = 1 papacy = { papal_tag = ENG } }
        noon = { icon = 2 date = 1502.2.1 hre_heretic_religion = yes }
    }",
    )
    .unwrap();
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "Emperor".into(),
        kind: LayerKind::Dlc,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let stack = ContentStack::from_layers(layers);
    for scripts in [false, true] {
        let (opening, _) = OpeningWorld::load_requested_with_scripts(
            &stack,
            Some("1520.1.1"),
            None,
            None,
            scripts,
        )
        .unwrap();
        let w = opening.state();
        assert_eq!(w.hre().reform_track, HreReformTrack::Emperor);
        assert_eq!(w.papacy().protestant_enabled_on, GameDate::new(1502, 2, 1));
    }
}

#[test]
fn papal_actions_stay_private_when_other_countries_know_the_controller() {
    use augustus_core::{
        EventKind, EventSink,
        sync::{SeatFrame, SeatSyncTarget},
    };
    let opening = opening(&[], "1444.11.11");
    let world = opening.state();
    let date = opening.start_date();
    let mut sink = EventSink::default();
    sink.push(
        date,
        EventKind::CuriaControllerChanged {
            previous: Some("FRA".into()),
            controller: "ENG".into(),
        },
    );
    sink.push(
        date,
        EventKind::PapalActionUsed {
            country: "ENG".into(),
            action_id: "grant".into(),
        },
    );
    let events: Vec<_> = sink.query(0, None, None).cloned().collect();
    let projected = |tag: &str| {
        world
            .extract_seat_baseline(
                SeatSyncTarget::Country(tag.into()),
                &world.visibility_for(Some(tag)),
                SeatFrame {
                    date,
                    humans: &["FRA", "ENG"],
                    events: &events,
                },
            )
            .0
            .initial
            .events
    };
    assert_eq!(projected("ENG"), events);
    assert_eq!(projected("FRA"), events[..1]);
    assert_eq!(sink.query(0, Some("FRA"), None).count(), 1);
    assert_eq!(sink.query(0, Some("ENG"), None).count(), 2);
    assert_eq!(sink.query(0, Some("AAA"), None).count(), 0);
}

#[test]
fn imperial_authority_floor_keeps_missing_elector_penalties() {
    use augustus_core::{Command, monthly_imperial_authority_milli};
    let opening = opening(
        &[
            ("history/diplomacy/hre.txt", "1444.1.1 = { emperor = FRA }"),
            (
                "common/event_modifiers/debate.txt",
                "debate = { imperial_authority = -1.5 }",
            ),
            (
                "decisions/debate.txt",
                "country_decisions = {
            dispute = { effect = { add_country_modifier = { name = debate duration = 30 } } }
        }",
            ),
        ],
        "1444.11.11",
    );
    let date = opening.start_date();
    let mut rules = opening.state().hre_rules().clone();
    rules.desired_electors = 1;
    rules.ia_lack_elector_milli = -25;
    rules.ia_internal_peace_milli = 100;
    let state = opening.state().hre().clone();
    let mut world = opening.into_world().with_hre(rules, state);
    assert_eq!(monthly_imperial_authority_milli(&world).0, 75);
    world
        .execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: "dispute".into(),
            },
            date,
        )
        .unwrap();
    assert_eq!(monthly_imperial_authority_milli(&world).0, -25);
}

#[test]
fn political_state_changes_are_distinct_from_rule_changes() {
    use augustus_core::{
        Simulation,
        lockstep::{Host, content_fingerprint},
    };
    let opening = opening(&[], "1444.11.11");
    let simulation = Simulation::new(opening.start_date());
    let mut world = opening.into_world();
    let host = Host::local(&mut world, 1, Some("FRA")).unwrap();
    let state = host.fingerprint(&world, &simulation).unwrap();
    let content = content_fingerprint(&world).unwrap();

    let mut hre = world.hre().clone();
    let mut papacy = world.papacy().clone();
    hre.authority_milli += 1;
    papacy.reform_desire_milli += 1;
    let changed = world
        .clone()
        .with_hre(world.hre_rules().clone(), hre)
        .with_papacy(world.papacy_rules().clone(), papacy);
    assert_eq!(content, content_fingerprint(&changed).unwrap());
    assert_eq!(
        state.diff_domains(&host.fingerprint(&changed, &simulation).unwrap()),
        ["hre", "papacy"]
    );

    let mut reforms = world.hre_rules().clone();
    let mut curia = world.papacy_rules().clone();
    let mut diplomacy = world.diplomacy_rules().clone();
    diplomacy.annex_dip_per_dev += 1;
    reforms.desired_electors += 1;
    curia.election_cost += 1;
    let changed = world
        .clone()
        .with_diplomacy_rules(diplomacy)
        .with_hre(reforms, world.hre().clone())
        .with_papacy(curia, world.papacy().clone());
    assert_eq!(state, host.fingerprint(&changed, &simulation).unwrap());
    assert_eq!(
        content.diff_domains(&content_fingerprint(&changed).unwrap()),
        ["diplomacy_rules", "hre_rules", "papacy_rules"]
    );
}

#[test]
fn colonial_regions_parse_optional_fields_and_skip_rnw_placeholders() {
    let scenario = opening(
        &[(
            "common/colonial_regions/archipelago.txt",
            r#"
    coast = {
        color = { 43 90 101 }
        provinces = { 2 1 }
        tax_income = 3
        native_size = 8
        native_ferocity = 4
        native_hostileness = 2
        trade_goods = { clay = 6 ink = 1 }
        culture = { reed = 7 }
        religion = { dawn = 2 }
        names = { trigger = { tag = FRA } name = "reed_delta" }
        names = { name = "open_delta" }
    }
    isle = { color = { 3 4 5 } provinces = { 3 } names = { name = "isle_name" } }
    uncharted = { color = { 71 72 73 } names = { name = "unseen" } }
    "#,
        )],
        "1444.11.11",
    );
    let world = scenario.state();
    let regions = &world.colony_rules().region_defs;
    let coast = &regions["coast"];
    assert_eq!(coast.color_rgb, [43, 90, 101]);
    assert_eq!(coast.provinces, [2, 1]);
    assert_eq!(
        (
            coast.tax_income,
            coast.native_size,
            coast.native_ferocity,
            coast.native_hostileness
        ),
        (Some(3), Some(8), Some(4), Some(2))
    );
    assert_eq!(coast.trade_goods, [("clay".into(), 6), ("ink".into(), 1)]);
    assert_eq!(coast.cultures, [("reed".into(), 7)]);
    assert_eq!(coast.religions, [("dawn".into(), 2)]);
    let [conditional, default] = coast.names.as_slice() else {
        panic!("expected two naming rules")
    };
    assert_eq!(conditional.name_key, "reed_delta");
    let trigger = conditional.trigger.as_ref().unwrap();
    let eval = Evaluator::new(world, scenario.start_date(), None);
    assert!(eval.eval_bool(&ScopeContext::country("FRA"), trigger));
    assert!(!eval.eval_bool(&ScopeContext::country("ENG"), trigger));
    assert_eq!(default.name_key, "open_delta");
    assert!(default.trigger.is_none());

    let isle = &regions["isle"];
    assert_eq!(isle.color_rgb, [3, 4, 5]);
    assert_eq!(isle.provinces, [3]);
    assert_eq!(isle.names[0].name_key, "isle_name");
    assert_eq!(
        (
            isle.tax_income,
            isle.native_size,
            isle.native_ferocity,
            isle.native_hostileness
        ),
        (None, None, None, None)
    );
    assert!(isle.trade_goods.is_empty() && isle.cultures.is_empty() && isle.religions.is_empty());
    assert!(!regions.contains_key("uncharted"));
}

#[test]
fn dynamic_country_color_and_name_template_resolve_without_static_entries() {
    use augustus_core::{Country, DynamicCountryKind, DynamicCountryMeta};
    let mut scenario = opening(
        &[(
            "localisation/islands_l_english.yml",
            "l_english:\n FRA_ADJ:0 \"Fennish\"\n isle_title:0 \"New [Root.GetName] ([Root.GetAdjective])\"\n",
        )],
        "1444.11.11",
    );
    assert_eq!(scenario.country_color("C00"), None);
    assert_eq!(scenario.display_name("C00"), "C00");
    let meta = DynamicCountryMeta {
        kind: DynamicCountryKind::ColonialNation,
        parent_tag: "FRA".into(),
        colonial_region: "isle".into(),
        color_rgb: [19, 103, 47],
        name_key: "isle_title".into(),
        founded_on: scenario.start_date(),
    };
    let colony = Country::new_dynamic("C00", meta.clone());
    assert!(scenario.state_mut().insert_dynamic_country(colony));
    let mut sim = augustus_core::Simulation::new(scenario.start_date());
    sim.advance_days(scenario.state_mut(), 20, Some("FRA"));
    let pool = scenario.state().country_manpower("C00").unwrap();
    assert_eq!((pool.available, pool.capacity), (0, 0));
    assert_eq!(scenario.country_color("FRA"), Some([60, 120, 200]));
    assert_eq!(scenario.display_name("FRA"), "Fen Republic");
    assert_eq!(scenario.country_color("C00"), Some([19, 103, 47]));
    assert_eq!(scenario.display_name("C00"), "New Fen Republic (Fennish)");
    assert_eq!(scenario.country_color("C01"), None);
    assert_eq!(scenario.display_name("C01"), "C01");
    let other = Country::new_dynamic(
        "C01",
        DynamicCountryMeta {
            parent_tag: "ENG".into(),
            ..meta
        },
    );
    assert!(scenario.state_mut().insert_dynamic_country(other));
    assert_eq!(
        scenario.display_name("C01"),
        "New Ember Guild (Ember Guild)"
    );
}

#[test]
fn subject_pulse_applies_tariffs_once_and_returns_to_the_originating_colony() {
    use augustus_core::{Command, Simulation, SubjectKind};
    let scenario = opening(
        &[
            (
                "common/on_actions/fees.txt",
                "on_four_year_pulse = { random_events = { 1 = fees.1 } }",
            ),
            (
                "events/fees.txt",
                r#"
        country_event = { id = fees.1 is_triggered_only = yes
          trigger = { any_subject_country = { is_colonial_nation_of = ROOT tariff_value = 0.10 } }
          option = { name = charge random_country = { limit = { is_colonial_nation_of = ROOT }
            tooltip = { add_tariff_value = 0.10 }
            hidden_effect = { country_event = { id = fees.2 days = 1 } }
          } }
        }
        country_event = { id = fees.2 is_triggered_only = yes
          immediate = { set_country_flag = paid }
          option = { name = pay add_tariff_value = 0.10
             colonial_parent = { country_event = { id = fees.3 days = 1 } }
          }
        }
        country_event = { id = fees.3 is_triggered_only = yes
          trigger = { FROM = { had_country_flag = { flag = paid days = 1 } } }
          option = { name = refund FROM = { add_tariff_value = -0.05 } }
        }
        "#,
            ),
        ],
        "1447.12.31",
    );
    let mut sim = Simulation::new(scenario.start_date());
    let mut diplomacy = scenario.state().diplomacy().clone();
    diplomacy.add_subject("FRA", "ENG", SubjectKind::Colony);
    let mut world = scenario.into_world().with_diplomacy(diplomacy);
    for (id, tag, rate) in [
        ("fees.1", "FRA", 100),
        ("fees.2", "ENG", 200),
        ("fees.3", "FRA", 150),
    ] {
        sim.advance_days(&mut world, 1, None);
        let p = world
            .script_state()
            .pending_events
            .iter()
            .find(|p| p.event_id == id)
            .expect(id);
        assert_eq!(p.target_country, tag);
        world
            .execute(
                Command::ResolveEventOption {
                    country: tag.into(),
                    instance_id: p.instance_id,
                    option_index: 0,
                },
                sim.clock().date(),
            )
            .unwrap();
        assert_eq!(world.tariff_permille("ENG"), Some(rate));
        assert_eq!(world.tariff_permille("FRA"), None);
    }
}

fn declaration_catalog(
    files: &[(&str, &str)],
    dlcs: &[&str],
) -> (augustus_core::script::ScriptCatalog, Vec<ScriptDiagnostic>) {
    let overlay = tempfile::tempdir().unwrap();
    for (relative, text) in files {
        let file = overlay.path().join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let mut layers = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .layers()
    .to_vec();
    layers.push(ContentLayer {
        id: "mod:declarations".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    for dlc in dlcs {
        let dir = overlay.path().join("dlc_layers").join(dlc);
        fs::create_dir_all(&dir).unwrap();
        layers.push(ContentLayer {
            id: (*dlc).into(),
            kind: LayerKind::Dlc,
            source: MountSource::Directory(dir),
            replace_paths: vec![],
        });
    }
    crate::compile_script_catalog(&ContentStack::from_layers(layers))
}

const DECLARATION_GOVERNMENTS: &str = r#"
monarchy = {
    reform_levels = {
        crown = { reforms = { alpha_reform beta_reform legacy_alpha } }
        council = { reforms = { gamma_reform delta_reform } }
    }
    basic_reform = crown_mechanic
    legacy_government = { legacy_alpha legacy_beta }
    exclusive_reforms = { alpha_reform beta_reform }
    exclusive_reforms = { gamma_reform delta_reform }
    color = { 12 34 56 }
}
republic = {
    reform_levels = {
        senate = { reforms = { alpha_reform gamma_reform } }
        charter = { reforms = { beta_reform } }
    }
    basic_reform = senate_mechanic
    legacy_government = { legacy_beta }
    exclusive_reforms = { alpha_reform gamma_reform }
}
tribal = {
    reform_levels = { camp = { reforms = { alpha_reform } } }
    basic_reform = camp_mechanic
}
native = {
    reform_levels = { hearth = { reforms = { legacy_alpha } } }
    basic_reform = hearth_mechanic
}
theocracy = {
    reform_levels = { altar = { reforms = { beta_reform legacy_alpha } } }
    basic_reform = altar_mechanic
    exclusive_reforms = { beta_reform legacy_alpha }
}
pre_dharma_mapping = {
    legacy_alpha = { government = monarchy legacy_government = legacy_alpha }
    legacy_beta = { government = republic legacy_government = legacy_beta }
}
"#;

const DECLARATION_DEFAULTS: &str = r#"
defaults_reform = {
    allow_normal_conversion = yes
    valid_for_new_country = yes
    fixed_rank = 0
    has_parliament = no
    revolutionary = no
    nomad = no
    lock_level_when_selected = no
    custom_attributes = { default_attr = yes }
}
"#;

const DECLARATION_MECHANICS: &str = r#"
crown_mechanic = { basic_reform = yes monarchy = yes custom_attributes = { crown_attr = yes } }
senate_mechanic = { basic_reform = yes republic = yes }
camp_mechanic = { basic_reform = yes tribal = yes }
hearth_mechanic = { basic_reform = yes native_mechanic = yes }
altar_mechanic = { basic_reform = yes papacy = yes }
"#;

const DECLARATION_REFORMS: &str = r#"
legacy_alpha = { icon = legacy_alpha legacy_government = yes modifiers = { max_absolutism = 5 } }
legacy_beta = { icon = legacy_beta legacy_government = yes }
alpha_reform = {
    icon = "alpha_icon"
    allow_normal_conversion = no
    legacy_equivalent = legacy_alpha
    fixed_rank = 3
    lock_level_when_selected = yes
    potential = { has_reform = alpha_reform }
    trigger = { NOT = { has_dlc = "Winter" } }
    modifiers = {
        max_absolutism = 10
        reform_progress_growth = 0.15
        monthly_reform_progress_modifier = 0.05
        monthly_reform_progress = 1.5
        monthly_reform_progress_building = 0.25
        unsupported_metric = 3
    }
    custom_attributes = { shared_attr = yes keep_attr = yes }
    government_abilities = { drill_mechanic }
    conditional = {
        allow = { has_dlc = "Summer" }
        custom_attributes = { shared_attr = no }
        has_parliament = yes
        government_abilities = { senate_mechanic }
        states_general_mechanic = { statists = { global_unrest = -1 } }
    }
    conditional = {
        allow = { NOT = { has_dlc = "Winter" } }
        custom_attributes = { winter_off = yes }
    }
    conditional = {
        allow = { OR = { has_dlc = "Summer" has_dlc = "Spring" } }
        custom_attributes = { either_dlc = yes }
    }
    conditional = {
        allow = { or = { has_dlc = "Summer" has_dlc = "Autumn" } }
        custom_attributes = { lowercase_or = yes }
    }
    conditional = {
        allow = { has_reform = beta_reform }
        custom_attributes = { runtime_gate_attr = yes }
    }
    conditional = {
        allow = { unknown_condition = yes }
        custom_attributes = { unknown_gate_attr = yes }
    }
    effect = { add_stability = 1 }
    removed_effect = { add_stability = -1 }
    post_removed_effect = { add_prestige = 1 }
    ai = { factor = 2 modifier = { factor = 0.5 NOT = { tag = FRA } } }
}
beta_reform = {
    icon = beta_icon
    allow_convert = no
    valid_for_nation_designer = no
    nation_designer_cost = -10
    nation_designer_trigger = { religion = catholic }
    duration = 4
    factions_frame = 9
    factions = { guilds_council merchants_council }
    government_abilities = { levy_mechanic }
    conditional = {
        allow = { has_dlc = "Summer" }
        has_parliament = yes
        can_use_trade_post = yes
    }
}
gamma_reform = {
    icon = gamma_old
    allow_normal_conversion = yes
    custom_attributes = { stale_attr = yes }
    modifiers = { max_absolutism = 1 }
}
delta_reform = { icon = delta_icon }
blocked_reform = {
    icon = blocked_icon
    enable = yes
    allow = { always = yes }
}
"#;

const DECLARATION_OVERRIDE: &str = r#"
gamma_reform = {
    icon = gamma_new
    modifiers = { max_absolutism = 7 }
}
"#;

const DECLARATION_MECHANIC_DEFS: &str = r#"
drill_mechanic = { available = { always = yes } }
levy_mechanic = { available = { always = yes } }
senate_mechanic = { available = { always = yes } }
"#;

const DECLARATION_RANKS: &str = r#"
2 = { diplomats = 2 governing_capacity = 123 }
3 = { diplomats = 2 governing_capacity = 456 max_absolutism = 5 free_leader_pool = 1 }
"#;

const DECLARATION_FILES: [(&str, &str); 7] = [
    ("common/governments/01_orders.txt", DECLARATION_GOVERNMENTS),
    (
        "common/government_reforms/01_defaults.txt",
        DECLARATION_DEFAULTS,
    ),
    (
        "common/government_reforms/02_mechanics.txt",
        DECLARATION_MECHANICS,
    ),
    (
        "common/government_reforms/03_reforms.txt",
        DECLARATION_REFORMS,
    ),
    (
        "common/government_reforms/04_override.txt",
        DECLARATION_OVERRIDE,
    ),
    (
        "common/government_ranks/00_government_ranks.txt",
        DECLARATION_RANKS,
    ),
    (
        "common/government_mechanics/00_abilities.txt",
        DECLARATION_MECHANIC_DEFS,
    ),
];

#[test]
fn government_declarations_preserve_arrays_groups_and_dlc_overrides() {
    use augustus_core::{ConditionalGate, ModifierKey, ModifierValue, Money, script::EffectStmt};
    let (catalog, diagnostics) = declaration_catalog(&DECLARATION_FILES, &[]);
    let rules = &catalog.government_rules;
    let report = &catalog.government_report;
    assert_eq!(rules.governments.len(), 5);
    assert_eq!(rules.reforms.len(), 13);
    assert_eq!(report.declarations, 14);
    assert!(report.issues.is_empty());
    assert_eq!(rules.mechanics.len(), 3);
    assert_eq!(report.mechanic_declarations, 3);
    assert_eq!(report.mechanic_references.len(), 3);
    assert_eq!(report.mechanic_reference_counts["drill_mechanic"], 1);
    assert_eq!(report.mechanic_reference_counts["levy_mechanic"], 1);
    assert_eq!(report.mechanic_reference_counts["senate_mechanic"], 1);
    assert!(
        report
            .mechanic_references
            .iter()
            .all(|reference| reference.defined)
    );
    assert!(rules.mechanic("drill_mechanic").unwrap().declared_available);
    assert_eq!(rules.pre_dharma_mapping.len(), 2);
    let known_attributes = rules.known_custom_attributes();
    assert!(known_attributes.contains("shared_attr"));
    assert!(known_attributes.contains("unknown_gate_attr"));
    assert!(!known_attributes.contains("stale_attr"));
    assert_eq!(
        rules.pre_dharma_mapping["legacy_beta"].government,
        "republic"
    );
    assert_eq!(
        rules.pre_dharma_mapping["legacy_beta"].legacy_government,
        "legacy_beta"
    );

    let monarchy = rules.government("monarchy").unwrap();
    assert_eq!(monarchy.basic_reform.as_deref(), Some("crown_mechanic"));
    assert_eq!(
        monarchy
            .tiers
            .iter()
            .map(|tier| (tier.name.as_str(), tier.reforms.len()))
            .collect::<Vec<_>>(),
        [("crown", 3), ("council", 2)]
    );
    assert_eq!(
        monarchy.tiers[0].reforms,
        ["alpha_reform", "beta_reform", "legacy_alpha"]
    );
    assert_eq!(
        monarchy.exclusive_groups,
        [
            vec!["alpha_reform".to_owned(), "beta_reform".to_owned()],
            vec!["gamma_reform".to_owned(), "delta_reform".to_owned()],
        ]
    );
    assert_eq!(monarchy.legacy_reforms, ["legacy_alpha", "legacy_beta"]);
    assert_eq!(monarchy.color_rgb, Some([12, 34, 56]));
    assert_eq!(monarchy.tier_of_reform("alpha_reform"), Some(0));
    assert_eq!(monarchy.tier_of_reform("gamma_reform"), Some(1));
    assert_eq!(rules.government("theocracy").unwrap().tiers.len(), 1);
    assert_eq!(
        rules
            .governments
            .values()
            .map(|government| government.tiers.len())
            .sum::<usize>(),
        7
    );
    assert_eq!(
        rules
            .governments
            .values()
            .flat_map(|government| government.tiers.iter())
            .map(|tier| tier.reforms.len())
            .sum::<usize>(),
        12
    );

    assert_eq!(
        rules.rank_modifiers(2),
        [
            (ModifierKey::Diplomats, ModifierValue::Flat(Money::from(2))),
            (
                ModifierKey::GoverningCapacity,
                ModifierValue::Flat(Money::from(123))
            ),
        ]
    );
    assert!(rules.rank(3).unwrap().unsupported_modifiers.is_empty());
    assert_eq!(
        rules.rank_modifiers(3),
        [
            (ModifierKey::Diplomats, ModifierValue::Flat(Money::from(2))),
            (
                ModifierKey::GoverningCapacity,
                ModifierValue::Flat(Money::from(456))
            ),
            (
                ModifierKey::MaxAbsolutism,
                ModifierValue::Flat(Money::from(5))
            ),
            (
                ModifierKey::FreeLeaderPool,
                ModifierValue::Flat(Money::from(1))
            ),
        ]
    );

    let defaults = rules.reform("defaults_reform").unwrap();
    assert_eq!(defaults.permits.allow_normal_conversion, Some(true));
    assert_eq!(defaults.flags.has_parliament, Some(false));
    assert_eq!(defaults.fixed_rank, Some(0));
    assert_eq!(defaults.lock_level_when_selected, Some(false));

    let alpha = rules.reform("alpha_reform").unwrap();
    assert_eq!(alpha.icon.as_deref(), Some("alpha_icon"));
    assert_eq!(alpha.permits.allow_normal_conversion, Some(false));
    assert_eq!(alpha.permits.allow_convert, None);
    assert_eq!(alpha.lock_level_when_selected, Some(true));
    assert_eq!(alpha.fixed_rank, Some(3));
    assert_eq!(alpha.legacy_equivalent.as_deref(), Some("legacy_alpha"));
    assert!(rules.reform("legacy_alpha").unwrap().is_legacy_government());
    assert!(rules.reform("crown_mechanic").unwrap().is_basic_reform());
    assert_eq!(
        alpha.modifiers,
        [
            (
                ModifierKey::MaxAbsolutism,
                ModifierValue::Flat(Money::from(10))
            ),
            (
                ModifierKey::ReformProgressGrowth,
                ModifierValue::Permille(150)
            ),
            (
                ModifierKey::MonthlyReformProgressModifier,
                ModifierValue::Permille(50)
            ),
            (
                ModifierKey::MonthlyReformProgress,
                ModifierValue::Flat(Money::new(15, 1))
            ),
            (
                ModifierKey::MonthlyReformProgressBuilding,
                ModifierValue::Flat(Money::new(25, 2))
            ),
        ]
    );
    assert_eq!(alpha.unsupported_modifiers, ["unsupported_metric"]);
    assert_eq!(alpha.effect, [EffectStmt::AddStability(1)]);
    assert_eq!(alpha.removed_effect, [EffectStmt::AddStability(-1)]);
    assert_eq!(alpha.post_removed_effect, [EffectStmt::AddPrestige(1000)]);
    assert_eq!(alpha.ai.base_milli, 2000);
    assert_eq!(alpha.ai.modifiers.len(), 1);

    let beta = rules.reform("beta_reform").unwrap();
    assert_eq!(beta.permits.allow_convert, Some(false));
    assert_eq!(beta.permits.valid_for_nation_designer, Some(false));
    assert_eq!(beta.permits.nation_designer_cost, Some(-10));
    assert!(beta.permits.nation_designer_trigger.is_some());
    assert_eq!(beta.duration, Some(4));
    assert_eq!(beta.factions_frame, Some(9));
    assert_eq!(beta.factions, ["guilds_council", "merchants_council"]);
    assert_eq!(beta.government_abilities, ["levy_mechanic"]);

    assert_eq!(
        alpha
            .conditionals
            .iter()
            .map(|conditional| conditional.gate)
            .collect::<Vec<_>>(),
        [
            ConditionalGate::Dlc(false),
            ConditionalGate::Dlc(true),
            ConditionalGate::Dlc(false),
            ConditionalGate::Dlc(false),
            ConditionalGate::Runtime,
            ConditionalGate::Unknown,
        ]
    );
    assert_eq!(
        alpha.effective_custom_attributes(),
        [
            ("keep_attr".to_owned(), true),
            ("shared_attr".to_owned(), true),
            ("winter_off".to_owned(), true),
        ]
        .into()
    );
    assert_eq!(alpha.effective_flags().has_parliament, None);
    assert_eq!(
        alpha.effective_government_abilities(),
        ["drill_mechanic".to_owned()].into()
    );
    assert!(!alpha.effective_states_general_mechanic());
    assert_eq!(
        rules
            .resolve_flags(Some("crown_mechanic"), &["alpha_reform"])
            .has_parliament,
        Some(false)
    );
    assert_eq!(
        rules
            .resolve_custom_attributes(Some("crown_mechanic"), &["alpha_reform"])
            .get("default_attr"),
        Some(&true)
    );
    assert_eq!(
        rules
            .resolve_custom_attributes(Some("crown_mechanic"), &["alpha_reform"])
            .get("crown_attr"),
        Some(&true)
    );

    let (summer, _) = declaration_catalog(&DECLARATION_FILES, &["Summer"]);
    let summer_rules = &summer.government_rules;
    let summer_alpha = summer_rules.reform("alpha_reform").unwrap();
    assert_eq!(
        summer_alpha
            .conditionals
            .iter()
            .map(|conditional| conditional.gate)
            .collect::<Vec<_>>(),
        [
            ConditionalGate::Dlc(true),
            ConditionalGate::Dlc(true),
            ConditionalGate::Dlc(true),
            ConditionalGate::Dlc(true),
            ConditionalGate::Runtime,
            ConditionalGate::Unknown,
        ]
    );
    assert_eq!(
        summer_alpha.effective_custom_attributes(),
        [
            ("either_dlc".to_owned(), true),
            ("keep_attr".to_owned(), true),
            ("lowercase_or".to_owned(), true),
            ("shared_attr".to_owned(), false),
            ("winter_off".to_owned(), true),
        ]
        .into()
    );
    assert_eq!(summer_alpha.effective_flags().has_parliament, Some(true));
    assert_eq!(
        summer_alpha.effective_government_abilities(),
        ["drill_mechanic".to_owned(), "senate_mechanic".to_owned()].into()
    );
    assert!(summer_alpha.effective_states_general_mechanic());
    assert_eq!(
        summer_rules
            .resolve_flags(Some("crown_mechanic"), &["alpha_reform"])
            .has_parliament,
        Some(true)
    );
    assert_eq!(
        summer_rules
            .resolve_custom_attributes(Some("crown_mechanic"), &["alpha_reform"])
            .get("shared_attr"),
        Some(&false)
    );
    let summer_beta = summer_rules.reform("beta_reform").unwrap();
    assert_eq!(summer_beta.effective_flags().has_parliament, Some(true));
    assert_eq!(summer_beta.effective_flags().can_use_trade_post, Some(true));

    let (winter, _) = declaration_catalog(&DECLARATION_FILES, &["Winter"]);
    let winter_alpha = winter.government_rules.reform("alpha_reform").unwrap();
    assert_eq!(
        winter_alpha
            .conditionals
            .iter()
            .map(|conditional| conditional.gate)
            .collect::<Vec<_>>(),
        [
            ConditionalGate::Dlc(false),
            ConditionalGate::Dlc(false),
            ConditionalGate::Dlc(false),
            ConditionalGate::Dlc(false),
            ConditionalGate::Runtime,
            ConditionalGate::Unknown,
        ]
    );
    assert_eq!(
        winter
            .government_rules
            .resolve_flags(Some("crown_mechanic"), &["alpha_reform"])
            .has_parliament,
        Some(false)
    );
    assert_eq!(
        winter_alpha
            .effective_custom_attributes()
            .get("shared_attr"),
        Some(&true)
    );
    assert_eq!(
        winter_alpha.effective_custom_attributes().get("winter_off"),
        None
    );
    assert_eq!(
        winter
            .government_rules
            .reform("beta_reform")
            .unwrap()
            .effective_flags()
            .has_parliament,
        None
    );

    let blocked = rules.reform("blocked_reform").unwrap();
    assert_eq!(blocked.unsupported_keys, ["enable", "allow"]);
    for key in ["enable", "allow"] {
        assert!(diagnostics.iter().any(|diagnostic| {
            matches!(
                diagnostic,
                ScriptDiagnostic::UnknownStatement { path, key: found, .. }
                    if found == key && path.ends_with("03_reforms.txt")
            )
        }));
    }
    assert!(diagnostics.iter().any(|diagnostic| {
        matches!(
            diagnostic,
            ScriptDiagnostic::UnknownStatement { key, .. } if key == "unknown_condition"
        )
    }));
}

#[test]
fn duplicate_reform_declaration_replaces_the_whole_previous_definition() {
    use augustus_core::Money;
    let (catalog, _) = declaration_catalog(&DECLARATION_FILES, &[]);
    let rules = &catalog.government_rules;
    let report = &catalog.government_report;
    assert_eq!(report.declarations, 14);
    assert_eq!(rules.reforms.len(), 13);
    let [duplicate] = report.duplicate_declarations.as_slice() else {
        panic!("expected one duplicate declaration");
    };
    assert_eq!(duplicate.id, "gamma_reform");
    assert!(duplicate.previous.path.ends_with("03_reforms.txt"));
    assert!(duplicate.replacement.path.ends_with("04_override.txt"));
    assert!(duplicate.previous.ordinal < duplicate.replacement.ordinal);
    assert_eq!(duplicate.replacement.ordinal, report.declarations);
    assert_eq!(report.reform_sources["gamma_reform"], duplicate.replacement);

    let gamma = rules.reform("gamma_reform").unwrap();
    assert_eq!(gamma.icon.as_deref(), Some("gamma_new"));
    assert_eq!(gamma.permits.allow_normal_conversion, None);
    assert!(gamma.custom_attributes.is_empty());
    assert_eq!(
        gamma.modifiers,
        [(
            ModifierKey::MaxAbsolutism,
            ModifierValue::Flat(Money::from(7))
        )]
    );
}

#[test]
fn government_assembly_report_locates_missing_references_and_tier_ambiguity() {
    use augustus_core::GovernmentAssemblyIssue;
    let (catalog, diagnostics) = declaration_catalog(
        &[
            (
                "common/governments/01_broken.txt",
                r#"
monarchy = {
    reform_levels = {
        first = { reforms = { dup_reform missing_reform } }
        second = { reforms = { dup_reform } }
    }
    basic_reform = missing_base
    legacy_government = { missing_legacy }
    exclusive_reforms = { missing_exclusive }
}
empty_government = { }
pre_dharma_mapping = {
    broken = { government = monarchy }
    lost = { government = nowhere legacy_government = missing_reform }
}
"#,
            ),
            (
                "common/government_reforms/01_dup.txt",
                "dup_reform = { icon = dup legacy_equivalent = missing_target }",
            ),
            (
                "common/government_ranks/00_ranks.txt",
                "not_a_rank = { diplomats = 1 }",
            ),
            (
                "common/government_mechanics/02_broken.txt",
                r#"
broken_mechanic = {
    available = { always = yes }
    powers = {
        base_power = { max = 100 }
        dup_power = { max = 100 }
        dup_power = { max = 150 }
        no_max = { base_monthly_growth = 1 }
    }
    interactions = {
        broken_action = {
            cost_type = missing_power
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        only_cost = {
            cost = 5
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        dup_action = {
            cost_type = base_power
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        dup_action = {
            cost_type = base_power
            cost = 20
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
    }
}
"#,
            ),
        ],
        &[],
    );
    let rules = &catalog.government_rules;
    let report = &catalog.government_report;
    let has_issue =
        |expected: GovernmentAssemblyIssue| report.issues.iter().any(|issue| issue == &expected);
    assert!(has_issue(GovernmentAssemblyIssue::MissingBaseReform {
        government: "empty_government".into(),
    }));
    assert!(has_issue(
        GovernmentAssemblyIssue::MissingBaseReformReference {
            government: "monarchy".into(),
            reform_id: "missing_base".into(),
        }
    ));
    assert!(has_issue(GovernmentAssemblyIssue::MissingReformLevels {
        government: "empty_government".into(),
    }));
    assert!(has_issue(GovernmentAssemblyIssue::AmbiguousReformTier {
        government: "monarchy".into(),
        reform_id: "dup_reform".into(),
        tiers: vec![0, 1],
    }));
    assert!(has_issue(GovernmentAssemblyIssue::MissingReformReference {
        government: "monarchy".into(),
        tier: "first".into(),
        reform_id: "missing_reform".into(),
    }));
    assert!(has_issue(
        GovernmentAssemblyIssue::MissingLegacyReformReference {
            government: "monarchy".into(),
            reform_id: "missing_legacy".into(),
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::MissingExclusiveReformReference {
            government: "monarchy".into(),
            reform_id: "missing_exclusive".into(),
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::MissingLegacyEquivalentReference {
            reform_id: "dup_reform".into(),
            target: "missing_target".into(),
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::InvalidPreDharmaMapping {
            legacy_id: "broken".into(),
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::MissingPreDharmaGovernment {
            legacy_id: "lost".into(),
            government: "nowhere".into(),
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::MissingPreDharmaLegacyReference {
            legacy_id: "lost".into(),
            reform_id: "missing_reform".into(),
        }
    ));
    assert!(has_issue(GovernmentAssemblyIssue::InvalidRank {
        rank: "not_a_rank".into(),
    }));
    assert!(has_issue(GovernmentAssemblyIssue::DuplicateMechanicPower {
        mechanic: "broken_mechanic".into(),
        power: "dup_power".into(),
    }));
    assert!(has_issue(
        GovernmentAssemblyIssue::DuplicateMechanicInteraction {
            mechanic: "broken_mechanic".into(),
            interaction: "dup_action".into(),
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::MissingMechanicPowerReference {
            mechanic: "broken_mechanic".into(),
            interaction: "broken_action".into(),
            power: "missing_power".into(),
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::MissingMechanicCostType {
            mechanic: "broken_mechanic".into(),
            interaction: "only_cost".into(),
        }
    ));
    assert!(has_issue(GovernmentAssemblyIssue::InvalidMechanicPower {
        mechanic: "broken_mechanic".into(),
        power: "no_max".into(),
        reason: augustus_core::MechanicIssueReason::MissingMax,
    }));
    assert_eq!(rules.governments.len(), 2);
    assert!(rules.reforms.contains_key("dup_reform"));
    let monarchy = rules.government("monarchy").unwrap();
    assert!(monarchy.is_ambiguous("dup_reform"));
    assert_eq!(monarchy.tier_of_reform("dup_reform"), None);
    assert_eq!(monarchy.tier_of_reform("missing_reform"), Some(0));
    assert!(!rules.pre_dharma_mapping.contains_key("broken"));
    assert!(rules.pre_dharma_mapping.contains_key("lost"));
    assert!(diagnostics.iter().any(|diagnostic| {
        matches!(
            diagnostic,
            ScriptDiagnostic::InvalidValue { key, .. } if key == "not_a_rank"
        )
    }));
}

#[test]
fn government_scripts_compile_triggers_effects_macros_and_diagnostics() {
    use augustus_core::script::{EffectStmt as E, Metric, TriggerExpr as T};

    let (catalog, diagnostics) = declaration_catalog(
        &[
            (
                "common/governments/01_journey.txt",
                r#"
monarchy = {
    reform_levels = {
        crown = { reforms = { alpha_reform beta_reform } }
        council = { reforms = { gamma_reform } }
    }
    basic_reform = crown_mechanic
}
republic = {
    reform_levels = { senate = { reforms = { gamma_reform } } }
    basic_reform = rep_mechanic
}
broken_base = {
    reform_levels = { crown = { reforms = { alpha_reform } } }
    basic_reform = broken_base_mech
}
"#,
            ),
            (
                "common/government_reforms/01_journey.txt",
                r#"
defaults_reform = {
    allow_normal_conversion = yes
    has_parliament = no
    revolutionary = no
}
crown_mechanic = {
    basic_reform = yes
    monarchy = yes
    custom_attributes = { test_attr = yes }
    government_abilities = { open_mechanic test_mechanic }
    effect = { set_country_flag = adopted }
}
rep_mechanic = { basic_reform = yes republic = yes }
broken_base_mech = { basic_reform = yes monarchy = yes effect = { set_country_flag = base_hook } }
alpha_reform = {
    potential = { always = yes }
    trigger = { always = yes }
    custom_attributes = { test_attr = yes }
    effect = { set_country_flag = alpha_hook }
}
beta_reform = {
    removed_effect = { change_government_reform_progress = -5 }
}
gamma_reform = {
    effect = { tooltip = "hint" }
}
hidden_hook_reform = {
    effect = { hidden_effect = { some_unknown_effect = yes } }
}
parliament_reform = {
    post_removed_effect = { give_estate_land_share_init = { estate = estate_nobles } }
}
"#,
            ),
            (
                "common/government_mechanics/01_journey.txt",
                r#"
open_mechanic = {
    available = { always = yes }
    powers = {
        open_power = {
            max = 100
            base_monthly_growth = 0.5
            monarch_power = adm
        }
    }
    interactions = {
        open_action = {
            cost_type = open_power
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { set_country_flag = opened }
            ai_chance = { }
        }
    }
}
test_mechanic = { available = { has_dlc = "Domination" } }
unknown_mechanic = { available = { some_unknown_trigger = yes } }
missing_available_mechanic = { powers = { } }
"#,
            ),
            (
                "common/government_ranks/00_journey.txt",
                "2 = { diplomats = 1 }\n",
            ),
            (
                "common/scripted_effects/01_journey.txt",
                r#"
bonus_progress = { change_government_reform_progress = $SIGN$10 }
empty_progress = { change_government_reform_progress = $VALUE$ }
structural_progress = { change_government_reform_progress = { value = 5 } }
change_reform_progress_effect = {
    set_country_flag = __$STRENGTH$
    if = {
        limit = { has_country_flag = __small }
        change_government_reform_progress = $SIGN$5
    }
    else_if = {
        limit = { has_country_flag = __medium }
        change_government_reform_progress = $SIGN$10
    }
    else_if = {
        limit = { has_country_flag = __big }
        change_government_reform_progress = $SIGN$15
    }
    else = { log = "change_reform_progress_effect failed!" }
    clr_country_flag = __$STRENGTH$
}
give_estate_land_share_init = {
    change_estate_land_share = {
        estate = $estate$
        share = 20
    }
}
"#,
            ),
            (
                "events/journey.txt",
                r#"
country_event = {
    id = journey.1
    is_triggered_only = yes
    trigger = {
        government = monarchy
        has_reform = alpha_reform
        have_had_reform = beta_reform
        has_reform_on_level = 0
        has_government_attribute = test_attr
        has_government_attribute_short_desc = test_attr
        is_revolutionary = no
        has_parliament = no
        has_government_mechanic = open_mechanic
        government_reform_progress = 50
        government_rank = 2
        reform_level = 1
        has_unlocked_government_reform = { government_reform = alpha_reform }
    }
    immediate = {
        add_government_reform = alpha_reform
        remove_government_reform = beta_reform
        change_government = republic
        change_government_reform_progress = 12.5
        unlock_government_reform = { government_reform = alpha_reform }
        bonus_progress = { SIGN = - }
        bonus_progress = { SIGN = + }
        empty_progress = { VALUE = "" }
        structural_progress = yes
        log = "hint"
        lose_reforms = 4
        add_government_power = { mechanic_type = open_mechanic power_type = p value = 10 }
    }
    option = { name = ok }
}
country_event = {
    id = journey.2
    is_triggered_only = yes
    trigger = {
        has_reform_on_level = -1
        government_rank = 1.5
        has_unlocked_government_reform = { }
        has_unlocked_government_reform = {
            government_reform = alpha_reform
            government_reform = beta_reform
        }
        is_revolutionary = maybe
        has_reform = { }
    }
    immediate = { }
    option = { name = ok }
}
country_event = {
    id = journey.3
    is_triggered_only = yes
    trigger = { always = yes }
    immediate = {
        change_reform_progress_effect = { STRENGTH = small SIGN = - }
        change_reform_progress_effect = { STRENGTH = medium SIGN = + }
    }
    option = { name = ok }
}
country_event = {
    id = journey.4
    is_triggered_only = yes
    trigger = { always = yes }
    immediate = { some_unknown_effect = yes }
    option = { name = ok }
}
country_event = {
    id = journey.5
    is_triggered_only = yes
    trigger = { always = yes }
    immediate = { change_reform_progress_effect = { STRENGTH = small } }
    option = { name = ok }
}
"#,
            ),
        ],
        &[],
    );
    let rules = &catalog.government_rules;
    assert_eq!(rules.mechanics.len(), 4);
    assert!(rules.mechanics["open_mechanic"].declared_available);
    assert!(!rules.mechanics["missing_available_mechanic"].declared_available);
    let open_mechanic = rules.mechanic("open_mechanic").unwrap();
    let open_power = open_mechanic.power("open_power").unwrap();
    assert_eq!(open_power.max, 100_000);
    assert_eq!(open_power.base_monthly_growth, Some(500_000));
    assert_eq!(
        open_power.monarch_power,
        Some(augustus_core::MonarchPowerKind::Adm)
    );
    let open_action = open_mechanic.interaction("open_action").unwrap();
    assert_eq!(open_action.cost_type.as_deref(), Some("open_power"));
    assert_eq!(open_action.cost, Some(10_000));
    assert_eq!(open_action.cooldown_years, Some(0));
    assert!(open_action.ai_empty);
    assert!(open_action.ai_chance.is_none());
    assert!(catalog.mechanic_support("open_mechanic").supported);
    assert!(
        catalog
            .interaction_support("open_mechanic", "open_action")
            .supported
    );
    assert_eq!(
        rules.mechanic_support("unknown_mechanic").first_block,
        Some(augustus_core::SupportGapCode::UnsupportedTrigger)
    );
    assert_eq!(
        rules
            .mechanic_support("missing_available_mechanic")
            .first_block,
        Some(augustus_core::SupportGapCode::UnknownGate)
    );
    assert!(rules.hook_support["alpha_reform"].effect_supported);
    assert!(
        rules.hook_support["hidden_hook_reform"]
            == rules.analyze_reform_hooks(&rules.reforms["hidden_hook_reform"])
    );
    assert!(!rules.hook_support["hidden_hook_reform"].effect_supported);
    assert!(
        rules.hook_support["hidden_hook_reform"]
            .unsupported
            .iter()
            .any(|write| write.key == "some_unknown_effect")
    );
    assert!(rules.hook_support["beta_reform"].removed_effect_supported);
    assert!(rules.hook_support["gamma_reform"].effect_supported);
    assert!(rules.reforms["gamma_reform"].effect.is_empty());
    assert!(rules.hook_support["parliament_reform"].effect_supported);
    assert!(rules.hook_support["parliament_reform"].removed_effect_supported);
    assert!(rules.hook_support["parliament_reform"].post_removed_effect_supported);
    assert!(
        rules.hook_support["parliament_reform"]
            .unsupported
            .is_empty()
    );
    assert_eq!(
        rules.reforms["parliament_reform"].post_removed_effect,
        vec![E::ChangeEstateLandShare {
            estate: "estate_nobles".into(),
            share_milli: 20_000,
        }]
    );
    assert!(catalog.government_report.issues.contains(
        &augustus_core::GovernmentAssemblyIssue::BaseReformHasHooks {
            government: "broken_base".into(),
            reform_id: "broken_base_mech".into(),
        }
    ));

    let event = &catalog.events["journey.1"];
    assert_eq!(
        event.trigger,
        T::And(vec![
            T::Government("monarchy".into()),
            T::HasReform("alpha_reform".into()),
            T::HaveHadReform("beta_reform".into()),
            T::HasReformOnLevel(0),
            T::HasGovernmentAttribute("test_attr".into()),
            T::HasGovernmentAttribute("test_attr".into()),
            T::Not(Box::new(T::IsRevolutionary)),
            T::Not(Box::new(T::HasParliament)),
            T::HasGovernmentMechanic("open_mechanic".into()),
            T::Compare(
                Metric::GovernmentReformProgress,
                augustus_core::script::CompareOp::Ge,
                50_000
            ),
            T::Compare(
                Metric::GovernmentRank,
                augustus_core::script::CompareOp::Ge,
                2
            ),
            T::Compare(Metric::ReformLevel, augustus_core::script::CompareOp::Ge, 1),
            T::HasUnlockedGovernmentReform("alpha_reform".into()),
        ])
    );
    assert_eq!(
        event.immediate,
        vec![
            E::AddGovernmentReform("alpha_reform".into()),
            E::RemoveGovernmentReform("beta_reform".into()),
            E::ChangeGovernment("republic".into()),
            E::ChangeGovernmentReformProgress(12_500),
            E::UnlockGovernmentReform("alpha_reform".into()),
            E::ChangeGovernmentReformProgress(-10_000),
            E::ChangeGovernmentReformProgress(10_000),
            E::InvalidGovernmentEffect("change_government_reform_progress".into()),
            E::InvalidGovernmentEffect("change_government_reform_progress".into()),
            E::UnsupportedGovernment("lose_reforms".into()),
            E::GovernmentPowerChange {
                mechanic_id: "open_mechanic".into(),
                power_id: "p".into(),
                change: augustus_core::PowerChange::AddMilli(10_000),
            },
        ]
    );
    let invalid = |key: &str| {
        diagnostics
            .iter()
            .any(|d| matches!(d, ScriptDiagnostic::InvalidValue { key: found, .. } if found == key))
    };
    for key in [
        "has_reform_on_level",
        "government_rank",
        "has_unlocked_government_reform",
        "is_revolutionary",
        "has_reform",
    ] {
        assert!(invalid(key), "missing invalid diagnostic for {key}");
    }
    assert_eq!(
        diagnostics
            .iter()
            .filter(|d| matches!(
                d,
                ScriptDiagnostic::InvalidValue { key, .. }
                    if key.starts_with("change_government_reform_progress@")
            ))
            .count(),
        2
    );
    let journey2 = &catalog.events["journey.2"];
    let T::And(terms) = &journey2.trigger else {
        panic!("expected and trigger: {:?}", journey2.trigger);
    };
    assert!(terms.iter().any(|term| matches!(term, T::Unsupported)));

    let journey3 = &catalog.events["journey.3"];
    let ifs: Vec<&Vec<(T, Vec<E>)>> = journey3
        .immediate
        .iter()
        .filter_map(|effect| match effect {
            E::If { branches, .. } => Some(branches),
            _ => None,
        })
        .collect();
    let branch_deltas = |branches: &Vec<(T, Vec<E>)>| -> Vec<i64> {
        branches
            .iter()
            .map(|(_, body)| {
                body.iter()
                    .find_map(|item| match item {
                        E::ChangeGovernmentReformProgress(delta) => Some(*delta),
                        _ => None,
                    })
                    .expect("progress change in branch")
            })
            .collect()
    };
    assert_eq!(ifs.len(), 2);
    assert_eq!(branch_deltas(ifs[0]), vec![-5_000, -10_000, -15_000]);
    assert_eq!(branch_deltas(ifs[1]), vec![5_000, 10_000, 15_000]);
    assert!(!journey3.immediate.iter().any(|e| matches!(
        e,
        E::Unsupported
            | E::UnsupportedNamed(_)
            | E::UnsupportedGovernment(_)
            | E::InvalidGovernmentEffect(_)
    )));
    let journey4 = &catalog.events["journey.4"];
    assert_eq!(
        journey4.immediate,
        vec![E::UnsupportedNamed("some_unknown_effect".into())]
    );
    let journey5 = &catalog.events["journey.5"];
    assert_eq!(journey5.immediate, vec![E::Unsupported]);
    assert!(diagnostics.iter().any(|d| matches!(
        d,
        ScriptDiagnostic::InvalidValue { key, value, .. }
            if key == "change_reform_progress_effect" && value == "$SIGN$"
    )));
}

#[test]
fn mechanic_override_replaces_whole_definition_and_keeps_siblings() {
    use augustus_core::{GovernmentAssemblyIssue, PowerModifierValueKind, SupportGapCode};
    let (catalog, diagnostics) = declaration_catalog(
        &[
            (
                "common/government_mechanics/01_first.txt",
                r#"
shared_mechanic = {
    alert_icon_gfx = GFX_old
    alert_icon_index = 1
    available = { always = yes }
    powers = {
        old_power = { max = 100 }
    }
    interactions = {
        old_action = {
            cost_type = old_power
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
    }
}
other_mechanic = {
    available = { always = yes }
    powers = { other_power = { max = 100 } }
}
stale_mechanic = {
    available = { always = yes }
    powers = { bad = { base_monthly_growth = 1 } }
}
"#,
            ),
            (
                "common/government_mechanics/02_second.txt",
                r#"
shared_mechanic = {
    alert_icon_gfx = GFX_new
    alert_icon_index = 2
    available = { always = yes }
    powers = {
        new_power = { max = 150 base_monthly_growth = 0 }
        boost_shared = { max = 100 }
    }
    interactions = {
        new_action = {
            cost_type = new_power
            cost = 20
            cooldown_years = 1
            trigger = { }
            effect = { add_stability = 1 }
        }
        stale_action = {
            cost_type = old_power
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
    }
}
stale_mechanic = {
    available = { always = yes }
    powers = { good = { max = 100 } }
}
another_mechanic = {
    available = { always = yes }
    powers = { shared_power = { max = 100 } }
    interactions = {
        boost_militarization = {
            cost_type = shared_power
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
    }
}
third_mechanic = {
    available = { always = yes }
    powers = { shared_power = { max = 150 } }
    interactions = {
        boost_militarization = {
            cost_type = shared_power
            cost = 20
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
    }
}
"#,
            ),
        ],
        &[],
    );
    let rules = &catalog.government_rules;
    let report = &catalog.government_report;
    assert_eq!(rules.mechanics.len(), 5);
    assert_eq!(report.mechanic_declarations, 7);
    assert_eq!(report.duplicate_mechanic_declarations.len(), 2);
    let shared_duplicate = &report.duplicate_mechanic_declarations[0];
    assert_eq!(shared_duplicate.id, "shared_mechanic");
    assert!(shared_duplicate.previous.path.ends_with("01_first.txt"));
    assert_eq!(shared_duplicate.previous.ordinal, 1);
    assert!(shared_duplicate.replacement.path.ends_with("02_second.txt"));
    assert_eq!(shared_duplicate.replacement.ordinal, 4);
    assert_eq!(
        report.mechanic_sources["shared_mechanic"],
        shared_duplicate.replacement
    );

    let shared = rules.mechanic("shared_mechanic").unwrap();
    assert_eq!(shared.alert_icon_gfx.as_deref(), Some("GFX_new"));
    assert_eq!(shared.alert_icon_index, Some(2));
    assert_eq!(
        shared
            .powers
            .iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>(),
        ["new_power", "boost_shared"]
    );
    assert!(shared.power("old_power").is_none());
    assert!(shared.interaction("old_action").is_none());
    assert_eq!(
        shared
            .interactions
            .iter()
            .map(|i| i.id.as_str())
            .collect::<Vec<_>>(),
        ["new_action", "stale_action"]
    );
    assert_eq!(shared.power("new_power").unwrap().max, 150_000);
    assert_eq!(
        shared.power("new_power").unwrap().base_monthly_growth,
        Some(0)
    );
    assert!(
        rules
            .mechanic("other_mechanic")
            .unwrap()
            .power("other_power")
            .is_some()
    );

    let stale = rules.mechanic("stale_mechanic").unwrap();
    assert!(stale.power("bad").is_none());
    assert!(stale.power("good").is_some());
    assert!(!report.issues.iter().any(|issue| matches!(
        issue,
        GovernmentAssemblyIssue::InvalidMechanicPower { power, .. } if power == "bad"
    )));

    let another = rules.mechanic("another_mechanic").unwrap();
    let third = rules.mechanic("third_mechanic").unwrap();
    assert_eq!(another.power("shared_power").unwrap().max, 100_000);
    assert_eq!(third.power("shared_power").unwrap().max, 150_000);
    assert!(another.interaction("boost_militarization").is_some());
    assert!(third.interaction("boost_militarization").is_some());
    assert!(!report.issues.iter().any(|issue| matches!(
        issue,
        GovernmentAssemblyIssue::DuplicateMechanicInteraction { interaction, .. }
            if interaction == "boost_militarization"
    )));
    assert_eq!(
        rules.resolve_generated_power_key("monthly_new_power"),
        Some(augustus_core::GeneratedPowerModifierKey {
            power_id: "new_power".into(),
            kind: PowerModifierValueKind::Monthly,
        })
    );
    assert_eq!(
        rules.resolve_generated_power_key("new_power_gain_modifier"),
        Some(augustus_core::GeneratedPowerModifierKey {
            power_id: "new_power".into(),
            kind: PowerModifierValueKind::Gain,
        })
    );
    assert!(
        rules
            .resolve_generated_power_key("monthly_shared_power")
            .is_none()
    );
    assert!(
        rules
            .resolve_generated_power_key("monthly_old_power")
            .is_none()
    );

    assert!(
        report
            .issues
            .contains(&GovernmentAssemblyIssue::AmbiguousMechanicPowerKey {
                power: "shared_power".into(),
                mechanics: vec!["another_mechanic".into(), "third_mechanic".into()],
            })
    );
    assert!(
        report
            .issues
            .contains(&GovernmentAssemblyIssue::MissingMechanicPowerReference {
                mechanic: "shared_mechanic".into(),
                interaction: "stale_action".into(),
                power: "old_power".into(),
            })
    );
    assert_eq!(report.issues.len(), 2);
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::InvalidValue { key, .. } if key == "max"
    )));
    assert_eq!(
        rules
            .interaction_support("shared_mechanic", "stale_action")
            .first_block,
        Some(SupportGapCode::UnknownPower)
    );
    assert!(
        rules
            .power_support("another_mechanic", "shared_power")
            .supported
    );
    assert!(
        rules
            .power_support("third_mechanic", "shared_power")
            .supported
    );
    assert!(rules.mechanic_support("stale_mechanic").supported);
    assert_eq!(
        rules.power_support("stale_mechanic", "bad").first_block,
        Some(SupportGapCode::UnknownPower)
    );
}

#[test]
fn mechanic_powers_and_interactions_parse_defaults_zeros_and_special_fields() {
    use augustus_core::{
        MechanicPower, ModifierValue, MonarchPowerKind, Money, PowerModifierKind,
        PowerModifierValue, PowerModifierValueKind, SupportGapCode,
        script::{EffectStmt as E, TriggerExpr as T},
    };
    let files = [(
        "common/government_mechanics/01_special.txt",
        r#"
special_mechanic = {
    alert_icon_gfx = GFX_special
    alert_icon_index = 7
    available = {
        OR = {
            has_dlc = "Summer"
            has_country_flag = special_unlocked
        }
    }
    powers = {
        zero_power = {
            min = 0
            max = 150
            default = 0
            base_monthly_growth = 0
            monarch_power = adm
            reset_on_new_ruler = no
            increases_with_global = no
            is_good = no
            show_before_interactions = yes
            gui = special_power_gui
            scaled_modifier = {
                trigger = { has_dlc = "Summer" }
                modifier = {
                    core_creation = -0.25
                    monthly_zero_power = 0.5
                    zero_power_gain_modifier = 0.25
                }
                start_value = 10
                end_value = 90
                extend_beyond_value = no
            }
            reverse_scaled_modifier = {
                modifier = { stability_cost_modifier = 1 }
                start_value = 90
                end_value = 10
            }
            range_modifier = {
                modifier = { global_unrest = 1 }
                start_value = 50
                end_value = 50
                extend_beyond_value = yes
            }
            on_max_reached = {
                set_country_flag = zero_maxed
                custom_tooltip = zero_tt
                hidden_effect = { add_stability = 1 }
            }
            on_min_reached = {
                tooltip = { add_stability = -5 }
                add_prestige = 1
            }
        }
        omitted_power = {
            min = -100
            max = 100
            default = -25
            base_monthly_growth = 0.25
            monarch_power = DIP
            reset_on_new_ruler = yes
            development_scaled_monthly_growth = 0.02
            is_good = yes
        }
        capped_power = {
            max = 100
            base_monthly_growth = -0.3
            development_scaled_capped_monthly_growth = -0.25
            development_scale_cap = 1
            reset_on_new_ruler = no
        }
        multi_scaled_power = {
            max = 100
            scaled_modifier = { modifier = { max_absolutism = 1 } }
            scaled_modifier = {
                trigger = { has_dlc = "Summer" }
                modifier = { max_absolutism = 2 }
            }
        }
        bare_power = { max = 100 }
    }
    interactions = {
        explicit_zero = {
            cost_type = zero_power
            cost = 10
            cooldown_years = 0
            cooldown_token = shared_group
            cooldown_desc = SHARED_DESC
            trigger = { }
            effect = {
                custom_tooltip = some_key
                tooltip = { some_unknown_effect = yes }
                hidden_effect = { add_stability = 1 }
                set_country_flag = did_action
            }
            center = no
            gui = "special_interaction_gui"
            icon = GFX_special_icon
            ai_chance = {
                factor = 7
                modifier = { factor = 2 is_at_war = yes }
            }
        }
        shared_token = {
            cost_type = zero_power
            cost = 20
            cooldown_years = 5
            cooldown_token = shared_group
            cooldown_desc = SHARED_DESC
            trigger = { always = yes }
            effect = { add_stability = 1 }
            ai_chance = { }
        }
        missing_cooldown = {
            cost_type = zero_power
            cost = 10
            trigger = { }
            effect = { add_stability = 1 }
        }
        conditional_action = {
            cost_type = zero_power
            cost = 10
            cooldown_years = 1
            trigger = { has_dlc = "Summer" }
            effect = { add_stability = 1 }
        }
        no_trigger_action = {
            cost_type = zero_power
            cost = 10
            cooldown_years = 1
            effect = { add_stability = 1 }
        }
    }
}
no_gate = {
    powers = { p = { max = 100 } }
}
"#,
    )];
    let (catalog, diagnostics) = declaration_catalog(&files, &[]);
    let rules = &catalog.government_rules;
    let report = &catalog.government_report;
    assert!(report.issues.is_empty(), "{:?}", report.issues);
    assert!(!diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::InvalidValue { .. } | ScriptDiagnostic::UnknownStatement { .. }
    )));
    let mechanic = rules.mechanic("special_mechanic").unwrap();
    assert!(mechanic.declared_available);
    assert_eq!(mechanic.alert_icon_gfx.as_deref(), Some("GFX_special"));
    assert_eq!(mechanic.alert_icon_index, Some(7));
    assert_eq!(
        mechanic.available,
        T::Or(vec![
            T::HasDlc("Summer".into()),
            T::HasCountryFlag("special_unlocked".into()),
        ])
    );

    let zero = mechanic.power("zero_power").unwrap();
    assert_eq!(
        (zero.min, zero.max, zero.default, zero.base_monthly_growth),
        (Some(0), 150_000, Some(0), Some(0))
    );
    assert_eq!(zero.monarch_power, Some(MonarchPowerKind::Adm));
    assert_eq!(zero.reset_on_new_ruler, Some(false));
    assert_eq!(zero.increases_with_global, Some(false));
    assert_eq!(zero.is_good, Some(false));
    assert_eq!(zero.show_before_interactions, Some(true));
    assert_eq!(zero.gui.as_deref(), Some("special_power_gui"));
    assert!(zero.development_scaled_monthly_growth.is_none());
    assert!(zero.development_scaled_capped_monthly_growth.is_none());
    assert!(zero.development_scale_cap.is_none());
    assert!(zero.unsupported_keys.is_empty());
    assert_eq!(zero.modifiers.len(), 3);
    let scaled = &zero.modifiers[0];
    assert_eq!(scaled.kind, PowerModifierKind::Scaled);
    assert_eq!(scaled.trigger, T::HasDlc("Summer".into()));
    assert_eq!(scaled.start_value, Some(10_000));
    assert_eq!(scaled.end_value, Some(90_000));
    assert_eq!(scaled.extend_beyond_value, Some(false));
    assert_eq!(
        scaled.values,
        [(ModifierKey::CoreCreationCost, ModifierValue::Permille(-250))]
    );
    assert_eq!(
        scaled.power_values,
        [
            PowerModifierValue {
                power_id: "zero_power".into(),
                kind: PowerModifierValueKind::Monthly,
                amount: 500_000,
            },
            PowerModifierValue {
                power_id: "zero_power".into(),
                kind: PowerModifierValueKind::Gain,
                amount: 250_000,
            },
        ]
    );
    let reverse = &zero.modifiers[1];
    assert_eq!(reverse.kind, PowerModifierKind::ReverseScaled);
    assert_eq!(reverse.trigger, T::Always(true));
    assert_eq!(reverse.start_value, Some(90_000));
    assert_eq!(reverse.end_value, Some(10_000));
    assert_eq!(reverse.extend_beyond_value, None);
    assert_eq!(
        reverse.values,
        [(
            ModifierKey::StabilityCostModifier,
            ModifierValue::Permille(1_000)
        )]
    );
    let range = &zero.modifiers[2];
    assert_eq!(range.kind, PowerModifierKind::Range);
    assert_eq!(range.start_value, Some(50_000));
    assert_eq!(range.end_value, Some(50_000));
    assert_eq!(range.extend_beyond_value, Some(true));
    assert_eq!(
        range.values,
        [(
            ModifierKey::GlobalUnrest,
            ModifierValue::Flat(Money::from(1))
        )]
    );
    assert_eq!(
        zero.on_max_reached,
        [E::SetCountryFlag("zero_maxed".into()), E::AddStability(1),]
    );
    assert_eq!(zero.on_min_reached, [E::AddPrestige(1_000)]);

    let omitted = mechanic.power("omitted_power").unwrap();
    assert_eq!(
        (
            omitted.min,
            omitted.max,
            omitted.default,
            omitted.base_monthly_growth
        ),
        (Some(-100_000), 100_000, Some(-25_000), Some(250_000))
    );
    assert_eq!(omitted.monarch_power, Some(MonarchPowerKind::Dip));
    assert_eq!(omitted.reset_on_new_ruler, Some(true));
    assert_eq!(omitted.increases_with_global, None);
    assert_eq!(omitted.is_good, Some(true));
    assert_eq!(omitted.show_before_interactions, None);
    assert_eq!(omitted.development_scaled_monthly_growth, Some(20_000));
    assert!(omitted.development_scaled_capped_monthly_growth.is_none());
    assert_eq!(omitted.effective_min(), -100_000);
    assert_eq!(omitted.effective_default(), -25_000);

    let capped = mechanic.power("capped_power").unwrap();
    assert_eq!(capped.development_scaled_monthly_growth, None);
    assert_eq!(
        capped.development_scaled_capped_monthly_growth,
        Some(-250_000)
    );
    assert_eq!(capped.development_scale_cap, Some(1_000_000));
    assert_eq!(capped.base_monthly_growth, Some(-300_000));
    assert_eq!(capped.reset_on_new_ruler, Some(false));
    assert_eq!(capped.monarch_power, None);

    let multi_scaled = mechanic.power("multi_scaled_power").unwrap();
    assert_eq!(multi_scaled.modifiers.len(), 2);
    assert_eq!(
        multi_scaled.modifiers[0].values,
        [(
            ModifierKey::MaxAbsolutism,
            ModifierValue::Flat(Money::from(1))
        )]
    );
    assert_eq!(multi_scaled.modifiers[0].trigger, T::Always(true));
    assert_eq!(
        multi_scaled.modifiers[1].trigger,
        T::HasDlc("Summer".into())
    );
    assert_eq!(
        multi_scaled.modifiers[1].values,
        [(
            ModifierKey::MaxAbsolutism,
            ModifierValue::Flat(Money::from(2))
        )]
    );

    let bare: &MechanicPower = mechanic.power("bare_power").unwrap();
    assert_eq!(
        (
            bare.min,
            bare.default,
            bare.base_monthly_growth,
            bare.reset_on_new_ruler,
            bare.is_good,
        ),
        (None, None, None, None, None)
    );
    assert_eq!(bare.effective_min(), 0);
    assert_eq!(bare.effective_default(), 0);
    assert_eq!(bare.effective_base_monthly_growth(), 0);

    let explicit_zero = mechanic.interaction("explicit_zero").unwrap();
    assert_eq!(explicit_zero.cost_type.as_deref(), Some("zero_power"));
    assert_eq!(explicit_zero.cost, Some(10_000));
    assert_eq!(explicit_zero.cooldown_years, Some(0));
    assert_eq!(
        explicit_zero.cooldown_token.as_deref(),
        Some("shared_group")
    );
    assert_eq!(explicit_zero.cooldown_desc.as_deref(), Some("SHARED_DESC"));
    assert_eq!(explicit_zero.trigger, T::Always(true));
    assert_eq!(
        explicit_zero.effect,
        [E::AddStability(1), E::SetCountryFlag("did_action".into()),]
    );
    assert_eq!(explicit_zero.center, Some(false));
    assert_eq!(
        explicit_zero.gui.as_deref(),
        Some("special_interaction_gui")
    );
    assert_eq!(explicit_zero.icon.as_deref(), Some("GFX_special_icon"));
    assert!(!explicit_zero.ai_empty);
    let ai = explicit_zero.ai_chance.as_ref().unwrap();
    assert_eq!(ai.base_milli, 7_000);
    assert_eq!(ai.modifiers.len(), 1);
    assert_eq!(ai.modifiers[0].factor_milli, 2_000);
    assert_eq!(ai.modifiers[0].trigger, T::IsAtWar);

    let shared_token = mechanic.interaction("shared_token").unwrap();
    assert_eq!(shared_token.cooldown_token.as_deref(), Some("shared_group"));
    assert_eq!(shared_token.cooldown_desc.as_deref(), Some("SHARED_DESC"));
    assert_eq!(shared_token.cooldown_years, Some(5));
    assert!(shared_token.ai_empty);
    assert!(shared_token.ai_chance.is_none());
    assert_eq!(shared_token.trigger, T::Always(true));

    let missing_cooldown = mechanic.interaction("missing_cooldown").unwrap();
    assert_eq!(missing_cooldown.cooldown_years, None);
    assert_eq!(missing_cooldown.center, None);
    assert_eq!(
        rules
            .interaction_support("special_mechanic", "missing_cooldown")
            .first_block,
        Some(SupportGapCode::MissingCooldownSemantics)
    );
    let no_trigger = mechanic.interaction("no_trigger_action").unwrap();
    assert_eq!(no_trigger.trigger, T::Always(true));
    let conditional = mechanic.interaction("conditional_action").unwrap();
    assert_eq!(conditional.trigger, T::HasDlc("Summer".into()));
    assert!(rules.mechanic_support("special_mechanic").supported);
    assert!(
        rules
            .interaction_support("special_mechanic", "explicit_zero")
            .supported
    );
    assert!(
        rules
            .interaction_support("special_mechanic", "shared_token")
            .supported
    );
    assert!(
        rules
            .interaction_support("special_mechanic", "conditional_action")
            .supported
    );
    assert!(
        rules
            .interaction_support("special_mechanic", "no_trigger_action")
            .supported
    );

    let no_gate = rules.mechanic("no_gate").unwrap();
    assert!(!no_gate.declared_available);
    assert_eq!(no_gate.available, T::Always(true));
    assert_eq!(
        rules.mechanic_support("no_gate").first_block,
        Some(SupportGapCode::UnknownGate)
    );
    assert_eq!(
        rules.mechanic_support("missing_mechanic").first_block,
        Some(SupportGapCode::UnknownMechanic)
    );
}

#[test]
fn mechanic_declarations_isolate_bad_definitions_with_precise_diagnostics() {
    use augustus_core::{
        GovernmentAssemblyIssue, MechanicIssueReason, PowerModifierKind, SupportGapCode,
        script::{EffectStmt as E, TriggerExpr as T},
    };
    let (catalog, diagnostics) = declaration_catalog(
        &[(
            "common/government_mechanics/01_broken.txt",
            r#"
broken_mechanic = {
    available = { always = yes }
    powers = {
        no_max = { base_monthly_growth = 1 }
        bad_axis = { max = 100 monarch_power = ADMIRAL }
        dup_scalar = { max = 100 max = 120 base_monthly_growth = 1 }
        bad_number = { max = 100 base_monthly_growth = not_a_number }
        conflict_growth = {
            max = 100
            development_scaled_monthly_growth = 0.02
            development_scaled_capped_monthly_growth = -0.25
        }
        cap_unpaired = {
            max = 100
            development_scaled_capped_monthly_growth = -0.25
        }
        inverted_power = { min = 120 max = 100 }
        default_out = { max = 100 default = 200 }
        bad_range_scaled = {
            max = 100
            scaled_modifier = {
                modifier = { max_absolutism = 1 }
                start_value = 50
                end_value = 50
            }
        }
        bad_range_range = {
            max = 100
            range_modifier = {
                modifier = { max_absolutism = 1 }
                start_value = 80
                end_value = 20
            }
        }
        bad_shape_modifier = { max = 100 scaled_modifier = yes }
        unknown_modifier_power = {
            max = 100
            scaled_modifier = { modifier = { not_a_real_modifier = 5 } }
        }
        bad_generated_power = {
            max = 100
            scaled_modifier = { modifier = { monthly_base_power = nope } }
        }
    }
}
broken_interactions = {
    available = { always = yes }
    powers = { base_power = { max = 100 } }
    interactions = {
        negative_cost = {
            cost_type = base_power
            cost = -5
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        malformed_cost = {
            cost = abc
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        missing_cost_type = {
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        dangling_cost = {
            cost_type = ghost_power
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        type_without_cost = {
            cost_type = base_power
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        negative_cooldown = {
            cost_type = base_power
            cost = 10
            cooldown_years = -2
            trigger = { }
            effect = { add_stability = 1 }
        }
        malformed_cooldown = {
            cost_type = base_power
            cost = 10
            cooldown_years = 1.5
            trigger = { }
            effect = { add_stability = 1 }
        }
        non_equal_action = {
            cost_type != base_power
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        bad_trigger = {
            cost_type = base_power
            cost = 10
            cooldown_years = 0
            trigger = yes
            effect = { add_stability = 1 }
        }
        bad_effect = {
            cost_type = base_power
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = yes
        }
        empty_effect = {
            cost_type = base_power
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { tooltip = { add_stability = 1 } }
        }
        duplicate_scalar_action = {
            cost_type = base_power
            cost = 10
            cost = 20
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
    }
}
duplicate_mechanic = {
    available = { always = yes }
    powers = {
        dup = { max = 100 }
        dup = { max = 150 }
    }
    interactions = {
        act = {
            cost_type = dup
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        act = {
            cost_type = dup
            cost = 20
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
    }
}
duplicate_action_mechanic = {
    available = { always = yes }
    powers = { p = { max = 100 } }
    interactions = {
        act = {
            cost_type = p
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        act = {
            cost_type = p
            cost = 20
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
    }
}
unknown_key_mechanic = {
    enable = yes
    available = { always = yes }
    powers = { p = { max = 100 } }
}
no_gate_mechanic = {
    powers = { p = { max = 100 } }
}
scalar_mechanic = yes
bad_list_mechanic = {
    available = { always = yes }
    interactions = nope
}
"#,
        )],
        &[],
    );
    let rules = &catalog.government_rules;
    let report = &catalog.government_report;
    let has_issue =
        |expected: GovernmentAssemblyIssue| report.issues.iter().any(|issue| issue == &expected);
    let invalid = |key: &str, value: &str| {
        diagnostics.iter().any(|diagnostic| {
            matches!(
                diagnostic,
                ScriptDiagnostic::InvalidValue { key: found, value: found_value, .. }
                    if found == key && found_value == value
            )
        })
    };
    let unknown = |key: &str| {
        diagnostics.iter().any(|diagnostic| {
            matches!(
                diagnostic,
                ScriptDiagnostic::UnknownStatement { key: found, .. } if found == key
            )
        })
    };

    let broken = rules.mechanic("broken_mechanic").unwrap();
    let broken_interactions = rules.mechanic("broken_interactions").unwrap();
    assert!(broken.power("no_max").is_none());
    assert!(broken.power("base_power").is_none());
    assert!(unknown("not_a_real_modifier"));
    assert!(invalid("max", "{missing}"));
    assert!(invalid("max", "120"));
    assert!(invalid("monarch_power", "ADMIRAL"));
    assert!(invalid("base_monthly_growth", "not_a_number"));
    assert!(invalid("cost", "-5"));
    assert!(invalid("cost", "abc"));
    assert!(invalid("cost", "10"));
    assert!(invalid("cost", "20"));
    assert!(invalid("cost_type", "ghost_power"));
    assert!(invalid("cooldown_years", "-2"));
    assert!(invalid("cooldown_years", "1.5"));
    assert!(invalid("trigger", "yes"));
    assert!(invalid("effect", "yes"));
    assert!(invalid("scaled_modifier", "yes"));
    assert!(unknown("not_a_real_modifier"));
    assert!(invalid("monthly_base_power", "nope"));

    let bad_axis = broken.power("bad_axis").unwrap();
    assert_eq!(bad_axis.monarch_power, None);
    assert_eq!(bad_axis.unsupported_keys, ["monarch_power"]);
    let dup_scalar = broken.power("dup_scalar").unwrap();
    assert_eq!(dup_scalar.max, 120_000);
    assert_eq!(dup_scalar.unsupported_keys, ["max"]);
    let bad_number = broken.power("bad_number").unwrap();
    assert_eq!(bad_number.base_monthly_growth, None);
    assert_eq!(bad_number.unsupported_keys, ["base_monthly_growth"]);
    let conflict = broken.power("conflict_growth").unwrap();
    assert_eq!(conflict.development_scaled_monthly_growth, Some(20_000));
    assert_eq!(
        conflict.development_scaled_capped_monthly_growth,
        Some(-250_000)
    );
    let cap_unpaired = broken.power("cap_unpaired").unwrap();
    assert_eq!(cap_unpaired.development_scale_cap, None);
    let inverted = broken.power("inverted_power").unwrap();
    assert_eq!((inverted.min, inverted.max), (Some(120_000), 100_000));
    let default_out = broken.power("default_out").unwrap();
    assert_eq!(default_out.default, Some(200_000));
    let bad_range_scaled = broken.power("bad_range_scaled").unwrap();
    assert_eq!(
        (
            bad_range_scaled.modifiers[0].start_value,
            bad_range_scaled.modifiers[0].end_value
        ),
        (Some(50_000), Some(50_000))
    );
    let bad_range_range = broken.power("bad_range_range").unwrap();
    assert_eq!(
        (
            bad_range_range.modifiers[0].start_value,
            bad_range_range.modifiers[0].end_value
        ),
        (Some(80_000), Some(20_000))
    );
    let bad_shape = broken.power("bad_shape_modifier").unwrap();
    assert_eq!(bad_shape.modifiers[0].unsupported_keys, ["scaled_modifier"]);
    let unknown_modifier = broken.power("unknown_modifier_power").unwrap();
    assert_eq!(
        unknown_modifier.modifiers[0].unsupported_keys,
        ["not_a_real_modifier"]
    );
    let bad_generated = broken.power("bad_generated_power").unwrap();
    assert_eq!(
        bad_generated.modifiers[0].unsupported_keys,
        ["monthly_base_power"]
    );

    let negative_cost = broken_interactions.interaction("negative_cost").unwrap();
    assert_eq!(negative_cost.cost, Some(-5_000));
    let malformed_cost = broken_interactions.interaction("malformed_cost").unwrap();
    assert_eq!(malformed_cost.cost, None);
    assert_eq!(malformed_cost.unsupported_keys, ["cost"]);
    let missing_cost_type = broken_interactions
        .interaction("missing_cost_type")
        .unwrap();
    assert_eq!(missing_cost_type.cost, Some(10_000));
    assert_eq!(missing_cost_type.cost_type, None);
    let dangling = broken_interactions.interaction("dangling_cost").unwrap();
    assert_eq!(dangling.cost_type.as_deref(), Some("ghost_power"));
    let type_without_cost = broken_interactions
        .interaction("type_without_cost")
        .unwrap();
    assert_eq!(type_without_cost.cost, None);
    assert_eq!(type_without_cost.cooldown_years, Some(0));
    let negative_cooldown = broken_interactions
        .interaction("negative_cooldown")
        .unwrap();
    assert_eq!(negative_cooldown.cooldown_years, None);
    assert_eq!(negative_cooldown.unsupported_keys, ["cooldown_years"]);
    let malformed_cooldown = broken_interactions
        .interaction("malformed_cooldown")
        .unwrap();
    assert_eq!(malformed_cooldown.cooldown_years, None);
    assert_eq!(malformed_cooldown.unsupported_keys, ["cooldown_years"]);
    let non_equal = broken_interactions.interaction("non_equal_action").unwrap();
    assert_eq!(non_equal.cost_type, None);
    assert_eq!(non_equal.cost, Some(10_000));
    assert_eq!(non_equal.unsupported_keys, ["cost_type"]);
    let bad_trigger = broken_interactions.interaction("bad_trigger").unwrap();
    assert_eq!(bad_trigger.trigger, T::Unsupported);
    let bad_effect = broken_interactions.interaction("bad_effect").unwrap();
    assert_eq!(bad_effect.effect, [E::Unsupported]);
    let empty_effect = broken_interactions.interaction("empty_effect").unwrap();
    assert!(empty_effect.effect.is_empty());
    let duplicate_scalar = broken_interactions
        .interaction("duplicate_scalar_action")
        .unwrap();
    assert_eq!(duplicate_scalar.cost, Some(20_000));
    assert_eq!(duplicate_scalar.unsupported_keys, ["cost"]);

    assert!(has_issue(GovernmentAssemblyIssue::InvalidMechanicPower {
        mechanic: "broken_mechanic".into(),
        power: "no_max".into(),
        reason: MechanicIssueReason::MissingMax,
    }));
    assert!(has_issue(GovernmentAssemblyIssue::InvalidMechanicPower {
        mechanic: "broken_mechanic".into(),
        power: "bad_axis".into(),
        reason: MechanicIssueReason::UnknownMonarchPower,
    }));
    assert!(has_issue(GovernmentAssemblyIssue::InvalidMechanicPower {
        mechanic: "broken_mechanic".into(),
        power: "dup_scalar".into(),
        reason: MechanicIssueReason::DuplicateField,
    }));
    assert!(has_issue(GovernmentAssemblyIssue::InvalidMechanicPower {
        mechanic: "broken_mechanic".into(),
        power: "conflict_growth".into(),
        reason: MechanicIssueReason::ConflictingDevelopmentGrowth,
    }));
    assert!(has_issue(GovernmentAssemblyIssue::InvalidMechanicPower {
        mechanic: "broken_mechanic".into(),
        power: "cap_unpaired".into(),
        reason: MechanicIssueReason::UnpairedDevelopmentScaleCap,
    }));
    assert!(has_issue(GovernmentAssemblyIssue::InvalidMechanicPower {
        mechanic: "broken_mechanic".into(),
        power: "inverted_power".into(),
        reason: MechanicIssueReason::InvalidPowerRange,
    }));
    assert!(has_issue(GovernmentAssemblyIssue::InvalidMechanicPower {
        mechanic: "broken_mechanic".into(),
        power: "default_out".into(),
        reason: MechanicIssueReason::DefaultOutOfRange,
    }));
    assert!(has_issue(
        GovernmentAssemblyIssue::InvalidMechanicPowerModifier {
            mechanic: "broken_mechanic".into(),
            power: "bad_range_scaled".into(),
            modifier: PowerModifierKind::Scaled,
            reason: MechanicIssueReason::ZeroDenominator,
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::InvalidMechanicPowerModifier {
            mechanic: "broken_mechanic".into(),
            power: "bad_range_range".into(),
            modifier: PowerModifierKind::Range,
            reason: MechanicIssueReason::InvalidModifierRange,
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::InvalidMechanicPowerModifier {
            mechanic: "broken_mechanic".into(),
            power: "bad_shape_modifier".into(),
            modifier: PowerModifierKind::Scaled,
            reason: MechanicIssueReason::NotObject,
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::InvalidMechanicInteraction {
            mechanic: "broken_interactions".into(),
            interaction: "negative_cost".into(),
            reason: MechanicIssueReason::NegativeCost,
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::InvalidMechanicInteraction {
            mechanic: "broken_interactions".into(),
            interaction: "malformed_cost".into(),
            reason: MechanicIssueReason::InvalidNumber,
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::InvalidMechanicInteraction {
            mechanic: "broken_interactions".into(),
            interaction: "missing_cost_type".into(),
            reason: MechanicIssueReason::CostWithoutType,
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::MissingMechanicCostType {
            mechanic: "broken_interactions".into(),
            interaction: "missing_cost_type".into(),
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::MissingMechanicPowerReference {
            mechanic: "broken_interactions".into(),
            interaction: "dangling_cost".into(),
            power: "ghost_power".into(),
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::InvalidMechanicInteraction {
            mechanic: "broken_interactions".into(),
            interaction: "negative_cooldown".into(),
            reason: MechanicIssueReason::NegativeCooldown,
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::InvalidMechanicInteraction {
            mechanic: "broken_interactions".into(),
            interaction: "malformed_cooldown".into(),
            reason: MechanicIssueReason::InvalidCooldown,
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::InvalidMechanicInteraction {
            mechanic: "broken_interactions".into(),
            interaction: "non_equal_action".into(),
            reason: MechanicIssueReason::NonEqualOperator,
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::InvalidMechanicInteraction {
            mechanic: "broken_interactions".into(),
            interaction: "bad_trigger".into(),
            reason: MechanicIssueReason::InvalidShape,
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::InvalidMechanicInteraction {
            mechanic: "broken_interactions".into(),
            interaction: "bad_effect".into(),
            reason: MechanicIssueReason::InvalidShape,
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::InvalidMechanicInteraction {
            mechanic: "broken_interactions".into(),
            interaction: "duplicate_scalar_action".into(),
            reason: MechanicIssueReason::DuplicateField,
        }
    ));
    assert!(has_issue(GovernmentAssemblyIssue::DuplicateMechanicPower {
        mechanic: "duplicate_mechanic".into(),
        power: "dup".into(),
    }));
    assert!(has_issue(
        GovernmentAssemblyIssue::DuplicateMechanicInteraction {
            mechanic: "duplicate_mechanic".into(),
            interaction: "act".into(),
        }
    ));
    assert!(has_issue(
        GovernmentAssemblyIssue::DuplicateMechanicInteraction {
            mechanic: "duplicate_action_mechanic".into(),
            interaction: "act".into(),
        }
    ));
    assert!(has_issue(GovernmentAssemblyIssue::InvalidMechanic {
        mechanic: "scalar_mechanic".into(),
        reason: MechanicIssueReason::NotObject,
    }));
    assert!(has_issue(GovernmentAssemblyIssue::InvalidMechanic {
        mechanic: "bad_list_mechanic".into(),
        reason: MechanicIssueReason::InvalidList,
    }));
    assert!(invalid("scalar_mechanic", "yes"));
    assert!(invalid("interactions", "nope"));
    assert!(unknown("enable"));

    let power_first = |mechanic: &str, power: &str| {
        rules
            .power_support(mechanic, power)
            .first_block
            .expect("power should be unsupported")
    };
    let interaction_first = |mechanic: &str, interaction: &str| {
        rules
            .interaction_support(mechanic, interaction)
            .first_block
            .expect("interaction should be unsupported")
    };
    let interaction_report =
        |mechanic: &str, interaction: &str| rules.interaction_support(mechanic, interaction);
    assert_eq!(
        power_first("broken_mechanic", "bad_axis"),
        SupportGapCode::UnsupportedKey
    );
    assert_eq!(
        power_first("broken_mechanic", "dup_scalar"),
        SupportGapCode::UnsupportedKey
    );
    assert_eq!(
        power_first("broken_mechanic", "bad_number"),
        SupportGapCode::UnsupportedKey
    );
    assert_eq!(
        power_first("broken_mechanic", "conflict_growth"),
        SupportGapCode::ConflictingDevelopmentGrowth
    );
    assert_eq!(
        power_first("broken_mechanic", "cap_unpaired"),
        SupportGapCode::UnpairedDevelopmentScaleCap
    );
    assert_eq!(
        power_first("broken_mechanic", "inverted_power"),
        SupportGapCode::InvalidPowerRange
    );
    assert_eq!(
        power_first("broken_mechanic", "default_out"),
        SupportGapCode::DefaultOutOfRange
    );
    assert_eq!(
        power_first("broken_mechanic", "bad_range_scaled"),
        SupportGapCode::ZeroModifierRange
    );
    assert_eq!(
        power_first("broken_mechanic", "bad_range_range"),
        SupportGapCode::InvalidModifierRange
    );
    assert_eq!(
        power_first("broken_mechanic", "bad_shape_modifier"),
        SupportGapCode::UnsupportedKey
    );
    assert_eq!(
        power_first("broken_mechanic", "unknown_modifier_power"),
        SupportGapCode::UnsupportedKey
    );
    assert_eq!(
        power_first("broken_mechanic", "bad_generated_power"),
        SupportGapCode::UnsupportedKey
    );
    assert_eq!(
        interaction_first("broken_interactions", "negative_cost"),
        SupportGapCode::NegativeCost
    );
    assert_eq!(
        interaction_first("broken_interactions", "malformed_cost"),
        SupportGapCode::UnsupportedKey
    );
    assert_eq!(
        interaction_first("broken_interactions", "missing_cost_type"),
        SupportGapCode::CostWithoutType
    );
    assert_eq!(
        interaction_first("broken_interactions", "dangling_cost"),
        SupportGapCode::UnknownPower
    );
    assert_eq!(
        interaction_first("broken_interactions", "type_without_cost"),
        SupportGapCode::MissingCostAmount
    );
    assert_eq!(
        interaction_first("broken_interactions", "negative_cooldown"),
        SupportGapCode::UnsupportedKey
    );
    assert_eq!(
        interaction_first("broken_interactions", "malformed_cooldown"),
        SupportGapCode::UnsupportedKey
    );
    assert_eq!(
        interaction_first("broken_interactions", "non_equal_action"),
        SupportGapCode::UnsupportedKey
    );
    assert_eq!(
        interaction_first("broken_interactions", "bad_trigger"),
        SupportGapCode::UnsupportedTrigger
    );
    assert_eq!(
        interaction_first("broken_interactions", "bad_effect"),
        SupportGapCode::UnsupportedEffect
    );
    assert_eq!(
        interaction_first("broken_interactions", "empty_effect"),
        SupportGapCode::EmptyEffect
    );
    assert_eq!(
        interaction_first("broken_interactions", "duplicate_scalar_action"),
        SupportGapCode::UnsupportedKey
    );
    let missing_cooldown_gaps = interaction_report("broken_interactions", "negative_cooldown");
    assert!(missing_cooldown_gaps.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::MissingCooldownSemantics
            && gap.path.ends_with(".cooldown_years")
    }));
    assert!(
        missing_cooldown_gaps
            .unsupported_keys
            .contains(&"cooldown_years".to_owned())
    );
    let dangling_report = interaction_report("broken_interactions", "dangling_cost");
    assert!(
        dangling_report
            .gaps
            .iter()
            .any(|gap| gap.code == SupportGapCode::UnknownPower
                && gap.detail.as_deref() == Some("ghost_power"))
    );
    let non_equal_report = interaction_report("broken_interactions", "non_equal_action");
    assert!(
        non_equal_report
            .gaps
            .iter()
            .any(|gap| gap.code == SupportGapCode::CostWithoutType)
    );

    assert_eq!(
        rules.mechanic_support("duplicate_mechanic").first_block,
        Some(SupportGapCode::AmbiguousPower)
    );
    assert_eq!(
        power_first("duplicate_mechanic", "dup"),
        SupportGapCode::AmbiguousPower
    );
    let duplicate_interaction_report = interaction_report("duplicate_mechanic", "act");
    assert!(
        duplicate_interaction_report
            .gaps
            .iter()
            .any(|gap| gap.code == SupportGapCode::AmbiguousInteraction)
    );
    assert_eq!(
        interaction_first("duplicate_action_mechanic", "act"),
        SupportGapCode::AmbiguousInteraction
    );
    assert!(
        rules
            .mechanic_support("duplicate_action_mechanic")
            .supported
    );
    let unknown_key_report = rules.mechanic_support("unknown_key_mechanic");
    assert_eq!(
        unknown_key_report.first_block,
        Some(SupportGapCode::UnsupportedKey)
    );
    assert_eq!(unknown_key_report.unsupported_keys, ["enable"]);
    assert_eq!(
        rules
            .mechanic("unknown_key_mechanic")
            .unwrap()
            .unsupported_keys,
        ["enable"]
    );
    assert_eq!(
        rules.mechanic_support("no_gate_mechanic").first_block,
        Some(SupportGapCode::UnknownGate)
    );
    let scalar_report = rules.mechanic_support("scalar_mechanic");
    assert_eq!(scalar_report.first_block, Some(SupportGapCode::UnknownGate));
    assert!(
        !rules
            .mechanic("scalar_mechanic")
            .unwrap()
            .declared_available
    );
    assert_eq!(
        rules.mechanic("scalar_mechanic").unwrap().available,
        T::Always(true)
    );
    assert_eq!(
        rules.mechanic_support("bad_list_mechanic").first_block,
        Some(SupportGapCode::UnsupportedKey)
    );
    assert_eq!(
        rules
            .mechanic("bad_list_mechanic")
            .unwrap()
            .unsupported_keys,
        ["interactions"]
    );
}

#[test]
fn mechanic_interaction_support_follows_event_chains_and_cycles() {
    use augustus_core::{SupportCategory, SupportGapCode};
    let (catalog, _) = declaration_catalog(
        &[
            (
                "common/government_mechanics/01_events.txt",
                r#"
event_mechanic = {
    available = { always = yes }
    powers = { p = { max = 100 } }
    interactions = {
        ok_event = {
            cost_type = p
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { country_event = { id = chain.1 } }
        }
        ok_with_followup = {
            cost_type = p
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { country_event = { id = chain.root } }
        }
        missing_event = {
            cost_type = p
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { country_event = { id = chain.missing } }
        }
        kind_mismatch = {
            cost_type = p
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { province_event = { id = chain.1 } }
        }
        loop_event = {
            cost_type = p
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { country_event = { id = chain.loop_a } }
        }
        skipped_option = {
            cost_type = p
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { country_event = { id = chain.skip_option } }
        }
        unsupported_option = {
            cost_type = p
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { country_event = { id = chain.with_bad_option } }
        }
        unsupported_immediate = {
            cost_type = p
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { country_event = { id = chain.bad_immediate } }
        }
        unknown_trigger_action = {
            cost_type = p
            cost = 10
            cooldown_years = 0
            trigger = { some_unknown_trigger = yes }
            effect = { add_stability = 1 }
        }
        unknown_effect_action = {
            cost_type = p
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { some_unknown_effect = yes }
        }
        ai_only_gap = {
            cost_type = p
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
            ai_chance = {
                factor = 1
                modifier = { factor = 2 some_unknown_ai_trigger = yes }
            }
        }
    }
}
"#,
            ),
            (
                "events/chain.txt",
                r#"
namespace = chain
country_event = {
    id = chain.1
    is_triggered_only = yes
    immediate = { add_stability = 1 }
    option = { name = ok }
}
country_event = {
    id = chain.root
    is_triggered_only = yes
    immediate = { country_event = { id = chain.leaf } }
}
country_event = {
    id = chain.leaf
    is_triggered_only = yes
    immediate = { add_prestige = 1 }
}
country_event = {
    id = chain.loop_a
    is_triggered_only = yes
    immediate = { country_event = { id = chain.loop_b } }
}
country_event = {
    id = chain.loop_b
    is_triggered_only = yes
    immediate = { country_event = { id = chain.loop_a } }
}
country_event = {
    id = chain.skip_option
    is_triggered_only = yes
    option = {
        name = skip
        trigger = { always = no }
        effect = { some_unknown_effect = yes }
    }
}
country_event = {
    id = chain.with_bad_option
    is_triggered_only = yes
    option = {
        name = bad
        effect = { some_unknown_effect = yes }
    }
}
country_event = {
    id = chain.bad_immediate
    is_triggered_only = yes
    immediate = {
        add_government_power_scaled_to_seats = {
            mechanic_type = event_mechanic
            power_type = p
            value = 1
        }
    }
}
"#,
            ),
        ],
        &[],
    );
    let rules = &catalog.government_rules;
    let first = |interaction: &str| {
        catalog
            .interaction_support("event_mechanic", interaction)
            .first_block
            .expect("interaction should be unsupported")
    };
    let report = |interaction: &str| catalog.interaction_support("event_mechanic", interaction);
    assert!(
        catalog
            .interaction_support("event_mechanic", "ok_event")
            .supported
    );
    assert!(catalog.mechanic_support("event_mechanic").supported);
    assert!(
        catalog
            .interaction_support("event_mechanic", "ok_with_followup")
            .supported
    );
    assert!(
        catalog
            .interaction_support("event_mechanic", "skipped_option")
            .supported
    );
    let without_events = rules
        .interaction_support("event_mechanic", "ok_event")
        .first_block;
    assert_eq!(without_events, Some(SupportGapCode::UnverifiedEvent));
    assert_eq!(first("missing_event"), SupportGapCode::UnsupportedEvent);
    let missing = report("missing_event");
    assert!(
        missing
            .gaps
            .iter()
            .any(|gap| gap.detail.as_deref() == Some("missing:chain.missing"))
    );
    assert_eq!(first("kind_mismatch"), SupportGapCode::UnsupportedEvent);
    let mismatch = report("kind_mismatch");
    assert!(
        mismatch
            .gaps
            .iter()
            .any(|gap| gap.detail.as_deref() == Some("kind_mismatch:chain.1"))
    );
    assert_eq!(first("loop_event"), SupportGapCode::CyclicEvent);
    let looped = report("loop_event");
    assert!(
        looped
            .gaps
            .iter()
            .any(|gap| gap.code == SupportGapCode::CyclicEvent
                && gap.detail.as_deref() == Some("chain.loop_a"))
    );
    assert_eq!(
        first("unsupported_option"),
        SupportGapCode::UnsupportedEffect
    );
    let option = report("unsupported_option");
    assert!(option.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnsupportedEffect
            && gap.detail.as_deref() == Some("some_unknown_effect")
            && gap.path.contains("event[chain.with_bad_option]")
            && gap.path.contains("options[0].effect[0]")
    }));
    assert_eq!(
        first("unsupported_immediate"),
        SupportGapCode::UnsupportedEffect
    );
    let immediate = report("unsupported_immediate");
    assert!(immediate.gaps.iter().any(|gap| {
        gap.detail.as_deref() == Some("add_government_power_scaled_to_seats")
            && gap.path.contains("event[chain.bad_immediate]")
            && gap.path.contains("immediate[0]")
    }));
    assert!(
        immediate
            .unsupported_keys
            .contains(&"add_government_power_scaled_to_seats".to_owned())
    );
    assert_eq!(
        first("unknown_trigger_action"),
        SupportGapCode::UnsupportedTrigger
    );
    let trigger = report("unknown_trigger_action");
    assert!(trigger.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnsupportedTrigger
            && gap.category == SupportCategory::Trigger
            && gap.path.ends_with(".trigger")
    }));
    assert_eq!(
        first("unknown_effect_action"),
        SupportGapCode::UnsupportedEffect
    );
    let effect = report("unknown_effect_action");
    assert!(effect.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnsupportedEffect
            && gap.category == SupportCategory::Effect
            && gap.detail.as_deref() == Some("some_unknown_effect")
    }));
    let ai = report("ai_only_gap");
    assert!(ai.supported);
    assert_eq!(ai.first_block, None);
    assert!(ai.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnsupportedTrigger
            && gap.category == SupportCategory::Ai
            && !gap.category.is_blocking()
    }));
}

#[test]
fn mechanic_assembly_report_tracks_ability_references_across_reforms_and_dlcs() {
    use augustus_core::{ConditionalGate, GovernmentAssemblyIssue, SupportGapCode};
    let (catalog, _) = declaration_catalog(
        &[
            (
                "common/governments/01_orders.txt",
                r#"
monarchy = {
    reform_levels = {
        crown = { reforms = { base_reform legacy_reform legacy_only cond_reform } }
    }
    basic_reform = base_reform
}
"#,
            ),
            (
                "common/government_mechanics/01_mechanics.txt",
                r#"
mech_a = { available = { always = yes } }
mech_b = { available = { always = yes } }
weak_mech = { available = { has_government_mechanic = missing_mech } }
"#,
            ),
            (
                "common/government_reforms/01_reforms.txt",
                r#"
base_reform = { basic_reform = yes monarchy = yes }
legacy_reform = {
    legacy_government = yes
    government_abilities = { mech_a }
}
legacy_only = { legacy_government = yes }
cond_reform = {
    government_abilities = { mech_b mech_a }
    conditional = {
        allow = { has_dlc = "Winter" }
        government_abilities = { mech_a missing_mech }
    }
    conditional = {
        allow = { has_dlc = "Summer" }
        government_abilities = { missing_mech }
    }
}
"#,
            ),
        ],
        &[],
    );
    let rules = &catalog.government_rules;
    let report = &catalog.government_report;
    assert_eq!(rules.mechanics.len(), 3);
    assert_eq!(report.mechanic_declarations, 3);
    assert_eq!(report.mechanic_sources["mech_a"].ordinal, 1);
    assert_eq!(report.mechanic_sources["mech_b"].ordinal, 2);
    assert!(
        report.mechanic_sources["mech_a"]
            .path
            .ends_with("01_mechanics.txt")
    );
    assert_eq!(report.mechanic_references.len(), 6);
    assert_eq!(report.mechanic_reference_counts.len(), 3);
    assert_eq!(report.mechanic_reference_counts["mech_a"], 3);
    assert_eq!(report.mechanic_reference_counts["mech_b"], 1);
    assert_eq!(report.mechanic_reference_counts["missing_mech"], 2);
    assert_eq!(report.mechanic_reference_counts.values().sum::<usize>(), 6);
    let missing: Vec<_> = report
        .mechanic_references
        .iter()
        .filter(|reference| !reference.defined)
        .collect();
    assert_eq!(missing.len(), 2);
    assert!(missing.iter().all(|reference| {
        reference.mechanic_id == "missing_mech"
            && reference.reform_id == "cond_reform"
            && reference.source.ordinal == 4
            && reference.source.path.ends_with("01_reforms.txt")
    }));
    assert!(
        missing
            .iter()
            .any(|reference| reference.conditional == Some(0))
    );
    assert!(
        missing
            .iter()
            .any(|reference| reference.conditional == Some(1))
    );
    assert!(
        report
            .issues
            .contains(&GovernmentAssemblyIssue::MissingMechanicReference {
                reform_id: "cond_reform".into(),
                conditional: Some(0),
                mechanic: "missing_mech".into(),
            })
    );
    assert!(
        report
            .issues
            .contains(&GovernmentAssemblyIssue::MissingMechanicReference {
                reform_id: "cond_reform".into(),
                conditional: Some(1),
                mechanic: "missing_mech".into(),
            })
    );
    assert_eq!(report.issues.len(), 2);
    let cond_reform = rules.reform("cond_reform").unwrap();
    assert_eq!(cond_reform.government_abilities, ["mech_b", "mech_a"]);
    assert_eq!(
        cond_reform.conditionals[0].gate,
        ConditionalGate::Dlc(false)
    );
    assert_eq!(
        cond_reform.conditionals[0].government_abilities,
        ["mech_a", "missing_mech"]
    );
    assert_eq!(
        rules.reform("legacy_reform").unwrap().government_abilities,
        ["mech_a"]
    );
    assert!(
        rules
            .reform("legacy_reform")
            .unwrap()
            .is_legacy_government()
    );
    let weak = catalog.mechanic_support("weak_mech");
    assert_eq!(weak.first_block, Some(SupportGapCode::UnknownMechanic));
    assert!(weak.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnknownMechanic
            && gap.detail.as_deref() == Some("missing_mech")
            && gap.path.starts_with("available")
    }));
}

#[test]
fn generated_power_modifier_keys_split_into_declaration_values() {
    use augustus_core::{ModifierValue, Money, PowerModifierValue, PowerModifierValueKind};
    let (catalog, diagnostics) = declaration_catalog(
        &[
            (
                "common/government_mechanics/01_powers.txt",
                r#"
split_mech = {
    available = { always = yes }
    powers = {
        alpha_power = { max = 100 base_monthly_growth = 0.25 }
        beta_power = { max = 100 }
    }
}
dup_one = {
    available = { always = yes }
    powers = { same_power = { max = 100 } }
}
dup_two = {
    available = { always = yes }
    powers = { same_power = { max = 100 } }
}
"#,
            ),
            (
                "common/event_modifiers/01_split.txt",
                r#"
split_modifier = {
    monthly_splendor = 2
    max_absolutism = 1
    monthly_reform_progress = 1.5
    monthly_alpha_power = 0.5
    alpha_power_gain_modifier = 0.25
    monthly_beta_power = -0.3
    monthly_same_power = 0.1
    monthly_unrelated_custom = 2
}
"#,
            ),
            (
                "common/event_modifiers/02_bad.txt",
                r#"
bad_generated_value = { monthly_alpha_power = nope }
bad_known_value = { monthly_splendor = nope }
"#,
            ),
            (
                "common/governments/01_orders.txt",
                r#"
monarchy = {
    reform_levels = { tier = { reforms = { split_reform } } }
    basic_reform = defaults_reform
}
"#,
            ),
            (
                "common/government_reforms/01_reforms.txt",
                r#"
defaults_reform = { allow_normal_conversion = yes }
split_reform = {
    modifiers = {
        monthly_alpha_power = 0.3
        core_creation = -0.1
    }
    conditional = {
        allow = { always = yes }
        modifiers = { monthly_beta_power = 0.05 }
    }
}
bad_value_reform = { modifiers = { max_absolutism = bad } }
"#,
            ),
            (
                "common/government_ranks/00_ranks.txt",
                "2 = { diplomats = 1 monthly_alpha_power = 0.1 }",
            ),
        ],
        &[],
    );
    let split = &catalog.modifiers["split_modifier"];
    assert_eq!(
        split.values.get(&ModifierKey::MonthlySplendor),
        Some(&ModifierValue::Flat(Money::from(2)))
    );
    assert_eq!(
        split.values.get(&ModifierKey::MaxAbsolutism),
        Some(&ModifierValue::Flat(Money::from(1)))
    );
    assert_eq!(
        split.values.get(&ModifierKey::MonthlyReformProgress),
        Some(&ModifierValue::Flat(Money::new(15, 1)))
    );
    assert_eq!(split.values.len(), 3);
    assert_eq!(
        split.power_values,
        [
            PowerModifierValue {
                power_id: "alpha_power".into(),
                kind: PowerModifierValueKind::Monthly,
                amount: 500_000,
            },
            PowerModifierValue {
                power_id: "alpha_power".into(),
                kind: PowerModifierValueKind::Gain,
                amount: 250_000,
            },
            PowerModifierValue {
                power_id: "beta_power".into(),
                kind: PowerModifierValueKind::Monthly,
                amount: -300_000,
            },
        ]
    );
    assert!(
        catalog.modifiers["bad_generated_value"]
            .power_values
            .is_empty()
    );
    assert!(catalog.modifiers["bad_generated_value"].values.is_empty());
    assert!(catalog.modifiers["bad_known_value"].values.is_empty());
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::InvalidValue { key, value, path, .. }
            if key == "monthly_splendor" && value == "nope" && path.ends_with("02_bad.txt")
    )));
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::UnknownStatement { key, .. } if key == "monthly_same_power"
    )));
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::UnknownStatement { key, .. } if key == "monthly_unrelated_custom"
    )));
    assert!(!diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::UnknownStatement { key, .. } if key == "monthly_alpha_power"
    )));
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::InvalidValue { key, value, path, .. }
            if key == "monthly_alpha_power"
                && value == "nope"
                && path.ends_with("02_bad.txt")
    )));

    let rules = &catalog.government_rules;
    let split_reform = rules.reform("split_reform").unwrap();
    assert_eq!(
        split_reform.modifiers,
        [(ModifierKey::CoreCreationCost, ModifierValue::Permille(-100))]
    );
    assert_eq!(
        split_reform.power_values,
        [PowerModifierValue {
            power_id: "alpha_power".into(),
            kind: PowerModifierValueKind::Monthly,
            amount: 300_000,
        }]
    );
    assert_eq!(
        split_reform.conditionals[0].power_values,
        [PowerModifierValue {
            power_id: "beta_power".into(),
            kind: PowerModifierValueKind::Monthly,
            amount: 50_000,
        }]
    );
    let bad_value_reform = rules.reform("bad_value_reform").unwrap();
    assert!(bad_value_reform.modifiers.is_empty());
    assert_eq!(bad_value_reform.unsupported_modifiers, ["max_absolutism"]);
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::InvalidValue { key, value, .. }
            if key == "max_absolutism" && value == "bad"
    )));
    let rank = rules.rank(2).unwrap();
    assert_eq!(
        rank.modifiers,
        [(ModifierKey::Diplomats, ModifierValue::Flat(Money::from(1)))]
    );
    assert_eq!(
        rank.power_values,
        [PowerModifierValue {
            power_id: "alpha_power".into(),
            kind: PowerModifierValueKind::Monthly,
            amount: 100_000,
        }]
    );
    assert!(rank.unsupported_modifiers.is_empty());
}

#[test]
fn mechanic_semantics_fingerprint_ignores_display_fields_and_tracks_rules() {
    use augustus_core::{
        lockstep::content_fingerprint,
        script::{Factor, ScriptCatalog, TriggerExpr, WeightSpec},
    };
    let files = [
        (
            "common/government_mechanics/01_fp.txt",
            r#"
fp_mech = {
    alert_icon_gfx = GFX_fp
    alert_icon_index = 3
    available = { has_dlc = "Summer" }
    powers = {
        fp_power = {
            min = 0
            max = 100
            default = 0
            base_monthly_growth = 0.25
            monarch_power = adm
            reset_on_new_ruler = no
            increases_with_global = yes
            is_good = yes
            show_before_interactions = yes
            gui = fp_power_gui
            scaled_modifier = {
                trigger = { always = yes }
                modifier = {
                    core_creation = -0.25
                    monthly_fp_power = 0.5
                }
                start_value = 10
                end_value = 90
                extend_beyond_value = no
            }
            on_max_reached = { set_country_flag = fp_maxed }
        }
    }
    interactions = {
        fp_action = {
            cost_type = fp_power
            cost = 50
            cooldown_years = 5
            cooldown_token = fp_token
            cooldown_desc = FP_DESC
            trigger = { always = yes }
            effect = { add_stability = 1 }
            ai_chance = { factor = 3 }
            gui = fp_action_gui
            icon = GFX_fp_action
            center = no
        }
    }
}
"#,
        ),
        (
            "common/government_reforms/01_fp.txt",
            r#"
defaults_reform = { allow_normal_conversion = yes }
fp_reform = { modifiers = { monthly_fp_power = 0.3 } }
"#,
        ),
    ];
    let (base_catalog, _) = declaration_catalog(&files, &[]);
    let base_world = opening(&[], "1444.11.11")
        .into_world()
        .with_script_catalog(base_catalog.clone());
    let content = content_fingerprint(&base_world).unwrap();

    let mut display = base_catalog.clone();
    {
        let mechanic = display
            .government_rules
            .mechanics
            .get_mut("fp_mech")
            .unwrap();
        mechanic.alert_icon_gfx = Some("GFX_changed".into());
        mechanic.alert_icon_index = Some(99);
        let power = &mut mechanic.powers[0];
        power.gui = Some("changed_power_gui".into());
        power.show_before_interactions = Some(false);
        let interaction = &mut mechanic.interactions[0];
        interaction.gui = Some("changed_action_gui".into());
        interaction.icon = Some("GFX_changed_action".into());
        interaction.center = Some(true);
        interaction.cooldown_desc = Some("CHANGED_DESC".into());
        interaction.ai_chance = Some(WeightSpec {
            base_milli: 99_000,
            modifiers: vec![Factor {
                trigger: TriggerExpr::Unsupported,
                factor_milli: 500,
            }],
        });
        interaction.ai_empty = true;
    }
    let display_world = base_world.clone().with_script_catalog(display);
    assert_eq!(content, content_fingerprint(&display_world).unwrap());

    let mutate = |change: &dyn Fn(&mut ScriptCatalog)| {
        let mut catalog = base_catalog.clone();
        change(&mut catalog);
        let world = base_world.clone().with_script_catalog(catalog);
        let changed = content_fingerprint(&world).unwrap();
        content.diff_domains(&changed)
    };
    assert_eq!(
        mutate(&|catalog| {
            catalog
                .government_rules
                .mechanics
                .get_mut("fp_mech")
                .unwrap()
                .powers[0]
                .max += 1_000;
        }),
        ["government_rules"]
    );
    assert_eq!(
        mutate(&|catalog| {
            catalog
                .government_rules
                .mechanics
                .get_mut("fp_mech")
                .unwrap()
                .powers[0]
                .default = None;
        }),
        ["government_rules"]
    );
    assert_eq!(
        mutate(&|catalog| {
            catalog
                .government_rules
                .mechanics
                .get_mut("fp_mech")
                .unwrap()
                .available = TriggerExpr::Always(false);
        }),
        ["government_rules"]
    );
    assert_eq!(
        mutate(&|catalog| {
            catalog
                .government_rules
                .mechanics
                .get_mut("fp_mech")
                .unwrap()
                .interactions[0]
                .cooldown_years = Some(6);
        }),
        ["government_rules"]
    );
    assert_eq!(
        mutate(&|catalog| {
            let interaction = &mut catalog
                .government_rules
                .mechanics
                .get_mut("fp_mech")
                .unwrap()
                .interactions[0];
            interaction.effect = vec![EffectStmt::AddStability(2)];
        }),
        ["government_rules"]
    );
    assert_eq!(
        mutate(&|catalog| {
            catalog
                .government_rules
                .mechanics
                .get_mut("fp_mech")
                .unwrap()
                .powers[0]
                .modifiers[0]
                .power_values[0]
                .amount = 400_000;
        }),
        ["government_rules"]
    );
    assert_eq!(
        mutate(&|catalog| {
            catalog
                .government_rules
                .reforms
                .get_mut("fp_reform")
                .unwrap()
                .power_values[0]
                .amount = 400_000;
        }),
        ["government_rules"]
    );
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_eu4_government_mechanics_assembly_counts() {
    use augustus_core::{
        PowerModifierKind, PowerModifierValue, PowerModifierValueKind, SupportGapCode,
    };
    use std::collections::{BTreeMap, BTreeSet};
    let root = std::env::var_os("EU4_GAME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"D:\Home\EU4\eu4-runtime"));
    assert!(
        root.join("common/government_mechanics").is_dir(),
        "missing EU4 runtime at {}",
        root.display()
    );
    let (catalog, diagnostics) = crate::compile_script_catalog(&ContentStack::single_base(&root));
    let rules = &catalog.government_rules;
    let report = &catalog.government_report;

    let power_count: usize = rules.mechanics.values().map(|m| m.powers.len()).sum();
    let interaction_count: usize = rules.mechanics.values().map(|m| m.interactions.len()).sum();
    let unique_powers: BTreeSet<&str> = rules
        .mechanics
        .values()
        .flat_map(|m| m.powers.iter().map(|p| p.id.as_str()))
        .collect();
    let unique_interactions: BTreeSet<&str> = rules
        .mechanics
        .values()
        .flat_map(|m| m.interactions.iter().map(|i| i.id.as_str()))
        .collect();
    assert_eq!(rules.mechanics.len(), 30);
    assert_eq!(report.mechanic_declarations, 30);
    assert!(report.duplicate_mechanic_declarations.is_empty());
    assert_eq!(power_count, 37);
    assert_eq!(unique_powers.len(), 37);
    assert_eq!(interaction_count, 67);
    assert_eq!(unique_interactions.len(), 64);
    let boost_count: usize = rules
        .mechanics
        .values()
        .flat_map(|m| &m.interactions)
        .filter(|interaction| interaction.id == "boost_militarization")
        .count();
    assert_eq!(boost_count, 4);

    let mut both = 0usize;
    let mut only_interactions = 0usize;
    let mut only_powers = 0usize;
    let mut alert_gfx = 0usize;
    let mut alert_index = 0usize;
    let mut min_count = 0usize;
    let mut default_count = 0usize;
    let mut base_monthly_growth = 0usize;
    let mut monarch_power = 0usize;
    let mut reset_on_new_ruler = 0usize;
    let mut reset_yes = 0usize;
    let mut development_scaled = 0usize;
    let mut development_capped = 0usize;
    let mut development_cap = 0usize;
    let mut increases_with_global_no = 0usize;
    let mut is_good_yes = 0usize;
    let mut is_good_no = 0usize;
    let mut show_before = 0usize;
    let mut power_gui = 0usize;
    let mut modifier_count = 0usize;
    let mut scaled_count = 0usize;
    let mut reverse_count = 0usize;
    let mut range_count = 0usize;
    let mut mechanic_power_values = 0usize;
    let mut on_max = 0usize;
    let mut on_min = 0usize;
    let mut cost_type = 0usize;
    let mut cost = 0usize;
    let mut cooldown_years = 0usize;
    let mut cooldown_zero = 0usize;
    let mut cooldown_positive = 0usize;
    let mut cooldown_missing = 0usize;
    let mut cooldown_token = 0usize;
    let mut cooldown_desc = 0usize;
    let mut interaction_gui = 0usize;
    let mut interaction_icon = 0usize;
    let mut interaction_center = 0usize;
    let mut ai_chance = 0usize;
    let mut ai_empty = 0usize;
    let mut ai_missing = 0usize;
    let mut effect_empty = 0usize;
    let mut missing_cooldown_gap = 0usize;
    let mut missing_cost_amount_gap = 0usize;
    let mut cost_without_type_gap = 0usize;
    let mut unsupported_trigger_gap = 0usize;
    let mut unsupported_effect_gap = 0usize;
    let mut unsupported_key_gap = 0usize;
    let mut supported_interactions = 0usize;
    let mut gap_codes: BTreeMap<String, usize> = BTreeMap::new();

    for mechanic in rules.mechanics.values() {
        let has_powers = !mechanic.powers.is_empty();
        let has_interactions = !mechanic.interactions.is_empty();
        match (has_powers, has_interactions) {
            (true, true) => both += 1,
            (false, true) => only_interactions += 1,
            (true, false) => only_powers += 1,
            _ => {}
        }
        alert_gfx += usize::from(mechanic.alert_icon_gfx.is_some());
        alert_index += usize::from(mechanic.alert_icon_index.is_some());
        for power in &mechanic.powers {
            min_count += usize::from(power.min.is_some());
            default_count += usize::from(power.default.is_some());
            base_monthly_growth += usize::from(power.base_monthly_growth.is_some());
            monarch_power += usize::from(power.monarch_power.is_some());
            reset_on_new_ruler += usize::from(power.reset_on_new_ruler.is_some());
            reset_yes += usize::from(power.reset_on_new_ruler == Some(true));
            development_scaled += usize::from(power.development_scaled_monthly_growth.is_some());
            development_capped +=
                usize::from(power.development_scaled_capped_monthly_growth.is_some());
            development_cap += usize::from(power.development_scale_cap.is_some());
            increases_with_global_no += usize::from(power.increases_with_global == Some(false));
            is_good_yes += usize::from(power.is_good == Some(true));
            is_good_no += usize::from(power.is_good == Some(false));
            show_before += usize::from(power.show_before_interactions.is_some());
            power_gui += usize::from(power.gui.is_some());
            on_max += usize::from(!power.on_max_reached.is_empty());
            on_min += usize::from(!power.on_min_reached.is_empty());
            for modifier in &power.modifiers {
                modifier_count += 1;
                match modifier.kind {
                    PowerModifierKind::Scaled => scaled_count += 1,
                    PowerModifierKind::ReverseScaled => reverse_count += 1,
                    PowerModifierKind::Range => range_count += 1,
                }
                mechanic_power_values += modifier.power_values.len();
            }
            let report = catalog.power_support(&mechanic.id, &power.id);
            assert_eq!(report.supported, report.first_block.is_none());
            for gap in &report.gaps {
                *gap_codes.entry(format!("{:?}", gap.code)).or_insert(0) += 1;
            }
        }
        let mechanic_report = catalog.mechanic_support(&mechanic.id);
        assert_eq!(
            mechanic_report.supported,
            mechanic_report.first_block.is_none()
        );
        for gap in &mechanic_report.gaps {
            *gap_codes.entry(format!("{:?}", gap.code)).or_insert(0) += 1;
        }
        for interaction in &mechanic.interactions {
            cost_type += usize::from(interaction.cost_type.is_some());
            cost += usize::from(interaction.cost.is_some());
            cooldown_years += usize::from(interaction.cooldown_years.is_some());
            match interaction.cooldown_years {
                Some(0) => cooldown_zero += 1,
                Some(_) => cooldown_positive += 1,
                None => cooldown_missing += 1,
            }
            cooldown_token += usize::from(interaction.cooldown_token.is_some());
            cooldown_desc += usize::from(interaction.cooldown_desc.is_some());
            interaction_gui += usize::from(interaction.gui.is_some());
            interaction_icon += usize::from(interaction.icon.is_some());
            interaction_center += usize::from(interaction.center.is_some());
            ai_chance += usize::from(interaction.ai_chance.is_some());
            ai_empty += usize::from(interaction.ai_empty);
            ai_missing += usize::from(interaction.ai_chance.is_none() && !interaction.ai_empty);
            effect_empty += usize::from(interaction.effect.is_empty());
            let report = catalog.interaction_support(&mechanic.id, &interaction.id);
            assert_eq!(report.supported, report.first_block.is_none());
            supported_interactions += usize::from(report.supported);
            for gap in &report.gaps {
                *gap_codes.entry(format!("{:?}", gap.code)).or_insert(0) += 1;
                match gap.code {
                    SupportGapCode::MissingCooldownSemantics => missing_cooldown_gap += 1,
                    SupportGapCode::MissingCostAmount => missing_cost_amount_gap += 1,
                    SupportGapCode::CostWithoutType => cost_without_type_gap += 1,
                    SupportGapCode::UnsupportedTrigger => unsupported_trigger_gap += 1,
                    SupportGapCode::UnsupportedEffect => unsupported_effect_gap += 1,
                    SupportGapCode::UnsupportedKey => unsupported_key_gap += 1,
                    _ => {}
                }
            }
        }
    }
    assert_eq!((both, only_interactions, only_powers), (19, 6, 5));
    assert_eq!(both + only_powers, 24);
    assert_eq!(both + only_interactions, 25);
    assert_eq!((alert_gfx, alert_index), (26, 26));
    assert_eq!(
        (
            min_count,
            default_count,
            base_monthly_growth,
            monarch_power,
            reset_on_new_ruler,
            reset_yes,
        ),
        (8, 0, 36, 19, 15, 3)
    );
    assert_eq!(
        (
            development_scaled,
            development_capped,
            development_cap,
            increases_with_global_no,
            is_good_yes,
            is_good_no,
            show_before,
            power_gui,
        ),
        (9, 1, 1, 1, 6, 2, 9, 12)
    );
    assert_eq!(
        (modifier_count, scaled_count, reverse_count, range_count),
        (58, 39, 6, 13)
    );
    assert_eq!(mechanic_power_values, 26);
    assert_eq!((on_max, on_min), (3, 1));
    assert_eq!(
        (
            cost_type,
            cost,
            cooldown_years,
            cooldown_zero,
            cooldown_positive,
            cooldown_missing,
        ),
        (39, 35, 57, 18, 39, 10)
    );
    assert_eq!(
        (
            cooldown_token,
            cooldown_desc,
            interaction_gui,
            interaction_icon,
            interaction_center,
        ),
        (6, 6, 19, 63, 4)
    );
    assert_eq!((ai_chance, ai_empty, ai_missing), (59, 3, 5));
    assert_eq!(ai_chance + ai_empty + ai_missing, interaction_count);
    assert_eq!(effect_empty, 0);
    assert_eq!(
        (
            missing_cooldown_gap,
            missing_cost_amount_gap,
            cost_without_type_gap,
        ),
        (10, 3, 0)
    );
    assert!(unsupported_trigger_gap > 0);
    assert!(unsupported_effect_gap > 0);
    assert!(unsupported_key_gap > 0);
    assert!(supported_interactions > 0);

    let direct_refs = report
        .mechanic_references
        .iter()
        .filter(|reference| reference.conditional.is_none())
        .count();
    let conditional_refs = report.mechanic_references.len() - direct_refs;
    let direct_blocks: BTreeSet<&str> = report
        .mechanic_references
        .iter()
        .filter(|reference| reference.conditional.is_none())
        .map(|reference| reference.reform_id.as_str())
        .collect();
    let conditional_blocks: BTreeSet<(&str, usize)> = report
        .mechanic_references
        .iter()
        .filter_map(|reference| {
            reference
                .conditional
                .map(|index| (reference.reform_id.as_str(), index))
        })
        .collect();
    assert_eq!(report.mechanic_references.len(), 77);
    assert_eq!(direct_refs, 10);
    assert_eq!(conditional_refs, 67);
    assert_eq!(direct_blocks.len(), 10);
    assert_eq!(conditional_blocks.len(), 65);
    assert_eq!(direct_blocks.len() + conditional_blocks.len(), 75);
    assert_eq!(report.mechanic_reference_counts.len(), 30);
    assert_eq!(report.mechanic_reference_counts.values().sum::<usize>(), 77);
    assert!(report.mechanic_references.iter().all(|reference| {
        reference.defined
            && reference.source.ordinal > 0
            && !reference.source.path.as_os_str().is_empty()
    }));
    assert_eq!(report.mechanic_reference_counts["russian_mechanic"], 13);
    assert_eq!(
        report.mechanic_reference_counts["militarization_mechanic"],
        9
    );
    assert_eq!(report.mechanic_reference_counts["iqta_mechanic"], 8);
    assert_eq!(
        report.mechanic_reference_counts["tribal_federation_mechanic"],
        5
    );
    assert_eq!(
        report.mechanic_reference_counts["feudal_theocracy_mechanic"],
        5
    );
    assert_eq!(
        report.mechanic_reference_counts["blood_gathering_mechanic"],
        4
    );
    assert_eq!(report.mechanic_reference_counts["council_of_ten"], 1);
    assert!(report.issues.is_empty(), "{:?}", report.issues);

    let modifier_power_values: usize = catalog
        .modifiers
        .values()
        .map(|modifier| modifier.power_values.len())
        .sum();
    let modifiers_with_power_values = catalog
        .modifiers
        .values()
        .filter(|modifier| !modifier.power_values.is_empty())
        .count();
    // The over-capacity static modifier contributes six monthly powers,
    // including the base Prussian one and the three Domination tiers.
    let penalty = &catalog.modifiers["over_governing_capacity_modifier"].power_values;
    assert_eq!(penalty.len(), 6);
    assert!(
        penalty
            .iter()
            .any(|v| v.power_id == "militarized_society" && v.amount == -1_000_000)
    );
    check_static_power_sources(&ContentStack::single_base(&root), &catalog);
    // 十个实时基数共十一个生成键，含由省份汇总的文化扣减。
    let added = catalog
        .country_power_bases
        .keys()
        .map(|id| catalog.modifiers[id].power_values.len())
        .filter(|n| *n > 0)
        .collect::<Vec<_>>();
    assert_eq!((added.len(), added.iter().sum::<usize>()), (10, 11));
    assert_eq!(modifiers_with_power_values, 65);
    assert_eq!(modifier_power_values, 120);
    assert_eq!(
        catalog.modifiers["knowledge_sharing"].power_values,
        [PowerModifierValue {
            power_id: "russian_modernization".into(),
            kind: PowerModifierValueKind::Monthly,
            amount: 60_000,
        }]
    );
    for (id, power, amount) in [
        ("army_tradition", "militarized_society", 100_000),
        ("navy_tradition", "arabic_trade_influence_power", 200_000),
    ] {
        assert_eq!(
            catalog.modifiers[id].power_values,
            [PowerModifierValue {
                power_id: power.into(),
                kind: PowerModifierValueKind::Monthly,
                amount
            }]
        );
    }
    for n in 1..=3 {
        let report = catalog.power_support(
            &format!("prussian_militarization_mechanic_{n}"),
            &format!("prussian_militarized_society_{n}"),
        );
        assert!(
            report.supported
                && report.gaps.iter().any(
                    |g| g.code == SupportGapCode::UnverifiedSource && !g.category.is_blocking()
                ),
            "{report:?}"
        );
    }
    assert_eq!(
        catalog
            .power_support("the_three_royal_fires_mechanic", "asha_vahishta")
            .first_block,
        Some(SupportGapCode::UnverifiedSource)
    );
    assert!(
        catalog
            .power_support("persian_influence_mechanic", "persian_influence")
            .gaps
            .iter()
            .any(|gap| gap.code == SupportGapCode::UnverifiedSource && !gap.category.is_blocking())
    );
    assert_eq!(
        catalog.modifiers["non_accepted_culture"].power_values,
        [PowerModifierValue {
            power_id: "persian_influence".into(),
            kind: PowerModifierValueKind::Monthly,
            amount: -10_000,
        }]
    );

    let mechanics_diagnostics: Vec<_> = diagnostics
        .iter()
        .filter(|diagnostic| match diagnostic {
            ScriptDiagnostic::File { path, .. }
            | ScriptDiagnostic::UnknownStatement { path, .. }
            | ScriptDiagnostic::InvalidValue { path, .. }
            | ScriptDiagnostic::UnsupportedParameterizedMacro { path, .. }
            | ScriptDiagnostic::MacroCycleOrDepthExceeded { path, .. }
            | ScriptDiagnostic::DepthExceeded { path, .. } => {
                path.to_string_lossy().contains("government_mechanics")
            }
        })
        .collect();
    assert!(
        !mechanics_diagnostics
            .iter()
            .any(|diagnostic| matches!(diagnostic, ScriptDiagnostic::File { .. }))
    );
    let unsupported_diagnostic = |key: &str| {
        mechanics_diagnostics.iter().any(|diagnostic| {
            matches!(
                diagnostic,
                ScriptDiagnostic::UnknownStatement { key: found, .. } if found == key
            )
        })
    };
    assert!(!unsupported_diagnostic("has_government_power"));
    assert!(!unsupported_diagnostic("add_government_power"));
    let mechanics_invalid = mechanics_diagnostics
        .iter()
        .filter(|diagnostic| matches!(diagnostic, ScriptDiagnostic::InvalidValue { .. }))
        .count();
    assert_eq!(mechanics_invalid, 0);
    assert!(catalog.mechanic_support("russian_mechanic").supported);
    assert!(catalog.mechanic_support("mamluk_mechanic").supported);
    assert!(catalog.mechanic_support("cossacks_mechanic").supported);
    assert!(
        catalog
            .mechanic_support("land_of_the_christian_sun_mechanic")
            .supported
    );
    assert!(
        catalog
            .power_support("mamluk_mechanic", "mamluk_adm_power")
            .supported
    );
    let ottoman = catalog.power_support("ottoman_decadence_mechanic", "ottoman_decadence");
    assert!(ottoman.supported, "{ottoman:?}");
    assert!(ottoman.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnverifiedSource
            && !gap.category.is_blocking()
            && gap.detail.as_deref() == Some("monthly_ottoman_decadence")
    }));
    assert_eq!(
        catalog.modifiers["over_extension"].power_values,
        [PowerModifierValue {
            power_id: "ottoman_decadence".into(),
            kind: PowerModifierValueKind::Gain,
            amount: 250_000,
        }]
    );
    assert!(
        catalog
            .power_support("tribal_federation_mechanic", "tribal_allegiance")
            .supported
    );
    assert!(
        catalog
            .interaction_support("mamluk_mechanic", "promote_culture_in_government")
            .supported
    );
    let councils =
        catalog.interaction_support("system_of_councils_mechanic", "royal_council_interaction");
    // 资源来源齐备，交互仍缺冷却语义。
    assert!(
        catalog
            .power_support("system_of_councils_mechanic", "council_consensus")
            .supported
    );
    assert_eq!(
        councils.first_block,
        Some(SupportGapCode::MissingCooldownSemantics)
    );
    assert!(
        !councils
            .gaps
            .iter()
            .any(|gap| gap.code == SupportGapCode::UnverifiedSource)
    );
    assert!(
        councils
            .gaps
            .iter()
            .any(|gap| gap.code == SupportGapCode::MissingCooldownSemantics)
    );
    let cossacks_raid =
        catalog.interaction_support("cossacks_mechanic", "cossacks_ability_raiding_parties");
    assert!(cossacks_raid.supported);
    let raid = &catalog.modifiers["raiding_parties_modifier"].values;
    assert_eq!(
        raid[&ModifierKey::HostileAttrition],
        ModifierValue::Flat(augustus_core::Money::ONE)
    );
    assert_eq!(
        raid[&ModifierKey::MovementSpeed],
        ModifierValue::Permille(100)
    );
    assert!(
        cossacks_raid.gaps.iter().any(
            |gap| gap.code == SupportGapCode::UnsupportedTrigger && !gap.category.is_blocking()
        )
    );
    let arabic = catalog.mechanic_support("arabic_trade_influence");
    assert!(arabic.supported, "{arabic:?}");
    assert!(arabic.gaps.iter().all(|gap| !gap.category.is_blocking()));
    let modernization =
        catalog.power_support("russian_modernization_mechanic", "russian_modernization");
    assert!(modernization.supported, "{modernization:?}");
    let authority = catalog.power_support("council_of_ten", "authority_power");
    assert!(authority.supported, "{authority:?}");
    assert_eq!(catalog.modernization_advisors.len(), 21);
    assert!(
        catalog
            .interaction_support("russian_mechanic", "RUSABIL_SUDEBNIK")
            .supported
    );
    assert_eq!(
        rules
            .mechanic("russian_modernization_mechanic")
            .unwrap()
            .power("russian_modernization")
            .unwrap()
            .monarch_power,
        Some(augustus_core::MonarchPowerKind::Adm)
    );
    let arabic_power =
        catalog.power_support("arabic_trade_influence", "arabic_trade_influence_power");
    assert!(arabic_power.supported, "{arabic_power:?}");
    let arabic_def = rules
        .mechanic("arabic_trade_influence")
        .unwrap()
        .power("arabic_trade_influence_power")
        .unwrap();
    assert!(arabic_def.modifiers.iter().any(|m| m.values.contains(&(
        ModifierKey::PlacedMerchantPower,
        ModifierValue::Flat(augustus_core::Money::from(15))
    ))));
    let strain = &catalog.modifiers["war_exhaustion"].power_values;
    assert_eq!(strain.len(), 4);
    for (id, amount) in [
        ("militarized_society", -50_000),
        ("arabic_trade_influence_power", -50_000),
        ("cultural_unity", -50_000),
        ("authority_power", 10_000),
    ] {
        assert!(strain.contains(&PowerModifierValue {
            power_id: id.into(),
            kind: PowerModifierValueKind::Monthly,
            amount
        }));
    }
    assert!(
        !arabic_power
            .gaps
            .iter()
            .any(|gap| gap.code == SupportGapCode::UnsupportedTrigger)
    );
    assert_eq!(catalog.trade_advisors.len(), 1);
    assert_eq!(catalog.trade_privileges.len(), 1);

    let summary = format!(
        "mechanics={} declarations={} powers={} unique_powers={} interactions={} unique_interactions={}\nrefs={} direct_refs={} conditional_refs={} direct_blocks={} conditional_blocks={} unique_ref_ids={} counts_sum={} missing_refs={}\nblocks both={} only_interactions={} only_powers={} alert_icons={}\npower fields min={} default={} base_growth={} monarch={} reset={} reset_yes={} dev_scaled={} dev_capped={} dev_cap={} increases_no={} is_good_yes={} is_good_no={} show_before={} gui={} modifiers={} scaled={} reverse={} range={} mechanic_power_values={} on_max={} on_min={}\ninteraction fields cost_type={} cost={} cooldown={} zero={} positive={} missing={} token={} desc={} gui={} icon={} center={} ai_chance={} ai_empty={} ai_missing={} effect_empty={}\ngaps missing_cooldown={} missing_cost_amount={} cost_without_type={} unsupported_trigger={} unsupported_effect={} unsupported_key={} supported_interactions={}\nmodifiers_with_power_values={} modifier_power_values={} mechanics_diagnostics={} mechanics_invalid={}\nsupport_gap_codes={gap_codes:?}\n",
        rules.mechanics.len(),
        report.mechanic_declarations,
        power_count,
        unique_powers.len(),
        interaction_count,
        unique_interactions.len(),
        report.mechanic_references.len(),
        direct_refs,
        conditional_refs,
        direct_blocks.len(),
        conditional_blocks.len(),
        report.mechanic_reference_counts.len(),
        report.mechanic_reference_counts.values().sum::<usize>(),
        report
            .mechanic_references
            .iter()
            .filter(|reference| !reference.defined)
            .count(),
        both,
        only_interactions,
        only_powers,
        alert_gfx,
        min_count,
        default_count,
        base_monthly_growth,
        monarch_power,
        reset_on_new_ruler,
        reset_yes,
        development_scaled,
        development_capped,
        development_cap,
        increases_with_global_no,
        is_good_yes,
        is_good_no,
        show_before,
        power_gui,
        modifier_count,
        scaled_count,
        reverse_count,
        range_count,
        mechanic_power_values,
        on_max,
        on_min,
        cost_type,
        cost,
        cooldown_years,
        cooldown_zero,
        cooldown_positive,
        cooldown_missing,
        cooldown_token,
        cooldown_desc,
        interaction_gui,
        interaction_icon,
        interaction_center,
        ai_chance,
        ai_empty,
        ai_missing,
        effect_empty,
        missing_cooldown_gap,
        missing_cost_amount_gap,
        cost_without_type_gap,
        unsupported_trigger_gap,
        unsupported_effect_gap,
        unsupported_key_gap,
        supported_interactions,
        modifiers_with_power_values,
        modifier_power_values,
        mechanics_diagnostics.len(),
        mechanics_invalid,
    );
    println!("{summary}");
    let out = std::env::temp_dir().join("augustus_government_mechanics_probe.txt");
    fs::write(out, &summary).unwrap();
}

#[test]
fn government_power_scripts_parse_strict_objects_and_scalar_thresholds() {
    use augustus_core::{
        PowerChange,
        script::{EffectStmt as E, TriggerExpr as T},
    };

    let (catalog, diagnostics) = declaration_catalog(
        &[
            (
                "common/governments/01_parse.txt",
                "monarchy = { reform_levels = { crown = { reforms = { parse_reform } } } basic_reform = parse_mechanic }\n",
            ),
            (
                "common/government_reforms/01_parse.txt",
                "parse_mechanic = { basic_reform = yes monarchy = yes government_abilities = { parse_mechanic } }\nparse_reform = { }\n",
            ),
            (
                "common/government_mechanics/01_parse.txt",
                r#"
parse_mechanic = {
    available = { always = yes }
    powers = { p = { max = 100 } }
    interactions = {
        act = {
            cost_type = p
            cost = 10
            cooldown_years = 0
            trigger = {
                has_government_power = { mechanic_type = parse_mechanic power_type = p value = 1.5 }
                government_power_frozen = { mechanic_type = parse_mechanic power_type = p }
                any_owned_province = { local_autonomy_above_min = 5 }
            }
            effect = {
                add_government_power = { mechanic_type = parse_mechanic power_type = p value = 1.5 }
                set_government_power = { mechanic_type = parse_mechanic power_type = p value = 2 }
                freeze_government_power = { mechanic_type = parse_mechanic power_type = p }
                unfreeze_government_power = { mechanic_type = parse_mechanic power_type = p }
                add_local_autonomy_no_authority_effect = -5
            }
            ai_chance = { }
        }
    }
}
"#,
            ),
            (
                "events/parse.txt",
                r#"
country_event = {
    id = parse.good
    is_triggered_only = yes
    trigger = {
        has_government_power = { mechanic_type = parse_mechanic power_type = p value = 1.5 }
        government_power_frozen = { mechanic_type = parse_mechanic power_type = p }
        local_autonomy_above_min = 5
    }
    immediate = {
        add_government_power = { mechanic_type = parse_mechanic power_type = p value = 1.5 }
        set_government_power = { mechanic_type = parse_mechanic power_type = p value = 2 }
        freeze_government_power = { mechanic_type = parse_mechanic power_type = p }
        unfreeze_government_power = { mechanic_type = parse_mechanic power_type = p }
        add_local_autonomy_no_authority_effect = -5
    }
    option = { name = ok }
}
country_event = {
    id = parse.bad
    is_triggered_only = yes
    trigger = {
        has_government_power = { mechanic_type = parse_mechanic power_type = p value = { amount = 1 } }
        government_power_frozen = { mechanic_type = parse_mechanic }
        local_autonomy_above_min = { value = 5 }
    }
    immediate = {
        add_government_power = { mechanic_type = parse_mechanic power_type = p }
        set_government_power = { mechanic_type = parse_mechanic power_type = p value = { amount = 1 } }
        freeze_government_power = { mechanic_type = parse_mechanic power_type = p extra = 1 }
        unfreeze_government_power = { mechanic_type = parse_mechanic }
        add_local_autonomy_no_authority_effect = { value = 5 }
        add_government_power_scaled_to_seats = { mechanic_type = parse_mechanic power_type = p value = 10 }
    }
    option = { name = ok }
}
country_event = {
    id = parse.duplicate
    is_triggered_only = yes
    trigger = {
        has_government_power = { mechanic_type = parse_mechanic power_type = p value > 1 }
    }
    immediate = {
        add_government_power = { mechanic_type = parse_mechanic mechanic_type = parse_mechanic power_type = p value = 10 }
    }
    option = { name = ok }
}
"#,
            ),
        ],
        &[],
    );
    let mechanic = catalog.government_rules.mechanic("parse_mechanic").unwrap();
    let action = mechanic.interaction("act").unwrap();
    assert_eq!(
        action.trigger,
        T::And(vec![
            T::HasGovernmentPower {
                mechanic_id: "parse_mechanic".into(),
                power_id: "p".into(),
                at_least_milli: 1_500,
            },
            T::GovernmentPowerFrozen {
                mechanic_id: "parse_mechanic".into(),
                power_id: "p".into(),
            },
            T::AnyOwnedProvince(Box::new(T::LocalAutonomyAboveMin(5_000))),
        ])
    );
    assert_eq!(
        action.effect,
        vec![
            E::GovernmentPowerChange {
                mechanic_id: "parse_mechanic".into(),
                power_id: "p".into(),
                change: PowerChange::AddMilli(1_500),
            },
            E::GovernmentPowerChange {
                mechanic_id: "parse_mechanic".into(),
                power_id: "p".into(),
                change: PowerChange::SetMilli(2_000),
            },
            E::GovernmentPowerChange {
                mechanic_id: "parse_mechanic".into(),
                power_id: "p".into(),
                change: PowerChange::Freeze,
            },
            E::GovernmentPowerChange {
                mechanic_id: "parse_mechanic".into(),
                power_id: "p".into(),
                change: PowerChange::Unfreeze,
            },
            E::AddLocalAutonomyNoAuthorityEffect(-5_000),
        ]
    );
    assert!(
        catalog
            .interaction_support("parse_mechanic", "act")
            .supported
    );
    let good = &catalog.events["parse.good"];
    assert_eq!(
        good.trigger,
        T::And(vec![
            T::HasGovernmentPower {
                mechanic_id: "parse_mechanic".into(),
                power_id: "p".into(),
                at_least_milli: 1_500,
            },
            T::GovernmentPowerFrozen {
                mechanic_id: "parse_mechanic".into(),
                power_id: "p".into(),
            },
            T::LocalAutonomyAboveMin(5_000),
        ])
    );
    assert_eq!(good.immediate, action.effect);
    let bad = &catalog.events["parse.bad"];
    assert_eq!(
        bad.trigger,
        T::And(vec![T::Unsupported, T::Unsupported, T::Unsupported,])
    );
    assert_eq!(
        bad.immediate,
        vec![
            E::InvalidGovernmentEffect("add_government_power".into()),
            E::InvalidGovernmentEffect("set_government_power".into()),
            E::InvalidGovernmentEffect("freeze_government_power".into()),
            E::InvalidGovernmentEffect("unfreeze_government_power".into()),
            E::InvalidGovernmentEffect("add_local_autonomy_no_authority_effect".into()),
            E::UnsupportedGovernment("add_government_power_scaled_to_seats".into()),
        ]
    );
    let duplicate = &catalog.events["parse.duplicate"];
    assert_eq!(duplicate.trigger, T::Unsupported);
    assert_eq!(
        duplicate.immediate,
        vec![E::InvalidGovernmentEffect("add_government_power".into())]
    );
    let invalid_keys: std::collections::BTreeSet<String> = diagnostics
        .iter()
        .filter_map(|diagnostic| match diagnostic {
            ScriptDiagnostic::InvalidValue { path, key, .. } if path.ends_with("parse.txt") => {
                Some(key.clone())
            }
            _ => None,
        })
        .collect();
    for key in [
        "has_government_power",
        "government_power_frozen",
        "local_autonomy_above_min",
        "add_government_power",
        "set_government_power",
        "freeze_government_power",
        "unfreeze_government_power",
        "add_local_autonomy_no_authority_effect",
    ] {
        assert!(
            invalid_keys.contains(key),
            "missing invalid diagnostic {key}"
        );
    }
}

#[test]
fn tradition_power_links_only_final_static_blocks_and_preserves_independent_sources() {
    use augustus_core::SupportGapCode;
    let base = [
        (
            "common/government_mechanics/guild.txt",
            "guild = { available = { always = yes } powers = { credit = { max = 100 } } }",
        ),
        (
            "common/static_modifiers/a.txt",
            "army_tradition = { monthly_credit = broken }",
        ),
        (
            "common/static_modifiers/z.txt",
            "navy_tradition = { monthly_credit = -0.01234 }",
        ),
    ];
    for (body, amounts) in [
        (
            "monthly_credit = 0.123456 monthly_credit = -0.012",
            vec![123456, -12000],
        ),
        ("monthly_credit = 0", vec![0]),
        ("land_morale = 0.1", vec![]),
    ] {
        let file = format!(
            "army_tradition = {{ monthly_credit = 7 }} army_tradition = {{ {body} }} navy_tradition = {{ monthly_credit = 8 }}"
        );
        let (catalog, _) =
            layered_declaration_catalog(&[&base, &[("common/static_modifiers/a.txt", &file)]]);
        assert_eq!(
            catalog.modifiers["army_tradition"]
                .power_values
                .iter()
                .map(|v| v.amount)
                .collect::<Vec<_>>(),
            amounts
        );
        assert_eq!(
            catalog.modifiers["navy_tradition"].power_values[0].amount,
            8_000_000
        );
        assert!(catalog.tradition_modifiers.contains("army_tradition"));
        assert!(catalog.power_support("guild", "credit").supported);
    }
    let (catalog, _) = declaration_catalog(&base, &[]);
    assert_eq!(
        catalog.power_support("guild", "credit").first_block,
        Some(SupportGapCode::InvalidModifier)
    );
    let (catalog, _) = layered_declaration_catalog(&[
        &base,
        &[(
            "common/static_modifiers/a.txt",
            "army_tradition = { monthly_credit = 0 } unknown = { monthly_credit = 1 }",
        )],
    ]);
    assert_eq!(
        catalog.power_support("guild", "credit").first_block,
        Some(SupportGapCode::UnverifiedSource)
    );
}

#[test]
fn static_modifier_links_flag_ambiguity_and_missing_payloads() {
    use augustus_core::SupportGapCode;

    let (catalog, diagnostics) = declaration_catalog(
        &[
            (
                "common/static_modifiers/01_link.txt",
                "shared_name = { max_absolutism = 1 }\noverride_name = { max_absolutism = 1 }\nempty_modifier = { unrecognized_delta = 0.5 }\nbroken_modifier = { max_absolutism = nope }\n",
            ),
            (
                "common/static_modifiers/02_link.txt",
                "override_name = { max_absolutism = 2 }\n",
            ),
            (
                "common/event_modifiers/01_link.txt",
                "shared_name = { max_absolutism = 3 }\n",
            ),
            (
                "common/government_mechanics/01_link.txt",
                r#"
link_mechanic = {
    available = { always = yes }
    interactions = {
        use_conflict = {
            cooldown_years = 0
            trigger = { }
            effect = { add_country_modifier = { name = shared_name duration = -1 } }
            ai_chance = { }
        }
        use_override = {
            cooldown_years = 0
            trigger = { }
            effect = { add_country_modifier = { name = override_name duration = -1 } }
            ai_chance = { }
        }
        use_empty = {
            cooldown_years = 0
            trigger = { }
            effect = { add_country_modifier = { name = empty_modifier duration = -1 } }
            ai_chance = { }
        }
        use_broken = {
            cooldown_years = 0
            trigger = { }
            effect = { add_country_modifier = { name = broken_modifier duration = -1 } }
            ai_chance = { }
        }
        use_missing = {
            cooldown_years = 0
            trigger = { }
            effect = { add_country_modifier = { name = never_declared duration = -1 } }
            ai_chance = { }
        }
    }
}
"#,
            ),
        ],
        &[],
    );
    assert!(catalog.ambiguous_modifiers.contains("shared_name"));
    assert_eq!(
        catalog.modifiers["shared_name"]
            .values
            .get(&ModifierKey::MaxAbsolutism),
        Some(&ModifierValue::Flat(augustus_core::Money::from(3)))
    );
    assert_eq!(
        catalog.modifiers["override_name"]
            .values
            .get(&ModifierKey::MaxAbsolutism),
        Some(&ModifierValue::Flat(augustus_core::Money::from(2)))
    );
    assert!(catalog.modifiers["empty_modifier"].values.is_empty());
    assert_eq!(
        catalog.modifiers["empty_modifier"].unsupported_keys,
        ["unrecognized_delta".to_string()]
    );
    assert_eq!(
        catalog.modifiers["broken_modifier"].invalid_keys,
        ["max_absolutism".to_string()]
    );
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::InvalidValue { key, value, .. }
            if key == "shared_name" && value == "ambiguous_cross_directory_modifier"
    )));
    let conflict = catalog.interaction_support("link_mechanic", "use_conflict");
    assert!(!conflict.supported);
    assert_eq!(
        conflict.first_block,
        Some(SupportGapCode::AmbiguousModifier)
    );
    assert!(conflict.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::AmbiguousModifier && gap.category.is_blocking()
    }));
    let override_report = catalog.interaction_support("link_mechanic", "use_override");
    assert!(
        !override_report
            .gaps
            .iter()
            .any(|gap| gap.code == SupportGapCode::AmbiguousModifier)
    );
    let empty = catalog.interaction_support("link_mechanic", "use_empty");
    assert!(!empty.supported);
    assert_eq!(empty.first_block, Some(SupportGapCode::EmptyModifier));
    let broken = catalog.interaction_support("link_mechanic", "use_broken");
    assert!(!broken.supported);
    assert_eq!(broken.first_block, Some(SupportGapCode::InvalidModifier));
    let missing = catalog.interaction_support("link_mechanic", "use_missing");
    assert!(!missing.supported);
    assert!(
        missing
            .gaps
            .iter()
            .any(|gap| gap.code == SupportGapCode::UnknownReference
                && gap.detail.as_deref() == Some("unknown_modifier:never_declared"))
    );
}

#[test]
fn country_history_initial_modifier_reaches_world_modifier_breakdown() {
    let opening = opening(
        &[
            (
                "common/static_modifiers/01_history.txt",
                "history_static = { max_absolutism = 5 }\nunreferenced_static = { max_absolutism = 7 }\n",
            ),
            (
                "common/event_modifiers/01_history.txt",
                "no_perfectionism_focus = { yearly_corruption = 0.5 }\n",
            ),
            (
                "common/government_mechanics/01_history.txt",
                r#"
history_mech = {
    available = { always = yes }
    interactions = {
        strip = {
            cooldown_years = 0
            trigger = { }
            effect = {
                hidden_effect = {
                    remove_country_modifier = history_static
                    remove_country_modifier = no_perfectionism_focus
                }
            }
            ai_chance = { }
        }
    }
}
"#,
            ),
            (
                "history/countries/FRA - Fen.txt",
                r#"
capital = 2
technology_group = belt
add_country_modifier = { name = history_static duration = -1 }
add_country_modifier = { name = unreferenced_static duration = -1 }
if = { limit = { ai = no } add_government_power = { mechanic_type = history_mech power_type = p value = 50 } }
"#,
            ),
        ],
        "1444.11.11",
    );
    let world = opening.state();
    assert!(world.history_requires_seat().contains("FRA"));
    let entries: Vec<_> = world
        .country_modifier_breakdown("FRA", ModifierKey::MaxAbsolutism)
        .unwrap()
        .entries
        .into_iter()
        .filter(|entry| {
            matches!(
                entry.source,
                augustus_core::ModifierSource::TimedModifier { ref id } if id == "history_static"
            )
        })
        .collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].value,
        ModifierValue::Flat(augustus_core::Money::from(5))
    );
    assert!(
        !world
            .script_state()
            .country_modifiers
            .get("FRA")
            .is_some_and(|modifiers| modifiers
                .iter()
                .any(|modifier| modifier.id == "unreferenced_static"))
    );
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_eu4_government_prototype_scripts_and_modifier_links() {
    use augustus_core::{
        ModifierKey as K, SupportGapCode,
        script::{EffectStmt as E, TriggerExpr as T},
    };
    let root = std::env::var_os("EU4_GAME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"D:\Home\EU4\eu4-runtime"));
    assert!(
        root.join("common/government_mechanics").is_dir(),
        "missing EU4 runtime at {}",
        root.display()
    );
    let (catalog, _) = crate::compile_script_catalog(&ContentStack::single_base(&root));
    let rules = &catalog.government_rules;
    let russian = rules.mechanic("russian_mechanic").unwrap();
    let sudebnik = russian.interaction("RUSABIL_SUDEBNIK").unwrap();
    assert_eq!(
        sudebnik.trigger,
        T::AnyOwnedProvince(Box::new(T::LocalAutonomyAboveMin(5_000)))
    );
    assert_eq!(
        sudebnik.effect,
        vec![E::If {
            branches: vec![(
                T::HasGovernmentAttribute("weaker_russian_ability".into()),
                vec![E::EveryOwnedProvince {
                    limit: T::Always(true),
                    body: vec![E::AddLocalAutonomyNoAuthorityEffect(-5_000)],
                }],
            )],
            otherwise: vec![E::EveryOwnedProvince {
                limit: T::Always(true),
                body: vec![E::AddLocalAutonomyNoAuthorityEffect(-10_000)],
            }],
        }]
    );
    assert!(catalog.mechanic_support("russian_mechanic").supported);
    assert!(
        catalog
            .interaction_support("russian_mechanic", "RUSABIL_SUDEBNIK")
            .supported
    );
    for power in [
        "russian_adm_power",
        "russian_dip_power",
        "russian_mil_power",
    ] {
        let report = catalog.power_support("russian_mechanic", power);
        assert!(report.supported, "{power}: {report:?}");
    }
    let mamluk = rules.mechanic("mamluk_mechanic").unwrap();
    let promote = mamluk.interaction("promote_culture_in_government").unwrap();
    assert_eq!(
        promote.effect,
        vec![E::If {
            branches: vec![(
                T::HasCountryFlag("promote_culture_government_duration_doubled_flag".into()),
                vec![E::AddModifier {
                    id: "promote_culture_in_government_modifier".into(),
                    duration: Some(730),
                    hidden: false,
                }],
            )],
            otherwise: vec![E::AddModifier {
                id: "promote_culture_in_government_modifier".into(),
                duration: Some(365),
                hidden: false,
            }],
        }]
    );
    assert!(
        catalog
            .interaction_support("mamluk_mechanic", "promote_culture_in_government")
            .supported
    );
    let promote_modifier = &catalog.modifiers["promote_culture_in_government_modifier"];
    assert_eq!(
        promote_modifier.values.get(&K::AllPowerCost),
        Some(&ModifierValue::Permille(-50))
    );
    assert!(promote_modifier.unsupported_keys.is_empty());
    assert!(promote_modifier.invalid_keys.is_empty());
    let inward = &catalog.modifiers["inward_focus_modifier"];
    assert!(!inward.values.is_empty());
    assert_eq!(
        inward.values.get(&K::CoreCreationCost),
        Some(&ModifierValue::Permille(330))
    );
    assert!(
        inward
            .unsupported_keys
            .contains(&"province_warscore_cost".to_owned())
    );
    assert!(
        inward
            .values
            .contains_key(&augustus_core::ModifierKey::StabilityCostToDeclareWar)
    );
    let outward = &catalog.modifiers["outward_focus_modifier"];
    assert!(!outward.values.is_empty());
    assert!(
        outward
            .unsupported_keys
            .contains(&"burghers_loyalty_modifier".to_owned())
    );
    let expansion = &catalog.modifiers["expansion_focus_modifier"];
    assert!(!expansion.values.is_empty());
    assert!(
        expansion
            .unsupported_keys
            .contains(&"development_cost_modifier".to_owned())
    );
    for key in ["inward_focus", "outward_focus", "expansion_focus"] {
        let report = catalog.interaction_support("perfectionism_mechanic", key);
        assert!(report.supported, "{key}: {report:?}");
        assert!(report.gaps.iter().any(|gap| {
            gap.code == SupportGapCode::NumericCoverageGap && !gap.category.is_blocking()
        }));
        assert!(!report.gaps.iter().any(|gap| {
            gap.code == SupportGapCode::NumericCoverageGap
                && gap.detail.as_deref() == Some("no_perfectionism_focus:yearly_corruption")
        }));
    }
    let no_focus = &catalog.modifiers["no_perfectionism_focus"];
    assert_eq!(
        no_focus.values.get(&K::YearlyCorruption),
        Some(&ModifierValue::Flat(augustus_core::Money::new(5, 1)))
    );
    assert!(no_focus.unsupported_keys.is_empty());
    for (id, value) in [
        ("equipped_streltsy_modifier", 100),
        ("equipped_streltsy_modifier_weaker", 50),
    ] {
        let modifier = &catalog.modifiers[id];
        assert_eq!(
            modifier.values.get(&K::InfantryPower),
            Some(&ModifierValue::Permille(value))
        );
        assert_eq!(
            modifier.unsupported_keys,
            ["is_streltsy_modifier".to_owned()]
        );
    }
    let streltsy = russian.interaction("RUSABIL_STRELTSY").unwrap();
    assert!(format!("{:?}", streltsy.effect).contains("equipped_streltsy_modifier"));
    let mut supported_interactions = Vec::new();
    for mechanic in rules.mechanics.values() {
        for interaction in &mechanic.interactions {
            if catalog
                .interaction_support(&mechanic.id, &interaction.id)
                .supported
            {
                supported_interactions.push(format!("{}.{}", mechanic.id, interaction.id));
            }
        }
    }
    println!("supported_interactions={supported_interactions:?}");
    let mut supported_powers = Vec::new();
    for mechanic in rules.mechanics.values() {
        for power in &mechanic.powers {
            if catalog.power_support(&mechanic.id, &power.id).supported {
                supported_powers.push(format!("{}.{}", mechanic.id, power.id));
            }
        }
    }
    println!("supported_powers={supported_powers:?}");
}

#[test]
fn mechanic_interactions_block_unsettled_costs_undeclared_deductions_and_token_ambiguity() {
    use augustus_core::SupportGapCode;
    let (catalog, _) = declaration_catalog(
        &[(
            "common/government_mechanics/01_interaction_rules.txt",
            r#"
alpha_mech = {
    available = { always = yes }
    powers = {
        capped = {
            max = 100
            development_scaled_capped_monthly_growth = -0.25
            development_scale_cap = 1
        }
        negative = {
            max = 100
            development_scaled_monthly_growth = -1.0
        }
        ok_power = { max = 100 }
    }
    interactions = {
        capped_cost = {
            cost_type = capped
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        negative_cost = {
            cost_type = negative
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        ok_cost = {
            cost_type = ok_power
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        free_ok = {
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        free_tax_cost = {
            cooldown_years = 0
            trigger = { }
            effect = { add_treasury = -10 }
        }
        free_stability_cost = {
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = -1 }
        }
        free_power_cost = {
            cooldown_years = 0
            trigger = { }
            effect = {
                add_government_power = {
                    mechanic_type = alpha_mech
                    power_type = ok_power
                    value = -5
                }
            }
        }
        free_war_exhaustion_relief = {
            cooldown_years = 0
            trigger = { }
            effect = { add_war_exhaustion = -1 }
        }
        default_conflict = {
            cooldown_years = 5
            trigger = { }
            effect = { add_stability = 1 }
        }
        zero_same_name = {
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        mixed_default = {
            cooldown_years = 5
            trigger = { }
            effect = { add_stability = 1 }
        }
        explicit_only = {
            cooldown_years = 5
            cooldown_token = alpha_token
            trigger = { }
            effect = { add_stability = 1 }
        }
    }
}
beta_mech = {
    available = { always = yes }
    interactions = {
        default_conflict = {
            cooldown_years = 2
            trigger = { }
            effect = { add_stability = 1 }
        }
        zero_same_name = {
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        mixed_default = {
            cooldown_years = 5
            cooldown_token = beta_token
            trigger = { }
            effect = { add_stability = 1 }
        }
        explicit_only = {
            cooldown_years = 5
            cooldown_token = beta_token
            trigger = { }
            effect = { add_stability = 1 }
        }
    }
}
"#,
        )],
        &[],
    );
    for (interaction, detail) in [
        ("capped_cost", "power_calibration_pending:capped"),
        ("negative_cost", "power_calibration_pending:negative"),
    ] {
        let report = catalog.interaction_support("alpha_mech", interaction);
        assert!(!report.supported, "{interaction}: {report:?}");
        assert_eq!(report.first_block, Some(SupportGapCode::UnsupportedCost));
        assert!(
            report.gaps.iter().any(|gap| {
                gap.code == SupportGapCode::UnsupportedCost && gap.detail.as_deref() == Some(detail)
            }),
            "{interaction}: {report:?}"
        );
    }
    for (interaction, detail) in [
        ("free_tax_cost", "undeclared_cost:add_treasury"),
        ("free_stability_cost", "undeclared_cost:add_stability"),
        (
            "free_power_cost",
            "undeclared_cost:government_power_deduction",
        ),
    ] {
        let report = catalog.interaction_support("alpha_mech", interaction);
        assert!(!report.supported, "{interaction}: {report:?}");
        assert_eq!(report.first_block, Some(SupportGapCode::UnsupportedCost));
        assert!(
            report.gaps.iter().any(|gap| {
                gap.code == SupportGapCode::UnsupportedCost && gap.detail.as_deref() == Some(detail)
            }),
            "{interaction}: {report:?}"
        );
    }
    for interaction in [
        ("alpha_mech", "ok_cost"),
        ("alpha_mech", "free_ok"),
        ("alpha_mech", "free_war_exhaustion_relief"),
        ("alpha_mech", "zero_same_name"),
        ("beta_mech", "zero_same_name"),
        ("alpha_mech", "mixed_default"),
        ("beta_mech", "mixed_default"),
        ("alpha_mech", "explicit_only"),
        ("beta_mech", "explicit_only"),
    ] {
        let report = catalog.interaction_support(interaction.0, interaction.1);
        assert!(
            report.supported,
            "{}.{}: {report:?}",
            interaction.0, interaction.1
        );
    }
    for mechanic in ["alpha_mech", "beta_mech"] {
        let report = catalog.interaction_support(mechanic, "default_conflict");
        assert!(!report.supported, "{mechanic}: {report:?}");
        assert_eq!(
            report.first_block,
            Some(SupportGapCode::AmbiguousCooldownToken)
        );
    }
}

#[test]
fn mechanic_interactions_check_reform_hook_support_before_execution() {
    use augustus_core::SupportGapCode;
    let (catalog, _) = declaration_catalog(
        &[
            (
                "common/governments/01_hook_gov.txt",
                r#"
monarchy = {
    reform_levels = {
        crown = { reforms = { good_hook_reform bad_hook_reform bad_removed_reform } }
    }
    basic_reform = crown_mechanic
}
"#,
            ),
            (
                "common/government_reforms/01_hook_reforms.txt",
                r#"
crown_mechanic = {
    basic_reform = yes
    monarchy = yes
}
good_hook_reform = { effect = { add_stability = 1 } }
bad_hook_reform = { effect = { some_unknown_effect = yes } }
bad_removed_reform = { removed_effect = { some_unknown_effect = yes } }
"#,
            ),
            (
                "common/government_mechanics/01_hook_mech.txt",
                r#"
hook_mech = {
    available = { always = yes }
    interactions = {
        add_good = {
            cooldown_years = 0
            trigger = { }
            effect = { add_government_reform = good_hook_reform }
        }
        add_bad = {
            cooldown_years = 0
            trigger = { }
            effect = { add_government_reform = bad_hook_reform }
        }
        add_missing = {
            cooldown_years = 0
            trigger = { }
            effect = { add_government_reform = ghost_reform }
        }
        remove_bad = {
            cooldown_years = 0
            trigger = { }
            effect = { remove_government_reform = bad_removed_reform }
        }
        remove_good = {
            cooldown_years = 0
            trigger = { }
            effect = { remove_government_reform = good_hook_reform }
        }
    }
}
"#,
            ),
        ],
        &[],
    );
    assert!(
        catalog
            .interaction_support("hook_mech", "add_good")
            .supported
    );
    assert!(
        catalog
            .interaction_support("hook_mech", "remove_good")
            .supported
    );
    let bad_add = catalog.interaction_support("hook_mech", "add_bad");
    assert!(!bad_add.supported, "{bad_add:?}");
    assert_eq!(bad_add.first_block, Some(SupportGapCode::UnsupportedEffect));
    assert!(
        bad_add
            .gaps
            .iter()
            .any(|gap| { gap.detail.as_deref() == Some("hook_effect:bad_hook_reform") })
    );
    let missing = catalog.interaction_support("hook_mech", "add_missing");
    assert!(!missing.supported, "{missing:?}");
    assert_eq!(missing.first_block, Some(SupportGapCode::UnknownReference));
    assert!(
        missing
            .gaps
            .iter()
            .any(|gap| gap.detail.as_deref() == Some("unknown_reform:ghost_reform"))
    );
    let bad_remove = catalog.interaction_support("hook_mech", "remove_bad");
    assert!(!bad_remove.supported, "{bad_remove:?}");
    assert_eq!(
        bad_remove.first_block,
        Some(SupportGapCode::UnsupportedEffect)
    );
    assert!(
        bad_remove
            .gaps
            .iter()
            .any(|gap| { gap.detail.as_deref() == Some("hook_removed:bad_removed_reform") })
    );
}

#[test]
fn mechanic_interactions_block_invalid_or_empty_modifier_payloads() {
    use augustus_core::SupportGapCode;
    let (catalog, _) = declaration_catalog(
        &[
            (
                "common/static_modifiers/01_bad_payloads.txt",
                "broken_modifier = { max_absolutism = nope }\nempty_modifier = { unrecognized_delta = 0.5 }\ngood_modifier = { max_absolutism = 1 }\n",
            ),
            (
                "common/government_mechanics/01_bad_modifiers.txt",
                r#"
modifier_mech = {
    available = { always = yes }
    interactions = {
        add_broken = {
            cooldown_years = 0
            trigger = { }
            effect = { add_country_modifier = { name = broken_modifier duration = -1 } }
        }
        add_empty = {
            cooldown_years = 0
            trigger = { }
            effect = { add_country_modifier = { name = empty_modifier duration = -1 } }
        }
        add_good = {
            cooldown_years = 0
            trigger = { }
            effect = { add_country_modifier = { name = good_modifier duration = -1 } }
        }
    }
}
"#,
            ),
        ],
        &[],
    );
    let broken = catalog.interaction_support("modifier_mech", "add_broken");
    assert!(!broken.supported, "{broken:?}");
    assert_eq!(broken.first_block, Some(SupportGapCode::InvalidModifier));
    let empty = catalog.interaction_support("modifier_mech", "add_empty");
    assert!(!empty.supported, "{empty:?}");
    assert_eq!(empty.first_block, Some(SupportGapCode::EmptyModifier));
    let good = catalog.interaction_support("modifier_mech", "add_good");
    assert!(good.supported, "{good:?}");
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_eu4_government_interaction_commands_apply_effects_and_cooldowns() {
    use augustus_core::{
        AutonomyAction, Command, CommandOutcome, EventKind, EventSink, GameDate,
        InteractionPaymentExpectation, MechanicBlock, ModifierKey as K, ModifierSource,
        ModifierValue, PowerChange, ProvinceKind, SupportGapCode, World,
    };
    let root = std::env::var_os("EU4_GAME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"D:\Home\EU4\eu4-runtime"));
    assert!(root.join("common/government_mechanics").is_dir());
    let dlc = tempfile::tempdir().unwrap();
    let mut layers = ContentStack::single_base(&root).layers().to_vec();
    for id in [
        "Domination",
        "Third Rome",
        "Cradle of Civilization",
        "King of Kings",
    ] {
        layers.push(ContentLayer {
            id: id.into(),
            kind: LayerKind::Dlc,
            source: MountSource::Directory(dlc.path().into()),
            replace_paths: vec![],
        });
    }
    let opening = OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap()
    .0;
    let start = opening.start_date();
    let base = opening.state().clone();
    let humans: Option<&[&str]> = None;
    let catalog = base.script_catalog();
    for (mechanic, interaction) in [
        ("russian_mechanic", "RUSABIL_SUDEBNIK"),
        ("mamluk_mechanic", "promote_culture_in_government"),
        ("perfectionism_mechanic", "inward_focus"),
        ("perfectionism_mechanic", "outward_focus"),
        ("perfectionism_mechanic", "expansion_focus"),
        ("iqta_mechanic", "efficient_tax_farming"),
        ("iqta_mechanic", "land_acquisition"),
        ("iqta_mechanic", "lenient_taxation"),
    ] {
        let report = catalog.interaction_support(mechanic, interaction);
        assert!(report.supported, "{mechanic}.{interaction}: {report:?}");
    }
    let tribal = catalog.interaction_support("tribal_federation_mechanic", "enlist_general");
    assert!(!tribal.supported, "{tribal:?}");
    assert_eq!(tribal.first_block, Some(SupportGapCode::UnsupportedCost));
    assert!(tribal.gaps.iter().any(|gap| {
        gap.detail.as_deref() == Some("power_calibration_pending:tribal_allegiance")
    }));

    // 俄国 ADM：RULER_MONTHLY_MICRO_PER_SKILL 尚未校准，测试以公开世界原语设置资源夹具，
    // 不把夹具数值当作原版月增。
    let mut russia = base.clone();
    let initial = russia
        .quote_government_interaction("MOS", "russian_mechanic", "RUSABIL_SUDEBNIK", start, humans)
        .unwrap();
    assert_eq!(initial.block, Some(MechanicBlock::InsufficientPower));
    assert_eq!(
        initial.expected.as_ref().unwrap().payment,
        InteractionPaymentExpectation::Power {
            power_id: "russian_adm_power".into(),
            cost_milli: 100_000,
            balance_milli: 0,
            remainder_micro: 0,
        }
    );
    assert_eq!(
        initial.effect_keys,
        ["add_local_autonomy_no_authority_effect"]
    );
    let target = russia
        .owned_land_provinces("MOS")
        .find(|&id| {
            id != 295
                && russia
                    .province(id)
                    .and_then(|province| province.controller.as_deref())
                    == Some("MOS")
        })
        .unwrap();
    assert_eq!(russia.province(target).unwrap().local_autonomy_milli, 0);
    russia
        .execute(
            Command::ChangeAutonomy {
                country: "MOS".into(),
                province: target,
                action: AutonomyAction::Raise,
            },
            start,
        )
        .unwrap();
    let raised = russia.province(target).unwrap().local_autonomy_milli;
    assert!(
        russia
            .province_effective_autonomy_above_min_milli(target)
            .unwrap()
            >= 5_000
    );
    let capital_autonomy = russia.province(295).unwrap().local_autonomy_milli;
    let target_cooldown = russia.province(target).unwrap().autonomy_changed_until;
    let foreign = russia
        .province_entries()
        .find(|(_, province)| {
            province.kind == ProvinceKind::Land && province.owner.as_deref() != Some("MOS")
        })
        .map(|(&id, _)| id)
        .unwrap();
    let foreign_autonomy = russia.province(foreign).unwrap().local_autonomy_milli;
    russia
        .change_government_power(
            "MOS",
            "russian_mechanic",
            "russian_adm_power",
            PowerChange::SetMilli(100_000),
            start,
            humans,
            None,
        )
        .unwrap();
    let absolutism_before = russia.country("MOS").unwrap().absolutism_milli;
    let quote = russia
        .quote_government_interaction("MOS", "russian_mechanic", "RUSABIL_SUDEBNIK", start, humans)
        .unwrap();
    assert!(quote.available, "{quote:?}");
    assert_eq!(quote.cost_type.as_deref(), Some("russian_adm_power"));
    assert_eq!(quote.cost_milli, Some(100_000));
    assert_eq!(quote.affordable, Some(true));
    assert_eq!(quote.ready_on, None);
    assert_eq!(quote.cooldown_years, Some(0));
    assert_eq!(quote.cooldown_desc, None);
    let expected = quote.expected.clone().unwrap();
    let mut sink = EventSink::for_commit();
    let outcome = russia
        .execute_with_events(
            Command::UseGovernmentInteraction {
                country: "MOS".into(),
                mechanic_id: "russian_mechanic".into(),
                interaction_id: "RUSABIL_SUDEBNIK".into(),
                expected: expected.clone(),
            },
            start,
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        russia
            .power_balance(
                "MOS",
                "russian_mechanic",
                "russian_adm_power",
                start,
                humans
            )
            .unwrap()
            .value_milli,
        0
    );
    assert_eq!(
        russia
            .country("MOS")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    assert!(
        russia
            .country("MOS")
            .unwrap()
            .government_mechanics()
            .cooldowns
            .is_empty()
    );
    // 莫斯科公国拥有 weaker_russian_ability，因此静默降 5 点而非 10 点。
    assert_eq!(
        russia.province(target).unwrap().local_autonomy_milli,
        raised - 5_000
    );
    assert_eq!(
        russia.province(target).unwrap().autonomy_changed_until,
        target_cooldown
    );
    assert_eq!(
        russia.province(295).unwrap().local_autonomy_milli,
        capital_autonomy
    );
    assert_eq!(
        russia.province(foreign).unwrap().local_autonomy_milli,
        foreign_autonomy
    );
    assert_eq!(
        russia.country("MOS").unwrap().absolutism_milli,
        absolutism_before
    );
    let events: Vec<_> = sink.drain().map(|event| event.kind).collect();
    assert_eq!(
        events,
        vec![EventKind::GovernmentInteractionUsed {
            country: "MOS".into(),
            mechanic_id: "russian_mechanic".into(),
            interaction_id: "RUSABIL_SUDEBNIK".into(),
        }]
    );
    let revision = russia.change_log().revision;
    let stale = russia
        .execute_with_events(
            Command::UseGovernmentInteraction {
                country: "MOS".into(),
                mechanic_id: "russian_mechanic".into(),
                interaction_id: "RUSABIL_SUDEBNIK".into(),
                expected,
            },
            start,
            None,
        )
        .unwrap_err();
    assert_eq!(stale.error_code(), "mechanic.stale_quote");
    assert_eq!(russia.change_log().revision, revision);
    assert_eq!(
        russia
            .country("MOS")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    assert_eq!(
        russia.province(target).unwrap().local_autonomy_milli,
        raised - 5_000
    );
    let after = russia
        .quote_government_interaction("MOS", "russian_mechanic", "RUSABIL_SUDEBNIK", start, humans)
        .unwrap();
    assert_eq!(after.block, Some(MechanicBlock::InsufficientPower));
    assert_eq!(after.affordable, Some(false));
    let poor = russia
        .execute(
            Command::UseGovernmentInteraction {
                country: "MOS".into(),
                mechanic_id: "russian_mechanic".into(),
                interaction_id: "RUSABIL_SUDEBNIK".into(),
                expected: after.expected.unwrap(),
            },
            start,
        )
        .unwrap_err();
    assert_eq!(poor.error_code(), "mechanic.insufficient_power");
    assert_eq!(russia.change_log().revision, revision);

    // 马穆鲁克 ADM：真实付费修正、365 天期限与 1 年私有冷却。
    let mut mamluks = base.clone();
    mamluks
        .change_government_power(
            "MAM",
            "mamluk_mechanic",
            "mamluk_adm_power",
            PowerChange::SetMilli(100_000),
            start,
            humans,
            None,
        )
        .unwrap();
    let quote = mamluks
        .quote_government_interaction(
            "MAM",
            "mamluk_mechanic",
            "promote_culture_in_government",
            start,
            humans,
        )
        .unwrap();
    assert!(quote.available, "{quote:?}");
    assert_eq!(quote.cooldown_years, Some(1));
    assert_eq!(quote.effect_keys, ["add_country_modifier"]);
    let expected = quote.expected.clone().unwrap();
    assert_eq!(expected.token, "promote_culture_in_government");
    assert_eq!(
        expected.payment,
        InteractionPaymentExpectation::Power {
            power_id: "mamluk_adm_power".into(),
            cost_milli: 100_000,
            balance_milli: 100_000,
            remainder_micro: 0,
        }
    );
    let mut sink = EventSink::for_commit();
    let outcome = mamluks
        .execute_with_events(
            Command::UseGovernmentInteraction {
                country: "MAM".into(),
                mechanic_id: "mamluk_mechanic".into(),
                interaction_id: "promote_culture_in_government".into(),
                expected: expected.clone(),
            },
            start,
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    let ready = start.checked_add_months(12).unwrap();
    assert_eq!(
        mamluks
            .country("MAM")
            .unwrap()
            .government_mechanics()
            .cooldown("promote_culture_in_government"),
        Some(ready)
    );
    assert_eq!(
        mamluks
            .country("MAM")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    assert_eq!(
        mamluks
            .power_balance("MAM", "mamluk_mechanic", "mamluk_adm_power", start, humans)
            .unwrap()
            .value_milli,
        0
    );
    let promote_modifier = |world: &World| -> Vec<(Option<GameDate>, String)> {
        world
            .script_state()
            .country_modifiers
            .get("MAM")
            .map(|row| {
                row.iter()
                    .filter(|modifier| modifier.id == "promote_culture_in_government_modifier")
                    .map(|modifier| (modifier.expires_on, modifier.id.clone()))
                    .collect()
            })
            .unwrap_or_default()
    };
    assert_eq!(
        promote_modifier(&mamluks),
        vec![(
            Some(start.checked_add_days(365).unwrap()),
            "promote_culture_in_government_modifier".into()
        )]
    );
    assert!(
        mamluks
            .country_modifier_breakdown("MAM", K::AllPowerCost)
            .unwrap()
            .entries
            .iter()
            .any(|entry| {
                entry.source
                    == ModifierSource::TimedModifier {
                        id: "promote_culture_in_government_modifier".into(),
                    }
                    && entry.value == ModifierValue::Permille(-50)
            })
    );
    assert_eq!(
        sink.drain().map(|event| event.kind).collect::<Vec<_>>(),
        vec![EventKind::GovernmentInteractionUsed {
            country: "MAM".into(),
            mechanic_id: "mamluk_mechanic".into(),
            interaction_id: "promote_culture_in_government".into(),
        }]
    );
    let cooling = mamluks
        .quote_government_interaction(
            "MAM",
            "mamluk_mechanic",
            "promote_culture_in_government",
            start,
            humans,
        )
        .unwrap();
    assert_eq!(cooling.block, Some(MechanicBlock::Cooldown));
    assert_eq!(cooling.ready_on, Some(ready));
    let revision = mamluks.change_log().revision;
    let cooling_error = mamluks
        .execute(
            Command::UseGovernmentInteraction {
                country: "MAM".into(),
                mechanic_id: "mamluk_mechanic".into(),
                interaction_id: "promote_culture_in_government".into(),
                expected: cooling.expected.unwrap(),
            },
            start,
        )
        .unwrap_err();
    assert_eq!(cooling_error.error_code(), "mechanic.cooldown");
    assert_eq!(mamluks.change_log().revision, revision);
    let stale = mamluks
        .execute(
            Command::UseGovernmentInteraction {
                country: "MAM".into(),
                mechanic_id: "mamluk_mechanic".into(),
                interaction_id: "promote_culture_in_government".into(),
                expected,
            },
            start,
        )
        .unwrap_err();
    assert_eq!(stale.error_code(), "mechanic.stale_quote");
    assert_eq!(promote_modifier(&mamluks).len(), 1);
    // 到期日重置资源夹具后可再次支付，旧修正被替换而不是叠加。
    mamluks
        .change_government_power(
            "MAM",
            "mamluk_mechanic",
            "mamluk_adm_power",
            PowerChange::SetMilli(100_000),
            ready,
            humans,
            None,
        )
        .unwrap();
    let next = mamluks
        .quote_government_interaction(
            "MAM",
            "mamluk_mechanic",
            "promote_culture_in_government",
            ready,
            humans,
        )
        .unwrap();
    assert!(next.available, "{next:?}");
    assert_eq!(next.ready_on, None);
    let mut sink = EventSink::for_commit();
    let outcome = mamluks
        .execute_with_events(
            Command::UseGovernmentInteraction {
                country: "MAM".into(),
                mechanic_id: "mamluk_mechanic".into(),
                interaction_id: "promote_culture_in_government".into(),
                expected: next.expected.unwrap(),
            },
            ready,
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        mamluks
            .country("MAM")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        2
    );
    assert_eq!(
        mamluks
            .country("MAM")
            .unwrap()
            .government_mechanics()
            .cooldown("promote_culture_in_government"),
        Some(ready.checked_add_months(12).unwrap())
    );
    assert_eq!(
        promote_modifier(&mamluks),
        vec![(
            Some(ready.checked_add_days(365).unwrap()),
            "promote_culture_in_government_modifier".into()
        )]
    );
    assert_eq!(sink.drain().count(), 1);

    // 朝鲜三项焦点：无费用、20 年共享冷却、真实修正切换与移除。
    let mut korea = base.clone();
    let focus_modifiers = |world: &World| -> Vec<String> {
        world
            .script_state()
            .country_modifiers
            .get("KOR")
            .map(|row| {
                row.iter()
                    .filter(|modifier| modifier.id.ends_with("_focus_modifier"))
                    .map(|modifier| modifier.id.clone())
                    .collect()
            })
            .unwrap_or_default()
    };
    let no_focus_left = |world: &World| -> bool {
        world
            .script_state()
            .country_modifiers
            .get("KOR")
            .is_none_or(|row| {
                row.iter()
                    .all(|modifier| modifier.id != "no_perfectionism_focus")
            })
    };
    let war_target = korea
        .country_tags()
        .find(|target| {
            korea
                .quote_declaration(
                    "KOR",
                    target,
                    Some(augustus_core::CasusBelli::NoCb),
                    &[],
                    start,
                )
                .is_ok()
        })
        .cloned()
        .unwrap();
    let declaration = |w: &World, date| {
        w.quote_declaration(
            "KOR",
            &war_target,
            Some(augustus_core::CasusBelli::NoCb),
            &[],
            date,
        )
        .unwrap()
        .cost
    };
    let before_focus = declaration(&korea, start);
    let quote = korea
        .quote_government_interaction(
            "KOR",
            "perfectionism_mechanic",
            "inward_focus",
            start,
            humans,
        )
        .unwrap();
    assert!(quote.available, "{quote:?}");
    assert_eq!(quote.cost_type, None);
    assert_eq!(quote.cost_milli, None);
    assert_eq!(quote.cooldown_years, Some(20));
    assert_eq!(
        quote.effect_keys,
        ["remove_country_modifier", "add_country_modifier"]
    );
    let expected = quote.expected.clone().unwrap();
    assert_eq!(expected.payment, InteractionPaymentExpectation::None);
    assert_eq!(expected.token, "perfectionism_mechanic");
    assert_eq!(expected.cooldown_years, 20);
    let mut sink = EventSink::for_commit();
    let outcome = korea
        .execute_with_events(
            Command::UseGovernmentInteraction {
                country: "KOR".into(),
                mechanic_id: "perfectionism_mechanic".into(),
                interaction_id: "inward_focus".into(),
                expected,
            },
            start,
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    let ready_one = start.checked_add_months(240).unwrap();
    assert_eq!(
        korea
            .country("KOR")
            .unwrap()
            .government_mechanics()
            .cooldown("perfectionism_mechanic"),
        Some(ready_one)
    );
    assert_eq!(focus_modifiers(&korea), ["inward_focus_modifier"]);
    assert!(no_focus_left(&korea));
    let inward = declaration(&korea, start);
    assert_eq!(
        inward.war_exhaustion_milli,
        before_focus.war_exhaustion_milli + 1000
    );
    let mut belligerent = korea.clone();
    let war = |expected| Command::DeclareWarQuoted {
        attacker: "KOR".into(),
        defender: war_target.clone(),
        cb: augustus_core::CasusBelli::NoCb,
        call_allies: vec![],
        expected,
    };
    assert!(belligerent.execute(war(before_focus), start).is_err());
    belligerent.execute(war(inward), start).unwrap();
    assert_eq!(
        belligerent.country("KOR").unwrap().stability,
        korea.country("KOR").unwrap().stability + inward.stability_delta
    );
    let inward_inactive = korea
        .script_state()
        .country_modifiers
        .get("KOR")
        .unwrap()
        .iter()
        .find(|modifier| modifier.id == "inward_focus_modifier")
        .unwrap()
        .expires_on;
    assert_eq!(inward_inactive, None);
    assert!(
        korea
            .country_modifier_breakdown("KOR", K::CoreCreationCost)
            .unwrap()
            .entries
            .iter()
            .any(|entry| {
                entry.source
                    == ModifierSource::TimedModifier {
                        id: "inward_focus_modifier".into(),
                    }
                    && entry.value == ModifierValue::Permille(330)
            })
    );
    assert_eq!(
        sink.drain().map(|event| event.kind).collect::<Vec<_>>(),
        vec![EventKind::GovernmentInteractionUsed {
            country: "KOR".into(),
            mechanic_id: "perfectionism_mechanic".into(),
            interaction_id: "inward_focus".into(),
        }]
    );
    let outward_blocked = korea
        .quote_government_interaction(
            "KOR",
            "perfectionism_mechanic",
            "outward_focus",
            start,
            humans,
        )
        .unwrap();
    assert_eq!(outward_blocked.block, Some(MechanicBlock::Cooldown));
    assert_eq!(outward_blocked.ready_on, Some(ready_one));
    assert_eq!(outward_blocked.expected.as_ref().unwrap().serial, 1);
    let revision = korea.change_log().revision;
    let blocked = korea
        .execute(
            Command::UseGovernmentInteraction {
                country: "KOR".into(),
                mechanic_id: "perfectionism_mechanic".into(),
                interaction_id: "outward_focus".into(),
                expected: outward_blocked.expected.unwrap(),
            },
            start,
        )
        .unwrap_err();
    assert_eq!(blocked.error_code(), "mechanic.cooldown");
    assert_eq!(korea.change_log().revision, revision);
    assert_eq!(focus_modifiers(&korea), ["inward_focus_modifier"]);

    let outward = korea
        .quote_government_interaction(
            "KOR",
            "perfectionism_mechanic",
            "outward_focus",
            ready_one,
            humans,
        )
        .unwrap();
    assert!(outward.available, "{outward:?}");
    let mut sink = EventSink::for_commit();
    let outcome = korea
        .execute_with_events(
            Command::UseGovernmentInteraction {
                country: "KOR".into(),
                mechanic_id: "perfectionism_mechanic".into(),
                interaction_id: "outward_focus".into(),
                expected: outward.expected.unwrap(),
            },
            ready_one,
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    let ready_two = ready_one.checked_add_months(240).unwrap();
    assert_eq!(
        korea
            .country("KOR")
            .unwrap()
            .government_mechanics()
            .cooldown("perfectionism_mechanic"),
        Some(ready_two)
    );
    assert_eq!(focus_modifiers(&korea), ["outward_focus_modifier"]);
    assert!(no_focus_left(&korea));
    assert_eq!(
        declaration(&korea, ready_one).war_exhaustion_milli,
        before_focus.war_exhaustion_milli
    );
    let outward_def = &korea.script_catalog().modifiers["outward_focus_modifier"];
    let (outward_key, outward_value) = outward_def.values.iter().next().unwrap();
    assert!(
        korea
            .country_modifier_breakdown("KOR", *outward_key)
            .unwrap()
            .entries
            .iter()
            .any(|entry| {
                entry.source
                    == ModifierSource::TimedModifier {
                        id: "outward_focus_modifier".into(),
                    }
                    && entry.value == *outward_value
            })
    );
    assert_eq!(sink.drain().count(), 1);
    let after_outward = ready_one.checked_add_months(1).unwrap();
    let expansion_blocked = korea
        .quote_government_interaction(
            "KOR",
            "perfectionism_mechanic",
            "expansion_focus",
            after_outward,
            humans,
        )
        .unwrap();
    assert_eq!(expansion_blocked.block, Some(MechanicBlock::Cooldown));
    assert_eq!(expansion_blocked.ready_on, Some(ready_two));

    let expansion = korea
        .quote_government_interaction(
            "KOR",
            "perfectionism_mechanic",
            "expansion_focus",
            ready_two,
            humans,
        )
        .unwrap();
    assert!(expansion.available, "{expansion:?}");
    let mut sink = EventSink::for_commit();
    let outcome = korea
        .execute_with_events(
            Command::UseGovernmentInteraction {
                country: "KOR".into(),
                mechanic_id: "perfectionism_mechanic".into(),
                interaction_id: "expansion_focus".into(),
                expected: expansion.expected.unwrap(),
            },
            ready_two,
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    let ready_three = ready_two.checked_add_months(240).unwrap();
    assert_eq!(
        korea
            .country("KOR")
            .unwrap()
            .government_mechanics()
            .cooldown("perfectionism_mechanic"),
        Some(ready_three)
    );
    assert_eq!(focus_modifiers(&korea), ["expansion_focus_modifier"]);
    assert!(no_focus_left(&korea));
    let expansion_def = &korea.script_catalog().modifiers["expansion_focus_modifier"];
    let (expansion_key, expansion_value) = expansion_def.values.iter().next().unwrap();
    assert!(
        korea
            .country_modifier_breakdown("KOR", *expansion_key)
            .unwrap()
            .entries
            .iter()
            .any(|entry| {
                entry.source
                    == ModifierSource::TimedModifier {
                        id: "expansion_focus_modifier".into(),
                    }
                    && entry.value == *expansion_value
            })
    );
    assert_eq!(
        sink.drain().map(|event| event.kind).collect::<Vec<_>>(),
        vec![EventKind::GovernmentInteractionUsed {
            country: "KOR".into(),
            mechanic_id: "perfectionism_mechanic".into(),
            interaction_id: "expansion_focus".into(),
        }]
    );
    assert_eq!(
        korea
            .country("KOR")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        3
    );
    let circle_back = korea
        .quote_government_interaction(
            "KOR",
            "perfectionism_mechanic",
            "inward_focus",
            ready_two.checked_add_months(1).unwrap(),
            humans,
        )
        .unwrap();
    assert_eq!(circle_back.block, Some(MechanicBlock::Cooldown));
    assert_eq!(circle_back.ready_on, Some(ready_three));

    // 伊克塔：零费用无声明扣款、显式共享令牌与 20 年冷却，真实持久修正生效。
    let mut iqta = base.clone();
    for tag in ["ADE", "TIM"] {
        let development: u64 = base
            .country_tags()
            .filter(|subject| {
                base.diplomacy()
                    .subject(subject)
                    .is_some_and(|tie| tie.overlord == tag)
            })
            .flat_map(|subject| base.owned_land_provinces(subject))
            .map(|id| base.province(id).unwrap().development.total().unwrap())
            .sum();
        assert_eq!(development == 0, tag == "ADE");
        for (id, key, rate) in [
            ("efficient_tax_farming", K::GlobalTaxModifier, 150),
            ("land_acquisition", K::CoreCreationCost, -50),
        ] {
            let mut w = base.clone();
            let quote = w
                .quote_government_interaction(tag, "iqta_mechanic", id, start, humans)
                .unwrap();
            assert!(quote.available && quote.supported, "{quote:?}");
            let expected = quote.expected.unwrap();
            let subject = expected.subject_reward.as_ref().unwrap();
            assert_eq!(subject.development, development as i64);
            let reward = subject.reward.as_ref().unwrap();
            let cash = if rate > 0 { development * 2 } else { 0 };
            let men = if rate < 0 { development * 50 } else { 0 };
            assert_eq!(
                (reward.ducats_milli, reward.manpower),
                ((cash * 1000) as i64, men as i64)
            );
            let command = Command::UseGovernmentInteraction {
                country: tag.into(),
                mechanic_id: "iqta_mechanic".into(),
                interaction_id: id.into(),
                expected,
            };
            assert_eq!(
                w.execute(command.clone(), start).unwrap(),
                CommandOutcome::Applied
            );
            assert!(w.execute(command, start).is_err());
            let treasury = |state: &World| state.country(tag).unwrap().finances.treasury();
            assert_eq!(
                treasury(&w) - treasury(&base),
                augustus_core::Money::from(cash)
            );
            assert_eq!(
                w.country_manpower(tag).unwrap().available,
                base.country_manpower(tag).unwrap().available + men
            );
            let name = format!("{id}_modifier");
            let until = start.checked_add_days(7300);
            assert_eq!(w.government_cooldown(tag, "iqta_mechanic", start), until);
            assert_eq!(
                w.script_state().country_modifiers[tag]
                    .iter()
                    .filter(|m| m.id == name && m.expires_on == until)
                    .count(),
                1
            );
            assert_eq!(
                w.country_modifier_breakdown(tag, key)
                    .unwrap()
                    .entries
                    .iter()
                    .filter(|entry| entry.source
                        == ModifierSource::TimedModifier { id: name.clone() }
                        && entry.value == ModifierValue::Permille(rate))
                    .count(),
                1
            );
            assert_eq!(
                w.quote_government_interaction(
                    tag,
                    "iqta_mechanic",
                    "lenient_taxation",
                    start,
                    humans
                )
                .unwrap()
                .block,
                Some(MechanicBlock::Cooldown)
            );
        }
    }
    let quote = iqta
        .quote_government_interaction("ADE", "iqta_mechanic", "lenient_taxation", start, humans)
        .unwrap();
    assert!(quote.available, "{quote:?}");
    assert_eq!(quote.cost_type, None);
    assert_eq!(quote.cost_milli, None);
    assert_eq!(quote.cooldown_years, Some(20));
    assert_eq!(quote.expected.as_ref().unwrap().token, "iqta_mechanic");
    assert_eq!(
        quote.expected.as_ref().unwrap().payment,
        InteractionPaymentExpectation::None
    );
    assert_eq!(
        quote.effect_keys,
        ["add_country_modifier", "add_adm_power", "add_stability"]
    );
    let mut sink = EventSink::for_commit();
    let outcome = iqta
        .execute_with_events(
            Command::UseGovernmentInteraction {
                country: "ADE".into(),
                mechanic_id: "iqta_mechanic".into(),
                interaction_id: "lenient_taxation".into(),
                expected: quote.expected.unwrap(),
            },
            start,
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    let iqta_ready = start.checked_add_months(240).unwrap();
    assert_eq!(
        iqta.country("ADE")
            .unwrap()
            .government_mechanics()
            .cooldown("iqta_mechanic"),
        Some(iqta_ready)
    );
    assert_eq!(
        iqta.country("ADE")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    let lenient_row = &iqta.script_state().country_modifiers["ADE"];
    assert_eq!(
        lenient_row
            .iter()
            .filter(|modifier| modifier.id == "lenient_taxation_modifier")
            .count(),
        1
    );
    assert_eq!(
        lenient_row
            .iter()
            .find(|modifier| modifier.id == "lenient_taxation_modifier")
            .unwrap()
            .expires_on,
        Some(start.checked_add_days(7300).unwrap())
    );
    assert_eq!(
        sink.drain().map(|event| event.kind).collect::<Vec<_>>(),
        vec![EventKind::GovernmentInteractionUsed {
            country: "ADE".into(),
            mechanic_id: "iqta_mechanic".into(),
            interaction_id: "lenient_taxation".into(),
        }]
    );
    let cooling = iqta
        .quote_government_interaction("ADE", "iqta_mechanic", "lenient_taxation", start, humans)
        .unwrap();
    assert_eq!(cooling.block, Some(MechanicBlock::Cooldown));
    assert_eq!(cooling.ready_on, Some(iqta_ready));
    let revision = iqta.change_log().revision;
    let error = iqta
        .execute(
            Command::UseGovernmentInteraction {
                country: "ADE".into(),
                mechanic_id: "iqta_mechanic".into(),
                interaction_id: "lenient_taxation".into(),
                expected: cooling.expected.unwrap(),
            },
            start,
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.cooldown");
    assert_eq!(iqta.change_log().revision, revision);
    assert_eq!(
        iqta.script_state().country_modifiers["ADE"]
            .iter()
            .filter(|modifier| modifier.id == "lenient_taxation_modifier")
            .count(),
        1
    );
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_eu4_faith_resource_declarations_and_deferred_catalogs() {
    use augustus_core::FaithSupportStatus;
    let root = std::env::var_os("EU4_GAME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"D:\Home\EU4\eu4-runtime"));
    assert!(
        root.join("common/religions").is_dir(),
        "missing EU4 runtime at {}",
        root.display()
    );
    let (catalog, diagnostics) = crate::compile_script_catalog(&ContentStack::single_base(&root));
    let rules = &catalog.faith_rules;
    let report = &catalog.faith_report;
    let mut out = String::new();
    use std::fmt::Write as _;
    let _ = writeln!(
        out,
        "counts groups={} religions={} focus_decl={} foci={} static_segments={} income_sources={} deferred_catalogs={} deferred_entries={} references={}",
        report.counts.groups,
        report.counts.religions,
        report.counts.focus_declarations,
        report.counts.foci,
        report.counts.static_segments,
        report.counts.income_sources,
        report.counts.deferred_catalogs,
        report.counts.deferred_entries,
        report.counts.references,
    );
    for (id, group) in &rules.groups {
        let _ = writeln!(
            out,
            "group {id}: defender={:?} harmonized={:?} abilities={:?} schools={} invalid={:?} nested={:?}",
            group.defender_of_faith,
            group.harmonized_modifier,
            group.special_abilities,
            group.religious_schools.len(),
            group.invalid_keys,
            group.nested_blocks,
        );
    }
    for (id, feature) in &rules.features {
        let resource = feature
            .active_resource()
            .map(|kind| kind.as_str())
            .unwrap_or("-");
        let _ = writeln!(
            out,
            "religion {id} group={} resource={} switches={:?} flavor={:?} support={:?} script={:?} aspects={} blessings={} allowed={} center={} deferred={:?} unknown={:?}",
            feature.group,
            resource,
            feature.switches.values().collect::<Vec<_>>(),
            feature.church_flavor,
            feature.support.status,
            feature.script_support.status,
            feature.aspects.len(),
            feature.blessings.len(),
            feature.allowed_conversion.len(),
            feature.allowed_center_conversion.len(),
            feature.deferred_keys,
            feature.unknown_keys,
        );
        if feature.support.status != FaithSupportStatus::Supported {
            for gap in &feature.support.gaps {
                let _ = writeln!(out, "  support-gap {:?} key={:?}", gap.code, gap.key);
            }
        }
    }
    for (id, focus) in &rules.foci {
        let _ = writeln!(
            out,
            "focus {id}: cost={:?} status={:?} effects={:?} unsupported={:?} invalid={:?} trigger_empty={} potential_false={}",
            focus.cost_micro,
            focus.support.status,
            focus
                .effect_modifiers
                .iter()
                .map(|(key, value)| format!("{key:?}={value:?}"))
                .collect::<Vec<_>>(),
            focus.unsupported_effect_keys,
            focus.invalid_effect_keys,
            focus.trigger_empty,
            focus.potential_false,
        );
        for gap in &focus.blocking {
            let _ = writeln!(out, "  blocking {:?} key={:?}", gap.code, gap.key);
        }
    }
    for param in &report.params {
        let _ = writeln!(
            out,
            "param {}.{} = {:?} [{:?}] {}",
            param.section, param.key, param.value_micro, param.state, param.path
        );
    }
    for (id, income) in &rules.static_income {
        let _ = writeln!(
            out,
            "income {id}: condition={:?} values={:?} support={:?}",
            income.condition, income.values, income.support.status
        );
    }
    for (id, passive) in &rules.passive {
        let _ = writeln!(
            out,
            "passive {id}: declared={} mods={} unsupported={:?} invalid={:?} support={:?}",
            passive.declared,
            passive.modifiers.len(),
            passive.unsupported_keys,
            passive.invalid_keys,
            passive.support.status
        );
    }
    for deferred in &report.deferred {
        let _ = writeln!(
            out,
            "deferred {} [{}]: files={} entries={} pending={:?} refs={} missing={:?} gaps={:?}",
            deferred.title,
            deferred.directory,
            deferred.files.len(),
            deferred.entry_count,
            deferred.pending_fields,
            deferred.references.len(),
            deferred.missing_references,
            deferred
                .gaps
                .iter()
                .map(|gap| (&gap.code, &gap.key))
                .collect::<Vec<_>>(),
        );
    }
    let _ = writeln!(
        out,
        "gap_codes={:?}\nblocked_scopes={}\noverrides={}\nreport_gaps={}\ndiagnostics={}",
        report.gap_codes,
        report.blocked.len(),
        report.overrides.len(),
        report.gaps.len(),
        diagnostics.len(),
    );
    let probe_path = std::env::temp_dir().join("augustus_faith_resource_probe.txt");
    std::fs::write(&probe_path, &out).unwrap();
    println!("faith probe written to {}", probe_path.display());
    println!(
        "groups={} religions={} foci={} deferred={:?}",
        rules.groups.len(),
        rules.features.len(),
        rules.foci.len(),
        report
            .deferred
            .iter()
            .map(|c| (c.title.as_str(), c.entry_count))
            .collect::<Vec<_>>()
    );
    assert_eq!(rules.groups.len(), 7);
    assert_eq!(rules.features.len(), 28);
    assert_eq!(rules.foci.len(), 8);
    assert_eq!(report.counts.focus_declarations, 8);
    let deferred = |title: &str| {
        report
            .deferred
            .iter()
            .find(|catalog| catalog.title == title)
            .unwrap_or_else(|| panic!("missing deferred catalog {title}"))
    };
    for (title, count) in [
        ("church_aspects", 56),
        ("personal_deities", 13),
        ("defender_of_faith", 5),
        ("holy_orders", 28),
        ("fetishist_cults", 30),
        ("isolationism", 5),
        ("religious_reforms", 3),
        ("religious_conversions", 9),
    ] {
        assert_eq!(deferred(title).entry_count, count, "{title}");
    }
    let aspects = deferred("church_aspects");
    assert!(aspects.missing_references.is_empty());
    assert_eq!(aspects.references.len(), 56);
    for (file, expected_count, cost_counts) in [
        (
            "00_church_aspects.txt",
            16,
            Some((16usize, 0usize, 0usize, 0usize, 0usize)),
        ),
        ("01_coptic_blessings.txt", 5, None),
        ("02_anglican_aspects.txt", 10, Some((7, 2, 1, 0, 0))),
        ("03_hussite_aspects.txt", 11, Some((10, 1, 0, 0, 0))),
        ("04_zoroastrian_blessings.txt", 5, None),
        ("05_judaism_aspects.txt", 9, Some((9, 0, 0, 0, 0))),
    ] {
        let entries: Vec<_> = aspects
            .entries
            .iter()
            .filter(|entry| entry.file.ends_with(file))
            .collect();
        assert_eq!(entries.len(), expected_count, "{file}");
        if let Some((c100, c200, c50, c_other, c_missing)) = cost_counts {
            let mut counts = [0usize; 5];
            for entry in &entries {
                match entry.scalars.get("cost").map(String::as_str) {
                    Some("100") => counts[0] += 1,
                    Some("200") => counts[1] += 1,
                    Some("50") => counts[2] += 1,
                    Some(_) => counts[3] += 1,
                    None => counts[4] += 1,
                }
            }
            assert_eq!(counts, [c100, c200, c50, c_other, c_missing], "{file}");
        } else {
            assert!(
                entries
                    .iter()
                    .all(|entry| !entry.scalars.contains_key("cost")),
                "{file}"
            );
        }
        let has = |entry: &augustus_core::FaithDeferredEntry, field: &str| {
            entry.fields.iter().any(|name| name == field)
        };
        match file {
            "00_church_aspects.txt" => {
                assert!(entries.iter().all(|entry| has(entry, "cost")
                    && has(entry, "effect")
                    && has(entry, "modifier")));
            }
            "01_coptic_blessings.txt" | "04_zoroastrian_blessings.txt" => {
                assert!(entries.iter().all(|entry| !has(entry, "cost")
                    && has(entry, "modifier")
                    && !has(entry, "effect")));
            }
            "02_anglican_aspects.txt" => {
                assert!(
                    entries
                        .iter()
                        .all(|entry| has(entry, "effect") && !has(entry, "modifier"))
                );
            }
            "03_hussite_aspects.txt" => {
                assert!(
                    entries
                        .iter()
                        .all(|entry| has(entry, "effect") && has(entry, "modifier"))
                );
            }
            "05_judaism_aspects.txt" => {
                assert!(entries.iter().all(|entry| has(entry, "modifier")));
                assert_eq!(
                    entries.iter().filter(|entry| has(entry, "effect")).count(),
                    3
                );
            }
            _ => {}
        }
    }
    let defenders = deferred("defender_of_faith");
    assert!(defenders.gaps.is_empty());
    assert_eq!(defenders.references.len(), 4);
    for (id, from, to) in [
        ("defender_of_faith_1", None, Some("5")),
        ("defender_of_faith_2", Some("5"), Some("10")),
        ("defender_of_faith_3", Some("10"), Some("20")),
        ("defender_of_faith_4", Some("20"), Some("50")),
        ("defender_of_faith_5", Some("50"), None),
    ] {
        let entry = defenders
            .entries
            .iter()
            .find(|entry| entry.id == id)
            .unwrap();
        assert_eq!(
            entry.scalars.get("range_from").map(String::as_str),
            from,
            "{id}"
        );
        assert_eq!(
            entry.scalars.get("range_to").map(String::as_str),
            to,
            "{id}"
        );
    }
    let orders = deferred("holy_orders");
    assert_eq!(orders.references.len(), 3);
    assert!(orders.pending_fields.contains("cost_type"));
    assert!(orders.pending_fields.contains("per_province_effect"));
    assert!(
        orders
            .pending_fields
            .contains("per_province_abandon_effect")
    );
    let deities = deferred("personal_deities");
    assert_eq!(deities.files.len(), 2);
    if let (Some(first_file), Some(second_file)) = (deities.files.first(), deities.files.get(1)) {
        let first_count = deities
            .entries
            .iter()
            .filter(|entry| entry.file == *first_file)
            .count();
        let second_count = deities
            .entries
            .iter()
            .filter(|entry| entry.file == *second_file)
            .count();
        let mut counts = [first_count, second_count];
        counts.sort_unstable();
        assert_eq!(counts, [6, 7]);
    }
    let buddha = deities
        .entries
        .iter()
        .find(|entry| entry.id == "buddha")
        .unwrap();
    assert!(buddha.fields.contains(&"potential".to_owned()));
    assert!(buddha.fields.contains(&"effect".to_owned()));
    assert!(buddha.fields.contains(&"removed_effect".to_owned()));
    assert!(buddha.references.iter().any(|target| target == "hinduism"));
    let odin = deities
        .entries
        .iter()
        .find(|entry| entry.id == "odin")
        .unwrap();
    assert!(odin.scalars.contains_key("legitimacy"));
    assert!(odin.scalars.contains_key("core_creation"));
    let cults = deferred("fetishist_cults");
    assert_eq!(cults.files.len(), 2);
    let mut cult_counts: Vec<usize> = cults
        .files
        .iter()
        .map(|file| {
            cults
                .entries
                .iter()
                .filter(|entry| entry.file == *file)
                .count()
        })
        .collect();
    cult_counts.sort_unstable();
    assert_eq!(cult_counts, [13, 17]);
    let reforms = deferred("religious_reforms");
    for id in ["nahuatl_reforms", "inti_reforms", "mesoamerican_reforms"] {
        assert!(reforms.entries.iter().any(|entry| entry.id == id), "{id}");
    }
    let isolationism = deferred("isolationism");
    let isolation_values: Vec<_> = isolationism
        .entries
        .iter()
        .filter_map(|entry| entry.scalars.get("isolation_value").map(String::as_str))
        .collect();
    assert_eq!(isolation_values, ["0", "1", "2", "3", "4"]);
    let conversions = deferred("religious_conversions");
    for id in [
        "propagate_religion_policy",
        "protestant_center_of_reformation",
        "catholic_center_of_reformation",
    ] {
        assert!(
            conversions.entries.iter().any(|entry| entry.id == id),
            "{id}"
        );
    }

    // 组元数据。
    let christian = rules.group("christian").unwrap();
    assert_eq!(christian.defender_of_faith, Some(true));
    assert_eq!(
        christian.harmonized_modifier.as_deref(),
        Some("harmonized_christian")
    );
    assert!(christian.invalid_keys.is_empty());
    let eastern = rules.group("eastern").unwrap();
    assert_eq!(eastern.defender_of_faith, None);
    assert_eq!(eastern.harmonized_modifier, None);
    assert!(eastern.nested_blocks.is_empty());
    assert_eq!(rules.group("muslim").unwrap().religious_schools.len(), 7);
    for group_id in ["christian", "muslim", "jewish_group", "zoroastrian_group"] {
        assert_eq!(
            rules.group(group_id).unwrap().defender_of_faith,
            Some(true),
            "{group_id}"
        );
    }
    for group_id in ["eastern", "dharmic", "pagan"] {
        assert_eq!(
            rules.group(group_id).unwrap().defender_of_faith,
            None,
            "{group_id}"
        );
    }

    // 四开关逐 ID：3 虔诚、3 业力、1 和谐度、1 热忱。
    let mut switch_yes = std::collections::BTreeMap::new();
    for feature in rules.features.values() {
        for kind in [
            augustus_core::FaithResourceKind::Piety,
            augustus_core::FaithResourceKind::Karma,
            augustus_core::FaithResourceKind::Harmony,
            augustus_core::FaithResourceKind::Fervor,
        ] {
            if feature.switch_state(kind) == augustus_core::FaithSwitchState::Yes {
                *switch_yes.entry(kind).or_insert(0usize) += 1;
            }
        }
        assert!(
            feature.unknown_keys.is_empty(),
            "{:?}",
            feature.unknown_keys
        );
    }
    assert_eq!(
        switch_yes.get(&augustus_core::FaithResourceKind::Piety),
        Some(&3)
    );
    assert_eq!(
        switch_yes.get(&augustus_core::FaithResourceKind::Karma),
        Some(&3)
    );
    assert_eq!(
        switch_yes.get(&augustus_core::FaithResourceKind::Harmony),
        Some(&1)
    );
    assert_eq!(
        switch_yes.get(&augustus_core::FaithResourceKind::Fervor),
        Some(&1)
    );
    for id in ["sunni", "shiite", "ibadi"] {
        assert_eq!(
            rules.feature(id).unwrap().active_resource(),
            Some(augustus_core::FaithResourceKind::Piety),
            "{id}"
        );
    }
    for id in ["buddhism", "vajrayana", "mahayana"] {
        assert_eq!(
            rules.feature(id).unwrap().active_resource(),
            Some(augustus_core::FaithResourceKind::Karma),
            "{id}"
        );
    }
    assert_eq!(
        rules.feature("confucianism").unwrap().active_resource(),
        Some(augustus_core::FaithResourceKind::Harmony)
    );
    assert_eq!(
        rules.feature("reformed").unwrap().active_resource(),
        Some(augustus_core::FaithResourceKind::Fervor)
    );
    for id in [
        "animism",
        "buddhism",
        "vajrayana",
        "mahayana",
        "catholic",
        "sunni",
        "shiite",
        "ibadi",
    ] {
        assert_eq!(
            rules.feature(id).unwrap().support.status,
            FaithSupportStatus::Supported,
            "{id}"
        );
    }
    for id in ["confucianism", "reformed"] {
        assert_eq!(
            rules.feature(id).unwrap().support.status,
            FaithSupportStatus::Partial,
            "{id}"
        );
    }
    for id in [
        "anglican",
        "hussite",
        "protestant",
        "jewish",
        "orthodox",
        "coptic",
        "shinto",
        "hinduism",
        "norse_pagan_reformed",
        "sikhism",
        "shamanism",
        "totemism",
        "inti",
        "nahuatl",
        "mesoamerican_religion",
        "dreamtime",
        "tengri_pagan_reformed",
        "zoroastrian",
    ] {
        assert_eq!(
            rules.feature(id).unwrap().support.status,
            FaithSupportStatus::Deferred,
            "{id}"
        );
    }
    assert_eq!(
        rules.feature("protestant").unwrap().church_flavor,
        Some(augustus_core::ChurchFlavor::Protestant)
    );
    assert_eq!(rules.feature("anglican").unwrap().aspects.len(), 10);
    assert_eq!(rules.feature("hussite").unwrap().aspects.len(), 11);
    assert_eq!(rules.feature("protestant").unwrap().aspects.len(), 16);
    assert_eq!(rules.feature("jewish").unwrap().aspects.len(), 9);
    assert_eq!(rules.feature("coptic").unwrap().blessings.len(), 5);
    assert_eq!(rules.feature("zoroastrian").unwrap().blessings.len(), 5);

    // 静态参数与收入/被动分量。
    assert_eq!(rules.params.piety.cost_micro, Some(500_000));
    assert_eq!(rules.params.piety.abs_threshold_micro, Some(750_000));
    assert_eq!(rules.params.karma.too_low_micro, Some(-33_000_000));
    assert_eq!(rules.params.karma.too_high_micro, Some(33_000_000));
    assert_eq!(
        rules.params.karma.restore_on_ruler_death_micro,
        Some(25_000_000)
    );
    assert_eq!(rules.params.harmony.default_micro, Some(50_000_000));
    assert_eq!(rules.params.harmony.yearly_increase_micro, Some(250_000));
    assert_eq!(
        rules.params.harmony.yearly_increase_when_harmonizing_micro,
        Some(-3_250_000)
    );
    assert_eq!(
        rules.params.harmony.min_harmonize_development_micro,
        Some(20_000_000)
    );
    assert_eq!(
        rules.params.harmony.yearly_harmonization_progress_micro,
        Some(30_000)
    );
    assert_eq!(rules.params.fervor.max_micro, Some(100_000_000));
    for param in &report.params {
        if param.key != "KARMA_TIERS" {
            assert_eq!(
                param.state,
                augustus_core::FaithParamState::Valid,
                "{}",
                param.key
            );
        }
    }
    assert_eq!(rules.static_income.len(), 9);
    for segment in [
        "base_values",
        "positive_stability",
        "negative_stability",
        "peace",
        "bankruptcy",
        "prestige",
        "religious_unity",
    ] {
        assert_eq!(
            rules.static_income[segment].support.status,
            FaithSupportStatus::Supported,
            "{segment}"
        );
    }
    assert_eq!(
        rules.static_income["devotion"].support.status,
        FaithSupportStatus::Supported
    );
    {
        let segment = "defender_of_faith";
        let income = &rules.static_income[segment];
        assert_eq!(
            income.support.status,
            FaithSupportStatus::Deferred,
            "{segment}"
        );
        assert!(
            income
                .support
                .has_code(augustus_core::FaithSupportGapCode::DeferredSource)
        );
    }
    for (segment, key) in [
        (
            "positive_piety",
            augustus_core::ModifierKey::PietyDhimmiLoyaltyModifier,
        ),
        (
            "negative_piety",
            augustus_core::ModifierKey::PietyChurchLoyaltyModifier,
        ),
    ] {
        let passive = &rules.passive[segment];
        assert_eq!(passive.support.status, FaithSupportStatus::Supported);
        assert!(
            passive
                .modifiers
                .contains(&(key, augustus_core::ModifierValue::Permille(-100)))
        );
    }
    assert_eq!(
        rules.passive["karma_just_right"].support.status,
        FaithSupportStatus::Supported
    );
    assert_eq!(
        rules.passive["high_harmony"].support.status,
        FaithSupportStatus::Partial
    );
    assert_eq!(
        rules.passive["fervor"].support.status,
        FaithSupportStatus::Supported
    );
    assert!(rules.passive["church_power"].declared);
    assert!(rules.passive["church_power"].modifiers.is_empty());
    assert_eq!(
        rules.passive["church_power"].support.status,
        FaithSupportStatus::Supported
    );

    for id in [
        "fervor_war",
        "fervor_war_buffed",
        "fervor_trade",
        "fervor_stability",
        "fervor_diplomacy",
        "fervor_trade_buffed",
        "fervor_stability_buffed",
        "fervor_diplomacy_buffed",
    ] {
        let focus = rules.focus(id).unwrap();
        assert_eq!(focus.cost(), Some(8_000_000), "{id}");
        assert!(focus.is_action_supported(), "{id}: {:?}", focus.support);
        assert!(focus.trigger_empty && focus.trigger_declared, "{id}");
        assert!(!focus.potential_false, "{id}");
    }
    for (id, rate) in [
        ("fervor_diplomacy", -250),
        ("fervor_diplomacy_buffed", -375),
    ] {
        let focus = rules.focus(id).unwrap();
        assert_eq!(focus.effect_modifiers.len(), 3, "{id}");
        assert!(focus.effect_modifiers.contains(&(
            augustus_core::ModifierKey::SpyActionCostModifier,
            augustus_core::ModifierValue::Permille(rate),
        )));
    }
    for id in ["fervor_war", "fervor_war_buffed"] {
        let focus = rules.focus(id).unwrap();
        assert_eq!(focus.effect_modifiers.len(), 3, "{id}");
        assert!(focus.unsupported_effect_keys.is_empty(), "{id}");
        assert!(focus.blocking.is_empty(), "{id}");
        assert!(
            focus
                .effect_modifiers
                .iter()
                .any(|(key, _)| *key == ModifierKey::MoraleDamage),
            "{id}"
        );
    }
    assert_eq!(
        rules.focus("fervor_trade").unwrap().effect_modifiers.len(),
        3
    );
    assert_eq!(
        rules
            .focus("fervor_stability")
            .unwrap()
            .effect_modifiers
            .len(),
        3
    );
}

fn overlay_stack(files: &[(&str, &str)]) -> (ContentStack, tempfile::TempDir) {
    let overlay = tempfile::tempdir().unwrap();
    for (relative, text) in files {
        let file = overlay.path().join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:faith".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    (ContentStack::from_layers(layers), overlay)
}

fn layered_declaration_catalog(
    layers: &[&[(&str, &str)]],
) -> (augustus_core::script::ScriptCatalog, Vec<ScriptDiagnostic>) {
    let mut dirs = Vec::new();
    for files in layers {
        let dir = tempfile::tempdir().unwrap();
        for (relative, text) in files.iter() {
            let file = dir.path().join(relative);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        dirs.push(dir);
    }
    let mut stack_layers = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .layers()
    .to_vec();
    for (index, dir) in dirs.iter().enumerate() {
        stack_layers.push(ContentLayer {
            id: format!("mod:layer{index}"),
            kind: LayerKind::Mod,
            source: MountSource::Directory(dir.path().into()),
            replace_paths: vec![],
        });
    }
    crate::compile_script_catalog(&ContentStack::from_layers(stack_layers))
}

const FAITH_TEST_DEFINES: &str = r#"
NDefines = {
    NCountry = {
        MAX_FERVOR = 100.0,
        PIETY_PERCENTAGE_AT_NEW_RULER = 0.5,
        PIETY_INCREASE_AT_GOOD_WAR = 0.1,
        PIETY_DECREASE_AT_BAD_WAR = -0.1,
    },
    NReligion = {
        PIETY_CORRUPTION = -2,
        PIETY_MANPOWER = 2.0,
        PIETY_COST = 0.5,
        PIETY_ABS_THRESHOLD = 0.75,
        PIETY_ACTION_COOLDOWN = 5,
        KARMA_FOR_CONVERSION = 0.1,
        KARMA_FOR_OFFENSIVE_WAR = -10,
        KARMA_FOR_HONORING_CTA = 25,
        KARMA_PER_RELEASED_PROVINCE = 1,
        KARMA_PER_TAKEN_PROVINCE = -1,
        KARMA_TOO_HIGH = 33,
        KARMA_TOO_LOW = -33,
        KARMA_JUST_RIGHT_HIGH = 33,
        KARMA_JUST_RIGHT_LOW = -33,
        KARMA_RESTORE_ON_RULER_DEATH = 25,
        STARTING_HARMONY = 50.0,
        YEARLY_HARMONY_INCREASE = 0.25,
        HARMONY_LOSS_PER_DEV_CONVERTED = 1.0,
        YEARLY_HARMONY_INCREASE_WHEN_HARMONIZING = -3.25,
        MIN_HARMONIZE_DEVELOPMENT = 20,
        YEARLY_HARMONIZATION_PROGRESS = 0.03,
    },
}
"#;

const FAITH_TEST_EMPTY_STATIC: &str = r#"
positive_piety = {}
negative_piety = {}
karma = {}
positive_karma = {}
negative_karma = {}
karma_just_right = {}
karma_too_high = {}
karma_too_low = {}
high_harmony = {}
low_harmony = {}
fervor = {}
church_power = {}
papal_influence = {}
"#;

#[test]
fn faith_switches_groups_and_duplicate_declarations_replace_whole_items() {
    use augustus_core::{
        FaithDeclarationKind, FaithResourceKind, FaithSupportGapCode, FaithSupportStatus,
        FaithSwitchState, script::TriggerExpr,
    };
    let files = [
        ("common/defines.lua", FAITH_TEST_DEFINES),
        (
            "common/static_modifiers/00_faith.txt",
            FAITH_TEST_EMPTY_STATIC,
        ),
        (
            "common/religions/00_alpha.txt",
            r#"
alpha = {
    defender_of_faith = yes
    harmonized_modifier = alpha_harmonized
    center_of_religion = 7
    flag_emblem_index_range = { 1 9 }
    religious_schools = { alpha_school beta_school }
    faith_missing = { icon = 1 color = { 1 2 3 } aspects_name = ALPHA_ASPECTS }
    faith_no = { icon = 2 uses_piety = no }
    faith_piety = { icon = 3 uses_piety = yes aspects = { aspect_one aspect_two } allowed_conversion = { faith_karma } on_convert = { add_prestige = 5 } will_get_center = {} }
    faith_karma = { icon = 4 uses_karma = yes }
    faith_bad = { icon = 5 uses_piety = maybe mystery = { deep = { key = 1 } } }
    faith_multi = { icon = 6 uses_piety = yes uses_karma = yes }
    faith_cross = { icon = 7 uses_harmony = yes }
    faith_replace = { icon = 8 uses_piety = yes on_convert = { add_prestige = 10 } }
}
beta = {
    defender_of_faith = no
    faith_cross = { icon = 7 uses_harmony = no }
    faith_beta = { icon = 9 uses_harmony = yes }
}
gamma = { faith_gamma = { icon = 11 } }
"#,
        ),
        (
            "common/religions/01_override.txt",
            r#"
alpha = {
    defender_of_faith = no
    center_of_religion = 99
    faith_added = { icon = 10 fervor = yes }
}
alpha = {
    faith_replace = { icon = 8 uses_karma = yes }
}
"#,
        ),
    ];
    let (catalog, diagnostics) = declaration_catalog(&files, &[]);
    let rules = &catalog.faith_rules;
    let report = &catalog.faith_report;

    assert_eq!(rules.groups.len(), 3);
    let alpha = rules.group("alpha").unwrap();
    assert_eq!(alpha.defender_of_faith, Some(false));
    assert_eq!(
        alpha.harmonized_modifier.as_deref(),
        Some("alpha_harmonized")
    );
    assert_eq!(alpha.center_of_religion, Some(99));
    assert_eq!(alpha.religious_schools, ["alpha_school", "beta_school"]);
    assert!(alpha.special_ability("defender_of_faith"));
    assert!(alpha.special_ability("religious_schools"));
    assert!(alpha.special_ability("flag_emblem_index_range"));
    assert!(alpha.invalid_keys.is_empty(), "{:?}", alpha.invalid_keys);
    assert_eq!(rules.group("beta").unwrap().defender_of_faith, Some(false));
    assert_eq!(rules.group("gamma").unwrap().defender_of_faith, None);

    assert_eq!(rules.features.len(), 11);
    let missing = rules.feature("faith_missing").unwrap();
    assert_eq!(
        missing.switch_state(FaithResourceKind::Piety),
        FaithSwitchState::Missing
    );
    assert_eq!(missing.active_resource(), None);
    assert_eq!(missing.support.status, FaithSupportStatus::Supported);
    assert!(missing.deferred_keys.contains(&"aspects_name".into()));
    assert!(missing.unknown_keys.is_empty());

    let no = rules.feature("faith_no").unwrap();
    assert_eq!(
        no.switch_state(FaithResourceKind::Piety),
        FaithSwitchState::No
    );
    assert_eq!(no.active_resource(), None);
    assert_eq!(no.support.status, FaithSupportStatus::Supported);

    let piety = rules.feature("faith_piety").unwrap();
    assert_eq!(
        piety.switch_state(FaithResourceKind::Piety),
        FaithSwitchState::Yes
    );
    assert_eq!(piety.active_resource(), Some(FaithResourceKind::Piety));
    assert_eq!(piety.support.status, FaithSupportStatus::Supported);
    assert_eq!(piety.aspects, ["aspect_one", "aspect_two"]);
    assert_eq!(piety.allowed_conversion, ["faith_karma"]);
    assert!(
        piety
            .on_convert
            .as_ref()
            .is_some_and(|effects| !effects.is_empty())
    );
    assert_eq!(piety.will_get_center, Some(TriggerExpr::Always(true)));
    assert_eq!(piety.script_support.status, FaithSupportStatus::Deferred);
    assert!(
        piety
            .script_support
            .has_code(FaithSupportGapCode::DeferredExecution)
    );

    let karma = rules.feature("faith_karma").unwrap();
    assert_eq!(karma.active_resource(), Some(FaithResourceKind::Karma));
    assert_eq!(karma.support.status, FaithSupportStatus::Supported);

    let bad = rules.feature("faith_bad").unwrap();
    assert_eq!(
        bad.switch_state(FaithResourceKind::Piety),
        FaithSwitchState::Invalid
    );
    assert_eq!(bad.support.status, FaithSupportStatus::Blocked);
    assert!(bad.support.has_code(FaithSupportGapCode::InvalidSwitch));
    assert!(bad.unknown_keys.contains(&"mystery".into()));
    assert!(bad.unknown_keys.contains(&"mystery.deep".into()));
    assert!(bad.unknown_keys.contains(&"mystery.deep.key".into()));
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::UnknownStatement { key, .. }
            if key == "religion.alpha.faith_bad.mystery"
    )));
    assert!(report.gaps.iter().any(|gap| {
        gap.code == FaithSupportGapCode::UnknownKey
            && gap.id == "faith_bad"
            && gap.key.as_deref() == Some("mystery")
    }));

    let multi = rules.feature("faith_multi").unwrap();
    assert_eq!(multi.support.status, FaithSupportStatus::Blocked);
    assert!(
        multi
            .support
            .has_code(FaithSupportGapCode::UnsupportedCombination)
    );
    assert!(
        multi
            .support
            .gaps
            .iter()
            .any(|gap| gap.key.as_deref() == Some("uses_piety"))
    );
    assert!(
        multi
            .support
            .gaps
            .iter()
            .any(|gap| gap.key.as_deref() == Some("uses_karma"))
    );
    assert_eq!(
        rules.feature("faith_karma").unwrap().support.status,
        FaithSupportStatus::Supported
    );

    let cross = rules.feature("faith_cross").unwrap();
    assert_eq!(cross.group, "beta");
    assert_eq!(
        cross.switch_state(FaithResourceKind::Harmony),
        FaithSwitchState::No
    );
    assert_eq!(cross.support.status, FaithSupportStatus::Blocked);
    assert!(
        cross
            .support
            .has_code(FaithSupportGapCode::CrossGroupDuplicate)
    );
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::InvalidValue { key, value, .. }
            if key == "religions.beta.faith_cross" && value.contains("multiple religion groups")
    )));

    let replaced = rules.feature("faith_replace").unwrap();
    assert_eq!(
        replaced.switch_state(FaithResourceKind::Karma),
        FaithSwitchState::Yes
    );
    assert_eq!(
        replaced.switch_state(FaithResourceKind::Piety),
        FaithSwitchState::Missing
    );
    assert_eq!(replaced.on_convert, None);

    let added = rules.feature("faith_added").unwrap();
    assert_eq!(
        added.switch_state(FaithResourceKind::Fervor),
        FaithSwitchState::Yes
    );
    assert_eq!(added.support.status, FaithSupportStatus::Supported);

    let beta_faith = rules.feature("faith_beta").unwrap();
    assert_eq!(
        beta_faith.active_resource(),
        Some(FaithResourceKind::Harmony)
    );
    assert_eq!(beta_faith.support.status, FaithSupportStatus::Supported);
    assert_eq!(
        rules.feature("faith_gamma").unwrap().support.status,
        FaithSupportStatus::Supported
    );

    let replace_override = report
        .overrides
        .iter()
        .find(|record| {
            record.kind == FaithDeclarationKind::Religion && record.id == "faith_replace"
        })
        .unwrap();
    assert_eq!(
        replace_override.previous.path,
        "common/religions/00_alpha.txt"
    );
    assert_eq!(
        replace_override.replacement.path,
        "common/religions/01_override.txt"
    );
    assert!(replace_override.cleared.contains(&"income".into()));
    assert!(replace_override.cleared.contains(&"features".into()));
    let cross_override = report
        .overrides
        .iter()
        .find(|record| record.id == "faith_cross")
        .unwrap();
    assert_eq!(cross_override.previous.subpath, "alpha.faith_cross");
    assert_eq!(cross_override.replacement.subpath, "beta.faith_cross");
    let alpha_overrides: Vec<_> = report
        .overrides
        .iter()
        .filter(|record| record.kind == FaithDeclarationKind::Group && record.id == "alpha")
        .collect();
    assert_eq!(alpha_overrides.len(), 2);
    assert_eq!(alpha_overrides[0].previous.layer, "mod:declarations");
    assert_eq!(report.counts.religion_declarations, 13);
    assert_eq!(report.counts.religions, 11);
    assert_eq!(report.counts.groups, 3);
    assert!(report.display_gaps.iter().any(|gap| {
        gap.code == FaithSupportGapCode::DeferredDisplay
            && gap.id == "faith_piety"
            && gap.key.as_deref() == Some("aspects_name")
    }));
    assert!(
        !report
            .display_gaps
            .iter()
            .any(|gap| gap.id == "faith_missing")
    );
}

#[test]
fn faith_foci_parse_costs_effects_gates_and_blocking_items() {
    use augustus_core::{ModifierKey, ModifierValue, script::TriggerExpr};
    let files = [
        ("common/defines.lua", FAITH_TEST_DEFINES),
        (
            "common/fervor/00_foci.txt",
            r#"
focus_ok = {
    cost = 3
    potential = { FROM = { NOT = { has_country_flag = buffed_fervor } } }
    trigger = {}
    effect = { global_trade_power = 0.1 trade_efficiency = 0.1 global_trade_goods_size_modifier = 0.05 }
    ai_will_do = { factor = 1 modifier = { factor = 2 trade_income_percentage = 0.1 } }
}
focus_war = {
    cost = 8
    potential = { FROM = { NOT = { has_country_flag = buffed_fervor } } }
    trigger = {}
    effect = { land_morale = 0.1 naval_morale = 0.1 morale_damage = 0.05 }
}
focus_bad_trigger = {
    cost = 8
    trigger = { unknown_moon_trigger = yes }
    effect = { trade_efficiency = 0.1 }
}
focus_scalar_trigger = {
    cost = 8
    trigger = yes
    effect = { trade_efficiency = 0.1 }
}
focus_empty_effect = { cost = 8 trigger = {} effect = {} }
focus_missing_effect = { cost = 8 trigger = {} }
focus_negative_cost = { cost = -1 trigger = {} effect = { trade_efficiency = 0.1 } }
focus_bad_cost = { cost = abc trigger = {} effect = { trade_efficiency = 0.1 } }
focus_precision_cost = { cost = 0.0000001 trigger = {} effect = { trade_efficiency = 0.1 } }
focus_missing_cost = { trigger = {} effect = { trade_efficiency = 0.1 } }
focus_private = {
    cost = 8
    potential = { any_country = { has_country_flag = other_flag } }
    trigger = {}
    effect = { trade_efficiency = 0.1 }
}
focus_false_potential = {
    cost = 8
    potential = { always = no }
    trigger = {}
    effect = { trade_efficiency = 0.1 }
}
focus_duplicate = { cost = 8 trigger = {} effect = { global_trade_power = 0.1 } }
focus_duplicate = { cost = 5 trigger = {} effect = { development_cost = -0.1 } }
focus_bad_ai = { cost = 8 trigger = {} effect = { trade_efficiency = 0.1 } ai_will_do = yes }
focus_invalid_effect = { cost = 8 trigger = {} effect = { development_cost = not_a_number global_trade_power = 0.1 } }
focus_extra = {
    cost = 8
    trigger = {}
    effect = { trade_efficiency = 0.1 }
    mystery_field = { inner = 1 }
}
"#,
        ),
    ];
    let (catalog, diagnostics) = declaration_catalog(&files, &[]);
    let rules = &catalog.faith_rules;
    let report = &catalog.faith_report;
    assert_eq!(rules.foci.len(), 16);
    assert_eq!(report.counts.focus_declarations, 17);

    let ok = rules.focus("focus_ok").unwrap();
    assert_eq!(ok.cost(), Some(3_000_000));
    assert!(ok.potential_declared);
    assert!(ok.trigger_declared && ok.trigger_empty);
    assert_eq!(ok.trigger, TriggerExpr::Always(true));
    assert_eq!(
        ok.effect_modifiers,
        [
            (ModifierKey::GlobalTradePower, ModifierValue::Permille(100)),
            (ModifierKey::TradeEfficiency, ModifierValue::Permille(100)),
            (
                ModifierKey::GoodsProducedModifier,
                ModifierValue::Permille(50)
            ),
        ]
    );
    assert!(ok.support.status == augustus_core::FaithSupportStatus::Supported);
    assert!(ok.is_action_supported());
    assert!(ok.blocking.is_empty());
    assert!(!ok.potential_false);
    assert!(report.ai_gaps.iter().any(|gap| {
        gap.id == "focus_ok" && gap.key.as_deref() == Some("trade_income_percentage")
    }));

    let war = rules.focus("focus_war").unwrap();
    assert_eq!(war.effect_modifiers.len(), 3);
    assert!(
        war.effect_modifiers
            .contains(&(ModifierKey::MoraleDamage, ModifierValue::Permille(50)))
    );
    assert!(war.is_action_supported());

    let bad_trigger = rules.focus("focus_bad_trigger").unwrap();
    assert_eq!(bad_trigger.trigger, TriggerExpr::Unsupported);
    assert_eq!(
        bad_trigger.support.status,
        augustus_core::FaithSupportStatus::Blocked
    );
    assert!(
        bad_trigger
            .support
            .has_code(augustus_core::FaithSupportGapCode::UnsupportedTrigger)
    );
    assert!(
        bad_trigger
            .support
            .gaps
            .iter()
            .any(|gap| gap.key.as_deref() == Some("unknown_moon_trigger"))
    );
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::UnknownStatement { key, .. }
            if key == "unknown_moon_trigger"
    )));

    let scalar_trigger = rules.focus("focus_scalar_trigger").unwrap();
    assert!(
        scalar_trigger
            .support
            .has_code(augustus_core::FaithSupportGapCode::InvalidTrigger)
    );
    assert!(!scalar_trigger.is_action_supported());

    for id in ["focus_empty_effect", "focus_missing_effect"] {
        let focus = rules.focus(id).unwrap();
        assert!(focus.effect_empty, "{id}");
        assert!(
            focus
                .support
                .has_code(augustus_core::FaithSupportGapCode::EmptyEffect)
        );
        assert!(!focus.is_action_supported());
    }
    assert_eq!(
        rules.focus("focus_empty_effect").unwrap().effect_modifiers,
        []
    );

    assert!(
        rules
            .focus("focus_negative_cost")
            .unwrap()
            .support
            .has_code(augustus_core::FaithSupportGapCode::NegativeCost)
    );
    assert!(
        rules
            .focus("focus_bad_cost")
            .unwrap()
            .support
            .has_code(augustus_core::FaithSupportGapCode::InvalidCost)
    );
    assert!(
        rules
            .focus("focus_precision_cost")
            .unwrap()
            .support
            .has_code(augustus_core::FaithSupportGapCode::InvalidCost)
    );
    assert!(
        rules
            .focus("focus_missing_cost")
            .unwrap()
            .support
            .has_code(augustus_core::FaithSupportGapCode::MissingCost)
    );

    let private = rules.focus("focus_private").unwrap();
    assert_eq!(
        private.support.status,
        augustus_core::FaithSupportStatus::Blocked
    );
    assert!(
        private
            .support
            .has_code(augustus_core::FaithSupportGapCode::PrivateForeignCondition)
    );
    assert!(!private.is_action_supported());

    let false_potential = rules.focus("focus_false_potential").unwrap();
    assert!(false_potential.potential_false);
    assert_eq!(
        false_potential.support.status,
        augustus_core::FaithSupportStatus::Supported
    );
    assert!(false_potential.is_action_supported());

    let duplicate = rules.focus("focus_duplicate").unwrap();
    assert_eq!(duplicate.cost(), Some(5_000_000));
    assert_eq!(duplicate.effect_modifiers.len(), 1);
    assert!(report.overrides.iter().any(|record| {
        record.id == "focus_duplicate"
            && record.kind == augustus_core::FaithDeclarationKind::Focus
            && record.cleared == ["focus"]
    }));

    let bad_ai = rules.focus("focus_bad_ai").unwrap();
    assert_eq!(
        bad_ai.support.status,
        augustus_core::FaithSupportStatus::Supported
    );
    assert!(
        report
            .ai_gaps
            .iter()
            .any(|gap| { gap.id == "focus_bad_ai" && gap.key.as_deref() == Some("ai_will_do") })
    );

    let invalid_effect = rules.focus("focus_invalid_effect").unwrap();
    assert_eq!(invalid_effect.invalid_effect_keys, ["development_cost"]);
    assert_eq!(invalid_effect.effect_modifiers.len(), 1);
    assert!(
        invalid_effect
            .support
            .has_code(augustus_core::FaithSupportGapCode::InvalidEffect)
    );
    assert!(!invalid_effect.is_action_supported());

    let extra = rules.focus("focus_extra").unwrap();
    assert_eq!(extra.unknown_keys, ["mystery_field", "mystery_field.inner"]);
    assert!(report.gaps.iter().any(|gap| {
        gap.code == augustus_core::FaithSupportGapCode::UnknownKey
            && gap.id == "focus_extra"
            && gap.key.as_deref() == Some("mystery_field")
    }));
}

const FAITH_TEST_FULL_STATIC: &str = r#"
base_values = { monthly_fervor_increase = 1 }
positive_stability = { monthly_fervor_increase = 1 yearly_harmony = 0.25 }
negative_stability = { yearly_harmony = 0.25 }
peace = { monthly_fervor_increase = 1 }
bankruptcy = { monthly_fervor_increase = -1 }
prestige = { monthly_fervor_increase = 1 }
religious_unity = { monthly_fervor_increase = 1 yearly_harmony = 1 }
defender_of_faith = { monthly_fervor_increase = 1 land_morale = 0.05 church_power_modifier = 0.1 }
devotion = { monthly_fervor_increase = 2 brahmins_hindu_loyalty_modifier = 0.1 }
positive_piety = { technology_cost = -0.1 church_loyalty_modifier = 0.1 }
negative_piety = { global_missionary_strength = 0.03 }
karma = {}
positive_karma = {}
negative_karma = {}
karma_just_right = { diplomatic_reputation = 2 discipline = 0.05 }
karma_too_high = { diplomatic_reputation = 1 }
karma_too_low = { discipline = 0.025 }
high_harmony = { tolerance_own = 3 meritocracy = 1 }
low_harmony = { stability_cost_modifier = 0.2 }
fervor = { build_cost = -0.001 stability_cost_modifier = -0.001 years_of_nationalism = -0.05 improve_relation_modifier = 0.001 }
church_power = {}
papal_influence = {}
"#;

const FAITH_TEST_FOUR_KINDS: &str = r#"
east = {
    p = { icon = 1 uses_piety = yes }
    k = { icon = 2 uses_karma = yes }
    h = { icon = 3 uses_harmony = yes }
    f = { icon = 4 fervor = yes }
}
"#;

#[test]
fn faith_static_parameters_income_sources_and_passive_segments_parse_fixed_point() {
    use augustus_core::{
        FaithIncomeCondition, FaithResourceKind, FaithSupportGapCode, FaithSupportStatus,
        ModifierKey, ModifierValue,
    };
    let files = [
        ("common/defines.lua", FAITH_TEST_DEFINES),
        (
            "common/static_modifiers/00_faith.txt",
            FAITH_TEST_FULL_STATIC,
        ),
        ("common/religions/00_faith.txt", FAITH_TEST_FOUR_KINDS),
    ];
    let (catalog, diagnostics) = declaration_catalog(&files, &[]);
    let rules = &catalog.faith_rules;
    let report = &catalog.faith_report;
    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| matches!(diagnostic, ScriptDiagnostic::File { .. })),
        "{diagnostics:?}"
    );

    let piety = &rules.params.piety;
    assert_eq!(piety.ruler_keep_ratio_micro, Some(500_000));
    assert_eq!(piety.good_war_micro, Some(100_000));
    assert_eq!(piety.bad_war_micro, Some(-100_000));
    assert_eq!(piety.corruption_micro, Some(-2_000_000));
    assert_eq!(piety.manpower_micro, Some(2_000_000));
    assert_eq!(piety.cost_micro, Some(500_000));
    assert_eq!(piety.abs_threshold_micro, Some(750_000));
    assert_eq!(piety.action_cooldown_micro, Some(5_000_000));
    let karma = &rules.params.karma;
    assert_eq!(karma.for_conversion_micro, Some(100_000));
    assert_eq!(karma.offensive_war_micro, Some(-10_000_000));
    assert_eq!(karma.honoring_cta_micro, Some(25_000_000));
    assert_eq!(karma.per_released_province_micro, Some(1_000_000));
    assert_eq!(karma.per_taken_province_micro, Some(-1_000_000));
    assert_eq!(karma.too_high_micro, Some(33_000_000));
    assert_eq!(karma.too_low_micro, Some(-33_000_000));
    assert_eq!(karma.just_right_high_micro, Some(33_000_000));
    assert_eq!(karma.just_right_low_micro, Some(-33_000_000));
    assert_eq!(karma.restore_on_ruler_death_micro, Some(25_000_000));
    let harmony = &rules.params.harmony;
    assert_eq!(harmony.default_micro, Some(50_000_000));
    assert_eq!(harmony.yearly_increase_micro, Some(250_000));
    assert_eq!(harmony.loss_per_dev_converted_micro, Some(1_000_000));
    assert_eq!(
        harmony.yearly_increase_when_harmonizing_micro,
        Some(-3_250_000)
    );
    assert_eq!(harmony.min_harmonize_development_micro, Some(20_000_000));
    assert_eq!(harmony.yearly_harmonization_progress_micro, Some(30_000));
    assert_eq!(rules.params.fervor.max_micro, Some(100_000_000));
    assert_eq!(rules.params.fervor.default_micro, 0);
    assert_eq!(report.params.len(), 25);
    for key in report.params.iter().map(|param| param.key.as_str()) {
        if key == "KARMA_TIERS" {
            continue;
        }
        assert_eq!(
            rules.param_support(key).unwrap().status,
            FaithSupportStatus::Supported,
            "{key}"
        );
    }
    let piety_bounds = rules.bounds(FaithResourceKind::Piety);
    assert_eq!(piety_bounds.min_micro, -1_000_000);
    assert_eq!(piety_bounds.max_micro, Some(1_000_000));
    assert_eq!(piety_bounds.default_micro, Some(0));
    assert!(!piety_bounds.calibrated);
    let karma_bounds = rules.bounds(FaithResourceKind::Karma);
    assert_eq!(karma_bounds.min_micro, -100_000_000);
    assert_eq!(karma_bounds.max_micro, Some(100_000_000));
    let harmony_bounds = rules.bounds(FaithResourceKind::Harmony);
    assert_eq!(harmony_bounds.min_micro, 0);
    assert_eq!(harmony_bounds.max_micro, Some(100_000_000));
    assert_eq!(harmony_bounds.default_micro, Some(50_000_000));
    assert!(!harmony_bounds.calibrated);
    let fervor_bounds = rules.bounds(FaithResourceKind::Fervor);
    assert_eq!(fervor_bounds.min_micro, 0);
    assert_eq!(fervor_bounds.max_micro, Some(100_000_000));
    assert!(!fervor_bounds.calibrated);

    assert_eq!(rules.static_income.len(), 9);
    assert_eq!(
        rules
            .income_by_condition(FaithIncomeCondition::Base)
            .unwrap()
            .values
            .get(&FaithResourceKind::Fervor),
        Some(&1_000_000)
    );
    let positive = rules
        .income_by_condition(FaithIncomeCondition::PositiveStability)
        .unwrap();
    assert_eq!(
        positive.values.get(&FaithResourceKind::Fervor),
        Some(&1_000_000)
    );
    assert_eq!(
        positive.values.get(&FaithResourceKind::Harmony),
        Some(&250_000)
    );
    assert_eq!(
        rules
            .income_by_condition(FaithIncomeCondition::NegativeStability)
            .unwrap()
            .values
            .get(&FaithResourceKind::Harmony),
        Some(&250_000)
    );
    assert_eq!(
        rules
            .income_by_condition(FaithIncomeCondition::Bankruptcy)
            .unwrap()
            .values
            .get(&FaithResourceKind::Fervor),
        Some(&-1_000_000)
    );
    let unity = rules
        .income_by_condition(FaithIncomeCondition::ReligiousUnity)
        .unwrap();
    assert_eq!(
        unity.values.get(&FaithResourceKind::Fervor),
        Some(&1_000_000)
    );
    assert_eq!(
        unity.values.get(&FaithResourceKind::Harmony),
        Some(&1_000_000)
    );
    assert_eq!(
        rules.static_income["devotion"].support.status,
        FaithSupportStatus::Supported
    );
    {
        let condition = FaithIncomeCondition::DefenderOfFaith;
        let income = rules.income_by_condition(condition).unwrap();
        assert_eq!(income.support.status, FaithSupportStatus::Deferred);
        assert!(income.support.has_code(FaithSupportGapCode::DeferredSource));
    }
    assert_eq!(
        rules
            .income_by_condition(FaithIncomeCondition::Devotion)
            .unwrap()
            .values
            .get(&FaithResourceKind::Fervor),
        Some(&2_000_000)
    );

    assert_eq!(
        rules.passive["devotion"].modifiers,
        [(
            ModifierKey::BrahminsHinduLoyaltyModifier,
            ModifierValue::Permille(100)
        )]
    );
    let positive_piety = &rules.passive["positive_piety"];
    assert!(positive_piety.declared);
    assert_eq!(positive_piety.support.status, FaithSupportStatus::Supported);
    assert!(
        positive_piety
            .modifiers
            .contains(&(ModifierKey::TechnologyCost, ModifierValue::Permille(-100)))
    );
    assert!(positive_piety.unsupported_keys.is_empty());
    assert!(positive_piety.modifiers.contains(&(
        ModifierKey::ChurchLoyaltyModifier,
        ModifierValue::Permille(100)
    )));
    let negative_piety = &rules.passive["negative_piety"];
    assert_eq!(negative_piety.support.status, FaithSupportStatus::Supported);
    assert!(negative_piety.modifiers.contains(&(
        ModifierKey::GlobalMissionaryStrength,
        ModifierValue::Permille(30)
    )));
    let karma_tiers = &rules.passive["karma_just_right"];
    assert!(karma_tiers.declared && karma_tiers.modifiers.len() == 2);
    assert_eq!(karma_tiers.support.status, FaithSupportStatus::Supported);
    assert!(rules.passive["karma"].declared && rules.passive["karma"].modifiers.is_empty());
    let high_harmony = &rules.passive["high_harmony"];
    assert_eq!(high_harmony.support.status, FaithSupportStatus::Supported);
    assert!(high_harmony.modifiers.contains(&(
        ModifierKey::YearlyMeritocracy,
        ModifierValue::Flat(1.into())
    )));
    assert!(high_harmony.unsupported_keys.is_empty());
    assert_eq!(
        rules.passive["low_harmony"].support.status,
        FaithSupportStatus::Supported
    );
    assert_eq!(
        rules.passive["fervor"].support.status,
        FaithSupportStatus::Supported
    );
    assert_eq!(rules.passive["fervor"].modifiers.len(), 4);
    assert!(rules.passive["church_power"].declared);
    assert!(rules.passive["church_power"].modifiers.is_empty());
    assert_eq!(
        rules.passive["church_power"].support.status,
        FaithSupportStatus::Supported
    );
    assert_eq!(
        rules.passive["defender_of_faith"].support.status,
        FaithSupportStatus::Partial
    );
    assert_eq!(
        rules.passive["defender_of_faith"].unsupported_keys,
        ["monthly_fervor_increase"]
    );

    assert_eq!(
        rules.feature("p").unwrap().support.status,
        FaithSupportStatus::Supported
    );
    assert_eq!(
        rules.feature("k").unwrap().support.status,
        FaithSupportStatus::Supported
    );
    assert_eq!(
        rules.feature("h").unwrap().support.status,
        FaithSupportStatus::Supported
    );
    let fervor_feature = rules.feature("f").unwrap();
    assert_eq!(fervor_feature.support.status, FaithSupportStatus::Partial);
    assert!(
        fervor_feature
            .support
            .has_code(FaithSupportGapCode::DeferredSource)
    );
    assert!(
        fervor_feature
            .support
            .gaps
            .iter()
            .any(|gap| gap.key.as_deref() == Some("defender_of_faith"))
    );
    assert!(
        !fervor_feature
            .support
            .gaps
            .iter()
            .any(|gap| gap.key.as_deref() == Some("devotion"))
    );
    assert_eq!(report.counts.static_segments, 22);
    assert_eq!(report.counts.income_sources, 9);
}

#[test]
fn faith_missing_parameters_block_only_dependent_entries() {
    use augustus_core::{FaithResourceKind, FaithSupportGapCode, FaithSupportStatus};
    let files = [
        (
            "common/defines.lua",
            r#"
NDefines = {
    NCountry = { PIETY_PERCENTAGE_AT_NEW_RULER = 0.5 },
    NReligion = { KARMA_TOO_HIGH = 33, KARMA_JUST_RIGHT_HIGH = 33, KARMA_JUST_RIGHT_LOW = -33 },
}
"#,
        ),
        (
            "common/static_modifiers/00_faith.txt",
            FAITH_TEST_EMPTY_STATIC,
        ),
        ("common/religions/00_faith.txt", FAITH_TEST_FOUR_KINDS),
        (
            "common/fervor/00_focus.txt",
            "focus_missing_max = { cost = 3 trigger = {} effect = { global_trade_power = 0.1 } }",
        ),
    ];
    let (catalog, _) = declaration_catalog(&files, &[]);
    let rules = &catalog.faith_rules;
    assert_eq!(rules.params.piety.cost_micro, None);
    assert_eq!(rules.params.harmony.default_micro, None);
    assert_eq!(rules.params.fervor.max_micro, None);
    assert_eq!(rules.params.karma.too_low_micro, None);
    for key in [
        "PIETY_COST",
        "STARTING_HARMONY",
        "MAX_FERVOR",
        "KARMA_TOO_LOW",
    ] {
        let support = rules.param_support(key).unwrap();
        assert_eq!(support.status, FaithSupportStatus::Blocked, "{key}");
        assert!(
            support
                .gaps
                .iter()
                .any(|gap| gap.code == FaithSupportGapCode::MissingParameter),
            "{key}: {:?}",
            support.gaps
        );
        assert!(
            support
                .gaps
                .iter()
                .any(|gap| gap.key.as_deref() == Some(key))
        );
    }
    // 只阻断依赖项：虔诚资源授予不依赖 PIETY_COST。
    assert_eq!(
        rules.feature("p").unwrap().support.status,
        FaithSupportStatus::Supported
    );
    let harmony = rules.feature("h").unwrap();
    assert_eq!(harmony.support.status, FaithSupportStatus::Blocked);
    assert!(harmony.support.gaps.iter().any(|gap| {
        gap.code == FaithSupportGapCode::MissingParameter
            && gap.key.as_deref() == Some("STARTING_HARMONY")
    }));
    let karma = rules.feature("k").unwrap();
    assert_eq!(karma.support.status, FaithSupportStatus::Partial);
    assert!(karma.support.gaps.iter().any(|gap| {
        gap.code == FaithSupportGapCode::MissingParameter
            && gap.key.as_deref() == Some("KARMA_TOO_LOW")
    }));
    assert!(
        rules.passive["karma_just_right"]
            .support
            .has_code(FaithSupportGapCode::MissingParameter)
    );
    assert_eq!(
        rules.passive["karma_just_right"].support.status,
        FaithSupportStatus::Blocked
    );
    let fervor = rules.feature("f").unwrap();
    assert_eq!(fervor.support.status, FaithSupportStatus::Blocked);
    assert!(fervor.support.gaps.iter().any(|gap| {
        gap.code == FaithSupportGapCode::MissingParameter
            && gap.key.as_deref() == Some("MAX_FERVOR")
    }));
    let focus = rules.focus("focus_missing_max").unwrap();
    assert_eq!(focus.support.status, FaithSupportStatus::Blocked);
    assert!(!focus.is_action_supported());
    assert!(focus.support.gaps.iter().any(|gap| {
        gap.code == FaithSupportGapCode::MissingParameter
            && gap.key.as_deref() == Some("MAX_FERVOR")
    }));
    assert!(
        focus
            .blocking
            .iter()
            .any(|gap| gap.key.as_deref() == Some("MAX_FERVOR"))
    );
    let _ = FaithResourceKind::Karma;
}

#[test]
fn faith_invalid_ranges_and_karma_tiers_block_only_their_dependents() {
    use augustus_core::{FaithSupportGapCode, FaithSupportStatus};
    for (just_low, just_high) in [(0, 33), (-33, 40), (5, -5)] {
        let defines = format!(
            r#"
NDefines = {{
    NCountry = {{ MAX_FERVOR = 100.0 }},
    NReligion = {{
        PIETY_COST = -1,
        PIETY_ABS_THRESHOLD = 0,
        STARTING_HARMONY = 150.0,
        KARMA_TOO_LOW = -33,
        KARMA_TOO_HIGH = 33,
        KARMA_JUST_RIGHT_LOW = {just_low},
        KARMA_JUST_RIGHT_HIGH = {just_high},
    }},
}}
"#
        );
        let files = [
            ("common/defines.lua".to_owned(), defines),
            (
                "common/static_modifiers/00_faith.txt".to_owned(),
                FAITH_TEST_EMPTY_STATIC.to_owned(),
            ),
            (
                "common/religions/00_faith.txt".to_owned(),
                FAITH_TEST_FOUR_KINDS.to_owned(),
            ),
        ];
        let refs: Vec<(&str, &str)> = files
            .iter()
            .map(|(relative, text)| (relative.as_str(), text.as_str()))
            .collect();
        let (catalog, _) = declaration_catalog(&refs, &[]);
        let rules = &catalog.faith_rules;

        let tiers = rules.param_support("KARMA_TIERS").unwrap();
        assert_eq!(tiers.status, FaithSupportStatus::Blocked);
        assert!(tiers.gaps.iter().any(|gap| {
            gap.code == FaithSupportGapCode::InvalidParameter
                && gap.id == "KARMA_TIERS"
                && gap.key.as_deref() == Some("KARMA_TIERS")
        }));
        for segment in ["karma_just_right", "karma_too_high", "karma_too_low"] {
            let passive = &rules.passive[segment];
            assert_eq!(
                passive.support.status,
                FaithSupportStatus::Blocked,
                "{segment}"
            );
            assert!(
                passive
                    .support
                    .has_code(FaithSupportGapCode::InvalidParameter)
            );
            assert!(
                passive
                    .support
                    .gaps
                    .iter()
                    .any(|gap| gap.key.as_deref() == Some("KARMA_TIERS")),
                "{segment}: {:?}",
                passive.support.gaps
            );
        }
        let karma = rules.feature("k").unwrap();
        assert_eq!(karma.support.status, FaithSupportStatus::Partial);
        assert!(
            karma
                .support
                .has_code(FaithSupportGapCode::InvalidParameter)
        );
        // 分档错误不阻断余额授予：默认与区间仍按集中模型保留。
        let bounds = rules.bounds(augustus_core::FaithResourceKind::Karma);
        assert_eq!(bounds.min_micro, -100_000_000);
        assert_eq!(bounds.max_micro, Some(100_000_000));
        assert_eq!(bounds.default_micro, Some(0));
        assert!(!bounds.calibrated);

        for key in ["PIETY_COST", "PIETY_ABS_THRESHOLD", "STARTING_HARMONY"] {
            let support = rules.param_support(key).unwrap();
            assert_eq!(support.status, FaithSupportStatus::Blocked, "{key}");
            assert!(support.gaps.iter().any(|gap| {
                gap.code == FaithSupportGapCode::InvalidParameter && gap.key.as_deref() == Some(key)
            }));
        }
        assert_eq!(
            rules.feature("p").unwrap().support.status,
            FaithSupportStatus::Supported
        );
        let harmony = rules.feature("h").unwrap();
        assert_eq!(harmony.support.status, FaithSupportStatus::Blocked);
        assert!(harmony.support.gaps.iter().any(|gap| {
            gap.code == FaithSupportGapCode::InvalidParameter
                && gap.key.as_deref() == Some("STARTING_HARMONY")
        }));
        assert_eq!(
            rules.feature("f").unwrap().support.status,
            FaithSupportStatus::Supported
        );
    }
}

#[test]
fn faith_static_segment_override_replaces_whole_and_clears_old_keys() {
    use augustus_core::{FaithDeclarationKind, FaithResourceKind};
    let files = [
        ("common/defines.lua", FAITH_TEST_DEFINES),
        (
            "common/static_modifiers/00_a.txt",
            r#"
peace = { monthly_fervor_increase = 1 }
fervor = { global_unrest = -1 }
defender_of_faith = { monthly_fervor_increase = 1 land_morale = 0.05 }
"#,
        ),
        (
            "common/static_modifiers/01_b.txt",
            r#"
peace = { land_morale = 0.1 }
fervor = {}
defender_of_faith = { land_morale = 0.05 }
"#,
        ),
        (
            "common/religions/00_faith.txt",
            "east = { f = { icon = 1 fervor = yes } }",
        ),
    ];
    let (catalog, _) = declaration_catalog(&files, &[]);
    let rules = &catalog.faith_rules;
    let report = &catalog.faith_report;
    assert!(!rules.static_income.contains_key("peace"));
    assert!(!rules.static_income.contains_key("defender_of_faith"));
    assert!(rules.static_income.is_empty());
    let fervor = &rules.passive["fervor"];
    assert!(fervor.declared);
    assert!(fervor.modifiers.is_empty());
    assert_eq!(
        fervor.support.status,
        augustus_core::FaithSupportStatus::Supported
    );
    let defender = &rules.passive["defender_of_faith"];
    assert_eq!(
        defender.modifiers,
        [(ModifierKey::LandMoraleModifier, ModifierValue::Permille(50))]
    );
    assert!(defender.unsupported_keys.is_empty());
    assert_eq!(
        rules.feature("f").unwrap().active_resource(),
        Some(FaithResourceKind::Fervor)
    );
    let defender_override = report
        .overrides
        .iter()
        .find(|record| {
            record.kind == FaithDeclarationKind::StaticSegment && record.id == "defender_of_faith"
        })
        .unwrap();
    assert_eq!(
        defender_override.previous.path,
        "common/static_modifiers/00_a.txt"
    );
    assert_eq!(
        defender_override.replacement.path,
        "common/static_modifiers/01_b.txt"
    );
    assert_eq!(defender_override.cleared, ["passive", "income"]);
    let peace_override = report
        .overrides
        .iter()
        .find(|record| record.kind == FaithDeclarationKind::StaticSegment && record.id == "peace")
        .unwrap();
    assert_eq!(peace_override.cleared, ["income"]);
    let fervor_override = report
        .overrides
        .iter()
        .find(|record| record.kind == FaithDeclarationKind::StaticSegment && record.id == "fervor")
        .unwrap();
    assert_eq!(fervor_override.cleared, ["passive"]);
}

#[test]
fn faith_layer_order_and_same_path_override_pick_highest_explicit_declaration() {
    use augustus_core::{FaithDeclarationKind, FaithResourceKind, FaithSupportStatus};
    let layer_a: &[(&str, &str)] = &[
        ("common/defines.lua", FAITH_TEST_DEFINES),
        (
            "common/static_modifiers/00_faith.txt",
            FAITH_TEST_EMPTY_STATIC,
        ),
        (
            "common/religions/00_faith.txt",
            "sky = { sun = { icon = 1 uses_piety = yes } }",
        ),
        (
            "common/religions/05_same.txt",
            "sky = { moon = { icon = 2 uses_piety = yes } }",
        ),
    ];
    let layer_b: &[(&str, &str)] = &[
        (
            "common/religions/05_same.txt",
            "sky = { moon = { icon = 2 uses_harmony = yes } }",
        ),
        (
            "common/religions/10_override.txt",
            "sky = { sun = { icon = 1 uses_karma = yes } }",
        ),
    ];
    let (catalog, _) = declaration_catalog_layers(&[layer_a, layer_b]);
    let rules = &catalog.faith_rules;
    let report = &catalog.faith_report;
    let sun = rules.feature("sun").unwrap();
    assert_eq!(sun.active_resource(), Some(FaithResourceKind::Karma));
    assert_eq!(sun.support.status, FaithSupportStatus::Supported);
    let moon = rules.feature("moon").unwrap();
    assert_eq!(moon.active_resource(), Some(FaithResourceKind::Harmony));
    assert_eq!(moon.support.status, FaithSupportStatus::Supported);
    let sun_override = report
        .overrides
        .iter()
        .find(|record| record.kind == FaithDeclarationKind::Religion && record.id == "sun")
        .unwrap();
    assert_eq!(sun_override.previous.layer, "mod:layer0");
    assert_eq!(sun_override.replacement.layer, "mod:layer1");
    assert_eq!(sun_override.previous.path, "common/religions/00_faith.txt");
    assert_eq!(
        sun_override.replacement.path,
        "common/religions/10_override.txt"
    );
    assert!(!report.overrides.iter().any(|record| record.id == "moon"));
    let moon_source = report
        .sources
        .iter()
        .find(|source| source.kind == FaithDeclarationKind::Religion && source.object_id == "moon")
        .unwrap();
    assert_eq!(moon_source.layer, "mod:layer1");
    assert_eq!(moon_source.path, "common/religions/05_same.txt");
}

fn declaration_catalog_layers(
    layers: &[&[(&str, &str)]],
) -> (augustus_core::script::ScriptCatalog, Vec<ScriptDiagnostic>) {
    layered_declaration_catalog(layers)
}

#[test]
fn faith_religion_loader_clears_stale_income_and_rejects_cross_group_names() {
    use augustus_core::{ModifierKey, ModifierSource};
    let (stack, _overlay) = overlay_stack(&[
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt religion = sun",
        ),
        (
            "common/religions/00_faith.txt",
            "sky = { sun = { icon = 1 uses_piety = yes country = { global_tax_modifier = 0.5 } } }",
        ),
        (
            "common/religions/99_override.txt",
            "sky = { sun = { icon = 1 fervor = yes } }",
        ),
    ]);
    let (opening, _) =
        crate::world::OpeningWorld::load_requested(&stack, Some("1444.11.11"), None, None).unwrap();
    assert_eq!(opening.religion_icon("sun"), Some(1));
    let world = opening.state();
    let stale: Vec<_> = world
        .country_modifier_breakdown("FRA", ModifierKey::GlobalTaxModifier)
        .unwrap()
        .entries
        .into_iter()
        .filter(|entry| matches!(entry.source, ModifierSource::Religion { ref id } if id == "sun"))
        .collect();
    assert!(stale.is_empty(), "{stale:?}");
    let catalog = world.script_catalog();
    assert_eq!(
        catalog
            .faith_rules
            .feature("sun")
            .unwrap()
            .active_resource(),
        Some(augustus_core::FaithResourceKind::Fervor)
    );

    let (stack, _overlay) = overlay_stack(&[
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt religion = sun",
        ),
        (
            "common/religions/00_faith.txt",
            "sky = { sun = { icon = 1 uses_piety = yes country = { global_tax_modifier = 0.5 } } }",
        ),
        (
            "common/religions/99_override.txt",
            "sky = { sun = { icon = 1 fervor = yes country = { global_tax_modifier = 0.25 } } }",
        ),
    ]);
    let (opening, _) =
        crate::world::OpeningWorld::load_requested(&stack, Some("1444.11.11"), None, None).unwrap();
    let fresh: Vec<_> = opening
        .state()
        .country_modifier_breakdown("FRA", ModifierKey::GlobalTaxModifier)
        .unwrap()
        .entries
        .into_iter()
        .filter(|entry| matches!(entry.source, ModifierSource::Religion { ref id } if id == "sun"))
        .collect();
    assert_eq!(fresh.len(), 1);

    let (stack, _overlay) = overlay_stack(&[
        (
            "common/religions/00_faith.txt",
            "sky = { sun = { icon = 1 uses_piety = yes } }",
        ),
        (
            "common/religions/01_other.txt",
            "other = { sun = { icon = 1 uses_karma = yes } }",
        ),
    ]);
    let error = crate::world::OpeningWorld::load_requested(&stack, Some("1444.11.11"), None, None)
        .err()
        .expect("cross-group duplicate must fail")
        .to_string();
    assert!(error.contains("multiple religion groups"), "{error}");

    let (stack, _overlay) = overlay_stack(&[
        (
            "common/religions/00_faith.txt",
            "sky = { sun = { icon = 1 uses_piety = yes } }",
        ),
        (
            "common/religions/01_conflict.txt",
            "sky = { sun = { icon = 2 uses_karma = yes } }",
        ),
    ]);
    let error = crate::world::OpeningWorld::load_requested(&stack, Some("1444.11.11"), None, None)
        .err()
        .expect("conflicting icon must fail")
        .to_string();
    assert!(error.contains("conflicting religion icon"), "{error}");
}

#[test]
fn faith_link_resolves_script_references_and_minimal_assembly_reports_catalog_incomplete() {
    use augustus_core::{FaithSupportGapCode, FaithSupportStatus, script::EffectStmt};
    let files = [
        ("common/defines.lua", FAITH_TEST_DEFINES),
        (
            "common/event_modifiers/00_mods.txt",
            "present_mod = { stability_cost_modifier = -0.1 }\nshared_mod = { stability_cost_modifier = -0.1 }\n",
        ),
        (
            "common/static_modifiers/00_static.txt",
            r#"
positive_piety = {}
negative_piety = {}
karma = {}
positive_karma = {}
negative_karma = {}
karma_just_right = {}
karma_too_high = {}
karma_too_low = {}
high_harmony = {}
low_harmony = {}
fervor = {}
shared_mod = { land_morale = 0.1 }
faith_static_mod = { land_morale = 0.1 }
unreferenced_static = { land_morale = 0.1 }
"#,
        ),
        (
            "common/religions/00_faith.txt",
            r#"
group_one = {
    good = {
        icon = 1
        uses_piety = yes
        will_get_center = { always = yes }
        on_convert = {
            add_prestige = 5
            add_country_modifier = { name = present_mod duration = 10 }
            add_country_modifier = { name = faith_static_mod duration = 10 }
            change_religion = karma_one
        }
    }
    karma_one = { icon = 2 uses_karma = yes }
    missing_ref = {
        icon = 3
        uses_harmony = yes
        on_convert = {
            add_country_modifier = { name = missing_mod duration = 10 }
            change_religion = unknown_faith
            country_event = { id = missing_event days = 1 }
        }
    }
    ambiguous = {
        icon = 4
        fervor = yes
        on_convert = { add_country_modifier = { name = shared_mod duration = 10 } }
    }
    bad_center = {
        icon = 5
        uses_piety = yes
        will_get_center = { unknown_center_trigger = yes }
    }
}
"#,
        ),
    ];
    let (catalog, _) = declaration_catalog(&files, &[]);
    let rules = &catalog.faith_rules;
    let report = &catalog.faith_report;
    assert!(catalog.modifiers.contains_key("present_mod"));
    assert!(catalog.modifiers.contains_key("faith_static_mod"));
    assert!(!catalog.modifiers.contains_key("unreferenced_static"));
    assert!(catalog.ambiguous_modifiers.contains("shared_mod"));

    let good = rules.feature("good").unwrap();
    assert_eq!(good.support.status, FaithSupportStatus::Supported);
    assert_eq!(good.script_support.status, FaithSupportStatus::Deferred);
    assert!(
        good.script_support
            .has_code(FaithSupportGapCode::DeferredExecution)
    );
    for target in ["present_mod", "faith_static_mod", "karma_one"] {
        assert!(
            report
                .references
                .iter()
                .any(|record| record.source_id == "good"
                    && record.target == target
                    && record.resolved),
            "{target}: {:?}",
            report.references
        );
    }
    assert!(matches!(
        good.on_convert.as_ref().unwrap()[1],
        EffectStmt::AddModifier { ref id, .. } if id == "present_mod"
    ));

    let missing = rules.feature("missing_ref").unwrap();
    assert_eq!(missing.script_support.status, FaithSupportStatus::Blocked);
    for (code, key) in [
        (FaithSupportGapCode::UnknownModifier, "missing_mod"),
        (FaithSupportGapCode::UnknownReference, "unknown_faith"),
        (FaithSupportGapCode::UnknownEvent, "missing_event"),
    ] {
        assert!(
            missing
                .script_support
                .gaps
                .iter()
                .any(|gap| gap.code == code && gap.key.as_deref() == Some(key)),
            "{code:?}/{key}: {:?}",
            missing.script_support.gaps
        );
        assert!(
            report
                .references
                .iter()
                .any(|record| record.source_id == "missing_ref"
                    && record.target == key
                    && !record.resolved)
        );
    }

    let ambiguous = rules.feature("ambiguous").unwrap();
    assert_eq!(ambiguous.script_support.status, FaithSupportStatus::Blocked);
    assert!(
        ambiguous
            .script_support
            .has_code(FaithSupportGapCode::AmbiguousModifier)
    );
    assert!(
        ambiguous
            .script_support
            .gaps
            .iter()
            .any(|gap| gap.key.as_deref() == Some("shared_mod"))
    );
    let bad_center = rules.feature("bad_center").unwrap();
    assert_eq!(
        bad_center.script_support.status,
        FaithSupportStatus::Blocked
    );
    assert!(
        bad_center
            .script_support
            .gaps
            .iter()
            .any(|gap| gap.code == FaithSupportGapCode::UnsupportedTrigger
                && gap.key.as_deref() == Some("unknown_center_trigger"))
    );

    // 精简装配保留开关与声明，但脚本链接未完成。
    let (stack, _overlay) = overlay_stack(&[(
        "common/religions/00_faith.txt",
        "alpha = { sun = { icon = 1 uses_piety = yes on_convert = { add_prestige = 1 } } }",
    )]);
    let (opening, _) = crate::world::OpeningWorld::load_requested_with_scripts(
        &stack,
        Some("1444.11.11"),
        None,
        None,
        false,
    )
    .unwrap();
    let minimal = opening.state().script_catalog();
    assert!(minimal.faith_report.catalog_incomplete);
    assert!(
        minimal
            .faith_report
            .gap_codes
            .contains(&FaithSupportGapCode::CatalogIncomplete)
    );
    let sun_minimal = minimal.faith_rules.feature("sun").unwrap();
    assert_eq!(
        sun_minimal.active_resource(),
        Some(augustus_core::FaithResourceKind::Piety)
    );
    assert_eq!(
        sun_minimal.script_support.status,
        FaithSupportStatus::Deferred
    );
    assert!(
        sun_minimal
            .script_support
            .has_code(FaithSupportGapCode::CatalogIncomplete)
    );
    let (opening, _) =
        crate::world::OpeningWorld::load_requested(&stack, Some("1444.11.11"), None, None).unwrap();
    let full = opening.state().script_catalog();
    assert!(!full.faith_report.catalog_incomplete);
    let sun_full = full.faith_rules.feature("sun").unwrap();
    assert_eq!(sun_full.script_support.status, FaithSupportStatus::Deferred);
    assert!(
        sun_full
            .script_support
            .has_code(FaithSupportGapCode::DeferredExecution)
    );
    assert!(
        !sun_full
            .script_support
            .has_code(FaithSupportGapCode::CatalogIncomplete)
    );
}

#[test]
fn faith_deferred_catalog_audit_reports_structure_references_and_range_issues() {
    use augustus_core::{FaithSupportGapCode, FaithSupportStatus};
    let files = [
        (
            "common/religions/00_faith.txt",
            r#"
east = {
    defender_of_faith = yes
    x = { icon = 1 uses_piety = yes aspects = { known_aspect missing_aspect } blessings = { known_blessing } }
    d = { icon = 2 personal_deity = yes }
    iso = { icon = 3 uses_isolationism = yes }
    cult = { icon = 4 fetishist_cult = yes }
    reform = { icon = 5 religious_reforms = yes }
}
"#,
        ),
        (
            "common/church_aspects/00_aspects.txt",
            r#"
known_aspect = { cost = 100 effect = { add_stability = 1 } modifier = { stability_cost_modifier = -0.1 } }
known_blessing = { is_blessing = yes modifier = { tolerance_own = 1 } }
"#,
        ),
        (
            "common/defender_of_faith/00_defender.txt",
            r#"
low_a = { level = 1 range_to = 10 }
mid_b = { level = 2 range_from = 5 range_to = 20 }
high_c = { level = 3 range_from = 30 range_to = 40 }
top_d = { level = 4 range_from = 50 }
"#,
        ),
        (
            "common/holy_orders/00_orders.txt",
            r#"
order_a = { cost = 50 cost_type = adm_power trigger = { religion = catholic } per_province_effect = { add_base_tax = 1 } per_province_abandon_effect = { add_base_tax = -1 } modifier = { local_unrest = -1 } }
order_b = { cost = 10 }
"#,
        ),
        (
            "common/personal_deities/00_deities.txt",
            "deity_a = { potential = { religion = x } modifier = { tolerance_own = 1 } }",
        ),
        (
            "common/fetishist_cults/00_cults.txt",
            "cult_a = { religion = x modifier = { development_cost = -0.05 } }",
        ),
        (
            "common/isolationism/00_iso.txt",
            "iso_a = { isolation_value = 1 modifier = { technology_cost = -0.05 } }",
        ),
        (
            "common/religious_reforms/00_reforms.txt",
            "reform_group = { trigger = { religion = x } reform_a = { stability = 1 } }",
        ),
        (
            "common/religious_conversions/00_conv.txt",
            "conv_a = { religion = x base_conversion_speed = 1 }",
        ),
    ];
    let (catalog, _) = declaration_catalog(&files, &[]);
    let report = &catalog.faith_report;
    let by_title = |title: &str| {
        report
            .deferred
            .iter()
            .find(|deferred| deferred.title == title)
            .unwrap_or_else(|| panic!("missing deferred catalog {title}"))
    };
    assert_eq!(report.deferred.len(), 8);
    let aspects = by_title("church_aspects");
    assert_eq!(aspects.entry_count, 2);
    assert_eq!(aspects.files, ["common/church_aspects/00_aspects.txt"]);
    assert!(aspects.references.contains("known_aspect"));
    assert!(aspects.references.contains("known_blessing"));
    assert_eq!(aspects.missing_references, ["missing_aspect"]);
    assert!(aspects.gaps.iter().any(|gap| {
        gap.code == FaithSupportGapCode::UnknownReference
            && gap.id == "x"
            && gap.key.as_deref() == Some("missing_aspect")
    }));
    let blessing = aspects
        .entries
        .iter()
        .find(|entry| entry.id == "known_blessing")
        .unwrap();
    assert!(blessing.fields.contains(&"is_blessing".to_owned()));
    assert!(blessing.notes.contains(&"no_cost".into()));
    assert!(blessing.notes.contains(&"no_effect".into()));
    assert_eq!(
        blessing.scalars.get("is_blessing").map(String::as_str),
        Some("yes")
    );
    assert!(aspects.pending_fields.contains("cost"));
    assert!(aspects.pending_fields.contains("effect"));
    assert!(aspects.pending_fields.contains("modifier"));
    assert_eq!(
        catalog.faith_rules.feature("x").unwrap().support.status,
        augustus_core::FaithSupportStatus::Partial
    );

    let defender = by_title("defender_of_faith");
    assert_eq!(defender.entry_count, 4);
    assert!(defender.references.contains("east"));
    assert!(
        defender
            .gaps
            .iter()
            .any(|gap| gap.key.as_deref() == Some("range_overlap"))
    );
    assert_eq!(
        defender
            .gaps
            .iter()
            .filter(|gap| gap.key.as_deref() == Some("range_gap"))
            .count(),
        2
    );
    assert!(
        !defender
            .gaps
            .iter()
            .any(|gap| gap.key.as_deref() == Some("missing_range_from"))
    );
    let mid = defender
        .entries
        .iter()
        .find(|entry| entry.id == "mid_b")
        .unwrap();
    assert_eq!(mid.scalars.get("range_from").map(String::as_str), Some("5"));
    assert_eq!(mid.scalars.get("range_to").map(String::as_str), Some("20"));

    let orders = by_title("holy_orders");
    assert_eq!(orders.entry_count, 2);
    assert!(orders.references.contains("adm_power"));
    let order_b = orders
        .entries
        .iter()
        .find(|entry| entry.id == "order_b")
        .unwrap();
    assert_eq!(order_b.scalars.get("cost").map(String::as_str), Some("10"));
    assert!(order_b.notes.contains(&"no_cost_type".into()));
    assert!(order_b.notes.contains(&"no_per_province_effect".into()));
    assert!(
        order_b
            .notes
            .contains(&"no_per_province_abandon_effect".into())
    );
    assert!(
        orders
            .pending_fields
            .contains("per_province_abandon_effect")
    );
    let order_a = orders
        .entries
        .iter()
        .find(|entry| entry.id == "order_a")
        .unwrap();
    assert!(order_a.references.iter().any(|target| target == "catholic"));

    let deities = by_title("personal_deities");
    assert_eq!(deities.entry_count, 1);
    assert!(deities.references.contains("x"));
    assert!(deities.entries[0].references.contains(&"x".to_owned()));
    assert_eq!(by_title("fetishist_cults").entry_count, 1);
    assert!(by_title("fetishist_cults").references.contains("cult"));
    let isolationism = by_title("isolationism");
    assert_eq!(isolationism.entry_count, 1);
    assert!(isolationism.references.contains("iso"));
    let reforms = by_title("religious_reforms");
    assert_eq!(reforms.entry_count, 1);
    assert!(reforms.references.contains("reform"));
    assert!(reforms.pending_fields.contains("reform_a"));
    assert_eq!(by_title("religious_conversions").entry_count, 1);
    assert!(
        by_title("religious_conversions").entries[0]
            .references
            .contains(&"x".to_owned())
    );
    assert_eq!(report.counts.deferred_catalogs, 8);
    assert_eq!(report.counts.deferred_entries, 13);
    let _ = FaithSupportStatus::Deferred;
}

const FAITH_CANONICAL_DEFINES: &str = r#"
NDefines = {
    NCountry = { MAX_FERVOR = 100.0 },
    NReligion = {
        PIETY_COST = 0.5,
        KARMA_TOO_HIGH = 33,
        KARMA_TOO_LOW = -33,
        KARMA_JUST_RIGHT_HIGH = 33,
        KARMA_JUST_RIGHT_LOW = -33,
        STARTING_HARMONY = 50.0,
    },
}
"#;

const FAITH_CANONICAL_STATIC: &str = r#"
base_values = { monthly_fervor_increase = 1 }
positive_stability = { yearly_harmony = 0.25 }
positive_piety = { technology_cost = -0.1 }
negative_piety = {}
karma = {}
positive_karma = {}
negative_karma = {}
karma_just_right = {}
karma_too_high = {}
karma_too_low = {}
high_harmony = {}
low_harmony = {}
fervor = { build_cost = -0.001 }
church_power = {}
"#;

const FAITH_CANONICAL_RELIGIONS: &str = r#"
east = {
    defender_of_faith = yes
    harmonized_modifier = east_harmony
    p = { icon = 1 uses_piety = yes aspects_name = P_ASPECTS allowed_conversion = { f } }
    f = { icon = 2 fervor = yes }
    d = { icon = 3 uses_isolationism = yes }
}
"#;

const FAITH_CANONICAL_FERVOR: &str = r#"
fervor_trade = {
    cost = 8
    potential = { FROM = { NOT = { has_country_flag = buffed_fervor } } }
    trigger = {}
    effect = { global_trade_power = 0.1 trade_efficiency = 0.1 global_trade_goods_size_modifier = 0.05 }
    ai_will_do = { factor = 1 modifier = { factor = 2 is_at_war = yes } }
}
"#;

#[test]
fn faith_semantics_fingerprint_ignores_paths_display_and_ai_and_tracks_rules() {
    use augustus_core::{
        FaithAssemblyReport, FaithResourceKind, FaithSupportStatus,
        lockstep::content_fingerprint,
        script::{Factor, TriggerExpr, WeightSpec},
    };
    let files = [
        ("common/defines.lua", FAITH_CANONICAL_DEFINES),
        (
            "common/static_modifiers/00_faith.txt",
            FAITH_CANONICAL_STATIC,
        ),
        ("common/religions/00_faith.txt", FAITH_CANONICAL_RELIGIONS),
        ("common/fervor/00_focus.txt", FAITH_CANONICAL_FERVOR),
    ];
    let (base_catalog, _) = declaration_catalog(&files, &[]);
    let base_world = opening(&[], "1444.11.11")
        .into_world()
        .with_script_catalog(base_catalog.clone());
    let content = content_fingerprint(&base_world).unwrap();
    let changed_content = |catalog: augustus_core::script::ScriptCatalog| {
        let world = base_world.clone().with_script_catalog(catalog);
        content.diff_domains(&content_fingerprint(&world).unwrap())
    };

    // 未使用的路径、报告、显示键、AI 权重与缺口路径不进入新投影。
    let mut display = base_catalog.clone();
    display.faith_report = FaithAssemblyReport {
        counts: augustus_core::FaithAssemblyCounts {
            religions: 999,
            ..Default::default()
        },
        ..Default::default()
    };
    display
        .faith_rules
        .features
        .get_mut("p")
        .unwrap()
        .deferred_keys
        .push("aspects_name".into());
    display
        .faith_rules
        .features
        .get_mut("p")
        .unwrap()
        .unknown_keys
        .push("unused_display_key".into());
    display
        .faith_rules
        .groups
        .get_mut("east")
        .unwrap()
        .unknown_keys
        .push("unused_group_key".into());
    display
        .faith_rules
        .foci
        .get_mut("fervor_trade")
        .unwrap()
        .ai_will_do = WeightSpec {
        base_milli: 42_000,
        modifiers: vec![Factor {
            trigger: TriggerExpr::Always(false),
            factor_milli: 7,
        }],
    };
    display
        .faith_rules
        .passive
        .get_mut("positive_piety")
        .unwrap()
        .unsupported_keys
        .push("display_only".into());
    let deferred = display.faith_rules.features.get_mut("d").unwrap();
    deferred.support.gaps[0].path = "changed/source/path.txt".into();
    assert_eq!(changed_content(display), Vec::<String>::new());

    // 同语义内容改文件名与注释应相等。
    let renamed_owned = [
        (
            "common/defines.lua".to_owned(),
            FAITH_CANONICAL_DEFINES.to_owned(),
        ),
        (
            "common/static_modifiers/renamed_static.txt".to_owned(),
            format!("# comment\n{FAITH_CANONICAL_STATIC}"),
        ),
        (
            "common/religions/renamed_religion.txt".to_owned(),
            format!(
                "\n# another comment\n{}",
                FAITH_CANONICAL_RELIGIONS
                    .replace("icon = 1", "icon = 91")
                    .replace("icon = 2", "icon = 92")
                    .replace("P_ASPECTS", "RENAMED_LOCALISATION")
            ),
        ),
        (
            "common/fervor/renamed_focus.txt".to_owned(),
            format!("{FAITH_CANONICAL_FERVOR}# tail comment\n"),
        ),
    ];
    let renamed_files: Vec<(&str, &str)> = renamed_owned
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let (renamed, _) = declaration_catalog(&renamed_files, &[]);
    assert_eq!(changed_content(renamed), Vec::<String>::new());

    // 语义变更必须只改变 faith_rules 域。
    let mut cost = base_catalog.clone();
    cost.faith_rules
        .foci
        .get_mut("fervor_trade")
        .unwrap()
        .cost_micro = Some(7_000_000);
    assert_eq!(changed_content(cost), ["faith_rules"]);

    let mut effects = base_catalog.clone();
    effects
        .faith_rules
        .foci
        .get_mut("fervor_trade")
        .unwrap()
        .effect_modifiers[0]
        .1 = augustus_core::ModifierValue::Permille(200);
    assert_eq!(changed_content(effects), ["faith_rules"]);

    let mut gate = base_catalog.clone();
    gate.faith_rules
        .foci
        .get_mut("fervor_trade")
        .unwrap()
        .potential = TriggerExpr::HasCountryFlag("other_flag".into());
    assert_eq!(changed_content(gate), ["faith_rules"]);

    let mut trigger = base_catalog.clone();
    trigger
        .faith_rules
        .foci
        .get_mut("fervor_trade")
        .unwrap()
        .trigger = TriggerExpr::Always(false);
    assert_eq!(changed_content(trigger), ["faith_rules"]);

    let mut support = base_catalog.clone();
    support
        .faith_rules
        .foci
        .get_mut("fervor_trade")
        .unwrap()
        .support
        .status = FaithSupportStatus::Blocked;
    assert_eq!(changed_content(support), ["faith_rules"]);

    let mut switcher = base_catalog.clone();
    switcher
        .faith_rules
        .features
        .get_mut("p")
        .unwrap()
        .switches
        .insert(
            FaithResourceKind::Piety,
            augustus_core::FaithSwitchState::No,
        );
    assert_eq!(changed_content(switcher), ["faith_rules"]);

    let mut allowed = base_catalog.clone();
    allowed
        .faith_rules
        .features
        .get_mut("p")
        .unwrap()
        .allowed_conversion
        .push("d".into());
    assert_eq!(changed_content(allowed), ["faith_rules"]);

    let mut passive = base_catalog.clone();
    passive
        .faith_rules
        .passive
        .get_mut("positive_piety")
        .unwrap()
        .modifiers[0]
        .1 = augustus_core::ModifierValue::Permille(-200);
    assert_eq!(changed_content(passive), ["faith_rules"]);

    let mut income = base_catalog.clone();
    income
        .faith_rules
        .static_income
        .get_mut("positive_stability")
        .unwrap()
        .values
        .insert(FaithResourceKind::Harmony, 500_000);
    assert_eq!(changed_content(income), ["faith_rules"]);

    let param_files = [
        (
            "common/defines.lua".to_owned(),
            FAITH_CANONICAL_DEFINES.replace("PIETY_COST = 0.5", "PIETY_COST = 0.25"),
        ),
        (
            "common/static_modifiers/00_faith.txt".to_owned(),
            FAITH_CANONICAL_STATIC.to_owned(),
        ),
        (
            "common/religions/00_faith.txt".to_owned(),
            FAITH_CANONICAL_RELIGIONS.to_owned(),
        ),
        (
            "common/fervor/00_focus.txt".to_owned(),
            FAITH_CANONICAL_FERVOR.to_owned(),
        ),
    ];
    let refs: Vec<(&str, &str)> = param_files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let (param_changed, _) = declaration_catalog(&refs, &[]);
    assert_eq!(changed_content(param_changed), ["faith_rules"]);
}

#[test]
fn faith_triggers_effects_and_macros_compile_with_strict_diagnostics() {
    use augustus_core::FaithResourceKind;
    use augustus_core::script::{
        CompareOp, EffectStmt as E, FervorSelector, Metric, ScopeRef, TriggerExpr as T,
    };

    let files = [
        (
            "common/religions/00_faith.txt",
            r#"
group_one = {
    sunni = { icon = 1 uses_piety = yes }
    buddhist = { icon = 2 uses_karma = yes }
    confucian = { icon = 3 uses_harmony = yes }
    reformed = { icon = 4 fervor = yes }
    plain = { icon = 5 }
}
"#,
        ),
        (
            "common/scripted_effects/01_faith.txt",
            r#"
change_piety_effect = { add_piety = $amount$ }
double_signed = { add_piety = -$amount$ }
signed_piety = { add_piety = $SIGN$0.1 }
faith_gain = { add_piety = $AMOUNT$ }
faith_broken = { add_piety = $UNCLOSED }
"#,
        ),
        (
            "events/faith_script.txt",
            r#"
country_event = {
    id = faith.triggers
    is_triggered_only = yes
    trigger = {
        uses_piety = yes
        uses_karma = no
        uses_fervor = yes
        uses_harmony = no
        piety = 0.5
        karma >= -50
        harmony = 85
        fervor < 40
        NOT = { uses_fervor = no }
        has_active_fervor = no
        has_active_fervor = yes
        has_active_fervor = fervor_trade
        capital_scope = { is_reformation_center = yes }
        is_reformation_center = no
        is_defender_of_faith = yes
    }
    immediate = {
        add_piety = 0.10
        add_karma = -10
        add_harmony = 5
        add_fervor = 25
        change_religion = catholic
        change_religion = ROOT
        change_religion = FROM
        change_religion = event_target:the_target
        change_religion = emperor
        add_church_power = 25
        add_active_fervor = fervor_trade
        change_personal_deity = shiva
    }
    option = { name = ok }
}
country_event = {
    id = faith.macros
    is_triggered_only = yes
    trigger = { always = yes }
    immediate = {
        faith_gain = { AMOUNT = 0.25 }
        faith_gain = { AMOUNT = -0.25 }
        double_signed = { amount = 0.1 }
        change_piety_effect = { amount = 0.1 }
        signed_piety = { SIGN = - }
        signed_piety = { SIGN = + }
        faith_gain = { }
        faith_gain = { AMOUNT = 1 AMOUNT = 2 }
        faith_gain = { AMOUNT = { value = 1 } }
        faith_broken = yes
        change_piety_effect = { amount = 0.0000001 }
        change_piety_effect = { amount = nope }
        double_signed = { amount = -0.1 }
    }
    option = { name = ok }
}
country_event = {
    id = faith.invalid
    is_triggered_only = yes
    trigger = {
        uses_piety = maybe
        piety = 0.0000001
        piety = { value = 0.5 }
        harmony = nope
        has_active_fervor = { }
        is_reformation_center = maybe
    }
    immediate = {
        add_piety = { value = 1 }
        add_karma = nope
        add_fervor = 0.0000001
        change_religion = variable:ruler_religion
        change_religion = { name = catholic }
        change_religion = yes
    }
    option = { name = ok }
}
country_event = {
    id = faith.unsupported
    is_triggered_only = yes
    trigger = {
        uses_devotion = yes
        has_personal_deity = shiva
        num_of_aspects = 3
        has_unlocked_cult = yemoja_cult
        has_church_aspect = pacifism_aspect
    }
    immediate = { add_devotion = 5 add_republican_tradition = 2 update_fervor_effects = yes }
    option = { name = ok }
}
"#,
        ),
    ];
    let (catalog, diagnostics) = declaration_catalog(&files, &[]);

    let triggers = &catalog.events["faith.triggers"].trigger;
    let T::And(terms) = triggers else {
        panic!("expected AND trigger: {triggers:?}");
    };
    assert_eq!(
        terms,
        &vec![
            T::UsesFaithResource(FaithResourceKind::Piety),
            T::Not(Box::new(T::UsesFaithResource(FaithResourceKind::Karma))),
            T::UsesFaithResource(FaithResourceKind::Fervor),
            T::Not(Box::new(T::UsesFaithResource(FaithResourceKind::Harmony))),
            T::Compare(
                Metric::FaithResource(FaithResourceKind::Piety),
                CompareOp::Ge,
                500_000,
            ),
            T::Compare(
                Metric::FaithResource(FaithResourceKind::Karma),
                CompareOp::Ge,
                -50_000_000,
            ),
            T::Compare(
                Metric::FaithResource(FaithResourceKind::Harmony),
                CompareOp::Ge,
                85_000_000,
            ),
            T::Compare(
                Metric::FaithResource(FaithResourceKind::Fervor),
                CompareOp::Lt,
                40_000_000,
            ),
            T::Not(Box::new(T::Not(Box::new(T::UsesFaithResource(
                FaithResourceKind::Fervor
            ))))),
            T::HasActiveFervor(FervorSelector::None),
            T::HasActiveFervor(FervorSelector::Any),
            T::HasActiveFervor(FervorSelector::Focus("fervor_trade".into())),
            T::Scope(ScopeRef::Capital, Box::new(T::IsReformationCenter)),
            T::Not(Box::new(T::IsReformationCenter)),
            T::DefenderOfFaith,
        ]
    );
    assert_eq!(
        catalog.events["faith.triggers"].immediate,
        vec![
            E::AddFaithResource {
                kind: FaithResourceKind::Piety,
                delta_micro: 100_000,
            },
            E::AddFaithResource {
                kind: FaithResourceKind::Karma,
                delta_micro: -10_000_000,
            },
            E::AddFaithResource {
                kind: FaithResourceKind::Harmony,
                delta_micro: 5_000_000,
            },
            E::AddFaithResource {
                kind: FaithResourceKind::Fervor,
                delta_micro: 25_000_000,
            },
            E::ChangeReligion("catholic".into()),
            E::ChangeReligionScoped(ScopeRef::Root),
            E::ChangeReligionScoped(ScopeRef::From),
            E::ChangeReligionScoped(ScopeRef::EventTarget("the_target".into())),
            E::ChangeReligionScoped(ScopeRef::Emperor),
            E::AddFaithResource {
                kind: FaithResourceKind::ChurchPower,
                delta_micro: 25_000_000
            },
            E::UnsupportedNamed("add_active_fervor".into()),
            E::UnsupportedNamed("change_personal_deity".into()),
        ]
    );

    let macro_immediate = &catalog.events["faith.macros"].immediate;
    let expected_prefix = [
        E::AddFaithResource {
            kind: FaithResourceKind::Piety,
            delta_micro: 250_000,
        },
        E::AddFaithResource {
            kind: FaithResourceKind::Piety,
            delta_micro: -250_000,
        },
        E::AddFaithResource {
            kind: FaithResourceKind::Piety,
            delta_micro: -100_000,
        },
        E::AddFaithResource {
            kind: FaithResourceKind::Piety,
            delta_micro: 100_000,
        },
        E::AddFaithResource {
            kind: FaithResourceKind::Piety,
            delta_micro: -100_000,
        },
        E::AddFaithResource {
            kind: FaithResourceKind::Piety,
            delta_micro: 100_000,
        },
    ];
    assert_eq!(&macro_immediate[..expected_prefix.len()], &expected_prefix);
    assert_eq!(
        macro_immediate
            .iter()
            .filter(|effect| matches!(effect, E::Unsupported))
            .count(),
        4,
        "{macro_immediate:?}"
    );
    assert_eq!(
        macro_immediate
            .iter()
            .filter(|effect| matches!(
                effect,
                E::InvalidFaithEffect(key) if key == "add_piety"
            ))
            .count(),
        3,
        "{macro_immediate:?}"
    );

    let invalid_trigger = &catalog.events["faith.invalid"].trigger;
    let T::And(terms) = invalid_trigger else {
        panic!("expected AND trigger: {invalid_trigger:?}");
    };
    assert_eq!(terms.len(), 6);
    assert!(terms.iter().all(|term| matches!(term, T::Unsupported)));
    assert_eq!(
        catalog.events["faith.invalid"].immediate,
        vec![
            E::InvalidFaithEffect("add_piety".into()),
            E::InvalidFaithEffect("add_karma".into()),
            E::InvalidFaithEffect("add_fervor".into()),
            E::InvalidFaithEffect("change_religion".into()),
            E::InvalidFaithEffect("change_religion".into()),
            E::InvalidFaithEffect("change_religion".into()),
        ]
    );

    let unsupported_trigger = &catalog.events["faith.unsupported"].trigger;
    let T::And(terms) = unsupported_trigger else {
        panic!("expected AND trigger: {unsupported_trigger:?}");
    };
    assert_eq!(
        terms.as_slice(),
        &[
            T::Unsupported,
            T::Unsupported,
            T::AspectCount(3),
            T::Unsupported,
            T::HasAspect("pacifism_aspect".into(), false)
        ]
    );
    assert_eq!(
        catalog.events["faith.unsupported"].immediate,
        vec![
            E::AddDevotion(5000),
            E::AddRepublicanTradition(2000),
            E::UnsupportedNamed("update_fervor_effects".into()),
        ]
    );

    let invalid_keys = |key: &str| {
        diagnostics
            .iter()
            .filter(|diagnostic| {
                matches!(
                    diagnostic,
                    ScriptDiagnostic::InvalidValue { key: found, .. } if found == key
                )
            })
            .count()
    };
    for key in [
        "uses_piety",
        "harmony",
        "has_active_fervor",
        "is_reformation_center",
        "add_piety",
        "add_karma",
        "add_fervor",
        "change_religion",
    ] {
        assert!(
            invalid_keys(key) > 0,
            "missing invalid diagnostic for {key}"
        );
    }
    assert_eq!(invalid_keys("piety"), 2);
    assert_eq!(invalid_keys("add_piety"), 1);
    assert_eq!(invalid_keys("add_piety@change_piety_effect"), 2);
    assert_eq!(invalid_keys("add_piety@double_signed"), 1);
    assert_eq!(invalid_keys("change_religion"), 3);
    for key in [
        "add_active_fervor",
        "change_personal_deity",
        "update_fervor_effects",
        "uses_devotion",
        "has_personal_deity",
        "has_unlocked_cult",
    ] {
        assert!(
            diagnostics.iter().any(|diagnostic| matches!(
                diagnostic,
                ScriptDiagnostic::UnknownStatement { key: found, .. } if found == key
            )),
            "missing unknown diagnostic for {key}"
        );
    }
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::InvalidValue { key, value, .. }
            if key == "faith_gain" && value == "$AMOUNT$"
    )));
    for expected in [
        "faith_broken[malformed_placeholder]",
        "faith_gain[duplicate:AMOUNT]",
        "faith_gain[non_scalar:AMOUNT]",
    ] {
        assert!(
            diagnostics.iter().any(|diagnostic| matches!(
                diagnostic,
                ScriptDiagnostic::UnsupportedParameterizedMacro { name, .. } if name == expected
            )),
            "missing macro diagnostic {expected}"
        );
    }
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::InvalidValue { key, .. }
            if key == "add_piety@change_piety_effect"
    )));
}

#[test]
fn faith_event_audit_locates_mixed_writes_options_after_and_mechanics() {
    use augustus_core::SupportGapCode;
    use augustus_core::script::{EffectStmt as E, ScriptSection, ScriptSupportCode};

    let files = [
        (
            "events/audit.txt",
            r#"
country_event = {
    id = audit.clean
    is_triggered_only = yes
    trigger = { uses_piety = yes }
    immediate = { add_piety = 0.1 set_country_flag = clean_immediate }
    option = { name = ok trigger = { always = yes } effect = { set_country_flag = picked } }
    after = { add_karma = 5 }
}
country_event = {
    id = audit.mixed
    is_triggered_only = yes
    trigger = { piety = 0.5 }
    immediate = { add_piety = 0.1 add_harmonization_progress = 25 }
    option = { name = ok }
}
country_event = {
    id = audit.all_bad
    is_triggered_only = yes
    trigger = { uses_fervor = yes }
    option = { name = first effect = { some_future_effect = yes } }
    option = { name = second effect = { add_harmonization_progress = 5 } }
}
country_event = {
    id = audit.mixed_options
    is_triggered_only = yes
    trigger = { uses_fervor = yes }
    option = { name = bad effect = { add_harmonization_progress = 5 } }
    option = { name = good effect = { add_piety = 0.1 } }
}
country_event = {
    id = audit.after_bad
    is_triggered_only = yes
    trigger = { uses_karma = yes }
    immediate = { add_karma = 5 }
    option = { name = good effect = { set_country_flag = nope } }
    after = { remove_country_modifier = missing_modifier }
}
country_event = {
    id = audit.nested
    is_triggered_only = yes
    trigger = { uses_piety = yes }
    immediate = { country_event = { id = audit.target days = 0 } }
}
country_event = {
    id = audit.target
    is_triggered_only = yes
    trigger = { always = yes }
    immediate = { set_country_flag = target_immediate }
    option = { name = good effect = { set_country_flag = target_good } }
    option = { name = bad effect = { add_patriarch_authority = 5 } }
}
country_event = {
    id = audit.cycle
    is_triggered_only = yes
    trigger = { uses_piety = yes }
    immediate = { country_event = { id = audit.cycle days = 1 } }
}
country_event = {
    id = audit.missing_nested
    is_triggered_only = yes
    trigger = { uses_piety = yes }
    immediate = { country_event = { id = audit.absent days = 1 } }
}
country_event = {
    id = audit.dynamic_trigger
    is_triggered_only = yes
    trigger = { OR = { uses_piety = yes some_unknown_trigger = yes } }
    immediate = { add_piety = 0.1 }
    option = { name = ok }
}
country_event = {
    id = audit.ai
    is_triggered_only = yes
    trigger = { uses_piety = yes }
    option = {
        name = ok
        trigger = { always = yes }
        ai_chance = { modifier = { factor = 1 some_unknown_weight_trigger = yes } }
        effect = { add_piety = 0.1 }
    }
}
country_event = {
    id = audit.reformation
    is_triggered_only = yes
    trigger = { capital_scope = { is_reformation_center = yes } }
    immediate = { set_country_flag = center }
    option = { name = ok }
}
country_event = {
    id = audit.dead_branch
    is_triggered_only = yes
    trigger = { uses_piety = yes }
    immediate = {
        if = { limit = { always = no } add_harmonization_progress = 5 }
        add_piety = 0.1
    }
    option = { name = ok }
}
country_event = {
    id = audit.live_branch
    is_triggered_only = yes
    trigger = { uses_piety = yes }
    immediate = {
        if = { limit = { uses_piety = yes } add_harmonization_progress = 5 }
        add_piety = 0.1
    }
    option = { name = ok }
}
country_event = {
    id = audit.modifier
    is_triggered_only = yes
    trigger = { uses_piety = yes }
    immediate = { add_country_modifier = { name = missing_modifier duration = 10 } }
    option = { name = ok }
}
country_event = {
    id = audit.unsupported_trigger
    is_triggered_only = yes
    trigger = { has_personal_deity = shiva }
    immediate = { add_piety = 0.1 }
    option = { name = ok }
}
country_event = {
    id = audit.mtth_bad
    is_triggered_only = no
    trigger = { always = yes }
    mean_time_to_happen = {
        days = 10
        modifier = { factor = 0.5 uses_piety = yes some_unknown_chance = yes }
    }
    immediate = { add_piety = 0.1 }
    option = { name = ok }
}
"#,
        ),
        (
            "decisions/audit.txt",
            r#"
country_decisions = {
    dec_clean = {
        potential = { piety = 0.5 }
        allow = { uses_piety = yes }
        effect = { add_piety = -0.1 }
        ai_will_do = { factor = 1 }
    }
    dec_mixed = {
        potential = { uses_karma = yes }
        allow = { always = yes }
        effect = { add_karma = 5 add_patriarch_authority = 5 }
        ai_will_do = { factor = 1 }
    }
    dec_ai = {
        potential = { uses_piety = yes }
        allow = { always = yes }
        effect = { add_piety = 0.1 }
        ai_will_do = { modifier = { factor = 1 some_unknown_ai = yes } }
    }
}
"#,
        ),
        (
            "common/government_mechanics/01_faith_mix.txt",
            r#"
faith_mix_mechanic = {
    available = { always = yes }
    powers = { faith_power = { max = 100 } }
    interactions = {
        invite_cardinal = {
            cost_type = faith_power
            cost = 10
            cooldown_years = 0
            trigger = { always = yes }
            effect = {
                if = {
                    limit = { always = yes }
                    add_fervor = 20
                }
                else = {
                    add_harmonization_progress = 25
                    add_patriarch_authority = 0.1
                }
            }
        }
        undeclared_faith = {
            cooldown_years = 0
            trigger = { always = yes }
            effect = { add_piety = -0.1 }
        }
        mixed_faith = {
            cost_type = faith_power
            cost = 10
            cooldown_years = 0
            trigger = { always = yes }
            effect = { add_piety = -0.1 }
        }
        reward_only = {
            cost_type = faith_power
            cost = 10
            cooldown_years = 0
            trigger = { always = yes }
            effect = { add_fervor = 20 }
        }
        faith_triggered = {
            cooldown_years = 0
            trigger = { uses_piety = yes }
            effect = { add_piety = 0.1 }
        }
    }
}
"#,
        ),
    ];
    let (catalog, _) = declaration_catalog(&files, &[]);

    let clean = catalog.audit_event("audit.clean").unwrap();
    assert!(clean.is_supported(), "{clean:?}");
    assert!(clean.dispatchable());
    assert!(clean.reads_faith_trigger);
    assert_eq!(clean.option_mask(), vec![true]);
    assert_eq!(clean.legal_option_indices(), vec![0]);
    assert!(clean.immediate.has_faith_write());
    assert_eq!(clean.after.faith_writes.len(), 1);

    let mixed = catalog.audit_event("audit.mixed").unwrap();
    assert!(!mixed.is_supported());
    assert!(mixed.immediate.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedFaithEffect
            && gap.key.as_deref() == Some("add_harmonization_progress")
            && gap.section == ScriptSection::Immediate
            && gap.path.contains("events/audit.mixed.immediate[1]")
    }));
    assert!(mixed.immediate.has_unsupported_faith_write());
    assert!(mixed
        .immediate
        .faith_writes
        .iter()
        .any(|write| matches!(write, augustus_core::script::FaithWriteRef::Unsupported(key) if key == "add_harmonization_progress")));

    let all_bad = catalog.audit_event("audit.all_bad").unwrap();
    assert!(all_bad.all_options_blocked());
    assert_eq!(all_bad.option_mask(), vec![false, false]);
    assert!(!all_bad.is_supported());

    let mixed_options = catalog.audit_event("audit.mixed_options").unwrap();
    assert_eq!(mixed_options.option_mask(), vec![false, true]);
    assert_eq!(mixed_options.legal_option_indices(), vec![1]);
    assert!(mixed_options.is_supported());
    assert!(!mixed_options.all_options_blocked());

    let after_bad = catalog.audit_event("audit.after_bad").unwrap();
    assert!(!after_bad.after.is_supported());
    assert!(after_bad.after.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnknownModifier
            && gap.key.as_deref() == Some("missing_modifier")
            && gap.path.contains("events/audit.after_bad.after[0]")
    }));
    assert_eq!(after_bad.option_mask(), vec![false]);
    assert!(!after_bad.is_supported());

    let nested = catalog.audit_event("audit.nested").unwrap();
    assert!(!nested.is_supported());
    assert!(nested.immediate.scheduled_events.contains("audit.target"));
    assert!(nested.immediate.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedFaithEffect
            && gap.key.as_deref() == Some("add_patriarch_authority")
            && gap.section == ScriptSection::NestedEvent
            && gap.path.contains(
                "events/audit.nested.immediate[0].event[audit.target].option[1].effect[0]",
            )
    }));

    let cycle = catalog.audit_event("audit.cycle").unwrap();
    assert!(cycle.immediate.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::CyclicEvent && gap.key.as_deref() == Some("audit.cycle")
    }));
    assert!(!cycle.is_supported());

    let missing_nested = catalog.audit_event("audit.missing_nested").unwrap();
    assert!(missing_nested.immediate.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnknownEvent && gap.key.as_deref() == Some("audit.absent")
    }));

    let dynamic_trigger = catalog.audit_event("audit.dynamic_trigger").unwrap();
    assert!(!dynamic_trigger.trigger_clean());
    assert!(!dynamic_trigger.is_supported());
    assert!(dynamic_trigger.trigger_gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedTrigger
            && gap.path.contains("events/audit.dynamic_trigger.trigger")
    }));

    let ai = catalog.audit_event("audit.ai").unwrap();
    assert!(ai.is_supported());
    assert!(ai.options[0].executable());
    assert!(!ai.options[0].ai_gaps.is_empty());
    assert!(
        ai.options[0]
            .ai_gaps
            .iter()
            .all(|gap| gap.code == ScriptSupportCode::UnsupportedAi && !gap.code.is_blocking())
    );

    let reformation = catalog.audit_event("audit.reformation").unwrap();
    assert!(reformation.reads_faith_trigger);
    assert!(reformation.is_supported());

    let dead = catalog.audit_event("audit.dead_branch").unwrap();
    assert!(
        dead.immediate.gaps.iter().any(|gap| {
            gap.code == ScriptSupportCode::UnsupportedFaithEffect
                && gap
                    .path
                    .contains("events/audit.dead_branch.immediate[0].if[0].body[0]")
        }),
        "{dead:?}"
    );
    let live = catalog.audit_event("audit.live_branch").unwrap();
    assert!(!live.is_supported());
    assert!(live.immediate.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedFaithEffect
            && gap
                .path
                .contains("events/audit.live_branch.immediate[0].if[0].body[0]")
    }));

    let modifier = catalog.audit_event("audit.modifier").unwrap();
    assert!(modifier.immediate.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnknownModifier
            && gap.path.contains("events/audit.modifier.immediate[0]")
    }));

    let unsupported_trigger = catalog.audit_event("audit.unsupported_trigger").unwrap();
    assert!(!unsupported_trigger.reads_faith_trigger);
    assert!(!unsupported_trigger.is_supported());
    assert!(
        unsupported_trigger
            .trigger_gaps
            .iter()
            .any(|gap| gap.code == ScriptSupportCode::UnsupportedTrigger)
    );

    let mtth_bad = catalog.audit_event("audit.mtth_bad").unwrap();
    assert!(mtth_bad.reads_faith_trigger);
    assert!(!mtth_bad.is_supported());
    assert!(mtth_bad.trigger_gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedTrigger
            && gap.path.contains("events/audit.mtth_bad.mtth.modifier[0]")
    }));

    let dec_clean = catalog.audit_decision("dec_clean").unwrap();
    assert!(dec_clean.is_supported());
    assert!(dec_clean.reads_faith_trigger);
    assert_eq!(dec_clean.effect.faith_writes.len(), 1);
    let dec_mixed = catalog.audit_decision("dec_mixed").unwrap();
    assert!(!dec_mixed.is_supported());
    assert!(dec_mixed.effect.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedFaithEffect
            && gap.key.as_deref() == Some("add_patriarch_authority")
            && gap.path.contains("decisions/dec_mixed.effect[1]")
    }));
    let dec_ai = catalog.audit_decision("dec_ai").unwrap();
    assert!(dec_ai.is_supported());
    assert!(!dec_ai.ai_gaps.is_empty());

    let raw = catalog.audit_effects(&[
        E::ChangeReligion("ROOT".into()),
        E::AddFaithResource {
            kind: augustus_core::FaithResourceKind::Piety,
            delta_micro: 100_000,
        },
    ]);
    assert!(!raw.is_supported());
    assert!(raw.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedReligionTarget
            && gap.key.as_deref() == Some("ROOT")
    }));

    assert!(catalog.mechanic_support("faith_mix_mechanic").supported);
    let invite = catalog.interaction_support("faith_mix_mechanic", "invite_cardinal");
    assert!(!invite.supported, "{invite:?}");
    assert!(invite.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnsupportedEffect
            && gap.detail.as_deref() == Some("add_harmonization_progress")
    }));
    assert!(invite.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnsupportedEffect
            && gap.detail.as_deref() == Some("add_patriarch_authority")
    }));
    let undeclared = catalog.interaction_support("faith_mix_mechanic", "undeclared_faith");
    assert!(!undeclared.supported);
    assert!(undeclared.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnsupportedCost
            && gap.detail.as_deref() == Some("undeclared_cost:add_piety")
    }));
    let mixed_faith = catalog.interaction_support("faith_mix_mechanic", "mixed_faith");
    assert!(!mixed_faith.supported);
    assert!(mixed_faith.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnsupportedCost
            && gap.detail.as_deref() == Some("mixed_faith_cost:add_piety")
    }));
    let reward = catalog.interaction_support("faith_mix_mechanic", "reward_only");
    assert!(reward.supported, "{reward:?}");
    let triggered = catalog.interaction_support("faith_mix_mechanic", "faith_triggered");
    assert!(triggered.supported, "{triggered:?}");
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_eu4_faith_scripts_audit_reports_blocks_and_locations() {
    use std::path::PathBuf;

    let root = std::env::var_os("EU4_GAME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"D:\Home\EU4\eu4-runtime"));
    assert!(root.join("events").is_dir());
    let (catalog, diagnostics) = crate::compile_script_catalog(&ContentStack::single_base(&root));
    let mut reads_faith = 0usize;
    let mut supported = 0usize;
    let mut blocked = 0usize;
    let mut with_faith_write = 0usize;
    let mut scheduled_nested = 0usize;
    let mut scoped_religion = 0usize;
    fn contains_scoped(effects: &[EffectStmt]) -> bool {
        effects.iter().any(|effect| match effect {
            EffectStmt::ChangeReligionScoped(_) => true,
            EffectStmt::Scope(_, body) => contains_scoped(body),
            EffectStmt::If {
                branches,
                otherwise,
            } => {
                branches.iter().any(|(_, body)| contains_scoped(body)) || contains_scoped(otherwise)
            }
            EffectStmt::Random { body, .. }
            | EffectStmt::EveryProvince { body, .. }
            | EffectStmt::EveryOwnedProvince { body, .. }
            | EffectStmt::RandomOwnedProvince { body, .. }
            | EffectStmt::EveryCountry { body, .. }
            | EffectStmt::RandomCountry { body, .. }
            | EffectStmt::EveryNeighborCountry { body, .. }
            | EffectStmt::EveryNeighborProvince { body, .. }
            | EffectStmt::EverySubjectCountry { body, .. }
            | EffectStmt::EveryElector { body, .. } => contains_scoped(body),
            EffectStmt::RandomList(items) => items.iter().any(|(_, body)| contains_scoped(body)),
            _ => false,
        })
    }
    for (id, event) in &catalog.events {
        let audit = catalog.audit_event(id).expect("event audit exists");
        if audit.reads_faith_trigger {
            reads_faith += 1;
            if audit.is_supported() {
                supported += 1;
            } else {
                blocked += 1;
            }
            for gap in audit
                .immediate
                .gaps
                .iter()
                .chain(audit.after.gaps.iter())
                .chain(audit.trigger_gaps.iter())
            {
                assert!(
                    gap.path.contains(id.as_str()),
                    "unlocatable gap for {id}: {gap:?}"
                );
            }
        }
        if audit.immediate.has_faith_write() || audit.after.has_faith_write() {
            with_faith_write += 1;
        }
        scheduled_nested +=
            audit.immediate.scheduled_events.len() + audit.after.scheduled_events.len();
        if contains_scoped(&event.immediate)
            || contains_scoped(&event.after)
            || event
                .options
                .iter()
                .any(|option| contains_scoped(&option.effect))
        {
            scoped_religion += 1;
        }
    }
    let invalid_faith = diagnostics
        .iter()
        .filter(|diagnostic| {
            matches!(
                diagnostic,
                ScriptDiagnostic::InvalidValue { key, .. }
                    if key == "change_religion"
            )
        })
        .count();
    let mut decisions_relevant = 0usize;
    let mut decisions_supported = 0usize;
    for (id, decision) in &catalog.decisions {
        if !decision.references_faith_lexeme() {
            continue;
        }
        decisions_relevant += 1;
        if catalog
            .audit_decision(id)
            .is_some_and(|audit| audit.is_supported())
        {
            decisions_supported += 1;
        }
    }
    let events_relevant = catalog
        .events
        .values()
        .filter(|event| event.references_faith_lexeme())
        .count();
    let options_total: usize = catalog
        .events
        .values()
        .map(|event| event.options.len())
        .sum();
    let option_audits: Vec<_> = catalog
        .events
        .keys()
        .filter_map(|id| catalog.audit_event(id))
        .collect();
    let options_executable: usize = option_audits
        .iter()
        .flat_map(|audit| audit.options.iter())
        .filter(|option| option.executable())
        .count();
    println!(
        "events={} events_relevant={events_relevant} reads_faith={reads_faith} supported={supported} blocked={blocked} with_faith_write={with_faith_write} scheduled_nested={scheduled_nested} scoped_religion_events={scoped_religion} invalid_change_religion={invalid_faith} decisions_relevant={decisions_relevant} decisions_supported={decisions_supported} options_total={options_total} options_executable={options_executable}",
        catalog.events.len(),
    );
    assert!(reads_faith > 0);
    assert!(supported > 0);
    assert!(with_faith_write > 0);
    assert!(scoped_religion > 0);
    assert!(events_relevant > 0);
    assert!(decisions_relevant > 0);
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_eu4_confucian_event_branches_and_trigger_prerequisites() {
    use augustus_core::debug::{DebugCommand, DebugContext, execute_debug};
    use augustus_core::{Command, EventSink, FaithResourceKind, Simulation, World};

    let root = std::env::var_os("EU4_GAME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"D:\Home\EU4\eu4-runtime"));
    assert!(root.join("events/Confucianism.txt").is_file());
    let dlc = tempfile::tempdir().unwrap();
    let mut layers = ContentStack::single_base(&root).layers().to_vec();
    layers.push(ContentLayer {
        id: "Mandate of Heaven".into(),
        kind: LayerKind::Dlc,
        source: MountSource::Directory(dlc.path().into()),
        replace_paths: vec![],
    });
    let opening = OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap()
    .0;
    let start = opening.start_date();
    let base = opening.state().clone();
    let catalog = base.script_catalog();
    assert!(catalog.enabled_dlcs.contains("Mandate of Heaven"));
    let event = catalog
        .events
        .get("confucian_events.19")
        .expect("real event compiled");
    let audit = catalog
        .audit_event("confucian_events.19")
        .expect("event audit exists");
    assert!(event.references_faith_lexeme());
    assert!(audit.trigger_clean(), "{:?}", audit.trigger_gaps);
    assert!(audit.is_supported(), "{audit:?}");
    assert_eq!(audit.option_mask(), vec![true, true]);
    assert_eq!(audit.legal_option_indices(), vec![0, 1]);
    assert!(!audit.all_options_blocked());

    let tag = base
        .country_entries()
        .find(|(tag, country)| {
            country.religion.as_deref() == Some("confucianism")
                && base.owned_land_provinces(tag).next().is_some()
        })
        .map(|(tag, _)| tag.clone())
        .expect("real confucian country");
    let scope = ScopeContext::country(&tag);
    let eval = Evaluator::new(&base, start, None);
    assert!(
        eval.eval_bool(&scope, &event.trigger),
        "trigger prerequisites should hold in the DLC-enabled opening world"
    );

    let mut no_dlc_catalog = (*catalog).clone();
    no_dlc_catalog.enabled_dlcs.remove("Mandate of Heaven");
    let no_dlc = base.clone().with_script_catalog(no_dlc_catalog);
    assert!(!Evaluator::new(&no_dlc, start, None).eval_bool(&scope, &event.trigger));
    let non_confucian = base
        .country_entries()
        .find(|(tag, country)| {
            country.religion.as_deref() != Some("confucianism")
                && base.owned_land_provinces(tag).next().is_some()
        })
        .map(|(tag, _)| tag.clone())
        .expect("real non-confucian country");
    assert!(
        !Evaluator::new(&base, start, None)
            .eval_bool(&ScopeContext::country(&non_confucian), &event.trigger)
    );

    let fire = |world: &mut World, simulation: &mut Simulation| {
        let mut player = Some(tag.clone());
        let mut tainted = false;
        let mut context =
            DebugContext::when_enabled(true, world, simulation, &mut player, &mut tainted).unwrap();
        execute_debug(
            &mut context,
            DebugCommand::Event {
                event_id: "confucian_events.19".into(),
                target: Some(tag.clone()),
            },
        )
        .unwrap();
    };

    let mut world_plus = base.clone();
    let before_plus = world_plus
        .faith_resource(&tag, FaithResourceKind::Harmony)
        .unwrap();
    let mut simulation_plus = Simulation::new(start);
    fire(&mut world_plus, &mut simulation_plus);
    let pending = world_plus
        .script_state()
        .pending_events
        .iter()
        .find(|pending| pending.event_id == "confucian_events.19")
        .expect("visible event pending")
        .clone();
    assert_eq!(
        Evaluator::new(&world_plus, start, None).legal_options(&pending),
        vec![0, 1]
    );
    let mut sink = EventSink::new(8);
    world_plus
        .execute_with_events(
            Command::ResolveEventOption {
                country: tag.clone(),
                instance_id: pending.instance_id,
                option_index: 0,
            },
            start,
            Some(&mut sink),
        )
        .unwrap();
    let after_plus = world_plus
        .faith_resource(&tag, FaithResourceKind::Harmony)
        .unwrap();
    let expected_plus = (i128::from(before_plus.value_micro) + 10_000_000).clamp(
        i128::from(before_plus.min_micro),
        i128::from(before_plus.max_micro),
    ) as i64;
    assert_eq!(after_plus.value_micro, expected_plus);
    let modifier = world_plus
        .script_state()
        .country_modifiers
        .get(&tag)
        .and_then(|modifiers| {
            modifiers
                .iter()
                .find(|modifier| modifier.id == "harmony_banned_book")
        })
        .expect("option A applies the banned-book modifier");
    assert_eq!(
        modifier.expires_on,
        start.checked_add_days(1825),
        "declared duration uses the shared day conversion"
    );
    assert!(
        !Evaluator::new(&world_plus, start, None).eval_bool(&scope, &event.trigger),
        "active banned-book modifier blocks re-firing"
    );

    let mut world_minus = base.clone();
    let before_minus = world_minus
        .faith_resource(&tag, FaithResourceKind::Harmony)
        .unwrap();
    let mut simulation_minus = Simulation::new(start);
    fire(&mut world_minus, &mut simulation_minus);
    let pending = world_minus
        .script_state()
        .pending_events
        .iter()
        .find(|pending| pending.event_id == "confucian_events.19")
        .expect("visible event pending")
        .clone();
    let mut sink = EventSink::new(8);
    world_minus
        .execute_with_events(
            Command::ResolveEventOption {
                country: tag.clone(),
                instance_id: pending.instance_id,
                option_index: 1,
            },
            start,
            Some(&mut sink),
        )
        .unwrap();
    let after_minus = world_minus
        .faith_resource(&tag, FaithResourceKind::Harmony)
        .unwrap();
    let expected_minus = (i128::from(before_minus.value_micro) - 10_000_000).clamp(
        i128::from(before_minus.min_micro),
        i128::from(before_minus.max_micro),
    ) as i64;
    assert_eq!(after_minus.value_micro, expected_minus);
    assert!(
        world_minus
            .script_state()
            .country_flags
            .get(&tag)
            .is_some_and(|flags| flags.contains("harmony_book_timer"))
    );
    assert!(
        world_minus
            .script_state()
            .country_modifiers
            .get(&tag)
            .is_none_or(|modifiers| modifiers
                .iter()
                .all(|modifier| modifier.id != "harmony_banned_book"))
    );
    let flag_date = world_minus
        .script_state()
        .country_flag_dates
        .get(&tag)
        .and_then(|flags| flags.get("harmony_book_timer"))
        .copied()
        .expect("flag date recorded");
    assert_eq!(flag_date, start);
    let before_threshold = start.checked_add_days(1824).unwrap();
    let at_threshold = start.checked_add_days(1825).unwrap();
    assert!(
        !Evaluator::new(&world_minus, before_threshold, None).eval_bool(&scope, &event.trigger),
        "timer flag blocks a second firing before the declared threshold"
    );
    assert!(
        Evaluator::new(&world_minus, at_threshold, None).eval_bool(&scope, &event.trigger),
        "timer flag opens a second firing at the declared threshold"
    );
}

const POLICY_DEFINES_PATCH_PATH: &str = "common/defines/00_policy_test.lua";
const POLICY_DEFINES_PATCH: &str = r#"
NDefines.NCountry.MAX_ACTIVE_POLICIES = 5
NDefines.NCountry.MINIMUM_POLICY_TIME = 10
NDefines.NCountry.POLICY_COST = 1
NDefines.NCountry.BASE_POSSIBLE_POLICIES = 3
NDefines.NCountry.BASE_FREE_POLICIES = 1
NDefines.NCountry.FREE_POLICIES_PER_CATEGORY = 1
"#;
const POLICY_IDEAS_PATH: &str = "common/ideas/00_policy_test_ideas.txt";
const POLICY_IDEAS: &str = r#"
trade_ideas = {
    category = DIP
    trade_idea = { trade_efficiency = 0.05 }
}
economic_ideas = {
    category = ADM
    economic_idea = { global_tax_modifier = 0.05 }
}
quality_ideas = {
    category = MIL
    quality_idea = { discipline = 0.05 }
}
triggered_ideas = {
    category = ADM
    trigger = { always = yes }
    triggered_idea = { global_tax_modifier = 0.01 }
}
"#;
const POLICY_MAIN_DECLARATIONS: &str = r#"
first_batch_act = {
    monarch_power = ADM
    potential = {
        has_idea_group = trade_ideas
        has_idea_group = economic_ideas
    }
    allow = {
        full_idea_group = trade_ideas
        full_idea_group = economic_ideas
    }
    global_tax_modifier = 0.15
    global_autonomy = -0.05
    effect = {}
    removed_effect = {}
    ai_will_do = {
        factor = 1
        modifier = {
            factor = 0.5
            NOT = { tax_income_percentage = 0.25 }
        }
    }
}
missing_hooks_act = {
    monarch_power = MIL
    potential = { always = yes }
    allow = { always = yes }
    discipline = 0.05
    ai_will_do = { factor = 1 }
}
empty_hooks_act = {
    monarch_power = DIP
    potential = { always = yes }
    allow = { always = yes }
    trade_efficiency = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
file_power_act = {
    monarch_power = DIP
    potential = { always = yes }
    allow = { always = yes }
    production_efficiency = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
alias_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_trade_goods_size_modifier = 0.15
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
missing_consumer_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    adm_tech_cost_modifier = -0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
guild_stipend = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    same_culture_advisor_cost = -0.175
    same_religion_advisor_cost = -0.125
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
invalid_modifier_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = not_a_number
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
unknown_gate_act = {
    monarch_power = ADM
    potential = { mystery_gate = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
empty_gate_act = {
    monarch_power = ADM
    potential = {}
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
negative_unknown_act = {
    monarch_power = ADM
    potential = { NOT = { has_active_policy = mandatory_service } }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
bad_gate_act = {
    monarch_power = ADM
    potential = { stability = not_a_number }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
effect_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = { add_country_modifier = { name = missing_policy_modifier duration = 30 } }
    removed_effect = { add_stability = 1 }
    ai_will_do = { factor = 1 }
}
missing_power_act = {
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
bad_power_act = {
    monarch_power = ECO
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
missing_allow_act = {
    monarch_power = ADM
    potential = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
duplicate_potential_act = {
    monarch_power = ADM
    potential = { always = yes }
    potential = { always = no }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#;

fn policy_idea_rules(names: &[&str]) -> augustus_core::IdeaRules {
    use augustus_core::{Idea, IdeaGroup, IdeaRules, MonarchPowerKind};
    let mut rules = IdeaRules::default();
    for name in names {
        rules.groups.insert(
            (*name).to_owned(),
            IdeaGroup {
                required_government_attribute: None,
                branch: MonarchPowerKind::Adm,
                ideas: vec![Idea {
                    id: format!("{name}_idea"),
                    icon: "unknown".into(),
                    effects: Vec::new(),
                }],
                bonus: Idea::default(),
            },
        );
    }
    rules
}

fn policy_linked_catalog(
    files: &[(&str, &str)],
    names: &[&str],
) -> (augustus_core::script::ScriptCatalog, Vec<ScriptDiagnostic>) {
    let (mut catalog, diagnostics) = declaration_catalog(files, &[]);
    let idea_rules = policy_idea_rules(names);
    let mut rules = std::mem::take(&mut catalog.policy_rules);
    let mut report = std::mem::take(&mut catalog.policy_report);
    super::policies::link(&mut rules, &mut report, Some(&catalog), Some(&idea_rules));
    catalog.policy_rules = rules;
    catalog.policy_report = report;
    (catalog, diagnostics)
}

fn policy_stack(files: &[(&str, &str)]) -> (ContentStack, tempfile::TempDir) {
    let overlay = tempfile::tempdir().unwrap();
    for (relative, text) in files {
        let file = overlay.path().join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:policy".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    (ContentStack::from_layers(layers), overlay)
}

#[test]
fn policy_declarations_use_declared_power_two_gates_and_three_values() {
    use augustus_core::{
        ModifierKey, ModifierValue, MonarchPowerKind, PolicyClass, PolicyConsumer,
        PolicyModifierState, PolicyParamScope, PolicyParamState, PolicySupportGapCode,
        PolicySupportStatus,
        script::{TriBool, TriggerExpr},
    };
    let files = [
        (POLICY_DEFINES_PATCH_PATH, POLICY_DEFINES_PATCH),
        (POLICY_IDEAS_PATH, POLICY_IDEAS),
        ("common/policies/00_adm.txt", POLICY_MAIN_DECLARATIONS),
    ];
    let (independent, _) = declaration_catalog(&files, &[]);
    let independent_rules = &independent.policy_rules;
    let independent_report = &independent.policy_report;
    assert_eq!(independent_report.params.len(), 6);
    for (field, key, scope, value) in [
        (
            augustus_core::PolicyParamField::PossiblePerKind,
            "BASE_POSSIBLE_POLICIES",
            PolicyParamScope::PerKind,
            Some(3),
        ),
        (
            augustus_core::PolicyParamField::FreePerKind,
            "BASE_FREE_POLICIES",
            PolicyParamScope::PerKind,
            Some(1),
        ),
        (
            augustus_core::PolicyParamField::AlternativeFree,
            "FREE_POLICIES_PER_CATEGORY",
            PolicyParamScope::PerKind,
            Some(1),
        ),
        (
            augustus_core::PolicyParamField::TotalLimit,
            "MAX_ACTIVE_POLICIES",
            PolicyParamScope::Global,
            Some(5),
        ),
        (
            augustus_core::PolicyParamField::MonthlyCost,
            "POLICY_COST",
            PolicyParamScope::Global,
            Some(1),
        ),
        (
            augustus_core::PolicyParamField::MinimumYears,
            "MINIMUM_POLICY_TIME",
            PolicyParamScope::Global,
            Some(10),
        ),
    ] {
        let record = independent_report
            .params
            .iter()
            .find(|record| record.field == field)
            .unwrap();
        assert_eq!(record.key, key);
        assert_eq!(record.section, "NCountry");
        assert_eq!(record.scope, scope);
        assert_eq!(record.state, PolicyParamState::Present);
        assert_eq!(record.value, value);
        assert_eq!(record.path, "common/defines.lua");
        assert_eq!(independent_rules.params.value(field), value);
    }
    assert_eq!(independent_report.counts.declarations, 17);
    assert_eq!(independent_report.counts.unique_ids, 17);
    assert_eq!(independent_report.counts.definitions, 13);
    assert_eq!(independent_report.counts.disabled, 4);
    assert_eq!(independent_report.counts.overrides, 0);
    assert_eq!(independent_report.counts.empty_effect_hooks, 11);
    assert_eq!(independent_report.counts.empty_removed_effect_hooks, 11);
    assert_eq!(independent_report.counts.missing_effect_hooks, 1);
    assert_eq!(independent_report.counts.missing_removed_effect_hooks, 1);
    assert_eq!(independent_report.counts.missing_effect_hooks, 1);
    assert_eq!(
        independent_report.model_deferred,
        [
            "free_policy_priority",
            "first_month_prepay",
            "policy_arrears",
            "tax_order",
        ]
    );
    assert!(!independent_report.idea_groups_linked);
    assert_eq!(
        independent_report.unresolved,
        ["first_batch_act".to_owned()]
    );
    assert_eq!(
        independent_report.unresolved_groups,
        ["economic_ideas".to_owned(), "trade_ideas".to_owned()]
            .into_iter()
            .collect()
    );
    assert_eq!(independent_report.counts.has_idea_group_references, 2);
    assert_eq!(independent_report.counts.full_idea_group_references, 2);
    assert_eq!(independent_report.counts.unresolved_gate_references, 4);
    let independent_first = independent_rules.definition("first_batch_act").unwrap();
    assert_eq!(independent_first.power, MonarchPowerKind::Adm);
    assert_eq!(independent_first.class, PolicyClass::Unresolved);
    assert_eq!(
        independent_first.support.status,
        PolicySupportStatus::Deferred
    );
    assert!(independent_first.support.has_gap(
        PolicySupportGapCode::UnresolvedReference,
        Some("trade_ideas")
    ));
    assert_eq!(
        independent_rules
            .definition("file_power_act")
            .unwrap()
            .power,
        MonarchPowerKind::Dip
    );
    assert_eq!(
        independent_report
            .effective_sources
            .get("file_power_act")
            .unwrap()
            .path,
        "common/policies/00_adm.txt"
    );

    let missing_hooks = independent_rules.definition("missing_hooks_act").unwrap();
    assert!(!missing_hooks.effect_declared);
    assert!(!missing_hooks.removed_effect_declared);
    assert!(missing_hooks.effect.is_empty());
    let empty_hooks = independent_rules.definition("empty_hooks_act").unwrap();
    assert!(empty_hooks.effect_declared);
    assert!(empty_hooks.removed_effect_declared);
    assert!(empty_hooks.effect.is_empty());

    let (linked, _) = policy_linked_catalog(&files, &["trade_ideas", "economic_ideas"]);
    let linked_rules = &linked.policy_rules;
    let linked_report = &linked.policy_report;
    assert!(linked_report.idea_groups_linked);
    assert!(linked_report.unresolved.is_empty());
    let first = linked_rules.definition("first_batch_act").unwrap();
    assert_eq!(first.class, PolicyClass::FirstBatch);
    assert_eq!(first.support.status, PolicySupportStatus::Supported);
    assert!(first.support.gaps.is_empty());
    assert_eq!(first.potential, independent_first.potential);
    assert_eq!(first.allow, independent_first.allow);
    let known = ["trade_ideas".to_owned(), "economic_ideas".to_owned()];
    let one = |name: &str| [name.to_owned()];
    let both = known.clone();
    let neither: [String; 0] = [];
    assert_eq!(
        first.evaluate_potential(&augustus_core::PolicyGateFacts::with_groups(
            known.clone(),
            neither.clone(),
            neither.clone(),
        )),
        TriBool::False
    );
    assert_eq!(
        first.evaluate_potential(&augustus_core::PolicyGateFacts::with_groups(
            known.clone(),
            one("trade_ideas"),
            neither.clone(),
        )),
        TriBool::False
    );
    assert_eq!(
        first.evaluate_potential(&augustus_core::PolicyGateFacts::with_groups(
            known.clone(),
            both.clone(),
            neither.clone(),
        )),
        TriBool::True
    );
    assert_eq!(
        first.evaluate_allow(&augustus_core::PolicyGateFacts::with_groups(
            known.clone(),
            both.clone(),
            one("trade_ideas"),
        )),
        TriBool::False
    );
    let complete =
        augustus_core::PolicyGateFacts::with_groups(known.clone(), both.clone(), both.clone());
    assert_eq!(first.evaluate_potential(&complete), TriBool::True);
    assert_eq!(first.evaluate_allow(&complete), TriBool::True);
    let unknown = augustus_core::PolicyGateFacts::with_groups(
        neither.clone(),
        neither.clone(),
        neither.clone(),
    );
    assert_eq!(first.evaluate_potential(&unknown), TriBool::Unknown);
    assert_eq!(first.evaluate_allow(&unknown), TriBool::Unknown);

    let alias = linked_rules.definition("alias_act").unwrap();
    assert_eq!(alias.class, PolicyClass::FirstBatch);
    assert_eq!(alias.modifiers.len(), 1);
    assert_eq!(alias.modifiers[0].key, "global_trade_goods_size_modifier");
    assert_eq!(
        alias.modifiers[0].target,
        Some(ModifierKey::GoodsProducedModifier)
    );
    assert_eq!(alias.modifiers[0].value, Some(ModifierValue::Permille(150)));
    assert_eq!(
        alias.modifiers[0].consumer(),
        Some(PolicyConsumer::GoodsProduced)
    );
    assert_eq!(alias.modifiers[0].state, PolicyModifierState::Consumed);

    let grant = linked_rules.definition("guild_stipend").unwrap();
    assert!(grant.is_executable());
    assert_eq!(
        grant.modifiers[0].consumer(),
        Some(PolicyConsumer::SameCultureAdvisorCost)
    );
    assert_eq!(
        grant.modifiers[0].value,
        Some(ModifierValue::Permille(-175))
    );

    assert_eq!(
        grant.modifiers[1].consumer(),
        Some(PolicyConsumer::SameReligionAdvisorCost)
    );
    assert_eq!(
        grant.modifiers[1].value,
        Some(ModifierValue::Permille(-125))
    );
    let missing_consumer = linked_rules.definition("missing_consumer_act").unwrap();
    assert_eq!(missing_consumer.class, PolicyClass::BeyondFirstBatch);
    assert_eq!(
        missing_consumer.support.status,
        PolicySupportStatus::Blocked
    );
    assert_eq!(
        missing_consumer.modifiers[0].target,
        Some(ModifierKey::AdmTechCostModifier)
    );
    assert_eq!(
        missing_consumer.modifiers[0].state,
        PolicyModifierState::MissingConsumer
    );
    assert_eq!(missing_consumer.modifiers[0].consumer(), None);
    assert!(missing_consumer.support.has_gap(
        PolicySupportGapCode::MissingConsumer,
        Some("adm_tech_cost_modifier")
    ));

    let invalid_modifier = linked_rules.definition("invalid_modifier_act").unwrap();
    assert_eq!(invalid_modifier.class, PolicyClass::BeyondFirstBatch);
    assert_eq!(
        invalid_modifier.modifiers[0].target,
        Some(ModifierKey::GlobalTaxModifier)
    );
    assert_eq!(invalid_modifier.modifiers[0].value, None);
    assert_eq!(
        invalid_modifier.modifiers[0].state,
        PolicyModifierState::InvalidValue
    );
    assert!(invalid_modifier.support.has_gap(
        PolicySupportGapCode::InvalidParameter,
        Some("global_tax_modifier")
    ));

    let complete = augustus_core::PolicyGateFacts::with_groups(
        ["trade_ideas".to_owned(), "economic_ideas".to_owned()],
        ["trade_ideas".to_owned(), "economic_ideas".to_owned()],
        ["trade_ideas".to_owned(), "economic_ideas".to_owned()],
    );
    let unknown_gate = linked_rules.definition("unknown_gate_act").unwrap();
    assert_eq!(unknown_gate.class, PolicyClass::BeyondFirstBatch);
    assert_eq!(unknown_gate.support.status, PolicySupportStatus::Blocked);
    assert_eq!(unknown_gate.potential, TriggerExpr::Unsupported);
    assert_eq!(unknown_gate.evaluate_potential(&complete), TriBool::Unknown);
    assert!(
        unknown_gate
            .support
            .has_gap(PolicySupportGapCode::UnknownGate, Some("mystery_gate"))
    );

    let empty_gate = linked_rules.definition("empty_gate_act").unwrap();
    assert_eq!(empty_gate.class, PolicyClass::BeyondFirstBatch);
    assert_eq!(empty_gate.support.status, PolicySupportStatus::Blocked);
    assert_eq!(empty_gate.potential, TriggerExpr::Unsupported);
    assert_eq!(empty_gate.evaluate_potential(&complete), TriBool::Unknown);
    assert!(
        empty_gate
            .support
            .has_gap(PolicySupportGapCode::InvalidParameter, Some("potential"))
    );

    let negative_unknown = linked_rules.definition("negative_unknown_act").unwrap();
    assert_eq!(negative_unknown.class, PolicyClass::BeyondFirstBatch);
    assert_eq!(
        negative_unknown.support.status,
        PolicySupportStatus::Blocked
    );
    assert_eq!(
        negative_unknown.potential,
        TriggerExpr::Not(Box::new(TriggerExpr::HasActivePolicy(
            "mandatory_service".into()
        )))
    );
    assert_eq!(
        negative_unknown.evaluate_potential(&complete),
        TriBool::Unknown
    );
    assert!(
        negative_unknown
            .support
            .has_gap(PolicySupportGapCode::UnverifiedModel, Some("potential"))
    );

    let bad_gate = linked_rules.definition("bad_gate_act").unwrap();
    assert_eq!(bad_gate.class, PolicyClass::BeyondFirstBatch);
    assert_eq!(bad_gate.support.status, PolicySupportStatus::Blocked);
    assert_eq!(bad_gate.evaluate_potential(&complete), TriBool::Unknown);
    assert!(
        bad_gate
            .support
            .has_gap(PolicySupportGapCode::InvalidParameter, Some("stability"))
    );

    let effect = linked_rules.definition("effect_act").unwrap();
    assert_eq!(effect.class, PolicyClass::BeyondFirstBatch);
    assert_eq!(effect.support.status, PolicySupportStatus::Blocked);
    assert!(!effect.effect.is_empty());
    assert!(!effect.removed_effect.is_empty());
    assert!(
        effect
            .support
            .has_gap(PolicySupportGapCode::UnsupportedEffect, Some("effect"))
    );
    assert!(effect.support.has_gap(
        PolicySupportGapCode::UnsupportedEffect,
        Some("removed_effect")
    ));
    assert!(effect.support.has_gap(
        PolicySupportGapCode::MissingReference,
        Some("missing_policy_modifier")
    ));
    assert!(linked_report.references.iter().any(|reference| {
        reference.kind == augustus_core::PolicyReferenceKind::EffectModifier
            && reference.target == "missing_policy_modifier"
            && !reference.resolved
            && !reference.supported
    }));

    for (id, expected_missing, expected_power) in [
        ("missing_power_act", "monarch_power", None),
        ("missing_allow_act", "allow", Some(MonarchPowerKind::Adm)),
    ] {
        assert!(linked_rules.definition(id).is_none());
        let disabled = linked_rules.disabled_definition(id).unwrap();
        assert_eq!(disabled.power, expected_power);
        assert!(disabled.missing_fields.contains(expected_missing));
        assert!(disabled.support.has_gap(
            PolicySupportGapCode::MissingParameter,
            Some(expected_missing)
        ));
    }
    let bad_power = linked_rules.disabled_definition("bad_power_act").unwrap();
    assert_eq!(bad_power.power, None);
    assert!(bad_power.support.has_gap(
        PolicySupportGapCode::InvalidParameter,
        Some("monarch_power")
    ));
    let duplicate_potential = linked_rules
        .disabled_definition("duplicate_potential_act")
        .unwrap();
    assert_eq!(duplicate_potential.power, Some(MonarchPowerKind::Adm));
    assert!(
        duplicate_potential
            .support
            .has_gap(PolicySupportGapCode::SpecialVariant, Some("potential"))
    );
    assert_eq!(linked_report.disabled.len(), 4);
    assert_eq!(
        linked_report.counts.references,
        linked_report.references.len()
    );
    assert!(linked_report.references.iter().any(|reference| {
        reference.kind == augustus_core::PolicyReferenceKind::IdeaGate
            && reference.target == "trade_ideas"
            && reference.key.as_deref() == Some("potential")
            && reference.resolved
            && reference.supported
    }));
}

#[test]
fn policy_overrides_take_last_whole_item_and_never_fall_back_from_broken_winners() {
    use augustus_core::{
        ModifierKey, ModifierValue, MonarchPowerKind, PolicyClass, PolicyModifierState,
        PolicySupportGapCode, PolicySupportStatus,
    };
    let layer0: &[(&str, &str)] = &[
        (POLICY_DEFINES_PATCH_PATH, POLICY_DEFINES_PATCH),
        (
            "common/policies/00_adm.txt",
            r#"
dup_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
same_file_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    trade_efficiency = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
same_file_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.2
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
broken_winner_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    trade_efficiency = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
the_witchcraft_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#,
        ),
        (
            "common/policies/00_dip.txt",
            r#"
path_shadowed_act = {
    monarch_power = DIP
    potential = { always = yes }
    allow = { always = yes }
    trade_efficiency = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
file_only_base_act = {
    monarch_power = DIP
    potential = { always = yes }
    allow = { always = yes }
    production_efficiency = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#,
        ),
    ];
    let layer1: &[(&str, &str)] = &[
        (
            "common/policies/00_dip.txt",
            r#"
path_shadowed_act = {
    monarch_power = MIL
    potential = { always = yes }
    allow = { always = yes }
    discipline = 0.05
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
only_override_layer_act = {
    monarch_power = DIP
    potential = { always = yes }
    allow = { always = yes }
    production_efficiency = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#,
        ),
        (
            "common/policies/zz_override.txt",
            r#"
dup_act = {
    monarch_power = DIP
    potential = { always = yes }
    allow = { always = yes }
    trade_efficiency = 0.15
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
broken_winner_act = {
    potential = { always = yes }
    allow = { always = yes }
    trade_efficiency = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#,
        ),
        (
            "common/parliament_issues/01_test_issues.txt",
            r#"
the_witchcraft_act = {
    monarch_power = ADM
    potential = { always = no }
    allow = { always = no }
    global_tax_modifier = 0.9
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#,
        ),
    ];
    let (catalog, _) = layered_declaration_catalog(&[layer0, layer1]);
    let rules = &catalog.policy_rules;
    let report = &catalog.policy_report;

    assert_eq!(report.counts.declarations, 9);
    assert_eq!(report.counts.unique_ids, 6);
    assert_eq!(report.counts.definitions, 5);
    assert_eq!(report.counts.disabled, 1);
    assert_eq!(report.counts.overrides, 3);
    assert_eq!(report.sources.len(), 9);

    let dup = rules.definition("dup_act").unwrap();
    assert_eq!(dup.power, MonarchPowerKind::Dip);
    assert_eq!(dup.modifiers.len(), 1);
    assert_eq!(dup.modifiers[0].key, "trade_efficiency");
    assert_eq!(dup.modifiers[0].value, Some(ModifierValue::Permille(150)));
    assert_eq!(dup.modifiers[0].state, PolicyModifierState::Consumed);
    let dup_override = report
        .overrides
        .iter()
        .find(|record| record.id == "dup_act")
        .unwrap();
    assert_eq!(dup_override.winner.path, "common/policies/zz_override.txt");
    assert_eq!(dup_override.winner.layer, "mod:layer1");
    assert_eq!(dup_override.winner.ordinal, 0);
    assert_eq!(dup_override.shadowed.path, "common/policies/00_adm.txt");
    assert_eq!(dup_override.shadowed.layer, "mod:layer0");
    assert_eq!(dup_override.shadowed.ordinal, 0);
    assert_eq!(
        dup_override.conflict_fields,
        ["global_tax_modifier", "monarch_power", "trade_efficiency"]
    );

    let same = rules.definition("same_file_act").unwrap();
    assert_eq!(same.modifiers.len(), 1);
    assert_eq!(same.modifiers[0].key, "global_tax_modifier");
    assert_eq!(same.modifiers[0].value, Some(ModifierValue::Permille(200)));
    let same_override = report
        .overrides
        .iter()
        .find(|record| record.id == "same_file_act")
        .unwrap();
    assert_eq!(same_override.winner.path, "common/policies/00_adm.txt");
    assert_eq!(same_override.winner.layer, "mod:layer0");
    assert_eq!(same_override.winner.ordinal, 2);
    assert_eq!(same_override.shadowed.ordinal, 1);
    assert_eq!(
        same_override.conflict_fields,
        ["global_tax_modifier", "trade_efficiency"]
    );

    assert!(rules.definition("broken_winner_act").is_none());
    let broken = rules.disabled_definition("broken_winner_act").unwrap();
    assert_eq!(broken.power, None);
    assert!(broken.missing_fields.contains("monarch_power"));
    assert_eq!(broken.support.status, PolicySupportStatus::Blocked);
    assert!(broken.support.has_gap(
        PolicySupportGapCode::MissingParameter,
        Some("monarch_power")
    ));
    let broken_override = report
        .overrides
        .iter()
        .find(|record| record.id == "broken_winner_act")
        .unwrap();
    assert_eq!(
        broken_override.winner.path,
        "common/policies/zz_override.txt"
    );
    assert_eq!(broken_override.winner.layer, "mod:layer1");
    assert_eq!(broken_override.shadowed.layer, "mod:layer0");
    assert_eq!(broken_override.conflict_fields, ["monarch_power"]);
    assert_eq!(report.disabled.len(), 1);
    assert_eq!(report.disabled[0].id, "broken_winner_act");
    assert_eq!(report.disabled[0].missing_fields, ["monarch_power"]);
    assert!(
        !report
            .effective_sources
            .get("broken_winner_act")
            .unwrap()
            .path
            .contains("00_adm")
    );

    let shadowed_path = rules.definition("path_shadowed_act").unwrap();
    assert_eq!(shadowed_path.power, MonarchPowerKind::Mil);
    assert_eq!(shadowed_path.modifiers[0].key, "discipline");
    assert_eq!(
        shadowed_path.modifiers[0].value,
        Some(ModifierValue::Permille(50))
    );
    assert!(
        !report
            .overrides
            .iter()
            .any(|record| record.id == "path_shadowed_act")
    );
    let shadowed_source = report.effective_sources.get("path_shadowed_act").unwrap();
    assert_eq!(shadowed_source.path, "common/policies/00_dip.txt");
    assert_eq!(shadowed_source.layer, "mod:layer1");
    assert_eq!(
        report
            .sources
            .iter()
            .filter(|source| source.id == "path_shadowed_act")
            .count(),
        1
    );
    assert!(rules.definition("file_only_base_act").is_none());
    assert!(
        !report
            .sources
            .iter()
            .any(|source| source.id == "file_only_base_act")
    );
    assert_eq!(
        rules.definition("only_override_layer_act").unwrap().class,
        PolicyClass::FirstBatch
    );

    let witchcraft = rules.definition("the_witchcraft_act").unwrap();
    assert_eq!(witchcraft.power, MonarchPowerKind::Adm);
    assert_eq!(witchcraft.modifiers.len(), 1);
    assert_eq!(witchcraft.modifiers[0].key, "global_tax_modifier");
    assert_eq!(
        witchcraft.modifiers[0].target,
        Some(ModifierKey::GlobalTaxModifier)
    );
    assert_eq!(
        witchcraft.modifiers[0].value,
        Some(ModifierValue::Permille(100))
    );
    assert_eq!(witchcraft.class, PolicyClass::FirstBatch);
    assert!(
        !report
            .overrides
            .iter()
            .any(|record| record.id == "the_witchcraft_act")
    );
    assert!(
        report
            .cross_domain_duplicate_ids
            .contains("the_witchcraft_act")
    );
}

#[test]
fn policy_replace_path_hides_lower_policy_layers() {
    let overlay_a = tempfile::tempdir().unwrap();
    let defines = overlay_a.path().join(POLICY_DEFINES_PATCH_PATH);
    fs::create_dir_all(defines.parent().unwrap()).unwrap();
    fs::write(&defines, POLICY_DEFINES_PATCH).unwrap();
    let alpha = overlay_a.path().join("common/policies/00_adm.txt");
    fs::create_dir_all(alpha.parent().unwrap()).unwrap();
    fs::write(
        &alpha,
        r#"
alpha_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#,
    )
    .unwrap();
    let overlay_b = tempfile::tempdir().unwrap();
    let beta = overlay_b.path().join("common/policies/00_mil.txt");
    fs::create_dir_all(beta.parent().unwrap()).unwrap();
    fs::write(
        &beta,
        r#"
beta_act = {
    monarch_power = MIL
    potential = { always = yes }
    allow = { always = yes }
    discipline = 0.05
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#,
    )
    .unwrap();
    let mut layers = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .layers()
    .to_vec();
    layers.push(ContentLayer {
        id: "mod:layer0".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay_a.path().into()),
        replace_paths: vec![],
    });
    layers.push(ContentLayer {
        id: "mod:layer1".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay_b.path().into()),
        replace_paths: vec!["common/policies".into()],
    });
    let (catalog, _) = crate::compile_script_catalog(&ContentStack::from_layers(layers));
    let rules = &catalog.policy_rules;
    assert!(rules.definition("alpha_act").is_none());
    let beta_act = rules.definition("beta_act").unwrap();
    assert_eq!(beta_act.power, augustus_core::MonarchPowerKind::Mil);
    assert_eq!(catalog.policy_report.counts.declarations, 1);
    assert!(catalog.policy_report.overrides.is_empty());
    assert_eq!(
        catalog
            .policy_report
            .sources
            .iter()
            .map(|source| source.path.as_str())
            .collect::<Vec<_>>(),
        ["common/policies/00_mil.txt"]
    );
}

#[test]
fn policy_static_parameters_distinguish_missing_invalid_and_alternative_free() {
    use augustus_core::{
        PolicyClass, PolicyParamField, PolicyParamState, PolicySupportGapCode, PolicySupportStatus,
    };
    let policy = r#"
always_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#;
    let invalid_cost = POLICY_DEFINES_PATCH.replace("POLICY_COST = 1", "POLICY_COST = 1.5");
    let invalid_files = [
        (POLICY_DEFINES_PATCH_PATH, invalid_cost.as_str()),
        ("common/policies/00_adm.txt", policy),
    ];
    let (invalid_catalog, invalid_diagnostics) = declaration_catalog(&invalid_files, &[]);
    let cost = invalid_catalog
        .policy_report
        .params
        .iter()
        .find(|record| record.field == PolicyParamField::MonthlyCost)
        .unwrap();
    assert_eq!(cost.state, PolicyParamState::Invalid);
    assert_eq!(cost.value, None);
    assert_eq!(cost.key, "POLICY_COST");
    assert_eq!(cost.scope, augustus_core::PolicyParamScope::Global);
    assert_eq!(invalid_catalog.policy_rules.params.monthly_cost, None);
    assert_ne!(invalid_catalog.policy_rules.params.monthly_cost, Some(0));
    let invalid_def = invalid_catalog
        .policy_rules
        .definition("always_act")
        .unwrap();
    assert_eq!(invalid_def.support.status, PolicySupportStatus::Blocked);
    assert!(
        invalid_def
            .support
            .has_gap(PolicySupportGapCode::InvalidParameter, Some("POLICY_COST"))
    );
    assert!(invalid_diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::InvalidValue { key, .. } if key == "NCountry.POLICY_COST"
    )));

    let missing_time =
        POLICY_DEFINES_PATCH.replace("NDefines.NCountry.MINIMUM_POLICY_TIME = 10\n", "");
    let missing_files = [
        (POLICY_DEFINES_PATCH_PATH, missing_time.as_str()),
        ("common/policies/00_adm.txt", policy),
    ];
    let (missing_catalog, _) = declaration_catalog(&missing_files, &[]);
    let minimum = missing_catalog
        .policy_report
        .params
        .iter()
        .find(|record| record.field == PolicyParamField::MinimumYears)
        .unwrap();
    assert_eq!(minimum.state, PolicyParamState::Missing);
    assert_eq!(minimum.value, None);
    assert_eq!(minimum.key, "MINIMUM_POLICY_TIME");
    assert_eq!(missing_catalog.policy_rules.params.minimum_years, None);
    let missing_def = missing_catalog
        .policy_rules
        .definition("always_act")
        .unwrap();
    assert_eq!(missing_def.class, PolicyClass::FirstBatch);
    assert_eq!(missing_def.support.status, PolicySupportStatus::Blocked);
    assert!(missing_def.support.has_gap(
        PolicySupportGapCode::MissingParameter,
        Some("MINIMUM_POLICY_TIME")
    ));

    let alternative_free =
        POLICY_DEFINES_PATCH.replace("NDefines.NCountry.BASE_FREE_POLICIES = 1\n", "");
    let alternative_files = [
        (POLICY_DEFINES_PATCH_PATH, alternative_free.as_str()),
        ("common/policies/00_adm.txt", policy),
    ];
    let (alternative_catalog, _) = declaration_catalog(&alternative_files, &[]);
    let free = alternative_catalog
        .policy_report
        .params
        .iter()
        .find(|record| record.field == PolicyParamField::FreePerKind)
        .unwrap();
    assert_eq!(free.state, PolicyParamState::Missing);
    let alternative = alternative_catalog
        .policy_report
        .params
        .iter()
        .find(|record| record.field == PolicyParamField::AlternativeFree)
        .unwrap();
    assert_eq!(alternative.state, PolicyParamState::Present);
    assert_eq!(alternative.value, Some(1));
    assert_eq!(alternative_catalog.policy_rules.params.free_per_kind, None);
    assert_eq!(
        alternative_catalog.policy_rules.params.alternative_free,
        Some(1)
    );
    let alternative_def = alternative_catalog
        .policy_rules
        .definition("always_act")
        .unwrap();
    assert_eq!(
        alternative_def.support.status,
        PolicySupportStatus::Supported
    );
    assert!(alternative_def.support.gaps.is_empty());
    assert!(
        alternative_catalog
            .policy_report
            .model_deferred
            .contains(&"free_policy_priority".to_owned())
    );
    let total_limit = alternative_catalog
        .policy_report
        .params
        .iter()
        .find(|record| record.field == PolicyParamField::TotalLimit)
        .unwrap();
    assert_eq!(total_limit.scope, augustus_core::PolicyParamScope::Global);
    let possible = alternative_catalog
        .policy_report
        .params
        .iter()
        .find(|record| record.field == PolicyParamField::PossiblePerKind)
        .unwrap();
    assert_eq!(possible.scope, augustus_core::PolicyParamScope::PerKind);
}

#[test]
fn policy_slot_sources_and_event_references_stay_report_only() {
    use augustus_core::{
        ModifierKey, PolicyClass, PolicyModifierState, PolicyReferenceKind, PolicySlotSourceKind,
        PolicySupportGapCode, PolicySupportStatus,
    };
    let files = [
        (POLICY_DEFINES_PATCH_PATH, POLICY_DEFINES_PATCH),
        (
            "common/ideas/00_slot_ideas.txt",
            r#"
slot_ideas = {
    category = ADM
    slot_idea = { global_tax_modifier = 0.01 }
    free_policy = 1
    possible_adm_policy = 1
}
"#,
        ),
        (
            "common/event_modifiers/00_slot_modifiers.txt",
            "slot_modifier = { free_dip_policy = 1 }",
        ),
        (
            "common/custom_ideas/00_slot_custom.txt",
            "custom_slot = { possible_policy = 1 }",
        ),
        (
            "events/00_policy_events.txt",
            r#"
test_event.1 = {
    trigger = {
        NOT = { has_active_policy = wired_act }
    }
    option = {
        name = test_event.1.a
        if = {
            limit = { has_active_policy = wired_act }
            add_stability = 1
        }
    }
}
"#,
        ),
        (
            "common/scripted_triggers/00_policy_triggers.txt",
            r#"
wired_trigger = {
    OR = {
        has_active_policy = wired_act
        has_country_flag = wired_flag
    }
}
"#,
        ),
        (
            "common/policies/00_adm.txt",
            r#"
wired_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
slot_key_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    free_policy = 1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#,
        ),
    ];
    let (catalog, _) = declaration_catalog(&files, &[]);
    let rules = &catalog.policy_rules;
    let report = &catalog.policy_report;
    let summary = |directory: &str| {
        report
            .slot_source_directories
            .iter()
            .find(|summary| summary.directory == directory)
            .unwrap()
    };
    assert_eq!(summary("common/ideas").total, 2);
    assert_eq!(summary("common/ideas").files, 1);
    assert!(summary("common/ideas").tracked);
    assert_eq!(summary("common/government_reforms").total, 0);
    assert_eq!(summary("common/event_modifiers").total, 1);
    assert!(summary("common/event_modifiers").tracked);
    assert_eq!(summary("common/custom_ideas").total, 1);
    assert!(!summary("common/custom_ideas").tracked);
    for directory in [
        "common/church_aspects",
        "common/great_projects",
        "common/ages",
        "common/technologies",
        "common/static_modifiers",
    ] {
        assert_eq!(summary(directory).total, 0, "{directory}");
    }
    assert_eq!(summary("common/policies").total, 1);
    assert!(!summary("common/policies").tracked);
    assert_eq!(report.counts.slot_source_references, 5);
    assert_eq!(report.counts.slot_source_tracked, 3);
    assert_eq!(report.counts.slot_source_untracked, 2);
    let slot = |directory: &str, key: &str| {
        report
            .slot_sources
            .iter()
            .find(|record| record.directory == directory && record.key == key)
            .unwrap()
    };
    assert_eq!(
        slot("common/ideas", "free_policy").kind,
        PolicySlotSourceKind::Free
    );
    assert_eq!(slot("common/ideas", "free_policy").power, None);
    assert_eq!(slot("common/ideas", "free_policy").count, 1);
    assert_eq!(
        slot("common/ideas", "possible_adm_policy").kind,
        PolicySlotSourceKind::Possible
    );
    assert_eq!(
        slot("common/ideas", "possible_adm_policy").power,
        Some(augustus_core::MonarchPowerKind::Adm)
    );
    assert_eq!(
        slot("common/event_modifiers", "free_dip_policy").power,
        Some(augustus_core::MonarchPowerKind::Dip)
    );
    assert!(slot("common/custom_ideas", "possible_policy").count == 1);
    assert!(!slot("common/custom_ideas", "possible_policy").tracked);
    assert!(report.slot_source_gaps.iter().any(|gap| {
        gap.code == PolicySupportGapCode::MissingConsumer
            && gap.id == "common/custom_ideas"
            && gap.key.as_deref() == Some("possible_policy")
    }));
    assert!(report.slot_source_gaps.iter().any(|gap| {
        gap.code == PolicySupportGapCode::MissingConsumer
            && gap.id == "common/policies"
            && gap.key.as_deref() == Some("free_policy")
    }));
    for (key, expected) in [
        (
            "possible_policy",
            augustus_core::ModifierKey::PossiblePolicy,
        ),
        (
            "possible_adm_policy",
            augustus_core::ModifierKey::PossibleAdmPolicy,
        ),
        (
            "possible_dip_policy",
            augustus_core::ModifierKey::PossibleDipPolicy,
        ),
        (
            "possible_mil_policy",
            augustus_core::ModifierKey::PossibleMilPolicy,
        ),
        ("free_policy", augustus_core::ModifierKey::FreePolicy),
        ("free_adm_policy", augustus_core::ModifierKey::FreeAdmPolicy),
        ("free_dip_policy", augustus_core::ModifierKey::FreeDipPolicy),
        ("free_mil_policy", augustus_core::ModifierKey::FreeMilPolicy),
    ] {
        assert_eq!(
            super::event_modifiers::parse_modifier_key(key),
            Some(expected),
            "{key} joins the runtime modifier keys"
        );
        assert!(super::event_modifiers::parse_modifier_value(key, "1").is_some());
    }

    let event_references: Vec<_> = report
        .references
        .iter()
        .filter(|reference| reference.kind == PolicyReferenceKind::EventActivePolicy)
        .collect();
    assert_eq!(event_references.len(), 3);
    assert!(event_references.iter().all(|reference| {
        reference.target == "wired_act"
            && reference.resolved
            && reference.supported
            && reference.key.as_deref() == Some("has_active_policy")
    }));
    assert_eq!(
        event_references
            .iter()
            .filter(|reference| reference.source == "test_event.1")
            .count(),
        2
    );
    assert!(
        event_references
            .iter()
            .any(|reference| reference.source == "wired_trigger")
    );
    assert_eq!(report.counts.event_references, 3);
    let wired = rules.definition("wired_act").unwrap();
    assert_eq!(wired.support.status, PolicySupportStatus::Supported);
    assert_eq!(wired.class, PolicyClass::FirstBatch);
    assert!(wired.support.gaps.is_empty());
    let slot_key = rules.definition("slot_key_act").unwrap();
    assert_eq!(slot_key.class, PolicyClass::BeyondFirstBatch);
    assert_eq!(slot_key.modifiers[0].key, "free_policy");
    assert_eq!(slot_key.modifiers[0].target, Some(ModifierKey::FreePolicy));
    assert_eq!(
        slot_key.modifiers[0].value,
        Some(ModifierValue::Flat(augustus_core::Money::ONE))
    );
    assert_eq!(
        slot_key.modifiers[0].state,
        PolicyModifierState::MissingConsumer
    );
    assert!(
        slot_key
            .support
            .has_gap(PolicySupportGapCode::MissingConsumer, Some("free_policy"))
    );
    assert!(
        report
            .model_deferred
            .contains(&"first_month_prepay".to_owned())
    );
}

#[test]
fn policy_world_opening_links_real_idea_rules_and_script_free_keeps_minimal_report() {
    use augustus_core::{MonarchPowerKind, PolicyClass, PolicySupportGapCode, PolicySupportStatus};
    let policy_files = [
        (POLICY_DEFINES_PATCH_PATH, POLICY_DEFINES_PATCH),
        (POLICY_IDEAS_PATH, POLICY_IDEAS),
        (
            "common/policies/00_adm.txt",
            r#"
first_batch_act = {
    monarch_power = ADM
    potential = { has_idea_group = trade_ideas has_idea_group = economic_ideas }
    allow = { full_idea_group = trade_ideas full_idea_group = economic_ideas }
    global_tax_modifier = 0.15
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
missing_group_act = {
    monarch_power = DIP
    potential = { has_idea_group = trade_ideas has_idea_group = triggered_ideas }
    allow = { full_idea_group = trade_ideas full_idea_group = triggered_ideas }
    trade_efficiency = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
always_act = {
    monarch_power = MIL
    potential = { always = yes }
    allow = { always = yes }
    discipline = 0.05
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#,
        ),
    ];
    let (independent, _) = declaration_catalog(&policy_files, &[]);
    let opening = opening(&policy_files, "1444.11.11");
    let world_catalog = opening.state().script_catalog();
    assert!(world_catalog.policy_report.idea_groups_linked);
    assert!(world_catalog.policy_report.unresolved.is_empty());
    assert_eq!(world_catalog.policy_report.class_counts.adm.p, 1);
    assert_eq!(world_catalog.policy_report.class_counts.dip.g, 1);
    assert_eq!(world_catalog.policy_report.class_counts.mil.p, 1);
    let first = world_catalog
        .policy_rules
        .definition("first_batch_act")
        .unwrap();
    assert_eq!(first.class, PolicyClass::FirstBatch);
    assert_eq!(first.support.status, PolicySupportStatus::Supported);
    assert!(first.support.gaps.is_empty());
    let missing = world_catalog
        .policy_rules
        .definition("missing_group_act")
        .unwrap();
    assert_eq!(missing.class, PolicyClass::MissingIdeaGroup);
    assert_eq!(missing.support.status, PolicySupportStatus::Blocked);
    assert!(missing.support.has_gap(
        PolicySupportGapCode::MissingReference,
        Some("triggered_ideas")
    ));
    assert!(
        world_catalog
            .policy_report
            .references
            .iter()
            .any(|reference| {
                reference.kind == augustus_core::PolicyReferenceKind::IdeaGate
                    && reference.target == "triggered_ideas"
                    && !reference.resolved
                    && !reference.supported
            })
    );
    let always = world_catalog.policy_rules.definition("always_act").unwrap();
    assert_eq!(always.power, MonarchPowerKind::Mil);
    assert_eq!(always.class, PolicyClass::FirstBatch);

    let independent_first = independent
        .policy_rules
        .definition("first_batch_act")
        .unwrap();
    assert!(!independent.policy_report.idea_groups_linked);
    assert_eq!(independent_first.class, PolicyClass::Unresolved);
    assert_eq!(
        independent_first.support.status,
        PolicySupportStatus::Deferred
    );
    assert_eq!(
        independent_first.potential, first.potential,
        "both entries share the same compiled declaration semantics"
    );
    assert_eq!(independent_first.allow, first.allow);
    assert_eq!(independent_first.modifiers, first.modifiers);
    assert_eq!(independent_first.effect, first.effect);
    assert_eq!(independent_first.removed_effect, first.removed_effect);
    assert_eq!(independent_first.power, first.power);
    assert_eq!(
        independent.policy_report.unresolved,
        vec!["first_batch_act".to_owned(), "missing_group_act".to_owned()]
    );

    let (stack, _overlay) = policy_stack(&policy_files);
    let (minimal, _) = crate::world::OpeningWorld::load_requested_with_scripts(
        &stack,
        Some("1444.11.11"),
        None,
        None,
        false,
    )
    .unwrap();
    let minimal_catalog = minimal.state().script_catalog();
    assert!(minimal_catalog.policy_report.catalog_incomplete);
    assert!(!minimal_catalog.policy_report.idea_groups_linked);
    let minimal_first = minimal_catalog
        .policy_rules
        .definition("first_batch_act")
        .unwrap();
    assert_eq!(minimal_first.class, PolicyClass::Unresolved);
    assert_eq!(minimal_first.support.status, PolicySupportStatus::Deferred);
    assert!(minimal_first.support.has_gap(
        PolicySupportGapCode::UnresolvedReference,
        Some("trade_ideas")
    ));
    assert_eq!(
        minimal_catalog.policy_rules.params.total_limit,
        Some(5),
        "static parameters still compile in minimal assembly"
    );
}

const POLICY_CANONICAL_DECLARATIONS: &str = r#"
proto_act = {
    monarch_power = ADM
    potential = {
        has_idea_group = trade_ideas
        has_idea_group = economic_ideas
    }
    allow = {
        full_idea_group = trade_ideas
        full_idea_group = economic_ideas
    }
    global_tax_modifier = 0.1
    global_autonomy = -0.05
    effect = {}
    removed_effect = {}
    ai_will_do = {
        factor = 1
        modifier = {
            factor = 0.5
            NOT = { tax_income_percentage = 0.25 }
        }
    }
}
gap_act = {
    monarch_power = DIP
    potential = { always = yes }
    allow = { always = yes }
    adm_tech_cost_modifier = -0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#;

const POLICY_CANONICAL_RENAMED: &str = r#"
# comments, file names and layer positions do not enter policy semantics
proto_act = {
    monarch_power = ADM
    potential = {
        has_idea_group = trade_ideas
        has_idea_group = economic_ideas
    }
    allow = {
        full_idea_group = trade_ideas
        full_idea_group = economic_ideas
    }
    global_autonomy = -0.05
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = {
        factor = 9
        modifier = {
            factor = 0.25
            NOT = { tax_income_percentage = 0.25 }
        }
        mystery_ai_field = yes
    }
}
gap_act = {
    monarch_power = DIP
    potential = { always = yes }
    allow = { always = yes }
    adm_tech_cost_modifier = -0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#;

#[test]
fn policy_semantics_fingerprint_ignores_paths_diagnostics_ai_and_slot_sources_and_tracks_rules() {
    use augustus_core::{
        ModifierValue, PolicyClass, PolicyDisabledDef, PolicySupport, PolicySupportGap,
        PolicySupportGapCode, PolicySupportStatus,
        lockstep::content_fingerprint,
        script::{EffectStmt, TriggerExpr},
    };
    let files = [
        (POLICY_DEFINES_PATCH_PATH, POLICY_DEFINES_PATCH),
        ("common/policies/00_test.txt", POLICY_CANONICAL_DECLARATIONS),
    ];
    let (base_catalog, _) = declaration_catalog(&files, &[]);
    let base_world = opening(&[], "1444.11.11")
        .into_world()
        .with_script_catalog(base_catalog.clone());
    let baseline = content_fingerprint(&base_world).unwrap();
    let changed_content = |catalog: augustus_core::script::ScriptCatalog| {
        let world = base_world.clone().with_script_catalog(catalog);
        baseline.diff_domains(&content_fingerprint(&world).unwrap())
    };

    let mut report_only = base_catalog.clone();
    report_only.policy_report.counts.declarations = 999;
    report_only.policy_report.gaps.push(PolicySupportGap::new(
        PolicySupportGapCode::SpecialVariant,
        "proto_act",
        "changed/report/path.txt",
        Some("report_only"),
    ));
    report_only.policy_report.references.clear();
    report_only
        .policy_report
        .model_deferred
        .push("changed_model".into());
    for gap in &mut report_only
        .policy_rules
        .definitions
        .get_mut("proto_act")
        .unwrap()
        .support
        .gaps
    {
        gap.path = "changed/source/path.txt".into();
        gap.detail = Some("changed diagnostic text".into());
    }
    assert_eq!(changed_content(report_only), Vec::<String>::new());

    let renamed_defines = POLICY_DEFINES_PATCH.to_owned();
    let renamed_files = [
        (
            "common/defines/99_renamed_policy.lua",
            renamed_defines.as_str(),
        ),
        (
            "common/ideas/00_slot_probe.txt",
            "slot_probe_ideas = { category = ADM free_policy = 1 }",
        ),
        ("common/policies/zz_renamed.txt", POLICY_CANONICAL_RENAMED),
    ];
    let (renamed, _) = declaration_catalog(&renamed_files, &[]);
    assert_eq!(changed_content(renamed), Vec::<String>::new());

    let changed_defines =
        POLICY_DEFINES_PATCH.replace("MAX_ACTIVE_POLICIES = 5", "MAX_ACTIVE_POLICIES = 6");
    let changed_param_files = [
        (POLICY_DEFINES_PATCH_PATH, changed_defines.as_str()),
        ("common/policies/00_test.txt", POLICY_CANONICAL_DECLARATIONS),
    ];
    let (params_changed, _) = declaration_catalog(&changed_param_files, &[]);
    assert_eq!(changed_content(params_changed), ["policy_rules"]);

    let mut params = base_catalog.clone();
    params.policy_rules.params.total_limit = Some(6);
    assert_eq!(changed_content(params), ["policy_rules"]);

    let mut potential = base_catalog.clone();
    potential
        .policy_rules
        .definitions
        .get_mut("proto_act")
        .unwrap()
        .potential = TriggerExpr::Always(false);
    assert_eq!(changed_content(potential), ["policy_rules"]);

    let mut allow = base_catalog.clone();
    allow
        .policy_rules
        .definitions
        .get_mut("proto_act")
        .unwrap()
        .allow = TriggerExpr::Always(true);
    assert_eq!(changed_content(allow), ["policy_rules"]);

    let mut modifier = base_catalog.clone();
    let def = modifier
        .policy_rules
        .definitions
        .get_mut("proto_act")
        .unwrap();
    def.modifiers
        .iter_mut()
        .find(|modifier| modifier.key == "global_tax_modifier")
        .unwrap()
        .value = Some(ModifierValue::Permille(200));
    assert_eq!(changed_content(modifier), ["policy_rules"]);

    let mut effect = base_catalog.clone();
    effect
        .policy_rules
        .definitions
        .get_mut("proto_act")
        .unwrap()
        .effect
        .push(EffectStmt::AddStability(1));
    assert_eq!(changed_content(effect), ["policy_rules"]);

    let mut support_status = base_catalog.clone();
    support_status
        .policy_rules
        .definitions
        .get_mut("proto_act")
        .unwrap()
        .support
        .status = PolicySupportStatus::Blocked;
    assert_eq!(changed_content(support_status), ["policy_rules"]);

    let mut support_gap = base_catalog.clone();
    support_gap
        .policy_rules
        .definitions
        .get_mut("proto_act")
        .unwrap()
        .support
        .gaps
        .push(PolicySupportGap::new(
            PolicySupportGapCode::SpecialVariant,
            "proto_act",
            "common/policies/00_test.txt",
            Some("changed_gap"),
        ));
    assert_eq!(changed_content(support_gap), ["policy_rules"]);

    let mut class = base_catalog.clone();
    class
        .policy_rules
        .definitions
        .get_mut("proto_act")
        .unwrap()
        .class = PolicyClass::FirstBatch;
    assert_eq!(changed_content(class), ["policy_rules"]);

    let mut disabled = base_catalog.clone();
    disabled.policy_rules.disabled.insert(
        "proto_act".into(),
        PolicyDisabledDef {
            id: "proto_act".into(),
            power: None,
            missing_fields: ["monarch_power".to_owned()].into_iter().collect(),
            support: PolicySupport::new(),
        },
    );
    assert_eq!(changed_content(disabled), ["policy_rules"]);

    let mut resolved = base_catalog.clone();
    let mut rules = std::mem::take(&mut resolved.policy_rules);
    let mut report = std::mem::take(&mut resolved.policy_report);
    let idea_rules = policy_idea_rules(&["trade_ideas", "economic_ideas"]);
    super::policies::link(&mut rules, &mut report, Some(&resolved), Some(&idea_rules));
    resolved.policy_rules = rules;
    resolved.policy_report = report;
    assert_eq!(changed_content(resolved), ["policy_rules"]);
}

#[test]
fn policy_ai_weights_report_structure_and_unknown_words_without_blocking_support() {
    use augustus_core::{
        PolicyClass, PolicySupportGapCode, PolicySupportStatus, script::TriggerExpr,
    };
    let files = [
        (POLICY_DEFINES_PATCH_PATH, POLICY_DEFINES_PATCH),
        (
            "common/policies/00_adm.txt",
            r#"
ai_only_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = {
        factor = 1
        mystery_ai = yes
        modifier = {
            factor = 0.5
            NOT = { tax_income_percentage = 0.25 }
        }
        modifier = {
            tax_income_percentage = 0.5
        }
    }
}
ai_scalar_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = yes
}
ai_missing_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
}
"#,
        ),
    ];
    let (catalog, diagnostics) = declaration_catalog(&files, &[]);
    let rules = &catalog.policy_rules;
    let report = &catalog.policy_report;
    let ai_only = rules.definition("ai_only_act").unwrap();
    assert_eq!(ai_only.class, PolicyClass::FirstBatch);
    assert_eq!(ai_only.support.status, PolicySupportStatus::Supported);
    assert!(ai_only.support.gaps.is_empty());
    assert!(ai_only.potential == TriggerExpr::Always(true));
    let ai_scalar = rules.definition("ai_scalar_act").unwrap();
    assert_eq!(ai_scalar.support.status, PolicySupportStatus::Supported);
    assert!(ai_scalar.support.gaps.is_empty());
    let ai_missing = rules.disabled_definition("ai_missing_act").unwrap();
    assert!(ai_missing.missing_fields.contains("ai_will_do"));
    assert!(
        ai_missing
            .support
            .has_gap(PolicySupportGapCode::MissingParameter, Some("ai_will_do"))
    );
    assert_eq!(report.counts.ai_blocks, 2);
    assert_eq!(report.counts.ai_modifiers, 2);
    assert_eq!(report.counts.ai_gaps, report.ai_gaps.len());
    assert!(report.ai_gaps.iter().any(|gap| {
        gap.code == PolicySupportGapCode::UnsupportedTrigger
            && gap.key.as_deref() == Some("tax_income_percentage")
    }));
    assert!(report.ai_gaps.iter().any(|gap| {
        gap.code == PolicySupportGapCode::SpecialVariant && gap.key.as_deref() == Some("mystery_ai")
    }));
    assert!(report.ai_gaps.iter().any(|gap| {
        gap.code == PolicySupportGapCode::InvalidParameter
            && gap.key.as_deref() == Some("ai_will_do")
    }));
    assert!(
        report
            .ai_gaps
            .iter()
            .any(|gap| gap.code == PolicySupportGapCode::InvalidParameter)
    );
    assert!(!diagnostics.iter().any(|diagnostic| {
        let path = match diagnostic {
            ScriptDiagnostic::UnknownStatement { path, .. }
            | ScriptDiagnostic::InvalidValue { path, .. }
            | ScriptDiagnostic::File { path, .. }
            | ScriptDiagnostic::UnsupportedParameterizedMacro { path, .. }
            | ScriptDiagnostic::MacroCycleOrDepthExceeded { path, .. }
            | ScriptDiagnostic::DepthExceeded { path, .. } => path,
        };
        path.to_string_lossy().replace('\\', "/") == "common/policies/00_adm.txt"
    }));
}

#[test]
fn policy_scope_dlc_and_unverified_gate_categories_stay_distinct() {
    use augustus_core::{
        PolicyClass, PolicySupportGapCode, PolicySupportStatus, script::TriggerExpr,
    };
    let policy = r#"
scope_gate_act = {
    monarch_power = ADM
    potential = { any_owned_province = { is_city = yes } }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
unverified_gate_act = {
    monarch_power = ADM
    potential = { government = monarchy }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
dlc_gate_act = {
    monarch_power = ADM
    potential = { has_dlc = Emperor }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#;
    let files = [
        (POLICY_DEFINES_PATCH_PATH, POLICY_DEFINES_PATCH),
        ("common/policies/00_adm.txt", policy),
    ];
    let (without_dlc, _) = declaration_catalog(&files, &[]);
    let report = &without_dlc.policy_report;
    let rules = &without_dlc.policy_rules;
    let scope = rules.definition("scope_gate_act").unwrap();
    assert_eq!(scope.class, PolicyClass::BeyondFirstBatch);
    assert_eq!(scope.support.status, PolicySupportStatus::Blocked);
    assert!(
        scope
            .support
            .has_gap(PolicySupportGapCode::UnsupportedScope, Some("potential"))
    );
    assert_eq!(
        scope.evaluate_potential(&augustus_core::PolicyGateFacts::default()),
        augustus_core::script::TriBool::Unknown
    );
    let unverified = rules.definition("unverified_gate_act").unwrap();
    assert_eq!(unverified.class, PolicyClass::BeyondFirstBatch);
    assert_eq!(unverified.support.status, PolicySupportStatus::Blocked);
    assert!(
        unverified
            .support
            .has_gap(PolicySupportGapCode::UnverifiedModel, Some("potential"))
    );
    assert_eq!(
        unverified.evaluate_potential(&augustus_core::PolicyGateFacts::default()),
        augustus_core::script::TriBool::Unknown
    );
    let dlc_blocked = rules.definition("dlc_gate_act").unwrap();
    assert_eq!(dlc_blocked.class, PolicyClass::BeyondFirstBatch);
    assert_eq!(dlc_blocked.support.status, PolicySupportStatus::Blocked);
    assert!(
        dlc_blocked
            .support
            .has_gap(PolicySupportGapCode::UnverifiedModel, Some("potential"))
    );
    assert_eq!(
        dlc_blocked.evaluate_potential(&augustus_core::PolicyGateFacts::default()),
        augustus_core::script::TriBool::Unknown
    );
    assert_eq!(
        dlc_blocked.evaluate_potential(&augustus_core::PolicyGateFacts {
            enabled_dlcs: ["Emperor".to_owned()].into_iter().collect(),
            ..Default::default()
        }),
        augustus_core::script::TriBool::True
    );
    assert_eq!(report.counts.declarations, 3);

    let (with_dlc, _) = declaration_catalog(&files, &["Emperor"]);
    let dlc_allowed = with_dlc.policy_rules.definition("dlc_gate_act").unwrap();
    assert_eq!(dlc_allowed.class, PolicyClass::FirstBatch);
    assert_eq!(dlc_allowed.support.status, PolicySupportStatus::Supported);
    assert!(dlc_allowed.support.gaps.is_empty());
    assert_eq!(dlc_allowed.potential, TriggerExpr::HasDlc("Emperor".into()));
    assert_eq!(
        dlc_allowed.evaluate_potential(&augustus_core::PolicyGateFacts {
            enabled_dlcs: ["Emperor".to_owned()].into_iter().collect(),
            ..Default::default()
        }),
        augustus_core::script::TriBool::True
    );
}

fn policy_idea_rules_from_stack(stack: &ContentStack) -> augustus_core::IdeaRules {
    crate::world::policy_test_rules(stack).0
}

const EXPECTED_REAL_EU4_POLICIES: [&str; 138] = [
    "administration_of_sacred_land_policy",
    "agricultural_cultivations",
    "ancestor_worship_policy",
    "anti_heresy_act",
    "appeal_to_old_powers_policy",
    "aristocratic_rule_act",
    "armed_neutrality_act",
    "beneficial_neglect",
    "big_government_act",
    "black_chamber_act",
    "blessed_construction_act",
    "bolstered_defence_act",
    "by_the_people_for_the_people_policy",
    "calming_the_tides_policy",
    "centralization_power_act",
    "church_sponsored_guilds",
    "clan_unity_act",
    "cloth_quality_edict",
    "colonial_administration_act",
    "colonial_companies_act",
    "colonial_expansions",
    "colonial_garrisons",
    "commercial_embassies",
    "commercial_tribes_policy",
    "cultural_recognition_act",
    "cultural_understanding",
    "cultural_unity",
    "deserteur_act",
    "diplomatic_arms_act",
    "diplomatic_cooperation_act",
    "diplomatic_defence_act",
    "disruptive_innovation_policy",
    "dutiful_mercenaries_act",
    "edict_of_resistance",
    "encouragement_of_merchant_navy",
    "enforce_religious_law",
    "enlightened_aristocracy",
    "esprit_de_corps_policy",
    "exchange_of_ideas",
    "fear_tactics_policy",
    "field_priests",
    "financial_miracle_act",
    "foreign_advisors",
    "formalized_measures",
    "global_trade_networks_act",
    "guerilla_warfare",
    "hired_adventurers_act",
    "horse_artillery",
    "humanitarian_administration_act",
    "indigenous_development_act",
    "indirect_approach_policy",
    "innovative_payment_techniques_act",
    "inspirational_leaders",
    "kharash_policy",
    "land_inheritance_act",
    "letters_of_marque",
    "local_army_organisation",
    "loyal_conduct_act",
    "loyalty_to_the_land_policy",
    "manueline_architecture",
    "mercenary_registration_act",
    "merchants_hire_act",
    "military_allotment_act",
    "military_zeal_act",
    "mobile_siege_engines_act",
    "modern_firearm_techniques",
    "modern_siege_weapons",
    "multilingual_diplomats",
    "native_assimilation_act",
    "naval_secrecy_act",
    "noble_loyalty_act",
    "omne_datum_optimum_policy",
    "omnism_policy",
    "one_and_true",
    "ora_et_labora_policy",
    "otto_per_mille",
    "overseas_dominions",
    "pen_rely_on_sword_act",
    "plentiful_materials_act",
    "plutocratic_ethos_act",
    "plutocratic_rule_act",
    "policy_of_calculate_delay",
    "privy_council_establishment_act",
    "production_quota_act",
    "public_road_act",
    "public_welfare_act",
    "record_keeping_act",
    "religious_spread_policy",
    "render_unto_caesar_policy",
    "restrictions_for_colonies",
    "shared_land_policy",
    "solidarity_policy",
    "steppe_nomad_migrations_policy",
    "steppe_supplies_policy",
    "sturdy_argument_act",
    "subject_obligations_act",
    "superior_fortification_act",
    "superior_supply_system",
    "taxation_with_representation",
    "the_banking_system",
    "the_best_defense_policy",
    "the_colonial_nobility_act",
    "the_combination_act",
    "the_court_of_wards_and_liveries",
    "the_dissolution_act",
    "the_education_act",
    "the_espionage_act",
    "the_foreign_aid_act",
    "the_foreign_support_act",
    "the_garrison_act",
    "the_integrated_administration_act",
    "the_liberation_act",
    "the_liquor_act",
    "the_loyalty_act",
    "the_mercenary_registration_act",
    "the_mining_act",
    "the_provincial_taxation_system",
    "the_royal_commission_act",
    "the_smooth_integration_act",
    "the_spy_discovery_act",
    "the_spy_network_act",
    "the_stamp_act",
    "the_statute_of_monopolies",
    "the_tenures_abolition_act",
    "the_three_sisters_policy",
    "the_witchcraft_act",
    "trade_kontor_network",
    "underhanded_diplomacy_act",
    "unified_army_command",
    "universal_serfdom_act",
    "vassal_integration_act",
    "vassal_obligations_act",
    "vassal_taxation_policy",
    "war_horses_policy",
    "war_on_our_terms_policy",
    "weapon_quality_standards",
    "wielders_of_the_flaming_sword_policy",
    "zealous_court_act",
];

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_eu4_policy_declarations_and_idea_classification() {
    use augustus_core::{
        ModifierKey, ModifierValue, MonarchPowerKind, PolicyClass, PolicyModifierState,
        PolicyParamField, PolicyParamState, PolicyReferenceKind, PolicySupportGapCode,
        PolicySupportStatus, script::TriggerExpr,
    };
    let root = std::env::var_os("EU4_GAME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"D:\Home\EU4\eu4-runtime"));
    assert!(
        root.join("common/policies").is_dir(),
        "missing EU4 runtime at {}",
        root.display()
    );
    let stack = ContentStack::single_base(&root);
    let (mut catalog, diagnostics) = crate::compile_script_catalog(&stack);
    let rules = &catalog.policy_rules;
    let report = &catalog.policy_report;
    let mut out = String::new();
    use std::fmt::Write as _;

    assert_eq!(report.params.len(), 6);
    for (field, value) in [
        (PolicyParamField::PossiblePerKind, 3),
        (PolicyParamField::FreePerKind, 1),
        (PolicyParamField::AlternativeFree, 1),
        (PolicyParamField::TotalLimit, 5),
        (PolicyParamField::MonthlyCost, 1),
        (PolicyParamField::MinimumYears, 10),
    ] {
        let record = report
            .params
            .iter()
            .find(|record| record.field == field)
            .unwrap();
        assert_eq!(record.state, PolicyParamState::Present);
        assert_eq!(record.value, Some(value));
        assert_eq!(rules.params.value(field), Some(value));
    }
    assert_eq!(report.counts.declarations, 203);
    assert_eq!(report.counts.unique_ids, 203);
    assert_eq!(report.counts.definitions, 203);
    assert_eq!(report.counts.disabled, 0);
    assert_eq!(report.counts.overrides, 0);
    assert!(!diagnostics.iter().any(|diagnostic| {
        let path = match diagnostic {
            ScriptDiagnostic::UnknownStatement { path, .. }
            | ScriptDiagnostic::InvalidValue { path, .. }
            | ScriptDiagnostic::File { path, .. }
            | ScriptDiagnostic::UnsupportedParameterizedMacro { path, .. }
            | ScriptDiagnostic::MacroCycleOrDepthExceeded { path, .. }
            | ScriptDiagnostic::DepthExceeded { path, .. } => path,
        };
        path.to_string_lossy()
            .replace('\\', "/")
            .starts_with("common/policies/")
    }));
    assert_eq!(report.counts.empty_effect_hooks, 200);
    assert_eq!(report.counts.empty_removed_effect_hooks, 200);
    assert_eq!(report.counts.missing_effect_hooks, 3);
    assert_eq!(report.counts.missing_removed_effect_hooks, 3);
    let missing_hooks: BTreeSet<_> = rules
        .definitions
        .iter()
        .filter(|(_, def)| !def.effect_declared || !def.removed_effect_declared)
        .map(|(id, _)| id.as_str())
        .collect();
    assert_eq!(
        missing_hooks,
        [
            "indigenous_development_act",
            "mercenary_registration_act",
            "native_emissaries_act",
        ]
        .into_iter()
        .collect()
    );
    for id in &missing_hooks {
        let def = rules.definition(id).unwrap();
        assert!(!def.effect_declared && !def.removed_effect_declared);
    }
    assert_eq!(report.counts.modifier_entries, 387);
    assert_eq!(report.counts.mapped_modifiers, 341);
    assert_eq!(report.counts.unmapped_modifiers, 46);
    assert_eq!(report.counts.distinct_unmapped_modifier_keys, 41);
    for id in [
        "maritime_expertise_act",
        "the_recruiting_act",
        "trained_marines_act",
    ] {
        let entry = rules.definitions[id]
            .modifiers
            .iter()
            .find(|m| m.key == "allowed_marine_fraction")
            .unwrap();
        assert_eq!(entry.target, Some(ModifierKey::AllowedMarineFraction));
        assert_eq!(entry.state, PolicyModifierState::Consumed);
    }
    assert_eq!(report.counts.has_idea_group_references, 406);
    assert_eq!(report.counts.full_idea_group_references, 406);
    assert_eq!(report.counts.unresolved_gate_references, 812);
    assert_eq!(report.counts.missing_gate_references, 0);
    assert_eq!(report.counts.event_references, 5);
    assert_eq!(report.references.len(), 817);
    let unmapped_occurrences = rules
        .definitions
        .values()
        .flat_map(|def| def.modifiers.iter())
        .filter(|modifier| modifier.state == PolicyModifierState::UnmappedKey)
        .count();
    let unmapped_keys: BTreeSet<&str> = rules
        .definitions
        .values()
        .flat_map(|def| def.modifiers.iter())
        .filter(|modifier| modifier.state == PolicyModifierState::UnmappedKey)
        .map(|modifier| modifier.key.as_str())
        .collect();
    assert_eq!(unmapped_occurrences, 46);
    assert_eq!(unmapped_keys.len(), 41);
    let first_batch_modifiers: BTreeSet<ModifierKey> = rules
        .definitions
        .values()
        .flat_map(|def| def.modifiers.iter())
        .filter(|modifier| modifier.state == PolicyModifierState::Consumed)
        .filter_map(|modifier| modifier.target)
        .collect();
    assert_eq!(
        first_batch_modifiers,
        [
            ModifierKey::AdvisorCost,
            ModifierKey::AdvisorPool,
            ModifierKey::AeImpact,
            ModifierKey::AllowedMarineFraction,
            ModifierKey::ArmyTradition,
            ModifierKey::ArmyTraditionDecay,
            ModifierKey::ArtilleryCost,
            ModifierKey::ArtilleryLevelsAvailableVsFort,
            ModifierKey::ArtilleryPower,
            ModifierKey::BlockadeEfficiency,
            ModifierKey::BuildCost,
            ModifierKey::CanChainClaim,
            ModifierKey::CaptureShipChance,
            ModifierKey::CaravanPower,
            ModifierKey::CavalryCost,
            ModifierKey::CavalryPower,
            ModifierKey::ChurchPowerModifier,
            ModifierKey::ColonialRange,
            ModifierKey::ColonistPlacementChance,
            ModifierKey::CoreCreationCost,
            ModifierKey::CultureConversionCost,
            ModifierKey::Defensiveness,
            ModifierKey::DevelopmentCost,
            ModifierKey::DevelopmentCostInPrimaryCulture,
            ModifierKey::DiplomaticAnnexationCost,
            ModifierKey::DiplomaticReputation,
            ModifierKey::DiplomaticUpkeep,
            ModifierKey::Diplomats,
            ModifierKey::Discipline,
            ModifierKey::EmbracementCost,
            ModifierKey::EnvoyTravelTime,
            ModifierKey::FabricateClaimsCost,
            ModifierKey::FireDamageReceived,
            ModifierKey::FortMaintenanceModifier,
            ModifierKey::GalleyCost,
            ModifierKey::GalleyPower,
            ModifierKey::GarrisonSizeModifier,
            ModifierKey::GlobalAutonomy,
            ModifierKey::GlobalColonialGrowth,
            ModifierKey::GlobalHereticMissionaryStrength,
            ModifierKey::GlobalInstitutionSpread,
            ModifierKey::GlobalManpowerModifier,
            ModifierKey::GlobalMissionaryStrength,
            ModifierKey::GlobalOwnTradePower,
            ModifierKey::GlobalRegimentCost,
            ModifierKey::GlobalSailorsModifier,
            ModifierKey::GlobalShipCost,
            ModifierKey::GlobalShipRecruitSpeed,
            ModifierKey::GlobalShipTradePower,
            ModifierKey::GlobalSpyDefence,
            ModifierKey::GlobalTariffs,
            ModifierKey::GlobalTaxModifier,
            ModifierKey::GlobalTradePower,
            ModifierKey::GlobalUnrest,
            ModifierKey::GoodsProducedModifier,
            ModifierKey::GoverningCapacityModifier,
            ModifierKey::HarshTreatmentCost,
            ModifierKey::HeavyShipPower,
            ModifierKey::HostileAttrition,
            ModifierKey::IdeaCost,
            ModifierKey::ImproveRelationModifier,
            ModifierKey::InfantryCost,
            ModifierKey::InfantryPower,
            ModifierKey::InterestRate,
            ModifierKey::LandAttrition,
            ModifierKey::LandForcelimitModifier,
            ModifierKey::LandMaintenanceModifier,
            ModifierKey::LandMoraleModifier,
            ModifierKey::LeaderLandFire,
            ModifierKey::LeaderLandManeuver,
            ModifierKey::LeaderLandShock,
            ModifierKey::LeaderNavalFire,
            ModifierKey::LeaderNavalManeuver,
            ModifierKey::LeaderNavalShock,
            ModifierKey::LeaderSiege,
            ModifierKey::LibertyDesireFromSubjectDevelopment,
            ModifierKey::LightShipCost,
            ModifierKey::ManpowerInTrueFaithProvinces,
            ModifierKey::ManpowerRecoverySpeed,
            ModifierKey::MaxAbsolutism,
            ModifierKey::MercMaintenanceModifier,
            ModifierKey::MercenaryCost,
            ModifierKey::MercenaryManpower,
            ModifierKey::Merchants,
            ModifierKey::MilTechCostModifier,
            ModifierKey::Missionaries,
            ModifierKey::MonthlyFervorIncrease,
            ModifierKey::MonthlyPiety,
            ModifierKey::MoraleDamage,
            ModifierKey::MoraleDamageReceived,
            ModifierKey::MovementSpeed,
            ModifierKey::MayBuildSupplyDepot,
            ModifierKey::NativeAssimilation,
            ModifierKey::NativeUprisingChance,
            ModifierKey::NavalForcelimitModifier,
            ModifierKey::NavalMoraleModifier,
            ModifierKey::NavyTradition,
            ModifierKey::NavyTraditionDecay,
            ModifierKey::NoblesLoyaltyModifier,
            ModifierKey::NumAcceptedCultures,
            ModifierKey::PrivateerEfficiency,
            ModifierKey::ProductionEfficiency,
            ModifierKey::ProvinceTradePowerModifier,
            ModifierKey::RebelSupportEfficiency,
            ModifierKey::RecoverArmyMoraleSpeed,
            ModifierKey::RecoverNavyMoraleSpeed,
            ModifierKey::ReducedLibertyDesire,
            ModifierKey::ReducedLibertyDesireOnSameContinent,
            ModifierKey::ReformProgressGrowth,
            ModifierKey::ReinforceSpeed,
            ModifierKey::ReligiousUnity,
            ModifierKey::SameCultureAdvisorCost,
            ModifierKey::ShipDurability,
            ModifierKey::ShockDamage,
            ModifierKey::ShockDamageReceived,
            ModifierKey::SiegeAbility,
            ModifierKey::SpyOffence,
            ModifierKey::StabilityCostModifier,
            ModifierKey::StateMaintenanceModifier,
            ModifierKey::SunkShipMoraleHitRecieved,
            ModifierKey::ToleranceHeathen,
            ModifierKey::ToleranceHeretic,
            ModifierKey::ToleranceOwn,
            ModifierKey::TradeEfficiency,
            ModifierKey::TradeRange,
            ModifierKey::TradeSteering,
            ModifierKey::VassalForcelimitBonus,
            ModifierKey::VassalIncome,
            ModifierKey::WarscoreCostVsOtherReligion,
            ModifierKey::YearlyCorruption,
            ModifierKey::YearlyDevotion,
            ModifierKey::YearlyHarmony,
            ModifierKey::YearlyHordeUnity,
            ModifierKey::YearlyLegitimacy,
            ModifierKey::YearlyPrestige,
            ModifierKey::YearlyRepublicanTradition,
            ModifierKey::YearsOfNationalism,
            ModifierKey::YearsToIntegratePersonalUnion,
        ]
        .into_iter()
        .collect()
    );
    for (directory, tracked, files, total) in [
        ("common/ideas", true, 3, 18),
        ("common/government_reforms", true, 5, 17),
        ("common/event_modifiers", true, 2, 13),
        ("common/custom_ideas", false, 4, 8),
        ("common/church_aspects", false, 1, 1),
        ("common/great_projects", false, 1, 1),
        ("common/ages", false, 0, 0),
        ("common/technologies", false, 0, 0),
        ("common/static_modifiers", false, 0, 0),
        ("common/policies", false, 0, 0),
    ] {
        let summary = report
            .slot_source_directories
            .iter()
            .find(|summary| summary.directory == directory)
            .unwrap();
        assert_eq!(summary.tracked, tracked, "{directory}");
        assert_eq!(summary.files, files, "{directory}");
        assert_eq!(summary.total, total, "{directory}");
    }
    assert_eq!(report.counts.slot_source_references, 58);
    assert_eq!(report.counts.slot_source_tracked, 48);
    assert_eq!(report.counts.slot_source_untracked, 10);
    assert_eq!(report.slot_source_gaps.len(), 10);
    let slot_count = |directory: &str, key: &str| -> usize {
        report
            .slot_sources
            .iter()
            .filter(|record| record.directory == directory && record.key == key)
            .map(|record| record.count)
            .sum()
    };
    for (directory, key, count) in [
        ("common/ideas", "possible_policy", 5),
        ("common/ideas", "possible_adm_policy", 0),
        ("common/ideas", "possible_dip_policy", 2),
        ("common/ideas", "possible_mil_policy", 2),
        ("common/ideas", "free_policy", 2),
        ("common/ideas", "free_adm_policy", 3),
        ("common/ideas", "free_dip_policy", 1),
        ("common/ideas", "free_mil_policy", 3),
        ("common/government_reforms", "possible_policy", 2),
        ("common/government_reforms", "possible_adm_policy", 1),
        ("common/government_reforms", "possible_dip_policy", 2),
        ("common/government_reforms", "possible_mil_policy", 1),
        ("common/government_reforms", "free_policy", 7),
        ("common/government_reforms", "free_adm_policy", 2),
        ("common/government_reforms", "free_dip_policy", 2),
        ("common/government_reforms", "free_mil_policy", 0),
        ("common/event_modifiers", "possible_policy", 1),
        ("common/event_modifiers", "free_policy", 2),
        ("common/event_modifiers", "free_adm_policy", 4),
        ("common/event_modifiers", "free_dip_policy", 4),
        ("common/event_modifiers", "free_mil_policy", 2),
        ("common/custom_ideas", "possible_policy", 1),
        ("common/church_aspects", "free_adm_policy", 1),
        ("common/great_projects", "free_mil_policy", 1),
    ] {
        assert_eq!(slot_count(directory, key), count, "{directory}/{key}");
    }
    assert!(
        report
            .cross_domain_duplicate_ids
            .contains("the_witchcraft_act")
    );
    let witchcraft = rules.definition("the_witchcraft_act").unwrap();
    assert_eq!(witchcraft.power, MonarchPowerKind::Adm);
    let witchcraft_keys: BTreeSet<&str> = witchcraft
        .modifiers
        .iter()
        .map(|modifier| modifier.key.as_str())
        .collect();
    assert_eq!(
        witchcraft_keys,
        ["global_unrest", "global_missionary_strength"]
            .into_iter()
            .collect()
    );

    assert!(!report.idea_groups_linked);
    assert_eq!(report.unresolved.len(), 203);
    assert_eq!(report.class_counts.adm.unresolved, 67);
    assert_eq!(report.class_counts.dip.unresolved, 71);
    assert_eq!(report.class_counts.mil.unresolved, 65);
    for id in EXPECTED_REAL_EU4_POLICIES {
        let def = rules.definition(id).unwrap();
        assert_eq!(def.class, PolicyClass::Unresolved);
        assert_eq!(def.support.status, PolicySupportStatus::Deferred);
        assert!(
            def.support
                .has_code(PolicySupportGapCode::UnresolvedReference)
        );
    }
    let coop_initial = rules.definition("diplomatic_cooperation_act").unwrap();
    assert_eq!(coop_initial.power, MonarchPowerKind::Dip);
    assert_eq!(
        report.effective_sources["diplomatic_cooperation_act"].path,
        "common/policies/00_adm.txt"
    );
    let mandatory_initial = rules.definition("mandatory_service").unwrap();
    assert_eq!(mandatory_initial.power, MonarchPowerKind::Dip);
    assert_eq!(
        report.effective_sources["mandatory_service"].path,
        "common/policies/00_dip.txt"
    );
    let event_refs: Vec<_> = report
        .references
        .iter()
        .filter(|reference| reference.kind == PolicyReferenceKind::EventActivePolicy)
        .collect();
    assert_eq!(event_refs.len(), 5);
    assert!(event_refs.iter().all(|reference| {
        reference.target == "mandatory_service"
            && reference.resolved
            && !reference.supported
            && reference.key.as_deref() == Some("has_active_policy")
    }));
    assert_eq!(
        event_refs
            .iter()
            .filter(|reference| reference.path == "events/PirateEvents.txt")
            .count(),
        3
    );
    assert_eq!(
        event_refs
            .iter()
            .filter(|reference| reference.path == "events/MercenaryEvents.txt")
            .count(),
        1
    );
    let initial_event_reference_count = event_refs.len();
    assert_eq!(
        event_refs
            .iter()
            .filter(|reference| {
                reference.path == "common/scripted_triggers/00_scripted_triggers.txt"
            })
            .count(),
        1
    );
    assert_eq!(
        augustus_core::evaluate_policy_gate(
            &TriggerExpr::Not(Box::new(TriggerExpr::Unsupported)),
            &augustus_core::PolicyGateFacts::default(),
        ),
        augustus_core::script::TriBool::Unknown
    );

    let idea_rules = policy_idea_rules_from_stack(&stack);
    assert_eq!(idea_rules.groups.len(), 23);
    for group in [
        "economic_ideas",
        "trade_ideas",
        "quality_ideas",
        "quantity_ideas",
        "diplomatic_ideas",
        "offensive_ideas",
        "innovativeness_ideas",
    ] {
        assert!(idea_rules.groups.contains_key(group), "{group}");
    }
    for conditional in [
        "aristocracy_ideas",
        "plutocracy_ideas",
        "horde_gov_ideas",
        "theocracy_gov_ideas",
        "indigenous_ideas",
    ] {
        assert!(
            idea_rules.groups[conditional]
                .required_government_attribute
                .is_some()
        );
    }
    for skipped in ["maritime_ideas", "naval_ideas"] {
        assert!(!idea_rules.groups.contains_key(skipped), "{skipped}");
    }
    let before_definitions = catalog.policy_rules.definitions.clone();
    let mut linked_rules = std::mem::take(&mut catalog.policy_rules);
    let mut linked_report = std::mem::take(&mut catalog.policy_report);
    super::policies::link(
        &mut linked_rules,
        &mut linked_report,
        Some(&catalog),
        Some(&idea_rules),
    );
    catalog.policy_rules = linked_rules;
    catalog.policy_report = linked_report;
    let rules = &catalog.policy_rules;
    let report = &catalog.policy_report;
    assert!(report.idea_groups_linked);
    assert!(report.unresolved.is_empty());
    assert!(report.unresolved_groups.is_empty());
    assert_eq!(report.counts.unresolved_gate_references, 0);
    for (id, before) in &before_definitions {
        let after = rules.definition(id).unwrap();
        assert_eq!(before.power, after.power, "{id}");
        assert_eq!(before.potential, after.potential, "{id}");
        assert_eq!(before.allow, after.allow, "{id}");
        assert_eq!(before.modifiers, after.modifiers, "{id}");
        assert_eq!(before.effect, after.effect, "{id}");
        assert_eq!(before.removed_effect, after.removed_effect, "{id}");
        assert_eq!(before.effect_declared, after.effect_declared, "{id}");
        assert_eq!(
            before.removed_effect_declared, after.removed_effect_declared,
            "{id}"
        );
    }
    assert_eq!(report.class_counts.adm.g, 4);
    assert_eq!(report.class_counts.adm.u, 8);
    assert_eq!(report.class_counts.adm.c, 2);
    assert_eq!(report.class_counts.adm.p, 53);
    assert_eq!(report.class_counts.adm.total(), 67);
    assert_eq!(report.class_counts.dip.g, 20);
    assert_eq!(report.class_counts.dip.u, 10);
    assert_eq!(report.class_counts.dip.c, 1);
    assert_eq!(report.class_counts.dip.p, 40);
    assert_eq!(report.class_counts.dip.total(), 71);
    assert_eq!(report.class_counts.mil.g, 7);
    assert_eq!(report.class_counts.mil.u, 11);
    assert_eq!(report.class_counts.mil.c, 2);
    assert_eq!(report.class_counts.mil.p, 45);
    assert_eq!(report.class_counts.mil.total(), 65);
    let first_batch: BTreeSet<&str> = rules
        .definitions
        .values()
        .filter(|def| def.class == PolicyClass::FirstBatch)
        .map(|def| def.id.as_str())
        .collect();
    assert_eq!(
        first_batch,
        EXPECTED_REAL_EU4_POLICIES.into_iter().collect()
    );
    for id in EXPECTED_REAL_EU4_POLICIES {
        let def = rules.definition(id).unwrap();
        assert_eq!(def.class, PolicyClass::FirstBatch, "{id}");
        assert!(def.is_executable(), "{id}");
        assert_eq!(def.support.status, PolicySupportStatus::Supported, "{id}");
        assert!(def.support.gaps.is_empty(), "{id}: {:?}", def.support.gaps);
        assert!(def.modifiers.iter().all(|modifier| {
            modifier.state == PolicyModifierState::Consumed
                && modifier.consumer().is_some()
                && modifier.value.is_some()
        }));
    }
    let coop = rules.definition("diplomatic_cooperation_act").unwrap();
    assert_eq!(coop.power, MonarchPowerKind::Dip);
    assert_eq!(coop.class, PolicyClass::FirstBatch);
    assert_eq!(coop.support.status, PolicySupportStatus::Supported);
    assert!(
        coop.modifiers
            .iter()
            .any(|m| m.target == Some(ModifierKey::AdvisorCost)
                && m.is_consumed()
                && m.value == Some(ModifierValue::Permille(-150)))
    );
    let financial = rules.definition("financial_miracle_act").unwrap();
    assert!(
        financial
            .modifiers
            .iter()
            .any(|m| m.target == Some(ModifierKey::SameCultureAdvisorCost)
                && m.is_consumed()
                && m.value == Some(ModifierValue::Permille(-100)))
    );
    let spy = rules.definition("the_spy_discovery_act").unwrap();
    assert_eq!(spy.class, PolicyClass::FirstBatch);
    assert!(
        spy.modifiers
            .iter()
            .any(|m| m.target == Some(ModifierKey::AdvisorPool)
                && m.is_consumed()
                && m.value == Some(ModifierValue::Flat(augustus_core::Money::from(2))))
    );
    assert!(!coop.support.has_gap(
        PolicySupportGapCode::MissingConsumer,
        Some("diplomatic_reputation")
    ));
    let mandatory = rules.definition("mandatory_service").unwrap();
    assert_eq!(mandatory.power, MonarchPowerKind::Dip);
    assert_eq!(mandatory.class, PolicyClass::UnmappedModifier);
    assert_eq!(mandatory.support.status, PolicySupportStatus::Blocked);
    assert!(!mandatory.support.has_gap(
        PolicySupportGapCode::MissingReference,
        Some("plutocracy_ideas")
    ));
    assert!(mandatory.support.has_gap(
        PolicySupportGapCode::UnsupportedModifier,
        Some("reelection_cost")
    ));

    assert!(!mandatory.support.has_gap(
        PolicySupportGapCode::UnsupportedTrigger,
        Some("has_active_policy")
    ));
    assert!(report.references.iter().any(|reference| {
        reference.kind == PolicyReferenceKind::EventActivePolicy
            && reference.target == "mandatory_service"
            && !reference.supported
    }));
    let consumed_occurrences = rules
        .definitions
        .values()
        .flat_map(|def| def.modifiers.iter())
        .filter(|modifier| modifier.state == PolicyModifierState::Consumed)
        .count();
    for (id, rate, class) in [
        ("the_royal_commission_act", -15, PolicyClass::FirstBatch),
        ("centralization_power_act", -10, PolicyClass::FirstBatch),
        (
            "privy_council_establishment_act",
            -10,
            PolicyClass::FirstBatch,
        ),
    ] {
        let def = rules.definition(id).unwrap();
        assert_eq!(def.class, class, "{id}");
        assert_eq!(def.is_executable(), class == PolicyClass::FirstBatch);
        assert!(
            def.modifiers
                .iter()
                .any(|m| m.target == Some(ModifierKey::YearlyCorruption)
                    && m.is_consumed()
                    && m.value == Some(ModifierValue::Flat(augustus_core::Money::new(rate, 2))))
        );
    }
    assert_eq!(consumed_occurrences, 334);
    assert_eq!(report.counts.missing_consumer_modifiers, 7);
    let press = rules.definition("the_licensing_of_the_press_act").unwrap();
    assert_eq!(press.class, PolicyClass::BeyondFirstBatch);
    assert_eq!(press.support.status, PolicySupportStatus::Blocked);
    assert!(!press.is_executable());
    assert!(!press.support.has_gap(
        PolicySupportGapCode::MissingReference,
        Some("aristocracy_ideas")
    ));
    let merit = press
        .modifiers
        .iter()
        .find(|m| m.key == "meritocracy")
        .unwrap();
    assert_eq!(merit.target, Some(ModifierKey::YearlyMeritocracy));
    assert_eq!(
        merit.value,
        Some(ModifierValue::Flat(augustus_core::Money::new(5, 1)))
    );
    assert_eq!(merit.state, PolicyModifierState::MissingConsumer);
    assert_eq!(merit.consumer(), None);
    assert!(
        press
            .support
            .has_gap(PolicySupportGapCode::MissingConsumer, Some("meritocracy"))
    );
    assert!(!press.support.has_gap(
        PolicySupportGapCode::UnsupportedModifier,
        Some("meritocracy")
    ));
    // 已接入的政体资源不解除尚未支持的贤能值阻断。
    for (id, key, amount) in [
        (
            "devotion",
            ModifierKey::YearlyDevotion,
            augustus_core::Money::ONE,
        ),
        (
            "republican_tradition",
            ModifierKey::YearlyRepublicanTradition,
            augustus_core::Money::new(25, 2),
        ),
        (
            "horde_unity",
            ModifierKey::YearlyHordeUnity,
            augustus_core::Money::ONE,
        ),
    ] {
        let row = press.modifiers.iter().find(|m| m.key == id).unwrap();
        assert_eq!(row.target, Some(key));
        assert_eq!(row.value, Some(ModifierValue::Flat(amount)));
        assert!(row.is_consumed());
        assert!(
            !press
                .support
                .has_gap(PolicySupportGapCode::MissingConsumer, Some(id))
        );
        assert!(
            !press
                .support
                .has_gap(PolicySupportGapCode::UnsupportedModifier, Some(id))
        );
    }
    let dissolved = rules.definition("the_dissolution_act").unwrap();
    assert_eq!(
        dissolved
            .modifiers
            .iter()
            .find(|modifier| modifier.key == "global_tax_modifier")
            .and_then(|modifier| modifier.value),
        Some(ModifierValue::Permille(150))
    );

    let overlay = tempfile::tempdir().unwrap();
    let overlay_policy = overlay.path().join("common/policies/zz_overlay_probe.txt");
    fs::create_dir_all(overlay_policy.parent().unwrap()).unwrap();
    fs::write(
        &overlay_policy,
        r#"
the_dissolution_act = {
    monarch_power = ADM
    potential = {
        has_idea_group = diplomatic_ideas
        has_idea_group = economic_ideas
    }
    allow = {
        full_idea_group = diplomatic_ideas
        full_idea_group = economic_ideas
    }
    global_tax_modifier = 0.2
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
overlay_probe_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    trade_efficiency = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#,
    )
    .unwrap();
    let mut overlay_layers = stack.layers().to_vec();
    overlay_layers.push(ContentLayer {
        id: "mod:policy-overlay".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let overlay_stack = ContentStack::from_layers(overlay_layers);
    let (overlay_catalog, _overlay_diagnostics) = crate::compile_script_catalog(&overlay_stack);
    let overlay_idea_rules = policy_idea_rules_from_stack(&overlay_stack);
    assert_eq!(overlay_idea_rules.groups.len(), 23);
    let mut overlay_rules = overlay_catalog.policy_rules.clone();
    let mut overlay_report = overlay_catalog.policy_report.clone();
    super::policies::link(
        &mut overlay_rules,
        &mut overlay_report,
        Some(&overlay_catalog),
        Some(&overlay_idea_rules),
    );
    assert_eq!(overlay_report.counts.declarations, 205);
    assert_eq!(overlay_report.counts.unique_ids, 204);
    assert_eq!(overlay_report.counts.definitions, 204);
    assert_eq!(overlay_report.counts.overrides, 1);
    let override_record = &overlay_report.overrides[0];
    assert_eq!(override_record.id, "the_dissolution_act");
    assert_eq!(
        override_record.winner.path,
        "common/policies/zz_overlay_probe.txt"
    );
    assert_eq!(override_record.winner.layer, "mod:policy-overlay");
    assert_eq!(override_record.winner.ordinal, 0);
    assert_eq!(override_record.shadowed.path, "common/policies/00_adm.txt");
    assert_eq!(override_record.shadowed.layer, "base");
    assert!(
        override_record
            .conflict_fields
            .contains(&"global_tax_modifier".to_owned())
    );
    assert!(
        override_record
            .conflict_fields
            .contains(&"global_autonomy".to_owned())
    );
    let overlay_dissolved = overlay_rules.definition("the_dissolution_act").unwrap();
    assert_eq!(overlay_dissolved.class, PolicyClass::FirstBatch);
    assert_eq!(overlay_dissolved.modifiers.len(), 1);
    assert_eq!(overlay_dissolved.modifiers[0].key, "global_tax_modifier");
    assert_eq!(
        overlay_dissolved.modifiers[0].value,
        Some(ModifierValue::Permille(200))
    );
    let overlay_new = overlay_rules.definition("overlay_probe_act").unwrap();
    assert_eq!(overlay_new.class, PolicyClass::FirstBatch);
    assert_eq!(overlay_new.support.status, PolicySupportStatus::Supported);
    assert_eq!(overlay_report.class_counts.adm.total(), 68);
    assert_eq!(
        overlay_report.class_counts.adm.p,
        report.class_counts.adm.p + 1
    );
    assert_eq!(overlay_report.class_counts.dip.total(), 71);
    assert_eq!(overlay_report.class_counts.mil.total(), 65);

    let _ = writeln!(
        out,
        "counts declarations={} unique={} definitions={} disabled={} overrides={} \
         empty_effect={} empty_removed={} missing_effect={} missing_removed={} \
         modifiers entries={} mapped={} unmapped={} distinct_unmapped={} missing_consumer={} \
         gates has={} full={} events={} slots={} tracked={} untracked={} diagnostics={}",
        report.counts.declarations,
        report.counts.unique_ids,
        report.counts.definitions,
        report.counts.disabled,
        report.counts.overrides,
        report.counts.empty_effect_hooks,
        report.counts.empty_removed_effect_hooks,
        report.counts.missing_effect_hooks,
        report.counts.missing_removed_effect_hooks,
        report.counts.modifier_entries,
        report.counts.mapped_modifiers,
        report.counts.unmapped_modifiers,
        report.counts.distinct_unmapped_modifier_keys,
        report.counts.missing_consumer_modifiers,
        report.counts.has_idea_group_references,
        report.counts.full_idea_group_references,
        report.counts.event_references,
        report.counts.slot_source_references,
        report.counts.slot_source_tracked,
        report.counts.slot_source_untracked,
        diagnostics.len(),
    );
    for (power, tally) in [
        ("ADM", &report.class_counts.adm),
        ("DIP", &report.class_counts.dip),
        ("MIL", &report.class_counts.mil),
    ] {
        let _ = writeln!(
            out,
            "class {power}: G={} U={} C={} P={} total={}",
            tally.g,
            tally.u,
            tally.c,
            tally.p,
            tally.total()
        );
    }
    for id in EXPECTED_REAL_EU4_POLICIES {
        let def = rules.definition(id).unwrap();
        let _ = writeln!(
            out,
            "prototype {id}: power={:?} class={:?} status={:?} modifiers={:?}",
            def.power,
            def.class,
            def.support.status,
            def.modifiers
                .iter()
                .map(|modifier| (&modifier.key, modifier.target, modifier.value))
                .collect::<Vec<_>>()
        );
    }
    for id in ["diplomatic_cooperation_act", "mandatory_service"] {
        let def = rules.definition(id).unwrap();
        let _ = writeln!(
            out,
            "reverse {id}: power={:?} source={} class={:?} status={:?} gaps={:?}",
            def.power,
            report.effective_sources[id].path,
            def.class,
            def.support.status,
            def.support
                .gaps
                .iter()
                .map(|gap| (gap.code.as_str(), gap.key.as_deref()))
                .collect::<Vec<_>>()
        );
    }
    let _ = writeln!(
        out,
        "event_references={} slot_sources={:?} cross_domain={:?} overlay_overrides={} overlay_class_adm={:?}",
        initial_event_reference_count,
        report
            .slot_source_directories
            .iter()
            .map(|summary| (
                summary.directory.as_str(),
                summary.tracked,
                summary.files,
                summary.total
            ))
            .collect::<Vec<_>>(),
        report.cross_domain_duplicate_ids,
        overlay_report.counts.overrides,
        overlay_report.class_counts.adm,
    );
    println!("{out}");
}

const POLICY_SCRIPT_POLICY_DECLARATIONS: &str = r#"
usable_policy_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
mandatory_service = {
    monarch_power = DIP
    potential = {
        has_idea_group = trade_ideas
        has_idea_group = plutocracy_ideas
    }
    allow = {
        full_idea_group = trade_ideas
        full_idea_group = plutocracy_ideas
    }
    trade_efficiency = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
hooked_policy_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = { future_policy_switch = mandatory_service }
    removed_effect = {
        hidden_effect = { external_policy_switch = mandatory_service }
    }
    ai_will_do = { factor = 1 }
}
strong_switch_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    strong_policy_switch = yes
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#;

const POLICY_SCRIPT_SCRIPTED_TRIGGERS: &str = r#"
policy_active_trigger = {
    has_active_policy = $policy$
}
policy_negative_trigger = {
    NOT = { has_active_policy = $policy$ }
}
"#;

const POLICY_SCRIPT_SCRIPTED_EFFECTS: &str = r#"
policy_gift_effect = {
    hidden_effect = {
        if = {
            limit = { has_active_policy = $policy$ }
            set_country_flag = policy_script_gift
        }
    }
}
external_policy_switch_effect = {
    external_policy_switch = $target$
}
"#;

const POLICY_SCRIPT_EVENTS: &str = r#"
country_event = {
    id = policy_script.clean
    is_triggered_only = yes
    trigger = { has_active_policy = usable_policy_act }
    immediate = { set_country_flag = policy_script_clean }
    option = {
        name = policy_script.clean.a
        trigger = { has_active_policy = usable_policy_act }
        effect = { set_country_flag = policy_script_picked }
    }
}
country_event = {
    id = policy_script.macro_clean
    is_triggered_only = yes
    trigger = { policy_active_trigger = { policy = usable_policy_act } }
    option = { name = policy_script.macro_clean.a effect = { set_country_flag = policy_script_macro_clean } }
}
country_event = {
    id = policy_script.macro_negative_missing
    is_triggered_only = yes
    trigger = { policy_negative_trigger = { policy = mandatory_service } }
    option = { name = policy_script.macro_negative_missing.a effect = { set_country_flag = policy_script_neg_missing } }
}
country_event = {
    id = policy_script.macro_negative_usable
    is_triggered_only = yes
    trigger = { policy_negative_trigger = { policy = usable_policy_act } }
    option = { name = policy_script.macro_negative_usable.a effect = { set_country_flag = policy_script_neg_usable } }
}
country_event = {
    id = policy_script.invalid_shapes
    is_triggered_only = yes
    trigger = {
        has_active_policy = { policy = usable_policy_act }
        has_active_policy = ROOT
        has_active_policy = yes
        has_active_policy = 123
        has_active_policy = $POLICY$
    }
    option = { name = policy_script.invalid_shapes.a }
}
country_event = {
    id = policy_script.effect_position_policy
    is_triggered_only = yes
    trigger = { always = yes }
    option = {
        name = policy_script.effect_position_policy.a
        effect = { has_active_policy = mandatory_service }
    }
}
country_event = {
    id = policy_script.options
    is_triggered_only = yes
    trigger = { always = yes }
    option = {
        name = policy_script.options.a
        trigger = { has_active_policy = usable_policy_act }
        effect = { set_country_flag = policy_script_option_a }
    }
    option = {
        name = policy_script.options.b
        trigger = { always = yes }
        effect = {
            if = {
                limit = { has_active_policy = missing_policy_ref }
                set_country_flag = policy_script_bad
            }
            external_policy_switch = mandatory_service
        }
    }
}
country_event = {
    id = policy_script.macro_effect
    is_triggered_only = yes
    trigger = { always = yes }
    immediate = { policy_gift_effect = { policy = missing_policy_ref } }
    option = {
        name = policy_script.macro_effect.a
        effect = { external_policy_switch_effect = { target = mandatory_service } }
    }
}
country_event = {
    id = policy_script.after_unknown
    is_triggered_only = yes
    trigger = { always = yes }
    option = { name = policy_script.after_unknown.a effect = { set_country_flag = policy_script_after_ok } }
    after = {
        if = {
            limit = { has_active_policy = missing_policy_ref }
            set_country_flag = policy_script_after_bad
        }
    }
}
country_event = {
    id = policy_script.hidden_companion
    is_triggered_only = yes
    trigger = { always = yes }
    immediate = {
        hidden_effect = {
            if = {
                limit = { has_active_policy = missing_policy_ref }
                set_country_flag = policy_script_hidden_gift
            }
            external_policy_switch = mandatory_service
        }
    }
    option = { name = policy_script.hidden_companion.a }
}
country_event = {
    id = policy_script.delayed_source
    is_triggered_only = yes
    trigger = { always = yes }
    immediate = { country_event = { id = policy_script.delayed_target days = 1 } }
    option = { name = policy_script.delayed_source.a }
}
country_event = {
    id = policy_script.delayed_target
    is_triggered_only = yes
    trigger = { has_active_policy = mandatory_service }
    option = { name = policy_script.delayed_target.a }
}
country_event = {
    id = policy_script.companion_mixed
    is_triggered_only = yes
    trigger = { always = yes }
    immediate = {
        set_country_flag = policy_script_lead
        if = {
            limit = { has_active_policy = missing_policy_ref }
            set_country_flag = policy_script_benefit
            external_policy_switch = mandatory_service
        }
        set_country_flag = policy_script_tail
    }
    option = { name = policy_script.companion_mixed.a }
}
country_event = {
    id = policy_script.malformed_effect
    is_triggered_only = yes
    trigger = { always = yes }
    option = {
        name = policy_script.malformed_effect.a
        effect = { add_treasury = not_a_number }
    }
}
"#;

const POLICY_SCRIPT_DECISIONS: &str = r#"
country_decisions = {
    policy_script_dec_clean = {
        potential = { has_active_policy = usable_policy_act }
        allow = { has_active_policy = usable_policy_act }
        effect = { add_stability = 1 }
        ai_will_do = { factor = 1 }
    }
    policy_script_dec_unknown = {
        potential = { always = yes }
        allow = { has_active_policy = hooked_policy_act }
        effect = {
            if = {
                limit = { has_active_policy = missing_policy_ref }
                add_stability = 1
            }
            external_policy_switch = mandatory_service
        }
        ai_will_do = { factor = 1 }
    }
}
"#;

fn policy_script_policy_files() -> Vec<(&'static str, &'static str)> {
    vec![
        (POLICY_DEFINES_PATCH_PATH, POLICY_DEFINES_PATCH),
        (POLICY_IDEAS_PATH, POLICY_IDEAS),
        (
            "common/policies/00_policy_script_events.txt",
            POLICY_SCRIPT_POLICY_DECLARATIONS,
        ),
        (
            "common/scripted_triggers/00_policy_script_triggers.txt",
            POLICY_SCRIPT_SCRIPTED_TRIGGERS,
        ),
        (
            "common/scripted_effects/00_policy_script_effects.txt",
            POLICY_SCRIPT_SCRIPTED_EFFECTS,
        ),
        ("events/00_policy_script_events.txt", POLICY_SCRIPT_EVENTS),
        (
            "decisions/00_policy_script_decisions.txt",
            POLICY_SCRIPT_DECISIONS,
        ),
    ]
}

fn policy_script_restore_policies(
    content: &augustus_core::World,
    date: augustus_core::GameDate,
    active: &[(&str, &str)],
) -> augustus_core::World {
    use augustus_core::{
        ActivePolicy, PolicyState, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame,
        Simulation,
    };
    let simulation = Simulation::new(date);
    let envelope = SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: "test".into(),
        debug_tainted: false,
        opening_date: date,
        game: SavedGame::capture(content, &simulation, "FRA"),
    };
    let mut value = serde_json::to_value(&envelope).unwrap();
    for country in value["game"]["countries"].as_array_mut().unwrap() {
        let tag = country["tag"].as_str().unwrap().to_owned();
        let state = active
            .iter()
            .find(|(candidate, _)| *candidate == tag)
            .map(|(_, id)| {
                PolicyState::new(
                    1,
                    [((*id).to_owned(), ActivePolicy::new(date))]
                        .into_iter()
                        .collect(),
                )
            })
            .unwrap_or_default();
        country["policies"] = serde_json::to_value(&state).unwrap();
    }
    let envelope = SaveCodec::decode_json(&serde_json::to_vec(&value).unwrap()).unwrap();
    envelope.game.restore(content).unwrap().world
}

#[test]
fn policy_trigger_events_audit_scripts_and_macro_references() {
    use augustus_core::{
        MonarchPowerKind, PolicyClass, PolicyModifierState, PolicySupportGapCode,
        PolicySupportStatus,
        script::{EffectStmt as E, ScriptSection, ScriptSupportCode, TriBool, TriggerExpr},
    };
    let files = policy_script_policy_files();
    let (catalog, diagnostics) = policy_linked_catalog(&files, &["trade_ideas", "economic_ideas"]);
    let rules = &catalog.policy_rules;
    let report = &catalog.policy_report;
    let usable = rules.definition("usable_policy_act").unwrap();
    assert_eq!(usable.power, MonarchPowerKind::Adm);
    assert_eq!(usable.class, PolicyClass::FirstBatch);
    assert_eq!(usable.support.status, PolicySupportStatus::Supported);
    assert!(usable.support.gaps.is_empty());
    assert!(usable.effect_declared && usable.removed_effect_declared);
    assert!(usable.effect.is_empty() && usable.removed_effect.is_empty());
    assert!(augustus_core::script::policy_definition_executable(usable));
    let mandatory = rules.definition("mandatory_service").unwrap();
    assert_eq!(mandatory.class, PolicyClass::MissingIdeaGroup);
    assert_eq!(mandatory.support.status, PolicySupportStatus::Blocked);
    assert!(mandatory.support.has_gap(
        PolicySupportGapCode::MissingReference,
        Some("plutocracy_ideas")
    ));
    assert!(!augustus_core::script::policy_definition_executable(
        mandatory
    ));
    let hooked = rules.definition("hooked_policy_act").unwrap();
    assert_eq!(hooked.class, PolicyClass::BeyondFirstBatch);
    assert_eq!(hooked.support.status, PolicySupportStatus::Blocked);
    assert!(hooked.effect_declared && hooked.removed_effect_declared);
    assert_eq!(
        hooked.effect,
        [E::UnsupportedNamed("future_policy_switch".into())]
    );
    assert_eq!(
        hooked.removed_effect,
        [E::UnsupportedNamed("external_policy_switch".into())]
    );
    for key in [
        "effect",
        "removed_effect",
        "future_policy_switch",
        "external_policy_switch",
    ] {
        assert!(
            hooked
                .support
                .has_gap(PolicySupportGapCode::UnsupportedEffect, Some(key)),
            "missing named hook gap for {key}"
        );
    }
    let strong = rules.definition("strong_switch_act").unwrap();
    assert_eq!(strong.class, PolicyClass::UnmappedModifier);
    assert_eq!(strong.support.status, PolicySupportStatus::Blocked);
    let strong_switch = strong
        .modifiers
        .iter()
        .find(|modifier| modifier.key == "strong_policy_switch")
        .unwrap();
    assert_eq!(strong_switch.state, PolicyModifierState::UnmappedKey);
    assert!(strong.support.has_gap(
        PolicySupportGapCode::UnsupportedModifier,
        Some("strong_policy_switch")
    ));
    assert!(strong.support.gaps.iter().any(|gap| {
        gap.code == PolicySupportGapCode::UnsupportedModifier
            && gap.key.as_deref() == Some("strong_policy_switch")
            && gap.detail.as_deref() == Some("unmapped_modifier_key")
    }));
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::UnknownStatement { key, .. } if key == "future_policy_switch"
    )));
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::UnknownStatement { key, .. } if key == "external_policy_switch"
    )));
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::UnknownStatement { key, .. }
            if key == "external_policy_switch@external_policy_switch_effect"
    )));
    let invalid_policy_key = diagnostics
        .iter()
        .filter(|diagnostic| {
            matches!(
                diagnostic,
                ScriptDiagnostic::InvalidValue { key, .. } if key == "has_active_policy"
            )
        })
        .count();
    assert!(invalid_policy_key >= 5, "{invalid_policy_key}");

    let event_refs: Vec<_> = report
        .references
        .iter()
        .filter(|reference| {
            reference.kind == augustus_core::PolicyReferenceKind::EventActivePolicy
                && reference.target == "mandatory_service"
        })
        .collect();
    assert!(!event_refs.is_empty());
    assert!(
        event_refs
            .iter()
            .all(|reference| { reference.resolved && !reference.supported })
    );
    let usable_refs: Vec<_> = report
        .references
        .iter()
        .filter(|reference| {
            reference.kind == augustus_core::PolicyReferenceKind::EventActivePolicy
                && reference.target == "usable_policy_act"
        })
        .collect();
    assert!(!usable_refs.is_empty());
    assert!(
        usable_refs
            .iter()
            .all(|reference| { reference.resolved && reference.supported })
    );
    assert!(
        usable
            .support
            .gaps
            .iter()
            .all(|gap| gap.code != PolicySupportGapCode::UnsupportedTrigger)
    );

    let clean = catalog.events["policy_script.clean"].clone();
    assert_eq!(
        clean.trigger,
        TriggerExpr::HasActivePolicy("usable_policy_act".into())
    );
    assert!(clean.references_policy_lexeme());
    let clean_audit = catalog.audit_event("policy_script.clean").unwrap();
    assert!(clean_audit.is_supported(), "{clean_audit:?}");
    assert!(clean_audit.dispatchable());
    assert!(clean_audit.trigger_gaps.is_empty());
    assert_eq!(clean_audit.option_mask(), vec![true]);
    let macro_clean_audit = catalog.audit_event("policy_script.macro_clean").unwrap();
    assert!(macro_clean_audit.is_supported(), "{macro_clean_audit:?}");
    assert_eq!(
        catalog.events["policy_script.macro_clean"].trigger,
        TriggerExpr::HasActivePolicy("usable_policy_act".into())
    );
    let macro_negative_missing = catalog
        .audit_event("policy_script.macro_negative_missing")
        .unwrap();
    assert!(!macro_negative_missing.is_supported());
    assert!(!macro_negative_missing.dispatchable());
    assert!(macro_negative_missing.trigger_gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedTrigger
            && gap.key.as_deref() == Some("mandatory_service")
            && gap.detail.as_deref() == Some("policy_unsupported:mandatory_service")
    }));
    assert_eq!(
        catalog.events["policy_script.macro_negative_missing"].trigger,
        TriggerExpr::Not(Box::new(TriggerExpr::HasActivePolicy(
            "mandatory_service".into()
        )))
    );
    let macro_negative_usable = catalog
        .audit_event("policy_script.macro_negative_usable")
        .unwrap();
    assert!(macro_negative_usable.is_supported());
    assert!(macro_negative_usable.dispatchable());
    assert!(macro_negative_usable.trigger_gaps.is_empty());

    let invalid_shapes = catalog.audit_event("policy_script.invalid_shapes").unwrap();
    assert!(!invalid_shapes.is_supported());
    let TriggerExpr::And(terms) = &catalog.events["policy_script.invalid_shapes"].trigger else {
        panic!("expected AND trigger for invalid shapes");
    };
    assert_eq!(terms.len(), 5);
    assert!(
        terms
            .iter()
            .all(|term| matches!(term, TriggerExpr::Unsupported))
    );
    assert!(
        invalid_shapes
            .trigger_gaps
            .iter()
            .filter(|gap| gap.code == ScriptSupportCode::UnsupportedTrigger)
            .count()
            >= 5
    );

    let effect_position = catalog
        .audit_event("policy_script.effect_position_policy")
        .unwrap();
    assert_eq!(
        catalog.events["policy_script.effect_position_policy"].options[0].effect,
        [E::UnsupportedNamed("has_active_policy".into())]
    );
    assert!(!effect_position.is_supported());
    assert!(effect_position.all_options_blocked());
    assert_eq!(effect_position.option_mask(), vec![false]);
    assert!(effect_position.options[0].effect.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedEffect
            && gap.key.as_deref() == Some("has_active_policy")
    }));
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::UnknownStatement { key, context, .. }
            if key == "has_active_policy"
                && *context == crate::script::UnknownContext::Effect
    )));
    let malformed = catalog
        .audit_event("policy_script.malformed_effect")
        .unwrap();
    let malformed_effect = &catalog.events["policy_script.malformed_effect"].options[0].effect;
    assert_eq!(
        malformed_effect,
        &[E::UnsupportedNamed("add_treasury".into())]
    );
    assert!(!malformed.is_supported());
    assert!(malformed.options[0].effect.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedEffect
            && gap.key.as_deref() == Some("add_treasury")
    }));
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::InvalidValue { key, value, .. }
            if key == "add_treasury" && value == "not_a_number"
    )));

    let options = catalog.audit_event("policy_script.options").unwrap();
    assert_eq!(options.option_mask(), vec![true, false]);
    assert_eq!(options.legal_option_indices(), vec![0]);
    assert!(options.is_supported());
    assert!(options.options[1].effect.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnknownTriggerReference
            && gap.key.as_deref() == Some("missing_policy_ref")
            && gap.path.contains("option[1].effect[0].if[0].limit")
    }));
    assert!(options.options[1].effect.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedEffect
            && gap.key.as_deref() == Some("external_policy_switch")
            && gap.path.contains("option[1].effect[1]")
    }));

    let macro_effect = catalog.audit_event("policy_script.macro_effect").unwrap();
    assert!(!macro_effect.is_supported());
    assert!(macro_effect.immediate.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnknownTriggerReference
            && gap.key.as_deref() == Some("missing_policy_ref")
            && gap.path.contains("immediate[0].if[0].limit")
    }));
    assert!(macro_effect.options[0].effect.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedEffect
            && gap.key.as_deref() == Some("external_policy_switch")
    }));

    let after_unknown = catalog.audit_event("policy_script.after_unknown").unwrap();
    assert!(!after_unknown.is_supported());
    assert!(!after_unknown.after.is_supported());
    assert_eq!(after_unknown.option_mask(), vec![false]);
    assert!(after_unknown.after.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnknownTriggerReference
            && gap.key.as_deref() == Some("missing_policy_ref")
    }));

    let hidden = catalog
        .audit_event("policy_script.hidden_companion")
        .unwrap();
    assert!(!hidden.is_supported());
    assert!(hidden.immediate.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnknownTriggerReference
            && gap.key.as_deref() == Some("missing_policy_ref")
    }));
    assert!(hidden.immediate.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedEffect
            && gap.key.as_deref() == Some("external_policy_switch")
    }));

    let delayed = catalog.audit_event("policy_script.delayed_source").unwrap();
    assert!(!delayed.is_supported());
    assert!(
        delayed
            .immediate
            .scheduled_events
            .contains("policy_script.delayed_target")
    );
    assert!(delayed.immediate.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedTrigger
            && gap.key.as_deref() == Some("mandatory_service")
            && gap.section == ScriptSection::NestedEvent
            && gap.path.contains(
                "events/policy_script.delayed_source.immediate[0].event[policy_script.delayed_target].trigger",
            )
    }));

    let mixed = catalog
        .audit_event("policy_script.companion_mixed")
        .unwrap();
    assert!(!mixed.is_supported());
    assert!(mixed.immediate.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnknownTriggerReference
            && gap.key.as_deref() == Some("missing_policy_ref")
            && gap.path.contains("immediate[1].if[0].limit")
    }));
    assert!(mixed.immediate.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedEffect
            && gap.key.as_deref() == Some("external_policy_switch")
            && gap.path.contains("immediate[1].if[0].body[1]")
    }));
    assert_eq!(
        catalog.events["policy_script.companion_mixed"].immediate[0],
        E::SetCountryFlag("policy_script_lead".into())
    );
    assert_eq!(
        catalog.events["policy_script.companion_mixed"].immediate[2],
        E::SetCountryFlag("policy_script_tail".into())
    );

    let dec_clean = catalog.audit_decision("policy_script_dec_clean").unwrap();
    assert!(dec_clean.is_supported());
    assert!(catalog.decisions["policy_script_dec_clean"].references_policy_lexeme());
    let dec_unknown = catalog.audit_decision("policy_script_dec_unknown").unwrap();
    assert!(!dec_unknown.is_supported());
    assert!(dec_unknown.allow_gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedTrigger
            && gap.key.as_deref() == Some("hooked_policy_act")
            && gap.detail.as_deref() == Some("policy_unsupported:hooked_policy_act")
    }));
    assert!(dec_unknown.effect.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnknownTriggerReference
            && gap.key.as_deref() == Some("missing_policy_ref")
    }));
    assert!(dec_unknown.effect.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedEffect
            && gap.key.as_deref() == Some("external_policy_switch")
    }));

    let scenario = opening(&[], "1444.11.11");
    let date = scenario.start_date();
    let base = scenario
        .state()
        .clone()
        .with_script_catalog(catalog.clone());
    let eval = Evaluator::new(&base, date, None);
    let fra = ScopeContext::country("FRA");
    assert_eq!(
        eval.eval_tri(
            &fra,
            &TriggerExpr::HasActivePolicy("usable_policy_act".into())
        ),
        TriBool::False
    );
    assert_eq!(
        eval.eval_tri(
            &fra,
            &TriggerExpr::Not(Box::new(TriggerExpr::HasActivePolicy(
                "usable_policy_act".into()
            )))
        ),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(
            &fra,
            &TriggerExpr::HasActivePolicy("mandatory_service".into())
        ),
        TriBool::Unknown
    );
    assert_eq!(
        eval.eval_tri(
            &fra,
            &TriggerExpr::Not(Box::new(TriggerExpr::HasActivePolicy(
                "mandatory_service".into()
            )))
        ),
        TriBool::Unknown
    );
    assert_eq!(
        eval.eval_tri(
            &fra,
            &catalog.events["policy_script.macro_negative_missing"].trigger
        ),
        TriBool::Unknown
    );
    assert!(!eval.eval_bool(
        &fra,
        &catalog.events["policy_script.macro_negative_missing"].trigger
    ));
    assert_eq!(
        eval.eval_tri(
            &fra,
            &catalog.events["policy_script.macro_negative_usable"].trigger
        ),
        TriBool::True
    );
    assert_eq!(
        eval.decision_status("FRA", &catalog.decisions["policy_script_dec_clean"]),
        (false, false)
    );

    let active = policy_script_restore_policies(&base, date, &[("FRA", "usable_policy_act")]);
    let active_eval = Evaluator::new(&active, date, None);
    assert_eq!(
        active_eval.eval_tri(
            &fra,
            &TriggerExpr::HasActivePolicy("usable_policy_act".into())
        ),
        TriBool::True
    );
    assert_eq!(
        active_eval.eval_tri(
            &fra,
            &TriggerExpr::Not(Box::new(TriggerExpr::HasActivePolicy(
                "usable_policy_act".into()
            )))
        ),
        TriBool::False
    );
    assert_eq!(
        active_eval.eval_tri(
            &fra,
            &catalog.events["policy_script.macro_negative_usable"].trigger
        ),
        TriBool::False
    );
    assert_eq!(
        active_eval.eval_tri(
            &fra,
            &TriggerExpr::HasActivePolicy("mandatory_service".into())
        ),
        TriBool::Unknown
    );
    assert_eq!(
        active_eval.decision_status("FRA", &catalog.decisions["policy_script_dec_clean"]),
        (true, true)
    );
    let clean_def = &catalog.events["policy_script.clean"];
    let clean_context = ScopeContext::country("FRA");
    assert_eq!(
        active_eval.eval_tri(&clean_context, &clean_def.trigger),
        TriBool::True
    );
    assert_eq!(
        active_eval.decision_status("ENG", &catalog.decisions["policy_script_dec_clean"]),
        (false, false)
    );
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_eu4_policy_events_audit_and_active_policy_references() {
    use augustus_core::script::{Evaluator, ScopeContext, TriBool, TriggerExpr};
    use augustus_core::{
        PolicyClass, PolicySupportGapCode, PolicySupportStatus, script::ScriptSupportCode,
    };
    let root = std::env::var_os("EU4_GAME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"D:\Home\EU4\eu4-runtime"));
    assert!(
        root.join("common/policies").is_dir(),
        "missing EU4 runtime at {}",
        root.display()
    );
    let stack = ContentStack::single_base(&root);
    let (mut catalog, _diagnostics) = crate::compile_script_catalog(&stack);
    let idea_rules = policy_idea_rules_from_stack(&stack);
    let mut rules = std::mem::take(&mut catalog.policy_rules);
    let mut report = std::mem::take(&mut catalog.policy_report);
    super::policies::link(&mut rules, &mut report, Some(&catalog), Some(&idea_rules));
    catalog.policy_rules = rules;
    catalog.policy_report = report;
    let rules = &catalog.policy_rules;
    let report = &catalog.policy_report;
    assert_eq!(report.counts.declarations, 203);
    assert_eq!(report.counts.definitions, 203);
    assert_eq!(report.counts.disabled, 0);
    let non_empty_hooks: Vec<_> = rules
        .definitions
        .iter()
        .filter(|(_, def)| !def.effect.is_empty() || !def.removed_effect.is_empty())
        .map(|(id, _)| id.as_str())
        .collect();
    assert!(non_empty_hooks.is_empty(), "{non_empty_hooks:?}");
    let missing_hooks: BTreeSet<_> = rules
        .definitions
        .iter()
        .filter(|(_, def)| !def.effect_declared || !def.removed_effect_declared)
        .map(|(id, _)| id.as_str())
        .collect();
    assert_eq!(missing_hooks.len(), 3);
    assert!(missing_hooks.contains("indigenous_development_act"));
    assert_eq!(rules.definitions.len(), 203);
    let mandatory = rules.definition("mandatory_service").unwrap();
    assert_eq!(mandatory.class, PolicyClass::UnmappedModifier);
    assert_eq!(mandatory.support.status, PolicySupportStatus::Blocked);
    assert!(!mandatory.support.has_gap(
        PolicySupportGapCode::MissingReference,
        Some("plutocracy_ideas")
    ));
    assert!(mandatory.support.has_gap(
        PolicySupportGapCode::UnsupportedModifier,
        Some("reelection_cost")
    ));

    assert!(!augustus_core::script::policy_definition_executable(
        mandatory
    ));
    let scenario = opening(&[], "1444.11.11");
    let eval_world = scenario
        .state()
        .clone()
        .with_script_catalog(catalog.clone());
    let eval = Evaluator::new(&eval_world, scenario.start_date(), None);
    let fra = ScopeContext::country("FRA");
    let mandatory_trigger = TriggerExpr::HasActivePolicy("mandatory_service".into());
    assert_eq!(eval.eval_tri(&fra, &mandatory_trigger), TriBool::Unknown);
    assert_eq!(
        eval.eval_tri(&fra, &TriggerExpr::Not(Box::new(mandatory_trigger.clone()))),
        TriBool::Unknown
    );
    assert!(!eval.eval_bool(&fra, &mandatory_trigger));
    let prototype_trigger = TriggerExpr::HasActivePolicy("the_dissolution_act".into());
    assert_eq!(eval.eval_tri(&fra, &prototype_trigger), TriBool::False);
    assert_eq!(
        eval.eval_tri(&fra, &TriggerExpr::Not(Box::new(prototype_trigger))),
        TriBool::True
    );
    let event_refs: Vec<_> = report
        .references
        .iter()
        .filter(|reference| reference.kind == augustus_core::PolicyReferenceKind::EventActivePolicy)
        .collect();
    assert_eq!(event_refs.len(), 5);
    assert!(
        event_refs
            .iter()
            .all(|reference| { reference.target == "mandatory_service" && reference.resolved })
    );
    assert_eq!(
        event_refs
            .iter()
            .filter(|reference| reference.path == "events/PirateEvents.txt")
            .count(),
        3
    );
    assert_eq!(
        event_refs
            .iter()
            .filter(|reference| reference.path == "events/MercenaryEvents.txt")
            .count(),
        1
    );
    let referencing_events: BTreeSet<_> = catalog
        .events
        .values()
        .filter(|event| event.references_policy_lexeme())
        .map(|event| event.id.as_str())
        .collect();
    assert!(
        referencing_events.contains("pirates.1"),
        "{referencing_events:?}"
    );
    assert!(
        referencing_events.contains("mercs.6"),
        "{referencing_events:?}"
    );
    let mercs = catalog.audit_event("mercs.6").unwrap();
    assert!(!mercs.is_supported());
    assert!(!mercs.dispatchable());
    assert!(mercs.trigger_gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedTrigger
            && gap.key.as_deref() == Some("mandatory_service")
            && gap.detail.as_deref() == Some("policy_unsupported:mandatory_service")
    }));
    let pirates = catalog.audit_event("pirates.1").unwrap();
    assert!(pirates.is_supported());
    let pirate_policy_gaps = pirates
        .options
        .iter()
        .enumerate()
        .filter(|(_, option)| {
            option.effect.gaps.iter().any(|gap| {
                gap.code == ScriptSupportCode::UnsupportedTrigger
                    && gap.key.as_deref() == Some("mandatory_service")
            })
        })
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    assert_eq!(pirate_policy_gaps.len(), 3, "{pirate_policy_gaps:?}");
    let supported_prototypes: BTreeSet<_> = rules
        .definitions
        .values()
        .filter(|def| def.class == PolicyClass::FirstBatch)
        .map(|def| def.id.as_str())
        .collect();
    assert_eq!(
        supported_prototypes,
        BTreeSet::from(EXPECTED_REAL_EU4_POLICIES)
    );
    let dissolved = rules.definition("the_dissolution_act").unwrap();
    assert_eq!(dissolved.class, PolicyClass::FirstBatch);
    assert_eq!(dissolved.support.status, PolicySupportStatus::Supported);
    assert!(augustus_core::script::policy_definition_executable(
        dissolved
    ));
    let mut out = String::new();
    use std::fmt::Write as _;
    let _ = writeln!(
        out,
        "declarations={} definitions={} non_empty_hooks={} missing_hooks={} event_refs={} referencing_events={:?} pirates_blocked_options={:?} mercs_dispatchable={} prototypes={:?}",
        report.counts.declarations,
        report.counts.definitions,
        non_empty_hooks.len(),
        missing_hooks.len(),
        event_refs.len(),
        referencing_events,
        pirate_policy_gaps,
        mercs.dispatchable(),
        supported_prototypes
    );
    println!("{out}");
}

#[test]
fn policy_declaration_hooks_keep_named_trigger_and_malformed_gaps() {
    use augustus_core::{
        PolicyClass, PolicySupportGapCode, PolicySupportStatus,
        script::{EffectStmt as E, TriggerExpr},
    };
    let files = vec![
        (POLICY_DEFINES_PATCH_PATH, POLICY_DEFINES_PATCH),
        (POLICY_IDEAS_PATH, POLICY_IDEAS),
        (
            "common/policies/00_policy_phase2.txt",
            r#"
usable_policy_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
trigger_hook_policy = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {
        if = {
            limit = { has_active_policy = usable_policy_act }
            set_country_flag = hook_effect_flag
        }
    }
    removed_effect = {
        if = {
            limit = { NOT = { has_active_policy = usable_policy_act } }
            set_country_flag = hook_removed_flag
        }
    }
    ai_will_do = { factor = 1 }
}
malformed_hook_policy = {
    monarch_power = DIP
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = yes
    removed_effect = {
        nonexistent_hook_effect = yes
    }
    ai_will_do = { factor = 1 }
}
"#,
        ),
    ];
    let (catalog, diagnostics) = policy_linked_catalog(&files, &["trade_ideas"]);
    let rules = &catalog.policy_rules;
    let usable = rules.definition("usable_policy_act").unwrap();
    assert_eq!(usable.class, PolicyClass::FirstBatch);
    assert_eq!(usable.support.status, PolicySupportStatus::Supported);
    assert!(usable.support.gaps.is_empty());
    assert!(augustus_core::script::policy_definition_executable(usable));

    let hook = rules.definition("trigger_hook_policy").unwrap();
    assert_eq!(hook.class, PolicyClass::BeyondFirstBatch);
    assert_eq!(hook.support.status, PolicySupportStatus::Blocked);
    assert!(
        hook.support
            .has_gap(PolicySupportGapCode::UnsupportedEffect, Some("effect"))
    );
    assert!(hook.support.has_gap(
        PolicySupportGapCode::UnsupportedEffect,
        Some("removed_effect")
    ));
    assert!(hook.support.gaps.iter().any(|gap| {
        gap.code == PolicySupportGapCode::UnsupportedEffect
            && gap.key.as_deref() == Some("usable_policy_act")
            && gap.detail.as_deref() == Some("effect_policy_trigger:effect")
    }));
    assert!(hook.support.gaps.iter().any(|gap| {
        gap.code == PolicySupportGapCode::UnsupportedEffect
            && gap.key.as_deref() == Some("usable_policy_act")
            && gap.detail.as_deref() == Some("effect_policy_trigger:removed_effect")
    }));
    assert!(matches!(
        hook.effect.first(),
        Some(E::If { branches, .. }) if matches!(
            branches.first(),
            Some((TriggerExpr::HasActivePolicy(id), _)) if id == "usable_policy_act"
        )
    ));

    let malformed = rules.definition("malformed_hook_policy").unwrap();
    assert_eq!(malformed.class, PolicyClass::BeyondFirstBatch);
    assert_eq!(malformed.support.status, PolicySupportStatus::Blocked);
    assert!(malformed.effect_declared && malformed.removed_effect_declared);
    assert_eq!(malformed.effect, [E::UnsupportedNamed("effect".into())]);
    assert_eq!(
        malformed.removed_effect,
        [E::UnsupportedNamed("nonexistent_hook_effect".into())]
    );
    assert!(malformed.support.gaps.iter().any(|gap| {
        gap.code == PolicySupportGapCode::InvalidParameter
            && gap.key.as_deref() == Some("effect")
            && gap.detail.as_deref() == Some("effect_not_object")
    }));
    assert!(malformed.support.has_gap(
        PolicySupportGapCode::UnsupportedEffect,
        Some("nonexistent_hook_effect")
    ));
    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        ScriptDiagnostic::UnknownStatement { key, .. }
            if key == "nonexistent_hook_effect"
    )));
}

#[test]
fn parliament_winners_replace_whole_entries_and_isolate_domains() {
    let files = [
        (
            "common/parliament_issues/a.txt",
            "same = { category = 2 allow = {} backing_percentage = 0 } broken = { category = 1 allow = {} } broken = { allow = {} }",
        ),
        (
            "common/parliament_bribes/a.txt",
            "same = { name = old trigger = {} effect = {} } same = { trigger = {} effect = {} }",
        ),
    ];
    let (catalog, _) = declaration_catalog(&files, &[]);
    let r = &catalog.parliament_rules;
    assert_eq!(r.bribes["same"].name, None);
    assert_eq!(
        r.issues["same"].backing_percentage,
        Some(augustus_core::Money::ZERO)
    );
    assert!(r.disabled.contains_key("issue/broken") && !r.issues.contains_key("broken"));
    assert_eq!(catalog.parliament_report.bribes.shadowed.len(), 1);
    let world = opening(&files, "1444.11.11");
    assert_eq!(&world.state().script_catalog().parliament_rules, r);
}

#[test]
fn parliament_optional_statements_preserve_prices_and_reject_extra_writes() {
    let (catalog, _) = declaration_catalog(
        &[
            (
                "common/scripted_effects/fees.txt",
                r#"fee = { if = { limit = { has_government_attribute = english_parliament } add_prestige = 1 } else = { [[cost]$cost$] } }"#,
            ),
            (
                "common/parliament_bribes/fees.txt",
                r#"
 valid = { trigger = {} effect = { if = { limit = { always = yes } fee = { cost = "add_prestige = -2" } } else = { fee = { cost = "add_prestige = -0.5" } } } }
 extra = { trigger = {} effect = { if = { limit = { always = yes } fee = { cost = "add_prestige = -2 add_prestige = 4" } } else = { fee = { cost = "add_prestige = -1" } } } }
 "#,
            ),
        ],
        &[],
    );
    let b = &catalog.parliament_rules.bribes;
    assert_eq!(
        b["valid"].costs_milli,
        [("add_prestige".into(), 2000), ("add_prestige".into(), 500)]
    );
    assert!(b["extra"].costs_milli.is_empty());
    assert!(
        b["extra"]
            .script
            .support
            .gaps
            .iter()
            .any(|g| g.path == "fragment")
    );
}

#[test]
fn parliament_issue_candidates_require_ordinary_gates_and_matching_rewards() {
    let (catalog, _) = declaration_catalog(
        &[(
            "common/parliament_issues/local.txt",
            r#"
            works_council = {
                category = 1 allow = { has_estate = masons }
                effect = { add_estate_loyalty = { estate = masons loyalty = 4 } }
                chance = { factor = 1 modifier = { factor = 3 NOT = { estate_loyalty = { estate = masons loyalty = 15 } } } }
            }
            mismatch = {
                category = 1 allow = { has_estate = masons }
                effect = { add_estate_loyalty = { estate = scribes loyalty = 4 } }
            }
            roads = {
                category = 1 allow = {} on_issue_taken = {}
                effect = { add_dip_power = 3 } modifier = { development_cost = -0.05 }
            }
            short = {
                category = 1 allow = {} effect_duration = 2
                effect = { add_dip_power = 3 } modifier = { development_cost = -0.05 }
            }
            unknown_gate = {
                category = 1 allow = { NOT = { unknown_access = yes } }
                effect = { add_dip_power = 3 } modifier = { development_cost = -0.05 }
            }
            unknown_weight = {
                category = 1 allow = {} chance = { factor = 1 modifier = { factor = 2 unknown_rule = yes } }
                effect = { add_dip_power = 3 } modifier = { development_cost = -0.05 }
            }
            unknown_clause = {
                category = 1 allow = {} chance = { factor = 1 unknown_rule = yes }
                effect = { add_dip_power = 3 } modifier = { development_cost = -0.05 }
            }
            extra = {
                category = 1 allow = {} effect = { add_dip_power = 3 }
                modifier = { development_cost = -0.05 discipline = 0.1 }
            }
            "#,
        )],
        &[],
    );
    let issues = &catalog.parliament_rules.issues;
    for id in ["works_council", "roads"] {
        assert!(issues[id].script.support.structural_candidate, "{id}");
    }
    for id in [
        "mismatch",
        "short",
        "unknown_gate",
        "unknown_weight",
        "unknown_clause",
        "extra",
    ] {
        assert!(!issues[id].script.support.structural_candidate, "{id}");
    }
}

#[test]
fn parliament_negative_trigger_calls_negate_the_expanded_gate() {
    use augustus_core::script::TriBool;
    let scenario = opening(
        &[
            (
                "common/scripted_triggers/seats.txt",
                "enough = { always = yes always = no }
                 uncertain = { always = yes unknown_seat_rule = yes }
                 requires_arg = { tag = $country$ }
                 has_reached_seat_threshold = { current_size_of_parliament = 7 }",
            ),
            (
                "common/parliament_bribes/seats.txt",
                "low = { trigger = { enough = no } effect = {} }
                 high = { trigger = { enough = yes } effect = {} }
                 missing = { trigger = { uncertain = no } effect = {} }
                 invalid = { trigger = { requires_arg = no } effect = {} }",
            ),
            (
                "decisions/seats.txt",
                "country_decisions = {
                    low = { allow = { enough = no } }
                    high = { allow = { enough = yes } }
                    missing = { allow = { uncertain = no } }
                    invalid = { allow = { requires_arg = no } }
                }",
            ),
        ],
        "1444.11.11",
    );
    let catalog = scenario.state().script_catalog();
    let params = &catalog.parliament_rules.params;
    assert!(!params.national_bribes_required(6));
    assert!(params.national_bribes_required(7));
    assert!(params.national_bribes_required(8));
    let items = &catalog.parliament_rules.bribes;
    let eval = Evaluator::new(scenario.state(), scenario.start_date(), None);
    let scope = ScopeContext::country("FRA");
    for (id, expected) in [
        ("low", TriBool::True),
        ("high", TriBool::False),
        ("missing", TriBool::Unknown),
        ("invalid", TriBool::Unknown),
    ] {
        assert_eq!(
            (
                eval.eval_tri(&scope, &items[id].trigger),
                eval.eval_tri(&scope, &catalog.decisions[id].allow),
            ),
            (expected, expected),
            "{id}"
        );
    }
    assert!(
        items["missing"]
            .script
            .support
            .gaps
            .iter()
            .any(|g| g.key == "unknown_seat_rule")
    );
}

#[test]
fn parliament_conditions_distinguish_inactive_unknown_and_wrong_scope() {
    use augustus_core::script::{ScopeTarget, TriBool};
    let opening = opening(
        &[
            (
                "common/governments/council.txt",
                "monarchy = { basic_reform = crown }",
            ),
            (
                "common/government_reforms/crown.txt",
                "crown = { basic_reform = yes monarchy = yes has_parliament = yes }",
            ),
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2 technology_group = belt government = monarchy",
            ),
            (
                "common/parliament_issues/motions.txt",
                "roads = { category = 2 allow = {} }",
            ),
            (
                "decisions/council.txt",
                r#"
            country_decisions = {
                idle = { allow = { has_active_debate = no current_size_of_parliament == 0 NOT = { current_debate = roads } } }
                unknown = { allow = { NOT = { current_debate = missing } } }
                empty = { allow = { has_seat_in_parliament = no } }
                fraction = { allow = { current_size_of_parliament < 0.5 } }
            }"#,
            ),
        ],
        "1444.11.11",
    );
    let w = opening.state();
    let date = opening.start_date();
    assert!(w.ordinary_parliament_status("FRA", date, None).is_ok());
    let eval = Evaluator::new(w, date, None);
    let check = |scope: &ScopeContext, id: &str| {
        eval.eval_tri(scope, &w.script_catalog().decisions[id].allow)
    };
    let country = ScopeContext::country("FRA");
    let province = ScopeContext::new(ScopeTarget::Province(1));
    assert_eq!(check(&country, "idle"), TriBool::True);
    assert_eq!(check(&ScopeContext::country("ENG"), "idle"), TriBool::True);
    assert_eq!(check(&province, "empty"), TriBool::True);
    assert_eq!(check(&country, "empty"), TriBool::Unknown);
    assert_eq!(check(&province, "idle"), TriBool::Unknown);
    assert_eq!(check(&country, "unknown"), TriBool::Unknown);
    assert_eq!(check(&country, "fraction"), TriBool::Unknown);
}

#[test]
fn parliament_offers_use_declared_weights_and_concessions_recheck_the_seat() {
    use augustus_core::{
        DebateBlock, GovernmentHistory, Money, ParliamentPayment, ParliamentPhase, ParliamentState,
        SeatVote, World,
        script::ProvinceGeography,
        sync::{SeatFrame, SeatSyncTarget},
    };
    let opening = opening(
        &[
            (
                "common/governments/council.txt",
                "monarchy = { basic_reform = crown }",
            ),
            (
                "common/government_reforms/crown.txt",
                "crown = { basic_reform = yes monarchy = yes has_parliament = yes }",
            ),
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2 technology_group = belt government = monarchy",
            ),
            (
                "common/static_modifiers/council.txt",
                "base_values = { num_of_parliament_issues = 1 }",
            ),
            (
                "common/parliament_issues/council.txt",
                r#"
          roads = { category = 1 allow = {} effect = { add_dip_power = 4 } modifier = { development_cost = -0.04 }
                    chance = { factor = 1.5 modifier = { num_of_loans = 0 factor = 2 } } }
          charter = { category = 1 allow = {} effect = { change_government_reform_progress = 6 } modifier = { reform_progress_growth = 0.1 } }
          missing = { category = 1 allow = { has_estate = scribes } effect = { add_estate_loyalty = { estate = scribes loyalty = 2 } } }
        "#,
            ),
            (
                "common/scripted_triggers/council.txt",
                r#"
          national = { current_size_of_parliament = 40 }
          halved_parliament_bribes = { has_country_flag = waiver }
          accepts_progress = { NOT = { current_debate = charter } }
          accepts = { accepts_$type$ = yes }
        "#,
            ),
            (
                "common/parliament_bribes/council.txt",
                r#"
          levy = {
            trigger = { national = no accepts = { type = progress } government_reform_progress = 10 }
            effect = { if = { limit = { halved_parliament_bribes = yes } change_government_reform_progress = -1 }
                       else = { change_government_reform_progress = -2 } }
          }
          honor = {
            trigger = { prestige = 3 FROM = { has_seat_in_parliament = yes } }
            effect = { if = { limit = { halved_parliament_bribes = yes } add_prestige = -0.5 }
                       else = { add_prestige = -1 } }
          }
        "#,
            ),
        ],
        "1444.11.11",
    );
    let date = opening.start_date();
    let w = opening.state();
    let mut fra = w.country("FRA").unwrap().clone();
    fra.prestige_milli = 3000;
    let ids = 1..=41;
    let mut catalog = w.script_catalog().clone();
    catalog.parliament_rules.params.debate_years = Some(2);
    catalog.parliament_rules.params.effect_years = Some(3);
    let world = World::new(
        [fra],
        ids.clone()
            .map(|n| (n, w.province(1).unwrap().clone()))
            .collect(),
        ids.clone(),
        [],
        w.military_rules().clone(),
        [],
    )
    .unwrap()
    .with_script_catalog(catalog)
    .with_age_rules(w.age_rules().clone(), date)
    .with_government_history([("FRA".into(), GovernmentHistory::default())].into())
    .with_script_geography(
        ids.map(|id| {
            (
                id,
                ProvinceGeography {
                    continent: Some("island".into()),
                    ..Default::default()
                },
            )
        })
        .collect(),
    );
    let pool = world.parliament_issue_pool("FRA", date, None).unwrap();
    assert_eq!(pool.limit, 1);
    assert_eq!(pool.weights["roads"], Money::from(3));
    assert_eq!(pool.weights["charter"], Money::ONE);
    assert_eq!(pool.excluded["missing"], DebateBlock::BrokenReference);
    let debate = |count: u32, issue: &str, balance: i64| {
        let (mut snapshot, _) = world.extract_seat_baseline(
            SeatSyncTarget::Country("FRA".into()),
            &[2; 42],
            SeatFrame {
                date,
                humans: &["FRA"],
                events: &[],
            },
        );
        let own = snapshot.initial.own.as_mut().unwrap();
        own.reform_progress_milli = Some(balance);
        let mut votes: std::collections::BTreeMap<_, _> =
            (1..=count).map(|id| (id, SeatVote::Backing)).collect();
        for (id, name) in [(1, "levy"), (2, "honor")] {
            votes.insert(
                id,
                SeatVote::Opposed {
                    bribe_id: Some(name.into()),
                },
            );
        }
        own.parliament = Some(ParliamentState {
            revision: 2,
            seats: (1..=count).collect(),
            phase: ParliamentPhase::Debating {
                issue_id: issue.into(),
                started_on: date,
                votes,
            },
        });
        let mut active = world.clone();
        active
            .apply_authoritative_baseline(&world, &snapshot)
            .unwrap();
        active
    };
    let levy = |w: &World| w.quote_parliament_bribe("FRA", 1, "levy", date, None);
    let active = debate(39, "roads", 10000);
    let price = levy(&active).unwrap();
    let earlier = augustus_core::GameDate::new(1444, 11, 10).unwrap();
    assert_eq!(
        active.quote_parliament_bribe("FRA", 1, "levy", earlier, None),
        Err(DebateBlock::Parliament(
            augustus_core::ParliamentBlock::InvalidDate
        ))
    );
    assert_eq!(price.threshold_milli, 10000);
    assert_eq!(
        price.payment,
        ParliamentPayment::ReformProgress { cost_milli: 2000 }
    );
    assert_eq!(price.balance_after_milli, 8000);
    assert_eq!(active.country("FRA").unwrap().reform_progress_milli, 10000);
    assert_eq!(
        levy(&debate(39, "roads", 9999)),
        Err(DebateBlock::InsufficientProgress)
    );
    for (count, issue) in [(40, "roads"), (41, "roads"), (39, "charter")] {
        assert_eq!(
            levy(&debate(count, issue, 10000)),
            Err(DebateBlock::BribeUnavailable)
        );
    }
    assert_eq!(
        active.quote_parliament_bribe("FRA", 3, "levy", date, None),
        Err(DebateBlock::AlreadyBacking)
    );
    let discounted =
        active.with_initial_country_flags([("FRA".into(), ["waiver".into()].into())].into());
    let fee = discounted
        .quote_parliament_bribe("FRA", 2, "honor", date, None)
        .unwrap();
    assert!(fee.halved);
    assert_eq!(fee.payment, ParliamentPayment::Prestige { cost_milli: 500 });
    assert_eq!(fee.balance_after_milli, 2500);

    // 从相同的在途票表对照单次与重复的国家成功钩子；候选结算不能写回原世界。
    let with_hook = |action: &str| {
        let (hooks, _) = declaration_catalog(
            &[
                (
                    "common/parliament_issues/local.txt",
                    "example = { category = 1 allow = {} }",
                ),
                ("common/on_actions/council.txt", action),
                (
                    "common/scripted_effects/counter.txt",
                    "record_passage = { hidden_effect = { change_variable = { which = issues_passed value = 1 } } }",
                ),
            ],
            &[],
        );
        let mut catalog = world.script_catalog().clone();
        catalog.parliament_rules.hooks = hooks.parliament_rules.hooks;
        debate(39, "charter", 10000).with_script_catalog(catalog)
    };
    let pending = with_hook("on_parliament_debate_succeeded = { record_passage = yes }");
    let forecast = pending
        .project_parliament_passage("FRA", date, None)
        .unwrap();
    assert_eq!(forecast.issues_passed_milli, 1000);
    assert_eq!(
        forecast.actual_reward,
        EffectStmt::ChangeGovernmentReformProgress(6000)
    );
    assert_eq!(forecast.until, date.checked_add_months(36).unwrap());
    assert_eq!(
        pending
            .project_parliament_passage("FRA", date, None)
            .unwrap(),
        forecast
    );
    assert_eq!(pending.country("FRA").unwrap().reform_progress_milli, 10000);
    assert_eq!(
        pending
            .script_state()
            .variable(&ScopeContext::country("FRA").current, "issues_passed"),
        0
    );
    let duplicate =
        with_hook("on_parliament_debate_succeeded = { record_passage = yes record_passage = yes }");
    assert_eq!(
        duplicate.project_parliament_passage("FRA", date, None),
        Err(DebateBlock::Unsupported)
    );
    assert_eq!(
        duplicate.country("FRA").unwrap().reform_progress_milli,
        10000
    );
    let malformed = with_hook("on_parliament_debate_succeeded = yes");
    assert_eq!(
        malformed.project_parliament_passage("FRA", date, None),
        Err(DebateBlock::Unsupported)
    );
}

#[test]
#[ignore = "requires local EU4 runtime"]
fn real_eu4_parliament_opening_links_candidates_without_enabling_actions() {
    let root = std::env::var_os("EU4_GAME_DIR").expect("EU4_GAME_DIR");
    use crate::{
        assets::dlc::{DlcSelection, selected_archives},
        content::ZipLayer,
    };
    let base = ContentStack::single_base(root);
    let mut layers = base.layers().to_vec();
    for archive in selected_archives(&base, &DlcSelection::default(), |_| {}).unwrap() {
        layers.push(ContentLayer {
            id: archive.layer_id,
            kind: LayerKind::Dlc,
            source: MountSource::Zip(std::sync::Arc::new(
                ZipLayer::open(&archive.archive_path).unwrap(),
            )),
            replace_paths: vec![],
        });
    }
    let opening = OpeningWorld::load_from_stack(&ContentStack::from_layers(layers)).unwrap();
    let catalog = opening.state().script_catalog();
    let r = &catalog.parliament_rules;
    let report = &catalog.parliament_report;
    let issues: Vec<_> = r
        .issues
        .values()
        .filter(|i| i.script.support.structural_candidate)
        .map(|i| &i.id)
        .collect();
    let bribes: Vec<_> = r
        .bribes
        .values()
        .filter(|i| i.script.support.structural_candidate)
        .map(|i| (&i.id, &i.costs_milli))
        .collect();
    eprintln!(
        "counts {:?} {:?} params {:?} seat {:?} gaps {:?} history {} hooks {} special {} capabilities {} issues {:?} bribes {:?}",
        (report.issues.inputs, r.issues.len()),
        (report.bribes.inputs, r.bribes.len()),
        r.params,
        r.seat_modifiers,
        r.support,
        report.history.len(),
        r.hooks.len(),
        r.special_sources.len(),
        r.capabilities.len(),
        issues,
        bribes
    );
    assert!(catalog.enabled_dlcs.contains("Emperor"));
    assert!(r.capabilities["parliamentary_reform"]["has_parliament"]);
    let pool = opening
        .state()
        .parliament_issue_pool("SCO", opening.start_date(), None)
        .unwrap();
    assert!(pool.weights.contains_key("reform_government_act"));
    assert!(pool.weights.contains_key("development_of_infrastructure"));
    assert!(!pool.weights.contains_key("cultural_unity_act"));
    eprintln!(
        "ordinary SCO weights {:?}, limit {}",
        pool.weights, pool.limit
    );
    assert!(
        !r.issues["cultural_unity_act"]
            .script
            .support
            .structural_candidate
    );
    for (id, prices) in [
        ("lose_prestige", [2000, 1000, 500]),
        ("pay_reform_progress", [4000, 2000, 1000]),
    ] {
        assert_eq!(
            r.bribes[id]
                .costs_milli
                .iter()
                .map(|(_, n)| *n)
                .collect::<Vec<_>>(),
            prices
        );
        assert!(!r.bribes[id].script.support.gaps.iter().any(|g| matches!(
            g.key.as_str(),
            "current_size_of_parliament" | "current_debate"
        )));
    }
    for id in &issues {
        eprintln!(
            "{id} {:?}",
            r.issues[*id]
                .script
                .support
                .gaps
                .iter()
                .map(|g| &g.key)
                .collect::<BTreeSet<_>>()
        );
    }
    assert!(report.linked);
    assert_eq!((report.issues.inputs, r.issues.len()), (108, 108));
    assert_eq!((report.bribes.inputs, r.bribes.len()), (116, 111));
    assert_eq!((issues.len(), bribes.len()), (13, 2));
    assert_eq!((report.history.len(), r.hooks.len()), (14, 5));
    assert_eq!(
        (r.params.issue_count, r.params.issue_base),
        (Some(5), Some(10))
    );
    assert_eq!(r.seat_modifiers.len(), 4);
    assert!(r.support.gaps.iter().any(|g| g.key == "yearly_corruption"));
}

#[test]
fn celestial_history_uses_opening_date_and_landed_candidate_only_once() {
    use augustus_core::{CelestialHistoryIssue as Issue, SavedGame, Simulation};
    let (base, _overlay) = overlay_stack(&[
        (
            "common/country_tags/empty.txt",
            r#"EMP = "countries/Fen.txt""#,
        ),
        (
            "history/diplomacy/celestial_empire.txt",
            r#"
        1444.11.14 = { celestial_emperor = XXX }
        1444.11.12 = { celestial_emperor = ENG }
        1444.11.10 = { celestial_emperor = FRA }
        1444.11.13 = { celestial_emperor = ENG celestial_emperor = FRA }
        1444.11.15 = { celestial_emperor = REB }
        1444.11.16 = { celestial_emperor = EMP }
    "#,
        ),
    ]);
    let dlc = tempfile::tempdir().unwrap();
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "Mandate of Heaven".into(),
        kind: LayerKind::Dlc,
        source: MountSource::Directory(dlc.path().into()),
        replace_paths: vec![],
    });
    let stack = ContentStack::from_layers(layers);
    let load = |stack: &ContentStack, date| {
        OpeningWorld::load_requested(stack, Some(date), None, None)
            .unwrap()
            .0
    };
    let report =
        |world: &augustus_core::World| world.script_catalog().celestial_report.opening.clone();
    let disabled = report(load(&base, "1444.11.11").state());
    assert_eq!(disabled.candidate.as_deref(), Some("FRA"));
    assert!(!disabled.eligible && disabled.issues.contains(&Issue::Disabled));
    let first = load(&stack, "1444.11.11");
    let initial = report(first.state());
    assert!(initial.eligible);
    assert_eq!(initial.candidate.as_deref(), Some("FRA"));
    let second = report(load(&stack, "1444.11.12").state());
    assert!(second.eligible);
    assert_eq!(second.candidate.as_deref(), Some("ENG"));
    assert_eq!(second.date, second.as_of);
    let third = report(load(&stack, "1444.11.13").state());
    assert_eq!(third.candidate.as_deref(), Some("FRA"));
    assert!(third.issues.contains(&Issue::Conflict(third.date.unwrap())));
    for (day, issue) in [
        ("1444.11.14", Issue::UnknownCountry),
        ("1444.11.15", Issue::Rebel),
        ("1444.11.16", Issue::Landless),
    ] {
        let invalid = report(load(&stack, day).state());
        assert!(!invalid.eligible && invalid.issues.contains(&issue));
    }
    let mut simulation = Simulation::new(first.start_date());
    let mut world = first.state().clone();
    simulation.advance_days(&mut world, 1, Some("FRA"));
    assert_eq!(report(&world), initial);
    let restored = SavedGame::capture(&world, &simulation, "FRA")
        .restore(first.state())
        .unwrap();
    assert_eq!(report(&restored.world), initial);
}

#[test]
fn celestial_layers_replace_empty_files_and_keep_empire_domains_separate() {
    let (catalog, _) = layered_declaration_catalog(&[
        &[
            ("common/decrees/empty.txt", "discard = { cost = 3 }"),
            ("common/decrees/z.txt", "first = {} keep = {}"),
            (
                "common/imperial_reforms/all.txt",
                "west = { empire = hre } east = { empire = celestial_empire disabled_by = a disabled_by = b }",
            ),
        ],
        &[
            ("common/decrees/empty.txt", ""),
            (
                "common/decrees/a.txt",
                "first = { cost = 0 duration = 9 modifier = { technology_cost = -0.2 } }",
            ),
        ],
    ]);
    let rules = catalog.celestial_rules;
    assert_eq!(rules.reforms.len(), 1);
    assert_eq!(rules.reforms[0].id, "east");
    assert!(!rules.reforms[0].gaps.is_empty());
    use augustus_core::CelestialClause::DisabledBy;
    assert_eq!(
        rules.reforms[0].clauses,
        [DisabledBy("a".into()), DisabledBy("b".into())]
    );
    assert_eq!(
        rules
            .decrees
            .iter()
            .map(|d| d.id.as_str())
            .collect::<Vec<_>>(),
        ["keep", "first"]
    );
    assert_eq!(rules.decrees[1].cost, Some(0.into()));
    assert!(
        catalog
            .celestial_report
            .files
            .iter()
            .any(|f| f.empty && f.path == "common/decrees/empty.txt" && f.layer == "mod:layer1")
    );
}

#[test]
fn celestial_rules_keep_units_conditions_and_block_partial_effects() {
    use augustus_core::{
        CelestialClause as C, CelestialGap as Gap, CelestialModifier as M, ModifierKey,
        ModifierValue, script::TriggerExpr,
    };
    let (catalog, _) = layered_declaration_catalog(&[&[
        (
            "common/defines/charge.lua",
            r#"
            NDefines.NDiplomacy.CELESTIAL_EMPIRE_MANDATE_PER_5_LOANS = -0.72
            NDefines.NDiplomacy.CELESTIAL_EMPIRE_MANDATE_PER_HUNDRED_NONTRIBUTARY_DEV = 0
            NDefines.NCountry.PS_STRENGTHEN_GOVERNMENT = 37
            NDefines.NCountry.STRENGTHEN_GOVERNMENT_MERITOCRACY = 8
        "#,
        ),
        (
            "common/scripted_triggers/rule.txt",
            "allowed = { always = yes }",
        ),
        (
            "common/decrees/actions.txt",
            r#"
            grant = {
                cost = 7 duration = 31
                potential = { allowed = yes } trigger = { always = no }
                trigger = { always = yes }
                modifier = { technology_cost = -0.03 imperial_mandate = 0.02 }
                effect = {} removed_effect = {}
                ai_will_do = { factor = 4 modifier = { factor = 2 always = no } }
            }
            expire = { cost = 7 duration = 31 modifier = { technology_cost = -0.03 } removed_effect = { add_prestige = 3 } }
            mixed = { cost = 7 duration = 31 modifier = { technology_cost = -0.03 mystery = 1 } }
        "#,
        ),
        (
            "common/static_modifiers/rule.txt",
            "base_values = { meritocracy = -3 } low_meritocracy = { yearly_corruption = 0.31 } negative_mandate = { fire_damage_received = 0.5 shock_damage_received = 0.25 }",
        ),
        (
            "common/triggered_modifiers/rule.txt",
            "penalty = { trigger = { owns = 7 } imperial_mandate = -0.08 }",
        ),
    ]]);
    let rules = catalog.celestial_rules;
    assert!(
        rules
            .static_modifiers
            .iter()
            .any(|d| d.id == "low_meritocracy" && d.gaps.is_empty())
    );
    let penalty = rules
        .static_modifiers
        .iter()
        .find(|d| d.id == "negative_mandate")
        .unwrap();
    assert!(matches!(
        penalty.clauses.as_slice(),
        [
            C::Modifier {
                value: M::Mapped(
                    ModifierKey::FireDamageReceived,
                    ModifierValue::Permille(500)
                ),
                ..
            },
            C::Modifier {
                value: M::Mapped(
                    ModifierKey::ShockDamageReceived,
                    ModifierValue::Permille(250)
                ),
                ..
            },
        ]
    ));
    let grant = &rules.decrees[0];
    assert!(grant.gaps.is_empty() && grant.ai_gaps.is_empty());
    assert_eq!(
        (grant.cost, grant.duration_days),
        (Some(7.into()), Some(31))
    );
    assert!(matches!(
        grant.clauses.as_slice(),
        [
            C::Potential(TriggerExpr::Always(true)),
            C::Trigger(TriggerExpr::Always(false)),
            C::Trigger(TriggerExpr::Always(true)),
            C::Modifier {
                value: M::Mapped(ModifierKey::TechnologyCost, ModifierValue::Permille(-30)), ..
            },
            C::Modifier { value: M::MonthlyMandate(m), .. },
            C::Effect(_), C::RemovedEffect(_), C::Ai(ai)
        ] if *m == "0.02".parse().unwrap()
            && ai.base_milli == 4000 && ai.modifiers[0].factor_milli == 2000
    ));
    assert!(
        rules.decrees[1]
            .gaps
            .contains(&Gap::UnsupportedHook("removed_effect".into()))
    );
    assert!(
        rules.decrees[2]
            .gaps
            .contains(&Gap::UnsupportedModifier("mystery".into()))
    );
    let p = rules.parameters;
    assert_eq!(p.yearly_per_five_loans, Some("-0.72".parse().unwrap()));
    assert_eq!(p.yearly_per_hundred_nontributary_dev, Some(0.into()));
    assert_eq!(p.strengthen_government_cost, Some(37));
    assert_eq!(p.strengthen_government_meritocracy, Some(8.into()));
    assert!(rules.static_modifiers.iter().any(|d| matches!(
        d.clauses.as_slice(),
        [C::Modifier { value: M::YearlyMeritocracy(n), .. }] if *n == (-3).into()
    )));
    assert!(rules.triggered_modifiers.iter().any(|d| matches!(
        d.clauses.as_slice(),
        [C::Trigger(TriggerExpr::Owns(_)), C::Modifier { value: M::MonthlyMandate(n), .. }]
            if *n == "-0.08".parse().unwrap()
    )));
}

#[test]
#[ignore = "requires EU4 1.37.5 and Domination"]
fn real_prussian_stages_settle_only_the_enabled_power_over_capacity() {
    use crate::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    use augustus_core::{
        AdministrationRules, Country, EconomyRules, GovernmentPublic, ModifierSource, Money,
        PowerChange, Province, ProvinceKind, Simulation, World,
    };
    let root = std::env::var_os("EU4_GAME_DIR").unwrap();
    let mut selection = RulesPreset::Base1375Free.selection();
    selection
        .dlcs
        .push("dlc/dlc119_domination/dlc119.zip".into());
    let mounted = assemble_rules(
        std::path::Path::new(&root),
        &ModCatalog::default(),
        selection,
    )
    .unwrap();
    let (catalog, _) = crate::compile_script_catalog(&mounted.stack);
    assert!(catalog.enabled_dlcs.contains("Domination"));
    let base = opening(&[], "1444.11.30");
    let date = base.start_date();
    let catalog = std::sync::Arc::new(catalog);
    let nation_with = |kind: &str, reform: &str, tax: u32, limit: i64, inflation: Money| {
        let gov = catalog.government_rules.government(kind).unwrap();
        let mut slots = vec![None; gov.tiers.len()];
        slots[gov.reform_tiers[reform]] = Some(reform.into());
        let mut nation = Country::new("RIV");
        nation.capital = Some(1);
        nation.finances.inflation = inflation;
        nation.government = Some(GovernmentPublic {
            kind: kind.into(),
            base_rank: 1,
            slots,
            legacy: None,
        });
        let history = augustus_core::default_government_history(
            &catalog.government_rules,
            nation.government.as_ref().unwrap(),
        );
        let mut land = Province::new(ProvinceKind::Land);
        land.owner = Some("RIV".into());
        land.controller = land.owner.clone();
        land.development.tax = Some(tax);
        land.development.production = Some(3);
        land.development.manpower = Some(2);
        World::new(
            [nation],
            [(1, land)].into(),
            [1],
            [],
            base.state().military_rules().clone(),
            [],
        )
        .unwrap()
        .with_script_catalog(catalog.clone())
        .with_government_history([("RIV".into(), history)].into())
        .with_script_geography(
            [(
                1,
                augustus_core::script::ProvinceGeography {
                    area: Some("bay".into()),
                    ..Default::default()
                },
            )]
            .into(),
        )
        .with_opening_states()
        .with_government_progress_rules(augustus_core::GovernmentProgressRules {
            development_scale: crate::Defines::load(&mounted.stack)
                .unwrap()
                .i64("NCountry", "COUNTRY_DEVELOPMENT_SCALE")
                .unwrap()
                .unwrap(),
            ..Default::default()
        })
        .with_administration_rules(AdministrationRules {
            penalty_id: Some("over_governing_capacity_modifier".into()),
            ..Default::default()
        })
        .with_economy_rules(EconomyRules {
            base_modifiers: [(
                ModifierKey::GoverningCapacity,
                ModifierValue::Flat(Money::from(limit)),
            )]
            .into(),
            ..Default::default()
        })
    };
    let make_world =
        |reform: &str, tax, limit| nation_with("monarchy", reform, tax, limit, Money::ZERO);
    let mut winds = RulesPreset::Base1375Free.selection();
    winds
        .dlcs
        .push("dlc/dlc136_winds_of_change/dlc136.zip".into());
    let winds_stack =
        assemble_rules(std::path::Path::new(&root), &ModCatalog::default(), winds).unwrap();
    let (winds, _) = crate::compile_script_catalog(&winds_stack.stack);
    assert!(winds.enabled_dlcs.contains("Winds of Change"));
    let winds = std::sync::Arc::new(winds);
    for (kind, reform, mid, pid) in [
        (
            "republic",
            "venice_merchants_reform",
            "council_of_ten",
            "authority_power",
        ),
        (
            "monarchy",
            "arabic_plutocracy_reform",
            "arabic_trade_influence",
            "arabic_trade_influence_power",
        ),
    ] {
        let inactive = nation_with(kind, reform, 10, 20, Money::ZERO);
        assert_ne!(inactive.has_government_mechanic("RIV", mid), Some(true));
        let mut world = inactive.with_script_catalog(winds.clone());
        assert_eq!(world.has_government_mechanic("RIV", mid), Some(true));
        let report = winds.power_support(mid, pid);
        assert!(report.supported, "{report:?}");
        let merchant_base = world
            .country_modifier_breakdown("RIV", ModifierKey::PlacedMerchantPower)
            .unwrap()
            .flat_total;
        let start = if kind == "republic" { 95_000 } else { 50_000 };
        world
            .change_government_power(
                "RIV",
                mid,
                pid,
                PowerChange::AddMilli(start),
                date,
                None,
                None,
            )
            .unwrap();
        let before = world
            .power_monthly_breakdown("RIV", mid, pid, date, None)
            .unwrap();
        println!("{pid} {before:?}");
        assert!(before.monthly_micro < 0);
        if kind == "republic" {
            assert_eq!(
                world
                    .country_modifier_breakdown("RIV", ModifierKey::MinLocalAutonomy)
                    .unwrap()
                    .flat_total,
                Money::from(19)
            );
            assert!(
                world
                    .country_modifier_breakdown("RIV", ModifierKey::CannotDeclareWar)
                    .unwrap()
                    .flat_total
                    > Money::ZERO
            );
        } else {
            assert_eq!(
                world
                    .country_modifier_breakdown("RIV", ModifierKey::PlacedMerchantPower)
                    .unwrap()
                    .flat_total,
                merchant_base + Money::new(75, 1)
            );
        }
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut world, 1, Some("RIV"));
        let actual = world
            .power_balance("RIV", mid, pid, sim.clock().date(), None)
            .unwrap();
        println!("{pid} {} {}", actual.value_milli, actual.remainder_micro);
        assert!(actual.value_milli < start);
        if kind == "republic" {
            assert_eq!(world.government_factions("RIV").unwrap().len(), 3);
        }
    }
    let modern = "russian_modernization_mechanic";
    let power = "russian_modernization";
    let def = catalog
        .government_rules
        .mechanic(modern)
        .unwrap()
        .power(power)
        .unwrap();
    assert_ne!(def.increases_with_global, Some(false));
    assert_eq!(
        catalog.modifiers["inflation"].power_values,
        [augustus_core::PowerModifierValue {
            power_id: power.into(),
            kind: augustus_core::PowerModifierValueKind::Monthly,
            amount: -10_000
        }]
    );
    for (kind, reform) in [
        ("monarchy", "tsardom"),
        ("republic", "great_veche_republic"),
    ] {
        for amount in [Money::ZERO, Money::new(125, 2)] {
            let mut state = nation_with(kind, reform, 10, 20, amount)
                .with_age_rules(base.state().age_rules().clone(), date);
            assert_eq!(
                state.has_government_mechanic("RIV", modern),
                Some(true),
                "{reform}"
            );
            assert_eq!(state.country("RIV").unwrap().finances.inflation, amount);
            let mut unverified = catalog.as_ref().clone();
            unverified.partial_monthly_keys.clear();
            let blocked = state.clone().with_script_catalog(unverified);
            assert!(matches!(
                blocked.power_monthly_breakdown("RIV", modern, power, date, None),
                Err(augustus_core::MechanicError::Unsupported {
                    first: augustus_core::SupportGapCode::UnverifiedSource,
                    ..
                })
            ));
            assert!(
                blocked
                    .government_mechanics("RIV")
                    .unwrap()
                    .power(modern, power)
                    .is_none()
            );
            state
                .change_government_power(
                    "RIV",
                    modern,
                    power,
                    PowerChange::AddMilli(50_000),
                    date,
                    None,
                    None,
                )
                .unwrap();
            let mut without_inflation = catalog.as_ref().clone();
            without_inflation
                .country_power_modifiers
                .remove("inflation");
            let mut control = state.clone().with_script_catalog(without_inflation);
            let mut expected_delta = 0;
            let mut control_sim = Simulation::new(date);
            let mut sim = Simulation::new(date);
            for days in [1, 31] {
                let now = sim.clock().date();
                let preview = state
                    .power_monthly_breakdown("RIV", modern, power, now, None)
                    .unwrap();
                assert!(preview.ruler_unverified);
                if days == 1 {
                    assert_eq!(
                        preview.monthly_sources_micro,
                        if amount.is_zero() { 0 } else { -12500 }
                    );
                }
                sim.advance_days(&mut state, days, Some("RIV"));
                let restored = augustus_core::SavedGame::capture(&state, &sim, "RIV")
                    .restore(&state)
                    .unwrap();
                state = restored.world;
                sim = restored.simulation;
                let actual = state
                    .power_balance("RIV", modern, power, sim.clock().date(), None)
                    .unwrap();
                println!(
                    "{reform} {amount} {days} {} {}",
                    actual.value_milli, actual.remainder_micro
                );
                control_sim.advance_days(&mut control, days, Some("RIV"));
                let other = control
                    .power_balance("RIV", modern, power, sim.clock().date(), None)
                    .unwrap();
                let difference = (actual.value_milli - other.value_milli) * 1000
                    + i64::from(actual.remainder_micro)
                    - i64::from(other.remainder_micro);
                let inflation = state.country("RIV").unwrap().finances.inflation;
                println!("inflation {inflation} delta {difference}");
                expected_delta +=
                    i64::try_from((inflation * Money::from(-10_000)).round()).unwrap();
                assert_eq!(difference, expected_delta);
                assert!(actual.value_milli < preview.balance.value_milli);
            }
            let mut lost = state.government_rules().clone();
            for condition in &mut lost.reforms.get_mut(reform).unwrap().conditionals {
                condition.government_abilities.retain(|id| id != modern);
            }
            let inactive = state.with_government_rules(lost);
            assert_eq!(inactive.has_government_mechanic("RIV", modern), Some(false));
        }
    }
    let mut court = make_world("ottoman_government", 295, 50).with_politics_rules(
        augustus_core::PoliticsRules {
            overextension_per_dev_permille: 2,
            ..Default::default()
        },
    );
    let mid = "ottoman_decadence_mechanic";
    let pid = "ottoman_decadence";
    let preview = court
        .power_monthly_breakdown("RIV", mid, pid, date, None)
        .unwrap();
    assert_eq!(
        preview.suppressed_monthly_sources_micro, 1_100_000,
        "{preview:?}"
    );
    // 超容一半同时降低行政效率，600‰ 名义过度扩张变为实际 750‰。
    assert_eq!(court.country_overextension_permille("RIV"), Some(750));
    assert_eq!((preview.gain_micro, preview.monthly_micro), (187_500, 0));
    court
        .change_government_power(
            "RIV",
            mid,
            pid,
            PowerChange::AddMilli(10_000),
            date,
            None,
            None,
        )
        .unwrap();
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut court, 1, Some("RIV"));
    let actual = court
        .power_balance("RIV", mid, pid, sim.clock().date(), None)
        .unwrap();
    assert_eq!((actual.value_milli, actual.remainder_micro), (11_875, 0));
    let mut plain = make_world("prussian_monarchy_base", 10, 20);
    let mid = "militarization_mechanic";
    let pid = "militarized_society";
    plain
        .change_government_power(
            "RIV",
            mid,
            pid,
            PowerChange::SetMilli(50_000),
            date,
            None,
            None,
        )
        .unwrap();
    let projected = plain
        .power_monthly_breakdown("RIV", mid, pid, date, None)
        .unwrap();
    assert_eq!(projected.monthly_micro, -825_000, "{projected:?}");
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut plain, 1, Some("RIV"));
    let actual = plain
        .power_balance("RIV", mid, pid, sim.clock().date(), None)
        .unwrap();
    assert_eq!((actual.value_milli, actual.remainder_micro), (49_175, 0));

    let world = make_world("prussian_monarchy", 10, 20);
    for (level, flag) in [
        (1, None),
        (2, Some("enable_second_mil_level_flag")),
        (3, Some("enable_third_mil_level_flag")),
    ] {
        let mut w = world.clone().with_initial_country_flags(
            [("RIV".into(), flag.into_iter().map(str::to_owned).collect())].into(),
        );
        let mid = format!("prussian_militarization_mechanic_{level}");
        let pid = format!("prussian_militarized_society_{level}");
        for n in 1..=3 {
            assert_eq!(
                w.has_government_mechanic("RIV", &format!("prussian_militarization_mechanic_{n}")),
                Some(n == level)
            );
        }
        w.change_government_power(
            "RIV",
            &mid,
            &pid,
            PowerChange::SetMilli(50_000),
            date,
            None,
            None,
        )
        .unwrap();
        let preview = w
            .power_monthly_breakdown("RIV", &mid, &pid, date, None)
            .unwrap();
        let capacity = w.administration_assessment("RIV").unwrap();
        assert!(capacity.excess_ratio > Money::ZERO, "{capacity:?}");
        assert_eq!(
            preview
                .sources
                .iter()
                .filter(|s| s.source == ModifierSource::OverGoverningCapacity)
                .map(|s| Money::from(s.amount_micro))
                .collect::<Vec<_>>(),
            [-capacity.excess_ratio * Money::from(1_000_000)]
        );
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut w, 1, Some("RIV"));
        let next = w
            .power_balance("RIV", &mid, &pid, sim.clock().date(), None)
            .unwrap();
        eprintln!("level={level} {preview:?} actual={next:?}");
        assert_eq!(
            (next.value_milli, next.remainder_micro),
            (
                preview.projected_value_milli,
                preview.projected_remainder_micro
            )
        );
    }
}

#[test]
#[ignore = "requires EU4 1.37.5 and bundled packs"]
fn real_d4_militarization_and_policies() {
    use crate::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    use augustus_core::{
        Command, Country, GovernmentPublic, Province, ProvinceKind, Simulation, World,
    };
    let root = std::env::var_os("EU4_GAME_DIR").unwrap();
    let mounted = assemble_rules(
        std::path::Path::new(&root),
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let (mut catalog, _) = crate::compile_script_catalog(&mounted.stack);
    assert!(
        catalog.enabled_dlcs.contains("Rights of Man")
            && catalog.enabled_dlcs.contains("Art of War")
            && !catalog.enabled_dlcs.contains("Domination")
    );
    let ideas = policy_idea_rules_from_stack(&mounted.stack);
    let mut rules = std::mem::take(&mut catalog.policy_rules);
    let mut report = std::mem::take(&mut catalog.policy_report);
    super::policies::link(&mut rules, &mut report, Some(&catalog), Some(&ideas));
    assert_eq!(rules.definitions.len(), 203);
    let usable = rules
        .definitions
        .values()
        .filter(|d| d.is_executable())
        .collect::<Vec<_>>();
    assert_eq!(
        usable
            .iter()
            .map(|d| d.id.as_str())
            .collect::<BTreeSet<_>>(),
        EXPECTED_REAL_EU4_POLICIES.into_iter().collect()
    );
    assert!(usable.iter().all(|d| d.support.gaps.is_empty()));
    catalog.policy_rules = rules;
    catalog.policy_report = report;
    let base = opening(&[], "1444.11.30");
    let date = base.start_date();
    let gov = catalog.government_rules.government("monarchy").unwrap();
    let mut slots = vec![None; gov.tiers.len()];
    slots[gov.reform_tiers["prussian_monarchy_base"]] = Some("prussian_monarchy_base".to_owned());
    let mut c = Country::new("PRU");
    c.government = Some(GovernmentPublic {
        kind: "monarchy".into(),
        base_rank: 1,
        slots,
        legacy: None,
    });
    c.capital = Some(1);
    c.monarch_power.mil = 500;
    let history = augustus_core::default_government_history(
        &catalog.government_rules,
        c.government.as_ref().unwrap(),
    );
    let mut p = Province::new(ProvinceKind::Land);
    p.owner = Some("PRU".into());
    p.controller = p.owner.clone();
    p.development.tax = Some(1);
    p.development.production = Some(1);
    p.development.manpower = Some(1);
    let mut w = World::new(
        [c],
        [(1, p)].into(),
        [1],
        [],
        base.state().military_rules().clone(),
        [],
    )
    .unwrap()
    .with_script_catalog(catalog)
    .with_government_history([("PRU".into(), history.clone())].into());
    assert!(w.government_invariant_violations().is_empty());
    let mid = "militarization_mechanic";
    let pid = "militarized_society";
    let action = "boost_militarization";
    assert_eq!(w.has_government_mechanic("PRU", mid), Some(true));
    for n in 1..=3 {
        let id = format!("prussian_militarization_mechanic_{n}");
        let gate = &w.government_rules().mechanic(&id).unwrap().available;
        assert_eq!(
            Evaluator::new(&w, date, None).eval_tri(&ScopeContext::country("PRU"), gate),
            augustus_core::script::TriBool::False
        );
        assert_ne!(w.has_government_mechanic("PRU", &id), Some(true));
    }
    // 和平 −100 毫点、正统性 +25 毫点，低传统的负净值在下限截断。
    for (army, first, second_source) in [
        (0, 0, 0),
        (50_000_000, 0, 49_000),
        (99_990_000, 24, 99_000),
        (100_000_000, 25, 99_000),
    ] {
        let mut trial = w.clone();
        trial
            .change_tradition(
                "PRU",
                augustus_core::tradition::Branch::Army,
                army,
                augustus_core::tradition::TraditionSource::Script,
                date,
            )
            .unwrap();
        let before = trial
            .power_monthly_breakdown("PRU", mid, pid, date, None)
            .unwrap();
        assert_eq!(before.monthly_micro, first * 1000);
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut trial, 1, Some("PRU"));
        let next = trial
            .power_monthly_breakdown("PRU", mid, pid, sim.clock().date(), None)
            .unwrap();
        assert_eq!(
            (next.balance.value_milli, next.balance.remainder_micro),
            (first, 0)
        );
        assert_eq!(
            next.sources
                .iter()
                .filter(|s| matches!(s.source, augustus_core::ModifierSource::Tradition { .. }))
                .map(|s| s.amount_micro)
                .sum::<i64>(),
            second_source
        );
        sim.advance_days(&mut trial, 31, Some("PRU"));
        let actual = trial
            .power_balance("PRU", mid, pid, sim.clock().date(), None)
            .unwrap();
        assert_eq!(
            (actual.value_milli, actual.remainder_micro),
            (next.projected_value_milli, next.projected_remainder_micro)
        );
        eprintln!(
            "army={army} first={first} second={:?} actual={actual:?}",
            next.sources
        );
    }
    let quote = |w: &World| {
        w.quote_government_interaction("PRU", mid, action, date, None)
            .unwrap()
    };
    let balance = |w: &World| {
        w.power_balance("PRU", mid, pid, date, None)
            .unwrap()
            .value_milli
    };
    assert!(
        quote(&w).available,
        "{:?} {:?}",
        quote(&w),
        w.script_catalog().interaction_support(mid, action)
    );
    let ai = w.ai_militarization("PRU", date, &[]).unwrap();
    let mut country = w.country("PRU").unwrap().clone();
    country.monarch_power.mil = 49;
    let province = w.province(1).unwrap().clone();
    let mut poor = World::new(
        [country],
        [(1, province)].into(),
        [1],
        [],
        base.state().military_rules().clone(),
        [],
    )
    .unwrap()
    .with_script_catalog(w.script_catalog().clone())
    .with_government_history([("PRU".into(), history)].into());
    assert!(!quote(&poor).available);
    assert!(poor.execute(ai.clone(), date).is_err());
    w.execute(ai, date).unwrap();
    assert_eq!(
        (balance(&w), w.country("PRU").unwrap().monarch_power.mil),
        (10000, 450)
    );
    for _ in 1..10 {
        let q = quote(&w);
        assert!(q.available, "{q:?}");
        w.execute(
            Command::UseGovernmentInteraction {
                country: "PRU".into(),
                mechanic_id: mid.into(),
                interaction_id: action.into(),
                expected: q.expected.unwrap(),
            },
            date,
        )
        .unwrap();
    }
    assert_eq!(balance(&w), 100000);
    let mut enhanced = w.government_rules().clone();
    enhanced
        .reforms
        .get_mut("prussian_monarchy_base")
        .unwrap()
        .custom_attributes
        .push(("GER_buff_prussian_militarization".into(), true));
    let enhanced = w.clone().with_government_rules(enhanced);
    assert_eq!(
        enhanced
            .country_modifier_breakdown("PRU", ModifierKey::InfantryPower)
            .unwrap()
            .permille_total,
        100
    );
    assert!(!quote(&w).available);
    for (key, value) in [
        (ModifierKey::Discipline, 100),
        (ModifierKey::ManpowerRecoverySpeed, 200),
        (ModifierKey::LandMaintenanceModifier, -200),
        (ModifierKey::InfantryPower, 0),
    ] {
        assert_eq!(
            w.country_modifier_breakdown("PRU", key)
                .unwrap()
                .permille_total,
            value,
            "{key:?}"
        );
    }
    assert_eq!(
        w.power_monthly_breakdown("PRU", mid, pid, date, None)
            .unwrap()
            .monthly_micro,
        -575000
    );
    Simulation::new(date).advance_days(&mut w, 1, Some("PRU"));
    assert_eq!(balance(&w), 99425);
}

#[test]
fn mod_decisions_keep_dormant_macro_diagnostics_out_of_replay_and_ai() {
    use augustus_core::{Command, Simulation};
    let opening = opening(
        &[
            (
                "common/scripted_effects/harbor.txt",
                r#"
            unlock_church_aspect = {
                if = { limit = { has_country_flag = flooded }
                    add_piety = 1
                    add_government_reform = absent_reform
                    undocumented_write = yes
                }
                else = { set_country_flag = ferry_permit }
            }
        "#,
            ),
            (
                "decisions/harbor.txt",
                r#"
            country_decisions = {
                river_permit = {
                    effect = { unlock_church_aspect = { church_aspect = ferry } }
                    ai_will_do = { factor = 0 }
                }
                open_harbor = {
                    potential = { NOT = { has_country_flag = harbor_open } }
                    effect = {
                        if = { limit = { always = yes } set_country_flag = harbor_open }
                        else_if = { limit = { undocumented_trigger = yes has_active_policy = absent_policy }
                            add_piety = 1
                            add_government_reform = absent_reform
                            set_government_rank = 3
                            change_tag = ENG
                            undocumented_write = yes
                        }
                    }
                    ai_will_do = { factor = 1 }
                }
            }
        "#,
            ),
        ],
        "1444.11.11",
    );
    let date = opening.start_date();
    let mut w = opening.state().clone();
    for id in ["river_permit", "open_harbor"] {
        let report = w.script_catalog().audit_decision(id).unwrap();
        assert!(
            report
                .effect
                .gaps
                .iter()
                .any(|g| g.key.as_deref() == Some("undocumented_write")),
            "{report:?}"
        );
    }
    let failures = w.replay_opening_decisions(date, [(None, "FRA", "river_permit")]);
    assert!(failures.is_empty(), "{failures:?}");
    assert!(w.script_state().country_flags["FRA"].contains("ferry_permit"));
    let decision = &w.script_catalog().decisions["open_harbor"];
    assert_eq!(
        Evaluator::new(&w, date, None).decision_status("FRA", decision),
        (true, true)
    );
    w.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: "open_harbor".into(),
        },
        date,
    )
    .unwrap();
    Simulation::new(date).advance_days(&mut w, 35, Some("FRA"));
    for tag in ["FRA", "ENG"] {
        assert!(w.script_state().country_flags[tag].contains("harbor_open"));
    }
}

#[test]
fn mod_faith_effects_apply_only_to_current_religion_and_keep_later_writes() {
    use augustus_core::{Command, EventKind, EventSink, FaithResourceKind, Simulation};
    let game = opening(
        &[
            (
                "common/religions/harbors.txt",
                r#"
            coast = {
                beacon = { icon = 1 papacy = { papal_tag = ENG } }
                sail = { icon = 2 uses_piety = yes }
                cliff = { icon = 3 has_patriarchs = yes }
            }
        "#,
            ),
            (
                "common/defines/harbors.lua",
                "NDefines.NReligion.MAX_PAPAL_INFLUENCE = 80",
            ),
            (
                "common/static_modifiers/harbors.txt",
                FAITH_TEST_EMPTY_STATIC,
            ),
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2 technology_group = belt religion = beacon",
            ),
            (
                "history/countries/ENG - Ember.txt",
                "capital = 5 technology_group = belt religion = sail",
            ),
            (
                "common/scripted_effects/harbors.txt",
                r#"
            hold_council = {
                random = { chance = 100 set_country_flag = met }
                add_papal_influence = 7
                add_piety = 0.16
                add_patriarch_authority = 0.25
                set_country_flag = concluded
                add_prestige = 3
            }
        "#,
            ),
            (
                "decisions/harbors.txt",
                r#"
            country_decisions = {
                council = {
                    potential = { NOT = { has_country_flag = concluded } }
                    effect = { hold_council = yes }
                    ai_will_do = { factor = 1 }
                }
                shift = { effect = { change_religion = cliff hold_council = yes } ai_will_do = { factor = 0 } }
                malformed = { effect = { add_patriarch_authority = broken } ai_will_do = { factor = 0 } }
            }
        "#,
            ),
        ],
        "1444.11.11",
    );
    let date = game.start_date();
    let initial = game.state();
    let decision = |tag: &str, id: &str| Command::EnactDecision {
        country: tag.into(),
        decision_id: id.into(),
    };
    let status = |tag: &str, id: &str| {
        Evaluator::new(initial, date, None)
            .decision_status(tag, &initial.script_catalog().decisions[id])
    };
    let rng = |world: &augustus_core::World| serde_json::json!(world.script_state().rng);
    let mut expected = initial.script_state().rng.clone();
    expected.next_u64();
    for tag in ["FRA", "ENG"] {
        let mut w = initial.clone();
        let mut sink = EventSink::for_commit();
        assert_eq!(status(tag, "council"), (true, true));
        w.execute_with_events(decision(tag, "council"), date, Some(&mut sink))
            .unwrap();
        assert_eq!(
            sink.drain()
                .filter(|e| matches!(e.kind, EventKind::DecisionEnacted { .. }))
                .count(),
            1
        );
        assert_eq!(rng(&w), serde_json::json!(expected));
        assert!(w.script_state().country_flags[tag].contains("concluded"));
        assert_eq!(
            w.country(tag).unwrap().prestige_milli,
            initial.country(tag).unwrap().prestige_milli + 3000
        );
        if tag == "FRA" {
            assert_eq!(w.papacy().countries[tag].influence_milli, 7000);
            assert!(!w.faith_resources(tag).unwrap().has_content());
        } else {
            assert!(!w.papacy().countries.contains_key(tag));
            assert_eq!(
                w.faith_resource(tag, FaithResourceKind::Piety)
                    .unwrap()
                    .value_micro,
                160_000
            );
        }
    }
    for (id, code) in [
        ("shift", "faith.unsupported_effect"),
        ("malformed", "faith.invalid_value"),
    ] {
        let mut w = initial.clone();
        let mut sink = EventSink::for_commit();
        assert_eq!(status("FRA", id), (true, false));
        let error = w
            .execute_with_events(decision("FRA", id), date, Some(&mut sink))
            .unwrap_err();
        assert_eq!(error.error_code(), code);
        assert!(sink.drain().next().is_none());
        assert_eq!(
            w.country("FRA").unwrap().religion,
            initial.country("FRA").unwrap().religion
        );
        assert_eq!(
            serde_json::json!(w.script_state()),
            serde_json::json!(initial.script_state())
        );
    }
    let mut ai = initial.clone();
    Simulation::new(date).advance_days(&mut ai, 35, Some("FRA"));
    assert!(ai.script_state().country_flags["ENG"].contains("concluded"));
    assert!(!ai.papacy().countries.contains_key("ENG"));
}

#[test]
fn country_power_links_respect_layer_order_invalid_amounts_and_event_names() {
    use augustus_core::{PowerModifierValueKind as Kind, SupportGapCode};
    let mechanics = (
        "common/government_mechanics/guild.txt",
        "guild = { available = { always = yes } powers = { credit = { max = 100 } } }",
    );
    let low = [
        mechanics,
        (
            "common/static_modifiers/z.txt",
            "war_exhaustion = { monthly_credit = 4 } inflation = { monthly_credit = broken }",
        ),
    ];
    let (bad, _) = layered_declaration_catalog(&[&low]);
    assert_eq!(
        bad.power_support("guild", "credit").first_block,
        Some(SupportGapCode::InvalidModifier)
    );
    let (linked, _) = layered_declaration_catalog(&[
        &low,
        &[(
            "common/static_modifiers/a.txt",
            "inflation = {} war_exhaustion = { monthly_credit = -0.025 credit_gain_modifier = 0.3 global_unrest = 9 }",
        )],
    ]);
    assert!(linked.power_support("guild", "credit").supported);
    assert!(linked.country_power_modifiers.contains("war_exhaustion"));
    assert!(linked.modifiers["inflation"].power_values.is_empty());
    let def = &linked.modifiers["war_exhaustion"];
    assert!(def.values.is_empty());
    assert_eq!(
        def.power_values
            .iter()
            .map(|v| (v.kind, v.amount))
            .collect::<Vec<_>>(),
        [(Kind::Monthly, -25_000), (Kind::Gain, 300_000)]
    );
    let (event, _) = declaration_catalog(
        &[
            mechanics,
            (
                "common/event_modifiers/credit.txt",
                "war_exhaustion = { monthly_credit = 4 } navy_tradition = { blockade_efficiency = 1 }",
            ),
        ],
        &[],
    );
    assert!(!event.country_power_modifiers.contains("war_exhaustion"));
    assert!(!event.tradition_modifiers.contains("navy_tradition"));
    let (both, _) = layered_declaration_catalog(&[
        &[
            mechanics,
            (
                "common/event_modifiers/market.txt",
                "religious_unity = { monthly_credit = 0.03 }",
            ),
        ],
        &[(
            "common/static_modifiers/market.txt",
            "religious_unity = { monthly_credit = 0.07 }",
        )],
    ]);
    assert!(both.ambiguous_modifiers.contains("religious_unity"));
    assert!(!both.country_power_modifiers.contains("religious_unity"));
    assert_eq!(
        both.modifiers["religious_unity"].power_values[0].amount,
        30_000
    );
    assert_eq!(
        both.power_support("guild", "credit").first_block,
        Some(SupportGapCode::UnverifiedSource)
    );
}

#[test]
fn political_rates_follow_layer_replacement_and_reject_unknown_power_conditions() {
    let (access, _) = layered_declaration_catalog(&[&[
        (
            "common/cultures/islands.txt",
            "coastal = { country = { has_samurai = yes } province = { local_has_samurai = yes } east = { primary = AAA } west = { province = { local_has_samurai = no } } }",
        ),
        (
            "common/static_modifiers/port.txt",
            "port = { local_has_geobukseon = yes local_has_geobukseon = no local_has_voc_indiamen = yes }",
        ),
    ]]);
    assert!(access.culture_permits["east"].contains(&ModifierKey::LocalHasSamurai));
    assert!(!access.culture_permits["west"].contains(&ModifierKey::LocalHasSamurai));
    assert!(access.culture_permits["west"].contains(&ModifierKey::HasSamurai));
    assert_eq!(
        access.port_permits,
        [ModifierKey::LocalHasVocIndiamen].into()
    );
    let base = [
        (
            "common/government_mechanics/court.txt",
            "russian_modernization_mechanic = { available = { always = yes } powers = { russian_modernization = { max = 100 } } }",
        ),
        (
            "common/factions/court.txt",
            "guild = { always = yes modifier = { global_tax_modifier = 0.12 } }",
        ),
        (
            "common/static_modifiers/base.txt",
            "army_tradition = { guild_influence = 0.7 allowed_samurai_fraction = 0.7 }",
        ),
        (
            "common/advisortypes/court.txt",
            "scribe = { skill_scaled_modifier = { trigger = { owner = { has_government_mechanic = russian_modernization_mechanic NOT = { culture_group = PREV } } } modifier = { monthly_russian_modernization = 0.025 } } }",
        ),
        (
            "common/estate_privileges/court.txt",
            "scribe_rights = { benefits = { russian_modernization_gain_modifier = 0.12 } }",
        ),
    ];
    for (body, expected) in [
        ("guild_influence = 1 guild_influence = 0.2", Some(2)),
        ("guild_influence = 0", Some(0)),
        ("guild_influence = bad", None),
        ("", None),
    ] {
        let text = format!("army_tradition = {{ {body} }}");
        let (catalog, _) =
            layered_declaration_catalog(&[&base, &[("common/static_modifiers/zzz.txt", &text)]]);
        let rates = catalog.political_rates.get("army_tradition");
        assert_eq!(
            rates.and_then(|v| v.get("guild_influence")).copied(),
            expected.map(|v| augustus_core::Money::new(v, 1))
        );
        assert!(rates.is_none_or(|v| !v.contains_key("allowed_samurai_fraction")));
        assert_eq!(catalog.modernization_advisors["scribe"], 25_000);
        assert_eq!(
            catalog.modernization_privileges["scribe_rights"][0].amount,
            120_000
        );
        assert!(
            catalog
                .power_support("russian_modernization_mechanic", "russian_modernization")
                .supported
        );
    }
    let (catalog, _) = layered_declaration_catalog(&[
        &base,
        &[(
            "common/advisortypes/court.txt",
            "scribe = { skill_scaled_modifier = { trigger = { always = yes } modifier = { monthly_russian_modernization = 0.02 } } }",
        )],
    ]);
    assert!(catalog.modernization_advisors.is_empty());
    assert!(
        !catalog
            .power_support("russian_modernization_mechanic", "russian_modernization")
            .supported
    );
}

#[test]
fn final_unknown_power_sections_block_independently_of_decay_and_temporary_sources() {
    use augustus_core::SupportGapCode;
    let ledger = [
        (
            "common/government_mechanics/iron.txt",
            "forge = { available = { always = yes } powers = { militarized_society = { max = 40 scaled_modifier = { modifier = { monthly_militarized_society = -0.4 } } } tokens = { max = 10 } } }",
        ),
        (
            "common/static_modifiers/z.txt",
            "slag = { monthly_militarized_society = 0.2 } doom = { tokens_gain_modifier = 0.25 }",
        ),
        (
            "common/event_modifiers/coins.txt",
            "festival = { monthly_tokens = 0.04 }",
        ),
        (
            "common/advisortypes/z.txt",
            "porter = { skill_scaled_modifier = { trigger = { always = yes } modifier = { monthly_tokens = 0.2 } } }",
        ),
    ];
    let (bad, _) = layered_declaration_catalog(&[&ledger]);
    let report = bad.power_support("forge", "militarized_society");
    assert_eq!(report.first_block, Some(SupportGapCode::UnverifiedSource));
    assert!(report.gaps.iter().any(|gap| gap.path.ends_with(".slag")));
    let clear = [("common/static_modifiers/a.txt", "slag = {} doom = {}")];
    let (partial, _) = layered_declaration_catalog(&[&ledger, &clear]);
    assert!(
        partial
            .power_support("forge", "militarized_society")
            .supported
    );
    assert!(!partial.power_support("forge", "tokens").supported);
    let (live, _) = layered_declaration_catalog(&[
        &ledger,
        &clear,
        &[("common/advisortypes/a.txt", "porter = {}")],
    ]);
    assert!(live.power_support("forge", "tokens").supported);
    assert_eq!(live.modifiers["festival"].power_values[0].amount, 40_000);
}

fn check_static_power_sources(
    stack: &ContentStack,
    catalog: &augustus_core::script::ScriptCatalog,
) {
    let rules = &catalog.government_rules;
    let refusal = &catalog.modifiers[augustus_core::FaithResourceRules::DEFENDER_REFUSAL];
    assert_eq!(
        catalog
            .faith_rules
            .defender_of_faith
            .as_ref()
            .unwrap()
            .refusal_penalty_days,
        Some(1800)
    );
    assert_eq!(
        refusal.values[&ModifierKey::DiplomaticReputation],
        augustus_core::ModifierValue::Flat((-1).into())
    );
    assert!(
        refusal
            .power_values
            .iter()
            .any(|v| v.power_id == "asha_vahishta"
                && v.kind == augustus_core::PowerModifierValueKind::Monthly
                && v.amount == -2_000_000)
    );
    let mut groups = [0usize; 4];
    let mut gain = 0;
    super::for_file(
        stack,
        "common/static_modifiers",
        &mut Vec::new(),
        |_, fields, _| {
            for block in fields {
                for entry in block.fields {
                    let Some(key) = rules.resolve_generated_power_key(&entry.key) else {
                        continue;
                    };
                    let (mid, power) = rules
                        .mechanics
                        .iter()
                        .find_map(|(mid, m)| m.power(&key.power_id).map(|p| (mid, p)))
                        .unwrap();
                    let linked = catalog.modifiers.get(&block.key).is_some_and(|def| {
                        def.power_values
                            .iter()
                            .any(|v| v.power_id == key.power_id && v.kind == key.kind)
                    });
                    let monthly = key.kind == augustus_core::PowerModifierValueKind::Monthly;
                    gain += usize::from(!monthly);
                    let group = if !linked {
                        0
                    } else if !catalog.power_support(mid, &key.power_id).supported {
                        1
                    } else if monthly && power.increases_with_global == Some(false) {
                        2
                    } else {
                        3
                    };
                    groups[group] += 1;
                    println!("{} {} {}", block.key, entry.key, group);
                }
            }
        },
    );
    println!("resources {groups:?} gain {gain}");
    for (mid, pid) in [
        ("blood_gathering_mechanic", "blood"),
        ("egyptian_westernization", "egyptian_westernization"),
        ("cultural_unity_mechanic", "cultural_unity"),
        ("persian_influence_mechanic", "persian_influence"),
    ] {
        println!("{pid} {:?}", catalog.power_support(mid, pid));
    }
    println!(
        "letting {:?}",
        catalog.interaction_support("blood_gathering_mechanic", "blood_letting")
    );
    // 拒绝护教已登记限时来源，圣火账户仍有祝福等未核实来源。
    assert_eq!(groups, [0, 21, 8, 55]);
    assert_eq!(groups.iter().sum::<usize>(), 84);
    assert_eq!(gain, 2);
}

#[test]
#[ignore = "requires local EU4 1.37.5 with the full DLC set"]
fn real_power_sources_with_default_and_all_packs() {
    use crate::assets::{
        dlc::{RulesPreset, assemble_rules, rule_packs},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut all = RulesPreset::PureFiles.selection();
    all.dlcs = rule_packs(&root)
        .unwrap()
        .into_iter()
        .map(|pack| pack.id)
        .collect();
    for (selection, n) in [(RulesPreset::Base1375Free.selection(), 7), (all, 67)] {
        let mounted = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
        assert_eq!(mounted.selection.dlcs.len(), n);
        println!("DLC count {n}");
        let (catalog, _) = crate::compile_script_catalog(&mounted.stack);
        check_static_power_sources(&mounted.stack, &catalog);
        assert!(catalog.culture_permits["togoku"].contains(&ModifierKey::HasSamurai));
        assert!(catalog.culture_permits["togoku"].contains(&ModifierKey::LocalHasSamurai));
        assert!(catalog.culture_permits["castillian"].contains(&ModifierKey::LocalHasTercio));
        assert!(
            catalog
                .port_permits
                .contains(&ModifierKey::LocalHasGeobukseon)
        );
        assert!(
            catalog
                .port_permits
                .contains(&ModifierKey::LocalHasVocIndiamen)
        );
        assert!(catalog.faction_effects.contains_key("rr_jacobins"));
        assert!(catalog.faction_effects.contains_key("mr_aristocrats"));
        assert_eq!(
            catalog.political_rates["army_tradition"]["allowed_samurai_fraction"],
            augustus_core::Money::new(1, 1)
        );
    }
}

#[test]
fn faith_estate_preload_and_unity_respect_replacement_and_unsupported_conditions() {
    use augustus_core::{ModifierKey as K, ModifierValue as V, Money};
    let base = "religious_unity = { max_absolutism = 9 } inverse_religious_unity = { devotion = -2 } positive_piety = { piety_dhimmi_loyalty_modifier = -0.08 } devotion = { monthly_piety_accelerator = 0.013 }";
    for (trigger, supported) in [
        ("NOT = { has_country_flag = TIM_piety_support }", true),
        (
            "NOT = { has_country_flag = TIM_piety_support } always = no",
            false,
        ),
    ] {
        let preload = format!(
            "estate_dhimmi = {{ modifier_definition = {{ type = loyalty key = piety_dhimmi_loyalty_modifier trigger = {{ {trigger} }} }} }}"
        );
        let (catalog, _) = declaration_catalog(
            &[
                ("common/estates_preload/river.txt", preload.as_str()),
                ("common/static_modifiers/a.txt", base),
                (
                    "common/static_modifiers/b.txt",
                    "religious_unity = { max_absolutism = 4 } inverse_religious_unity = { }",
                ),
            ],
            &[],
        );
        let rows = &catalog.faith_rules.passive;
        assert_eq!(
            rows["religious_unity"].modifiers,
            [(K::MaxAbsolutism, V::Flat(4.into()))]
        );
        assert!(rows["inverse_religious_unity"].modifiers.is_empty());
        assert_eq!(
            rows["devotion"].modifiers,
            [(K::MonthlyPietyAccelerator, V::Flat(Money::new(13, 3)))]
        );
        assert_eq!(
            rows["positive_piety"]
                .modifiers
                .contains(&(K::PietyDhimmiLoyaltyModifier, V::Permille(-80))),
            supported
        );
    }
}

#[test]
fn subject_interactions_compile_strict_multipliers_and_replace_layers() {
    use augustus_core::script::EffectStmt as E;
    let path = "common/government_mechanics/collections.txt";
    let script = |factor: &str| {
        format!(
            "collections = {{ available = {{ always = yes }} interactions = {{ levy = {{ trigger = {{ }} cooldown_years = 0 effect = {{ add_subjects_development_ducats = {{ {factor} }} add_subjects_development_manpower = {{ multiplier = 0.075 }} }} }} }} }}"
        )
    };
    let low = script("multiplier = 1");
    for (factor, expected) in [
        ("multiplier = 2.5", Some(2500)),
        ("multiplier = 0", Some(0)),
        ("", None),
        ("multiplier = bad", None),
        ("multiplier = -1", None),
        ("multiplier = 4 other = 5", None),
        ("multiplier > 2", None),
        ("multiplier = 1 multiplier = 2", None),
    ] {
        let high = script(factor);
        let (catalog, _) = layered_declaration_catalog(&[&[(path, &low)], &[(path, &high)]]);
        let body = &catalog
            .government_rules
            .mechanic("collections")
            .unwrap()
            .interaction("levy")
            .unwrap()
            .effect;
        assert_eq!(body[1], E::AddSubjectsDevelopmentManpower(75));
        assert_eq!(
            catalog.interaction_support("collections", "levy").supported,
            expected.is_some(),
            "{factor} {body:?}"
        );
        assert_eq!(
            body[0],
            expected.map_or_else(
                || E::UnsupportedNamed("add_subjects_development_ducats".into()),
                E::AddSubjectsDevelopmentDucats
            )
        );
    }
    let (catalog, _) = layered_declaration_catalog(&[&[(path, &low)], &[(path, "")]]);
    assert!(catalog.government_rules.mechanic("collections").is_none());
}

#[test]
fn subject_interactions_use_selected_mod_rules_for_real_payments() {
    use augustus_core::{Command, DiplomacyState, Money, SubjectKind};
    let files = [
        (
            "common/governments/council.txt",
            "monarchy = { basic_reform = council }",
        ),
        (
            "common/government_reforms/council.txt",
            "council = { basic_reform = yes monarchy = yes government_abilities = { collection } }",
        ),
        (
            "history/countries/FRA - Fen.txt",
            "government = monarchy capital = 2 technology_group = belt",
        ),
        (
            "common/government_mechanics/collection.txt",
            r#"
            collection = {
                available = { always = yes }
                interactions = {
                    levy = {
                        cooldown_years = 1
                        trigger = { }
                        effect = {
                            add_country_modifier = { name = market duration = 10 }
                            add_subjects_development_ducats = { multiplier = 2.5 }
                            random = { chance = 100 add_subjects_development_manpower = { multiplier = 0.075 } }
                        }
                    }
                }
            }"#,
        ),
        (
            "common/static_modifiers/00_market.txt",
            "market = { global_tax_modifier = 0.10 }",
        ),
    ];
    for (override_text, rate) in [
        ("market = { global_tax_modifier = 0.25 }", Some(250)),
        ("market = { }", None),
        ("market = { global_tax_modifier = invalid }", None),
    ] {
        let mut input = files.to_vec();
        input.push(("common/static_modifiers/99_market.txt", override_text));
        let opening = opening(&input, "1444.11.11");
        let date = opening.start_date();
        let mut ties = DiplomacyState::default();
        ties.add_subject("FRA", "ENG", SubjectKind::March);
        let mut world = opening.state().clone().with_diplomacy(ties);
        let dev: u64 = world
            .owned_land_provinces("ENG")
            .map(|id| world.province(id).unwrap().development.total().unwrap())
            .sum();
        assert!(dev > 0);
        let q = world
            .quote_government_interaction("FRA", "collection", "levy", date, None)
            .unwrap();
        assert_eq!(q.available, rate.is_some(), "{q:?}");
        let Some(rate) = rate else {
            assert!(q.expected.is_none());
            continue;
        };
        let cash = world.country("FRA").unwrap().finances.treasury();
        let men = world.country_manpower("FRA").unwrap().available;
        let tax = world.province_annual_tax(2).unwrap();
        world
            .execute(
                Command::UseGovernmentInteraction {
                    country: "FRA".into(),
                    mechanic_id: "collection".into(),
                    interaction_id: "levy".into(),
                    expected: q.expected.unwrap(),
                },
                date,
            )
            .unwrap();
        assert_eq!(
            world.country("FRA").unwrap().finances.treasury() - cash,
            Money::from(dev) * Money::new(25, 1)
        );
        assert_eq!(
            world.country_manpower("FRA").unwrap().available,
            men + dev * 75
        );
        assert_eq!(
            world.province_annual_tax(2).unwrap() - tax,
            Money::from(8) * Money::new(rate, 3)
        );
    }
}

#[test]
fn economic_policy_overlay_replaces_values_and_blocks_partial_effects() {
    use augustus_core::{Command, GameDate};
    let date = GameDate::new(1444, 11, 11).unwrap();
    for (effect, added) in [
        ("diplomats = 1", Some(1)),
        ("diplomats = 2", Some(2)),
        ("", Some(0)),
        ("diplomats = 2 unknown_charter = 1", None),
        ("diplomats = 0.5", None),
    ] {
        let body = format!(
            "charter = {{ monarch_power = MIL potential = {{ always = yes }} allow = {{ always = yes }} {effect} effect = {{}} removed_effect = {{}} ai_will_do = {{ factor = 1 }} }}"
        );
        let mut w = opening(
            &[
                (POLICY_DEFINES_PATCH_PATH, POLICY_DEFINES_PATCH),
                ("common/policies/charter.txt", &body),
            ],
            "1444.11.11",
        )
        .into_world();
        let before = w.diplomat_capacity("FRA");
        let quote = w.quote_policy("FRA", "charter", true, date, None);
        assert_eq!(
            quote.available,
            added.is_some(),
            "{effect}: {:?}",
            quote.block
        );
        if let Some(n) = added {
            w.execute(
                Command::SetPolicy {
                    country: "FRA".into(),
                    policy_id: "charter".into(),
                    active: true,
                    expected: quote.expected.unwrap(),
                },
                date,
            )
            .unwrap();
            assert_eq!(w.diplomat_capacity("FRA"), before + n);
        }
    }
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_economic_policy_effects() {
    use augustus_core::{ModifierKey, ModifierValue};
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let stack = ContentStack::single_base(&root);
    let (mut catalog, _) = crate::compile_script_catalog(&stack);
    let ideas = policy_idea_rules_from_stack(&stack);
    let mut rules = std::mem::take(&mut catalog.policy_rules);
    let mut report = std::mem::take(&mut catalog.policy_report);
    super::policies::link(&mut rules, &mut report, Some(&catalog), Some(&ideas));
    for (id, key, value) in [
        ("commercial_tribes_policy", ModifierKey::TradeRange, 150),
        ("the_banking_system", ModifierKey::InterestRate, -2),
        (
            "plutocratic_rule_act",
            ModifierKey::ProvinceTradePowerModifier,
            250,
        ),
    ] {
        assert!(
            rules.definitions[id]
                .modifiers
                .iter()
                .any(|m| m.target == Some(key)
                    && m.value == Some(ModifierValue::Permille(value))
                    && m.is_consumed())
        );
    }
    for (id, key, value) in [
        (
            "the_smooth_integration_act",
            ModifierKey::YearsToIntegratePersonalUnion,
            -10,
        ),
        (
            "vassal_taxation_policy",
            ModifierKey::ReducedLibertyDesireOnSameContinent,
            10,
        ),
    ] {
        assert!(
            rules.definitions[id]
                .modifiers
                .iter()
                .any(|m| m.target == Some(key)
                    && m.value == Some(ModifierValue::Flat(value.into()))
                    && m.is_consumed())
        );
    }
    assert!(!rules.definitions["diplomatic_consolidation_act"].is_executable());

    // 贷款合同由下方真实理念组逐项启停场景验证。
    assert!(rules.definitions["the_banking_system"].is_executable());
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime, optional POLICY_CSV"]
fn real_eu4_export_policy_rows() {
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let stack = ContentStack::single_base(&root);
    let (mut catalog, _) = crate::compile_script_catalog(&stack);
    let mut rules = std::mem::take(&mut catalog.policy_rules);
    let mut report = std::mem::take(&mut catalog.policy_report);
    let ideas = policy_idea_rules_from_stack(&stack);
    super::policies::link(&mut rules, &mut report, Some(&catalog), Some(&ideas));
    let output = match std::env::var_os("POLICY_CSV") {
        Some(path) => fs::File::create_new(path).unwrap(),
        None => tempfile::tempfile().unwrap(),
    };
    let mut csv = csv::Writer::from_writer(output);
    csv.write_record([
        "policy",
        "file",
        "line",
        "key",
        "occurrence",
        "unit",
        "raw",
        "target",
        "state",
        "power",
        "class",
        "executable",
        "gaps",
    ])
    .unwrap();
    let mut total = 0;
    for (id, def) in &rules.definitions {
        let path = &report.effective_sources[id].path;
        let bytes = fs::read(root.join(path)).unwrap();
        let source = String::from_utf8_lossy(&bytes);
        // Only locate lines in vanilla files. The compiler determines membership and order.
        let mut depth = 0;
        let mut assignments = source.lines().enumerate().filter_map(|(i, line)| {
            let line = line.split('#').next()?;
            let previous = depth;
            depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
            let (key, value) = line.split_once('=')?;
            Some((previous, i + 1, key.trim(), value.trim()))
        });
        assignments
            .find(|(d, _, k, _)| *d == 0 && *k == id)
            .unwrap();
        let mut assignments = assignments
            .take_while(|(d, ..)| *d > 0)
            .filter(|(d, ..)| *d == 1);
        let mut counts = std::collections::BTreeMap::new();
        for m in &def.modifiers {
            let (_, line, _, raw) = assignments.find(|(_, _, k, _)| *k == m.key).unwrap();
            assert!(
                matches!(raw, "yes" | "no") || raw.parse::<f64>().is_ok(),
                "{id} {line}"
            );
            let n = counts.entry(&m.key).or_insert(0);
            *n += 1;
            let unit = match m.value {
                Some(augustus_core::ModifierValue::Flat(_)) => "Flat",
                Some(augustus_core::ModifierValue::Permille(_)) => "Permille",
                None => "Unknown",
            };
            csv.serialize((
                id,
                path,
                line,
                &m.key,
                *n,
                unit,
                raw,
                m.target,
                format!("{:?}", m.state),
                def.power,
                format!("{:?}", def.class),
                def.is_executable(),
                def.support
                    .gaps
                    .iter()
                    .map(|g| {
                        format!(
                            "{}={}",
                            g.code.as_str(),
                            g.key.as_deref().unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("|"),
            ))
            .unwrap();
            total += 1;
        }
    }
    csv.flush().unwrap();
    assert_eq!(total, 387);
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_eu4_policy_commands_buy_both_groups_and_enable_every_supported_definition() {
    use augustus_core::{
        Command, Country, MonarchPowerPool, PolicyBlock, PolicyReferenceKind, Province,
        ProvinceKind, World,
    };
    let stack = ContentStack::single_base(std::path::PathBuf::from(
        std::env::var_os("EU4_GAME_DIR").unwrap(),
    ));
    let (ideas, tech) = crate::world::policy_test_rules(&stack);
    let (mut catalog, _) = crate::compile_script_catalog(&stack);
    let mut rules = std::mem::take(&mut catalog.policy_rules);
    let mut report = std::mem::take(&mut catalog.policy_report);
    super::policies::link(&mut rules, &mut report, Some(&catalog), Some(&ideas));
    let level = tech.levels[0]
        .iter()
        .position(|l| l.idea_slots >= 2)
        .unwrap();
    assert_eq!(level, 7);
    let mut a = Country::new("AAA");
    a.capital = Some(1);
    a.adm_tech = Some(level as u32);
    a.primary_culture = Some("home".into());
    a.religion = Some("faith".into());
    a.monarch_power = MonarchPowerPool {
        adm: 10000,
        dip: 10000,
        mil: 10000,
        cap: 10000,
    };
    let mut p = Province::new(ProvinceKind::Land);
    p.owner = Some("AAA".into());
    p.controller = p.owner.clone();
    p.cores.insert("AAA".into());
    p.culture = Some("other".into());
    p.religion = Some("faith".into());
    p.development.tax = Some(10);
    p.development.production = Some(5);
    p.development.manpower = Some(5);
    let base = opening(&[], "1444.11.30");
    let date = base.start_date();
    let country_world = |kind: &str, reform: Option<&str>| {
        let mut a = a.clone();
        let government = catalog.government_rules.government(kind).unwrap();
        let mut slots = vec![None; government.tiers.len()];
        if let Some(id) = reform {
            slots[government.reform_tiers[id]] = Some(id.to_owned());
        }
        a.government = Some(augustus_core::GovernmentPublic {
            kind: kind.to_owned(),
            base_rank: 1,
            slots,
            legacy: None,
        });
        military_policies::battle_world(base.state().military_rules().clone(), Some((a, p.clone())))
            .with_culture_groups(
                [
                    ("home".into(), "group".into()),
                    ("other".into(), "group".into()),
                ]
                .into(),
            )
            .with_culture_rules(augustus_core::CultureRules {
                base_max_accepted_cultures: 0,
                min_dev_to_promote: 20,
                promote_cost_dip: 100,
                ..Default::default()
            })
            .with_idea_rules(ideas.clone())
            .with_technology_rules(tech.clone())
            .with_script_catalog(augustus_core::script::ScriptCatalog {
                policy_rules: rules.clone(),
                policy_report: report.clone(),
                government_rules: catalog.government_rules.clone(),
                ..Default::default()
            })
    };
    let candidates = [
        country_world("monarchy", None),
        country_world("republic", None),
        country_world("theocracy", None),
        country_world("native", None),
        country_world("tribal", Some("steppe_horde")),
    ];
    for (index, group) in [
        "aristocracy_ideas",
        "plutocracy_ideas",
        "theocracy_gov_ideas",
        "indigenous_ideas",
        "horde_gov_ideas",
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            candidates[index].quote_idea_group("AAA", group).is_ok(),
            "{group}"
        );
        let mut other = candidates[(index + 1) % candidates.len()].clone();
        assert!(
            other
                .execute(
                    Command::SelectIdeaGroup {
                        country: "AAA".into(),
                        group: group.into()
                    },
                    date
                )
                .is_err(),
            "{group}"
        );
        assert!(other.country("AAA").unwrap().idea_groups().is_empty());
    }
    let mut enabled = BTreeSet::new();
    for (id, def) in &rules.definitions {
        let groups = report
            .references
            .iter()
            .filter(|r| r.source == *id && r.kind == PolicyReferenceKind::IdeaGate)
            .map(|r| &r.target)
            .collect::<BTreeSet<_>>();
        assert_eq!(groups.len(), 2, "{id}");
        let mut w = candidates
            .iter()
            .find(|world| {
                groups
                    .iter()
                    .all(|group| world.quote_idea_group("AAA", group).is_ok())
            })
            .unwrap_or(&candidates[0])
            .clone();
        assert!(!w.quote_policy("AAA", id, true, date, None).available);
        if !def.is_executable() {
            assert_eq!(
                w.quote_policy("AAA", id, true, date, None).block,
                Some(PolicyBlock::Unsupported),
                "{id}"
            );
            continue;
        }
        for group in groups {
            w.execute(
                Command::SelectIdeaGroup {
                    country: "AAA".into(),
                    group: group.clone(),
                },
                date,
            )
            .unwrap();
            assert_eq!(ideas.groups[group].ideas.len(), 7);
            for idea in &ideas.groups[group].ideas {
                assert!(
                    !w.quote_policy("AAA", id, true, date, None).available,
                    "{id}"
                );
                let q = w.quote_idea("AAA", group, &idea.id).unwrap();
                w.execute(
                    Command::BuyIdea {
                        country: "AAA".into(),
                        group: group.clone(),
                        idea: idea.id.clone(),
                        quoted_cost: q.cost,
                    },
                    date,
                )
                .unwrap();
            }
        }
        let q = w.quote_policy("AAA", id, true, date, None);
        assert!(q.available, "{id} {:?}", q.block);
        if id == "the_banking_system" {
            w.take_loan("AAA", date).unwrap();
        }
        let mut control = w.clone();
        w.execute(
            Command::SetPolicy {
                country: "AAA".into(),
                policy_id: id.clone(),
                active: true,
                expected: q.expected.unwrap(),
            },
            date,
        )
        .unwrap();
        assert!(
            w.country("AAA")
                .unwrap()
                .policies()
                .active()
                .contains_key(id)
        );
        assert!(!w.quote_policy("AAA", id, false, date, None).available);
        if id == "the_banking_system" {
            w.take_loan("AAA", date).unwrap();
            let loans = w.country("AAA").unwrap().finances.loans();
            assert_eq!(loans[0].annual_interest_permille, 40);
            assert_eq!(loans[1].annual_interest_permille, 38);
        }
        if id == "public_welfare_act" {
            let paid = |w: &mut World| {
                let a = w.country("AAA").unwrap().monarch_power.adm;
                w.boost_stability("AAA").unwrap();
                a - w.country("AAA").unwrap().monarch_power.adm
            };
            let (before, after) = (paid(&mut control), paid(&mut w));
            assert_eq!(before - after, 25);
            eprintln!("{id} ADM {before} -> {after}");
        }
        if id == "cultural_unity" {
            let paid = |w: &mut World| {
                let before = w.country("AAA").unwrap().monarch_power.dip;
                w.execute(
                    Command::StartCultureConversion {
                        country: "AAA".into(),
                        province: 1,
                    },
                    date,
                )
                .unwrap();
                before - w.country("AAA").unwrap().monarch_power.dip
            };
            let (before, after) = (paid(&mut control), paid(&mut w));
            assert_eq!(before - after, 30);
            eprintln!("{id} DIP {before} -> {after}");
        }
        if id == "humanitarian_administration_act" {
            let promote = Command::PromoteCulture {
                country: "AAA".into(),
                culture: "other".into(),
            };
            // Isolate the two policy slots from accepted cultures granted by the idea group.
            let slots = control.max_accepted_cultures("AAA");
            assert_eq!(w.max_accepted_cultures("AAA"), slots + 2);
            w.execute(promote, date).unwrap();
            assert!(
                w.country("AAA")
                    .unwrap()
                    .accepted_cultures
                    .contains("other")
            );
        }
        let unlocked = date.checked_add_months(120).unwrap();
        let new_policy_effect = |world: &World| {
            let read = |key| world.country_modifier_breakdown("AAA", key).unwrap();
            match id.as_str() {
                "native_assimilation_act" => Some((
                    read(ModifierKey::NativeAssimilation).permille_total,
                    read(ModifierKey::GlobalColonialGrowth).flat_total,
                )),
                "mercenary_registration_act" => Some((
                    read(ModifierKey::MercMaintenanceModifier).permille_total,
                    read(ModifierKey::MayBuildSupplyDepot).flat_total,
                )),
                _ => None,
            }
        };
        if let Some((base_rate, base_flat)) = new_policy_effect(&control) {
            let (delta, flat) = if id == "native_assimilation_act" {
                (500, 10)
            } else {
                (-200, 1)
            };
            assert_eq!(
                new_policy_effect(&w),
                Some((
                    base_rate + delta,
                    base_flat + augustus_core::Money::from(flat)
                ))
            );
        }
        let active_defense = (id == "the_best_defense_policy").then(|| w.clone());
        let revoke = w.quote_policy("AAA", id, false, unlocked, None);
        assert!(revoke.available, "{id} {:?}", revoke.block);
        w.execute(
            Command::SetPolicy {
                country: "AAA".into(),
                policy_id: id.clone(),
                active: false,
                expected: revoke.expected.unwrap(),
            },
            unlocked,
        )
        .unwrap();
        assert!(w.country("AAA").unwrap().policies().active().is_empty());
        assert_eq!(new_policy_effect(&w), new_policy_effect(&control));
        if let Some(active) = active_defense {
            let losses = |world| military_policies::defense_losses(world, unlocked);
            let before = losses(control);
            let enabled = losses(active);
            let revoked = losses(w);
            eprintln!("{id} losses {before:?} -> {enabled:?} -> {revoked:?}");
            assert_eq!(before, revoked);
            assert!(enabled[0] < before[0] && enabled[3] < before[3]);
        }
        enabled.insert(id.as_str());
    }
    assert_eq!(enabled, BTreeSet::from(EXPECTED_REAL_EU4_POLICIES));
}

#[test]
fn policy_mod_replacement_changes_then_removes_stability_discount() {
    use augustus_core::{Command, Country, Province, ProvinceKind, World};
    let base = opening(&[], "1444.11.11");
    let date = base.start_date();
    for (body, expected) in [
        ("stability_cost_modifier = -0.25", Some(75)),
        ("stability_cost_modifier = -0.1", Some(90)),
        ("", Some(100)),
        (
            "stability_cost_modifier = -0.25 unsupported_experiment = 1",
            None,
        ),
    ] {
        let text = format!(
            "civic = {{ monarch_power = ADM potential = {{ always = yes }} allow = {{ always = yes }} {body} effect = {{}} removed_effect = {{}} ai_will_do = {{ factor = 1 }} }}"
        );
        let (catalog, _) = policy_linked_catalog(
            &[
                (POLICY_DEFINES_PATCH_PATH, POLICY_DEFINES_PATCH),
                ("common/policies/civic.txt", &text),
            ],
            &[],
        );
        let mut a = Country::new("AAA");
        a.capital = Some(1);
        a.monarch_power.adm = 500;
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some("AAA".into());
        p.controller = p.owner.clone();
        p.cores.insert("AAA".into());
        p.development.tax = Some(1);
        p.development.production = Some(1);
        p.development.manpower = Some(1);
        let mut w = World::new(
            [a],
            [(1, p)].into(),
            [1],
            [],
            base.state().military_rules().clone(),
            [],
        )
        .unwrap()
        .with_script_catalog(catalog);
        let q = w.quote_policy("AAA", "civic", true, date, None);
        assert_eq!(q.available, expected.is_some(), "{body} {:?}", q.block);
        if q.available {
            w.execute(
                Command::SetPolicy {
                    country: "AAA".into(),
                    policy_id: "civic".into(),
                    active: true,
                    expected: q.expected.unwrap(),
                },
                date,
            )
            .unwrap();
        }
        w.boost_stability("AAA").unwrap();
        assert_eq!(
            500 - w.country("AAA").unwrap().monarch_power.adm,
            expected.unwrap_or(100),
            "{body}"
        );
    }
}

#[test]
fn policy_idea_selection_only_accepts_one_positive_attribute() {
    let files = [(
        "common/ideas/zz_conditional.txt",
        r#"
guild = { category = MIL trigger = { has_government_attribute = artisan } craft = {} }
empty = { category = MIL trigger = {} craft = {} }
mixed = { category = MIL trigger = { has_government_attribute = artisan always = yes } craft = {} }
repeat = { category = MIL trigger = { has_government_attribute = artisan } trigger = {} craft = {} }
inverse = { category = MIL trigger = { NOT = { has_government_attribute = artisan } } craft = {} }
unknown = { category = MIL trigger = { unknown = artisan } craft = {} }
"#,
    )];
    let base = opening(&files, "1444.11.11");
    let w = base.state();
    let groups = &w.idea_rules().groups;
    assert_eq!(
        groups["guild"].required_government_attribute.as_deref(),
        Some("artisan")
    );
    assert!(w.quote_idea_group("FRA", "guild").is_err());
    for id in ["empty", "mixed", "repeat", "inverse", "unknown"] {
        assert!(!groups.contains_key(id), "{id}");
    }
}
