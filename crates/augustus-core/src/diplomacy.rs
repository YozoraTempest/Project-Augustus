// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::GameDate;

mod liberty;
mod opinions;
mod rivals;
mod subject_types;
mod subject_upgrades;
mod war_goals;
pub use liberty::LibertyRules;
pub use opinions::{OpinionRule, OpinionRules};
pub use rivals::RivalRules;
pub use subject_types::{SubjectTargetPermissions, SubjectTypeRules};
pub use subject_upgrades::{SubjectUpgradeError, SubjectUpgradeRules};
pub use war_goals::{WarGoalFactors, WarGoalRules, WarGoalSide};

pub const BASE_DIPLOMATS: usize = 2;
pub const BASE_RELATION_SLOTS: usize = 4;
pub const DIPLOMAT_RETURN_DAYS: u32 = 15;

pub(crate) const MAX_AE_MILLI: i32 = 1_000_000;
pub(crate) const AE_YEARLY_DECAY_MILLI: u32 = 2_000;
pub(crate) const COALITION_JOIN_AE_MILLI: i32 = 50_000;
pub(crate) const COALITION_LEAVE_AE_MILLI: i32 = 30_000;
pub(crate) const COALITION_MIN_MEMBERS: usize = 4;

pub(crate) const IMPROVE_MONTHLY_MILLI: i32 = 3_000;
pub(crate) const IMPROVE_LIMIT_MILLI: i32 = 100_000;
pub(crate) const IMPROVE_DECAY_MILLI: i32 = 3_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpinionModifierKind {
    GreatPower,
    ImprovedRelations,
    DishonoredCall,
    AggressiveExpansion,
    Insulted,
    ScornfullyInsulted,
    TributaryBrokeFree,
    TributaryAbandoned,
    Named {
        id: String,
        expires_on: Option<GameDate>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpinionModifier {
    pub kind: OpinionModifierKind,
    pub value_milli: i32,
    pub yearly_decay_milli: u32,
    pub max_abs_milli: u32,
}

impl OpinionModifier {
    pub(crate) fn stacked_value(&self, previous: i32) -> i32 {
        (i64::from(self.value_milli) + i64::from(previous)).max(-i64::from(self.max_abs_milli))
            as i32
    }

    pub(crate) fn decay(&mut self) {
        let remaining = self
            .value_milli
            .unsigned_abs()
            .saturating_sub(self.yearly_decay_milli);
        self.value_milli = (i64::from(remaining) * i64::from(self.value_milli.signum())) as i32;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiplomatTask {
    Idle,
    Returning {
        arrives_on: GameDate,
    },
    AnnexingSubject {
        subject: String,
    },
    ImprovingRelations {
        target: String,
    },
    FabricatingClaim {
        target_country: String,
        province: u32,
        started_on: GameDate,
        completes_on: GameDate,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpyMission {
    BuildSpyNetwork,
    Counterespionage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpyAssignment {
    pub mission: SpyMission,
    pub target: String,
    pub started_on: GameDate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiplomatPool {
    pub(crate) tasks: Vec<DiplomatTask>,
    // Private assignments reserve slots here. Only the espionage domain exports them.
    #[serde(skip)]
    pub(crate) spy_tasks: BTreeMap<usize, SpyAssignment>,
}

impl Default for DiplomatPool {
    fn default() -> Self {
        Self {
            tasks: vec![DiplomatTask::Idle; BASE_DIPLOMATS],
            spy_tasks: BTreeMap::new(),
        }
    }
}

impl DiplomatPool {
    /// Public assignments only. A reserved spy slot has no public assignment.
    pub fn tasks(&self) -> &[DiplomatTask] {
        &self.tasks
    }

    pub fn spy_tasks(&self) -> &BTreeMap<usize, SpyAssignment> {
        &self.spy_tasks
    }

    pub(crate) fn spy_slot(&self, target: &str, mission: SpyMission) -> Option<usize> {
        self.spy_tasks.iter().find_map(|(&slot, task)| {
            (task.target == target && task.mission == mission).then_some(slot)
        })
    }

    pub(crate) fn assign_spy(&mut self, index: usize, task: SpyAssignment) {
        self.assign(index, DiplomatTask::Idle);
        self.spy_tasks.insert(index, task);
    }

    pub(crate) fn available_slot(&self, date: GameDate, limit: usize) -> Option<usize> {
        // 容量减少不撤回已派任务。上限之外的在途任务仍占用名额。
        let mut free = None;
        let mut busy = 0;
        for (index, task) in self.tasks.iter().enumerate() {
            if (matches!(task, DiplomatTask::Idle) && !self.spy_tasks.contains_key(&index))
                || matches!(task, DiplomatTask::Returning { arrives_on } if *arrives_on <= date)
            {
                free.get_or_insert(index);
            } else {
                busy += 1;
            }
        }
        (busy < limit).then_some(free.unwrap_or(self.tasks.len()))
    }

    pub(crate) fn assign(&mut self, index: usize, task: DiplomatTask) {
        self.spy_tasks.remove(&index);
        if index == self.tasks.len() {
            self.tasks.push(task);
        } else {
            self.tasks[index] = task;
        }
    }

    pub(crate) fn finish_tasks(
        &mut self,
        date: GameDate,
    ) -> impl Iterator<Item = DiplomatTask> + '_ {
        self.tasks.iter_mut().filter_map(move |task| {
            let due = match task {
                DiplomatTask::Returning { arrives_on } => *arrives_on <= date,
                DiplomatTask::FabricatingClaim { completes_on, .. } => *completes_on <= date,
                _ => false,
            };
            due.then(|| std::mem::replace(task, DiplomatTask::Idle))
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubjectKind {
    Vassal,
    March,
    PersonalUnion,
    Colony,
}

impl SubjectKind {
    /// Canonical script ID for a relationship created from a coarse category.
    pub const fn script_id(self) -> &'static str {
        match self {
            Self::Vassal => "vassal",
            Self::March => "march",
            Self::PersonalUnion => "personal_union",
            Self::Colony => "colony",
        }
    }

    pub fn from_script_name(name: &str) -> Option<Self> {
        match name {
            "vassal" => Some(Self::Vassal),
            "march" => Some(Self::March),
            "personal_union" => Some(Self::PersonalUnion),
            "colony" | "crown_colony" | "private_enterprise" | "self_governing_colony" => {
                Some(Self::Colony)
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self", deny_unknown_fields)]
pub struct SubjectRelation {
    pub overlord: String,
    pub kind: SubjectKind,
    #[serde(default)]
    pub type_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takes_diplo_slot: Option<bool>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub upgrades: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub established_on: Option<GameDate>,
    #[serde(default)]
    pub tariff_delta_permille: i32,
    #[serde(default)]
    pub liberty_delta: i16,
    #[serde(skip)]
    pub officers: bool,
}

// An active mission changes the row shape. Older readers require a top-level
// overlord and must reject this row instead of silently dropping its expense.
impl Serialize for SubjectRelation {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Mission<'a> {
            #[serde(with = "SubjectRelation")]
            with_officers: &'a SubjectRelation,
        }
        if self.officers {
            Mission {
                with_officers: self,
            }
            .serialize(serializer)
        } else {
            Self::serialize(self, serializer)
        }
    }
}

impl<'de> Deserialize<'de> for SubjectRelation {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged, deny_unknown_fields)]
        enum Row {
            Ordinary(#[serde(with = "SubjectRelation")] SubjectRelation),
            Mission {
                #[serde(with = "SubjectRelation")]
                with_officers: SubjectRelation,
            },
        }
        Ok(match Row::deserialize(deserializer)? {
            Row::Ordinary(tie) => tie,
            Row::Mission { with_officers } => Self {
                officers: true,
                ..with_officers
            },
        })
    }
}

impl SubjectRelation {
    pub(crate) fn adjust_liberty_delta(&mut self, delta: i16) {
        self.liberty_delta = self.liberty_delta.saturating_add(delta).clamp(-100, 100);
    }

    /// The exact script ID, or the canonical ID for older relations without one.
    pub fn script_type_id(&self) -> &str {
        if self.type_id.is_empty() {
            self.kind.script_id()
        } else {
            &self.type_id
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnnexationProgress {
    pub overlord: String,
    pub started_on: GameDate,
    pub progress_dip_milli: u32,
    pub total_dip_milli: u32,
    #[serde(default)]
    pub paused: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnexationCancelReason {
    Manual,
    SubjectLost,
    SubjectKindChanged,
}

/// 外交规则。缺少声明时使用引擎默认值。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DiplomacyRules {
    pub marriage_modifiers: BTreeMap<crate::ModifierKey, crate::ModifierValue>,
    pub trade_refusal_permille: i64,
    pub dishonoured_alliance_days: u32,
    pub occupation_exhaustion_per_percent: crate::Money,
    pub peace: crate::PeaceRules,
    pub liberty: LibertyRules,
    pub opinions: OpinionRules,
    pub normal_trust_equilibrium: i32,
    pub rival_trust_equilibrium: i32,
    pub subject_trust_equilibrium: i32,
    pub war_goals: WarGoalRules,
    pub rivals: RivalRules,
    pub subject_types: BTreeMap<String, SubjectTypeRules>,
    pub subject_upgrades: BTreeMap<String, SubjectUpgradeRules>,
    #[serde(default)]
    pub succession: crate::SuccessionRules,
    #[serde(skip)]
    pub covert: crate::CovertTreatyRules,
    pub independence_cost_milli: Option<u32>,
    pub goal_cap_milli: u32,
    pub goal_tick_milli: u32,
    pub high_liberty_desire: u8,
    pub diploannex_liberty_threshold: u8,
    pub autonomy_at_diplo_annex_milli: u32,
    pub min_subject_years: u16,
    pub min_union_years: u16,
    pub annex_prestige_milli: i32,
    pub break_marriage_prestige_milli: i32,
    pub break_marriage_stability: i8,
    pub annex_min_opinion: i32,
    pub annex_dip_per_dev: u32,
    pub annex_min_cost_permille: i32,
    pub annex_base_monthly_dip: i32,
    pub annex_same_religion_bonus: i32,
    pub annex_same_culture_group_bonus: i32,
    pub annexed_dip_rep_penalty: i32,
    pub annexed_penalty_years: u16,
    pub colony_base_tariff_permille: u32,
    pub colony_trade_transfer_permille: u32,
}

impl Default for DiplomacyRules {
    fn default() -> Self {
        Self {
            marriage_modifiers: BTreeMap::new(),
            trade_refusal_permille: -50,
            dishonoured_alliance_days: 1800,
            occupation_exhaustion_per_percent: crate::Money::ZERO,
            peace: crate::PeaceRules::default(),
            liberty: LibertyRules::default(),
            opinions: OpinionRules::default(),
            normal_trust_equilibrium: 50,
            rival_trust_equilibrium: 30,
            subject_trust_equilibrium: 70,
            war_goals: WarGoalRules::default(),
            rivals: RivalRules::default(),
            subject_types: BTreeMap::new(),
            subject_upgrades: BTreeMap::new(),
            covert: Default::default(),
            diploannex_liberty_threshold: 50,
            independence_cost_milli: Some(22_500),
            goal_cap_milli: 25_000,
            goal_tick_milli: 400,
            high_liberty_desire: 50,
            autonomy_at_diplo_annex_milli: 60_000,
            succession: Default::default(),
            min_subject_years: 10,
            min_union_years: 50,
            annex_prestige_milli: 5_000,
            break_marriage_prestige_milli: -10_000,
            break_marriage_stability: -1,
            // 好感以点计，费用以每发展度外交点计，折扣后至少支付原价的一成。
            annex_min_opinion: 190,
            annex_dip_per_dev: 8,
            annex_min_cost_permille: 100,
            annex_base_monthly_dip: 2,
            annex_same_religion_bonus: 1,
            annex_same_culture_group_bonus: 1,
            annexed_dip_rep_penalty: -3,
            annexed_penalty_years: 10,
            colony_base_tariff_permille: 100,
            colony_trade_transfer_permille: 500,
        }
    }
}

type Pair = (String, String);

/// 同一个有序键既支持存档中的两段 String，也支持查询时借来的两个标签。
/// 比较顺序与元组一致。盟约和联姻按名称排序；单向关系保留双方顺序。
trait PairRef {
    fn tags(&self) -> (&str, &str);
}

impl<T: AsRef<str>> PairRef for (T, T) {
    fn tags(&self) -> (&str, &str) {
        (self.0.as_ref(), self.1.as_ref())
    }
}

impl<'a> std::borrow::Borrow<dyn PairRef + 'a> for Pair {
    fn borrow(&self) -> &(dyn PairRef + 'a) {
        self
    }
}

impl PartialEq for dyn PairRef + '_ {
    fn eq(&self, rhs: &Self) -> bool {
        self.tags() == rhs.tags()
    }
}

impl Eq for dyn PairRef + '_ {}

impl PartialOrd for dyn PairRef + '_ {
    fn partial_cmp(&self, rhs: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(rhs))
    }
}

impl Ord for dyn PairRef + '_ {
    fn cmp(&self, rhs: &Self) -> std::cmp::Ordering {
        self.tags().cmp(&rhs.tags())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiplomacyState {
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "crate::unique_map::deserialize"
    )]
    pub(crate) knowledge_sharing: BTreeMap<String, KnowledgeSharing>,
    #[serde(default)]
    pub(crate) succession: crate::SuccessionSyncSnapshot,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) annexations: BTreeMap<String, AnnexationProgress>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) annexed_subject_penalties: BTreeMap<String, GameDate>,

    #[serde(default)]
    pub(crate) alliances: BTreeSet<Pair>,
    /// Trade league member -> leader; the leader is represented by the membership rows.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "crate::unique_map::deserialize"
    )]
    pub(crate) trade_league_leaders: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) guarantees: BTreeSet<Pair>,
    #[serde(
        default,
        with = "pair_entries",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub(crate) alliance_cooldowns: BTreeMap<Pair, GameDate>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) coalitions: BTreeMap<String, BTreeSet<String>>,
    #[serde(default)]
    pub(crate) military_access: BTreeSet<Pair>,
    /// Direct tributary -> overlord. Excluded from ordinary subject mechanics.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[serde(default, deserialize_with = "crate::unique_map::deserialize")]
    pub(crate) tributary_overlords: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) tributary_offers: Vec<TributaryOffer>,
    pub(crate) last_tributary_offer: u64,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "crate::unique_map::deserialize"
    )]
    pub(crate) diplomatic_offers: BTreeMap<u64, DiplomaticOffer>,
    #[serde(default)]
    pub(crate) last_diplomatic_offer: u64,
    #[serde(
        default,
        serialize_with = "pair_entries::serialize",
        deserialize_with = "pair_entries::deserialize_unique",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub(crate) tributary_trust: BTreeMap<Pair, i32>,
    /// (欠人情国, 持有人情国)，单位千分点。
    #[serde(
        default,
        serialize_with = "pair_entries::serialize",
        deserialize_with = "pair_entries::deserialize_unique",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub(crate) favors_milli: BTreeMap<Pair, i32>,
    /// (观察国, 目标国) 相对当前关系基准的脚本信任偏移，单位千分点。
    #[serde(
        default,
        serialize_with = "pair_entries::serialize",
        deserialize_with = "pair_entries::deserialize_unique",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub(crate) scripted_trust_milli: BTreeMap<Pair, i32>,
    #[serde(default)]
    pub(crate) subjects: BTreeMap<String, SubjectRelation>,
    // 仅在当前事务内记录随原关系转移的自由欲来自哪个宗主。
    #[serde(skip)]
    pub(crate) transferred_subjects: BTreeMap<String, String>,
    #[serde(default, with = "pair_entries")]
    pub(crate) opinions: BTreeMap<Pair, Vec<OpinionModifier>>,
    #[serde(
        default,
        with = "pair_entries",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub(crate) insult_cbs: BTreeMap<Pair, GameDate>,
    #[serde(
        default,
        with = "pair_entries",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub(crate) insult_opinion_expirations: BTreeMap<Pair, GameDate>,
    #[serde(default)]
    pub(crate) diplomats: BTreeMap<String, DiplomatPool>,
    #[serde(default)]
    pub(crate) historical_friends: BTreeSet<Pair>,
    #[serde(default)]
    pub(crate) historical_rivals: BTreeSet<Pair>,
    #[serde(
        default,
        with = "pair_entries",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub(crate) rivals: BTreeMap<Pair, GameDate>,
    #[serde(
        default,
        with = "pair_entries",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub(crate) rival_bans: BTreeMap<Pair, GameDate>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) permanent_claims: BTreeMap<String, BTreeSet<u32>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) claims: BTreeMap<String, BTreeSet<u32>>,
}

