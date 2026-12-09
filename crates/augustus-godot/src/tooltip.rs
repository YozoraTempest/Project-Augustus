// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    DiplomaticAction, GameDate, ModifierBreakdown, ModifierKey, ModifierSource, ModifierValue,
    Money, World,
};
use augustus_eu4::{interface::RichSegment, world::OpeningWorld};

#[derive(Debug)]
pub(crate) struct TooltipDocument {
    id: String,
    title: Vec<RichSegment>,
    subtitle: Option<Vec<RichSegment>>,
    blocks: Vec<TooltipBlock>,
    lockable: bool,
    subscribe_scope: Option<String>,
}

#[derive(Debug)]
enum TooltipBlock {
    Paragraph(Vec<RichSegment>),
    BreakdownTable {
        title: &'static str,
        rows: Vec<ModifierLine>,
    },
    Divider,
    ActionHint(Vec<RichSegment>),
}

#[derive(Debug)]
struct ModifierLine {
    source_label: String,
    delta_text: String,
    polarity: Polarity,
}

#[derive(Debug, PartialEq, Eq)]
enum Polarity {
    Positive,
    Negative,
    Neutral,
}

impl ModifierLine {
    fn new(source_label: String, delta_text: String, value: Money) -> Self {
        let polarity = match value.cmp(&Money::ZERO) {
            std::cmp::Ordering::Greater => Polarity::Positive,
            std::cmp::Ordering::Less => Polarity::Negative,
            std::cmp::Ordering::Equal => Polarity::Neutral,
        };
        Self {
            source_label,
            delta_text,
            polarity,
        }
    }

    fn amount(label: &str, value: Money) -> Self {
        Self::new(label.to_owned(), format!("{value:+.3}"), value)
    }
}

fn plain(value: impl Into<String>) -> Vec<RichSegment> {
    vec![RichSegment::Plain(value.into())]
}

impl TooltipDocument {
    fn new(id: &str, title: &str, subtitle: Option<String>, scope: Option<String>) -> Self {
        Self {
            id: id.to_owned(),
            title: plain(title),
            subtitle: subtitle.map(plain),
            blocks: Vec::new(),
            lockable: false,
            subscribe_scope: scope,
        }
    }

    fn paragraph(&mut self, text: impl Into<String>) {
        self.blocks.push(TooltipBlock::Paragraph(plain(text)));
    }

    fn concept(&mut self, text: &str, id: &str, label: &str) {
        self.blocks.push(TooltipBlock::Paragraph(vec![
            RichSegment::Plain(text.to_owned()),
            RichSegment::ConceptLink {
                target_id: id.to_owned(),
                label: label.to_owned(),
            },
        ]));
        self.lockable = true;
    }

    fn hint(&mut self, text: &str) {
        self.blocks.push(TooltipBlock::ActionHint(plain(text)));
    }

    fn breakdown(&mut self, title: &'static str, rows: Vec<ModifierLine>) {
        if !rows.is_empty() {
            self.blocks
                .push(TooltipBlock::BreakdownTable { title, rows });
            self.lockable = true;
        }
    }

