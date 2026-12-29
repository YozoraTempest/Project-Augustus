// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    ConditionalGate, GameDate, GovernmentInteractionQuote, GovernmentNextTierQuote,
    GovernmentProgressBreakdown, GovernmentPublic, GovernmentReformAction, GovernmentReformBlock,
    GovernmentReformQuote, GovernmentRules, GovernmentSourceSummary, InteractionExpectation,
    MechanicBlock, ModifierKey, ModifierValue, PowerEdge, PowerMonthlyBreakdown,
    PowerMonthlySource, ReformDef,
    government::{
        GovernmentMechanicDef, MechanicInteraction, MechanicPower, SupportCategory, SupportGapCode,
        SupportReport, mechanics::power_calibration_block,
    },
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
    pub rank_upgrade: Option<crate::GovernmentRankQuote>,
    pub rank_upgrade_block: Option<GovernmentReformBlock>,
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
        rank_upgrade: None,
        rank_upgrade_block: None,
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
    match world.quote_government_rank_upgrade(tag, date) {
        Ok(quote) => {
            overview.rank_upgrade_block = quote.reason;
            overview.rank_upgrade = Some(quote);
        }
        Err(crate::GovernmentError::Block(reason)) => overview.rank_upgrade_block = Some(reason),
    }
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

    pub(super) fn government_mechanics(&self, tag: &str) -> GovernmentMechanicsView {
        let humans = [tag];
        build_government_mechanics(
            self.world,
            tag,
            self.date,
            Some(&humans),
            self.viewer.observer(),
        )
    }
}

/// 本国政府机制按需查询结果；无目标国家参数，由席位定位当前玩家本国。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentMechanicsView {
    pub country: String,
    pub as_of: GameDate,
    /// 观察焦点为只读视图：可读取报价，但命令提交一律按席位拒绝。
    pub read_only: bool,
    /// 当前席位是否具备提交本国机制交互的权限；观察焦点恒为 false。
    pub can_submit: bool,
    /// 当前生效改革层实际引用的机制；未授予的无关机制不广播整个目录。
    pub mechanics: Vec<GovernmentMechanicView>,
    /// 未知引用等本国诊断行；不含条件树或原始脚本参数。
    pub diagnostics: Vec<GovernmentMechanicDiagnosticView>,
}

/// 单个机制的支持性缺口；只暴露稳定码、能力面与必要说明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentSupportGapView {
    pub code: SupportGapCode,
    pub category: SupportCategory,
    pub blocking: bool,
    pub detail: Option<String>,
}

/// 机制顶栏 alert 图标提示；缺失时保持空而不猜测图集帧。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentMechanicAlertView {
    pub icon_gfx: Option<String>,
    pub icon_index: Option<u32>,
}

/// 本国诊断行；仅记录声明引用问题，不携带条件树。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentMechanicDiagnosticView {
    pub code: String,
    pub mechanic_id: Option<String>,
    pub message: String,
}

/// 机制声明的阈值效果可用性。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentPowerThresholdView {
    pub on_max_reached: bool,
    pub on_max_supported: bool,
    pub on_min_reached: bool,
    pub on_min_supported: bool,
}

/// 资源月增分解；与月结、报价共用同一核算结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentPowerMonthlyView {
    pub base_micro: i64,
    pub ruler_micro: i64,
    pub ruler_unverified: bool,
    pub development_micro: i64,
    /// 计入月增的其他来源（含按 `increases_with_global` 过滤后的结果）。
    pub monthly_sources_micro: i64,
    /// 因 `increases_with_global = no` 而抑制的其他来源。
    pub suppressed_monthly_sources_micro: i64,
    pub raw_monthly_micro: i64,
    /// 冻结或硬边界截断后的实际写入增量。
    pub monthly_micro: i64,
    pub projected_value_milli: i64,
    pub projected_remainder_micro: i16,
    pub held_frozen: bool,
    pub capped: bool,
    pub increases_with_global: bool,
    pub gain_micro: i64,
    pub edge: Option<PowerEdge>,
}