/// 接收方为关系键。起止日由提议获准日和本局规则决定。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeSharing {
    pub sender: String,
    pub started_on: GameDate,
    pub expires_on: GameDate,
}

impl DiplomacyState {
    pub fn knowledge_sharing(&self, recipient: &str) -> Option<&KnowledgeSharing> {
        self.knowledge_sharing.get(recipient)
    }

    /// 按被吞并国查找进行中的吞并。
    pub fn annexations(&self) -> &BTreeMap<String, AnnexationProgress> {
        &self.annexations
    }

    /// 按宗主国查找外交声誉惩罚的到期日。
    pub fn annexed_subject_penalties(&self) -> &BTreeMap<String, GameDate> {
        &self.annexed_subject_penalties
    }

    pub fn coalition_members(&self, target: &str) -> Option<&BTreeSet<String>> {
        self.coalitions.get(target)
    }

    /// Aggressive expansion is a nonnegative magnitude, in thousandths of an opinion point.
    pub fn aggressive_expansion_milli(&self, observer: &str, target: &str) -> i32 {
        self.opinion_modifiers(observer, target)
            .iter()
            .filter(|m| m.kind == OpinionModifierKind::AggressiveExpansion)
            .map(|m| i64::from(m.value_milli))
            .sum::<i64>()
            .saturating_neg()
            .clamp(0, i64::from(MAX_AE_MILLI)) as i32
    }