    fn modifiers(&mut self, title: &'static str, breakdown: ModifierBreakdown) {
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
        let benefit = |delta: Money| if lower_is_better { -delta } else { delta };
        self.breakdown(
            title,
            breakdown
                .entries
                .into_iter()
                .map(|entry| {
                    let source_label = match entry.source {
                        ModifierSource::BaseRule => "基础规则".into(),
                        ModifierSource::Building { id } => id,
                        ModifierSource::Stability { level } => format!("稳定度 {level:+}"),
                        ModifierSource::LocalAutonomy { permille } => {
                            format!("地方自治度 {}%", Money::new(i64::from(permille), 1))
                        }
                        ModifierSource::Overextension { permille } => {
                            format!("过度扩张 {}%", Money::new(i64::from(permille), 1))
                        }
                        ModifierSource::NonCorePenalty => "非核心省份".into(),
                        ModifierSource::AutonomyChange => "自治度调整".into(),
                        ModifierSource::ArmyMaintenance { permille } => {
                            format!("陆军维护 {}%", Money::new(i64::from(permille), 1))
                        }
                        ModifierSource::Bankruptcy => "破产".into(),
                        ModifierSource::Monument { province } => format!("省份 {province} 的奇观"),
                        ModifierSource::PeaceStatus => "和平".into(),
                        ModifierSource::WarStatus => "战争".into(),
                    };
                    match entry.value {
                        ModifierValue::Flat(value) => {
                            ModifierLine::new(source_label, format!("{value:+.3}"), benefit(value))
                        }
                        ModifierValue::Permille(value) => ModifierLine::new(
                            source_label,
                            format!("{:+}%", Money::new(value, 1)),
                            benefit(Money::from(value)),
                        ),
                    }
                })
                .collect(),
        );
    }
}

pub(crate) fn get_tooltip(
    id: &str,
    world: Option<&World>,
    country: Option<&str>,
    province: Option<u32>,
    observer: Option<&str>,
    date: GameDate,
) -> Option<TooltipDocument> {
    if let Some(concept) = id
        .strip_prefix("concept:")
        .or_else(|| id.strip_prefix("concept."))
    {
        return concept_document(id, concept);
    }
    let world = world?;
    match id {
        "finance.treasury"
        | "finance.balance"
        | "finance.balance_breakdown"
        | "finance.loan"
        | "finance.bankruptcy" => finance_tooltip(id, world, country?, date),
        "country.manpower" | "country.power.adm" | "country.power.dip" | "country.power.mil"
        | "country.stability" => country_tooltip(id, world, country?),
        "province.production" | "province.autonomy" | "province.coring" => {
            province_tooltip(id, world, province?, date)
        }
        "diplomacy.opinion" => {
            diplomacy_opinion_tooltip(world, country?, observer.or(country)?, date)
        }
        "diplomacy.acceptance" => {
            diplomacy_acceptance_tooltip(world, country?, observer.or(country)?, date)
        }
        "diplomacy.ae" => diplomacy_ae_tooltip(world, country?, observer.or(country)?),
        "diplomacy.diplomats" => diplomacy_diplomats_tooltip(world, country?, date),
        _ => None,
    }
}

pub(crate) fn debug_province_tooltip(
    opening: &OpeningWorld,
    id: u32,
    date: GameDate,
) -> Option<TooltipDocument> {
    let world = opening.state();
    let province = world.province(id)?;
    let title = format!("#{id} {} ({:?})", opening.province_name(id), province.kind);
    let mut doc = TooltipDocument::new("debug.province", &title, None, None);
    let development = &province.development;
    let points = |value: Option<u32>| value.map_or_else(|| "—".into(), |n| n.to_string());
    doc.paragraph(format!(
        "Owner: {} · Controller: {}\nDevelopment: {}/{}/{}\nFort {} · Garrison {}/{}",
        province.owner.as_deref().unwrap_or("—"),
        province.controller.as_deref().unwrap_or("—"),
        points(development.tax),
        points(development.production),
        points(development.manpower),
        world.province_fort_level(id),
        world.province_garrison(id).unwrap_or_default(),
        world.province_garrison_cap(id),
    ));
    if world.is_active_land(id) {
        if let Some(autonomy) = world.province_effective_autonomy_milli(id) {
            doc.paragraph(format!("Autonomy: {}%", Money::new(i64::from(autonomy), 3)));
        }
        if let Some(breakdown) = world.province_unrest_breakdown(id, date) {
            doc.modifiers("Unrest", breakdown);
        }
        doc.modifiers(
            "Autonomy effects",
            world.province_modifier_breakdown(id, ModifierKey::LocalAutonomyEffect)?,
        );
        doc.concept("See also ", "concept:autonomy", "local autonomy");
    }
    Some(doc)
}

