// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    ConditionalGate, GameDate, GovernmentNextTierQuote, GovernmentProgressBreakdown,
    GovernmentPublic, GovernmentReformAction, GovernmentReformBlock, GovernmentReformQuote,
    GovernmentRules, GovernmentSourceSummary, ModifierKey, ModifierValue, ReformDef,
    script::{Evaluator, ScopeContext, TriBool},
};

/// 本国政府总览查询结果；无目标国家参数，由座位定位当前玩家本国。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentOverview {
    pub country: String,
    pub has_government_content: bool,
    pub government_kind: Option<String>,
    /// 政体类型的约定本地化键；模组缺失该键时由界面回退。
    pub government_name_key: Option<String>,
    /// 五帧政体图标的映射未在声明中给出，保持缺失而不猜测。
    pub government_type_icon_frame: Option<u8>,
    pub base_reform: Option<String>,
    pub base_reform_icon_key: Option<String>,
    pub base_rank: Option<u8>,
    pub effective_rank: Option<u8>,
    /// 当前生效层序中最后一个正的固定等级；无固定等级时缺失。
    pub fixed_rank: Option<u8>,
    /// 有效等级的约定本地化键；缺键时由界面回退。
    pub rank_name_key: Option<String>,
    pub tier_count: usize,
    pub reform_level: usize,
    pub reform_progress_milli: i64,
    pub monthly_net_milli: Option<i64>,
    pub progress: Option<GovernmentProgressBreakdown>,
    /// 下一可推进层索引（最早空层）；末层或无可推层时缺失。
    pub current_tier: Option<usize>,
    pub is_last_tier: bool,
    pub next_tier: Option<GovernmentNextTierQuote>,
    pub next_cost_milli: Option<i64>,
    pub next_cost_months_to_afford: Option<u32>,
    pub next_cost_expected_date: Option<GameDate>,
    pub can_afford_next_tier: bool,
    /// 当前余额相对下一目标费用的展示比例（0..=1000）；无下一层或免费层缺失。
    pub progress_ratio_permille: Option<u16>,
    pub legacy: Option<String>,
    pub tiers: Vec<GovernmentTierView>,
    pub sources: Option<GovernmentSourceSummary>,
    pub diagnostics: Vec<GovernmentDiagnosticView>,
}

/// 顶栏等轻量读取：仅当前政府字段、余额与下一费用，不带候选列表。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentSummary {
    pub country: String,
    pub has_government_content: bool,
    pub government_kind: Option<String>,
    pub government_name_key: Option<String>,
    pub base_reform: Option<String>,
    pub base_rank: Option<u8>,
    pub effective_rank: Option<u8>,
    pub fixed_rank: Option<u8>,
    pub rank_name_key: Option<String>,
    pub tier_count: usize,
    pub reform_level: usize,
    pub reform_progress_milli: i64,
    pub remainder: Option<i64>,
    pub annual_net_millionths: Option<i64>,
    /// 年化净额换算出的每月展示值（千分点，截断）；结算仍使用精确余数。
    pub monthly_net_milli: Option<i64>,
    pub next_tier: Option<GovernmentNextTierQuote>,
    pub next_cost_milli: Option<i64>,
    pub next_cost_months_to_afford: Option<u32>,
    pub next_cost_expected_date: Option<GameDate>,
    pub can_afford_next_tier: bool,
    pub progress_ratio_permille: Option<u16>,
    pub current_tier: Option<usize>,
    pub is_last_tier: bool,
    pub legacy: Option<String>,
}

/// 按声明层序展示的一层当前项与可见候选。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentTierView {
    pub tier_index: usize,
    /// 声明的层名，同时作为开放层键和层标题本地化键。
    pub tier_key: String,
    pub opened: bool,
    pub locked: bool,
    pub lock_reason_code: Option<String>,
    pub selected_id: Option<String>,
    pub selected: Option<GovernmentReformView>,
    pub visible_reforms: Vec<GovernmentReformView>,
}