    pub fn claims(&self, country: &str) -> Option<&BTreeSet<u32>> {
        self.claims.get(country)
    }

    pub fn add_claim(&mut self, country: &str, province: u32) {
        self.claims
            .entry(country.to_owned())
            .or_default()
            .insert(province);
    }

    pub fn has_permanent_claim(&self, tag: &str, id: u32) -> bool {
        self.permanent_claims
            .get(tag)
            .is_some_and(|ids| ids.contains(&id))
    }
    pub fn has_claim(&self, country: &str, province: u32) -> bool {
        self.claims(country)
            .is_some_and(|claims| claims.contains(&province))
    }

    /// 按省份编号列出持有宣称的国家，只检查已有宣称的国家。
    pub fn claimants(&self, province: u32) -> impl Iterator<Item = &str> {
        self.claims
            .iter()
            .filter(move |(_, ids)| ids.contains(&province))
            .map(|(tag, _)| tag.as_str())
    }

    pub fn add_alliance(&mut self, left: &str, right: &str) {
        self.alliances.insert(alliance_key(left, right));
    }

    pub fn alliance_cooldown_until(&self, left: &str, right: &str) -> Option<GameDate> {
        self.alliance_cooldowns
            .get(&alliance_tags(left, right) as &dyn PairRef)
            .copied()
    }