fn finance_tooltip(id: &str, world: &World, tag: &str, date: GameDate) -> Option<TooltipDocument> {
    let country = world.country(tag)?;
    let finances = &country.finances;
    let (title, subtitle) = match id {
        "finance.treasury" => ("国库", format!("{:.3} 杜卡特", finances.treasury())),
        "finance.balance" | "finance.balance_breakdown" => (
            "月度收支",
            format!(
                "{:+.3} 杜卡特",
                world.country_monthly_budget(tag)?.balance()
            ),
        ),
        "finance.loan" => (
            "贷款",
            format!(
                "{} / {} 笔",
                finances.loans().len(),
                world.country_loan_limit(tag)?
            ),
        ),
        "finance.bankruptcy" => (
            "破产",
            finances
                .bankrupt_until()
                .filter(|&until| date < until)
                .map_or_else(
                    || "未处于破产状态".into(),
                    |until| format!("持续至 {until}"),
                ),
        ),
        _ => unreachable!(),
    };
    let mut doc = TooltipDocument::new(id, title, Some(subtitle), Some(format!("country:{tag}")));
    match id {
        "finance.treasury" | "finance.balance" | "finance.balance_breakdown" => {
            if id == "finance.treasury"
                && let Some(last) = finances.last_settlement()
            {
                doc.paragraph(format!(
                    "最近月结：{}.{}（{} 结算）",
                    last.month.year(),
                    last.month.month(),
                    last.settled_on
                ));
                doc.breakdown(
                    "实际收支",
                    vec![
                        ModifierLine::amount("税收", last.tax),
                        ModifierLine::amount("基础陆军维护", -last.base_maintenance()),
                        ModifierLine::amount("超额陆军维护", -last.excess_maintenance),
                        ModifierLine::amount("净收支", last.balance()),
                    ],
                );
            }
            let budget = world.country_monthly_budget(tag)?;
            doc.breakdown(
                "月度预算",
                vec![
                    ModifierLine::amount("税收", budget.tax),
                    ModifierLine::amount("生产", budget.production),
                    ModifierLine::amount("要塞维护", -budget.fort_maintenance),
                    ModifierLine::amount("陆军维护", -budget.army_maintenance),
                    ModifierLine::amount("贷款利息", -budget.loan_interest),
                ],
            );
            doc.modifiers(
                "国家税收修正",
                world.country_modifier_breakdown(tag, ModifierKey::GlobalTaxModifier)?,
            );
            doc.modifiers(
                "国家生产效率修正",
                world.country_modifier_breakdown(tag, ModifierKey::ProductionEfficiency)?,
            );
            doc.concept(
                "下一次月初按当时的预算结算。了解",
                "concept:monthly_balance",
                "月度收支",
            );
        }
        "finance.loan" => {
            doc.paragraph(format!(
                "每笔新贷款本金为 {:.3} 杜卡特，期限为 {} 个月。",
                world.country_loan_size(tag)?,
                world.economy_rules().loan_months
            ));
            doc.modifiers(
                "利率修正",
                world.country_modifier_breakdown(tag, ModifierKey::InterestRate)?,
            );
            doc.concept("余额不足时可能需要续借。了解", "concept:interest", "利息");
            doc.hint("可以在经济面板提前偿还贷款。");
        }
        "finance.bankruptcy" => {
            doc.concept(
                "破产将清理债务、降低稳定度并取消国内项目。了解",
                "concept:bankruptcy",
                "破产",
            );
            doc.modifiers(
                "陆军士气修正",
                world.country_modifier_breakdown(tag, ModifierKey::LandMoraleModifier)?,
            );
        }
        _ => unreachable!(),
    }
    Some(doc)
}

