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
        (10, 4, 0)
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
    assert_eq!(modifiers_with_power_values, 27);
    assert_eq!(modifier_power_values, 40);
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
    // 现有 add_opinion 解析要求 value，原版宏用 modifier 键，两处分支各报一次无效值。
    assert_eq!(mechanics_invalid, 2);
    assert!(
        mechanics_diagnostics
            .iter()
            .all(|diagnostic| match diagnostic {
                ScriptDiagnostic::InvalidValue { path, key, .. } => {
                    key == "add_opinion" && path.ends_with("20_persian_influence.txt")
                }
                _ => true,
            })
    );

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
    assert!(!ottoman.supported);
    assert_eq!(ottoman.first_block, Some(SupportGapCode::UnverifiedSource));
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
    assert_eq!(councils.first_block, Some(SupportGapCode::UnverifiedSource));
    assert!(
        councils
            .gaps
            .iter()
            .any(|gap| gap.code == SupportGapCode::MissingCooldownSemantics)
    );
    let cossacks_raid =
        catalog.interaction_support("cossacks_mechanic", "cossacks_ability_raiding_parties");
    assert!(!cossacks_raid.supported);
    assert_eq!(
        cossacks_raid.first_block,
        Some(SupportGapCode::EmptyModifier)
    );
    assert!(
        cossacks_raid.gaps.iter().any(
            |gap| gap.code == SupportGapCode::UnsupportedTrigger && !gap.category.is_blocking()
        )
    );
    let arabic = catalog.mechanic_support("arabic_trade_influence");
    assert!(!arabic.supported);
    assert!(arabic.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnsupportedKey
            && gap.detail.as_deref() == Some("placed_merchant_power")
    }));
    assert!(
        arabic
            .gaps
            .iter()
            .any(|gap| gap.code == SupportGapCode::UnverifiedSource)
    );
    let modernization =
        catalog.power_support("russian_modernization_mechanic", "russian_modernization");
    assert!(!modernization.supported);
    assert_eq!(
        modernization.first_block,
        Some(SupportGapCode::UnverifiedSource)
    );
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
    assert!(!arabic_power.supported);
    assert!(
        arabic_power
            .gaps
            .iter()
            .any(|gap| gap.code == SupportGapCode::UnsupportedKey)
    );
    assert!(
        arabic_power
            .gaps
            .iter()
            .any(|gap| gap.code == SupportGapCode::UnverifiedSource)
    );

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
fn static_modifier_links_flag_ambiguity_and_missing_payloads() {
    use augustus_core::SupportGapCode;

    let (catalog, diagnostics) = declaration_catalog(
        &[
            (
                "common/static_modifiers/01_link.txt",
                "shared_name = { max_absolutism = 1 }\noverride_name = { max_absolutism = 1 }\nempty_modifier = { yearly_corruption = 0.5 }\nbroken_modifier = { max_absolutism = nope }\n",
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
        ["yearly_corruption".to_string()]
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
            .unsupported_keys
            .contains(&"stability_cost_to_declare_war".to_owned())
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
        assert!(report.gaps.iter().any(|gap| {
            gap.code == SupportGapCode::NumericCoverageGap
                && gap.detail.as_deref() == Some("no_perfectionism_focus:yearly_corruption")
        }));
    }
    let no_focus = &catalog.modifiers["no_perfectionism_focus"];
    assert!(no_focus.values.is_empty());
    assert_eq!(no_focus.unsupported_keys, ["yearly_corruption".to_owned()]);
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
                "broken_modifier = { max_absolutism = nope }\nempty_modifier = { yearly_corruption = 0.5 }\ngood_modifier = { max_absolutism = 1 }\n",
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
    assert_eq!(initial.block, Some(MechanicBlock::TriggerFailed));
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
