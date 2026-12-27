// SPDX-License-Identifier: GPL-3.0-only

//! 战争分数、和约费用、接受判定和停战长度。
//!
//! 已核对的原版常数：`MAX_WARSCORE` 100、`WARSCORE_MAX_FROM_BATTLES` 40、
//! 省份费用乘数 0.8 / 未控制 1.1 / 首都 1.2、`TRUCE_YEARS` 5、`SCALED_TRUCE_YEARS` 10。
//! 陆战分数沿用损失与陆军上限的整数路径，单场下限 0.1，战斗小计限制在 ±40。
//! 本阶段没有战争目标，因此不计 ticking warscore；无要塞占领也不使用尚未确认的要塞权重。
//! 省份费用只按发展度乘上述乘数，不另加底数。

use crate::GameDate;

pub(crate) const DUCATS_LOAN_COST_MILLI: i64 = 5_000;
pub(crate) const MAX_DUCATS_LOANS: u32 = 5;
pub const MAX_WARSCORE: i64 = 100;
pub const MAX_BATTLE_WARSCORE: i64 = 40;
const SCALE: i64 = 1_000;
pub const MAX_WARSCORE_MILLI: i64 = MAX_WARSCORE * SCALE;
pub const MAX_BATTLE_WARSCORE_MILLI: i64 = MAX_BATTLE_WARSCORE * SCALE;

const TRUCE_YEARS: i64 = 5;
const SCALED_TRUCE_YEARS: i64 = 10;

/// 把千分点格式化为三位小数。战斗下限 0.1 不能被整点截断丢掉。
pub fn format_warscore_milli(milli: i64) -> String {
    let sign = if milli < 0 { "-" } else { "" };
    let value = milli.unsigned_abs();
    format!("{sign}{}.{:03}", value / 1_000, value % 1_000)
}

/// 一场已结束陆战对胜方的千分点。
///
/// `losses` 是败方损失的兵力。`force_limit` 是败方陆军上限与战争进攻方陆军上限的较小值，单位为整团。
/// 分母在战斗结束时取定，之后不随领土变化重算。
pub fn land_battle_milli(losses: u64, force_limit: u64) -> i64 {
    let losses_thousands = i64::try_from(losses / 1_000).unwrap_or(i64::MAX);
    let force_limit = i64::try_from(force_limit).unwrap_or(i64::MAX);
    let doubled_limit = force_limit.saturating_mul(1_000).saturating_mul(2);
    let loss_floor = losses_thousands.saturating_mul(2_000);
    let denominator = doubled_limit.max(loss_floor);
    let ratio = if denominator == 0 {
        -1
    } else {
        losses_thousands.saturating_mul(1_000_000) / denominator
    };
    ratio.saturating_mul(MAX_BATTLE_WARSCORE / 2).max(100)
}

/// 占领贡献：`100 * 已占发展度 / 对方总发展度`，先截断为整点再换成千分点。总发展度为 0 时没有贡献。
pub fn occupation_share_milli(occupied_development: u64, total_development: u64) -> i64 {
    if total_development == 0 {
        return 0;
    }
    let points = (100 * occupied_development) / total_development;
    i64::try_from(points)
        .unwrap_or(i64::MAX)
        .saturating_mul(SCALE)
}

/// 一个割地条目的计价明细，各金额的单位是战争分的千分之一。
pub struct ProvinceCostBreakdown {
    pub development: i64,
    pub capital_extra: i64,
    pub total: i64,
}

impl ProvinceCostBreakdown {
    pub const DEMAND_TENTHS: i64 = 8;
}

/// 给定总发展度、是否首都、提出方是否控制该地，依次应用修正，每步向零截断。
pub fn province_cost(
    development: u64,
    capital: bool,
    controlled_by_offerer: bool,
) -> ProvinceCostBreakdown {
    let base = i64::try_from(development)
        .unwrap_or(i64::MAX)
        .saturating_mul(SCALE);
    let subtotal = if capital {
        base.saturating_mul(12) / 10
    } else {
        base
    };
    let mut cost = subtotal;
    if !controlled_by_offerer {
        cost = cost.saturating_mul(11) / 10;
    }
    ProvinceCostBreakdown {
        development: base,
        capital_extra: subtotal - base,
        total: cost.saturating_mul(ProvinceCostBreakdown::DEMAND_TENTHS) / 10,
    }
}

/// 返回同一份割地报价的总战争分（千分点）。
pub fn province_cost_milli(development: u64, capital: bool, controlled_by_offerer: bool) -> i64 {
    province_cost(development, capital, controlled_by_offerer).total
}

/// 把战斗条目合计限制在 ±40 点。
pub fn clamp_battle_milli(sum: i64) -> i64 {
    sum.clamp(-MAX_BATTLE_WARSCORE_MILLI, MAX_BATTLE_WARSCORE_MILLI)
}

