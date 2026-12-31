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
    let (low, _base) = layer(
        "older",
        &[
            (
                "common/on_actions/policy.txt",
                "on_old = { add_country_modifier = { name = army_tradition duration = 99 } }",
            ),
            (
                "common/static_modifiers/z.txt",
                "army_tradition = { local_tax_modifier = 0.1 }",
            ),
        ],
    );
    let (extra, _dir) = layer(
        "policy",
        &[
            (
                "common/static_modifiers/mod.txt",
                "
            army_tradition = { local_tax_modifier = 0.1 }
            unrelated = { local_tax_modifier = 0.1 }
            unlinked = { local_tax_modifier = 0.1 }
        ",
            ),
            ("common/on_actions/policy.txt", "
                on_test = {
                    if = { limit = { always = yes } add_country_modifier = { name = army_tradition duration = 2 } }
                    capital_scope = { remove_province_modifier = army_tradition }
                    remove_country_modifier = unrelated
                    remove_country_modifier = unlinked
                }
        ",
            ),
            (
                "common/event_modifiers/mod.txt",
                "unrelated = { local_tax_modifier = 0.1 }",
            ),
        ],
    );
    let content = stack(&[low, extra]);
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
        let winner = |id: &str| {
            rows.iter()
                .find(|r| r["name"] == id && r["last_layer_block"] == true)
                .unwrap()
        };
        let trace = |id: &str| winner(id)["fields"][0]["trace"].clone();
        let refs = &winner("army_tradition")["script"]["references"];
        assert_eq!(refs.as_array().unwrap().len(), 2, "{refs}");
        assert_eq!(refs[0]["origin"], "hook/on_test");
        assert_eq!(refs[0]["op"], "add");
        assert_eq!(refs[0]["days"], 2);
        assert_eq!(refs[1]["op"], "remove");
        assert_eq!(refs[1]["scope"], "嵌套作用域待查");
        assert_eq!(winner("unrelated")["script"]["collision"], true);
        assert_eq!(winner("unlinked")["script"]["registered"], false);
        assert!(trace("unlinked")["consumer"].is_null());
        assert!(rows.iter().find(|r| r["layer_id"] == "older").unwrap()["script"].is_null());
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
    assert_eq!(trace("navy_tradition", 0)["blocker"], "当前规则未启用私掠");
    assert_eq!(
        trace("navy_tradition", 0)["consumer"],
        "collect_tradition_modifiers"
    );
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
        assert_eq!(t["sample"]["value"]["permille"].as_i64(), rate, "{t}");
        assert_eq!(t["aggregate_reader"], "collect_tradition_modifiers");
        assert_eq!(t["consumption"], "受限");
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
    let unassigned = current_trace(&before, "luck", "siege_ability");
    assert_eq!(unassigned["assembly"], "一致");
    assert_eq!(unassigned["eligibility"], "尚未分配控制");
    assert!(unassigned["sample"].is_null());
    let mut edited = w.campaign_rules().clone();
    edited
        .modifiers
        .get_mut("luck")
        .unwrap()
        .insert(ModifierKey::SiegeAbility, ModifierValue::Permille(80));
    let wrong = w.clone().with_campaign_rules(edited);
    let changed = audit::report(&blocks, Some(&wrong));
    let mismatch = current_trace(&changed, "luck", "siege_ability");
    assert_eq!(mismatch["assembly"], "不一致");
    assert!(mismatch["consumer"].is_null());
    assert!(!w.campaign_control_assigned());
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
                "privateering = { guild_influence = 2 } army_tradition = { guild_influence = 2 allowed_samurai_fraction = 1 } base_values = { army_tradition_decay = 0.09 navy_tradition_decay = 0.05 }",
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
    let privateering = current_trace(&rows, "privateering", "guild_influence");
    assert_eq!(privateering["sample"]["share_micro"], 50_980_392);
    assert_eq!(privateering["observation"], "当前派系账户");
    assert_eq!(privateering["settlement"], "未执行");
    assert_eq!(privateering["blocker"], "当前规则未启用私掠");
    let mut enabled = w.economy_rules().clone();
    enabled.privateering = Some(augustus_core::PrivateeringRules {
        power: Money::ONE,
        monopoly: Money::ZERO,
        collection: Money::ONE,
        truce_threshold: Money::new(2, 1),
    });
    let raids = w.clone().with_economy_rules(enabled);
    let trace = current_trace(
        &audit::report(&blocks, Some(&raids)),
        "privateering",
        "guild_influence",
    );
    assert_eq!(trace["consumer"], "next_factions");
    assert_eq!(trace["privateering"]["active"], false);
    assert_eq!(trace["sample"]["share_micro"], 50_980_392);
    assert_eq!(trace["settlement"], "未执行");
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

