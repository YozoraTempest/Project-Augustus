// SPDX-License-Identifier: GPL-3.0-only
use super::*;

#[test]
fn dedicated_readers_keep_layer_path_and_key_precedence_separate() {
    let (low, _lo) = layer(
        "low",
        &[(
            "common/static_modifiers/z.txt",
            "
        occupied = { local_monthly_devastation = 0.3 }
        inflation = { advisor_cost = 0.1 center_of_trade_upgrade_cost = 0.2 }
        development = { land_forcelimit = 0.2 }
    ",
        )],
    );
    let (high, _hi) = layer(
        "high",
        &[(
            "common/static_modifiers/a.txt",
            "
        occupied = { local_monthly_devastation = 0 local_monthly_devastation = 0.3 }
        under_siege = { local_monthly_devastation = bad }
        inflation = { advisor_cost = 0.2 great_project_upgrade_cost = 0.1 }
        impostor = { great_project_upgrade_cost = 0.1 }
    ",
        )],
    );
    let content = stack(&[low, high]);
    let game = opening(&content).unwrap();
    let blocks = scan::scan(&content).unwrap();
    let rows = audit::report(&blocks, Some(game.state()));
    let path = |layer: &str, id: &str, n: usize| {
        let row = rows
            .iter()
            .find(|b| b["layer_id"] == layer && b["name"] == id)
            .unwrap();
        row["fields"][n]["trace"].clone()
    };
    assert_eq!(path("high", "occupied", 0)["assembly"], "一致");
    assert_eq!(path("high", "occupied", 1)["selection"], "被覆盖");
    assert_eq!(path("low", "occupied", 0)["selection"], "被覆盖");
    assert_eq!(path("high", "under_siege", 0)["assembly"], "值非法");
    assert_eq!(path("low", "inflation", 0)["selection"], "被覆盖");
    assert_eq!(path("high", "inflation", 0)["assembly"], "一致");
    assert_eq!(path("low", "inflation", 1)["selection"], "被覆盖");
    assert_eq!(path("high", "inflation", 1)["assembly"], "一致");
    assert_eq!(path("high", "impostor", 0)["assembly"], "未知");
    assert_eq!(path("low", "development", 0)["assembly"], "一致");
    let mut rules = game.state().economy_rules().clone();
    rules.advisor_cost_per_inflation += 1;
    let changed = game.state().clone().with_economy_rules(rules);
    let rows = audit::report(&blocks, Some(&changed));
    let row = rows
        .iter()
        .find(|b| b["layer_id"] == "high" && b["name"] == "inflation")
        .unwrap();
    assert_eq!(row["fields"][0]["trace"]["assembly"], "待核");
}

#[test]
fn timed_sources_expire_per_scope_and_do_not_borrow_event_definitions() {
    use augustus_core::{Simulation, script::TimedModifier};
    let (extra, _dir) = layer(
        "policy",
        &[
            (
                "common/static_modifiers/mod.txt",
                "
            army_tradition = { local_tax_modifier = 0.1 }
            unrelated = { local_tax_modifier = 0.1 }
        ",
            ),
            (
                "common/event_modifiers/mod.txt",
                "unrelated = { local_tax_modifier = 0.1 }",
            ),
        ],
    );
    let content = stack(&[extra]);
    let game = opening(&content).unwrap();
    let blocks = scan::scan(&content).unwrap();
    let date = game.start_date();
    let mut w = game
        .state()
        .clone()
        .with_initial_country_modifiers(
            [(
                "FRA".into(),
                vec![
                    ("army_tradition".into(), date.checked_add_days(2)),
                    ("unrelated".into(), None),
                ],
            )]
            .into(),
        )
        .with_history_province_modifiers(
            [(
                3,
                vec![TimedModifier {
                    id: "army_tradition".into(),
                    expires_on: date.checked_add_days(1),
                    hidden: false,
                }],
            )]
            .into(),
            date,
        );
    let mut sim = Simulation::new(date);
    for day in 0..=2 {
        if day > 0 {
            sim.advance_days(&mut w, 1, None);
        }
        let rows = audit::report(&blocks, Some(&w));
        let trace =
            |id: &str| rows.iter().find(|r| r["name"] == id).unwrap()["fields"][0]["trace"].clone();
        let timed = trace("army_tradition")["timed"].clone();
        assert_eq!(timed["province"]["entries"] == 1, day == 0);
        assert_eq!(timed["country"]["entries"] == 1, day < 2);
        assert!(trace("unrelated")["timed"].is_null());
        assert_ne!(trace("unrelated")["assembly"], "一致");
    }
}

