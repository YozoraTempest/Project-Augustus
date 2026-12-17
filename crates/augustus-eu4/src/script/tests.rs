// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    ScriptDiagnostic,
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use augustus_core::{
    AbsolutismAction, ModifierKey, ModifierValue,
    script::{EffectStmt, Evaluator, ScopeContext},
};
use std::fs;

fn opening(files: &[(&str, &str)], date: &str) -> OpeningWorld {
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
        DiplomacyState, LedgerPolicy, QueryRequest, QueryResponse, Simulation, SubjectKind, World,
        sync::SeatSyncTarget,
    };
    let scenario = opening(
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
                "heavens = { sky = { icon = 1 } nahuatl = { icon = 2 } }",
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
        revolt = { potential = {
            is_subject_of_type = crown_colony
            is_subject_of_type = private_enterprise
            is_subject_of_type = self_governing_colony
        } }
        mist = { potential = { OR = { is_force_converted = yes is_tutorial_active = yes } } }
        fog = { potential = { NOT = { has_estate_privilege = imaginary } } }
        "#,
            ),
        ],
        "1444.11.11",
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
    let mut colonies = DiplomacyState::default();
    colonies.add_subject("ENG", "FRA", SubjectKind::Colony);
    assert_eq!(
        candidates(&world.clone().with_diplomacy(colonies), "FRA"),
        ["revolt"]
    );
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

const DECLARATION_RANKS: &str = r#"
2 = { diplomats = 2 governing_capacity = 123 }
3 = { diplomats = 2 governing_capacity = 456 max_absolutism = 5 free_leader_pool = 1 }
"#;

const DECLARATION_FILES: [(&str, &str); 6] = [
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
        [(ModifierKey::Diplomats, ModifierValue::Flat(Money::from(2))),]
    );
    assert_eq!(
        rules.rank(3).unwrap().unsupported_modifiers,
        ["governing_capacity"]
    );
    assert_eq!(
        rules.rank_modifiers(3),
        [
            (ModifierKey::Diplomats, ModifierValue::Flat(Money::from(2))),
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
open_mechanic = { available = { always = yes } }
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
            E::UnsupportedGovernment("add_government_power".into()),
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
                    if key == "change_government_reform_progress"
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