#[test]
fn permissions_and_political_rates_keep_uncertain_bases_out_of_receipts() {
    let (extra,_d)=layer("horizon",&[
        ("common/factions/test.txt","harbour = { always = yes modifier = {} }"),
        ("common/static_modifiers/roles.txt","base_values = { has_marines = yes }
            revolution_target = { unjustified_demands = -0.5 }
            port = { local_has_geobukseon = yes local_has_geobukseon = no local_has_voc_indiamen = yes }
            war = { harbour_influence = 1 } peace = { harbour_influence = 2 }
            mystery = { harbour_influence = 2 }
            arctic = { local_colonial_growth = 0 }
            nationalism = { local_unrest = -0.5 }
            friendly_regiments = { local_unrest = -1 }
            in_golden_era = { max_revolutionary_zeal = 2.25 }")
    ]);
    let content = stack(&[extra]);
    let game = opening(&content).unwrap();
    let rows = audit::report_at(
        &scan::scan(&content).unwrap(),
        Some(game.state()),
        Some(game.start_date()),
    );
    let fields = &rows
        .iter()
        .find(|b| b["name"] == "port" && b["layer_id"] == "horizon")
        .unwrap()["fields"];
    assert_eq!(fields[0]["trace"]["selection"], "被覆盖");
    assert_eq!(fields[1]["trace"]["actual"], false);
    assert_eq!(fields[2]["trace"]["actual"], true);
    let permit = current_trace(&rows, "base_values", "has_marines");
    assert_eq!(permit["consumer"], "special_regiment_quota", "{permit}");
    assert_eq!(permit["reader_origin"], "工具识别");
    assert_eq!(permit["aggregate"], "已见明细");
    assert_eq!(permit["consumption"], "受限");
    assert_eq!(permit["blocker"], "当前规则没有海军陆战队征募合同");
    assert!(permit["sample"]["quota"].is_null());
    assert_eq!(permit["settlement"], "未执行");
    let peace = current_trace(&rows, "revolution_target", "unjustified_demands");
    assert!(peace["consumer"].is_null(), "{peace}");
    assert_eq!(peace["blocker"], "革命未启用", "{peace}");
    for id in ["war", "peace", "mystery"] {
        let t = current_trace(&rows, id, "harbour_influence");
        assert_eq!(
            t["consumer"].is_string(),
            matches!(id, "war" | "peace"),
            "{t}"
        );
        assert!(t["sample"].is_null());
        assert_eq!(t["settlement"], "未执行");
    }
    for (id, key) in [
        ("arctic", "local_colonial_growth"),
        ("nationalism", "local_unrest"),
        ("friendly_regiments", "local_unrest"),
        ("in_golden_era", "max_revolutionary_zeal"),
    ] {
        let t = current_trace(&rows, id, key);
        assert_eq!(t["assembly"], "一致", "{t}");
        assert_eq!(t["settlement"], "未执行");
        if id == "in_golden_era" {
            assert!(t["blocker"].is_string());
        } else {
            assert_eq!(t["reader_origin"], "玩法接入");
        }
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR"]
fn real_installed_campaign_rules_survive_seat_changes_without_duplicate_sources() {
    use augustus_core::campaign::CampaignOptions;
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let game = rules.opening(None, None, None).unwrap();
    let mut blocks = scan::scan(&rules.stack).unwrap();
    blocks.retain(|b| {
        b.name.starts_with("difficulty_")
            || matches!(b.name.as_str(), "port" | "luck" | "ai_nation")
    });
    let opening = audit::report(&blocks, Some(game.state()));
    let mut seen = std::collections::BTreeSet::new();
    for difficulty in ["very_easy", "easy", "normal", "hard", "very_hard"] {
        let mut w = game.state().clone();
        w.configure_campaign(CampaignOptions::parse(difficulty, "historical", None).unwrap())
            .unwrap();
        for (seat, n) in [("ENG", 1), ("FRA", 0), ("ENG", 1)] {
            w.set_local_control(Some(seat));
            for b in &opening {
                let id = b["name"].as_str().unwrap();
                if !(id == format!("difficulty_{difficulty}_player")
                    || id == format!("difficulty_{difficulty}_ai")
                    || difficulty == "hard" && matches!(id, "luck" | "ai_nation" | "port"))
                {
                    continue;
                }
                for f in b["fields"].as_array().unwrap() {
                    let t = &f["trace"];
                    let name = f["raw_key"].as_str().unwrap();
                    if id == "port" {
                        if name.starts_with("local_has_") {
                            assert_eq!(t["actual"], true, "{t}");
                        }
                        continue;
                    }
                    if t["provider"] != "campaign_rules.modifiers" {
                        continue;
                    }
                    assert_eq!(t["assembly"], "一致", "{t}");
                    assert_eq!(t["control_assigned"], false);
                    assert!(t["sample"].is_null());
                    let (key, value) = augustus_eu4::world::static_modifiers::parse_value(
                        name,
                        f["raw"].as_str().unwrap(),
                    )
                    .unwrap();
                    let tag = if id.ends_with("_player") {
                        "ENG"
                    } else {
                        "FRA"
                    };
                    let q = w.country_modifier_breakdown(tag, key).unwrap();
                    let count = q
                        .entries
                        .iter()
                        .filter(|e| {
                            matches!(&e.source,ModifierSource::Campaign{block} if block==id)
                                && e.value == value
                        })
                        .count();
                    assert_eq!(count, n, "{id} {name} {seat}");
                    seen.insert((id, name));
                }
            }
        }
    }
    assert_eq!(seen.len(), 69);
}

#[test]
fn timed_power_requires_the_current_account_and_expires_before_monthly_income() {
    use augustus_core::Simulation;
    let (extra, _d) = layer(
        "horizon",
        &[
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2 technology_group = belt government = monarchy",
            ),
            (
                "common/governments/civic.txt",
                "monarchy = { basic_reform = crown }",
            ),
            (
                "common/government_reforms/civic.txt",
                "crown = { basic_reform = yes monarchy = yes government_abilities = { guild } }",
            ),
            (
                "common/government_mechanics/civic.txt",
                "guild = { available = { NOT = { has_country_flag = suspended } } powers = { credit = { max = 1 } } }",
            ),
            (
                "common/static_modifiers/credit.txt",
                "merchants_slandered = { monthly_credit = 0.125 } trade_company_strong = { monthly_credit = 0.25 }",
            ),
        ],
    );
    let content = stack(&[extra]);
    let game = opening(&content).unwrap();
    let date = game.start_date();
    let blocks = scan::scan(&content).unwrap();
    let view = |w: &augustus_core::World, day, id: &str| {
        current_trace(
            &audit::report_at(&blocks, Some(w), Some(day)),
            id,
            "monthly_credit",
        )
    };
    let id = "merchants_slandered";
    let base = view(game.state(), date, id);
    assert_eq!(base["consumer"], "power_monthly_breakdown", "{base}");
    assert!(base["sample"].is_null());
    let company = view(game.state(), date, "trade_company_strong");
    assert_eq!(company["blocker"], "贸易公司未启用", "{company}");
    for (days, expected) in [(20, 0), (21, 125)] {
        let mut w = game.state().clone().with_initial_country_modifiers(
            [("FRA".into(), vec![(id.into(), date.checked_add_days(days))])].into(),
        );
        let preview = view(&w, date, id);
        assert_eq!(preview["sample"]["projected_delta"], 125000, "{preview}");
        assert_eq!(preview["settlement"], "未执行");
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut w, 20, None);
        let day = sim.clock().date();
        let balance = w
            .power_monthly_breakdown("FRA", "guild", "credit", day, None)
            .unwrap()
            .balance;
        assert_eq!(balance.value_milli, expected);
        assert_eq!(view(&w, day, id)["sample"].is_null(), days == 20);
    }
}

#[test]
fn local_and_war_entries_keep_owner_recipient_and_activation_separate() {
    use augustus_core::Command;
    let (extra, _dir) = layer(
        "horizon",
        &[
            (
                "history/provinces/1 - Dawn.txt",
                "owner = FRA controller = ENG add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5",
            ),
            (
                "common/static_modifiers/harbor.txt",
                "city = { local_tax_modifier = 0.25 garrison_growth = 0.05 }
        manpower = { garrison_growth = 0.01 } land_province = { local_manpower_modifier = 0.25 }
        core = { local_tax_modifier = 0.75 } capital_city = { fort_level = 4 }
        blockaded = { ship_recruit_speed = 0.2 } total_blockaded = { trade_steering = -0.75 }
        war_taxes = { land_maintenance_modifier = -0.15 }",
            ),
        ],
    );
    let content = stack(&[extra]);
    let blocks = scan::scan(&content).unwrap();
    let game = opening(&content).unwrap();
    let date = game.start_date();
    let mut w = game.into_world();
    let rows = audit::report_at(&blocks, Some(&w), Some(date));
    let core = current_trace(&rows, "core", "local_tax_modifier");
    assert_eq!(core["sample"]["owner"], "FRA");
    assert_eq!(core["sample"]["tax_country"], "ENG");
    assert_eq!(
        core["sample"]["result"]["annual"],
        serde_json::json!(w.province_annual_tax(1))
    );
    for (id, key) in [
        ("city", "local_tax_modifier"),
        ("city", "garrison_growth"),
        ("manpower", "garrison_growth"),
        ("land_province", "local_manpower_modifier"),
        ("capital_city", "fort_level"),
    ] {
        let t = current_trace(&rows, id, key);
        assert_eq!(t["reader_origin"], "玩法接入", "{t}");
        assert!(!t["sample"].is_null(), "{t}");
        assert_eq!(t["settlement"], "未执行");
    }
    for (id, key) in [
        ("blockaded", "ship_recruit_speed"),
        ("total_blockaded", "trade_steering"),
        ("war_taxes", "land_maintenance_modifier"),
    ] {
        let t = current_trace(&rows, id, key);
        assert!(t["sample"].is_null() && t["consumer"].is_string(), "{t}");
    }
    w.declare_war("ENG", "FRA", date).unwrap();
    w.execute(
        Command::SetWarTaxes {
            country: "FRA".into(),
            active: true,
            monthly_mil: 2,
        },
        date,
    )
    .unwrap();
    let t = current_trace(
        &audit::report(&blocks, Some(&w)),
        "war_taxes",
        "land_maintenance_modifier",
    );
    assert_eq!(t["sample"]["mil_due"], 2);
    assert_eq!(t["consumption"], "预览");
    assert_eq!(t["settlement"], "未执行");
}

#[test]
fn live_power_keeps_unknown_source_until_an_empty_higher_layer() {
    let (low, _a) = layer(
        "horizon",
        &[
            (
                "common/government_mechanics/forge.txt",
                "forge = { available = { always = yes } powers = { tokens = { max = 10 } } }",
            ),
            (
                "common/static_modifiers/z.txt",
                "reverse_average_global_autonomy = { monthly_tokens = 0.02 } unknown_seals = { monthly_tokens = 1 }",
            ),
        ],
    );
    let (high, _b) = layer(
        "clear",
        &[("common/static_modifiers/a.txt", "unknown_seals = {}")],
    );
    for (layers, blocked) in [(vec![low.clone()], true), (vec![low, high], false)] {
        let content = stack(&layers);
        let game = opening(&content).unwrap();
        let rows = audit::report_at(
            &scan::scan(&content).unwrap(),
            Some(game.state()),
            Some(game.start_date()),
        );
        let t = current_trace(&rows, "reverse_average_global_autonomy", "monthly_tokens");
        assert_eq!(t["country_basis"], "InverseAverageAutonomy", "{t}");
        assert_eq!(t["unverified_sources"].is_array(), blocked, "{t}");
        assert_eq!(t["first_block"].is_string(), blocked, "{t}");
        assert_eq!(t["consumer"].is_string(), !blocked, "{t}");
        assert!(t["sample"].is_null());
        assert_eq!(t["accounts"]["eligible_mechanics"], 0);
    }
}

#[test]
fn slot_exports_compare_fractional_capacity_and_mission_claims_separately() {
    use augustus_core::{Command, MissionStatus};
    let (extra,_dir)=layer("horizon",&[
        ("common/subject_types/charter.txt","charter = { modifier_overlord = { modifier = register } }"),
        ("history/diplomacy/tie.txt","dependency = { first = FRA second = ENG start_date = 1444.11.11 subject_type = charter }"),
        ("common/static_modifiers/charter.txt","register = { soyurghals_amount_check_influence = 1 diplomatic_reputation = 1 num_of_soyurghals = 0.5 }
        diplomatic_reputation = { num_of_soyurghals = 0.5 }"),
        ("missions/slots.txt","charters = { slot = 1 claim_slot = { trigger = { variable_arithmetic_trigger = {
            export_to_variable = { variable_name = total value = modifier:num_of_soyurghals }
            export_to_variable = { variable_name = used value = modifier:soyurghals_amount_check_influence }
            check_variable = { which = used which = total }
        } } effect = { set_country_flag = claimed_slot } } }"),
    ]);
    let content = stack(&[extra]);
    let blocks = scan::scan(&content).unwrap();
    let game = opening(&content).unwrap();
    let date = game.start_date();
    let mut w = game.into_world();
    let trace = |world: &augustus_core::World| {
        current_trace(
            &audit::report(&blocks, Some(world)),
            "register",
            "soyurghals_amount_check_influence",
        )
    };
    let t = trace(&w);
    assert_eq!(t["eligible_count"], 1, "{t}");
    assert_eq!(t["comparison"]["used_micro"], 1_000_000, "{t}");
    assert_eq!(t["comparison"]["limit_micro"], 1_000_000);
    assert_eq!(t["comparison"]["used_ge_limit"], true);
    assert_eq!(
        w.country_mission_tree("FRA", date)[0].status,
        MissionStatus::Available
    );
    assert!(!w.missions().contains("FRA", "claim_slot"));
    w.execute(
        Command::CompleteMission {
            country: "FRA".into(),
            mission_id: "claim_slot".into(),
        },
        date,
    )
    .unwrap();
    assert!(w.missions().contains("FRA", "claim_slot"));
    let removed = trace(&w.with_diplomacy(Default::default()));
    assert_eq!(removed["eligible_count"], 0);
    assert!(removed["comparison"].is_null());
}