impl From<&PowerMonthlyBreakdown> for GovernmentPowerMonthlyView {
    fn from(breakdown: &PowerMonthlyBreakdown) -> Self {
        Self {
            base_micro: breakdown.base_micro,
            ruler_micro: breakdown.ruler_micro,
            ruler_unverified: breakdown.ruler_unverified,
            development_micro: breakdown.development_micro,
            monthly_sources_micro: breakdown.monthly_sources_micro,
            suppressed_monthly_sources_micro: breakdown.suppressed_monthly_sources_micro,
            raw_monthly_micro: breakdown.raw_monthly_micro,
            monthly_micro: breakdown.monthly_micro,
            projected_value_milli: breakdown.projected_value_milli,
            projected_remainder_micro: breakdown.projected_remainder_micro,
            held_frozen: breakdown.held_frozen,
            capped: breakdown.capped,
            increases_with_global: breakdown.increases_with_global,
            gain_micro: breakdown.gain_micro,
            edge: breakdown.edge,
        }
    }
}

/// 单个政府资源的只读展示项。
///
/// 余额、余数、冻结与月增仅在机制已授予、资源已支持且未命中校准阻断时给出；
/// 否则保持 `None` 并在 `block`/`missing` 中说明原因，绝不伪造默认余额或数值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentPowerView {
    pub id: String,
    pub name_key: String,
    pub desc_key: String,
    pub gui: Option<String>,
    /// 机制内声明顺序。
    pub order: usize,
    pub min_milli: i64,
    pub max_milli: i64,
    pub default_milli: i64,
    pub eligible: Option<bool>,
    pub supported: bool,
    pub block: Option<MechanicBlock>,
    /// 稳定缺口码（含 `ruler_unverified`、校准与未映射来源等）。
    pub missing: Vec<String>,
    pub gaps: Vec<GovernmentSupportGapView>,
    pub value_milli: Option<i64>,
    pub remainder_micro: Option<i16>,
    pub frozen: Option<bool>,
    pub monthly: Option<GovernmentPowerMonthlyView>,
    pub thresholds: GovernmentPowerThresholdView,
    /// 当前生效的被动月增来源（定时修正、改革/等级来源与机制窗口）。
    pub passive_sources: Vec<PowerMonthlySource>,
}

/// 单个交互动作的只读展示项；报价字段与 `quote_government_interaction` 同源。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentMechanicInteractionView {
    pub id: String,
    pub name_key: String,
    pub desc_key: String,
    pub icon: Option<String>,
    pub gui: Option<String>,
    pub center: Option<bool>,
    /// 机制内声明顺序。
    pub order: usize,
    /// 归一后的共享冷却令牌（显式 token 优先，否则为动作 ID）。
    pub cooldown_token: String,
    /// 同组令牌的最早可用日期；未冷却时为 null。
    pub group_ready_on: Option<GameDate>,
    pub cooldown_desc: Option<String>,
    pub eligible: Option<bool>,
    pub supported: bool,
    pub available: bool,
    /// 当前席位此刻是否可直接提交：观察焦点与不可用动作恒为 false。
    pub can_submit: bool,
    pub block: Option<MechanicBlock>,
    pub expected: Option<InteractionExpectation>,
    pub cost_type: Option<String>,
    pub cost_milli: Option<i64>,
    pub affordable: Option<bool>,
    pub ready_on: Option<GameDate>,
    pub cooldown_years: Option<u32>,
    pub effect_keys: Vec<String>,
    /// 稳定缺口码（不含条件树或原始脚本参数）。
    pub missing: Vec<String>,
    pub gaps: Vec<GovernmentSupportGapView>,
    /// 与提交共用的权威报价；歧义或坏内容时为 null。
    pub quote: Option<GovernmentInteractionQuote>,
}

/// 单个机制资源的只读展示项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentMechanicView {
    pub id: String,
    pub name_key: String,
    pub eligible: Option<bool>,
    pub supported: bool,
    pub block: Option<MechanicBlock>,
    pub missing: Vec<String>,
    pub gaps: Vec<GovernmentSupportGapView>,
    pub alert: Option<GovernmentMechanicAlertView>,
    pub powers: Vec<GovernmentPowerView>,
    pub interactions: Vec<GovernmentMechanicInteractionView>,
}

