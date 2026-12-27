// SPDX-License-Identifier: GPL-3.0-only

//! 面向 Binder 的只读投影，金额、进度和操作状态均在 Rust 侧整理。

use augustus_core::{
    GameDate, MAX_AUTONOMY_MILLI, ModifierKey, Money, MonthlyBudget, NON_CORE_AUTONOMY_MILLI,
    ProvinceKind, World,
};
use godot::prelude::*;

use crate::info::{money, number, signed_money, text};

pub(crate) fn country_economy_info(world: &World, tag: &str, date: GameDate) -> VarDictionary {
    world
        .forecast_country_monthly_budget(tag, date)
        .map_or_else(VarDictionary::new, |budget| {
            country_economy_with_budget(world, tag, date, &budget)
        })
}

pub(crate) fn country_economy_with_budget(
    world: &World,
    tag: &str,
    date: GameDate,
    budget: &MonthlyBudget,
) -> VarDictionary {
    let mut info = VarDictionary::new();
    let Some(country) = world.country(tag) else {
        return info;
    };
    let finances = &country.finances;
    let treasury = finances.treasury();
    let max_loans = world.country_loan_limit(tag).expect("known country");
    let bankrupt = finances.bankrupt_until().is_some_and(|until| date < until);
    let rules = world.economy_rules();
    for (key, amount) in [
        ("treasury", treasury),
        ("monthly_tax", budget.tax),
        ("monthly_production", budget.production),
        ("monthly_trade", budget.trade),
        ("vassal_income", budget.vassal_income),
        ("vassal_fee", budget.vassal_fee),
        ("total_income", budget.total_income()),
        ("colony_maintenance", budget.colony_maintenance),
        ("missionary_maintenance", budget.missionary_maintenance),
        ("base_army_maintenance", budget.base_army_maintenance),
        ("excess_army_maintenance", budget.excess_army_maintenance),
        (
            "army_maintenance",
            budget.army_maintenance + budget.army_reinforcement,
        ),
        ("army_reinforcement", budget.army_reinforcement),
        ("naval_maintenance", budget.naval_maintenance),
        ("fort_maintenance", budget.fort_maintenance),
        ("state_maintenance", budget.state_maintenance),
        ("advisor_salaries", budget.advisor_salaries),
        ("loan_interest", budget.loan_interest),
        ("total_expense", budget.total_expense()),
    ] {
        money(&mut info, key, Some(amount));
    }
    crate::info::last_state_maintenance(&mut info, finances.last_settlement());
    if let Some(next) = date.checked_add_months(1) {
        info.set(
            "maintenance_month",
            format!("{}.{}", next.year(), next.month()).as_str(),
        );
    }
    if let Some(bill) = world.state_maintenance_breakdown(tag) {
        let mut breakdown = VarDictionary::new();
        for (key, amount) in [
            ("base", bill.base),
            ("distance", bill.distance),
            ("continent", bill.continent),
            ("culture", bill.culture),
            ("capital_state", bill.capital_state),
            ("modifiers", bill.modifiers),
            ("inflation", bill.inflation),
        ] {
            if !amount.is_zero() {
                breakdown.set(key, format!("{:+}", amount.normalize()).as_str());
            }
        }
        info.set("state_maintenance_parts", &breakdown);
    }
    for (key, percentage) in income_percentages(world, tag) {
        info.set(key, percentage.as_str());
    }
    let inflation = finances.inflation.to_string().parse::<f64>().unwrap_or(0.0);
    info.set("inflation", format!("{inflation:.1}%").as_str());
    info.set("inflation_value", inflation);
    signed_money(&mut info, "monthly_balance", budget.balance());
    info.set("treasury_negative", treasury < Money::ZERO);
    info.set("in_deficit", budget.balance() < Money::ZERO);
    number(
        &mut info,
        "army_maintenance_permille",
        Some(finances.army_maintenance_permille().into()),
    );
    money(&mut info, "loan_size", world.country_loan_size(tag));
    number(&mut info, "max_loans", Some(max_loans.into()));
    info.set(
        "can_take_loan",
        !bankrupt
            && finances.loans().len() < max_loans as usize
            && date.checked_add_months(rules.loan_months).is_some(),
    );
    info.set(
        "can_declare_bankruptcy",
        !bankrupt
            && !finances.loans().is_empty()
            && rules
                .bankruptcy_years
                .checked_mul(12)
                .and_then(|months| date.checked_add_months(months))
                .is_some(),
    );
    let mut loans = Array::<VarDictionary>::new();
    info.set("loans_count", finances.loans().len() as i64);
    for loan in finances.loans() {
        let mut row = VarDictionary::new();
        number(&mut row, "id", Some(loan.id.into()));
        money(&mut row, "principal", Some(loan.principal));
        row.set(
            "interest_rate_text",
            percent(loan.annual_interest_permille, 1).as_str(),
        );
        row.set("due_date", loan.due_on.to_string().as_str());
        row.set("can_repay", treasury >= loan.principal);
        loans.push(&row);
    }
    info.set("loans", &loans);
    info
}