/// 单个改革候选的只读视图；判定与报价复用命令使用的同一结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentReformView {
    pub id: String,
    pub tier_index: usize,
    pub action_kind: Option<GovernmentReformAction>,
    /// 声明中的图标键；基础项或未声明图标时缺失，不编造。
    pub icon_key: Option<String>,
    /// 声明层不携带独立名称键；名称本地化键即改革 ID。
    pub name_key: Option<String>,
    /// 声明层不携带说明键；界面按既有 `id_desc` 约定查询并处理缺失。
    pub desc_key: Option<String>,
    pub selected: bool,
    pub is_legacy: bool,
    pub opened: bool,
    /// 当前 `potential` 求值；当前已选项即使在门失败时仍保留展示。
    pub potential_met: Option<bool>,
    /// 当前是否可提交（与报价的 `available` 一致）。
    pub available: bool,
    pub can_select: bool,
    pub disabled_reason_code: Option<String>,
    pub cost_milli: Option<i64>,
    pub balance_milli: i64,
    pub affordable: bool,
    pub expected_government: Option<String>,
    pub expected_current: Option<String>,
    pub expected_cost_milli: Option<i64>,
    pub months_to_afford: Option<u32>,
    pub expected_date: Option<GameDate>,
    pub quote: GovernmentReformQuote,
    /// 当前静态可确定的修正（直接声明与 DLC 闭包已满足的条件载荷）。
    pub modifiers: Vec<(ModifierKey, ModifierValue)>,
    pub unsupported_modifiers: Vec<String>,
    /// 存在运行时或未知条件载荷；其效果未在此处计入，不能宣称已生效。
    pub conditional_effects_unknown: bool,
    pub effective_flags: BTreeMap<String, bool>,
    pub attributes: BTreeMap<String, bool>,
    pub government_abilities: Vec<String>,
    /// 已声明 `available` 门且可求值资格的机制；仅资格，交互与资源未实现。
    pub supported_abilities: Vec<String>,
    /// 缺机制声明或缺少可用门的引用。
    pub unsupported_abilities: Vec<String>,
    pub states_general_mechanic: bool,
    pub fixed_rank: Option<u8>,
    pub lock_level_when_selected: Option<bool>,
}

/// 面向开发诊断的结构化条目；不包含条件树、脚本文本或隐藏候选。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentDiagnosticView {
    pub code: String,
    pub tier_index: Option<usize>,
    pub reform_id: Option<String>,
}

#[derive(Default)]
struct ReformBenefitSummary {
    modifiers: Vec<(ModifierKey, ModifierValue)>,
    unsupported_modifiers: Vec<String>,
    conditional_effects_unknown: bool,
    effective_flags: BTreeMap<String, bool>,
    attributes: BTreeMap<String, bool>,
    government_abilities: Vec<String>,
    supported_abilities: Vec<String>,
    unsupported_abilities: Vec<String>,
    states_general_mechanic: bool,
}

fn effective_flags(flags: &crate::ReformFlags) -> BTreeMap<String, bool> {
    serde_json::to_value(flags)
        .ok()
        .and_then(|value| value.as_object().cloned())
        .map(|object| {
            object
                .into_iter()
                .filter_map(|(key, value)| value.as_bool().map(|value| (key, value)))
                .collect()
        })
        .unwrap_or_default()
}

fn reform_benefits(rules: &GovernmentRules, reform: &ReformDef) -> ReformBenefitSummary {
    let mut summary = ReformBenefitSummary {
        modifiers: reform.modifiers.clone(),
        unsupported_modifiers: reform.unsupported_modifiers.clone(),
        effective_flags: effective_flags(&reform.effective_flags()),
        attributes: reform.effective_custom_attributes(),
        states_general_mechanic: reform.effective_states_general_mechanic(),
        ..Default::default()
    };
    for conditional in &reform.conditionals {
        match conditional.gate {
            ConditionalGate::Dlc(true) => {
                summary
                    .modifiers
                    .extend(conditional.modifiers.iter().copied());
                summary
                    .unsupported_modifiers
                    .extend(conditional.unsupported_modifiers.iter().cloned());
            }
            ConditionalGate::Dlc(false) => {}
            ConditionalGate::Runtime | ConditionalGate::Unknown => {
                summary.conditional_effects_unknown = true;
            }
        }
    }
    for id in reform.effective_government_abilities() {
        let supported = rules
            .mechanic(&id)
            .is_some_and(|mechanic| mechanic.declared_available);
        if supported {
            summary.supported_abilities.push(id.clone());
        } else {
            summary.unsupported_abilities.push(id.clone());
        }
        summary.government_abilities.push(id);
    }
    summary
}