/// 停战月数。`cost_points` 是和约花费的整点战争分数，不是尚未使用的分数。
/// 0 点为 61 个月，100 点为 181 个月：基础 5 年，按百分比线性加到 10 年，再加 1 个月。
pub fn truce_months(cost_points: i64) -> u32 {
    let spent = cost_points.clamp(0, MAX_WARSCORE);
    let scaled = (TRUCE_YEARS * SCALE + spent * SCALED_TRUCE_YEARS * 10) * 12 + SCALE;
    u32::try_from(scaled / SCALE).unwrap_or(u32::MAX)
}

/// 到期日当天停战已经结束。生效区间是签订日到该日期的前一天。
/// 先按月数推进，再把日对齐到 1 日并多加一天，与脚本停战的月末观察一致。
pub fn truce_expiry(signed_on: GameDate, cost_points: i64) -> Option<GameDate> {
    let arrived = signed_on.checked_add_months(truce_months(cost_points))?;
    GameDate::new(arrived.year(), arrived.month(), 1)?.checked_add_days(1)
}

/// 接受非白和平条款时，提出方的战争分数必须不少于条款费用。白和平费用为 0，始终可接受。
pub fn accepts_terms(score_milli: i64, cost_milli: i64, white_peace: bool) -> bool {
    white_peace || score_milli >= cost_milli
}

/// 从查询国视角看到的战争分数，以及可向界面说明的来源。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WarScoreView {
    pub total_milli: i64,
    #[serde(default)]
    pub goal_milli: i64,
    pub battle_milli: i64,
    pub battle_unclamped_milli: i64,
    pub occupation_milli: i64,
    pub battles: Vec<ViewerBattle>,
    pub occupied_enemy_development: u64,
    pub enemy_development: u64,
    pub enemy_occupied_development: u64,
    pub own_development: u64,
}

/// 一场战斗在查询国视角下的贡献。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ViewerBattle {
    pub province: u32,
    pub on: GameDate,
    pub loser: String,
    pub losses: u64,
    pub milli: i64,
}

impl WarScoreView {
    pub fn summary_text(&self) -> String {
        format!(
            "War score: {} (limit ±{})",
            format_warscore_milli(self.total_milli),
            MAX_WARSCORE
        )
    }

    pub fn battle_text(&self) -> String {
        let mut lines = vec![format!(
            "Battles: {} (raw {}, limit ±{})",
            format_warscore_milli(self.battle_milli),
            format_warscore_milli(self.battle_unclamped_milli),
            MAX_BATTLE_WARSCORE
        )];
        if self.battles.is_empty() {
            lines.push("No finished battles".to_owned());
        }
        for battle in &self.battles {
            lines.push(format!(
                "{} · province {}: {} lost {} troops ({})",
                battle.on,
                battle.province,
                battle.loser,
                battle.losses,
                format_warscore_milli(battle.milli)
            ));
        }
        lines.join("\n")
    }

    pub fn occupation_text(&self) -> String {
        format!(
            "Occupation: {} (enemy {}/{}, own {}/{})",
            format_warscore_milli(self.occupation_milli),
            self.occupied_enemy_development,
            self.enemy_development,
            self.enemy_occupied_development,
            self.own_development
        )
    }
}

/// 一个可割让省份的费用。费用已经包含本阶段使用的乘数。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProvinceCost {
    pub province: u32,
    pub development: u64,
    pub cost_milli: i64,
    pub capital: bool,
    pub controlled_by_offerer: bool,
}

impl ProvinceCost {
    pub fn cost_text(&self) -> String {
        let mut notes = Vec::new();
        if self.capital {
            notes.push("capital");
        }
        notes.push(if self.controlled_by_offerer {
            "controlled"
        } else {
            "uncontrolled"
        });
        format!(
            "Development {} · Cost {} · {}",
            self.development,
            format_warscore_milli(self.cost_milli),
            notes.join(", ")
        )
    }
}

/// Treaty selections. `offer` makes the proposer, rather than their opponent, give tribute.
#[derive(Debug, Clone, Copy, Default)]
pub struct PeaceTerms<'a> {
    pub rivalry: Option<&'a crate::rivalry::Treaty>,
    pub revolution: Option<crate::revolution::treaty::RevolutionTerm>,
    pub covert: &'a [CovertTerm],
    pub independence: bool,
    pub take_mandate: bool,
    pub form_union: bool,
    pub offer: bool,
    pub provinces: &'a [u32],
    pub ducats_loans: u32,
    pub annul_alliances: &'a [String],
    pub return_cores: &'a [(u32, String)],
}

/// 条款是否合法、能否接受，以及接受后的停战到期日。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PeaceQuote {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revolution: Option<(crate::revolution::treaty::RevolutionTerm, i64)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub covert: Vec<(CovertTerm, i64)>,
    /// 成交时受领国获得的威望，按千分点计，尚未按国家上限裁剪。
    pub prestige_milli: i32,
    pub offer: bool,
    pub white_peace: bool,
    pub ducats_loans: u32,
    pub ducats: crate::Money,
    pub score_milli: i64,
    /// Score available to demand, or the opponent's lead to cover with an offer.
    pub acceptance_score_milli: i64,
    pub cost_milli: i64,
    pub accepted: bool,
    /// Local diagnostic only. Network consumers localize from the structured fields.
    #[serde(skip)]
    pub reason: String,
    pub demands: Vec<ProvinceCost>,
    pub alliance_cooldown_until: Option<GameDate>,
    /// Additional AE actually applied, as positive thousandths of an opinion point.
    pub ae_impacts: std::collections::BTreeMap<String, i32>,
    pub coalition_risk_countries: Vec<String>,
    pub truce_until: GameDate,
}