#[test]
fn occupied_monthly_input_does_not_depend_on_tax_eligibility() {
    let (extra, _dir) = layer(
        "control",
        &[
            (
                "history/provinces/3 - Gale.txt",
                "owner = FRA controller = ENG add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed",
            ),
            (
                "common/static_modifiers/control.txt",
                "occupied = { local_monthly_devastation = 1.75 local_tax_modifier = -0.2 }
              under_siege = { local_monthly_devastation = 2.5 }",
            ),
        ],
    );
    let content = stack(&[extra]);
    let game = opening(&content).unwrap();
    let blocks = scan::scan(&content).unwrap();
    let mut w = game.state().clone();
    let rows = audit::report_at(&blocks, Some(&w), Some(game.start_date()));
    let fields = |id: &str| &rows.iter().find(|r| r["name"] == id).unwrap()["fields"];
    assert_eq!(fields("occupied")[0]["trace"]["sample"]["province"], 3);
    assert!(fields("occupied")[1]["sample"].is_null());
    assert_eq!(fields("under_siege")[0]["trace"]["eligibility"], "无样本");
    augustus_core::Simulation::new(game.start_date()).advance_days(&mut w, 20, None);
    assert_eq!(w.province_devastation(3), Some(Money::new(175, 2)));
    let failed = audit::report(&blocks, None);
    assert!(
        failed
            .iter()
            .flat_map(|r| r["fields"].as_array().unwrap())
            .all(|f| f["trace"]["assembly"] == "未知")
    );
}

#[test]
fn inflation_uses_distinct_rounding_and_clears_missing_fields() {
    let (low, _a) = layer(
        "rates",
        &[(
            "common/static_modifiers/z.txt",
            "inflation = { advisor_cost = 0.2 missionary_maintenance_cost = 0.03 }",
        )],
    );
    let (high, _b) = layer(
        "top",
        &[
            (
                "common/static_modifiers/a.txt",
                "inflation = { advisor_cost = 0.01 build_cost = 0.01 colonial_subject_type_upgrade_cost_modifier = 0.01 state_maintenance_modifier = 0.01025 }",
            ),
            (
                "decisions/fees.txt",
                "country_decisions = { rise = { effect = { add_inflation = 2.55 } } }",
            ),
        ],
    );
    let content = stack(&[low, high]);
    let game = opening(&content).unwrap();
    let date = game.start_date();
    let mut w = game.state().clone();
    w.execute(
        augustus_core::Command::EnactDecision {
            country: "FRA".into(),
            decision_id: "rise".into(),
        },
        date,
    )
    .unwrap();
    let rows = audit::report_at(&scan::scan(&content).unwrap(), Some(&w), Some(date));
    let fields = |layer: &str| {
        &rows
            .iter()
            .find(|r| r["layer_id"] == layer && r["name"] == "inflation")
            .unwrap()["fields"]
    };
    for f in fields("rates").as_array().unwrap() {
        assert_eq!(f["trace"]["selection"], "被覆盖");
    }
    let active = fields("top");
    for (i, amount) in [26, 26, 25].into_iter().enumerate() {
        assert_eq!(active[i]["sample"]["expected"], amount);
        assert_eq!(active[i]["sample"]["matching_entries"], 1);
        assert!(
            !active[i]["consumer"]
                .as_str()
                .unwrap()
                .contains("ship_build")
        );
    }
    assert_eq!(
        active[3]["trace"]["actual"],
        serde_json::json!(Money::new(1025, 5))
    );
    assert_eq!(active[3]["trace"]["assembly"], "一致");
}

