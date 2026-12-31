// SPDX-License-Identifier: GPL-3.0-only

//! Active wars, their participants, and bilateral truces.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::world::snapshot::Shared;
use crate::{GameDate, ShipKind};

/// 战争进行状态。首版只有进行中，结束后的记录不保存在这里。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarStatus {
    Ongoing,
}

impl WarStatus {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Ongoing => "ongoing",
        }
    }
}

/// 一场已结束战斗对战争进攻方的分数。合计限制在查询时计算，不写回本条。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BattleScore {
    province: u32,
    on: GameDate,
    /// 战争进攻方视角的千分点。正数表示进攻方因这场战斗领先。
    attacker_milli: i64,
    loser: String,
    losses: u64,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    participants: BTreeSet<String>,
}

impl BattleScore {
    pub(crate) fn new(
        province: u32,
        on: GameDate,
        attacker_milli: i64,
        loser: String,
        losses: u64,
        participants: BTreeSet<String>,
    ) -> Self {
        Self {
            province,
            on,
            attacker_milli,
            loser,
            losses,
            participants,
        }
    }

    pub fn province(&self) -> u32 {
        self.province
    }

    pub fn on(&self) -> GameDate {
        self.on
    }

    pub fn attacker_milli(&self) -> i64 {
        self.attacker_milli
    }

    pub fn loser(&self) -> &str {
        &self.loser
    }

    pub fn losses(&self) -> u64 {
        self.losses
    }

