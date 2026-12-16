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