#[test]
fn status_trace_keeps_signed_sources_and_the_combined_estate_target_separate() {
    use augustus_core::{Command, EstateDef, EstateRules, script::TriggerExpr};
    let (extra,_dir)=layer("status",&[
        ("common/static_modifiers/account.txt","
            prestige = { nobles_loyalty_modifier = 0.015 monthly_heir_claim_increase = 0.01 }
            corruption = { nobles_loyalty_modifier = 0.015 monthly_heir_claim_increase = -0.01 }
            army_tradition = { nobles_loyalty_modifier = 0.015 }
            navy_tradition = { privateer_efficiency = 0.5 }
            stability = { global_unrest = -1 }
            positive_stability = { global_unrest = -1 monthly_fervor_increase = 1 }
            negative_stability = { interest = -1 }
            bankruptcy = { naval_morale = -0.2 }
        "),
        ("decisions/account.txt","country_decisions = {
            rise = { effect = { add_corruption = 50 add_prestige = -50 add_stability = 1 add_army_tradition = 50 } }
        }"),
    ]);
    let content = stack(&[extra]);
    let game = opening(&content).unwrap();
    let date = game.start_date();
    let rules = EstateRules {
        definitions: vec![EstateDef {
            id: "estate_nobles".into(),
            trigger: TriggerExpr::Always(true),
            ..Default::default()
        }],
        default_loyalty_milli: 50_000,
        ..Default::default()
    };
    let mut w = game.into_world().with_estates(rules, Default::default());
    w.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: "rise".into(),
        },
        date,
    )
    .unwrap();
    let blocks = scan::scan(&content).unwrap();
    let rows = audit::report_at(&blocks, Some(&w), Some(date));
    let trace =
        |id: &str, i: usize| &rows.iter().find(|r| r["name"] == id).unwrap()["fields"][i]["trace"];
    for (id, rate) in [("prestige", -7), ("corruption", 8), ("army_tradition", 7)] {
        let sample = &trace(id, 0)["sample"];
        assert_eq!(sample["value"]["permille"], rate, "{id} {sample}");
        assert_eq!(sample["estate"]["bonus_milli"], 800);
        assert_eq!(sample["estate"]["equilibrium_milli"], 50800);
    }
    assert_eq!(trace("prestige", 1)["target"], "accrue_heir_claim");
    assert_eq!(trace("navy_tradition", 0)["blocker"], "明确未支持");
    assert!(trace("navy_tradition", 0)["consumer"].is_null());
    assert_eq!(
        trace("positive_stability", 0)["observation"],
        "同源分量无法区分"
    );
    assert_eq!(
        trace("positive_stability", 1)["provider"],
        "faith_rules.static_income"
    );
    assert_eq!(trace("negative_stability", 0)["observation"], "无样本");
    assert_eq!(trace("bankruptcy", 0)["observation"], "无样本");
    w.take_loan("FRA", date).unwrap();
    w.declare_bankruptcy("FRA", date).unwrap();
    let after = audit::report_at(&blocks, Some(&w), Some(date));
    let bankrupt = after.iter().find(|r| r["name"] == "bankruptcy").unwrap();
    assert_eq!(
        bankrupt["fields"][0]["trace"]["sample"]["value"]["permille"],
        -200
    );
}