    pub fn throne_trust_delta(&self, observer: &str, target: &str) -> i32 {
        self.succession
            .trust
            .get(&(observer.into(), target.into()))
            .copied()
            .unwrap_or_default()
    }
    pub fn allied(&self, left: &str, right: &str) -> bool {
        self.alliances
            .contains(&alliance_tags(left, right) as &dyn PairRef)
    }

    /// Records historical membership. Each country belongs to at most one league;
    /// repeating the same leader/member pair is accepted.
    pub fn add_opening_trade_league_member(&mut self, leader: &str, member: &str) -> bool {
        if leader == member
            || self.trade_league_leaders.contains_key(leader)
            || self.trade_league_members(member).next().is_some()
        {
            return false;
        }
        self.trade_league_leaders
            .entry(member.to_owned())
            .or_insert_with(|| leader.to_owned())
            == leader
    }

    /// Remove a participant. A departing leader dissolves the league unless a
    /// successor has first been selected from its own members.
    pub fn leave_trade_league(&mut self, tag: &str) {
        self.trade_league_leaders
            .retain(|member, leader| member != tag && leader != tag);
    }

    pub fn change_trade_league_leader(&mut self, old: &str, new: &str) -> bool {
        if self
            .trade_league_leaders
            .get(new)
            .is_none_or(|leader| leader != old)
        {
            return false;
        }
        self.trade_league_leaders.remove(new);
        for leader in self
            .trade_league_leaders
            .values_mut()
            .filter(|id| *id == old)
        {
            new.clone_into(leader);
        }
        self.trade_league_leaders.insert(old.into(), new.into());
        true
    }

    /// Returns the country's league leader, including the country itself if it leads a league.
    pub fn trade_league_leader(&self, country: &str) -> Option<&str> {
        self.trade_league_leaders
            .get(country)
            .or_else(|| {
                self.trade_league_leaders
                    .values()
                    .find(|leader| leader.as_str() == country)
            })
            .map(String::as_str)
    }

    /// Lists the given leader's members in tag order, excluding the leader itself.
    pub fn trade_league_members<'a>(&'a self, leader: &'a str) -> impl Iterator<Item = &'a str> {
        self.trade_league_leaders
            .iter()
            .filter_map(move |(member, tag)| (tag.as_str() == leader).then_some(member.as_str()))
    }

