// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    AcceptanceFactor, DiplomatTask, DiplomaticAction, GameDate, ModifierBreakdown, ModifierKey,
    ModifierSource, ModifierValue, Money, OpinionModifierKind, World,
};
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

type Localise<'a> = &'a dyn Fn(&str) -> Option<&'a str>;

pub(crate) struct Tooltip {
    text: String,
    delayed_text: String,
    scope: Option<String>,
}

struct Text<'a> {
    lines: Vec<String>,
    loc: Localise<'a>,
}

impl<'a> Text<'a> {
    fn new(loc: Localise<'a>) -> Self {
        Self {
            lines: Vec::new(),
            loc,
        }
    }

    fn raw(&self, key: &str, variables: &[(&str, &str)]) -> Option<String> {
        let mut text = (self.loc)(key)?.to_owned();
        for (placeholder, value) in variables {
            text = text.replace(placeholder, value);
        }
        Some(text.replace("§W", "§!"))
    }

    fn add(&mut self, key: &str, variables: &[(&str, &str)]) {
        if let Some(text) = self.raw(key, variables) {
            self.lines.push(text.trim().into());
        }
    }

    fn value(&mut self, key: &str, value: &str) {
        if let Some(label) = (self.loc)(key) {
            self.lines
                .push(format!("{}: {value}", label.trim_end_matches(':')));
        }
    }

    fn breakdown(&mut self, key: &str, breakdown: ModifierBreakdown) {
        let lower_is_better = matches!(
            breakdown.key,
            Some(
                ModifierKey::GlobalUnrest
                    | ModifierKey::LocalUnrest
                    | ModifierKey::InterestRate
                    | ModifierKey::CoreCreationCost
                    | ModifierKey::FortMaintenanceModifier
                    | ModifierKey::MonthlyAutonomyChange
            )
        );
        if !breakdown.entries.is_empty() && !key.is_empty() {
            self.add(key, &[]);
        }
        for entry in breakdown.entries {
            let (source, level) = match entry.source {
                ModifierSource::BaseRule => ("base_values".into(), String::new()),
                ModifierSource::Building { id }
                | ModifierSource::NationalTraditions { id }
                | ModifierSource::NationalAmbition { id }
                | ModifierSource::IdeaGroupBonus { id }
                | ModifierSource::GovernmentReform { id }
                | ModifierSource::Religion { id } => (id, String::new()),
                ModifierSource::Idea { idea, .. } | ModifierSource::NationalIdea { idea, .. } => {
                    (idea, String::new())
                }
                ModifierSource::Stability { level } => ("stability".into(), format!(" {level:+}")),
                ModifierSource::Technology { branch, level } => (
                    ["adm_tech", "dip_tech", "mil_tech"][branch].into(),
                    format!(" {level}"),
                ),
                ModifierSource::LocalAutonomy { permille } => (
                    "local_autonomy".into(),
                    format!(" {}%", Money::new(i64::from(permille), 1)),
                ),
                ModifierSource::Overextension { permille } => (
                    "GOVSC_OVEREXTENSION".into(),
                    format!(" {}%", Money::new(i64::from(permille), 1)),
                ),
                ModifierSource::NonCorePenalty => ("non_core".into(), String::new()),
                ModifierSource::AutonomyChange => ("LOCAL_AUTONOMY_MOD".into(), String::new()),
                ModifierSource::ArmyMaintenance { permille } => (
                    "EXPENSEAM".into(),
                    format!(" {}%", Money::new(i64::from(permille), 1)),
                ),
                ModifierSource::Bankruptcy => ("bankruptcy".into(), String::new()),
                ModifierSource::Monument { province } => {
                    ("GREAT_PROJECT_OUTLINER".into(), format!(" {province}"))
                }
                ModifierSource::PeaceStatus => ("IS_ATPEACE".into(), String::new()),
                ModifierSource::CulturalDifference => ("culture".into(), String::new()),
                ModifierSource::ReligiousIntolerance => ("intolerance".into(), String::new()),
                ModifierSource::WarStatus => ("IS_ATWAR".into(), String::new()),
            };
            let Some(source) = (self.loc)(&source) else {
                continue;
            };
            let (value, formatted) = match entry.value {
                ModifierValue::Flat(value) => (value, format!("{value:+.3}")),
                ModifierValue::Permille(value) => {
                    (Money::from(value), format!("{:+}%", Money::new(value, 1)))
                }
            };
            let benefit = if lower_is_better { -value } else { value };
            self.lines.push(format!(
                "  {}{level}: {}",
                source.trim_end_matches(':'),
                colored(benefit, &formatted)
            ));
        }
    }