/// `country` 报告附带的轻量资源摘要；不含交互报价与月增分解。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentPowerSummaryView {
    pub id: String,
    pub value_milli: Option<i64>,
    pub remainder_micro: Option<i16>,
    pub frozen: Option<bool>,
    pub min_milli: i64,
    pub max_milli: i64,
    pub default_milli: i64,
    pub supported: bool,
    pub block: Option<MechanicBlock>,
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentMechanicSummaryView {
    pub id: String,
    pub name_key: String,
    pub eligible: Option<bool>,
    pub supported: bool,
    pub block: Option<MechanicBlock>,
    pub missing: Vec<String>,
    pub alert: Option<GovernmentMechanicAlertView>,
    pub powers: Vec<GovernmentPowerSummaryView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentMechanicsSummary {
    pub country: String,
    pub as_of: GameDate,
    pub read_only: bool,
    pub mechanics: Vec<GovernmentMechanicSummaryView>,
    pub diagnostics: Vec<GovernmentMechanicDiagnosticView>,
}

fn gap_code_text(code: SupportGapCode) -> String {
    serde_json::to_value(code)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("{code:?}"))
}

fn push_missing(missing: &mut Vec<String>, code: impl Into<String>) {
    let code = code.into();
    if !missing.iter().any(|existing| existing == &code) {
        missing.push(code);
    }
}

fn support_gap_views(report: &SupportReport) -> Vec<GovernmentSupportGapView> {
    report
        .gaps
        .iter()
        .map(|gap| GovernmentSupportGapView {
            code: gap.code,
            category: gap.category,
            blocking: gap.category.is_blocking(),
            detail: gap.detail.clone(),
        })
        .collect()
}

fn support_gap_missing(report: &SupportReport) -> Vec<String> {
    let mut missing = Vec::new();
    for gap in &report.gaps {
        push_missing(&mut missing, gap_code_text(gap.code));
    }
    missing
}

fn block_from_gap(code: SupportGapCode) -> MechanicBlock {
    match code {
        SupportGapCode::UnknownGate => MechanicBlock::UnknownGate,
        SupportGapCode::UnknownMechanic => MechanicBlock::UnknownMechanic,
        SupportGapCode::UnknownPower => MechanicBlock::UnknownPower,
        SupportGapCode::AmbiguousPower => MechanicBlock::AmbiguousPower,
        SupportGapCode::UnknownInteraction => MechanicBlock::UnknownInteraction,
        SupportGapCode::AmbiguousInteraction | SupportGapCode::AmbiguousCooldownToken => {
            MechanicBlock::AmbiguousInteraction
        }
        SupportGapCode::UnsupportedTrigger => MechanicBlock::UnsupportedTrigger,
        SupportGapCode::MissingCooldownSemantics => MechanicBlock::MissingCooldownSemantics,
        SupportGapCode::MissingCostAmount
        | SupportGapCode::NegativeCost
        | SupportGapCode::CostWithoutType
        | SupportGapCode::UnsupportedCost => MechanicBlock::UnsupportedCost,
        _ => MechanicBlock::UnsupportedEffect,
    }
}