fn fixed_rank_of(rules: &GovernmentRules, government: &GovernmentPublic) -> Option<u8> {
    let mut seen = BTreeSet::new();
    let mut fixed = None;
    let base = rules
        .government(&government.kind)
        .and_then(|def| def.basic_reform.as_deref());
    for id in base.into_iter().chain(government.selected_reforms()) {
        if !seen.insert(id) {
            continue;
        }
        if let Some(reform) = rules.reform(id)
            && let Some(rank) = reform.fixed_rank.filter(|rank| *rank > 0)
        {
            fixed = Some(rank);
        }
    }
    fixed
}

fn progress_ratio(balance_milli: i64, next_tier: Option<&GovernmentNextTierQuote>) -> Option<u16> {
    let cost_milli = next_tier?.cost_milli?;
    if cost_milli <= 0 {
        return None;
    }
    let ratio = i128::from(balance_milli.max(0))
        .checked_mul(1000)?
        .checked_div(i128::from(cost_milli))?;
    Some(u16::try_from(ratio.clamp(0, 1000)).unwrap_or(1000))
}

fn build_reform_view(
    rules: &GovernmentRules,
    reform_id: &str,
    tier_index: usize,
    opened: bool,
    is_legacy: bool,
    potential_met: Option<bool>,
    quote: GovernmentReformQuote,
) -> GovernmentReformView {
    let reform = rules.reform(reform_id);
    let benefits = reform
        .map(|reform| reform_benefits(rules, reform))
        .unwrap_or_default();
    let disabled_reason_code = quote.error_code().map(str::to_owned);
    let can_select = quote.available;
    let available = quote.available;
    let cost_milli = quote.cost_milli;
    let balance_milli = quote.balance_milli;
    let affordable = quote.affordable;
    let expected_government = quote.expected_government.clone();
    let expected_current = quote.expected_current.clone();
    let expected_cost_milli = quote.expected_cost_milli;
    let months_to_afford = quote.months_to_afford;
    let expected_date = quote.expected_date;
    GovernmentReformView {
        id: reform_id.to_owned(),
        tier_index,
        action_kind: quote.action,
        icon_key: reform.and_then(|reform| reform.icon.clone()),
        name_key: None,
        desc_key: None,
        selected: quote.selected,
        is_legacy,
        opened,
        potential_met,
        available,
        can_select,
        disabled_reason_code,
        cost_milli,
        balance_milli,
        affordable,
        expected_government,
        expected_current,
        expected_cost_milli,
        months_to_afford,
        expected_date,
        quote,
        modifiers: benefits.modifiers,
        unsupported_modifiers: benefits.unsupported_modifiers,
        conditional_effects_unknown: benefits.conditional_effects_unknown,
        effective_flags: benefits.effective_flags,
        attributes: benefits.attributes,
        government_abilities: benefits.government_abilities,
        supported_abilities: benefits.supported_abilities,
        unsupported_abilities: benefits.unsupported_abilities,
        states_general_mechanic: benefits.states_general_mechanic,
        fixed_rank: reform.and_then(|reform| reform.fixed_rank),
        lock_level_when_selected: reform.and_then(|reform| reform.lock_level_when_selected),
    }
}