    fn done(self, scope: Option<String>) -> Tooltip {
        Tooltip {
            text: self.lines.join("\n"),
            delayed_text: String::new(),
            scope,
        }
    }
}

fn colored(value: Money, formatted: &str) -> String {
    let color = if value > Money::ZERO {
        'G'
    } else if value < Money::ZERO {
        'R'
    } else {
        'Y'
    };
    format!("§{color}{formatted}§!")
}

fn cash(value: Money) -> String {
    format!("{}¤", colored(value, &format!("{value:+.2}")))
}

pub(crate) fn get_tooltip(
    id: &str,
    opening: &OpeningWorld,
    country: Option<&str>,
    province: Option<u32>,
    observer: Option<&str>,
    date: GameDate,
) -> Option<Tooltip> {
    let loc = |key: &str| opening.loaded_text(key);
    let text = Text::new(&loc);
    let world = opening.state();
    if id.starts_with("finance.") {
        finance_tooltip(text, id, world, country?, date)
    } else if id.starts_with("diplomacy.") {
        diplomacy_tooltip(
            text,
            id,
            world,
            country?,
            observer.or(country)?,
            date,
            &|tag| opening.display_name(tag),
        )
    } else if id.starts_with("country.") {
        country_tooltip(text, id, world, country?)
    } else if id.starts_with("province.") {
        province_tooltip(text, id, opening, province?, date)
    } else {
        None
    }
}