fn country_tooltip(id: &str, world: &World, tag: &str) -> Option<TooltipDocument> {
    let country = world.country(tag)?;
    let (title, subtitle) = match id {
        "country.manpower" => {
            let summary = world.country_manpower(tag)?;
            (
                "人力",
                format!(
                    "{} / {}（每月 +{}）",
                    summary.available, summary.capacity, summary.monthly_recovery
                ),
            )
        }
        "country.stability" => ("稳定度", format!("{:+}", country.stability)),
        _ => {
            let power = &country.monarch_power;
            let (title, points, skill) = match id {
                "country.power.adm" => (
                    "行政点数",
                    power.adm,
                    country.monarch.as_ref().map(|ruler| ruler.adm),
                ),
                "country.power.dip" => (
                    "外交点数",
                    power.dip,
                    country.monarch.as_ref().map(|ruler| ruler.dip),
                ),
                "country.power.mil" => (
                    "军事点数",
                    power.mil,
                    country.monarch.as_ref().map(|ruler| ruler.mil),
                ),
                _ => unreachable!(),
            };
            let rules = world.politics_rules();
            let gain = rules
                .base_monthly_power
                .saturating_add(skill.unwrap_or(rules.fallback_ruler_skill));
            (title, format!("{points} / {}（每月 +{gain}）", power.cap))
        }
    };
    let mut doc = TooltipDocument::new(id, title, Some(subtitle), Some(format!("country:{tag}")));
    match id {
        "country.manpower" => {
            doc.concept("招募和补员消耗人力。了解", "concept:manpower", "人力");
            doc.modifiers(
                "国家人力修正",
                world.country_modifier_breakdown(tag, ModifierKey::GlobalManpowerModifier)?,
            );
        }
        "country.stability" => {
            doc.modifiers(
                "国家税收修正",
                world.country_modifier_breakdown(tag, ModifierKey::GlobalTaxModifier)?,
            );
            doc.modifiers(
                "全国叛乱度修正",
                world.country_modifier_breakdown(tag, ModifierKey::GlobalUnrest)?,
            );
            if let Ok(cost) = world.quote_stability(tag) {
                doc.paragraph(format!("提升一级需要 {cost} 行政点数。"));
            }
            doc.concept("了解", "concept:stability", "稳定度");
            doc.hint("可在内政面板提升稳定度。");
        }
        _ => doc.concept(
            "每月获得基础点数及君主能力所提供的点数。了解",
            "concept:monarch_power",
            "君主点数",
        ),
    }
    Some(doc)
}

fn province_tooltip(
    id: &str,
    world: &World,
    province_id: u32,
    date: GameDate,
) -> Option<TooltipDocument> {
    let province = world.province(province_id)?;
    if !world.is_active_land(province_id) {
        return None;
    }
    let (title, subtitle) = match id {
        "province.production" => (
            "生产收入",
            world
                .province_monthly_production(province_id)
                .map(|money| format!("{money:.3} 杜卡特 / 月")),
        ),
        "province.autonomy" => (
            "地方自治度",
            world
                .province_effective_autonomy_milli(province_id)
                .map(|value| format!("{}%", Money::new(i64::from(value), 3))),
        ),
        "province.coring" => (
            "核心化",
            province
                .coring
                .as_ref()
                .map(|project| format!("预计完成于 {}", project.task.completes_on)),
        ),
        _ => unreachable!(),
    };
    let mut doc =
        TooltipDocument::new(id, title, subtitle, Some(format!("province:{province_id}")));
    match id {
        "province.production" => {
            doc.modifiers(
                "地方生产效率",
                world.province_modifier_breakdown(
                    province_id,
                    ModifierKey::LocalProductionEfficiency,
                )?,
            );
            doc.modifiers(
                "国家生产效率",
                world
                    .province_modifier_breakdown(province_id, ModifierKey::ProductionEfficiency)?,
            );
            doc.modifiers(
                "自治度影响",
                world.province_modifier_breakdown(province_id, ModifierKey::LocalAutonomyEffect)?,
            );
            doc.concept(
                "生产收入取决于商品价格、生产发展度和",
                "concept:autonomy",
                "地方自治度",
            );
        }
        "province.autonomy" => {
            doc.modifiers(
                "自治度影响",
                world.province_modifier_breakdown(province_id, ModifierKey::LocalAutonomyEffect)?,
            );
            doc.modifiers(
                "月度自治度变化",
                world
                    .province_modifier_breakdown(province_id, ModifierKey::MonthlyAutonomyChange)?,
            );
            doc.blocks.push(TooltipBlock::Divider);
            doc.concept(
                "自治度会影响该省的税收、生产和人力。了解",
                "concept:autonomy",
                "地方自治度",
            );
            doc.hint("可在省份内政面板调整自治度。");
        }
        "province.coring" => {
            let project = province.coring.clone().or_else(|| {
                world
                    .quote_coring(province.owner.as_deref()?, province_id, date)
                    .ok()
            });
            if let Some(project) = project {
                doc.paragraph(format!("核心化花费 {} 行政点数。", project.paid_adm));
            }
            doc.modifiers(
                "核心化花费修正",
                world.province_modifier_breakdown(province_id, ModifierKey::CoreCreationCost)?,
            );
            doc.concept("非核心省份会增加过度扩张。了解", "concept:core", "核心省份");
            doc.hint("控制该省时可在省份内政面板开始核心化。");
        }
        _ => unreachable!(),
    }
    Some(doc)
}