pub(crate) fn build_government_summary(
    world: &World,
    tag: &str,
    date: GameDate,
) -> GovernmentSummary {
    let mut summary = GovernmentSummary {
        country: tag.to_owned(),
        has_government_content: world.has_government_content(),
        government_kind: None,
        government_name_key: None,
        base_reform: None,
        base_rank: None,
        effective_rank: None,
        fixed_rank: None,
        rank_name_key: None,
        tier_count: 0,
        reform_level: 0,
        reform_progress_milli: 0,
        remainder: None,
        annual_net_millionths: None,
        monthly_net_milli: None,
        next_tier: None,
        next_cost_milli: None,
        next_cost_months_to_afford: None,
        next_cost_expected_date: None,
        can_afford_next_tier: false,
        progress_ratio_permille: None,
        current_tier: None,
        is_last_tier: false,
        legacy: None,
    };
    let Some(country) = world.country(tag) else {
        return summary;
    };
    summary.reform_progress_milli = country.reform_progress_milli;
    if !summary.has_government_content {
        return summary;
    }
    let Some(government) = country.government.as_ref() else {
        return summary;
    };
    let rules = world.government_rules();
    let Some(def) = rules.government(&government.kind) else {
        return summary;
    };
    summary.government_kind = Some(government.kind.clone());
    summary.government_name_key = Some(format!("{}_name", government.kind));
    summary.base_reform = def.basic_reform.clone();
    summary.base_rank = Some(government.base_rank);
    summary.effective_rank = world.effective_rank(tag);
    summary.fixed_rank = fixed_rank_of(rules, government);
    summary.rank_name_key = summary
        .effective_rank
        .map(|rank| format!("gov_rank_{rank}"));
    summary.tier_count = def.tiers.len();
    summary.reform_level = world
        .reform_level(tag)
        .unwrap_or_else(|| government.reform_level());
    summary.legacy = government.legacy.clone();
    if let Ok(breakdown) = world.reform_progress_breakdown(tag) {
        summary.reform_progress_milli = breakdown.balance_milli;
        summary.remainder = Some(breakdown.remainder);
        summary.annual_net_millionths = Some(breakdown.annual_net_millionths);
        summary.monthly_net_milli =
            Some(breakdown.annual_net_millionths / crate::REFORM_PROGRESS_REMAINDER_DENOMINATOR);
    }
    summary.next_tier = world.quote_government_next_tier(tag, date);
    summary.next_cost_milli = summary
        .next_tier
        .as_ref()
        .and_then(|quote| quote.cost_milli);
    summary.next_cost_months_to_afford = summary
        .next_tier
        .as_ref()
        .and_then(|quote| quote.months_to_afford);
    summary.next_cost_expected_date = summary
        .next_tier
        .as_ref()
        .and_then(|quote| quote.expected_date);
    summary.current_tier = summary.next_tier.as_ref().map(|quote| quote.tier_index);
    summary.is_last_tier =
        (0..def.tiers.len()).all(|tier_index| government.tier_occupant(tier_index).is_some());
    summary.can_afford_next_tier = summary
        .next_tier
        .as_ref()
        .is_some_and(|quote| quote.affordable && quote.reason.is_none());
    summary.progress_ratio_permille =
        progress_ratio(summary.reform_progress_milli, summary.next_tier.as_ref());
    summary
}