fn diplomacy_tooltip(
    mut text: Text<'_>,
    id: &str,
    world: &World,
    target: &str,
    observer: &str,
    date: GameDate,
    name: &dyn Fn(&str) -> String,
) -> Option<Tooltip> {
    let target_country = world.country(target)?;
    let diplomacy = world.diplomacy();
    let loc = text.loc;
    let label = |key: &str, fallback: &str| loc(key).unwrap_or(fallback).to_owned();
    let mut value = |source: &str, amount: Money| {
        text.lines.push(format!(
            "{source}: {}",
            colored(amount, &format!("{amount:+.3}"))
        ));
    };
    match id {
        "diplomacy.opinion" => {
            let observer_country = world.country(observer)?;
            let score = Money::new(i64::from(world.opinion_milli(observer, target)?), 3);
            value(&format!("{} → {}", name(observer), name(target)), score);
            if observer_country.religion.is_some() && target_country.religion.is_some() {
                if observer_country.religion == target_country.religion {
                    value(&label("same_religion", "同宗教"), Money::new(25, 0));
                } else {
                    value(&label("different_religion", "不同宗教"), Money::new(-10, 0));
                }
            }
            if diplomacy.allied(observer, target) {
                value(&label("ALLIANCE", "同盟"), Money::new(50, 0));
            }
            if diplomacy.subject_pair(observer, target) {
                value(&label("SUBJECT", "附庸关系"), Money::new(50, 0));
            }
            if world.at_war(observer, target) {
                value(&label("IS_ATWAR", "交战中"), Money::new(-200, 0));
            }
            for modifier in diplomacy.opinion_modifiers(observer, target) {
                let source = match modifier.kind {
                    OpinionModifierKind::ImprovedRelations => {
                        label("improved_relation", "改善关系")
                    }
                    OpinionModifierKind::DishonoredCall => label("dishonored_alliance", "拒绝参战"),
                    OpinionModifierKind::Insulted => label("insulted", "受到侮辱"),
                    OpinionModifierKind::ScornfullyInsulted => {
                        label("scornfully_insulted", "受到轻蔑侮辱")
                    }
                    OpinionModifierKind::AggressiveExpansion => {
                        label("aggressive_expansion", "侵略扩张")
                    }
                };
                value(&source, Money::new(i64::from(modifier.value_milli), 3));
            }
        }
        "diplomacy.acceptance" => {
            world.country(observer)?;
            let quote = world.quote_diplomatic_action(
                observer,
                target,
                DiplomaticAction::OfferAlliance,
                date,
            );
            let outcome = if quote.accepted { "接受" } else { "拒绝" };
            value(&format!("外交接受度 · {outcome}"), Money::from(quote.score));
            for reason in quote.reasons {
                let source = match reason.factor {
                    AcceptanceFactor::Base => label("base_values", "基础值"),
                    AcceptanceFactor::Opinion => label("OPINION", "好感度"),
                    AcceptanceFactor::SameReligion => label("same_religion", "同宗教"),
                    AcceptanceFactor::ExistingAlliances => label("ALLIANCE", "现有同盟"),
                    AcceptanceFactor::TargetAtWar | AcceptanceFactor::AtWar => {
                        label("IS_ATWAR", "交战中")
                    }
                    AcceptanceFactor::RelativeArmyStrength => "相对陆军实力".to_owned(),
                    AcceptanceFactor::AlliedOrSubject => "同盟或附庸关系".to_owned(),
                };
                value(&source, Money::from(reason.score));
            }
            if !quote.allowed {
                text.lines.push("当前不能提出结盟。".to_owned());
            }
        }
        "diplomacy.ae" => {
            world.country(observer)?;
            let ae = diplomacy.aggressive_expansion_milli(observer, target);
            let heading = label("aggressive_expansion", "侵略扩张");
            value(
                &format!("{heading} · {} → {}", name(observer), name(target)),
                Money::new(-i64::from(ae), 3),
            );
            text.lines.push(if ae >= 50_000 {
                "侵略扩张已达到包围网风险阈值。".to_owned()
            } else {
                "侵略扩张尚未达到包围网风险阈值。".to_owned()
            });
            if let Some(members) = diplomacy.coalition_members(target) {
                text.lines
                    .push(format!("当前包围网成员：{}", members.len()));
            }
        }
        "diplomacy.diplomats" => {
            let pool = diplomacy.diplomat_pool(target);
            let available = pool.tasks().iter().filter(|task| {
                matches!(task, DiplomatTask::Idle)
                    || matches!(task, DiplomatTask::Returning { arrives_on } if *arrives_on <= date)
            }).count();
            text.lines
                .push(format!("可用外交官：{available} / {}", pool.tasks().len()));
            for task in pool.tasks() {
                let line = match task {
                    DiplomatTask::Idle => "空闲".to_owned(),
                    DiplomatTask::Returning { arrives_on } if *arrives_on <= date => {
                        "空闲".to_owned()
                    }
                    DiplomatTask::Returning { arrives_on } => format!("返程，{arrives_on} 抵达"),
                    DiplomatTask::ImprovingRelations { target } => {
                        format!("改善与 {} 的关系", name(target))
                    }
                    DiplomatTask::FabricatingClaim {
                        target_country,
                        completes_on,
                        ..
                    } => {
                        format!("对 {} 制造宣称，{completes_on} 完成", name(target_country))
                    }
                };
                text.lines.push(line);
            }
        }
        _ => return None,
    }
    Some(text.done(Some(format!("country:{target}"))))
}