fn diplomacy_opinion_tooltip(
    world: &World,
    target: &str,
    observer: &str,
    _date: GameDate,
) -> Option<TooltipDocument> {
    let value = world.opinion_milli(observer, target)?;
    let mut doc = TooltipDocument::new(
        "diplomacy.opinion",
        "好感度",
        Some(format!("{} 对 {}：{}", observer, target, value / 1000)),
        Some(format!("country:{target}")),
    );
    let mut rows = Vec::new();
    let observer_state = world.country(observer)?;
    let target_state = world.country(target)?;
    if observer_state.religion.is_some() && observer_state.religion == target_state.religion {
        rows.push(ModifierLine::amount("同宗教", Money::new(25, 0)));
    }
    if world.diplomacy().allied(observer, target) {
        rows.push(ModifierLine::amount("同盟", Money::new(50, 0)));
    }
    for modifier in world.diplomacy().opinion_modifiers(observer, target) {
        rows.push(ModifierLine::amount(
            &format!("{:?}", modifier.kind),
            Money::new(i64::from(modifier.value_milli), 3),
        ));
    }
    doc.breakdown("好感度来源", rows);
    doc.hint("好感度会影响结盟、通行权和参战接受度。");
    Some(doc)
}

fn diplomacy_acceptance_tooltip(
    world: &World,
    target: &str,
    observer: &str,
    date: GameDate,
) -> Option<TooltipDocument> {
    let quote =
        world.quote_diplomatic_action(observer, target, DiplomaticAction::OfferAlliance, date);
    let mut doc = TooltipDocument::new(
        "diplomacy.acceptance",
        "外交接受度",
        Some(format!(
            "评分：{} · {}",
            quote.score,
            if quote.accepted { "接受" } else { "拒绝" }
        )),
        Some(format!("country:{target}")),
    );
    doc.breakdown(
        "接受度因素",
        quote
            .reasons
            .into_iter()
            .map(|reason| {
                ModifierLine::amount(
                    &format!("{:?}", reason.factor),
                    Money::new(i64::from(reason.score), 0),
                )
            })
            .collect(),
    );
    if let Some(code) = quote.error_code {
        doc.paragraph(format!("当前不可执行：{code}"));
    }
    Some(doc)
}

