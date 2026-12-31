// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use Order::*;

// 只做声明精度转换。费用、日期、战损等均由游戏函数计算。
pub(super) fn read(w: &World, b: &str, f: &Field) -> Option<Reader> {
    let k = f.raw_key.as_str();
    let land = &w.script_catalog().land_rules;
    let e = w.economy_rules();
    let m = w.military_rules();
    let a = w.administration_rules();
    let c = w.construction_rules();
    let r = w.religion_rules();
    let t = w.trade_company_rules();
    let s = w.land_supply_rules();
    let g = w.guard_rules();
    let amount = decimal(f);
    let scalar = |order, provider, scope, unit, actual: Option<Money>| Reader {
        order,
        provider,
        scope,
        unit,
        actual: json!(actual),
        matches: amount.map(|x| Some(x) == actual),
        endpoint: None,
        blocked: None,
    };
    let province = "Province";
    let country = "Country";
    let rate = |v| Some(Money::new(v, 3));
    let points = |v: i32| Some(Money::from(v));
    let company = |reader: Reader| reader.gate(!t.enabled, "贸易公司未启用");
    let drill = |reader: Reader| reader.gate(!g.cradle, "操练规则未启用");
    let guard = |reader: Reader| reader.gate(!g.emperor, "革命卫队未启用");
    if b == "expanded_infrastructure" {
        return infrastructure::read(w, f);
    }
    let war = &m.war_costs;
    if matches!(b, "blockaded" | "total_blockaded" | "war_taxes") {
        let (values, provider, scope, endpoint) = match b {
            "blockaded" => (
                &war.blockaded,
                "military_rules.war_costs.blockaded",
                province,
                "collect_blockaded",
            ),
            "total_blockaded" => (
                &war.total_blockaded,
                "military_rules.war_costs.total_blockaded",
                country,
                "collect_total_blockaded",
            ),
            _ => (
                &war.war_taxes,
                "military_rules.war_costs.war_taxes",
                country,
                "collect_war_taxes",
            ),
        };
        let (key, value) = parse_value(k, f.raw.as_deref()?)?;
        let side = if b == "blockaded" {
            ModifierScope::Province
        } else {
            ModifierScope::Country
        };
        if augustus_eu4::world::static_modifiers::resolve_binding(b, k, side)
            != Some(super::super::StaticBinding::Modifier(key))
        {
            return None;
        }
        let actual = values.get(&key);
        return Some(Reader {
            order: LayerBlockLastMapped,
            provider,
            scope,
            unit: "ModifierValue",
            actual: json!(actual),
            matches: Some(actual == Some(&value)),
            endpoint: Some(endpoint),
            blocked: None,
        });
    }
    Some(match (b, k) {
        ("knowledge_sharing", "institution_growth") => {
            let rules = w.institution_rules().knowledge_sharing.as_ref();
            scalar(
                LayerBlockLast,
                "institution_rules.knowledge_sharing",
                province,
                "points/year",
                rules.map(|r| Money::new(r.growth_milli_per_year, 3)),
            )
            .endpoint("institution_monthly_growth")
            .gate(rules.is_none(), "未启用知识共享")
        }
        ("in_capital_state", "local_state_maintenance_modifier") => scalar(
            LayerBlockLastMapped,
            "state_maintenance_rules.capital_state",
            province,
            "ratio",
            w.state_maintenance_rules().map(|r| r.capital_state),
        )
        .endpoint("state_maintenance_breakdown"),
        ("capital_city", "fort_level") => {
            let mut r = scalar(
                LayerBlockLastMapped,
                "military_rules.war_costs.capital_level",
                province,
                "level",
                war.capital_level.map(Money::from),
            );
            r.matches = amount.map(|x| Some(x.trunc()) == war.capital_level.map(Money::from));
            r.endpoint("province_fort_level")
        }
        ("city", "garrison_growth") => scalar(
            LayerBlockLastMapped,
            "military_rules.war_costs.city_growth",
            province,
            "ratio",
            war.city_growth,
        )
        .endpoint("garrison_growth_rate"),
        ("manpower", "garrison_growth") => scalar(
            LayerBlockLastMapped,
            "military_rules.war_costs.manpower_growth",
            province,
            "ratio/manpower",
            war.manpower_growth,
        )
        .endpoint("garrison_growth_rate"),
        ("land_forcelimit", "num_of_pronoiars") => scalar(
            LayerBlockLast,
            "economy_rules.pronoiars_per_hundred",
            country,
            "slots/100",
            Some(e.pronoiars_per_hundred),
        )
        .endpoint("collect_country_rule_modifiers"),
        ("diplomatic_reputation", "num_of_soyurghals") => scalar(
            LayerBlockLast,
            "economy_rules.soyurghals_per_reputation",
            country,
            "slots/reputation",
            Some(e.soyurghals_per_reputation),
        )
        .endpoint("collect_country_rule_modifiers"),
        ("arctic" | "tropical" | "arid", "local_colonial_growth") => scalar(
            LayerBlockLast,
            "colony_rules.climate_growth",
            province,
            "people/year",
            w.colony_rules().climate_growth.get(b).copied(),
        )
        .endpoint("colony_annual_growth"),
        ("nationalism", "local_unrest") => scalar(
            LayerBlockLast,
            "rebel_rules.unrest_per_year",
            province,
            "points/year",
            w.rebel_rules().unrest_per_year,
        )
        .endpoint("province_unrest_breakdown"),
        ("friendly_regiments", "local_unrest") => scalar(
            LayerBlockLast,
            "rebel_rules.unrest_per_suppression",
            province,
            "points/suppression",
            w.rebel_rules().unrest_per_suppression,
        )
        .endpoint("province_unrest_breakdown"),
        ("in_golden_era", "max_revolutionary_zeal") => scalar(
            LayerBlockLast,
            "age_rules.golden_era_zeal_milli",
            country,
            "points",
            w.age_rules()
                .golden_era_zeal_milli
                .map(|v| Money::new(v.into(), 3)),
        )
        .gate(!w.revolution_enabled(), "革命未启用")
        .endpoint("max_revolutionary_zeal"),
        ("autonomy_increased" | "autonomy_decreased", "local_unrest") => {
            let (provider, actual) = if b == "autonomy_increased" {
                (
                    "economy_rules.autonomy_increased_unrest",
                    e.autonomy_increased_unrest,
                )
            } else {
                (
                    "economy_rules.autonomy_decreased_unrest",
                    e.autonomy_decreased_unrest,
                )
            };
            scalar(LayerBlockLastMapped, provider, province, "flat", actual)
                .endpoint("province_unrest_breakdown")
        }
        ("low_army_professionalism", "mercenary_cost" | "mercenary_manpower")
        | ("high_army_professionalism", "siege_ability") => {
            let (provider, actual, range) = match k {
                "mercenary_cost" => ("guard_rules.mercenary_cost", g.mercenary_cost, g.low_range),
                "mercenary_manpower" => (
                    "guard_rules.mercenary_manpower",
                    g.mercenary_manpower,
                    g.low_range,
                ),
                _ => (
                    "guard_rules.professional_siege",
                    g.professional_siege,
                    g.high_range,
                ),
            };
            let mut r = scalar(PathBlockFirstValid, provider, country, "permille", None);
            r.actual = json!(range.map(|_| actual));
            r.matches = amount.map(|v| {
                range.is_some()
                    && i32::try_from((v * Money::from(1000)).trunc()).ok() == Some(actual)
            });
            r.gate(range.is_none(), "职业度区间未启用")
                .endpoint("collect_professionalism_modifiers")
        }
        ("development", "local_sailors") => {
            let naval = w.naval_rules();
            let active = !naval.ships.is_empty();
            scalar(
                PathKey,
                "naval_rules.sailors_per_development",
                province,
                "sailors/dev",
                active.then(|| Money::from(naval.sailors_per_development)),
            )
            .gate(!active, "无舰船规则")
            .endpoint("province_sailors")
        }
        ("at_peace_revolutionary", "yearly_revolutionary_zeal") => scalar(
            LayerBlockFirst,
            "revolution.peace_zeal",
            country,
            "points/year",
            w.revolution_enabled()
                .then(|| Money::new(w.peace_zeal_rate().0.into(), 3)),
        )
        .gate(!w.revolution_enabled(), "革命未启用")
        .endpoint("settle_zeal"),
        ("occupied", "local_monthly_devastation") => scalar(
            LayerBlockFirst,
            "land_rules.occupied_monthly",
            province,
            "points/month",
            land.occupied_monthly,
        )
        .endpoint("prepare_land_month"),
        ("under_siege", "local_monthly_devastation") => scalar(
            LayerBlockFirst,
            "land_rules.siege_monthly",
            province,
            "points/month",
            land.siege_monthly,
        )
        .endpoint("prepare_land_month"),
        ("inflation", "center_of_trade_upgrade_cost") => scalar(
            LayerBlockLast,
            "institution_rules.trade_center_inflation_cost",
            country,
            "ratio/point",
            Some(w.institution_rules().trade_center_inflation_cost),
        )
        .endpoint("贸易中心升级报价"),
        ("inflation", "trade_company_investment_cost") => company(
            scalar(
                LayerBlockLast,
                "trade_company_rules.investment_cost_per_inflation",
                country,
                "ratio/point",
                rate(t.investment_cost_per_inflation),
            )
            .endpoint("investment_price"),
        ),
        ("inflation", "missionary_maintenance_cost") => scalar(
            LayerBlockLast,
            "religion_rules.maintenance_per_inflation",
            country,
            "ratio/point",
            Some(r.maintenance_per_inflation),
        )
        .endpoint("传教维护费"),
        ("inflation", "great_project_upgrade_cost") => scalar(
            LayerBlockFirst,
            "construction_rules.great_project_cost_per_inflation",
            country,
            "ratio/point",
            Some(c.great_project_cost_per_inflation),
        )
        .endpoint("巨型工程升级报价"),
        ("bankruptcy", "great_project_upgrade_cost") => scalar(
            LayerBlockFirst,
            "construction_rules.bankrupt_great_project_cost",
            country,
            "ratio",
            Some(c.bankrupt_great_project_cost),
        )
        .endpoint("巨型工程升级报价"),
        ("provincial_tax_income", "local_great_project_upgrade_time") => scalar(
            LayerBlockFirst,
            "construction_rules.great_project_time_per_tax",
            province,
            "ratio/tax",
            Some(c.great_project_time_per_tax),
        )
        .endpoint("巨型工程工期"),
        ("inflation", "state_maintenance_modifier") => scalar(
            LayerBlockLast,
            "economy_rules.state_maintenance_per_inflation",
            country,
            "ratio/point",
            e.state_maintenance_per_inflation,
        )
        .endpoint("state_maintenance_breakdown"),
        ("mercantilism", "global_prov_trade_power_modifier") => scalar(
            PathBlockLast,
            "economy_rules.mercantilism_trade_power",
            country,
            "ratio/point",
            Some(e.mercantilism_trade_power),
        )
        .endpoint("省贸易力"),
        ("provincial_production_size", "trade_goods_size") => scalar(
            PathKey,
            "economy_rules.goods_produced_per_dev",
            province,
            "goods/dev",
            Some(e.goods_produced_per_dev),
        )
        .endpoint("province_goods_output"),
        ("development", "province_trade_power_value") => scalar(
            PathBlockLast,
            "economy_rules.trade_power_per_dev",
            province,
            "points/dev",
            e.trade_power_per_dev,
        )
        .endpoint("省贸易力"),
        ("coastal", "province_trade_power_modifier") => scalar(
            PathBlockLast,
            "economy_rules.coastal_trade_power_permille",
            province,
            "ratio",
            rate(e.coastal_trade_power_permille),
        )
        .endpoint("省贸易力"),
        ("coastal", "supply_limit_modifier") => scalar(
            LayerKey,
            "land_supply_rules.coastal_permille",
            province,
            "ratio",
            rate(s.coastal_permille),
        )
        .endpoint("补给上限"),
        ("non_coastal", "supply_limit_modifier") => scalar(
            LayerKey,
            "land_supply_rules.non_coastal_permille",
            province,
            "ratio",
            rate(s.non_coastal_permille),
        )
        .endpoint("补给上限"),
        ("development", "supply_limit_modifier") => scalar(
            LayerKey,
            "land_supply_rules.development_permille",
            province,
            "ratio/dev",
            rate(s.development_permille),
        )
        .endpoint("补给上限"),
        ("city", "allowed_num_of_manufactories") => scalar(
            LayerBlockLast,
            "construction_rules.city_manufactories",
            province,
            "slots",
            c.city_manufactories,
        )
        .endpoint("province_manufactory_capacity"),
        ("city", "allowed_num_of_buildings") => scalar(
            PathKey,
            "construction_rules.city_slots",
            province,
            "slots",
            Some(c.city_slots),
        )
        .endpoint("province_building_slot_capacity"),
        ("arctic", "allowed_num_of_buildings") => scalar(
            PathKey,
            "construction_rules.arctic_slots",
            province,
            "slots",
            Some(c.arctic_slots),
        )
        .endpoint("province_building_slot_capacity"),
        ("development", "allowed_num_of_buildings") => scalar(
            PathKey,
            "construction_rules.slots_per_development",
            province,
            "slots/dev",
            Some(c.slots_per_development),
        )
        .endpoint("province_building_slot_capacity"),
        ("development", "land_forcelimit") => scalar(
            PathKey,
            "military_rules.development_land_forcelimit",
            province,
            "units/dev",
            Some(m.development_land_forcelimit),
        )
        .endpoint("country_land_force_limit"),
        ("development", "naval_forcelimit") => scalar(
            PathKey,
            "military_rules.development_naval_forcelimit",
            province,
            "units/dev",
            Some(m.development_naval_forcelimit),
        )
        .endpoint("country_naval_force_limit"),
        ("all_nations", "land_forcelimit") => scalar(
            PathKey,
            "military_rules.base_land_forcelimit",
            country,
            "units",
            Some(m.base_land_forcelimit),
        )
        .endpoint("country_land_force_limit"),
        ("all_nations", "naval_forcelimit") => scalar(
            PathKey,
            "military_rules.base_naval_forcelimit",
            country,
            "units",
            Some(m.base_naval_forcelimit),
        )
        .endpoint("country_naval_force_limit"),
        ("provincial_tax_income", "regiment_recruit_speed") => scalar(
            PathKey,
            "military_rules.tax_recruitment_time",
            province,
            "ratio/tax",
            Some(m.tax_recruitment_time),
        )
        .endpoint("recruitment_terms"),
        ("land_forcelimit", "free_land_leader_pool") => scalar(
            PathKey,
            "officers.land_per_hundred",
            country,
            "count/100",
            Some(m.officers.land_per_hundred),
        )
        .endpoint("陆军将领上限"),
        ("naval_forcelimit", "free_navy_leader_pool") => scalar(
            PathKey,
            "officers.navy_per_hundred",
            country,
            "count/100",
            Some(m.officers.navy_per_hundred),
        )
        .endpoint("海军将领上限"),
        ("base_values", "merchants") => scalar(
            LayerKeyFirst,
            "economy_rules.base_merchants",
            country,
            "count",
            Some(Money::from(e.base_merchants)),
        )
        .endpoint("商人上限"),
        ("base_values", "vassal_income") => scalar(
            LayerKey,
            "economy_rules.base_vassal_tribute_permille",
            country,
            "ratio",
            rate(e.base_vassal_tribute_permille),
        )
        .endpoint("附庸贡金"),
        ("base_values", "global_manpower") => scalar(
            PathKey,
            "military_rules.manpower.base_capacity",
            country,
            "thousands",
            i64::try_from(m.manpower.base_capacity).ok().and_then(rate),
        )
        .endpoint("人力上限"),
        ("base_values", "num_accepted_cultures") => scalar(
            LayerKeyFirst,
            "culture_rules.base_max_accepted_cultures",
            country,
            "count",
            Some(Money::from(w.culture_rules().base_max_accepted_cultures)),
        )
        .endpoint("max_accepted_cultures"),
        ("base_values", "global_missionary_strength") => scalar(
            LayerKey,
            "religion_rules.base_strength_permille",
            country,
            "ratio",
            rate(r.base_strength_permille.into()),
        )
        .endpoint("传教强度"),
        ("base_values", "tolerance_own" | "tolerance_heretic" | "tolerance_heathen") => {
            let index = match k {
                "tolerance_own" => 0,
                "tolerance_heretic" => 1,
                _ => 2,
            };
            scalar(
                LayerKey,
                "religion_rules.base_tolerance",
                country,
                "points",
                points(r.base_tolerance[index]),
            )
            .endpoint("宗教容忍")
        }
        ("development", "local_missionary_strength") => scalar(
            LayerKey,
            "religion_rules.strength_penalty_per_dev",
            province,
            "ratio/dev",
            rate(-i64::from(r.strength_penalty_per_dev)),
        )
        .endpoint("传教强度"),
        ("tolerance" | "intolerance", "local_unrest") => scalar(
            LayerBlockLast,
            "religion_rules",
            province,
            "points/tolerance",
            Some(if b == "tolerance" {
                r.tolerance_unrest
            } else {
                r.intolerance_unrest
            }),
        )
        .endpoint("province_unrest_breakdown"),
        ("intolerance", "trade_goods_size_modifier") => scalar(
            LayerBlockLast,
            "religion_rules.intolerance_goods_permille",
            province,
            "ratio/tolerance",
            rate(r.intolerance_goods_permille),
        )
        .endpoint("province_goods_output"),
        ("intolerance", "local_tax_modifier") => scalar(
            LayerBlockLast,
            "religion_rules.intolerance_tax_permille",
            province,
            "ratio/tolerance",
            rate(r.intolerance_tax_permille),
        )
        .endpoint("省税"),
        ("inverse_religious_unity", "stability_cost_modifier") => scalar(
            LayerKey,
            "religion_rules.disunity_stability_permille",
            country,
            "ratio",
            rate(r.disunity_stability_permille.into()),
        )
        .endpoint("稳定度费用"),
        ("base_values", "max_absolutism") => scalar(
            LayerKeyFirst,
            "age_rules.base_max_absolutism",
            country,
            "points",
            points(w.age_rules().base_max_absolutism),
        )
        .endpoint("专制度上限"),
        ("base_values", "monthly_splendor") => scalar(
            LayerKeyFirst,
            "age_rules.base_monthly_splendor",
            country,
            "points/month",
            points(w.age_rules().base_monthly_splendor),
        )
        .endpoint("时代辉煌"),
        ("num_objectives_fullfilled", "monthly_splendor") => scalar(
            LayerKeyFirst,
            "age_rules.objective_monthly_splendor",
            country,
            "points/month",
            points(w.age_rules().objective_monthly_splendor),
        )
        .endpoint("时代辉煌"),
        ("cardinals_spread_institution", "institution_growth") => scalar(
            LayerBlockFirst,
            "papacy_rules.cardinals_institution_growth",
            province,
            "points",
            points(w.papacy_rules().cardinals_institution_growth),
        )
        .endpoint("思潮传播"),
        (
            "in_capital_state" | "territory_core" | "territory_non_core" | "colonial_core"
            | "in_trade_company" | "in_state",
            "local_governing_cost",
        ) => {
            let value = match b {
                "in_capital_state" => a.capital_permille,
                "territory_core" => a.territorial_core_permille,
                "territory_non_core" => a.territorial_non_core_permille,
                "colonial_core" => a.colonial_core_permille,
                "in_state" => a.state_permille,
                _ => a.company_permille,
            };
            scalar(
                LayerBlockFirst,
                "administration_rules",
                province,
                "ratio",
                rate(value),
            )
            .endpoint("省治理成本")
        }
        (
            "merchant_republic_mechanics_modifier",
            "state_governing_cost" | "trade_company_governing_cost",
        ) => scalar(
            LayerBlockFirst,
            "administration_rules",
            country,
            "ratio",
            rate(if k == "state_governing_cost" {
                a.merchant_state_permille
            } else {
                a.merchant_company_permille
            }),
        )
        .endpoint("省治理成本"),
        ("expand_administation_modifier", "governing_capacity") => scalar(
            LayerBlockFirst,
            "administration_rules.expand_capacity",
            country,
            "points",
            Some(a.expand_capacity),
        )
        .endpoint("扩建行政机构"),
        ("expand_administation_modifier", "expand_administration_cost") => scalar(
            LayerBlockFirst,
            "administration_rules.expand_cost_permille",
            country,
            "ratio",
            rate(a.expand_cost_permille),
        )
        .endpoint("扩建行政机构"),
        ("local_autonomy_multiplicative" | "local_autonomy_trade_company_multiplicative", _) => {
            let company_curve = b == "local_autonomy_trade_company_multiplicative";
            let curve = if company_curve {
                &t.company
            } else {
                &t.ordinary
            };
            let value = match k {
                "local_tax_modifier" => curve.tax,
                "local_production_efficiency" => curve.production,
                "local_manpower_modifier" => curve.manpower,
                "local_sailors_modifier" => curve.sailors,
                "province_trade_power_modifier" => curve.trade_power,
                "land_forcelimit_modifier" => curve.land_limit,
                "naval_forcelimit_modifier" => curve.naval_limit,
                _ => return None,
            };
            scalar(
                LayerBlockFirst,
                "AutonomyCurve",
                province,
                "ratio",
                rate(value),
            )
            .gate(company_curve && !t.enabled, "贸易公司未启用")
            .endpoint("地方自治缩放")
        }
        ("left_trade_company", "trade_goods_size_modifier") => company(
            scalar(
                LayerBlockFirst,
                "trade_company_rules.left_permille",
                province,
                "ratio",
                rate(t.left_permille),
            )
            .endpoint("商品产出"),
        ),
        ("trade_company_bonus", "trade_goods_size_modifier") => company(
            scalar(
                LayerBlockFirst,
                "trade_company_rules.bonus_permille",
                province,
                "ratio",
                rate(t.bonus_permille),
            )
            .endpoint("商品产出"),
        ),
        ("trade_company_strong", "merchants") => company(
            scalar(
                LayerBlockFirst,
                "trade_company_rules.strong_merchants",
                country,
                "count",
                Some(t.strong_merchants),
            )
            .endpoint("商人上限"),
        ),
        ("drilling_armies", "yearly_army_professionalism") => drill(
            scalar(
                PathBlockFirstValid,
                "guard_rules.annual_ppm",
                "Army",
                "ratio/year",
                Some(Money::new(g.annual_ppm.into(), 6)),
            )
            .endpoint("settle_army_drill"),
        ),
        ("army_drill_modifier", "movement_speed") => drill(
            scalar(
                PathBlockFirstValid,
                "guard_rules.movement",
                "Army",
                "ratio",
                Some(g.movement),
            )
            .endpoint("army_march_speed"),
        ),
        ("revolutionary_guard_regiment", "drill_gain_modifier" | "drill_decay_modifier") => guard(
            scalar(
                PathBlockFirstValid,
                "guard_rules",
                "Regiment",
                "ratio",
                rate(
                    if k == "drill_gain_modifier" {
                        g.guard_gain
                    } else {
                        g.guard_decay
                    }
                    .into(),
                ),
            )
            .endpoint("settle_army_drill"),
        ),
        ("high_army_professionalism", "drill_decay_modifier") => drill(
            scalar(
                PathBlockFirstValid,
                "guard_rules.professional_decay",
                country,
                "ratio",
                rate(g.professional_decay.into()),
            )
            .endpoint("settle_army_drill"),
        ),
        (_, "fire_damage" | "shock_damage" | "fire_damage_received" | "shock_damage_received") => {
            let received = k.ends_with("_received");
            let phase = usize::from(k.starts_with("shock"));
            let values = match (b, received) {
                ("high_army_professionalism", false) => g.professional_dealt,
                ("regiment_drill_modifier", false) => g.full_dealt,
                ("regiment_drill_modifier", true) => g.full_received,
                ("revolutionary_guard_regiment", true) => g.guard_received,
                _ => return None,
            };
            let reader = scalar(
                PathBlockFirstValid,
                "guard_rules",
                if b == "high_army_professionalism" {
                    country
                } else {
                    "Regiment"
                },
                "ratio",
                rate(values[phase]),
            )
            .endpoint("战斗阶段伤害");
            if b == "revolutionary_guard_regiment" {
                guard(reader)
            } else {
                drill(reader)
            }
        }
        _ => return None,
    })
}
