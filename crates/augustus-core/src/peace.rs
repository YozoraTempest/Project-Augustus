// SPDX-License-Identifier: GPL-3.0-only

//! 战争分数、和约费用、接受判定和停战长度。
//!

use crate::GameDate;

pub const MAX_WARSCORE: i64 = 100;
pub const MAX_BATTLE_WARSCORE: i64 = 40;
const SCALE: i64 = 1_000;
pub const MAX_WARSCORE_MILLI: i64 = MAX_WARSCORE * SCALE;
pub const MAX_BATTLE_WARSCORE_MILLI: i64 = MAX_BATTLE_WARSCORE * SCALE;

/// 脚本可覆盖的和约费用与期限。乘数以千分比表示，费用以战争分千分点表示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PeaceRules {
    pub demand_province_permille: u32,
    pub non_occupied_province_permille: u32,
    pub capital_province_permille: u32,
    pub return_core_permille: u32,
    pub non_cobelligerent_permille: u32,
    pub annul_alliance_cost_milli: u32,
    pub end_rivalry_cost_milli: u32,
    pub end_rivalry_prestige_milli: u32,
    pub concede_cost_milli: u32,
    pub concede_prestige_milli: u32,
    pub vassal_cost_permille: u32,
    pub vassal_prestige_milli: u32,
    pub vassal_ae_milli: u32,
    pub humiliate_cost_milli: u32,
    pub humiliate_prestige_milli: u32,
    pub humiliate_loss_milli: u32,
    pub release_cost_permille: u32,
    pub release_prestige_milli: u32,
    pub renounce_claims_cost_milli: u32,
    pub max_option_dip: u32,
    pub rival_power_reduction_permille: i32,
    pub non_goal_power_permille: u32,
    pub primitive_power_permille: u32,
    pub ducats_loan_cost_milli: u32,
    pub max_ducats_loans: u32,
    pub truce_months: u32,
    pub scaled_truce_months: u32,
    pub annul_alliance_months: u32,
}

impl Default for PeaceRules {
    fn default() -> Self {
        Self {
            demand_province_permille: 800,
            non_occupied_province_permille: 1100,
            capital_province_permille: 1200,
            return_core_permille: 600,
            non_cobelligerent_permille: 1000,
            annul_alliance_cost_milli: 10_000,
            end_rivalry_cost_milli: 30_000,
            end_rivalry_prestige_milli: 5_000,
            concede_cost_milli: 10_000,
            concede_prestige_milli: 10_000,
            vassal_cost_permille: 800,
            vassal_prestige_milli: 250,
            vassal_ae_milli: 500,
            humiliate_cost_milli: 40_000,
            humiliate_prestige_milli: 5_000,
            humiliate_loss_milli: 20_000,
            release_cost_permille: 400,
            release_prestige_milli: 250,
            renounce_claims_cost_milli: 20_000,
            max_option_dip: 200,
            rival_power_reduction_permille: -330,
            non_goal_power_permille: 2500,
            primitive_power_permille: 0,
            ducats_loan_cost_milli: 5_000,
            max_ducats_loans: 5,
            truce_months: 60,
            scaled_truce_months: 120,
            annul_alliance_months: 120,
        }
    }
}

impl PeaceRules {
    /// 在剩余战争分（千分点）内可选的贷款份数，也受条款本身的档位上限约束。
    pub(crate) fn affordable_ducats_loans(&self, available_milli: i64) -> u32 {
        available_milli
            .max(0)
            .checked_div(i64::from(self.ducats_loan_cost_milli))
            .map_or(self.max_ducats_loans, |loans| {
                loans.min(i64::from(self.max_ducats_loans)) as u32
            })
    }

    fn truce_length(&self, cost_milli: i64, cap_milli: i64) -> u32 {
        let spent_milli = cost_milli.clamp(0, cap_milli) / SCALE * SCALE;
        let bonus = (i128::from(spent_milli) * i128::from(self.scaled_truce_months))
            / i128::from(cap_milli.max(1));
        self.truce_months
            .saturating_add(bonus as u32)
            .saturating_add(1)
    }

    pub(crate) fn truce_expiry(
        &self,
        signed_on: GameDate,
        cost_milli: i64,
        cap_milli: i64,
    ) -> Option<GameDate> {
        truce_expiry_after_months(signed_on, self.truce_length(cost_milli, cap_milli))
    }
}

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
    PeaceRules::default().province_cost(development, capital, controlled_by_offerer)
}