#[test]
fn named_benefits_follow_both_sides_and_current_conditions() {
    let (low,_a)=layer("shoal",&[
        ("common/static_modifiers/z.txt","island_dues = { land_forcelimit = 17 } large_colonial_nation = { land_forcelimit = 2 }"),
        ("common/subject_types/islands.txt","colony = { has_colonial_parent = yes modifier_overlord = { modifier = large_colonial_nation trigger = { num_of_cities = 3 } } }
        charter = { copy_from = colony modifier_overlord = clear modifier_overlord = { modifier = large_colonial_nation trigger = { num_of_cities = 4 } } }
        island = { modifier_overlord = { modifier = island_dues } modifier_subject = { modifier = harbor trigger = { num_of_cities = 3 } } }
        quiet = { copy_from = island modifier_subject = clear }
        vassal = { copy_from = island }
        march = { copy_from = island modifier_overlord = clear }
        client_vassal = { modifier_overlord = { modifier = island_dues trigger = { always = yes } } }"),
        ("history/diplomacy/dues.txt","vassal = { first = FRA second = ENG start_date = 1444.11.11 }")]);
    let (high, _b) = layer(
        "cape",
        &[(
            "common/static_modifiers/a.txt",
            "harbor = { land_forcelimit = 6 land_forcelimit_flat = invalid } island_dues = { land_forcelimit = 4 } large_colonial_nation = { land_forcelimit = 7 }",
        )],
    );
    let content = stack(&[low, high]);
    let game = opening(&content).unwrap();
    let w = game.state();
    let blocks = scan::scan(&content).unwrap();
    let trace = |w: &augustus_core::World, id: &str, layer: &str| {
        let rows = audit::report(&blocks, Some(w));
        rows.iter()
            .find(|b| b["name"] == id && b["layer_id"] == layer)
            .unwrap()["fields"][0]["trace"]
            .clone()
    };
    let dues = |w: &augustus_core::World| trace(w, "island_dues", "cape");
    let t = dues(w);
    assert_eq!(t["assembly"], "一致", "{t}");
    assert_eq!(t["sample"]["country"], "FRA");
    assert_eq!(t["sample"]["subject"], "ENG");
    assert_eq!(t["actual"].as_object().unwrap().len(), 4);
    assert!(t["actual"].get("march").is_none());
    assert!(t["actual"].get("client_vassal").is_some());
    let rows = audit::report(&blocks, Some(w));
    let invalid = &rows.iter().find(|row| row["name"] == "harbor").unwrap()["fields"][1]["trace"];
    assert_eq!(invalid["assembly"], "值非法");
    assert_eq!(invalid["selection"], "跳过");
    assert!(invalid["sample"].is_null());
    let harbor = trace(w, "harbor", "cape");
    assert_eq!(harbor["sample"]["country"], "ENG");
    assert_eq!(harbor["sample"]["owner"], "FRA");
    assert!(harbor["actual"].get("quiet").is_none());
    assert!(harbor["actual"].get("march").is_some());
    assert_eq!(trace(w, "island_dues", "shoal")["selection"], "被覆盖");
    assert_eq!(
        trace(w, "large_colonial_nation", "shoal")["selection"],
        "被覆盖"
    );
    assert_eq!(
        trace(w, "large_colonial_nation", "cape")["assembly"],
        "一致"
    );
    let mut rules = w.diplomacy_rules().clone();
    rules
        .subject_types
        .get_mut("vassal")
        .unwrap()
        .modifier_overlord
        .clear();
    let stale = w.clone().with_diplomacy_rules(rules);
    let limit = |w: &augustus_core::World, tag: &str| w.country_land_force_limit(tag).unwrap();
    assert_eq!(dues(&stale)["assembly"], "一致");
    assert_eq!((limit(w, "FRA"), limit(&stale, "FRA")), (15, 15));
    let mut eco = w.economy_rules().clone();
    eco.subject_benefits
        .get_mut("vassal")
        .unwrap()
        .overlord
        .clear();
    let damaged = w.clone().with_economy_rules(eco.clone());
    assert_eq!(dues(&damaged)["assembly"], "不一致");
    assert_eq!(limit(&damaged, "FRA"), 11);
    assert_eq!(limit(w, "ENG"), limit(&damaged, "ENG"));
    eco.subject_benefits.remove("vassal");
    let fallback = w.clone().with_economy_rules(eco);
    assert_eq!(limit(&fallback, "FRA"), 15);
    assert_eq!(limit(&fallback, "ENG") + 6, limit(w, "ENG"));
    assert_eq!(
        dues(&fallback)["overlord_fallback"]["sample"]["country"],
        "FRA"
    );
    let independent = w.clone().with_diplomacy(Default::default());
    assert_eq!(dues(&independent)["eligible_count"], 0);
    assert!(dues(&independent)["sample"].is_null());

    let colony = |ty: &str| {
        let mut diplomacy = independent.diplomacy().clone();
        diplomacy.add_subject_type_since(
            "FRA",
            "ENG",
            &w.diplomacy_rules().subject_types[ty],
            None,
        );
        independent.clone().with_diplomacy(diplomacy)
    };
    let (large, small) = (colony("colony"), colony("charter"));
    let colonial = |w: &augustus_core::World| trace(w, "large_colonial_nation", "cape");
    assert_eq!(colonial(&large)["sample"]["subject"], "ENG");
    assert_eq!(colonial(&large)["sample"]["country"], "FRA");
    assert_eq!(colonial(&large)["sample"]["result"], 18);
    assert_eq!(colonial(&small)["eligible_count"], 0);
    assert!(colonial(&small)["sample"].is_null());
    assert_eq!(limit(&large, "FRA"), limit(&small, "FRA") + 7);
    assert_eq!(limit(&large, "ENG"), limit(&small, "ENG"));
}

#[test]
fn privateering_aggregate_does_not_imply_a_payout() {
    use augustus_core::tradition::{Branch, MICRO_PER_POINT, TraditionSource};
    let (overlay, _dir) = layer(
        "tidal",
        &[(
            "common/static_modifiers/tidal.txt",
            "navy_tradition = { privateer_efficiency = 0.32 }
     defender_of_faith = { monthly_fervor_increase = 1 }",
        )],
    );
    let content = stack(&[overlay]);
    let game = opening(&content).unwrap();
    let date = game.start_date();
    let mut w = game.into_world();
    let blocks = scan::scan(&content).unwrap();
    let trace = |w: &augustus_core::World, id: &str| {
        let rows = audit::report_at(&blocks, Some(w), Some(date));
        rows.iter()
            .find(|b| b["name"] == id && b["layer_id"] == "tidal")
            .unwrap()["fields"][0]["trace"]
            .clone()
    };
    for (delta, rate) in [(25, Some(80)), (-25, None)] {
        w.change_tradition(
            "FRA",
            Branch::Navy,
            delta * MICRO_PER_POINT,
            TraditionSource::Script,
            date,
        )
        .unwrap();
        let t = trace(&w, "navy_tradition");
        assert_eq!(t["assembly"], "一致", "{t}");
        assert_eq!(
            t["sample"]["entry"]["value"]["permille"].as_i64(),
            rate,
            "{t}"
        );
        assert_eq!(t["aggregate_reader"], "collect_tradition_modifiers");
        assert_eq!(t["consumption"], "明确未支持");
        assert_eq!(t["settlement"], "未执行");
    }
    assert_eq!(trace(&w, "defender_of_faith")["consumption"], "未消费");
}

#[test]
fn heathen_capacity_tracks_the_current_owner_and_province_religion() {
    for cap in [0, 8] {
        let values = format!(
            "base_values = {{ tolerance_heathen = 9 tolerance_of_heathens_capacity = {cap} tolerance_own = 5 }}"
        );
        let (layer, _dir) = layer(
            "hills",
            &[
                (
                    "common/religions/hills.txt",
                    "sky = { dawn = { icon = 1 } } earth = { grove = { icon = 3 } }",
                ),
                (
                    "history/countries/FRA - Fen.txt",
                    "capital = 2 technology_group = belt religion = dawn",
                ),
                (
                    "history/provinces/3 - Gale.txt",
                    "owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed religion = grove",
                ),
                (
                    "history/countries/ENG - Ember.txt",
                    "capital = 5 technology_group = belt religion = grove",
                ),
                (
                    "decisions/hills.txt",
                    "country_decisions = { transfer = { effect = { 3 = { cede_province = ENG } } } }",
                ),
                ("common/static_modifiers/hills.txt", &values),
            ],
        );
        let content = stack(&[layer]);
        let game = opening(&content).unwrap();
        let w = game.state();
        let rows = audit::report(&scan::scan(&content).unwrap(), Some(w));
        let row = rows.iter().find(|b| b["layer_id"] == "hills").unwrap();
        let t = &row["fields"][1]["trace"];
        let detail = w
            .country_modifier_breakdown("FRA", ModifierKey::ToleranceOfHeathensCapacity)
            .unwrap();
        assert_eq!(detail.flat_total, Money::from(cap));
        assert_eq!(w.province_tolerance(3), Some(Money::from(cap)));
        assert_eq!(t["sample"]["country"], "FRA");
        assert_eq!(t["sample"]["province"], 3);
        assert_eq!(t["sample"]["result"], serde_json::json!(Money::from(cap)));
        assert_eq!(t["sample"]["capacity"], t["sample"]["result"]);
        assert_eq!(
            t["sample"]["before_penalty"],
            serde_json::json!(Money::from(9))
        );
        assert_eq!(t["assembly"], "一致");
        assert_eq!(t["consumption"], "终点已查询");
        assert_eq!(t["settlement"], "未执行");
        let mut ceded = w.clone();
        ceded
            .execute(
                augustus_core::Command::EnactDecision {
                    country: "FRA".into(),
                    decision_id: "transfer".into(),
                },
                game.start_date(),
            )
            .unwrap();
        assert_eq!(ceded.province(3).unwrap().owner.as_deref(), Some("ENG"));
        assert_eq!(ceded.province_tolerance(3), Some(Money::from(5)));
        let updated = audit::report(&scan::scan(&content).unwrap(), Some(&ceded));
        let trace =
            &updated.iter().find(|b| b["layer_id"] == "hills").unwrap()["fields"][1]["trace"];
        assert_eq!(trace["eligibility"], "无匹配省份", "{trace}");
        assert!(trace["sample"].is_null());
    }
}

fn current_trace(rows: &[serde_json::Value], name: &str, key: &str) -> serde_json::Value {
    rows.iter()
        .find(|b| b["name"] == name && b["layer_id"] == "horizon")
        .unwrap()["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["raw_key"] == key)
        .unwrap()["trace"]
        .clone()
}

#[test]
fn cooldown_unrest_is_scoped_to_the_active_action_and_expires() {
    use augustus_core::AutonomyAction::*;
    for (action, section, other, amount) in [
        (Raise, "autonomy_increased", "autonomy_decreased", -10),
        (Lower, "autonomy_decreased", "autonomy_increased", 10),
    ] {
        let (extra, _dir) = layer(
            "horizon",
            &[
                (
                    "history/provinces/3 - Gale.txt",
                    "owner = FRA controller = FRA add_core = FRA local_autonomy = 50 base_tax = 4 base_production = 4 base_manpower = 4 trade_goods = reed",
                ),
                (
                    "common/static_modifiers/tide.txt",
                    "autonomy_increased = { local_unrest = -10 } autonomy_decreased = { local_unrest = 10 }",
                ),
            ],
        );
        let content = stack(&[extra]);
        let mut game = opening(&content).unwrap();
        let date = game.start_date();
        let blocks = scan::scan(&content).unwrap();
        let w = game.state_mut();
        w.change_autonomy("FRA", 3, action, date).unwrap();
        let rows = audit::report_at(&blocks, Some(w), Some(date));
        let t = current_trace(&rows, section, "local_unrest");
        assert_eq!(t["sample"]["province"], 3, "{t}");
        assert_eq!(
            t["sample"]["value"],
            serde_json::json!(ModifierValue::Flat(Money::from(amount)))
        );
        assert!(current_trace(&rows, other, "local_unrest")["sample"].is_null());
        let expiry = w.province(3).unwrap().autonomy_changed_until;
        let rows = audit::report_at(&blocks, Some(w), expiry);
        assert!(current_trace(&rows, section, "local_unrest")["sample"].is_null());
    }
}

#[test]
fn campaign_entries_follow_the_actual_roster_without_assigning_an_inactive_source() {
    use augustus_core::campaign::CampaignOptions;
    let (extra, _dir) = layer(
        "horizon",
        &[
            ("common/historial_lucky.txt", "FRA = { always = yes }"),
            (
                "common/static_modifiers/campaign.txt",
                "luck = { siege_ability = 0.05 } difficulty_hard_ai = { global_tax_income = 24 }",
            ),
        ],
    );
    let content = stack(&[extra]);
    let mut w = opening(&content).unwrap().into_world();
    let blocks = scan::scan(&content).unwrap();
    w.configure_campaign(CampaignOptions::parse("hard", "historical", None).unwrap())
        .unwrap();
    let before = audit::report(&blocks, Some(&w));
    assert_eq!(
        current_trace(&before, "luck", "siege_ability")["assembly"],
        "未知"
    );
    w.set_local_control(Some("ENG"));
    let rows = audit::report(&blocks, Some(&w));
    for (name, key) in [
        ("luck", "siege_ability"),
        ("difficulty_hard_ai", "global_tax_income"),
    ] {
        let t = current_trace(&rows, name, key);
        assert_eq!(t["assembly"], "一致", "{t}");
        assert_eq!(t["sample"]["country"], "FRA");
        assert_eq!(t["settlement"], "未执行");
    }
    w.set_local_control(Some("FRA"));
    let rows = audit::report(&blocks, Some(&w));
    assert!(current_trace(&rows, "luck", "siege_ability")["sample"].is_null());
    assert_eq!(
        current_trace(&rows, "difficulty_hard_ai", "global_tax_income")["sample"]["country"],
        "ENG"
    );
}

#[test]
fn political_coefficients_keep_shares_separate_from_the_current_quota() {
    use augustus_core::{
        Simulation,
        revolution::guard::{ConstructionTerms, RegimentClass},
        tradition::{Branch, TraditionSource},
    };
    let (extra, _dir) = layer(
        "horizon",
        &[
            (
                "common/governments/crown.txt",
                "monarchy = { basic_reform = crown }",
            ),
            (
                "common/government_reforms/crown.txt",
                "crown = { basic_reform = yes monarchy = yes factions = { guild porters } }",
            ),
            (
                "common/factions/civic.txt",
                "guild = { always = yes modifier = {} } porters = { always = yes modifier = {} }",
            ),
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2 technology_group = belt government = monarchy",
            ),
            (
                "common/static_modifiers/civic.txt",
                "army_tradition = { guild_influence = 2 allowed_samurai_fraction = 1 } base_values = { army_tradition_decay = 0.09 navy_tradition_decay = 0.05 }",
            ),
        ],
    );
    let content = stack(&[extra]);
    let game = opening(&content).unwrap();
    let date = game.start_date();
    let blocks = scan::scan(&content).unwrap();
    let mut w = game.into_world();
    let rows = audit::report(&blocks, Some(&w));
    for key in ["guild_influence", "allowed_samurai_fraction"] {
        let t = current_trace(&rows, "army_tradition", key);
        assert_eq!(t["assembly"], "一致", "{t}");
        assert!(t["sample"].is_null(), "{t}");
    }
    let mut catalog = w.script_catalog().clone();
    catalog.enabled_dlcs.insert("Domination".into());
    let mut eco = w.economy_rules().clone();
    eco.base_modifiers
        .insert(ModifierKey::HasSamurai, ModifierValue::Flat(Money::ONE));
    w = w.with_script_catalog(catalog).with_economy_rules(eco);
    w.guard_rules_mut().special_construction.insert(
        "samurai".into(),
        ConstructionTerms {
            cost: Money::ONE,
            personnel: Money::ONE,
            strength: Money::ONE,
            morale: Money::ONE,
        },
    );
    w.change_tradition(
        "FRA",
        Branch::Army,
        100_000_000,
        TraditionSource::Script,
        date,
    )
    .unwrap();
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut w, 20, Some("FRA"));
    let rows = audit::report_at(&blocks, Some(&w), Some(sim.clock().date()));
    let guild = current_trace(&rows, "army_tradition", "guild_influence");
    assert_eq!(guild["sample"]["share_micro"], 50_980_392, "{guild}");
    let quota = current_trace(&rows, "army_tradition", "allowed_samurai_fraction");
    let tag = quota["sample"]["country"].as_str().unwrap();
    assert_eq!(
        quota["sample"]["result"]["cap"],
        w.special_regiment_quota(tag, RegimentClass::Samurai)
            .unwrap()
            .cap
    );
    for (key, rate) in [("army_tradition_decay", 90), ("navy_tradition_decay", 50)] {
        let t = current_trace(&rows, "base_values", key);
        assert_eq!(t["sample"]["last_month"]["decay_permille"], rate, "{t}");
        assert_eq!(t["settlement"], "未执行");
    }
}

