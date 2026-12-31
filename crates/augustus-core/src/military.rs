// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use rust_decimal::RoundingStrategy;
use serde::{Deserialize, Serialize};

use crate::combat::{CombatRules, RandomStream, UNSET_MORALE, UnitPips};
use crate::world::revolution::guard::{
    GuardCountry, GuardRules, RegimentClass,
    drill::{ArmyDrill, Drill, Professionalism},
};
use crate::world::snapshot::Shared;
use crate::{ArmyMovement, GameDate, ManpowerRules, Money};

/// 一个满编团的兵力；军队可以持有多个团，编组与兵种分别保存。
pub const REGIMENT_STRENGTH: u32 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitKind {
    Infantry,
    Cavalry,
    Artillery,
}

impl UnitKind {
    pub const ALL: [Self; 3] = [Self::Infantry, Self::Cavalry, Self::Artillery];

    /// 与存档和界面命令使用的标识一致。
    pub const fn id(self) -> &'static str {
        match self {
            Self::Infantry => "infantry",
            Self::Cavalry => "cavalry",
            Self::Artillery => "artillery",
        }
    }
}

fn unset_morale() -> u32 {
    UNSET_MORALE
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Regiment {
    #[serde(skip)]
    pub class: RegimentClass,
    #[serde(skip, default = "untrained")]
    pub(crate) drill: Drill,
    pub kind: UnitKind,
    pub strength: u32,
    /// 以千分之一点保存。旧档没有该字段时先占位，读入后改成满士气。
    #[serde(default = "unset_morale")]
    pub morale: u32,
    /// 本日尚未扣下的兵力。双方都算完后一次应用，避免先扣一方再用来反击。
    #[serde(default)]
    pub strength_pending: u32,
    /// 本日尚未扣下的士气，单位与 `morale` 相同。
    #[serde(default)]
    pub morale_pending: u32,
    /// 团的兵种身份。空字符串表示旧档，沿用所属国家当时的选择。
    #[serde(default)]
    pub unit: String,
    /// 团自己的点数。旧档没有时用所属国家的当前兵种。
    #[serde(default)]
    pub pips: Option<UnitPips>,
    /// A selection made during this regiment's battle takes effect on departure.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) refit_pending: bool,
}

fn untrained() -> Drill {
    Drill::restore((0, 0)).unwrap()
}

impl Regiment {
    pub fn drill_milli(&self) -> i32 {
        self.drill.capture().0
    }
    pub fn capture_drill(&self) -> (i32, i64) {
        self.drill.capture()
    }
    pub fn restore_drill(&mut self, saved: (i32, i64)) -> Result<(), crate::SaveError> {
        self.drill = Drill::restore(saved).ok_or(crate::SaveError::InvalidMilitary)?;
        Ok(())
    }
    /// 测试和直接驻军使用满士气占位。招募完成时写入规则中的实际满士气。
    pub fn fresh(kind: UnitKind, strength: u32) -> Self {
        Self {
            class: RegimentClass::Regular,
            drill: untrained(),
            kind,
            strength,
            morale: UNSET_MORALE,
            strength_pending: 0,
            morale_pending: 0,
            unit: String::new(),
            pips: None,
            refit_pending: false,
        }
    }

    pub(crate) fn effective_morale(&self, max: u32) -> u32 {
        if self.morale == UNSET_MORALE {
            max
        } else {
            self.morale
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Landing {
    pub destination: u32,
    pub task: crate::TimedTask,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Army {
    pub(crate) id: u32,
    pub country: String,
    /// 本国在役军队的名称序号，从 1 开始，其他军队解散时保持不变。
    #[serde(default)]
    pub country_number: u32,
    /// 建军省份，行军和登船时保留，供军名模板使用。
    #[serde(default)]
    pub home_province: u32,
    pub province: u32,
    pub regiments: Vec<Regiment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub landing: Option<Landing>,
    pub movement: Option<ArmyMovement>,
    /// 进行中的战斗。一支军队同时只属于一场战斗。
    #[serde(default)]
    pub(crate) battle_id: Option<u32>,
    /// 撤退标志 203。阻止新战斗和补员，不单独加快行军。
    #[serde(default)]
    pub(crate) retreating: bool,
    /// 溃退标志 204。缺失时沿用 203：本阶段的自动败退会同时写上两个标志。
    #[serde(default)]
    pub(crate) retreat_shattered: Option<bool>,
    /// 流放标志 207。停战后身处无法进入的土地时置位，沿任意陆地返回本国，抵达后清除。
    #[serde(default)]
    pub(crate) exiled: bool,
    /// 最近跨过的普通行军路段的起点，用于回退或处理中途启用的要塞。
    #[serde(default)]
    pub(crate) retreat_previous: Option<u32>,
    /// 进入当前要塞控制区前的省份。自然返程、离开控制区或战斗撤退时清除。
    #[serde(default)]
    pub(crate) retreat_return: Option<u32>,
    #[serde(default)]
    pub(crate) general: Option<u32>,
}

impl Army {
    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn general_id(&self) -> Option<u32> {
        self.general
    }

    pub fn battle_id(&self) -> Option<u32> {
        self.battle_id
    }

    pub fn is_retreating(&self) -> bool {
        self.retreating || self.is_shattered()
    }

    pub fn is_exiled(&self) -> bool {
        self.exiled
    }

    /// 204 才把速度加成加上。旧档只有 203 时视为两个标志一起存在。
    pub fn is_shattered(&self) -> bool {
        self.retreat_shattered.unwrap_or(self.retreating)
    }

    /// 仍有兵力的团的平均士气。没有活人时为零。
    pub fn average_morale(&self, max: u32) -> u32 {
        let mut total = 0_u64;
        let mut count = 0_u64;
        for regiment in &self.regiments {
            if regiment.strength == 0 {
                continue;
            }
            total += u64::from(regiment.effective_morale(max));
            count += 1;
        }
        total.checked_div(count).unwrap_or(0) as u32
    }

    pub fn strength(&self) -> u64 {
        self.regiments
            .iter()
            .map(|regiment| u64::from(regiment.strength))
            .sum()
    }

    /// 返回该兵种的团数和兵力合计。
    pub fn composition(&self, kind: UnitKind) -> (usize, u64) {
        self.regiments
            .iter()
            .filter(|regiment| regiment.kind == kind)
            .fold((0, 0), |(count, strength), regiment| {
                (count + 1, strength + u64::from(regiment.strength))
            })
    }

    /// 混编军队的行军速度由最慢的兵种决定。
    pub fn march_speed(&self, rules: &MilitaryRules) -> Money {
        self.regiments
            .iter()
            .map(|regiment| rules.speed(regiment.kind))
            .min()
            .expect("core_text")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recruitment {
    #[serde(default)]
    pub site_order: u64,
    #[serde(skip)]
    pub class: RegimentClass,
    // 发起招募时预留编号，读取存档或多省份同时完成都不会重复分配。
    pub(crate) army_id: u32,
    pub country: String,
    pub kind: UnitKind,
    pub started_on: GameDate,
    pub completes_on: GameDate,
    pub(crate) paid_cost: Money,
    pub(crate) paid_manpower: u64,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::military::paid_sailors"
    )]
    pub(crate) paid_sailors: Option<u32>,
    /// Model and pips are fixed when the order is accepted.
    #[serde(default)]
    pub unit: Option<(String, Option<UnitPips>)>,
}

pub(crate) fn paid_sailors<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<u32>, D::Error> {
    u32::deserialize(d).map(Some)
}
impl Recruitment {
    /// 订单编号，同时是这支部队完成时可能使用的军队编号。
    pub fn id(&self) -> u32 {
        self.army_id
    }

    /// 尚未到开始日的订单进度为零；进行中的订单按已过天数占本单工期的比例。
    pub fn progress(&self, date: GameDate) -> f64 {
        if date < self.started_on {
            return 0.0;
        }
        let total = self.started_on.days_until(self.completes_on);
        if total <= 0 {
            return 0.0;
        }
        let elapsed = total - date.days_until(self.completes_on).max(0);
        f64::from(elapsed) / f64::from(total) * 100.0
    }
}

/// 国家点数、将领能力和各军种免维护名额，由开局内容加载器填充。
#[derive(Debug, Clone, Serialize)]
pub struct OfficerRules {
    pub general_cost: u32,
    pub conquistador_cost: Option<u32>,
    pub admiral_cost: Option<u32>,
    pub regular_power: Money,
    pub explorer_power: Money,
    pub minimum_pips: u32,
    pub adulthood: u32,
    pub maintenance: u32,
    pub land_per_hundred: Money,
    pub navy_per_hundred: Money,
}

impl Default for OfficerRules {
    fn default() -> Self {
        Self {
            general_cost: 50,
            conquistador_cost: None,
            admiral_cost: None,
            regular_power: Money::ONE,
            explorer_power: Money::ONE,
            minimum_pips: 1,
            adulthood: 15,
            maintenance: 1,
            land_per_hundred: Money::ZERO,
            navy_per_hundred: Money::ZERO,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct WarCostRules {
    pub assault_cost: Option<u32>,
    pub assault_width: Option<u32>,
    pub assault_dice: Option<u32>,
    pub assault_attacker_loss: Option<Money>,
    pub assault_defender_loss: Option<Money>,
    pub capital_level: Option<i32>,
    pub city_growth: Option<Money>,
    pub manpower_growth: Option<Money>,
    pub blockaded: BTreeMap<crate::ModifierKey, crate::ModifierValue>,
    pub total_blockaded: BTreeMap<crate::ModifierKey, crate::ModifierValue>,
    pub war_taxes: BTreeMap<crate::ModifierKey, crate::ModifierValue>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MilitaryRules {
    pub war_costs: WarCostRules,
    pub officers: OfficerRules,
    /// 将领每项能力的上限，取自 NMilitary.LEADER_MAX_PIPS。
    pub leader_max_pips: u8,
    pub infantry_cost: Money,
    pub cavalry_cost: Money,
    pub infantry_days: u32,
    pub cavalry_days: u32,
    pub infantry_speed: Money,
    pub cavalry_speed: Money,
    pub artillery_cost: Money,
    pub artillery_days: u32,
    pub artillery_speed: Money,
    /// 取消招募时仍可全退金币的进度上界，恰好等于上界也全退。
    pub recruitment_full_refund_progress: Money,
    pub land_maintenance_factor: Money,
    /// 每团每月基础补员比例，来自 `MONTHLY_REINFORCE`。维护费滑条尚未接入，系数按满额计算。
    pub monthly_reinforce: Money,
    /// 补员费相对基础维护的倍数，来自 `EXTRA_LAND_REINFORCE_COST`。不乘超额维护。
    pub extra_land_reinforce_cost: Money,
    /// 省份补给上限的基础值，对应 defines 的 SUPPLYLIMIT_BASE_MULTIPLIER。
    pub supply_base: u32,
    /// 有陆地领土的国家获得一次，来自 static modifier `all_nations`。
    pub base_land_forcelimit: Money,
    pub base_naval_forcelimit: Money,
    pub development_naval_forcelimit: Money,
    pub naval_forcelimit_extra_cost_factor: Money,
    /// 本国每点发展度提供的陆军上限，来自 static modifier `development`，按有效自治度折减。
    pub development_land_forcelimit: Money,
    /// 超编时作用于全部基础军费的系数，来自 `LAND_FORCELIMIT_EXTRA_COST_FACTOR`。
    pub land_forcelimit_extra_cost_factor: Money,
    /// 贸易商品对本省提供的陆军上限，读取商品定义中的 `province.land_forcelimit`。
    pub goods_land_forcelimit: BTreeMap<String, Money>,
    /// 每点税收发展度加入的省份招募时间修正。
    pub tax_recruitment_time: Money,
    /// 和平开局陆军占已取整陆军上限的比例，来自 `STARTING_ARMY_SIZE`。0.75 表示 75%。
    pub starting_army_size: Money,
    /// 已经处于战争时使用的开局比例，来自 `STARTING_ARMY_SIZE_AT_WAR`。
    pub starting_army_size_at_war: Money,
    pub max_army_professionalism: Money,
    pub manpower: ManpowerRules,
    /// 基础陆战。放在结构末尾，避免和开局军队规模字段抢同一位置。
    pub combat: CombatRules,
}

/// 输入已包含兵种基础价与特殊团倍率，所有加成相加后才应用下限和金额精度。
pub(crate) fn recruitment_price(base: Money, modifier: Money) -> Money {
    let factor = (Money::ONE + modifier).max(Money::new(2, 1));
    (base * factor).trunc_with_scale(3)
}

impl MilitaryRules {
    pub fn cost(&self, kind: UnitKind) -> Money {
        match kind {
            UnitKind::Infantry => self.infantry_cost,
            UnitKind::Cavalry => self.cavalry_cost,
            UnitKind::Artillery => self.artillery_cost,
        }
    }

    pub fn recruitment_days(&self, kind: UnitKind) -> u32 {
        match kind {
            UnitKind::Infantry => self.infantry_days,
            UnitKind::Cavalry => self.cavalry_days,
            UnitKind::Artillery => self.artillery_days,
        }
    }

    /// 费用修正先相加，系数不低于 20%，再乘基础费用，按千分之一金币向零截断。
    pub fn modified_cost(&self, kind: UnitKind, modifier: Money) -> Money {
        recruitment_price(self.cost(kind), modifier)
    }

    /// 时间修正先相加后乘基础天数，向上取整，至少 1 天。
    pub fn modified_days(&self, kind: UnitKind, modifier: Money) -> u32 {
        let duration = Money::from(self.recruitment_days(kind)) * (Money::ONE + modifier);
        if duration <= Money::ZERO {
            return 1;
        }
        u32::try_from(duration.ceil()).expect("core_text").max(1)
    }

    pub fn speed(&self, kind: UnitKind) -> Money {
        match kind {
            UnitKind::Infantry => self.infantry_speed,
            UnitKind::Cavalry => self.cavalry_speed,
            UnitKind::Artillery => self.artillery_speed,
        }
    }

    pub fn manpower_cost(&self, kind: UnitKind) -> u64 {
        match kind {
            UnitKind::Infantry => self.manpower.infantry_cost,
            UnitKind::Cavalry => self.manpower.cavalry_cost,
            UnitKind::Artillery => u64::from(REGIMENT_STRENGTH),
        }
    }

    /// 地图距离除以兵种速度，向上取整为完整游戏日。
    pub fn travel_days(distance: u32, speed: Money) -> u32 {
        u32::try_from((Money::from(distance) / speed).ceil()).expect("core_text")
    }

    /// 年维护费使用兵种基础费用，不乘招募报价的修正。
    pub fn annual_maintenance(&self, kind: UnitKind) -> Money {
        self.cost(kind) * self.land_maintenance_factor
    }

    /// 实际补上的人数一次性扣款。精确到千分之一金币，尾数舍去，不并入月度维护。
    pub fn reinforcement_cost(&self, kind: UnitKind, men: u64) -> Money {
        if men == 0 {
            return Money::ZERO;
        }
        let amount =
            self.extra_land_reinforce_cost * self.land_maintenance_factor * Money::from(men)
                / Money::from(REGIMENT_STRENGTH)
                * self.cost(kind);
        amount.round_dp_with_strategy(3, RoundingStrategy::ToZero)
    }

    /// 超编超额年费加在全部基础军费上。取整上限为 0 时原公式不能相除，超额为零。
    pub fn excess_annual_maintenance(
        &self,
        base_annual: Money,
        regiments: u64,
        limit: u64,
    ) -> Money {
        if limit == 0 || regiments <= limit {
            return Money::ZERO;
        }
        let over = Money::from(regiments - limit);
        base_annual * over * self.land_forcelimit_extra_cost_factor / Money::from(limit)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecruitmentQuote {
    pub province: u32,
    pub country: String,
    pub kind: UnitKind,
    pub class: RegimentClass,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levy: Option<crate::revolution::guard::LevyCost>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::military::paid_sailors"
    )]
    pub sailors: Option<u32>,
    pub queue_tail: Option<u32>,
    pub quota: Option<crate::world::revolution::guard::quota::Quota>,
    pub eligibility_version: u64,
    pub cost: Money,
    pub manpower: u64,
    pub unit: String,
    pub pips: Option<UnitPips>,
    pub started_on: GameDate,
    pub completes_on: GameDate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecruitmentRefund {
    pub sailors: u32,
    pub cost: Money,
    pub manpower: u64,
}

fn default_next_battle_id() -> u32 {
    1
}

/// 一支军队跨日保留的战争任务。旧档没有该字段时为空。
/// 角色和每天重算一次是项目取舍；战力数值另见 `world::ai`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ArmyPlan {
    pub role: String,
    pub target: u32,
    pub muster: Option<u32>,
    pub since: GameDate,
}

/// 按军号排序的陆上军团表，登船时整行移入舰队货舱。
pub type ArmyRows = crate::world::rows::PagedRows<u32, Army>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MilitaryState {
    #[serde(
        default,
        skip_serializing_if = "crate::mercenaries::MercenarySyncSnapshot::is_empty"
    )]
    pub(crate) mercenaries: crate::mercenaries::MercenarySyncSnapshot,
    #[serde(default)]
    pub(crate) generals: Shared<BTreeMap<u32, Leader>>,
    #[serde(default = "first_general_id")]
    pub(crate) next_general_id: u32,
    #[serde(default)]
    pub(crate) general_random: RandomStream,
    pub(crate) armies: LandArmies,
    #[serde(skip)]
    pub(crate) guard_rules: Shared<GuardRules>,
    #[serde(skip)]
    pub(crate) guard_countries: Shared<BTreeMap<String, GuardCountry>>,
    #[serde(skip)]
    pub(crate) army_professionalism: Shared<BTreeMap<String, Professionalism>>,
    // 每省按完成顺序保存订单队列。
    pub(crate) recruitments: Shared<BTreeMap<u32, Vec<Recruitment>>>,
    pub(crate) next_army_id: u32,
    /// 进行中的战斗。旧档没有战斗，读入后为空。
    #[serde(default)]
    pub(crate) battles: Shared<BTreeMap<u32, crate::Battle>>,
    /// 每个省份保留最近一场已结束的战斗，供界面和读档后续算查询。
    #[serde(default)]
    pub(crate) battle_reports: Shared<BTreeMap<u32, crate::BattleReport>>,
    #[serde(default = "default_next_battle_id")]
    pub(crate) next_battle_id: u32,
    /// 骰子和退路加分共用一条可续算的序列。旧档从固定起点重新开始，不重掷已经保存的骰子。
    #[serde(default)]
    pub(crate) random: RandomStream,
    /// 围城检定单独取数，避免打乱野战骰序。
    #[serde(default)]
    pub(crate) siege_random: RandomStream,
    /// 非玩家交战国的跨日任务。决策日志本身不进存档。
    #[serde(default)]
    pub(crate) war_plans: Shared<BTreeMap<u32, ArmyPlan>>,
}

fn first_general_id() -> u32 {
    1
}

/// 指挥资格决定可分配的部队和探索权限。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaderKind {
    General,
    Conquistador,
    Admiral,
    Explorer,
}

impl LeaderKind {
    pub fn is_naval(self) -> bool {
        matches!(self, Self::Admiral | Self::Explorer)
    }
}

/// 剧本明确记载的将领任期，`until` 是其不再任职的第一天。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaderHistory {
    pub name: String,
    pub kind: LeaderKind,
    pub since: Option<crate::GameDate>,
    pub until: Option<crate::GameDate>,
    pub personality: Option<String>,
    pub court_role: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leader {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_admiral: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personality: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commissioned: Option<crate::GameDate>,
    pub country: String,
    pub fire: u8,
    pub shock: u8,
    pub maneuver: u8,
    pub siege: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<LeaderHistory>,
}

impl Leader {
    pub fn kind(&self) -> LeaderKind {
        self.history.as_ref().map_or(
            if self.is_admiral {
                LeaderKind::Admiral
            } else {
                LeaderKind::General
            },
            |h| h.kind,
        )
    }

    pub fn is_naval(&self) -> bool {
        self.kind().is_naval()
    }

    pub fn court_role(&self) -> Option<&str> {
        self.history.as_ref()?.court_role.as_deref()
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LeaderError {
    #[error(transparent)]
    Politics(#[from] crate::PoliticsError),
    #[error("army does not belong to this country")]
    Army,
    #[error("army must be stationary and outside hostile territory or combat")]
    Unavailable,
    #[error("general does not belong to this country")]
    General,
    #[error("leader already commands a unit")]
    Assigned,
    #[error("exploration is unavailable")]
    Exploration,
    #[error("officer recruitment is unavailable")]
    Recruitment,
    #[error("the ruler or heir cannot be dismissed")]
    Royal,
    #[error("court member is absent, underage or already a commander")]
    Court,
    #[error("fleet is not stationary in a controlled home port")]
    Fleet,
    #[error("general identifiers exhausted")]
    Limit,
}

impl LeaderError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::Politics(error) => error.error_code(),
            Self::Army => "leader.foreign_army",
            Self::Unavailable => "leader.army_unavailable",
            Self::General => "leader.foreign_general",
            Self::Assigned => "leader.already_assigned",
            Self::Exploration => "leader.exploration_unavailable",
            Self::Recruitment => "leader.recruitment_unavailable",
            Self::Royal => "leader.royal",
            Self::Court => "leader.court_unavailable",
            Self::Fleet => "leader.fleet_unavailable",
            Self::Limit => "leader.limit",
        }
    }
}

impl Default for MilitaryState {
    fn default() -> Self {
        Self {
            mercenaries: Default::default(),
            generals: Shared::default(),
            next_general_id: first_general_id(),
            general_random: RandomStream::default(),
            armies: LandArmies::default(),
            guard_rules: Default::default(),
            guard_countries: Default::default(),
            army_professionalism: Default::default(),
            recruitments: Shared::default(),
            next_army_id: 1,
            battles: Shared::default(),
            battle_reports: Shared::default(),
            next_battle_id: default_next_battle_id(),
            random: RandomStream::default(),
            siege_random: RandomStream::default(),
            war_plans: Shared::default(),
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RecruitmentError {
    #[error("guard recruitment unavailable")]
    GuardUnavailable,
    #[error("guard quota exhausted")]
    GuardFull,
    #[error("recruitment quote changed")]
    StaleQuote,
    #[error("unknown country")]
    UnknownCountry,
    #[error("recruitment requires an active land province")]
    InvalidProvince,
    #[error("recruitment requires an owned and controlled province")]
    NotOwnedAndControlled,
    #[error("province has another country's recruitment queue")]
    ForeignQueue,
    #[error("province has no active recruitment")]
    NotRecruiting,
    #[error("recruitment order was not found")]
    UnknownOrder,
    #[error("recruitment belongs to another country")]
    NotPlayerRecruitment,
    #[error("recruitment is already complete")]
    RecruitmentNotActive,
    #[error("insufficient treasury: required {cost}, available {available}")]
    InsufficientFunds { cost: Money, available: Money },
    #[error("insufficient manpower: required {cost}, available {available}")]
    InsufficientManpower { cost: u64, available: u64 },
    #[error("recruitment completion date is outside the game calendar")]
    DateOutOfRange,
    #[error("insufficient sailors: required {cost}, available {available}")]
    InsufficientSailors { cost: u32, available: u32 },
    #[error("army identifier limit reached")]
    ArmyLimit,
    #[error(
        "country {country} has no available {kind} unit in group {group} at technology level {level}"
    )]
    NoUnit {
        country: String,
        group: String,
        level: u32,
        kind: String,
    },
}

impl RecruitmentError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::GuardUnavailable => "recruitment.guard_unavailable",
            Self::GuardFull => "recruitment.guard_full",
            Self::StaleQuote => "recruitment.stale_quote",
            Self::UnknownCountry => "recruitment.unknown_country",
            Self::InvalidProvince => "recruitment.invalid_province",
            Self::NotOwnedAndControlled => "recruitment.not_owned_and_controlled",
            Self::ForeignQueue => "recruitment.foreign_queue",
            Self::NotRecruiting => "recruitment.not_recruiting",
            Self::UnknownOrder => "recruitment.unknown_order",
            Self::NotPlayerRecruitment => "recruitment.not_player_recruitment",
            Self::RecruitmentNotActive => "recruitment.not_active",
            Self::InsufficientFunds { .. } => "recruitment.insufficient_funds",
            Self::InsufficientManpower { .. } => "recruitment.insufficient_manpower",
            Self::DateOutOfRange => "recruitment.date_out_of_range",
            Self::InsufficientSailors { .. } => "recruitment.insufficient_sailors",
            Self::ArmyLimit => "recruitment.army_limit",
            Self::NoUnit { .. } => "recruitment.no_unit",
        }
    }
}

// 操练命令属于陆军驻军表。移出时（包括登船、歼灭）自动撤销，团的训练值随团走。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct LandArmies {
    rows: ArmyRows,
    #[serde(skip)]
    pub(crate) drilling: Shared<BTreeMap<u32, ArmyDrill>>,
}

impl std::ops::Deref for LandArmies {
    type Target = ArmyRows;
    fn deref(&self) -> &ArmyRows {
        &self.rows
    }
}
impl std::ops::DerefMut for LandArmies {
    fn deref_mut(&mut self) -> &mut ArmyRows {
        &mut self.rows
    }
}
impl LandArmies {
    pub(crate) fn remove(&mut self, id: &u32) -> Option<Army> {
        self.drilling.remove(id);
        self.rows.remove(id)
    }
}