fn finance_tooltip(
    mut text: Text,
    id: &str,
    world: &World,
    tag: &str,
    date: GameDate,
) -> Option<Tooltip> {
    let finances = &world.country(tag)?.finances;
    let scope = Some(format!("country:{tag}"));
    if id == "finance.treasury" {
        let amount = format!("{:.2}", finances.treasury());
        let have = text
            .raw("YOU_HAVE_CASH", &[("$CURRENT$", &amount)])
            .unwrap_or_default();
        let mut details = Text::new(text.loc);
        if let Some(last) = finances.last_settlement() {
            text.add(
                "CASH_IRO",
                &[
                    ("$YOU_HAVE$", &have),
                    ("$MONTHLY$", &format!("{:+.2}", last.balance())),
                ],
            );
            details.add("CASH_DRO", &[]);
            for (key, value) in [
                ("INCOMETAX", last.tax),
                ("INCOMEPROD", last.production),
                ("INCOMEVASSAL", last.vassal_income),
                ("EXPENSEAM", -last.army_maintenance),
                ("MODIFIER_REINFORCE_COST", -last.army_reinforcement),
                ("EXPENSEFORTM", -last.fort_maintenance),
                ("EXPENSEINTEREST", -last.loan_interest),
                ("EXPENSEDIPLOMATIC", -last.vassal_fee),
            ] {
                if !value.is_zero() {
                    details.value(key, &cash(value));
                }
            }
        } else {
            if let Some(heading) = (text.loc)("CASH_IRO").and_then(|source| source.lines().next()) {
                text.lines.push(heading.to_owned());
            }
            text.lines.push(have);
            if let Some(description) = details.raw("CASH_DRO", &[]) {
                details.lines.push(
                    description
                        .split("\n\n")
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .into(),
                );
            }
        }
        let mut tooltip = text.done(scope);
        tooltip.delayed_text = details.lines.join("\n");
        return Some(tooltip);
    }
    let bankrupt_until = finances.bankrupt_until().filter(|&until| date < until);
    match id {
        "finance.balance" => {
            let budget = world.forecast_country_monthly_budget(tag, date)?;
            text.add("CV_BALANCE", &[("$VAL$", &cash(budget.balance()))]);
            for (key, value) in [
                ("INCOMETAX", budget.tax),
                ("INCOMEPROD", budget.production),
                ("INCOMEVASSAL", budget.vassal_income),
                ("EXPENSEAM", -budget.army_maintenance),
                ("MODIFIER_REINFORCE_COST", -budget.army_reinforcement),
                ("EXPENSEFORTM", -budget.fort_maintenance),
                ("EXPENSEINTEREST", -budget.loan_interest),
                ("EXPENSEDIPLOMATIC", -budget.vassal_fee),
            ] {
                text.value(key, &cash(value));
            }
            text.breakdown(
                "GLOBAL_TAX_MODIFIER",
                world.country_modifier_breakdown(tag, ModifierKey::GlobalTaxModifier)?,
            );
            text.breakdown(
                "PRODUCTION_EFFICIENCY",
                world.country_modifier_breakdown(tag, ModifierKey::ProductionEfficiency)?,
            );
        }
        "finance.income" | "finance.expenses" => {
            let budget = world.forecast_country_monthly_budget(tag, date)?;
            let (key, value) = if id == "finance.income" {
                ("CV_INCOMES_TOTAL_DESC", budget.total_income())
            } else {
                ("CV_EXPENSES_TOTAL_DESC", budget.total_expense())
            };
            text.add(key, &[("$VAL$", &format!("{value:.2}¤"))]);
        }
        "finance.loan" => {
            text.add(
                "CV_TAKE_LOAN",
                &[("$AMOUNT$", &format!("{:.2}", world.country_loan_size(tag)?))],
            );
            text.value(
                "INCOMELOAN",
                &format!(
                    "{} / {}",
                    finances.loans().len(),
                    world.country_loan_limit(tag)?
                ),
            );
            text.add(
                "TIME_MONTHS",
                &[(
                    "$MONTHS|Y$",
                    &format!("§Y{}§!", world.economy_rules().loan_months),
                )],
            );
            text.breakdown(
                "LOAN_INTEREST_DESCRIPTION",
                world.country_modifier_breakdown(tag, ModifierKey::InterestRate)?,
            );
        }
        "finance.repay_loan" => {
            text.add(
                "CV_REPAY_LOAN_TITLE",
                &[("$VAL$", &finances.loans().len().to_string())],
            );
            text.add(
                if finances.loans().is_empty() {
                    "CV_ECONOMY_LOAN_NOREPAY_BUTTON_DESC"
                } else {
                    "CV_ECONOMY_LOAN_REPAY_BUTTON_DESC"
                },
                &[],
            );
        }
        "finance.bankruptcy" => {
            text.add("DOMESTIC_GO_BANKRUPT", &[]);
            if let Some(until) = bankrupt_until {
                text.add("BANKRUPT_UNTIL", &[("$DATE$", &until.to_string())]);
                text.breakdown(
                    "LAND_MORALE",
                    world.country_modifier_breakdown(tag, ModifierKey::LandMoraleModifier)?,
                );
            } else {
                text.add(
                    if finances.loans().is_empty() {
                        "VOLUNTEER_BANKRUPT_NO_LOANS"
                    } else {
                        "VOLUNTEER_BANKRUPT"
                    },
                    &[],
                );
            }
        }
        _ => return None,
    }
    Some(text.done(scope))
}