#[test]
fn professionalism_requires_the_range_and_contract_cost_is_not_live_upkeep() {
    use augustus_core::Simulation;
    let (mut extra, _dir) = layer(
        "Cradle of Civilization",
        &[
            (
                "common/mercenary_companies/reed.txt",
                "reed = { min_size = 4 cost_modifier = 0.75 }",
            ),
            (
                "common/static_modifiers/reed.txt",
                "base_values = { merc_maintenance_modifier = 0.1 }
         low_army_professionalism = { mercenary_cost = -0.15 mercenary_manpower = 0.15 }
         high_army_professionalism = { siege_ability = 0.2 }",
            ),
        ],
    );
    for enabled in [false, true] {
        if enabled {
            extra.kind = LayerKind::Dlc;
        }
        let content = stack(std::slice::from_ref(&extra));
        let game = opening(&content).unwrap();
        let date = game.start_date();
        let mut w = game.into_world();
        let blocks = scan::scan(&content).unwrap();
        let trace = |w: &augustus_core::World, on, id: &str| {
            let rows = audit::report_at(&blocks, Some(w), Some(on));
            rows.iter()
                .find(|r| r["name"] == id && r["layer_id"] == "Cradle of Civilization")
                .unwrap()["fields"][0]["trace"]
                .clone()
        };
        let low = trace(&w, date, "low_army_professionalism");
        assert_eq!(low["blocker"].is_null(), enabled, "{low}");
        if !enabled {
            assert_eq!(low["assembly"], "未装配");
            assert!(low["sample"].is_null());
            continue;
        }
        assert_eq!(low["sample"]["value"]["permille"], -150, "{low}");
        let high = trace(&w, date, "high_army_professionalism");
        assert_eq!(high["actual"], 200);
        assert!(high["sample"].is_null());
        let before = trace(&w, date, "base_values");
        assert_eq!(before["consumption"], "预览", "{before}");
        assert!(before["contract"].is_null());
        let quote = w.quote_mercenary("FRA", "reed", 2, date).unwrap();
        let army = w.hire_mercenary("FRA", &quote, date).unwrap();
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut w, 10, Some("FRA"));
        let after = trace(&w, sim.clock().date(), "base_values");
        assert_eq!(after["contract"]["army"], army, "{after}");
        assert_eq!(
            after["contract"]["signed_monthly"],
            serde_json::json!(quote.monthly)
        );
        assert_eq!(after["settlement"], "未执行");
    }
}