fn diplomacy_ae_tooltip(world: &World, target: &str, observer: &str) -> Option<TooltipDocument> {
    let ae = world
        .diplomacy()
        .aggressive_expansion_milli(observer, target);
    let mut doc = TooltipDocument::new(
        "diplomacy.ae",
        "侵略扩张与包围网",
        Some(format!("{}：{}", observer, ae / 1000)),
        Some(format!("country:{target}")),
    );
    doc.paragraph(if ae >= 50_000 {
        "侵略扩张已达到包围网风险阈值。"
    } else {
        "侵略扩张尚未达到包围网风险阈值。"
    });
    if let Some(members) = world.diplomacy().coalition_members(target) {
        doc.paragraph(format!("当前包围网成员：{}", members.len()));
    }
    Some(doc)
}

fn diplomacy_diplomats_tooltip(
    world: &World,
    country: &str,
    date: GameDate,
) -> Option<TooltipDocument> {
    let pool = world.diplomacy().diplomat_pool(country);
    let mut doc = TooltipDocument::new(
        "diplomacy.diplomats",
        "外交官",
        Some(format!(
            "可用：{} / {}",
            pool.tasks()
                .iter()
                .filter(|task| match task {
                    augustus_core::DiplomatTask::Idle => true,
                    augustus_core::DiplomatTask::Returning { arrives_on } => *arrives_on <= date,
                    _ => false,
                })
                .count(),
            pool.tasks().len()
        )),
        Some(format!("country:{country}")),
    );
    for task in pool.tasks() {
        doc.paragraph(format!("{:?}", task));
    }
    Some(doc)
}

fn concept_document(id: &str, concept: &str) -> Option<TooltipDocument> {
    let (title, explanation) = match concept {
        "treasury" => (
            "国库",
            "国库存放国家可用的杜卡特。收入增加国库，支出和偿还贷款减少国库。",
        ),
        "monthly_balance" => (
            "月度收支",
            "月度净收入为税收与生产收入扣除军队、要塞及贷款利息。",
        ),
        "interest" => ("利息", "未偿还贷款按月收取利息，到期时需要偿还本金。"),
        "loan" => ("贷款", "向国库借入一笔杜卡特，需偿还本金并支付利息。"),
        "bankruptcy" => (
            "破产",
            "无法继续借款弥补负债时可能触发破产。破产期间国家能力受损。",
        ),
        "manpower" => ("人力", "人力储备会恢复，可用于招募并补充受损团的兵员。"),
        "monarch_power" => (
            "君主点数",
            "行政、外交和军事点数分别积累，受到储存上限约束。",
        ),
        "stability" => ("稳定度", "稳定度影响税收和叛乱度，可用行政点数提升。"),
        "autonomy" => (
            "地方自治度",
            "地方自治度越高，国家获得的税收、生产收入和人力越少。",
        ),
        "core" => (
            "核心省份",
            "核心代表国家在省份中的行政整合，可消除该省带来的过度扩张。",
        ),
        "production" => (
            "生产收入",
            "由省份生产的商品、商品价格和生产效率决定的收入。",
        ),
        _ => return None,
    };
    let mut doc = TooltipDocument::new(id, title, None, None);
    doc.paragraph(explanation);
    Some(doc)
}

pub(crate) mod godot_encoding {
    use super::*;
    use godot::prelude::*;

    fn segments(values: Vec<RichSegment>) -> Array<VarDictionary> {
        values.into_iter().map(|value| match value {
            RichSegment::Plain(text) => vdict! { "kind" => "plain", "text" => text.as_str() },
            RichSegment::ConceptLink { target_id, label } => vdict! {
                "kind" => "concept", "target_id" => target_id.as_str(), "label" => label.as_str(),
            },
            RichSegment::PushColor(rgb) => vdict! {
                "kind" => "push_color", "r" => i64::from(rgb.r), "g" => i64::from(rgb.g), "b" => i64::from(rgb.b),
            },
            RichSegment::PopColor => vdict! { "kind" => "pop_color" },
            RichSegment::InlineIcon { sprite, frame, height_px } => vdict! {
                "kind" => "icon", "sprite" => sprite.as_str(), "frame" => i64::from(frame),
                "height_px" => &height_px.map_or_else(Variant::nil, |height| i64::from(height).to_variant()),
            },
        }).collect()
    }