/// 五行显示国家修正；附庸提示另给基础和实际分成。
pub(crate) fn income_percentages(world: &World, tag: &str) -> [(&'static str, String); 7] {
    let ratio = |key| {
        Money::new(
            world
                .country_modifier_breakdown(tag, key)
                .expect("known country")
                .permille_total,
            3,
        )
    };
    [
        (
            "tax_modifier_percent",
            ratio(ModifierKey::GlobalTaxModifier),
        ),
        (
            "production_modifier_percent",
            ratio(ModifierKey::ProductionEfficiency),
        ),
        (
            "trade_modifier_percent",
            ratio(ModifierKey::TradeEfficiency),
        ),
        ("tariff_modifier_percent", ratio(ModifierKey::GlobalTariffs)),
        ("vassal_modifier_percent", ratio(ModifierKey::VassalIncome)),
        (
            "vassal_tribute_base_percent",
            Money::new(world.economy_rules().base_vassal_tribute_permille, 3),
        ),
        (
            "vassal_tribute_percent",
            world.vassal_tribute_rate(tag).expect("known country"),
        ),
    ]
    .map(|(key, ratio)| (key, format!("{:.1}%", ratio * Money::from(100))))
}

pub(crate) fn country_politics_info(world: &World, tag: &str, date: GameDate) -> VarDictionary {
    let mut info = VarDictionary::new();
    let Some(country) = world.country(tag) else {
        return info;
    };
    let rules = world.politics_rules();
    let power = &country.monarch_power;
    let ruler = country.monarch.as_ref();
    for (key, gain_key, skill_key, amount, skill) in [
        (
            "adm",
            "adm_gain",
            "ruler_adm",
            power.adm,
            ruler.map(|r| r.adm),
        ),
        (
            "dip",
            "dip_gain",
            "ruler_dip",
            power.dip,
            ruler.map(|r| r.dip),
        ),
        (
            "mil",
            "mil_gain",
            "ruler_mil",
            power.mil,
            ruler.map(|r| r.mil),
        ),
    ] {
        number(&mut info, key, Some(amount.into()));
        number(&mut info, skill_key, skill.map(u64::from));
        let gain = rules
            .base_monthly_power
            .saturating_add(skill.unwrap_or(rules.fallback_ruler_skill));
        number(&mut info, gain_key, Some(gain.into()));
    }
    number(&mut info, "power_cap", Some(power.cap.into()));
    text(&mut info, "ruler_name", ruler.map(|r| r.name.as_str()));
    info.set("stability", i64::from(country.stability));
    let boost_cost = world.quote_stability(tag).ok();
    number(&mut info, "boost_stability_cost", boost_cost.map(u64::from));
    info.set(
        "can_boost_stability",
        boost_cost.is_some_and(|cost| power.adm >= cost),
    );
    if let Some((capacity, used)) = world.missionaries(tag) {
        info.set("missionary_capacity", i64::from(capacity));
        info.set("missionary_used", used as i64);
    }
    if let Some(unity) = world.religious_unity_permille(tag) {
        info.set("religious_unity_permille", i64::from(unity));
    }
    let overextension = world
        .country_overextension_permille(tag)
        .expect("known country");
    number(
        &mut info,
        "overextension_permille",
        Some(overextension.into()),
    );
    info.set("overextension_text", percent(overextension, 1).as_str());
    let bankruptcy = country
        .finances
        .bankrupt_until()
        .filter(|&until| date < until);
    info.set("bankrupt", bankruptcy.is_some());
    text(
        &mut info,
        "bankrupt_until",
        bankruptcy.map(|until| until.to_string()).as_deref(),
    );
    info
}

pub(crate) fn province_politics_info(
    info: &mut VarDictionary,
    world: &World,
    id: u32,
    player: Option<&str>,
    date: GameDate,
) {
    let Some(province) = world
        .province(id)
        .filter(|province| province.kind == ProvinceKind::Land)
    else {
        return;
    };
    let rules = world.economy_rules();
    let owner = world.province_owner(id);
    let is_core = owner.is_some_and(|owner| province.cores.contains(owner.tag()));
    let player_controls = player.is_some_and(|tag| {
        province.owner.as_deref() == Some(tag) && province.controller.as_deref() == Some(tag)
    });
    let quote = owner.and_then(|owner| world.quote_coring(owner.tag(), id, date).ok());
    let project = province.coring.as_ref();
    let autonomy = world
        .province_effective_autonomy_milli(id)
        .expect("land province");
    let cooldown = province
        .autonomy_changed_until
        .filter(|&until| date < until);
    let politics = world.politics_rules();
    let can_change_autonomy = player_controls
        && owner.is_some_and(|owner| owner.capital != Some(id))
        && cooldown.is_none()
        && politics.autonomy_step_milli > 0
        && politics
            .autonomy_cooldown_years
            .checked_mul(12)
            .and_then(|months| date.checked_add_months(months))
            .is_some();
    let autonomy_floor = if is_core { 0 } else { NON_CORE_AUTONOMY_MILLI };
    let fort_levels: u32 = province
        .buildings
        .iter()
        .map(|building| world.building_definitions()[building].fort_level)
        .sum();
    let fort_ratio = if province.fort_mothballed {
        Money::new(i64::from(rules.mothballed_fort_ratio_permille), 3)
    } else {
        Money::ONE
    };
    money(
        info,
        "monthly_production",
        world.province_monthly_production(id),
    );
    money(
        info,
        "trade_good_price",
        province
            .trade_good
            .as_deref()
            .map(|good| rules.trade_good_price(good)),
    );
    info.set("is_core", is_core);
    info.set(
        "can_core",
        player_controls
            && quote
                .as_ref()
                .zip(owner)
                .is_some_and(|(quote, owner)| owner.monarch_power.adm >= quote.paid_adm),
    );
    number(
        info,
        "coring_cost",
        project
            .or(quote.as_ref())
            .map(|project| u64::from(project.paid_adm)),
    );
    number(
        info,
        "coring_progress_permille",
        project.map(|project| project.task.progress(date).progress_permille.into()),
    );
    text(
        info,
        "coring_completes_on",
        project
            .map(|project| project.task.completes_on.to_string())
            .as_deref(),
    );
    info.set("local_autonomy_text", percent(autonomy, 3).as_str());
    number(info, "local_autonomy_milli", Some(autonomy.into()));
    info.set(
        "can_raise_autonomy",
        can_change_autonomy && autonomy < MAX_AUTONOMY_MILLI,
    );
    info.set(
        "can_lower_autonomy",
        can_change_autonomy && autonomy > autonomy_floor,
    );
    text(
        info,
        "autonomy_cooldown_until",
        cooldown.map(|until| until.to_string()).as_deref(),
    );
    money(
        info,
        "fort_monthly_maintenance",
        Some(Money::from(fort_levels) * rules.fort_maintenance_per_level * fort_ratio),
    );
    info.set(
        "can_toggle_fort_mothball",
        player_controls && fort_levels > 0,
    );
}

fn percent(value: u32, scale: u32) -> String {
    format!("{}%", Money::new(i64::from(value), scale).normalize())
}