pub(crate) fn build_government_overview(
    world: &World,
    tag: &str,
    date: GameDate,
    humans: Option<&[&str]>,
) -> GovernmentOverview {
    let mut overview = GovernmentOverview {
        country: tag.to_owned(),
        has_government_content: world.has_government_content(),
        government_kind: None,
        government_name_key: None,
        government_type_icon_frame: None,
        base_reform: None,
        base_reform_icon_key: None,
        base_rank: None,
        effective_rank: None,
        fixed_rank: None,
        rank_name_key: None,
        tier_count: 0,
        reform_level: 0,
        reform_progress_milli: 0,
        monthly_net_milli: None,
        progress: None,
        current_tier: None,
        is_last_tier: false,
        next_tier: None,
        next_cost_milli: None,
        next_cost_months_to_afford: None,
        next_cost_expected_date: None,
        can_afford_next_tier: false,
        progress_ratio_permille: None,
        legacy: None,
        tiers: Vec::new(),
        sources: None,
        diagnostics: Vec::new(),
    };
    let Some(country) = world.country(tag) else {
        return overview;
    };
    overview.reform_progress_milli = country.reform_progress_milli;
    if !overview.has_government_content {
        return overview;
    }
    let Some(government) = country.government.as_ref() else {
        overview.diagnostics.push(GovernmentDiagnosticView {
            code: GovernmentReformBlock::NoGovernment.error_code().to_owned(),
            tier_index: None,
            reform_id: None,
        });
        return overview;
    };
    let rules = world.government_rules();
    let Some(def) = rules.government(&government.kind) else {
        overview.diagnostics.push(GovernmentDiagnosticView {
            code: GovernmentReformBlock::UnknownGovernment
                .error_code()
                .to_owned(),
            tier_index: None,
            reform_id: None,
        });
        return overview;
    };
    overview.government_kind = Some(government.kind.clone());
    overview.government_name_key = Some(format!("{}_name", government.kind));
    overview.base_reform = def.basic_reform.clone();
    overview.base_reform_icon_key = def
        .basic_reform
        .as_deref()
        .and_then(|id| rules.reform(id))
        .and_then(|reform| reform.icon.clone());
    overview.base_rank = Some(government.base_rank);
    overview.effective_rank = world.effective_rank(tag);
    overview.fixed_rank = fixed_rank_of(rules, government);
    overview.rank_name_key = overview
        .effective_rank
        .map(|rank| format!("gov_rank_{rank}"));
    overview.tier_count = def.tiers.len();
    overview.reform_level = world
        .reform_level(tag)
        .unwrap_or_else(|| government.reform_level());
    overview.legacy = government.legacy.clone();
    overview.progress = match world.reform_progress_breakdown(tag) {
        Ok(breakdown) => Some(breakdown),
        Err(error) => {
            overview.diagnostics.push(GovernmentDiagnosticView {
                code: error.error_code().to_owned(),
                tier_index: None,
                reform_id: None,
            });
            None
        }
    };
    if let Some(progress) = &overview.progress {
        overview.reform_progress_milli = progress.balance_milli;
        overview.monthly_net_milli =
            Some(progress.annual_net_millionths / crate::REFORM_PROGRESS_REMAINDER_DENOMINATOR);
    }
    overview.next_tier = world.quote_government_next_tier(tag, date);
    overview.next_cost_milli = overview
        .next_tier
        .as_ref()
        .and_then(|quote| quote.cost_milli);
    overview.next_cost_months_to_afford = overview
        .next_tier
        .as_ref()
        .and_then(|quote| quote.months_to_afford);
    overview.next_cost_expected_date = overview
        .next_tier
        .as_ref()
        .and_then(|quote| quote.expected_date);
    overview.current_tier = overview.next_tier.as_ref().map(|quote| quote.tier_index);
    overview.is_last_tier =
        (0..def.tiers.len()).all(|tier_index| government.tier_occupant(tier_index).is_some());
    overview.can_afford_next_tier = overview
        .next_tier
        .as_ref()
        .is_some_and(|quote| quote.affordable && quote.reason.is_none());
    overview.progress_ratio_permille =
        progress_ratio(overview.reform_progress_milli, overview.next_tier.as_ref());
    overview.sources = world.government_source_summary(tag);
    let history = world.government_history(tag);
    let eval = Evaluator::new(world, date, humans);
    let scope = ScopeContext::country(tag);
    for (tier_index, tier) in def.tiers.iter().enumerate() {
        let opened =
            tier_index == 0 || history.is_some_and(|history| history.opened.contains(&tier.name));
        let occupant = government.tier_occupant(tier_index);
        let locked = occupant
            .and_then(|id| rules.reform(id))
            .and_then(|reform| reform.lock_level_when_selected)
            == Some(true);
        let mut tier_view = GovernmentTierView {
            tier_index,
            tier_key: tier.name.clone(),
            opened,
            locked,
            lock_reason_code: locked.then(|| GovernmentReformBlock::Locked.error_code().to_owned()),
            selected_id: None,
            selected: None,
            visible_reforms: Vec::new(),
        };
        if tier_index == 0
            && let Some(legacy_id) = government.legacy.as_deref()
        {
            let potential_met = match rules.reform(legacy_id) {
                Some(reform) => match eval.eval_tri(&scope, &reform.potential) {
                    TriBool::True => Some(true),
                    TriBool::False => Some(false),
                    TriBool::Unknown => None,
                },
                None => None,
            };
            let quote = world.quote_government_reform(tag, legacy_id, date, humans);
            let view = build_reform_view(
                rules,
                legacy_id,
                tier_index,
                opened,
                true,
                potential_met,
                quote,
            );
            tier_view.selected_id = Some(view.id.clone());
            tier_view.selected = Some(view);
        }
        let mut seen = BTreeSet::new();
        for reform_id in &tier.reforms {
            if !seen.insert(reform_id.as_str()) {
                continue;
            }
            let Some(reform) = rules.reform(reform_id) else {
                overview.diagnostics.push(GovernmentDiagnosticView {
                    code: GovernmentReformBlock::UnknownReform.error_code().to_owned(),
                    tier_index: Some(tier_index),
                    reform_id: Some(reform_id.clone()),
                });
                continue;
            };
            let selected = occupant == Some(reform_id.as_str());
            let potential = eval.eval_tri(&scope, &reform.potential);
            let potential_met = match potential {
                TriBool::True => Some(true),
                TriBool::False => Some(false),
                TriBool::Unknown => None,
            };
            if !selected {
                match potential {
                    TriBool::False => continue,
                    TriBool::Unknown => {
                        overview.diagnostics.push(GovernmentDiagnosticView {
                            code: "government.potential_unknown".to_owned(),
                            tier_index: Some(tier_index),
                            reform_id: Some(reform_id.clone()),
                        });
                        continue;
                    }
                    TriBool::True => {}
                }
            }
            let quote = world.quote_government_reform(tag, reform_id, date, humans);
            let view = build_reform_view(
                rules,
                reform_id,
                tier_index,
                opened,
                false,
                potential_met,
                quote,
            );
            if selected {
                tier_view.selected_id = Some(view.id.clone());
                tier_view.selected = Some(view.clone());
            }
            tier_view.visible_reforms.push(view);
        }
        overview.tiers.push(tier_view);
    }
    overview
}