    /// Lists the other countries bound to defend this country by league membership.
    pub fn trade_league_defenders<'a>(
        &'a self,
        defender: &'a str,
    ) -> impl Iterator<Item = &'a str> {
        self.trade_league_leader(defender)
            .into_iter()
            .flat_map(move |leader| {
                std::iter::once(leader).chain(self.trade_league_members(leader))
            })
            .filter(move |&tag| tag != defender)
    }

    /// 记录两个不同国家的双向王室联姻，重复声明只记录一次。
    pub fn add_royal_marriage(&mut self, left: &str, right: &str) {
        if !self.married(left, right) {
            self.add_historical_marriage(left, right, GameDate::new(1, 1, 1).unwrap());
        }
    }

    /// 查询两个国家间是否有王室联姻，标签顺序不影响结果。
    pub fn married(&self, left: &str, right: &str) -> bool {
        self.succession
            .marriages
            .contains_key(&alliance_tags(left, right) as &dyn PairRef)
    }

    /// 记录一个国家对另一国独立的保障，不添加反向关系。
    pub fn add_guarantee(&mut self, guarantor: &str, protected: &str) {
        if guarantor != protected {
            self.guarantees
                .insert((guarantor.to_owned(), protected.to_owned()));
        }
    }

    /// 查询保障国是否承诺保护指定国家。
    pub fn guarantees(&self, guarantor: &str, protected: &str) -> bool {
        self.guarantees
            .contains(&(guarantor, protected) as &dyn PairRef)
    }

    pub(crate) fn allies_of<'a>(&'a self, country: &'a str) -> impl Iterator<Item = &'a str> {
        self.alliances.iter().filter_map(move |(a, b)| {
            if a == country {
                Some(b.as_str())
            } else if b == country {
                Some(a.as_str())
            } else {
                None
            }
        })
    }

    pub(crate) fn historical_friend(&self, observer: &str, target: &str) -> bool {
        self.historical_friends
            .contains(&(observer, target) as &dyn PairRef)
    }

    pub fn historical_rival(&self, observer: &str, target: &str) -> bool {
        self.historical_rivals
            .contains(&(observer, target) as &dyn PairRef)
    }

    /// 指定方向的现任宿敌。历史宿怨另计，不占用槽位。
    pub fn rival(&self, observer: &str, target: &str) -> bool {
        self.rival_since(observer, target).is_some()
    }

    pub fn rival_since(&self, observer: &str, target: &str) -> Option<GameDate> {
        self.rivals
            .get(&(observer, target) as &dyn PairRef)
            .copied()
    }

    pub fn rival_banned_until(&self, observer: &str, target: &str) -> Option<GameDate> {
        self.rival_bans
            .get(&(observer, target) as &dyn PairRef)
            .copied()
    }

    /// 敌对国是反向关系：对方将本国设为了宿敌。
    pub fn enemy(&self, observer: &str, target: &str) -> bool {
        self.rival(target, observer)
    }

    pub fn rivals_of<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a str> {
        self.rivals
            .range((tag.to_owned(), String::new())..)
            .take_while(move |((actor, _), _)| actor == tag)
            .map(|((_, target), _)| target.as_str())
    }

    pub fn enemies_of<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a str> {
        self.rivals
            .keys()
            .filter_map(move |(actor, target)| (target == tag).then_some(actor.as_str()))
    }

    pub fn has_military_access(&self, grantee: &str, grantor: &str) -> bool {
        self.military_access
            .contains(&(grantee, grantor) as &dyn PairRef)
    }

    /// Records passage for the grantee's armies; military access does not grant shared sight.
    pub fn grant_military_access(&mut self, grantee: &str, grantor: &str) {
        self.military_access
            .insert((grantee.into(), grantor.into()));
    }

    pub(crate) fn subject_group_contains(&self, country: &str, root: &str) -> bool {
        let mut current = country;
        while let Some(relation) = self.subject(current) {
            current = &relation.overlord;
            if current == root {
                return true;
            }
        }
        false
    }

    /// Import a direct historical tie. Conflicting overlords and nested
    /// tributaries are unsupported, while identical declarations coalesce.
    pub fn add_opening_tributary(&mut self, overlord: &str, tributary: &str) -> bool {
        if overlord == tributary
            || self.subject(tributary).is_some()
            || self.subject(overlord).is_some()
            || self.tributary_overlord(overlord).is_some()
            || self
                .tributary_overlords
                .values()
                .any(|tag| tag == tributary)
        {
            return false;
        }
        self.tributary_overlords
            .entry(tributary.into())
            .or_insert_with(|| overlord.into())
            == overlord
    }

    pub fn tributary_offers(&self) -> &[TributaryOffer] {
        &self.tributary_offers
    }

    /// Only the directional change from voluntary tributary diplomacy.
    pub fn tributary_trust_delta(&self, observer: &str, target: &str) -> i32 {
        self.tributary_trust
            .get(&(observer, target) as &dyn PairRef)
            .copied()
            .unwrap_or_default()
    }

    /// 按国家标签读取 debtor 欠 creditor 的人情千分点，未记录时为 0。
    pub fn favors_owed_milli(&self, debtor: &str, creditor: &str) -> i32 {
        self.favors_milli
            .get(&(debtor, creditor) as &dyn PairRef)
            .copied()
            .unwrap_or_default()
    }

    /// 按国家标签读取 observer 对 target 的脚本信任偏移千分点，未记录时为 0。
    pub fn scripted_trust_delta_milli(&self, observer: &str, target: &str) -> i32 {
        self.scripted_trust_milli
            .get(&(observer, target) as &dyn PairRef)
            .copied()
            .unwrap_or_default()
    }

    pub fn tributary_overlord(&self, tributary: &str) -> Option<&str> {
        self.tributary_overlords.get(tributary).map(String::as_str)
    }

    pub fn add_subject(&mut self, overlord: &str, subject: &str, kind: SubjectKind) {
        self.add_subject_since(overlord, subject, kind, None);
    }

    pub fn add_subject_since(
        &mut self,
        overlord: &str,
        subject: &str,
        kind: SubjectKind,
        established_on: Option<GameDate>,
    ) {
        self.insert_subject(
            overlord,
            subject,
            kind,
            kind.script_id(),
            None,
            established_on,
        );
    }

    /// Create an ordinary relation using the specific type loaded from the content.
    pub fn add_subject_type_since(
        &mut self,
        overlord: &str,
        subject: &str,
        rules: &SubjectTypeRules,
        established_on: Option<GameDate>,
    ) {
        if matches!(rules.type_id.as_str(), "" | "default" | "tributary_state") {
            return;
        }
        self.insert_subject(
            overlord,
            subject,
            rules.kind,
            &rules.type_id,
            Some(rules.takes_diplo_slot),
            established_on,
        );
    }

    fn insert_subject(
        &mut self,
        overlord: &str,
        subject: &str,
        kind: SubjectKind,
        type_id: &str,
        takes_diplo_slot: Option<bool>,
        established_on: Option<GameDate>,
    ) {
        if overlord == subject || self.subject_group_contains(overlord, subject) {
            return;
        }
        self.tributary_overlords.remove(subject);
        self.tributary_overlords.retain(|_, owner| owner != subject);
        self.tributary_offers
            .retain(|o| o.actor != subject && o.target != subject);
        self.transferred_subjects.remove(subject);
        self.subjects.insert(
            subject.to_owned(),
            SubjectRelation {
                overlord: overlord.to_owned(),
                type_id: type_id.to_owned(),
                takes_diplo_slot,
                upgrades: BTreeSet::new(),
                established_on,
                tariff_delta_permille: 0,
                liberty_delta: 0,
                officers: false,
                kind,
            },
        );
    }

    pub fn subject(&self, tag: &str) -> Option<&SubjectRelation> {
        self.subjects.get(tag)
    }

    pub fn subject_pair(&self, left: &str, right: &str) -> bool {
        self.subject(left).is_some_and(|tie| tie.overlord == right)
            || self.subject(right).is_some_and(|tie| tie.overlord == left)
    }

    pub fn add_historical_friend(&mut self, observer: &str, target: &str) {
        self.historical_friends
            .insert((observer.to_owned(), target.to_owned()));
    }

    pub fn add_historical_rival(&mut self, observer: &str, target: &str) {
        self.historical_rivals
            .insert((observer.to_owned(), target.to_owned()));
    }

    pub fn add_opinion_modifier(
        &mut self,
        observer: &str,
        target: &str,
        mut modifier: OpinionModifier,
    ) {
        let max_abs = i64::from(modifier.max_abs_milli);
        modifier.value_milli = i64::from(modifier.value_milli).clamp(-max_abs, max_abs) as i32;
        self.opinions
            .entry((observer.to_owned(), target.to_owned()))
            .or_default()
            .push(modifier);
    }

    pub fn opinion_modifiers(&self, observer: &str, target: &str) -> &[OpinionModifier] {
        self.opinions
            .get(&(observer, target) as &dyn PairRef)
            .map_or(&[], Vec::as_slice)
    }

    pub fn insult_cb_until(&self, attacker: &str, defender: &str) -> Option<GameDate> {
        self.insult_cbs
            .get(&(attacker, defender) as &dyn PairRef)
            .copied()
    }

    pub fn diplomat_pool(&self, tag: &str) -> DiplomatPool {
        self.diplomats.get(tag).cloned().unwrap_or_default()
    }

    fn relation_partners(&self) -> impl Iterator<Item = (&str, &str)> {
        self.alliances
            .iter()
            .chain(self.succession.marriages.keys())
            .flat_map(|(left, right)| {
                [
                    (left.as_str(), right.as_str()),
                    (right.as_str(), left.as_str()),
                ]
            })
            .chain(
                self.subjects
                    .iter()
                    .filter(|(_, tie)| {
                        tie.takes_diplo_slot
                            .unwrap_or(tie.kind != SubjectKind::Colony)
                    })
                    .flat_map(|(subject, tie)| {
                        let pair = (subject.as_str(), tie.overlord.as_str());
                        [pair, (pair.1, pair.0)]
                    }),
            )
            .chain(
                self.military_access
                    .iter()
                    .chain(&self.guarantees)
                    .map(|(actor, target)| (actor.as_str(), target.as_str())),
            )
    }

    pub fn used_relation_slots(&self, tag: &str) -> usize {
        self.relation_partners()
            .filter_map(|(country, partner)| (country == tag).then_some(partner))
            .collect::<BTreeSet<_>>()
            .len()
    }

    pub(crate) fn monthly_relation_slot_penalties(
        &self,
        limit: impl Fn(&str) -> usize,
    ) -> BTreeMap<&str, u32> {
        let mut partners = BTreeMap::<_, BTreeSet<_>>::new();
        for (country, partner) in self.relation_partners() {
            partners.entry(country).or_default().insert(partner);
        }
        partners
            .into_iter()
            .filter_map(|(country, partners)| {
                let penalty = partners.len().saturating_sub(limit(country)) as u32;
                (penalty != 0).then_some((country, penalty))
            })
            .collect()
    }
}