/// 和谈界面一次取回的分数、可割让省份和白和平。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PeaceSheet {
    pub score: WarScoreView,
    pub provinces: Vec<ProvinceCost>,
    pub white_peace: PeaceQuote,
}

/// Available treaty terms in a specific war, with prices measured in thousandths of a war score point.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PeaceNegotiationSheet {
    pub sheet: PeaceSheet,
    pub separate: bool,
    pub cost_cap_milli: i64,
    pub friendly: Vec<String>,
    pub hostile: Vec<String>,
    pub loan_ducats: crate::Money,
    pub annul_alliances: Vec<(String, i64)>,
    pub return_cores: Vec<(u32, String, i64)>,
}

/// Additional treaty failures exposed by the treaty quote and normal commands.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TreatyError {
    #[error(transparent)]
    Peace(#[from] PeaceError),
    #[error("a separate peace requires an opposing war leader")]
    NotWarLeader,
    #[error("subjects cannot sign a separate peace")]
    SubjectSeparatePeace,
    #[error("coalition wars do not allow a separate peace")]
    CoalitionSeparatePeace,
    #[error("annulment must target a distinct alliance of the country giving tribute")]
    InvalidAllianceAnnulment,
    #[error("a core return must transfer a distinct province to a third-party core holder")]
    InvalidCoreReturn,
    #[error("no diplomat is available")]
    NoDiplomat,
}

impl TreatyError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::Peace(error) => error.error_code(),
            Self::NotWarLeader => "peace.not_war_leader",
            Self::SubjectSeparatePeace => "peace.subject_separate_peace",
            Self::CoalitionSeparatePeace => "peace.coalition_separate_peace",
            Self::InvalidAllianceAnnulment => "peace.invalid_alliance_annulment",
            Self::InvalidCoreReturn => "peace.invalid_core_return",
            Self::NoDiplomat => "diplomacy_no_diplomat",
        }
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PeaceError {
    #[error("Invalid rivalry treaty")]
    InvalidRivalry,
    #[error("Invalid revolution treaty")]
    InvalidRevolutionTreaty,
    #[error("This war goal does not allow the requested treaty")]
    InvalidCovertTreaty,
    #[error("The selected treaty no longer matches its quote")]
    StaleTreaty,
    #[error("The sponsored uprising is no longer active")]
    InvalidUprising,
    #[error("Country cannot be made a subject under these terms")]
    InvalidSubjugation,
    #[error("Country cannot be converted under these terms")]
    InvalidConversion,
    #[error("only the colonial war leader may demand independence")]
    InvalidIndependence,
    #[error("the attacking leader cannot claim the current mandate under these terms")]
    InvalidMandate,
    #[error("peace can transfer at most five loan shares, got {ducats_loans}")]
    InvalidDucatsLoans { ducats_loans: u32 },
    #[error("unknown country")]
    UnknownCountry,
    #[error("countries are not at war")]
    NotAtWar,
    #[error("cession must target a land province owned by the country giving tribute")]
    NotCession,
    #[error("insufficient war score: current {score}, required {cost}")]
    InsufficientScore { score: String, cost: String },
    #[error("offered tribute is worth {offered}, but the opponent expects {required}")]
    InsufficientTribute { offered: String, required: String },
    #[error("offered tribute exceeds the 100 point limit")]
    TributeOverLimit,
    #[error("demanded tribute exceeds the war score limit")]
    DemandOverLimit,
    #[error("truce date is outside the game calendar")]
    DateOutOfRange,
}

impl PeaceError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::InvalidRivalry => "peace.invalid_rivalry",
            Self::InvalidRevolutionTreaty => "peace.invalid_revolution_treaty",
            Self::InvalidCovertTreaty => "peace.invalid_covert_treaty",
            Self::StaleTreaty => "peace.stale_treaty",
            Self::InvalidUprising => "peace.invalid_uprising",
            Self::InvalidSubjugation => "peace.invalid_subjugation",
            Self::InvalidConversion => "peace.invalid_conversion",
            Self::InvalidMandate => "peace.invalid_mandate",
            Self::InvalidIndependence => "peace.invalid_independence",
            Self::UnknownCountry => "peace.unknown_country",
            Self::NotAtWar => "peace.not_at_war",
            Self::InvalidDucatsLoans { .. } => "peace.invalid_ducats_loans",
            Self::NotCession => "peace.not_cession",
            Self::InsufficientScore { .. } => "peace.insufficient_score",
            Self::InsufficientTribute { .. } => "peace.insufficient_tribute",
            Self::TributeOverLimit => "peace.tribute_over_limit",
            Self::DemandOverLimit => "peace.demand_over_limit",
            Self::DateOutOfRange => "peace.date_out_of_range",
        }
    }
}

mod covert;
pub use covert::*;