    pub fn participants(&self) -> &BTreeSet<String> {
        &self.participants
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CasusBelli {
    ImperialBan {
        province: u32,
    },
    Excommunication,
    Crusade,
    ColonialIndependence,
    TakeMandate {
        reign: u64,
    },
    #[default]
    NoCb,
    Conquest {
        province: u32,
    },
    Reconquest {
        province: u32,
    },
    Coalition,
    HumiliateRival,
    TradeWar,
    Insult,
    ClaimThrone,
    RestoreUnion,
    Succession,
    ForcedBreakAlliance,
    Covert(crate::espionage::CovertWarGoal),
    Revolution(crate::revolution::war::RevolutionCb),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarSide {
    Attacker,
    Defender,
}

/// Historical participants in join order. The first remaining member leads.
#[derive(Debug, Clone)]
pub struct OpeningWarSpec {
    pub started_on: GameDate,
    pub casus_belli: CasusBelli,
    pub attackers: Vec<(String, GameDate)>,
    pub defenders: Vec<(String, GameDate)>,
}

impl WarSide {
    const fn index(self) -> usize {
        match self {
            Self::Attacker => 0,
            Self::Defender => 1,
        }
    }

    pub fn opposite(self) -> Self {
        match self {
            Self::Attacker => Self::Defender,
            Self::Defender => Self::Attacker,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarRole {
    Leader,
    CoBelligerent,
    Ally,
    Subject,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarParticipant {
    pub role: WarRole,
    pub joined_on: GameDate,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlord: Option<String>,
}

/// 战争一侧的损失。陆军按 `UnitKind::ALL`、舰船按 `ShipKind::ALL` 的顺序统计。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarLosses {
    pub battle: [u64; 3],
    pub attrition: [u64; 3],
    pub ships: [u64; 4],
}

/// 全面和约关闭战争时保留的双方名册及损失，顺序为进攻方、防守方。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarConclusion {
    pub casus_belli: CasusBelli,
    pub sides: [Vec<String>; 2],
    pub losses: [WarLosses; 2],
    /// 进攻方视角的和约价值，单位为千分战争分；白和平为 0。
    pub treaty_milli: i64,
}

/// 历史战争按剧本指定的目标结算。目标国可以是参战盟友，和当前领战国分开保存。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoricalWarGoal {
    pub name: String,
    pub goal: String,
    pub casus_belli: String,
    pub country: Option<String>,
    pub province: Option<u32>,
}

/// An active war with one leader per side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct War {
    id: u32,
    attacker: String,
    defender: String,
    started_on: GameDate,
    status: WarStatus,
    #[serde(default)]
    attackers: BTreeMap<String, WarParticipant>,
    #[serde(default)]
    defenders: BTreeMap<String, WarParticipant>,
    pub(crate) casus_belli: CasusBelli,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) historical_goal: Option<HistoricalWarGoal>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    coalition_defense: bool,
    #[serde(default)]
    pub(crate) capital_score_milli: i64,
    /// 旧档没有战斗账本时视为这场战争尚未产生战斗分数。
    #[serde(default)]
    battles: Vec<BattleScore>,
    #[serde(default)]
    losses: [WarLosses; 2],
}

impl War {
    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn attacker(&self) -> &str {
        &self.attacker
    }

    pub fn defender(&self) -> &str {
        &self.defender
    }

    pub fn started_on(&self) -> GameDate {
        self.started_on
    }

    pub fn status(&self) -> WarStatus {
        self.status
    }

    pub fn casus_belli(&self) -> CasusBelli {
        self.casus_belli
    }

    pub fn historical_goal(&self) -> Option<&HistoricalWarGoal> {
        self.historical_goal.as_ref()
    }

    pub fn is_coalition_war(&self) -> bool {
        self.coalition_defense || self.casus_belli == CasusBelli::Coalition
    }

    pub(crate) fn activate_coalition_defense(&mut self) {
        self.coalition_defense = true;
    }

    pub fn attackers(&self) -> &BTreeMap<String, WarParticipant> {
        &self.attackers
    }

    pub fn defenders(&self) -> &BTreeMap<String, WarParticipant> {
        &self.defenders
    }

    pub fn participants(&self, side: WarSide) -> &BTreeMap<String, WarParticipant> {
        match side {
            WarSide::Attacker => self.attackers(),
            WarSide::Defender => self.defenders(),
        }
    }

    pub(crate) fn participants_mut(
        &mut self,
        side: WarSide,
    ) -> &mut BTreeMap<String, WarParticipant> {
        match side {
            WarSide::Attacker => &mut self.attackers,
            WarSide::Defender => &mut self.defenders,
        }
    }

    pub fn leader(&self, side: WarSide) -> &str {
        match side {
            WarSide::Attacker => self.attacker(),
            WarSide::Defender => self.defender(),
        }
    }

    pub fn side_of(&self, country: &str) -> Option<WarSide> {
        if self.attackers.contains_key(country) {
            Some(WarSide::Attacker)
        } else if self.defenders.contains_key(country) {
            Some(WarSide::Defender)
        } else {
            None
        }
    }

    pub(crate) fn involves(&self, country: &str) -> bool {
        self.side_of(country).is_some()
    }

    pub(crate) fn binds(&self, left: &str, right: &str) -> bool {
        self.side_of(left)
            .is_some_and(|side| self.side_of(right) == Some(side.opposite()))
    }

    pub(crate) fn restore_leaders(&mut self) {
        for side in [WarSide::Attacker, WarSide::Defender] {
            if self.participants(side).is_empty() {
                let country = self.leader(side).to_owned();
                let joined_on = self.started_on;
                self.participants_mut(side).insert(
                    country,
                    WarParticipant {
                        role: WarRole::Leader,
                        joined_on,
                        overlord: None,
                    },
                );
            }
        }
    }

    pub fn battles(&self) -> &[BattleScore] {
        &self.battles
    }

    pub(crate) fn record_battle(&mut self, score: BattleScore) {
        self.battles.push(score);
    }

    pub(crate) fn conclude(&self, beneficiary: &str, cost_milli: i64) -> WarConclusion {
        let sides = [WarSide::Attacker, WarSide::Defender].map(|side| {
            let leader = self.leader(side);
            std::iter::once(leader)
                .chain(
                    self.participants(side)
                        .keys()
                        .map(String::as_str)
                        .filter(|tag| *tag != leader),
                )
                .map(str::to_owned)
                .collect()
        });
        WarConclusion {
            casus_belli: self.casus_belli,
            sides,
            losses: self.losses,
            treaty_milli: if self.side_of(beneficiary) == Some(WarSide::Attacker) {
                cost_milli
            } else {
                -cost_milli
            },
        }
    }
}

/// 双方共享的停战。`until` 当天已经可以再次宣战，停战在该日之前有效。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Truce {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) victor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) trade: Option<crate::TradeObligation>,
    countries: [String; 2],
    until: GameDate,
}

impl Truce {
    pub(crate) fn new(countries: [String; 2], until: GameDate) -> Self {
        Self {
            victor: None,
            countries,
            until,
            trade: None,
        }
    }

    pub fn valid_terms(&self) -> bool {
        self.victor
            .as_ref()
            .is_none_or(|v| self.countries.contains(v))
            && self.trade.as_ref().is_none_or(|t| {
                self.countries.contains(&t.recipient)
                    && t.share_permille <= 1000
                    && (t.steer || t.share_permille > 0)
            })
    }

    pub fn trade_obligation(&self) -> Option<&crate::TradeObligation> {
        self.trade.as_ref()
    }
    pub fn countries(&self) -> &[String; 2] {
        &self.countries
    }

    pub fn until(&self) -> GameDate {
        self.until
    }

    pub fn binds(&self, left: &str, right: &str) -> bool {
        let [first, second] = &self.countries;
        (first == left && second == right) || (first == right && second == left)
    }