pub(crate) fn alliance_key(left: &str, right: &str) -> Pair {
    let (a, b) = alliance_tags(left, right);
    (a.to_owned(), b.to_owned())
}

fn alliance_tags<'a>(left: &'a str, right: &'a str) -> (&'a str, &'a str) {
    if left < right {
        (left, right)
    } else {
        (right, left)
    }
}

// JSON object keys cannot represent country pairs. Serialize ordered map entries as a list.
pub(crate) mod pair_entries {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub(crate) fn serialize<S: Serializer, T: Serialize, K: Serialize>(
        entries: &BTreeMap<K, T>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(entries)
    }

    pub(crate) fn deserialize_unique<
        'de,
        D: Deserializer<'de>,
        T: Deserialize<'de>,
        K: Deserialize<'de> + Ord,
    >(
        deserializer: D,
    ) -> Result<BTreeMap<K, T>, D::Error> {
        let mut values = BTreeMap::new();
        for (key, value) in Vec::<(K, T)>::deserialize(deserializer)? {
            if values.insert(key, value).is_some() {
                return Err(serde::de::Error::custom("duplicate composite key"));
            }
        }
        Ok(values)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<Pair, T>, D::Error> {
        Ok(Vec::<(Pair, T)>::deserialize(deserializer)?
            .into_iter()
            .collect())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiplomaticAction {
    RoyalMarriage,
    BreakMarriage,
    ClaimThrone,
    AcceptSuccession,
    DeclineSuccession,
    OfferAlliance,
    BreakAlliance,
    RequestMilitaryAccess,
    CancelMilitaryAccess,
    SendImproveRelations,
    RecallDiplomat,
    DemandVassalization,
    ReleaseSubject,
    SendInsult,
    SendScornfulInsult,
    StartAnnexation,
    CancelAnnexation,
    OfferTributary,
    AskForTributary,
    BreakTributary,
    BreakRoyalMarriage,
    Guarantee,
    RevokeGuarantee,
    OfferMilitaryAccess,
    RevokeMilitaryAccess,
    OfferKnowledgeSharing,
    CancelKnowledgeSharing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TributaryOffer {
    pub id: u64,
    pub actor: String,
    pub target: String,
    pub action: DiplomaticAction,
    pub sent_on: GameDate,
    pub expires_on: GameDate,
}

/// The recipient only answers an existing offer. The sender and terms come from authority state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiplomaticOffer {
    pub id: u64,
    pub actor: String,
    pub target: String,
    pub kind: DiplomaticOfferKind,
    pub sent_on: GameDate,
    pub expires_on: GameDate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiplomaticOfferKind {
    Native(DiplomaticAction),
    Scripted(String),
    DefenderCall {
        war_id: u32,
        religion: String,
        generation: u64,
    },
}

impl TributaryOffer {
    pub(crate) fn between(&self, a: &str, b: &str) -> bool {
        (self.actor == a && self.target == b) || (self.actor == b && self.target == a)
    }
}

impl DiplomaticAction {
    /// Returns the scripted rules' identifier for an action backed by a declaration.
    pub fn script_id(self) -> Option<&'static str> {
        Some(match self {
            Self::OfferKnowledgeSharing => "knowledge_sharing",
            Self::RoyalMarriage => "royal_marriage",
            Self::BreakMarriage | Self::BreakRoyalMarriage => "break_marriage",
            Self::OfferAlliance => "allianceaction",
            Self::BreakAlliance => "break_alliance",
            Self::RequestMilitaryAccess => "milaccess",
            Self::SendImproveRelations => "improve_relation",
            Self::DemandVassalization => "vassalaction",
            Self::SendInsult | Self::SendScornfulInsult => "insultaction",
            Self::StartAnnexation => "annexationaction",
            Self::OfferTributary => "tributary_state_action",
            Self::AskForTributary => "ask_for_tributary_state_action",
            Self::Guarantee => "guaranteeaction",
            Self::OfferMilitaryAccess => "offermilaccess",
            _ => return None,
        })
    }

    pub(crate) fn is_tributary(self) -> bool {
        matches!(
            self,
            Self::OfferTributary | Self::AskForTributary | Self::BreakTributary
        )
    }

    /// Returns whether the recipient can refuse a legal diplomatic offer.
    pub fn needs_acceptance(self) -> bool {
        matches!(
            self,
            Self::RoyalMarriage
                | Self::OfferAlliance
                | Self::RequestMilitaryAccess
                | Self::DemandVassalization
                | Self::OfferTributary
                | Self::AskForTributary
                | Self::OfferMilitaryAccess
                | Self::OfferKnowledgeSharing
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AcceptanceFactor {
    DiplomaticReputation,
    Base,
    Opinion,
    SameReligion,
    ExistingAlliances,
    TargetAtWar,
    RelativeArmyStrength,
    AlliedOrSubject,
    AtWar,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptanceReason {
    pub factor: AcceptanceFactor,
    pub score: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiplomaticQuote<Code = &'static str> {
    pub allowed: bool,
    pub accepted: bool,
    pub score: i32,
    pub reasons: Vec<AcceptanceReason>,
    pub error_code: Option<Code>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DiplomacyError {
    #[error("invalid dynastic action")]
    InvalidDynasticAction,
    #[error("diplomatic script requirements not met")]
    ScriptRequirements,
    #[error(transparent)]
    ScriptEffect(crate::script::ScriptError),
    #[error("knowledge sharing is unavailable")]
    KnowledgeSharingUnavailable,
    #[error("tributary relationship unavailable")]
    TributaryUnavailable,
    #[error("no matching live tributary offer")]
    InvalidTributaryOffer,
    #[error("no matching live diplomatic invitation")]
    InvalidOffer,
    #[error("this diplomatic invitation is already pending")]
    PendingOffer,
    #[error("subject not annexable")]
    SubjectNotAnnexable,
    #[error("subject too young")]
    SubjectTooYoung,
    #[error("opinion too low")]
    OpinionTooLow,
    #[error("liberty desire too high")]
    LibertyDesireTooHigh,
    #[error("at war")]
    AtWar,
    #[error("already annexing")]
    AlreadyAnnexing,
    #[error("not annexing")]
    NotAnnexing,
    #[error("no free diplomat")]
    NoFreeDiplomat,

    #[error(transparent)]
    Treaty(crate::peace::TreatyError),
    #[error(transparent)]
    WarAction(crate::WarActionError),
    #[error("unknown country")]
    UnknownCountry,
    #[error("claim target must be a foreign bordering province")]
    InvalidClaimTarget,
    #[error("the country already has or is fabricating that claim")]
    DuplicateClaim,
    #[error("cannot perform a diplomatic action with the same country")]
    SameCountry,
    #[error("no diplomat is available")]
    NoDiplomat,
    #[error("the diplomat cannot return within the game calendar")]
    ReturnDateOutOfRange,
    #[error("the subject cannot perform this action independently")]
    SubjectRestricted,
    #[error("these countries are already allies")]
    AlreadyAllied,
    #[error("the alliance cannot be re-formed until {until}")]
    AllianceCooldown { until: GameDate },
    #[error("the country does not meet the conditions to join this coalition")]
    CoalitionIneligible,
    #[error("the country is already in this coalition")]
    AlreadyInCoalition,
    #[error("the country is not in this coalition")]
    NotInCoalition,
    #[error("these countries are not allies")]
    NotAllied,
    #[error("these countries already have a royal marriage")]
    AlreadyMarried,
    #[error("these countries do not have a royal marriage")]
    NotMarried,
    #[error("a government does not permit royal marriages")]
    MarriageGovernment,
    #[error("the actor is already guaranteeing the target's independence")]
    AlreadyGuaranteeing,
    #[error("the actor is not guaranteeing the target's independence")]
    NotGuaranteeing,
    #[error("the target already guarantees the actor's independence")]
    ReverseGuarantee,
    #[error("military access is already granted")]
    AlreadyHasAccess,
    #[error("military access has not been granted")]
    NoAccess,
    #[error("a diplomat is already improving relations with this country")]
    AlreadyImproving,
    #[error("no diplomat is improving relations with this country")]
    NotImproving,
    #[error("the target already has an overlord")]
    AlreadySubject,
    #[error("the target is not this country's subject")]
    NotOverlord,
    #[error("the country has recently been insulted; another insult is possible on {until}")]
    InsultCooldown { until: GameDate },
    #[error("not enough prestige for the scornful insult")]
    InsufficientPrestige,
    #[error("the diplomatic action was refused")]
    Refused,
}

impl DiplomacyError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::ScriptRequirements => "diplomacy.script_requirements",
            Self::ScriptEffect(error) => error.error_code(),
            Self::KnowledgeSharingUnavailable => "diplomacy.knowledge_sharing_unavailable",
            Self::TributaryUnavailable => "diplomacy.tributary_unavailable",
            Self::InvalidTributaryOffer => "diplomacy.invalid_tributary_offer",
            Self::InvalidOffer => "diplomacy.invalid_offer",
            Self::PendingOffer => "diplomacy.pending_offer",
            Self::SubjectNotAnnexable => "diplomacy.subject_not_annexable",
            Self::SubjectTooYoung => "diplomacy.subject_too_young",
            Self::OpinionTooLow => "diplomacy.opinion_too_low",
            Self::LibertyDesireTooHigh => "diplomacy.liberty_desire_too_high",
            Self::AtWar => "diplomacy.at_war",
            Self::AlreadyAnnexing => "diplomacy.already_annexing",
            Self::NotAnnexing => "diplomacy.not_annexing",
            Self::NoFreeDiplomat => "diplomacy.no_free_diplomat",
            Self::WarAction(error) => error.error_code(),
            Self::Treaty(error) => error.error_code(),
            Self::InvalidDynasticAction => "diplomacy.invalid_dynastic_action",
            Self::UnknownCountry => "diplomacy_unknown_country",
            Self::InvalidClaimTarget => "diplomacy_invalid_claim_target",
            Self::DuplicateClaim => "diplomacy_duplicate_claim",
            Self::SameCountry => "diplomacy_same_country",
            Self::NoDiplomat => "diplomacy_no_diplomat",
            Self::ReturnDateOutOfRange => "diplomacy_return_date_out_of_range",
            Self::SubjectRestricted => "diplomacy_subject_restricted",
            Self::AlreadyAllied => "diplomacy_already_allied",
            Self::AllianceCooldown { .. } => "diplomacy_alliance_cooldown",
            Self::CoalitionIneligible => "diplomacy_coalition_ineligible",
            Self::AlreadyInCoalition => "diplomacy_already_in_coalition",
            Self::NotInCoalition => "diplomacy_not_in_coalition",
            Self::NotAllied => "diplomacy_not_allied",
            Self::AlreadyMarried => "diplomacy_already_married",
            Self::NotMarried => "diplomacy_not_married",
            Self::MarriageGovernment => "diplomacy_marriage_government",
            Self::AlreadyGuaranteeing => "diplomacy_already_guaranteeing",
            Self::NotGuaranteeing => "diplomacy_not_guaranteeing",
            Self::ReverseGuarantee => "diplomacy_reverse_guarantee",
            Self::AlreadyHasAccess => "diplomacy_already_has_access",
            Self::NoAccess => "diplomacy_no_access",
            Self::AlreadyImproving => "diplomacy_already_improving",
            Self::NotImproving => "diplomacy_not_improving",
            Self::AlreadySubject => "diplomacy_already_subject",
            Self::NotOverlord => "diplomacy_not_overlord",
            Self::InsultCooldown { .. } => "diplomacy_insult_cooldown",
            Self::InsufficientPrestige => "diplomacy_insufficient_prestige",
            Self::Refused => "diplomacy_refused",
        }
    }
}