/// 与总览相同的可见候选集合，按声明层序与声明顺序给调试合法动作使用。
pub(crate) fn visible_reform_ids(
    world: &World,
    tag: &str,
    date: GameDate,
    humans: Option<&[&str]>,
) -> Vec<String> {
    let mut ids = Vec::new();
    let Some(government) = world.government(tag) else {
        return ids;
    };
    let rules = world.government_rules();
    let Some(def) = rules.government(&government.kind) else {
        return ids;
    };
    let eval = Evaluator::new(world, date, humans);
    let scope = ScopeContext::country(tag);
    let mut seen = BTreeSet::new();
    for (tier_index, tier) in def.tiers.iter().enumerate() {
        let occupant = government.tier_occupant(tier_index);
        for reform_id in &tier.reforms {
            if !seen.insert(reform_id.as_str()) {
                continue;
            }
            let Some(reform) = rules.reform(reform_id) else {
                continue;
            };
            let selected = occupant == Some(reform_id.as_str());
            if selected || eval.eval_tri(&scope, &reform.potential) == TriBool::True {
                ids.push(reform_id.clone());
            }
        }
    }
    ids
}

impl View<'_> {
    pub(super) fn government_overview(&self, tag: &str) -> GovernmentOverview {
        let humans = [tag];
        build_government_overview(self.world, tag, self.date, Some(&humans))
    }

    pub(super) fn government_summary(&self, tag: &str) -> GovernmentSummary {
        build_government_summary(self.world, tag, self.date)
    }
}