    pub fn active_on(&self, date: GameDate) -> bool {
        date < self.until
    }
}

/// 保留本场战争中同一发件国和收件国最近一次拒绝的日期，供 AI 决定何时再议。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PeaceRejection {
    pub(crate) war_id: u32,
    pub(crate) proposer: String,
    pub(crate) target: String,
    pub(crate) rejected_on: GameDate,
}

/// 进行中的战争。编号只增不减，读档后新战争不会占用旧编号。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct WarState {
    #[serde(default)]
    pub(crate) active: Shared<BTreeMap<u32, War>>,
    #[serde(skip)]
    pub(crate) by_country: Shared<BTreeMap<String, BTreeSet<u32>>>,
    #[serde(default = "first_war_id")]
    pub(crate) next_id: u32,
    #[serde(default)]
    pub(crate) last_peace_offer: u64,
    #[serde(default)]
    pub(crate) peace_offers: Shared<BTreeMap<u64, crate::PeaceOffer>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) peace_rejections: Vec<PeaceRejection>,
    /// 旧档没有停战字段时视为没有停战。
    #[serde(default)]
    pub(crate) truces: Shared<Vec<Truce>>,
    #[serde(default = "default_peace_cap")]
    pub(crate) peace_cap_milli: i64,
}

fn default_peace_cap() -> i64 {
    crate::peace::MAX_WARSCORE_MILLI
}

fn first_war_id() -> u32 {
    1
}

impl Default for WarState {
    fn default() -> Self {
        Self {
            active: Shared::default(),
            by_country: Shared::default(),
            next_id: first_war_id(),
            last_peace_offer: 0,
            peace_offers: Shared::default(),
            peace_rejections: Vec::new(),
            truces: Shared::default(),
            peace_cap_milli: default_peace_cap(),
        }
    }
}

impl WarState {
    pub(crate) fn hostile(&self, a: &str, b: &str) -> bool {
        self.by_country
            .get(a)
            .into_iter()
            .flatten()
            .any(|id| self.active[id].binds(a, b))
    }
    pub(crate) fn record_losses(
        &mut self,
        country: &str,
        enemies: Option<&[&str]>,
        tally: impl FnOnce(&mut WarLosses),
    ) {
        let Some(ids) = self.by_country.get(country) else {
            return;
        };
        let id = ids.iter().find(|id| {
            let war = &self.active[*id];
            let side = war.side_of(country).unwrap();
            enemies.map_or(ids.len() == 1, |enemies| {
                enemies
                    .iter()
                    .any(|enemy| war.side_of(enemy) == Some(side.opposite()))
            })
        });
        if let Some(id) = id {
            let war = self.active.get_mut(id).unwrap();
            let side = war.side_of(country).unwrap();
            tally(&mut war.losses[side.index()]);
        }
    }

    pub(crate) fn record_ship_loss(&mut self, country: &str, enemies: &[&str], kind: ShipKind) {
        self.record_losses(country, Some(enemies), |losses| {
            losses.ships[kind as usize] += 1;
        });
    }

    pub(crate) fn insert(&mut self, war: War) {
        self.next_id += 1;
        let id = war.id();
        for tag in war.attackers().keys().chain(war.defenders().keys()) {
            self.by_country.entry(tag.clone()).or_default().insert(id);
        }
        self.active.insert(id, war);
    }

    pub(crate) fn add_participant(
        &mut self,
        id: u32,
        side: WarSide,
        country: String,
        participant: WarParticipant,
    ) {
        self.by_country
            .entry(country.clone())
            .or_default()
            .insert(id);
        self.active
            .get_mut(&id)
            .unwrap()
            .participants_mut(side)
            .insert(country, participant);
    }

    pub(crate) fn remove(&mut self, id: u32) -> War {
        let war = self.active.remove(&id).unwrap();
        self.peace_offers.retain(|_, offer| offer.war_id != id);
        self.peace_rejections.retain(|row| row.war_id != id);
        for country in war.attackers().keys().chain(war.defenders().keys()) {
            self.remove_country_index(id, country);
        }
        war
    }

    pub(crate) fn remove_participants(
        &mut self,
        id: u32,
        side: WarSide,
        countries: &BTreeSet<String>,
    ) {
        self.peace_offers.retain(|_, offer| {
            offer.war_id != id
                || !(countries.contains(&offer.proposer) || countries.contains(&offer.target))
        });
        self.peace_rejections.retain(|row| {
            row.war_id != id
                || !(countries.contains(&row.proposer) || countries.contains(&row.target))
        });
        for country in countries {
            self.active
                .get_mut(&id)
                .unwrap()
                .participants_mut(side)
                .remove(country);
            self.remove_country_index(id, country);
        }
    }

    fn remove_country_index(&mut self, id: u32, country: &str) {
        let wars = self.by_country.get_mut(country).unwrap();
        wars.remove(&id);
        if wars.is_empty() {
            self.by_country.remove(country);
        }
    }