impl PeaceRules {
    pub(crate) fn province_cost(
        &self,
        development: u64,
        capital: bool,
        controlled_by_offerer: bool,
    ) -> ProvinceCostBreakdown {
        let base = development_cost(development, SCALE as u32);
        let subtotal = if capital {
            scale_cost(base, i64::from(self.capital_province_permille))
        } else {
            base
        };
        let cost = if controlled_by_offerer {
            subtotal
        } else {
            scale_cost(subtotal, i64::from(self.non_occupied_province_permille))
        };
        ProvinceCostBreakdown {
            development: base,
            capital_extra: subtotal - base,
            total: scale_cost(cost, i64::from(self.demand_province_permille)),
        }
    }
}

pub(crate) fn development_cost(development: u64, per_development_milli: u32) -> i64 {
    i64::try_from(i128::from(development) * i128::from(per_development_milli)).unwrap_or(i64::MAX)
}

pub(crate) fn scale_cost(cost_milli: i64, permille: i64) -> i64 {
    i64::try_from(i128::from(cost_milli) * i128::from(permille) / i128::from(SCALE))
        .unwrap_or(i64::MAX)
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
    PeaceRules::default().truce_length(cost_points.saturating_mul(SCALE), MAX_WARSCORE_MILLI)
}

/// 到期日当天停战已经结束。生效区间是签订日到该日期的前一天。
/// 先按月数推进，再把日对齐到 1 日并多加一天，与脚本停战的月末观察一致。
pub fn truce_expiry(signed_on: GameDate, cost_points: i64) -> Option<GameDate> {
    truce_expiry_after_months(signed_on, truce_months(cost_points))
}

fn truce_expiry_after_months(signed_on: GameDate, months: u32) -> Option<GameDate> {
    let arrived = signed_on.checked_add_months(months)?;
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
    /// 该省由受领国承担的非战争目标费用。
    pub diplomatic_power: u32,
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
    pub special_terms: &'a [String],
}

/// 送到玩家席位的和约。报价只锁定双方同意的条款，签约时再核对战况。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PeaceOffer {
    pub war_id: u32,
    pub proposer: String,
    pub target: String,
    pub sent_on: GameDate,
    pub terms: crate::query::OwnedPeaceTerms,
    pub ducats: crate::Money,
    pub cost_milli: i64,
    pub diplomatic_power: u32,
    pub separate: bool,
}

/// 条款是否合法、能否接受，以及接受后的停战到期日。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PeaceQuote {
    pub prestige_lost_milli: i32,
    /// 受领国签约时需支付的整点外交点数。
    pub diplomatic_power: u32,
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
    pub ducats_loan_cost_milli: i64,
    pub max_ducats_loans: u32,
    pub annul_alliances: Vec<(String, i64)>,
    pub return_cores: Vec<(u32, String, i64)>,
    /// 可用特殊条款的脚本 ID、战争分千分点及外交点数。带目标的条款使用 ID:国家标签。
    pub special_terms: Vec<(String, i64, u32)>,
}

/// Additional treaty failures exposed by the treaty quote and normal commands.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TreatyError {
    #[error("this peace offer is no longer available")]
    InvalidOffer,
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
    #[error("the selected peace terms are unavailable or incompatible")]
    InvalidSpecialTerm,
    #[error("not enough diplomatic power to sign these terms")]
    InsufficientDiplomaticPower,
    #[error("no diplomat is available")]
    NoDiplomat,
}

impl TreatyError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::InvalidOffer => "peace.invalid_offer",
            Self::Peace(error) => error.error_code(),
            Self::NotWarLeader => "peace.not_war_leader",
            Self::SubjectSeparatePeace => "peace.subject_separate_peace",
            Self::CoalitionSeparatePeace => "peace.coalition_separate_peace",
            Self::InvalidAllianceAnnulment => "peace.invalid_alliance_annulment",
            Self::InvalidCoreReturn => "peace.invalid_core_return",
            Self::InvalidSpecialTerm => "peace.invalid_special_term",
            Self::InsufficientDiplomaticPower => "peace.insufficient_diplomatic_power",
            Self::NoDiplomat => "diplomacy_no_diplomat",
        }
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PeaceError {
    #[error("a single peace option exceeds the diplomatic power limit")]
    PowerOverLimit,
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
    #[error("requested loan shares exceed the treaty limit: {ducats_loans}")]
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
    #[error("offered tribute exceeds the war score limit")]
    TributeOverLimit,
    #[error("demanded tribute exceeds the war score limit")]
    DemandOverLimit,
    #[error("truce date is outside the game calendar")]
    DateOutOfRange,
}

impl PeaceError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::PowerOverLimit => "peace.power_over_limit",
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