#[test]
fn special_unit_readers_distinguish_combat_and_landing_from_recruitment() {
    let (rules, _dir) = layer(
        "horizon",
        &[(
            "common/static_modifiers/z.txt",
            "
        samurai_regiment = { discipline = 0.25 }
        voc_indiamen_ship = { ship_trade_power_modifier = 0.2 }
        marine_regiment = { regiment_disembark_speed = 2 assault_fort_ability = 0.5 }
        janissary_regiment = { assault_fort_ability = 0.5 regiment_disembark_speed = 2 }
    ",
        )],
    );
    let content = stack(&[rules]);
    let game = opening(&content).unwrap();
    let rows = audit::report(&scan::scan(&content).unwrap(), Some(game.state()));
    for (id, key, endpoint, value) in [
        ("samurai_regiment", "discipline", "regiment_effects", 250),
        (
            "voc_indiamen_ship",
            "ship_trade_power_modifier",
            "ship_effects",
            200,
        ),
    ] {
        let t = current_trace(&rows, id, key);
        assert_eq!(t["actual"]["permille"], value, "{t}");
        assert_eq!(t["consumer"], endpoint);
        assert!(t["blocker"].is_string());
        assert!(t["sample"].is_null());
        assert_eq!(t["settlement"], "未执行");
    }
    for (id, key, value, target) in [
        (
            "marine_regiment",
            "regiment_disembark_speed",
            2000,
            "landing_days",
        ),
        (
            "janissary_regiment",
            "assault_fort_ability",
            500,
            "quote_assault",
        ),
    ] {
        let t = current_trace(&rows, id, key);
        assert_eq!(t["actual"]["permille"], value, "{t}");
        assert_eq!(t["consumer"], "regiment_effects");
        assert_eq!(t["target"], target);
        assert!(t["blocker"].is_string());
        assert!(t["sample"].is_null());
        assert_eq!(t["settlement"], "未执行");
    }
    for (id, key) in [
        ("marine_regiment", "assault_fort_ability"),
        ("janissary_regiment", "regiment_disembark_speed"),
    ] {
        let t = current_trace(&rows, id, key);
        assert!(t["consumer"].is_null(), "{t}");
        assert!(t["target"].is_null());
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR including Emperor"]
fn real_revolution_aggregate_and_marine_permission_do_not_imply_payment_or_slots() {
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules, rule_packs},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::PureFiles.selection();
    selection.dlcs = rule_packs(&root)
        .unwrap()
        .into_iter()
        .map(|p| p.id)
        .collect();
    let rules = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let game = rules.opening(None, None, None).unwrap();
    let mut blocks = scan::scan(&rules.stack).unwrap();
    blocks.retain(|b| {
        matches!(
            b.name.as_str(),
            "base_values" | "revolution_target" | "inward_focus_modifier"
        )
    });
    let rows = audit::report(&blocks, Some(game.state()));
    let trace = |name: &str, key: &str| {
        let block = rows
            .iter()
            .find(|b| b["name"] == name && b["last_layer_block"] == true)
            .unwrap();
        &block["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["raw_key"] == key)
            .unwrap()["trace"]
    };
    let peace = trace("revolution_target", "unjustified_demands");
    assert_eq!(
        peace["aggregate_reader"], "collect_age_modifiers",
        "{peace}"
    );
    assert_eq!(peace["consumer"], "quote_peace / quote_peace_treaty");
    assert_eq!(peace["settlement"], "未执行");
    assert_eq!(peace["payment"], "和谈受益国外交点");
    let declaration = trace("inward_focus_modifier", "stability_cost_to_declare_war");
    assert_eq!(declaration["consumer"], "quote_declaration");
    assert_eq!(declaration["settlement"], "未执行");
    assert_eq!(
        trace("inward_focus_modifier", "stability_cost_to_declare_war")["payment"],
        "宣战方稳定度"
    );
    let permit = trace("base_values", "has_marines");
    assert_eq!(permit["sample"]["quota"]["cap"], 0, "{permit}");
    assert_eq!(permit["consumption"], "许可条件");
    assert_eq!(permit["settlement"], "未执行");
}

#[test]
#[ignore = "requires EU4_GAME_DIR including Domination"]
fn real_focus_switch_removes_the_old_modifier_without_linking_unknown_keys() {
    use augustus_core::Command;
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules, rule_packs},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::Base1375Free.selection();
    selection.dlcs.push(
        rule_packs(&root)
            .unwrap()
            .into_iter()
            .find(|p| p.id.ends_with("dlc119.zip"))
            .unwrap()
            .id,
    );
    let rules = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let game = rules.opening(None, None, None).unwrap();
    let mut w = game.state().clone();
    let mut blocks = scan::scan(&rules.stack).unwrap();
    blocks.retain(|b| b.name.ends_with("_focus_modifier"));
    let mid = "perfectionism_mechanic";
    let tag = "KOR";
    let mut day = game.start_date();
    for (id, missing) in [
        (
            "inward_focus",
            &["province_warscore_cost", "development_cost_modifier"][..],
        ),
        ("outward_focus", &["harmonization_speed"][..]),
        ("expansion_focus", &["development_cost_modifier"][..]),
    ] {
        let quote = w
            .quote_government_interaction(tag, mid, id, day, None)
            .unwrap();
        assert!(quote.available, "{quote:?}");
        w.execute(
            Command::UseGovernmentInteraction {
                country: tag.into(),
                mechanic_id: mid.into(),
                interaction_id: id.into(),
                expected: quote.expected.unwrap(),
            },
            day,
        )
        .unwrap();
        let rows = audit::report_at(&blocks, Some(&w), Some(day));
        let name = format!("{id}_modifier");
        let block = rows
            .iter()
            .find(|b| b["name"] == name && b["last_layer_block"] == true)
            .unwrap();
        let fields = block["fields"].as_array().unwrap();
        let refs = block["script"]["references"].as_array().unwrap();
        let add = refs.iter().find(|r| r["op"] == "add").unwrap();
        assert_eq!(add["origin"], format!("interaction/{mid}/{id}"));
        assert!(add["days"].is_null());
        assert_eq!(add["interaction"]["available_count"], 0);
        let removals: std::collections::BTreeSet<_> = refs
            .iter()
            .filter(|r| r["op"] == "remove")
            .map(|r| r["origin"].as_str().unwrap())
            .collect();
        assert!(removals.contains("reform/korean_monarchy/remove"));
        for other in ["inward_focus", "outward_focus", "expansion_focus"] {
            assert!(removals.contains(format!("interaction/{mid}/{other}").as_str()));
        }
        for key in missing {
            let f = fields.iter().find(|f| f["raw_key"] == *key).unwrap();
            assert!(
                block["script"]["unsupported"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|k| k == key)
            );
            assert!(
                f["trace"]["consumer"].is_null() && f["trace"]["timed"].is_null(),
                "{f}"
            );
        }
        let mut seen = 0;
        for f in fields {
            let t = &f["trace"];
            if t["provider"] != "script_catalog.modifiers" {
                continue;
            }
            let row = &t["timed"]["country"];
            assert_eq!(row["country"], tag, "{t}");
            assert_eq!(row["entries"], 1, "{t}");
            assert!(row["until"].is_null());
            assert_eq!(t["settlement"], "未执行");
            seen += 1;
        }
        assert!(seen > 0);
        if id == "inward_focus" {
            let field = fields
                .iter()
                .find(|f| f["raw_key"] == "stability_cost_to_declare_war")
                .unwrap();
            let sample = &field["trace"]["sample"];
            assert_eq!(sample["country"], tag, "{sample}");
            let target = sample["target"].as_str().unwrap();
            let preview = w.quote_declaration(tag, target, None, &[], day).unwrap();
            let cost = preview.cost;
            assert_eq!(sample["stability_delta"], cost.stability_delta);
            let before = w.country(tag).unwrap().stability;
            let mut declared = w.clone();
            declared
                .execute(
                    Command::DeclareWarQuoted {
                        attacker: tag.into(),
                        defender: target.into(),
                        cb: preview.war.casus_belli(),
                        call_allies: vec![],
                        expected: cost,
                    },
                    day,
                )
                .unwrap();
            assert!(declared.at_war(tag, target));
            assert_eq!(
                declared.country(tag).unwrap().stability,
                before + cost.stability_delta
            );
            assert!(!w.at_war(tag, target));
            eprintln!(
                "KOR {target}: {before} -> {}",
                declared.country(tag).unwrap().stability
            );
        }
        eprintln!("{id}: {seen} country entries");
        let active: Vec<_> = w
            .script_state()
            .country_modifiers
            .get(tag)
            .unwrap()
            .iter()
            .filter(|m| m.id.ends_with("_focus_modifier"))
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(active, [name.as_str()]);
        let next = w
            .quote_government_interaction(tag, mid, id, day, None)
            .unwrap();
        assert_eq!(next.block, Some(augustus_core::MechanicBlock::Cooldown));
        day = next.ready_on.unwrap();
    }
}

#[test]
fn weather_and_local_readers_keep_inactive_sources_distinct_from_unmounted_keys() {
    let (extra, _dir) = layer(
        "horizon",
        &[(
            "common/static_modifiers/z.txt",
            "
        mild_monsoon={local_hostile_attrition=0.5 local_friendly_movement_speed=-0.2}
        active_missionary={local_unrest=4.5 local_institution_spread=-0.25}
        in_capital_state={local_state_maintenance_modifier=-0.3333}
        port={local_institution_spread=0.1}
        fake_weather={local_hostile_attrition=0.5}
        base_values={max_flagships=1}
        inflation={flagship_cost=0.01}
    ",
        )],
    );
    let content = stack(&[extra]);
    let game = opening(&content).unwrap();
    let rows = audit::report_at(
        &scan::scan(&content).unwrap(),
        Some(game.state()),
        Some(game.start_date()),
    );
    for (id, key, provider) in [
        (
            "mild_monsoon",
            "local_hostile_attrition",
            "economy_rules.weather.effects",
        ),
        (
            "mild_monsoon",
            "local_friendly_movement_speed",
            "economy_rules.weather.effects",
        ),
        (
            "active_missionary",
            "local_unrest",
            "economy_rules.local_yields",
        ),
        (
            "port",
            "local_institution_spread",
            "economy_rules.local_yields",
        ),
        (
            "in_capital_state",
            "local_state_maintenance_modifier",
            "state_maintenance_rules.capital_state",
        ),
        (
            "inflation",
            "flagship_cost",
            "economy_rules.unit_cost_per_inflation",
        ),
    ] {
        let t = current_trace(&rows, id, key);
        assert_eq!(t["assembly"], "一致", "{id} {key} {t}");
        assert_eq!(t["provider"], provider, "{t}");
        assert_eq!(t["settlement"], "未执行");
        if matches!(id, "mild_monsoon" | "inflation") {
            assert!(t["blocker"].is_string(), "{t}");
        }
    }
    assert!(current_trace(&rows, "active_missionary", "local_unrest")["sample"].is_null());
    assert!(current_trace(&rows, "fake_weather", "local_hostile_attrition")["consumer"].is_null());
}