    pub(crate) fn reindex(&mut self) {
        self.by_country.clear();
        for (&id, war) in &self.active {
            for country in war.attackers().keys().chain(war.defenders().keys()) {
                self.by_country
                    .entry(country.clone())
                    .or_default()
                    .insert(id);
            }
        }
    }
}

impl War {
    pub(crate) fn new(
        id: u32,
        attacker: &str,
        defender: &str,
        started_on: GameDate,
        casus_belli: CasusBelli,
    ) -> Self {
        let mut war = Self {
            id,
            attacker: attacker.to_owned(),
            defender: defender.to_owned(),
            started_on,
            status: WarStatus::Ongoing,
            attackers: BTreeMap::new(),
            defenders: BTreeMap::new(),
            casus_belli,
            historical_goal: None,
            coalition_defense: false,
            capital_score_milli: 0,
            battles: Vec::new(),
            losses: [WarLosses::default(); 2],
        };
        war.restore_leaders();
        war
    }
}

/// 宣战后实际发生的变化；稳定度和厌战度计入本国上下限，扩张千分值计入受影响国家的上限。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeclarationCost {
    pub stability_delta: i8,
    pub war_exhaustion_milli: u16,
    pub aggressive_expansion_milli: i32,
    pub breaks_truce: bool,
}

#[derive(Debug, Clone, Copy, thiserror::Error, PartialEq, Eq)]
pub enum WarError {
    #[error("imperial internal peace")]
    ImperialInternalPeace,
    #[error("unknown country")]
    UnknownCountry,
    #[error("attacker and defender must differ")]
    SelfTarget,
    #[error("countries are already at war")]
    AlreadyAtWar,
    #[error("war identifier limit reached")]
    WarLimit,
    #[error("truce remains active until {until}")]
    Truce { until: GameDate },
}

impl WarError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::ImperialInternalPeace => "war.imperial_internal_peace",
            Self::UnknownCountry => "war.unknown_country",
            Self::SelfTarget => "war.self_target",
            Self::AlreadyAtWar => "war.already_at_war",
            Self::WarLimit => "war.limit",
            Self::Truce { .. } => "war.truce",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum WarActionError {
    #[error("The government prohibits declaring war")]
    GovernmentRestricted,
    #[error(transparent)]
    Declaration(#[from] WarError),
    #[error("countries are allied or on the same side of a war")]
    FriendlyTarget,
    #[error("a subject cannot declare war independently")]
    SubjectRestricted,
    #[error("casus belli is unavailable")]
    UnavailableCasusBelli,
    #[error("war declaration costs have changed")]
    DeclarationCostChanged,
    #[error("unknown war")]
    UnknownWar,
    #[error("only war leaders can call allies")]
    NotWarLeader,
    #[error("the requested ally is already in the war")]
    AlreadyParticipating,
    #[error("the requested country cannot join that side of the war")]
    ParticipationConflict,
    #[error("the requested ally refused the call to arms")]
    CallRefused,
}

impl WarActionError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::Declaration(error) => error.error_code(),
            Self::FriendlyTarget => "war.friendly_target",
            Self::GovernmentRestricted => "war.government_restricted",
            Self::SubjectRestricted => "war.subject_restricted",
            Self::UnavailableCasusBelli => "war.unavailable_casus_belli",
            Self::DeclarationCostChanged => "war.declaration_cost_changed",
            Self::UnknownWar => "war.unknown_war",
            Self::NotWarLeader => "war.not_war_leader",
            Self::AlreadyParticipating => "war.already_participating",
            Self::ParticipationConflict => "war.participation_conflict",
            Self::CallRefused => "war.call_refused",
        }
    }

    pub(crate) fn legacy(self) -> WarError {
        match self {
            Self::Declaration(error) => error,
            _ => WarError::AlreadyAtWar,
        }
    }
}

impl WarState {
    pub(crate) fn migrate(&mut self, m: &crate::identity::Move) {
        for war in self.active.values_mut() {
            m.tag(&mut war.attacker);
            m.tag(&mut war.defender);
            for side in [&mut war.attackers, &mut war.defenders] {
                m.account(side);
                for v in side.values_mut() {
                    m.opt(&mut v.overlord)
                }
            }
            for score in &mut war.battles {
                m.tag(&mut score.loser);
                m.set(&mut score.participants)
            }
        }
        self.reindex();
        self.truces.retain(|t| !t.countries.contains(&m.new.tag));
        for t in self.truces.iter_mut() {
            for c in &mut t.countries {
                m.tag(c)
            }
            t.countries.sort();
            m.opt(&mut t.victor);
            if let Some(o) = &mut t.trade {
                m.tag(&mut o.recipient)
            }
        }
    }
}