fn country_tooltip(mut text: Text, id: &str, world: &World, tag: &str) -> Option<Tooltip> {
    let country = world.country(tag)?;
    match id {
        "country.manpower" => {
            let summary = world.country_manpower(tag)?;
            if let Some(body) = text.raw(
                "MANPOWER_IRO",
                &[
                    ("$MAX$", &summary.capacity.to_string()),
                    ("$YEARLY$", &summary.monthly_recovery.to_string()),
                ],
            ) {
                text.lines.push(
                    body.lines()
                        .take_while(|line| !line.contains("$NEED$") && !line.contains("$USED$"))
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
            text.breakdown(
                "MANPOWER_SPEED_TT",
                world.country_modifier_breakdown(tag, ModifierKey::GlobalManpowerModifier)?,
            );
        }
        "country.stability" | "country.boost_stability" => {
            let power = &country.monarch_power;
            text.add(
                "STABILITY_VAL",
                &[(
                    "$VAL|0+=$",
                    &colored(
                        Money::from(i64::from(country.stability)),
                        &format!("{:+}", country.stability),
                    ),
                )],
            );
            if id == "country.boost_stability" {
                if let Ok(cost) = world.quote_stability(tag) {
                    text.add(
                        if power.adm < cost {
                            "STABILITY_BOOST_NOPOWER"
                        } else {
                            "STABILITY_BOOST_SPEND"
                        },
                        &[
                            ("$POWER_COST$", &cost.to_string()),
                            ("$POWER_AVAILABLE$", &power.adm.to_string()),
                        ],
                    );
                } else {
                    text.add("STABILITY_BOOST_MAXED", &[]);
                }
            } else {
                text.add("STAB_DRO", &[]);
            }
            text.add("STAB_CURRENT_EFFECTS", &[]);
            text.breakdown(
                "GLOBAL_TAX_MODIFIER",
                world.country_modifier_breakdown(tag, ModifierKey::GlobalTaxModifier)?,
            );
            text.breakdown(
                "BASE_UNREST",
                world.country_modifier_breakdown(tag, ModifierKey::GlobalUnrest)?,
            );
        }
        "country.power.adm" | "country.power.dip" | "country.power.mil" => {
            let power = &country.monarch_power;
            let ruler = country.monarch.as_ref();
            let (name, points, skill, icon) = match id {
                "country.power.adm" => ("ADM_POWER", power.adm, ruler.map(|r| r.adm), "£adm£"),
                "country.power.dip" => ("DIP_POWER", power.dip, ruler.map(|r| r.dip), "£dip£"),
                _ => ("MIL_POWER", power.mil, ruler.map(|r| r.mil), "£mil£"),
            };
            let rules = world.politics_rules();
            let base = rules.base_monthly_power;
            let skill = skill.unwrap_or(rules.fallback_ruler_skill);
            text.value(name, &format!("§Y{points}§! / {} {icon}", power.cap));
            let reason = format!(
                "{}: §G+{base}§!\n{icon}: §G+{skill}§!",
                (text.loc)("base_values").unwrap_or_default()
            );
            text.add(
                "AND_MONTHLY_THE_FOLLOWING",
                &[
                    ("$VAL|Y1$", &format!("§G+{}§!", base.saturating_add(skill))),
                    ("$DESC$", &reason),
                ],
            );
        }
        _ => return None,
    }
    Some(text.done(Some(format!("country:{tag}"))))
}

fn province_tooltip(
    mut text: Text,
    id: &str,
    opening: &OpeningWorld,
    province_id: u32,
    date: GameDate,
) -> Option<Tooltip> {
    let world = opening.state();
    let province = world.province(province_id)?;
    if !world.is_active_land(province_id) {
        return None;
    }
    let modifier = |key| world.province_modifier_breakdown(province_id, key);
    match id {
        "province.production" => {
            let amount = world.province_monthly_production(province_id)?;
            text.value("INCOMEPROD", &format!("§G{amount:.3}§!¤"));
            text.add(
                "PROV_PRODUCTION_DESCR",
                &[(
                    "$YEARLY|Y2$",
                    &format!("§Y{:.2}§!", amount * Money::from(12)),
                )],
            );
            text.breakdown(
                "LOCAL_PRODUCTION_EFFICIENCY",
                modifier(ModifierKey::LocalProductionEfficiency)?,
            );
            text.breakdown(
                "PRODUCTION_EFFICIENCY",
                modifier(ModifierKey::ProductionEfficiency)?,
            );
            text.breakdown(
                "local_autonomy",
                modifier(ModifierKey::LocalAutonomyEffect)?,
            );
        }
        "province.autonomy" => {
            let value = world.province_effective_autonomy_milli(province_id)?;
            text.value(
                "local_autonomy",
                &format!("§Y{}%§!", Money::new(i64::from(value), 3)),
            );
            text.add("PROVINCE_LOCAL_AUTONOMY_DESC", &[]);
            text.breakdown("", modifier(ModifierKey::LocalAutonomyEffect)?);
            text.breakdown(
                "LOCAL_AUTONOMY_MOD",
                modifier(ModifierKey::MonthlyAutonomyChange)?,
            );
        }
        "province.coring" => {
            text.add("CV_BUILD_CORE", &[]);
            if let Some(project) = &province.coring {
                text.add(
                    "FINISHED_ON",
                    &[("$DATE$", &project.task.completes_on.to_string())],
                );
            }
            if let Some(project) = province.coring.clone().or_else(|| {
                world
                    .quote_coring(province.owner.as_deref()?, province_id, date)
                    .ok()
            }) {
                text.add(
                    "TOTAL_CORE_POWER_COST",
                    &[("$VALUE|Y$", &format!("§Y{}§!", project.paid_adm))],
                );
                text.breakdown("", modifier(ModifierKey::CoreCreationCost)?);
            }
        }
        _ => return None,
    }
    Some(text.done(Some(format!("province:{province_id}"))))
}

pub(crate) fn debug_province_tooltip(
    opening: &OpeningWorld,
    id: u32,
    date: GameDate,
) -> Option<Tooltip> {
    let world = opening.state();
    let province = world.province(id)?;
    let loc = |key: &str| opening.loaded_text(key);
    let mut text = Text::new(&loc);
    let development = &province.development;
    let points = |value: Option<u32>| value.map_or_else(|| "—".into(), |n| n.to_string());
    text.lines.push(format!(
        "§Y#{id} {} ({:?})§!\nOwner: {} · Controller: {}\nDevelopment: {}/{}/{}\nFort {} · Garrison {}/{}",
        opening.province_name(id), province.kind,
        province.owner.as_deref().unwrap_or("—"), province.controller.as_deref().unwrap_or("—"),
        points(development.tax), points(development.production), points(development.manpower),
        world.province_fort_level(id), world.province_garrison(id).unwrap_or_default(), world.province_garrison_cap(id),
    ));
    if world.is_active_land(id) {
        if let Some(autonomy) = world.province_effective_autonomy_milli(id) {
            text.value(
                "local_autonomy",
                &format!("{}%", Money::new(i64::from(autonomy), 3)),
            );
        }
        if let Some(breakdown) = world.province_unrest_breakdown(id, date) {
            text.breakdown("BASE_UNREST", breakdown);
        }
        text.breakdown(
            "local_autonomy",
            world.province_modifier_breakdown(id, ModifierKey::LocalAutonomyEffect)?,
        );
    }
    Some(text.done(None))
}

pub(crate) fn document(tooltip: Option<Tooltip>) -> VarDictionary {
    let Some(tooltip) = tooltip else {
        return VarDictionary::new();
    };
    let mut document = vdict! {
        "text" => tooltip.text.as_str(),
        "subscribe_scope" => &tooltip.scope.map_or_else(Variant::nil, |scope| GString::from(scope.as_str()).to_variant()),
    };
    if !tooltip.delayed_text.is_empty() {
        document.set("delayed_text", tooltip.delayed_text.as_str());
    }
    document
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_bridge::tests::{date, world};

    #[test]
    fn diplomacy_tooltip_uses_explicit_observer_and_date() {
        let mut world = world(1);
        let loc = |_: &str| None;
        let names = |tag: &str| tag.to_owned();
        let opinion = diplomacy_tooltip(
            Text::new(&loc),
            "diplomacy.opinion",
            &world,
            "BBB",
            "AAA",
            date(),
            &names,
        )
        .unwrap();
        assert!(opinion.text.contains("AAA → BBB"));
        world
            .execute(
                augustus_core::Command::SendImproveRelations {
                    actor: "AAA".into(),
                    target: "BBB".into(),
                },
                date(),
            )
            .unwrap();
        world
            .execute(
                augustus_core::Command::RecallDiplomat {
                    actor: "AAA".into(),
                    target: "BBB".into(),
                },
                date(),
            )
            .unwrap();
        let diplomats = |on| {
            diplomacy_tooltip(
                Text::new(&loc),
                "diplomacy.diplomats",
                &world,
                "AAA",
                "AAA",
                on,
                &names,
            )
            .unwrap()
            .text
        };
        assert!(diplomats(date()).starts_with("可用外交官：1 / 2"));
        assert!(diplomats(date().checked_add_days(15).unwrap()).starts_with("可用外交官：2 / 2"));
    }

    #[test]
    fn treasury_and_current_balance_are_separate_stock_tooltips() {
        let world = world(2);
        let loc = |key: &str| match key {
            "CASH_IRO" => Some(
                "§YTreasury§!\n$YOU_HAVE$, and the previous monthly balance was §Y$MONTHLY$§W¤.",
            ),
            "YOU_HAVE_CASH" => Some("You have §Y$CURRENT$§W¤"),
            "CASH_DRO" => Some("How ducats are spent.\n\nLast month's result was the following:\n"),
            "GLOBAL_TAX_MODIFIER" => Some("National Tax Modifier"),
            "CV_BALANCE" => Some("Balance: $VAL$"),
            "stability" => Some("Stability"),
            _ => None,
        };
        let doc =
            finance_tooltip(Text::new(&loc), "finance.treasury", &world, "AAA", date()).unwrap();
        let cash = world.country("AAA").unwrap().finances.treasury();
        assert_eq!(doc.scope.as_deref(), Some("country:AAA"));
        assert!(doc.text.contains(&format!("You have §Y{cash:.2}§!¤")));
        assert_eq!(doc.delayed_text, "How ducats are spent.");
        assert!(!doc.text.contains('$'));
        let balance =
            finance_tooltip(Text::new(&loc), "finance.balance", &world, "AAA", date()).unwrap();
        assert!(balance.text.contains("Stability +2: §G"));
        assert!(balance.delayed_text.is_empty());
    }
}