/// 当前政府生效改革层的机制引用，按来源层顺序、原声明顺序去重，本地 ID 作稳定平局。
///
/// 与 `referenced_government_mechanics` 的层序一致，但保留声明顺序用于稳定输出；
/// 不遍历完整机制目录，避免向客户端广播未授予的无关机制。
fn ordered_referenced_mechanics(
    world: &World,
    tag: &str,
    diagnostics: &mut Vec<GovernmentMechanicDiagnosticView>,
) -> Vec<String> {
    let mut result = Vec::new();
    if world.country(tag).is_none() || !world.has_government_content() {
        return result;
    }
    let Some(government) = world.government(tag) else {
        diagnostics.push(GovernmentMechanicDiagnosticView {
            code: GovernmentReformBlock::NoGovernment.error_code().to_owned(),
            mechanic_id: None,
            message: "Country has no government".into(),
        });
        return result;
    };
    let rules = world.government_rules();
    let Some(government_def) = rules.government(&government.kind) else {
        diagnostics.push(GovernmentMechanicDiagnosticView {
            code: GovernmentReformBlock::UnknownGovernment
                .error_code()
                .to_owned(),
            mechanic_id: None,
            message: format!("Unknown government: {}", government.kind),
        });
        return result;
    };
    let mut layers: Vec<&str> = Vec::new();
    if let Some(id) = rules.default_reform.as_deref() {
        layers.push(id);
    }
    if let Some(id) = government_def.basic_reform.as_deref() {
        layers.push(id);
    }
    layers.extend(government.selected_reforms());
    let mut seen_layers = BTreeSet::new();
    let mut seen_mechanics = BTreeSet::new();
    for layer_id in layers {
        if !seen_layers.insert(layer_id.to_owned()) {
            continue;
        }
        let Some(reform) = rules.reform(layer_id) else {
            continue;
        };
        // 直接载荷在前，条件载荷按声明顺序在后；以 (声明序, 本地 ID) 作稳定排序。
        let mut layer: Vec<(usize, &str)> = Vec::new();
        let mut index = 0usize;
        for ability in &reform.government_abilities {
            layer.push((index, ability.as_str()));
            index += 1;
        }
        for conditional in &reform.conditionals {
            for ability in &conditional.government_abilities {
                layer.push((index, ability.as_str()));
                index += 1;
            }
        }
        layer.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(right.1)));
        for (_, mechanic_id) in layer {
            if seen_mechanics.insert(mechanic_id.to_owned()) {
                result.push(mechanic_id.to_owned());
            }
        }
    }
    result
}

struct PowerReadiness {
    supported: bool,
    block: Option<MechanicBlock>,
    missing: Vec<String>,
    gaps: Vec<GovernmentSupportGapView>,
    calibration_blocked: bool,
}

fn power_readiness(
    world: &World,
    mechanic_id: &str,
    power: &MechanicPower,
    eligible: Option<bool>,
) -> PowerReadiness {
    let catalog = world.script_catalog();
    let report = catalog.runtime_power_support(mechanic_id, &power.id);
    let calibration = power_calibration_block(power);
    let gaps = support_gap_views(&report);
    let mut missing = support_gap_missing(&report);
    let mut extra_gaps = Vec::new();
    if let Some(code) = calibration {
        push_missing(&mut missing, gap_code_text(code));
        if !gaps.iter().any(|gap| gap.code == code) {
            extra_gaps.push(GovernmentSupportGapView {
                code,
                category: SupportCategory::Calibration,
                blocking: false,
                detail: Some("power_calibration_pending".into()),
            });
        }
    }
    if power.monarch_power.is_some() && crate::RULER_MONTHLY_MICRO_PER_SKILL.is_none() {
        push_missing(&mut missing, "ruler_unverified");
    }
    let block = report
        .first_block
        .map(block_from_gap)
        .or_else(|| calibration.map(block_from_gap))
        .or(match eligible {
            Some(false) => Some(MechanicBlock::Inactive),
            None => Some(MechanicBlock::UnknownGate),
            Some(true) => None,
        });
    let mut all_gaps = gaps;
    all_gaps.extend(extra_gaps);
    PowerReadiness {
        supported: report.supported,
        block,
        missing,
        gaps: all_gaps,
        calibration_blocked: calibration.is_some(),
    }
}

fn power_is_ambiguous(world: &World, mechanic_id: &str, power_id: &str) -> bool {
    world
        .government_rules()
        .mechanic(mechanic_id)
        .is_some_and(|def| def.is_ambiguous_power(power_id))
}