    pub(crate) fn document(document: Option<TooltipDocument>) -> VarDictionary {
        let Some(doc) = document else {
            return VarDictionary::new();
        };
        let blocks: Array<VarDictionary> = doc.blocks.into_iter().map(|block| match block {
            TooltipBlock::Paragraph(text) => vdict! { "kind" => "paragraph", "segments" => &segments(text) },
            TooltipBlock::ActionHint(text) => vdict! { "kind" => "action_hint", "segments" => &segments(text) },
            TooltipBlock::Divider => vdict! { "kind" => "divider" },
            TooltipBlock::BreakdownTable { title, rows } => {
                let rows: Array<VarDictionary> = rows.into_iter().map(|row| vdict! {
                    "source_label" => row.source_label.as_str(), "delta_text" => row.delta_text.as_str(),
                    "polarity" => match row.polarity { Polarity::Positive => "positive", Polarity::Negative => "negative", Polarity::Neutral => "neutral" },
                }).collect();
                vdict! { "kind" => "breakdown_table", "title" => title, "rows" => &rows }
            }
        }).collect();
        vdict! {
            "id" => doc.id.as_str(), "title" => &segments(doc.title),
            "subtitle" => &doc.subtitle.map_or_else(Variant::nil, |value| segments(value).to_variant()),
            "blocks" => &blocks, "lockable" => doc.lockable,
            "subscribe_scope" => &doc.subscribe_scope.map_or_else(Variant::nil, |scope| GString::from(scope.as_str()).to_variant()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_bridge::tests::{date, world};

    fn rows(doc: &TooltipDocument) -> impl Iterator<Item = &ModifierLine> {
        doc.blocks
            .iter()
            .filter_map(|block| match block {
                TooltipBlock::BreakdownTable { rows, .. } => Some(rows),
                _ => None,
            })
            .flatten()
    }

    #[test]
    fn treasury_preserves_stability_tax_source_and_concept() {
        let world = world(2);
        let doc = get_tooltip(
            "finance.treasury",
            Some(&world),
            Some("AAA"),
            None,
            None,
            date(),
        )
        .unwrap();
        assert_eq!(doc.subscribe_scope.as_deref(), Some("country:AAA"));
        assert!(doc.lockable);
        assert!(
            rows(&doc)
                .any(|row| row.source_label == "稳定度 +2" && row.polarity == Polarity::Positive)
        );
        assert!(doc.blocks.iter().any(|block| matches!(block, TooltipBlock::Paragraph(segments) if segments.iter().any(|segment| matches!(segment, RichSegment::ConceptLink { target_id, .. } if target_id == "concept:monthly_balance")))));
    }

    #[test]
    fn stability_tooltip_marks_reduced_unrest_as_beneficial() {
        let world = world(1);
        let doc = get_tooltip(
            "country.stability",
            Some(&world),
            Some("AAA"),
            None,
            None,
            date(),
        )
        .unwrap();
        assert!(rows(&doc).any(|row| row.source_label == "稳定度 +2"
            && row.delta_text == "-2.000"
            && row.polarity == Polarity::Positive));
    }

    #[test]
    fn loan_tooltip_marks_the_positive_interest_rate_as_costly() {
        let mut world = world(1);
        world
            .execute(
                augustus_core::Command::TakeLoan {
                    country: "AAA".into(),
                },
                date(),
            )
            .unwrap();
        let loan = &world.country("AAA").unwrap().finances.loans()[0];
        assert!(loan.annual_interest_permille > 0);
        let rate = Money::new(i64::from(loan.annual_interest_permille), 1);
        let doc = get_tooltip(
            "finance.loan",
            Some(&world),
            Some("AAA"),
            None,
            None,
            date(),
        )
        .unwrap();
        assert!(rows(&doc).any(|row| row.source_label == "基础规则"
            && row.delta_text == format!("{rate:+}%")
            && row.polarity == Polarity::Negative));
    }

    #[test]
    fn production_carries_building_bonus_and_autonomy_penalty() {
        let world = world(2);
        let doc = get_tooltip(
            "province.production",
            Some(&world),
            Some("AAA"),
            Some(2),
            None,
            date(),
        )
        .unwrap();
        assert!(rows(&doc).any(|row| row.source_label == "workshop"
            && row.delta_text == "+0.500"
            && row.polarity == Polarity::Positive));
        assert!(
            rows(&doc).any(|row| row.source_label.starts_with("地方自治度")
                && row.polarity == Polarity::Negative)
        );
    }

    #[test]
    fn autonomy_and_coring_documents_include_rule_sources_and_hints() {
        let world = world(2);
        let autonomy = get_tooltip(
            "province.autonomy",
            Some(&world),
            None,
            Some(2),
            None,
            date(),
        )
        .unwrap();
        assert!(
            rows(&autonomy)
                .any(|row| row.source_label == "非核心省份" && row.polarity == Polarity::Negative)
        );
        let coring =
            get_tooltip("province.coring", Some(&world), None, Some(2), None, date()).unwrap();
        assert_eq!(coring.subscribe_scope.as_deref(), Some("province:2"));
        assert!(
            coring
                .blocks
                .iter()
                .any(|block| matches!(block, TooltipBlock::ActionHint(_)))
        );
        assert!(coring.blocks.iter().any(|block| matches!(block, TooltipBlock::Paragraph(segments) if segments.iter().any(|segment| matches!(segment, RichSegment::ConceptLink { target_id, .. } if target_id == "concept:core")))));
    }

    #[test]
    fn diplomacy_tooltip_uses_explicit_player_observer() {
        let world = world(1);
        let doc = get_tooltip(
            "diplomacy.opinion",
            Some(&world),
            Some("BBB"),
            None,
            Some("AAA"),
            date(),
        )
        .unwrap();
        assert!(doc.subtitle.as_ref().is_some_and(|segments| {
            segments.iter().any(|segment| {
                matches!(segment, RichSegment::Plain(text) if text.contains("AAA 对 BBB"))
            })
        }));
    }

    #[test]
    fn diplomacy_tooltip_excludes_diplomats_returning_after_now() {
        let mut world = world(1);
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
        let before = diplomacy_diplomats_tooltip(&world, "AAA", date()).unwrap();
        let after =
            diplomacy_diplomats_tooltip(&world, "AAA", date().checked_add_days(15).unwrap())
                .unwrap();
        let subtitle = |doc: &TooltipDocument| {
            doc.subtitle.as_ref().map(|segments| {
                segments
                    .iter()
                    .filter_map(|segment| match segment {
                        RichSegment::Plain(text) => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<String>()
            })
        };
        assert_eq!(subtitle(&before).as_deref(), Some("可用：1 / 2"));
        assert_eq!(subtitle(&after).as_deref(), Some("可用：2 / 2"));
    }

    #[test]
    fn absent_entities_are_empty_and_concepts_are_world_independent() {
        let world = world(1);
        assert!(
            get_tooltip(
                "finance.loan",
                Some(&world),
                Some("ZZZ"),
                None,
                None,
                date()
            )
            .is_none()
        );
        assert!(
            get_tooltip(
                "province.coring",
                Some(&world),
                Some("AAA"),
                Some(999),
                None,
                date()
            )
            .is_none()
        );
        assert!(get_tooltip("country.manpower", None, Some("AAA"), None, None, date()).is_none());
        assert!(get_tooltip("concept:interest", None, None, None, None, date()).is_some());
        assert!(get_tooltip("concept:unknown", None, None, None, None, date()).is_none());
    }
}