#[allow(clippy::too_many_arguments)]
fn build_power_view(
    world: &World,
    tag: &str,
    mechanic_id: &str,
    power: &MechanicPower,
    order: usize,
    eligible: Option<bool>,
    date: GameDate,
    humans: Option<&[&str]>,
) -> GovernmentPowerView {
    let readiness = power_readiness(world, mechanic_id, power, eligible);
    let mut missing = readiness.missing;
    let mut block = readiness.block;
    let mut value_milli = None;
    let mut remainder_micro = None;
    let mut frozen = None;
    let mut monthly = None;
    let mut passive_sources = Vec::new();
    if eligible == Some(true)
        && readiness.supported
        && !readiness.calibration_blocked
        && !power_is_ambiguous(world, mechanic_id, &power.id)
    {
        match world.power_monthly_breakdown(tag, mechanic_id, &power.id, date, humans) {
            Ok(breakdown) => {
                value_milli = Some(breakdown.balance.value_milli);
                remainder_micro = Some(breakdown.balance.remainder_micro);
                frozen = Some(breakdown.balance.frozen);
                if breakdown.ruler_unverified {
                    push_missing(&mut missing, "ruler_unverified");
                }
                passive_sources = breakdown.sources.clone();
                monthly = Some(GovernmentPowerMonthlyView::from(&breakdown));
            }
            Err(error) => {
                block = Some(error.block());
                push_missing(&mut missing, error.error_code());
            }
        }
    }
    let rules = world.government_rules();
    let thresholds = GovernmentPowerThresholdView {
        on_max_reached: !power.on_max_reached.is_empty(),
        on_max_supported: !power.on_max_reached.is_empty()
            && rules.effect_support_issue(&power.on_max_reached).is_none(),
        on_min_reached: !power.on_min_reached.is_empty(),
        on_min_supported: !power.on_min_reached.is_empty()
            && rules.effect_support_issue(&power.on_min_reached).is_none(),
    };
    GovernmentPowerView {
        id: power.id.clone(),
        name_key: power.id.clone(),
        desc_key: format!("{}_desc", power.id),
        gui: power.gui.clone(),
        order,
        min_milli: power.effective_min(),
        max_milli: power.max,
        default_milli: power.effective_default(),
        eligible,
        supported: readiness.supported,
        block,
        missing,
        gaps: readiness.gaps,
        value_milli,
        remainder_micro,
        frozen,
        monthly,
        thresholds,
        passive_sources,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_power_summary(
    world: &World,
    tag: &str,
    mechanic_id: &str,
    power: &MechanicPower,
    eligible: Option<bool>,
    date: GameDate,
    humans: Option<&[&str]>,
) -> GovernmentPowerSummaryView {
    let readiness = power_readiness(world, mechanic_id, power, eligible);
    let mut missing = readiness.missing;
    let mut block = readiness.block;
    let mut value_milli = None;
    let mut remainder_micro = None;
    let mut frozen = None;
    if eligible == Some(true)
        && readiness.supported
        && !readiness.calibration_blocked
        && !power_is_ambiguous(world, mechanic_id, &power.id)
    {
        match world.power_balance(tag, mechanic_id, &power.id, date, humans) {
            Ok(balance) => {
                value_milli = Some(balance.value_milli);
                remainder_micro = Some(balance.remainder_micro);
                frozen = Some(balance.frozen);
            }
            Err(error) => {
                block = Some(error.block());
                push_missing(&mut missing, error.error_code());
            }
        }
    }
    GovernmentPowerSummaryView {
        id: power.id.clone(),
        value_milli,
        remainder_micro,
        frozen,
        min_milli: power.effective_min(),
        max_milli: power.max,
        default_milli: power.effective_default(),
        supported: readiness.supported,
        block,
        missing,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_interaction_view(
    world: &World,
    tag: &str,
    mechanic_id: &str,
    interaction: &MechanicInteraction,
    order: usize,
    mechanic_eligible: Option<bool>,
    observer: bool,
    date: GameDate,
    humans: Option<&[&str]>,
) -> GovernmentMechanicInteractionView {
    let catalog = world.script_catalog();
    let report = catalog.runtime_interaction_support(mechanic_id, &interaction.id);
    let gaps = support_gap_views(&report);
    let mut missing = support_gap_missing(&report);
    let quote_result =
        world.quote_government_interaction(tag, mechanic_id, &interaction.id, date, humans);
    let mut error_block = None;
    let quote = match quote_result {
        Ok(quote) => Some(quote),
        Err(error) => {
            error_block = Some(error.block());
            push_missing(&mut missing, error.error_code());
            if let Some(code) = report.first_block {
                push_missing(&mut missing, gap_code_text(code));
            }
            None
        }
    };
    let normalized_token = interaction_token(interaction);
    let group_ready_on = world.government_cooldown(tag, &normalized_token, date);
    let eligible = quote
        .as_ref()
        .map_or(mechanic_eligible, |quote| quote.eligible);
    let supported = report.supported;
    let available = quote.as_ref().is_some_and(|quote| quote.available);
    let block = quote
        .as_ref()
        .and_then(|quote| quote.block)
        .or(error_block)
        .or_else(|| report.first_block.map(block_from_gap))
        .or(match eligible {
            Some(false) => Some(MechanicBlock::Inactive),
            None => Some(MechanicBlock::UnknownGate),
            Some(true) => None,
        });
    let expected = quote.as_ref().and_then(|quote| quote.expected.clone());
    let cost_type = quote
        .as_ref()
        .and_then(|quote| quote.cost_type.clone())
        .or_else(|| interaction.cost_type.clone());
    let cost_milli = quote
        .as_ref()
        .and_then(|quote| quote.cost_milli)
        .or(interaction.cost);
    let affordable = quote.as_ref().and_then(|quote| quote.affordable);
    let ready_on = quote
        .as_ref()
        .map_or(group_ready_on, |quote| quote.ready_on);
    let cooldown_years = quote
        .as_ref()
        .and_then(|quote| quote.cooldown_years)
        .or(interaction.cooldown_years);
    let cooldown_desc = quote
        .as_ref()
        .and_then(|quote| quote.cooldown_desc.clone())
        .or_else(|| interaction.cooldown_desc.clone());
    let effect_keys = quote.as_ref().map_or_else(
        || {
            let mut keys = Vec::new();
            for effect in &interaction.effect {
                effect.collect_effect_keys(&mut keys);
            }
            keys.into_iter().map(str::to_owned).collect()
        },
        |quote| quote.effect_keys.clone(),
    );
    GovernmentMechanicInteractionView {
        id: interaction.id.clone(),
        name_key: interaction.id.clone(),
        desc_key: format!("{}_desc", interaction.id),
        icon: interaction.icon.clone(),
        gui: interaction.gui.clone(),
        center: interaction.center,
        order,
        cooldown_token: normalized_token,
        group_ready_on,
        cooldown_desc,
        eligible,
        supported,
        available,
        can_submit: !observer && available,
        block,
        expected,
        cost_type,
        cost_milli,
        affordable,
        ready_on,
        cooldown_years,
        effect_keys,
        missing,
        gaps,
        quote,
    }
}

fn interaction_token(interaction: &MechanicInteraction) -> String {
    interaction
        .cooldown_token
        .clone()
        .unwrap_or_else(|| interaction.id.clone())
}

fn mechanic_alert(def: &GovernmentMechanicDef) -> Option<GovernmentMechanicAlertView> {
    (def.alert_icon_gfx.is_some() || def.alert_icon_index.is_some()).then(|| {
        GovernmentMechanicAlertView {
            icon_gfx: def.alert_icon_gfx.clone(),
            icon_index: def.alert_icon_index,
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn build_mechanic_view(
    world: &World,
    tag: &str,
    mechanic_id: &str,
    def: &GovernmentMechanicDef,
    date: GameDate,
    humans: Option<&[&str]>,
    observer: bool,
) -> GovernmentMechanicView {
    let catalog = world.script_catalog();
    let report = catalog.runtime_mechanic_support(mechanic_id);
    let eligible = world.has_government_mechanic_at(tag, mechanic_id, date, humans);
    let block = report.first_block.map(block_from_gap).or(match eligible {
        Some(false) => Some(MechanicBlock::Inactive),
        None => Some(MechanicBlock::UnknownGate),
        Some(true) => None,
    });
    let powers = def
        .powers
        .iter()
        .enumerate()
        .map(|(order, power)| {
            build_power_view(
                world,
                tag,
                mechanic_id,
                power,
                order,
                eligible,
                date,
                humans,
            )
        })
        .collect();
    let interactions = def
        .interactions
        .iter()
        .enumerate()
        .map(|(order, interaction)| {
            build_interaction_view(
                world,
                tag,
                mechanic_id,
                interaction,
                order,
                eligible,
                observer,
                date,
                humans,
            )
        })
        .collect();
    GovernmentMechanicView {
        id: mechanic_id.to_owned(),
        name_key: format!("ability_{mechanic_id}"),
        eligible,
        supported: report.supported,
        block,
        missing: support_gap_missing(&report),
        gaps: support_gap_views(&report),
        alert: mechanic_alert(def),
        powers,
        interactions,
    }
}

/// 构建本国政府机制完整查询视图；只读、确定性排序、整数定点。
pub(crate) fn build_government_mechanics(
    world: &World,
    tag: &str,
    date: GameDate,
    humans: Option<&[&str]>,
    observer: bool,
) -> GovernmentMechanicsView {
    let mut diagnostics = Vec::new();
    let mut mechanics = Vec::new();
    if world.country(tag).is_some() {
        let rules = world.government_rules();
        for mechanic_id in ordered_referenced_mechanics(world, tag, &mut diagnostics) {
            let Some(def) = rules.mechanic(&mechanic_id) else {
                diagnostics.push(GovernmentMechanicDiagnosticView {
                    code: MechanicBlock::UnknownMechanic.error_code().to_owned(),
                    mechanic_id: Some(mechanic_id.clone()),
                    message: format!("Unknown government mechanic reference: {mechanic_id}"),
                });
                continue;
            };
            mechanics.push(build_mechanic_view(
                world,
                tag,
                &mechanic_id,
                def,
                date,
                humans,
                observer,
            ));
        }
    }
    GovernmentMechanicsView {
        country: tag.to_owned(),
        as_of: date,
        read_only: observer,
        can_submit: !observer,
        mechanics,
        diagnostics,
    }
}

/// 构建 `country` 报告附带的轻量摘要：只给机制资格、支持状态与资源余额，不求值交互报价。
pub(crate) fn build_government_mechanics_summary(
    world: &World,
    tag: &str,
    date: GameDate,
    humans: Option<&[&str]>,
    observer: bool,
) -> GovernmentMechanicsSummary {
    let mut diagnostics = Vec::new();
    let mut mechanics = Vec::new();
    if world.country(tag).is_some() {
        let rules = world.government_rules();
        for mechanic_id in ordered_referenced_mechanics(world, tag, &mut diagnostics) {
            let Some(def) = rules.mechanic(&mechanic_id) else {
                diagnostics.push(GovernmentMechanicDiagnosticView {
                    code: MechanicBlock::UnknownMechanic.error_code().to_owned(),
                    mechanic_id: Some(mechanic_id.clone()),
                    message: format!("Unknown government mechanic reference: {mechanic_id}"),
                });
                continue;
            };
            let report = world
                .script_catalog()
                .runtime_mechanic_support(&mechanic_id);
            let eligible = world.has_government_mechanic_at(tag, &mechanic_id, date, humans);
            let block = report.first_block.map(block_from_gap).or(match eligible {
                Some(false) => Some(MechanicBlock::Inactive),
                None => Some(MechanicBlock::UnknownGate),
                Some(true) => None,
            });
            let powers = def
                .powers
                .iter()
                .map(|power| {
                    build_power_summary(world, tag, &mechanic_id, power, eligible, date, humans)
                })
                .collect();
            mechanics.push(GovernmentMechanicSummaryView {
                id: mechanic_id.clone(),
                name_key: format!("ability_{mechanic_id}"),
                eligible,
                supported: report.supported,
                block,
                missing: support_gap_missing(&report),
                alert: mechanic_alert(def),
                powers,
            });
        }
    }
    GovernmentMechanicsSummary {
        country: tag.to_owned(),
        as_of: date,
        read_only: observer,
        mechanics,
        diagnostics,
    }
}
