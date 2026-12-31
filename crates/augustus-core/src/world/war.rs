// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::collections::{BTreeMap, BTreeSet};

use crate::country::MAX_WAR_EXHAUSTION_MILLI;
use crate::diplomacy::{
    AcceptanceFactor, AcceptanceReason, MAX_AE_MILLI, OpinionModifier, OpinionModifierKind,
    alliance_key,
};
use crate::events::{EventKind, EventSink, emit};
use crate::{
    CasusBelli, CommandError, DeclarationCost, DiplomacyError, DiplomatTask, DiplomaticQuote,
    MIN_STABILITY, WarActionError, WarParticipant, WarRole, WarSide,
};

use crate::{GameDate, HistoricalWarGoal, ProvinceKind, SaveError, War, WarError, WarState};

use super::World;
mod defender;

const NO_CB_STABILITY_COST: i8 = 2;
const TRUCE_STABILITY_COST: i8 = 5;

fn stability_costs(cb: CasusBelli, breaks_truce: bool) -> impl Iterator<Item = (i8, &'static str)> {
    [
        breaks_truce.then_some((TRUCE_STABILITY_COST, "STABHIT_FROM_TRUCE")),
        (cb == CasusBelli::NoCb).then_some((NO_CB_STABILITY_COST, "STABHIT_FROM_NO_CB")),
    ]
    .into_iter()
    .flatten()
}

pub struct DeclarationPreview {
    defender_call: Option<defender::Call>,
    marriage_penalty: i8,
    stability_modifier: i8,
    pub war: War,
    pub attacker_allies: Vec<(String, bool)>,
    pub defender_refusals: Vec<String>,
    // 无法参战沿用原有解盟处理，只有合法召唤被明确拒绝才附加限时惩罚。
    dishonoured_allies: BTreeSet<String>,
    pub cost: DeclarationCost,
    pub manpower: [u64; 2],
}

/// 每月结算所需的目标。首都按国家查找，迁都后自动跟随新省份。
enum TickingGoal<'a> {
    Province(u32),
    Capital(&'a str),
    SuccessionCapital(u32),
    Superiority,
    Blockade,
}

impl DeclarationPreview {
    /// 列出宣战稳定惩罚的原始扣点与本地化键；有多项原因时按停战、无战争理由的顺序返回。
    pub fn stability_costs(&self) -> impl Iterator<Item = (i8, &'static str)> {
        stability_costs(self.war.casus_belli(), self.cost.breaks_truce)
            .chain(
                (self.marriage_penalty > 0)
                    .then_some((self.marriage_penalty, "STABHIT_FROM_ROYAL_MARRIAGE")),
            )
            .chain((self.stability_modifier != 0).then_some((
                self.stability_modifier,
                "MODIFIER_STABILITY_COST_TO_DECLARE_WAR",
            )))
    }
}

impl World {
    /// Older conflicts take precedence when scripts give a pair incompatible roles.
    pub fn with_opening_wars(
        self,
        wars: Vec<crate::OpeningWarSpec>,
        truces: Vec<(String, String, GameDate)>,
    ) -> Self {
        self.with_historical_wars(wars.into_iter().map(|war| (war, None)).collect(), truces)
    }

    /// 按开战日期回放参战名单及可选剧本目标，返回已登记战争与停战的世界。
    /// 同一对国家的阵营冲突以较早的战争为准，停战取最晚到期日。
    pub fn with_historical_wars(
        mut self,
        mut wars: Vec<(crate::OpeningWarSpec, Option<HistoricalWarGoal>)>,
        truces: Vec<(String, String, GameDate)>,
    ) -> Self {
        wars.sort_by_key(|(w, _)| w.started_on);
        for (spec, goal) in wars {
            let mut sides = [spec.attackers, spec.defenders];
            let mut seen = BTreeSet::new();
            for side in &mut sides {
                side.retain(|(tag, _)| {
                    self.owned_land_provinces(tag).next().is_some() && seen.insert(tag.clone())
                });
            }
            let [attackers, defenders] = sides;
            let (Some((attacker, _)), Some((defender, _))) = (attackers.first(), defenders.first())
            else {
                continue;
            };
            // 剧本允许宗主和属国在战争中对立；宗属关系保留，同阵营才按属国参战。
            let conflict = |a: &str, b: &str| {
                self.at_war(a, b)
                    || self.war_allies(a, b)
                    || (goal.is_none()
                        && (self.diplomacy.subject_group_contains(a, b)
                            || self.diplomacy.subject_group_contains(b, a)))
            };
            if conflict(attacker, defender) {
                continue;
            }
            let mut war = War::new(
                self.war_state.next_id,
                attacker,
                defender,
                spec.started_on,
                spec.casus_belli,
            );
            for (side, members) in [
                (WarSide::Attacker, attackers),
                (WarSide::Defender, defenders),
            ] {
                for (tag, joined_on) in members {
                    let leader = tag == war.leader(side);
                    if !leader
                        && (war
                            .participants(side)
                            .keys()
                            .any(|ally| self.at_war(&tag, ally))
                            || war
                                .participants(side.opposite())
                                .keys()
                                .any(|enemy| conflict(&tag, enemy)))
                    {
                        continue;
                    }
                    war.participants_mut(side).insert(
                        tag,
                        WarParticipant {
                            role: if leader {
                                WarRole::Leader
                            } else {
                                WarRole::Ally
                            },
                            joined_on,
                            overlord: None,
                        },
                    );
                }
                let participants = war.participants_mut(side);
                let subjects: Vec<_> = participants
                    .iter()
                    .filter_map(|(tag, p)| {
                        let ruler = &self.diplomacy.subject(tag)?.overlord;
                        (p.role != WarRole::Leader && participants.contains_key(ruler))
                            .then(|| (tag.clone(), ruler.clone()))
                    })
                    .collect();
                for (tag, ruler) in subjects {
                    let member = participants.get_mut(&tag).unwrap();
                    member.role = WarRole::Subject;
                    member.overlord = Some(ruler);
                }
            }
            war.historical_goal = goal;
            for a in war.attackers().keys() {
                for b in war.defenders().keys() {
                    self.diplomacy.alliances.remove(&alliance_key(a, b));
                }
            }
            self.war_state.insert(war);
        }
        self.war_state.reindex();
        self.blockade_cache = Default::default();
        let mut latest = BTreeMap::new();
        for (a, b, until) in truces {
            if a == b
                || self.at_war(&a, &b)
                || self.owned_land_provinces(&a).next().is_none()
                || self.owned_land_provinces(&b).next().is_none()
            {
                continue;
            }
            let end = latest.entry(alliance_key(&a, &b)).or_insert(until);
            *end = until.max(*end);
        }
        for ((a, b), until) in latest {
            self.war_state.truces.push(crate::Truce::new([a, b], until));
        }
        self
    }

    pub(crate) fn clone_wars(&self) -> WarState {
        self.war_state.clone()
    }

    pub fn at_war(&self, left: &str, right: &str) -> bool {
        left != right && self.war_state.hostile(left, right)
    }

    pub fn war_between(&self, left: &str, right: &str) -> Option<&War> {
        self.wars_of(left).find(|war| war.binds(left, right))
    }

    pub fn war_allies(&self, left: &str, right: &str) -> bool {
        left != right
            && self
                .wars_of(left)
                .any(|war| war.side_of(left) == war.side_of(right))
    }

    pub fn war_leader(&self, war_id: u32, side: WarSide) -> Option<&str> {
        Some(self.war(war_id)?.leader(side))
    }

    fn ticking_goal<'a>(&self, war: &'a War) -> Option<TickingGoal<'a>> {
        use crate::espionage::CovertWarGoal as Goal;
        use crate::revolution::war::RevolutionCb;
        if let Some(goal) = war.historical_goal() {
            return match self.diplomacy_rules.war_goals.historical_kind(&goal.goal)? {
                "take_province" | "take_border" | "take_core" | "take_colony" => {
                    goal.province.map(TickingGoal::Province)
                }
                "take_capital" => Some(TickingGoal::Capital(
                    goal.country.as_deref().unwrap_or(war.defender()),
                )),
                "defend_capital" => Some(TickingGoal::Capital(
                    goal.country.as_deref().unwrap_or(war.attacker()),
                )),
                "superiority" => Some(TickingGoal::Superiority),
                "blockade_ports" => Some(TickingGoal::Blockade),
                _ => None,
            };
        }
        match war.casus_belli() {
            CasusBelli::ForcedBreakAlliance
            | CasusBelli::TradeWar
            | CasusBelli::Revolution(RevolutionCb::Spread)
            | CasusBelli::Covert(Goal::SpyDiscovered | Goal::SpreadFaith) => {
                Some(TickingGoal::Superiority)
            }
            CasusBelli::Covert(Goal::BlockadePorts) => Some(TickingGoal::Blockade),
            CasusBelli::ColonialIndependence => Some(TickingGoal::Capital(war.attacker())),
            CasusBelli::Succession => Some(TickingGoal::SuccessionCapital(war.id())),
            CasusBelli::ClaimThrone
            | CasusBelli::RestoreUnion
            | CasusBelli::Revolution(RevolutionCb::Crush)
            | CasusBelli::TakeMandate { .. }
            | CasusBelli::HumiliateRival
            | CasusBelli::Covert(_) => Some(TickingGoal::Capital(war.defender())),
            _ => None,
        }
    }

    fn goal_province(&self, goal: TickingGoal<'_>) -> Option<u32> {
        let id = match goal {
            TickingGoal::Province(id) => id,
            TickingGoal::Capital(tag) => self.country(tag)?.capital?,
            // 读档时先恢复战争，后恢复继承争议；只在计分时查询联统对象。
            TickingGoal::SuccessionCapital(id) => {
                let dispute = self.diplomacy.succession.wars.get(&id)?;
                self.country(&dispute.junior)?.capital?
            }
            _ => return None,
        };
        (self.province(id)?.kind == ProvinceKind::Land).then_some(id)
    }

    /// 返回剧本战争当前计分的陆地省份 ID；无剧本目标、非省份目标或目标失效时返回 None。
    pub fn historical_goal_province(&self, war: &War) -> Option<u32> {
        war.historical_goal()?;
        self.goal_province(self.ticking_goal(war)?)
    }

    fn goal_direction(&self, war: &War, blocked: bool) -> Option<i64> {
        match self.ticking_goal(war)? {
            TickingGoal::Superiority => {
                let balance = crate::peace::clamp_battle_milli(
                    war.battles().iter().map(|b| b.attacker_milli()).sum(),
                );
                (balance != 0
                    && balance.unsigned_abs()
                        >= u64::from(self.diplomacy_rules.covert.superiority_threshold_milli))
                .then_some(balance.signum())
            }
            TickingGoal::Blockade => Some(if blocked { 1 } else { -1 }),
            goal => {
                let controller = self
                    .province(self.goal_province(goal)?)?
                    .controller
                    .as_deref()?;
                Some(match war.side_of(controller)? {
                    WarSide::Attacker => 1,
                    WarSide::Defender => -1,
                })
            }
        }
    }

    pub(super) fn tick_capital_goals(&mut self) {
        let blockades = self.monthly_blockades();
        self.naval
            .blockade_participation
            .retain(|id, _| self.war_state.active.contains_key(id));
        for (id, contributions) in blockades.participation {
            let totals = self.naval.blockade_participation.entry(id).or_default();
            for (tag, score) in contributions {
                *totals.entry(tag).or_default() += score;
            }
        }
        let cap = i64::from(self.diplomacy_rules.goal_cap_milli);
        let tick = i64::from(self.diplomacy_rules.goal_tick_milli);
        let updates: Vec<_> = self
            .war_state
            .active
            .values()
            .filter_map(|war| {
                let direction = self.goal_direction(war, blockades.goals.contains(&war.id()))?;
                let score = (war.capital_score_milli + direction * tick).clamp(-cap, cap);
                (score != war.capital_score_milli).then_some((war.id(), score))
            })
            .collect();
        for (id, score) in updates {
            let war = self.war_state.active.get_mut(&id).unwrap();
            war.capital_score_milli = score;
            self.change_log.country(D::DIPLOMACY, war.attacker());
            self.change_log.country(D::DIPLOMACY, war.defender());
        }
    }

    pub(super) fn colonial_pair(&self, colony: &str, parent: &str) -> bool {
        self.diplomacy
            .subject(colony)
            .is_some_and(|tie| tie.kind == crate::SubjectKind::Colony && tie.overlord == parent)
    }

    pub fn available_casus_belli(&self, attacker: &str, defender: &str) -> Vec<CasusBelli> {
        self.casus_belli_at(attacker, defender, self.government_eval_date(), None)
    }

    /// 按当前持有国列出 `actor` 已探索省份的领土战争理由，顺序与宣战查询一致。
    /// 未知国家及其他联机席位返回空表；能否立即开战另由宣战报价裁决。
    pub fn territorial_casus_belli(&self, actor: &str) -> BTreeMap<String, Vec<CasusBelli>> {
        let mut result = BTreeMap::<String, Vec<CasusBelli>>::new();
        if !self.is_playable_country(actor) {
            return result;
        }
        let projected;
        let sight: &[u8] = match &self.shadow_target {
            Some(target) if target.own() != Some(actor) => return result,
            Some(_) => self.player_visibility(),
            None => {
                projected = self.visibility_for(Some(actor));
                &projected
            }
        };
        let mut add = |owner: &str, province: u32, reason| {
            if owner != actor && sight.get(province as usize).is_some_and(|&level| level > 0) {
                result.entry(owner.to_owned()).or_default().push(reason);
            }
        };
        for owner in self.owned_land.keys() {
            for province in self.reconquest_provinces(actor, owner) {
                add(owner, province, CasusBelli::Reconquest { province });
            }
        }
        for (owner, province) in self.claimed_territories(actor) {
            add(owner, province, CasusBelli::Conquest { province });
        }
        if self.can_issue_imperial_ban(actor) {
            for owner in self.owned_land.keys() {
                for province in self.imperial_ban_provinces(owner) {
                    add(owner, province, CasusBelli::ImperialBan { province });
                }
            }
        }
        result.retain(|owner, _| {
            owner != crate::REBEL_TAG
                && !self.colonial_pair(actor, owner)
                && self.subject_can_fight(actor, owner)
        });
        result
    }

    fn reconquest_provinces<'a>(
        &'a self,
        attacker: &'a str,
        defender: &'a str,
    ) -> impl Iterator<Item = u32> + 'a {
        self.owned_land_provinces(defender)
            .filter(move |id| self.provinces[id].cores.contains(attacker))
    }

    fn claimed_territories(&self, attacker: &str) -> impl Iterator<Item = (&str, u32)> + '_ {
        self.diplomacy
            .claims(attacker)
            .into_iter()
            .flatten()
            .filter_map(move |&id| Some((self.province(id)?.owner.as_deref()?, id)))
    }

    fn can_issue_imperial_ban(&self, attacker: &str) -> bool {
        !self.hre.dissolved
            && self.hre.imperial_ban_allowed
            && self.hre.emperor.as_deref() == Some(attacker)
    }

    fn imperial_ban_provinces<'a>(&'a self, defender: &'a str) -> impl Iterator<Item = u32> + 'a {
        let eligible = !self.is_hre_member(defender);
        self.owned_land_provinces(defender)
            .filter(move |id| eligible && self.provinces[id].hre)
    }

    fn casus_belli_at(
        &self,
        attacker: &str,
        defender: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Vec<CasusBelli> {
        if attacker == defender
            || self.country(attacker).is_none()
            || self.country(defender).is_none()
        {
            return Vec::new();
        }
        if self.colonial_pair(attacker, defender) {
            if !self.can_declare_independence(attacker, defender) {
                return Vec::new();
            }
            return self
                .diplomacy_rules
                .independence_cost_milli
                .map(|_| CasusBelli::ColonialIndependence)
                .into_iter()
                .collect();
        }
        if !self.subject_can_fight(attacker, defender) {
            return Vec::new();
        }
        let mut result: Vec<_> = self
            .reconquest_provinces(attacker, defender)
            .map(|province| CasusBelli::Reconquest { province })
            .collect();
        result.extend(
            self.claimed_territories(attacker)
                .filter(|&(owner, _)| owner == defender)
                .map(|(_, province)| CasusBelli::Conquest { province }),
        );
        if self.coalition_warning(defender)
            && self
                .diplomacy
                .coalition_members(defender)
                .is_some_and(|members| members.contains(attacker))
        {
            result.push(CasusBelli::Coalition);
        }
        if self.diplomacy.subject(attacker).is_none()
            && !self.great_powers.influences.forced_break.is_empty()
            && self
                .great_powers
                .influences
                .forced_break
                .get(&(
                    self.revolution_instance(attacker),
                    self.revolution_instance(defender),
                ))
                .is_some_and(|until| date < *until)
        {
            result.push(CasusBelli::ForcedBreakAlliance);
        }
        if self.is_revolutionary(attacker) != Some(true) {
            if self.rivalry.rules.humiliate
                && humans.is_none_or(|h| h.contains(&attacker))
                && self.diplomacy.subject(attacker).is_none()
                && self.is_rival(attacker, defender)
                && !self
                    .truce_between(attacker, defender)
                    .is_some_and(|t| t.until() > date)
            {
                result.push(CasusBelli::HumiliateRival)
            }
            if self.rivalry.rules.trade_war
                && self.embargoes(defender, attacker)
                && !self.embargoes(attacker, defender)
            {
                result.push(CasusBelli::TradeWar)
            }
        }
        if self.diplomacy.insult_cb_until(attacker, defender).is_some() {
            result.push(CasusBelli::Insult);
        }
        if self.can_issue_imperial_ban(attacker) {
            result.extend(
                self.imperial_ban_provinces(defender)
                    .map(|province| CasusBelli::ImperialBan { province }),
            );
        }
        if self.catholic(attacker) {
            if self.papacy.excommunicated.contains_key(defender) {
                result.push(CasusBelli::Excommunication);
            }
            if self.papacy.crusade_target.as_deref() == Some(defender) {
                result.push(CasusBelli::Crusade);
            }
        }
        result.extend(
            self.covert_war_goals(attacker, defender, date)
                .into_iter()
                .map(CasusBelli::Covert),
        );
        if self.revolution_enabled()
            && self.is_revolutionary(attacker) != self.is_revolutionary(defender)
        {
            use crate::revolution::war::*;
            let a = self.belligerent(attacker);
            let d = self.belligerent(defender);
            let cb = if a.revolutionary {
                RevolutionCb::Spread
            } else {
                RevolutionCb::Crush
            };
            let adjacent = self.owned_land_provinces(attacker).any(|id| {
                self.land_neighbors(id).is_some_and(|n| {
                    n.keys()
                        .any(|other| self.provinces[other].owner.as_deref() == Some(defender))
                })
            });
            let facts = Declaration {
                attacker_is_subject: self.diplomacy.subject(attacker).is_some(),
                attacker_is_player: humans.is_none_or(|h| h.contains(&attacker)),
                capital_in_europe: self.european_capital(attacker),
                revolution_target: self.revolution_target(),
                defender_is_own_subject: self
                    .diplomacy
                    .subject(defender)
                    .is_some_and(|s| s.overlord == attacker),
                independent_diplomacy: self.diplomacy.subject(defender).is_none(),
                truce: self
                    .truce_between(attacker, defender)
                    .is_some_and(|t| t.active_on(date)),
                adjacent,
                border_distance: if !adjacent && cb == RevolutionCb::Crush {
                    self.border_distance(attacker, defender)
                } else {
                    None
                },
            };
            if RevolutionWar::declare(
                0,
                cb,
                Leaders {
                    attacker: &a,
                    defender: &d,
                },
                facts,
                WarRules::default(),
            )
            .is_some()
            {
                result.push(CasusBelli::Revolution(cb));
            }
        }
        if self.throne_claim(attacker, defender) {
            result.push(CasusBelli::ClaimThrone);
        }
        if self
            .diplomacy
            .succession
            .restoration
            .get(&(attacker.into(), defender.into()))
            .is_some_and(|d| date < *d)
            && self.dynastic_independent(defender)
        {
            result.push(CasusBelli::RestoreUnion);
        }
        result.push(CasusBelli::NoCb);
        // 夺位必须显式指定，不能改变未指定理由时的默认选择。
        if self.celestial_emperor() == Some(defender) {
            result.extend(self.mandate_cb(attacker, defender, date, humans));
        }
        result
    }

    pub fn war(&self, id: u32) -> Option<&War> {
        self.war_state.active.get(&id)
    }

    pub fn wars_of<'a>(&'a self, country: &str) -> impl Iterator<Item = &'a War> + use<'a> {
        self.war_state
            .by_country
            .get(country)
            .into_iter()
            .flatten()
            .map(|id| &self.war_state.active[id])
    }

    /// 拒绝时不修改已有战争、编号或开始日期。`on` 用来判断停战是否仍有效。
    pub fn declaration_error(
        &self,
        attacker: &str,
        defender: &str,
        on: GameDate,
    ) -> Result<(), WarError> {
        self.check_declaration(attacker, defender, Some(on))
            .map_err(WarActionError::legacy)
    }

    /// 检查 `attacker` 与 `defender` 的外交关系是否允许玩家宣战。有效停战按报价计费。
    pub fn check_player_declaration(
        &self,
        attacker: &str,
        defender: &str,
    ) -> Result<(), WarActionError> {
        self.check_declaration(attacker, defender, None)
    }

    fn check_declaration(
        &self,
        attacker: &str,
        defender: &str,
        enforce_truce_on: Option<GameDate>,
    ) -> Result<(), WarActionError> {
        if attacker == crate::REBEL_TAG
            || defender == crate::REBEL_TAG
            || self.country(attacker).is_none()
            || self.country(defender).is_none()
        {
            return Err(WarError::UnknownCountry.into());
        }
        if attacker == defender {
            return Err(WarError::SelfTarget.into());
        }
        if self.country_flat(attacker, crate::ModifierKey::CannotDeclareWar) > crate::Money::ZERO {
            return Err(WarActionError::GovernmentRestricted);
        }
        if self.hre.internal_peace && self.is_hre_member(attacker) && self.is_hre_member(defender) {
            return Err(WarError::ImperialInternalPeace.into());
        }
        let independence = self.colonial_pair(attacker, defender);
        if independence && !self.can_declare_independence(attacker, defender) {
            return Err(WarActionError::UnavailableCasusBelli);
        }
        if !independence && !self.subject_can_fight(attacker, defender) {
            return Err(WarActionError::SubjectRestricted);
        }
        if self.war_allies(attacker, defender)
            || self.diplomacy.allied(attacker, defender)
            || self
                .diplomacy
                .trade_league_leader(attacker)
                .is_some_and(|leader| self.diplomacy.trade_league_leader(defender) == Some(leader))
            || (!independence && self.diplomacy.subject_pair(attacker, defender))
            || (self.diplomacy.tributary_overlord(defender) == Some(attacker)
                && self
                    .subject_rules(defender)
                    .is_some_and(|rule| !rule.overlord_can_attack))
        {
            return Err(WarActionError::FriendlyTarget);
        }
        if self.at_war(attacker, defender) {
            return Err(WarError::AlreadyAtWar.into());
        }
        if let Some(on) = enforce_truce_on
            && let Some(truce) = self.truce_between(attacker, defender)
            && truce.active_on(on)
        {
            return Err(WarError::Truce {
                until: truce.until(),
            }
            .into());
        }
        if self.war_state.next_id == u32::MAX {
            return Err(WarError::WarLimit.into());
        }
        Ok(())
    }

    pub(super) fn script_war(
        &mut self,
        attacker: &str,
        defender: &str,
        cb: CasusBelli,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), WarActionError> {
        self.check_declaration(attacker, defender, Some(date))?;
        let plan = self.plan_war([attacker, defender], cb, &[], date, false, None)?;
        self.start_war([attacker, defender], plan, date, sink);
        Ok(())
    }
    fn can_declare_independence(&self, attacker: &str, defender: &str) -> bool {
        self.diplomacy_rules.independence_cost_milli.is_some()
            && self.owned_land_provinces(attacker).next().is_some()
            && self.owned_land_provinces(defender).next().is_some()
            && self
                .subject_rules(attacker)
                .is_none_or(|rule| rule.can_fight_independence_war)
    }

    pub fn declare_war(
        &mut self,
        attacker: &str,
        defender: &str,
        started_on: GameDate,
    ) -> Result<u32, WarError> {
        self.check_declaration(attacker, defender, Some(started_on))
            .map_err(WarActionError::legacy)?;
        let plan = self
            .plan_declaration(
                attacker,
                defender,
                None,
                &[],
                (started_on, None, &[]),
                false,
            )
            .map_err(WarActionError::legacy)?;
        self.resolve_defender_call(&plan, started_on)
            .map_err(|_| WarActionError::CallRefused.legacy())?;
        Ok(self.start_war([attacker, defender], plan, started_on, None))
    }

    pub(crate) fn declare_war_order(
        &mut self,
        [attacker, defender]: [&str; 2],
        cb: Option<CasusBelli>,
        call_allies: Vec<String>,
        expected: Option<DeclarationCost>,
        (date, humans, players): (GameDate, Option<&[&str]>, &[&str]),
        sink: Option<&mut EventSink>,
    ) -> Result<(), CommandError> {
        let (slot, arrives_on) =
            self.declaration_diplomat(attacker, defender, date, expected.is_some())?;
        self.check_diplomatic_action_script(attacker, defender, "declarewar", date, humans)?;
        let plan = self.plan_declaration(
            attacker,
            defender,
            cb,
            &call_allies,
            (date, humans, players),
            expected.is_some(),
        )?;
        let cost = plan.cost;
        if expected.is_some_and(|expected| expected != cost) {
            return Err(WarActionError::DeclarationCostChanged.into());
        }
        self.run_diplomatic_action_script(
            [attacker, defender],
            Some("declarewar"),
            (date, humans),
            sink,
            |world, sink| {
                world.resolve_defender_call(&plan, date)?;
                world.commit_war_order([attacker, defender], plan, (slot, arrives_on), date, sink);
                Ok(())
            },
        )
    }

    fn commit_war_order(
        &mut self,
        [attacker, defender]: [&str; 2],
        plan: DeclarationPreview,
        (slot, arrives_on): (usize, GameDate),
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        let cost = plan.cost;
        if cost.breaks_truce {
            self.war_state.truces.retain(|truce| {
                let [left, right] = truce.countries();
                !plan.war.binds(left, right)
            });
        }
        self.start_war([attacker, defender], plan, date, sink.as_deref_mut());
        if self.is_rival(attacker, defender) {
            self.rival_event(attacker, "declared_war_at_rival")
        }
        if cost.stability_delta != 0 || cost.war_exhaustion_milli != 0 {
            let country = self.country_mut(attacker).unwrap();
            let from = country.stability;
            let to = from + cost.stability_delta;
            country.stability = to;
            country.war_exhaustion_milli += cost.war_exhaustion_milli;
            self.change_log.country(
                D::TREASURY | super::politics::war_exhaustion_domains(),
                attacker,
            );
            if from != to {
                emit(sink, date, || EventKind::StabilityChanged {
                    country: attacker.to_owned(),
                    from,
                    to,
                });
            }
        }
        if cost.aggressive_expansion_milli != 0 {
            self.apply_aggressive_expansion(defender, attacker, cost.aggressive_expansion_milli);
        }
        self.diplomacy
            .diplomats
            .entry(attacker.to_owned())
            .or_default()
            .assign(slot, DiplomatTask::Returning { arrives_on });
    }

    fn declaration_diplomat(
        &self,
        attacker: &str,
        defender: &str,
        date: GameDate,
        allow_truce_break: bool,
    ) -> Result<(usize, GameDate), CommandError> {
        self.check_declaration(
            attacker,
            defender,
            (!allow_truce_break || self.colonial_pair(attacker, defender)).then_some(date),
        )
        .map_err(|error| match error {
            WarActionError::SubjectRestricted => {
                CommandError::from(DiplomacyError::SubjectRestricted)
            }
            error => CommandError::from(error),
        })?;
        let slot = self
            .diplomacy
            .diplomat_pool(attacker)
            .available_slot(date, self.diplomat_capacity(attacker))
            .ok_or(DiplomacyError::NoDiplomat)?;
        let arrives_on = self
            .diplomat_return_date(attacker, defender, date)
            .ok_or(DiplomacyError::ReturnDateOutOfRange)?;
        Ok((slot, arrives_on))
    }

    /// 用与宣战命令相同的规则预演指定国家、理由和邀约；不改日期、外交官或战争表。
    pub fn quote_declaration(
        &self,
        attacker: &str,
        defender: &str,
        cb: Option<CasusBelli>,
        call_allies: &[String],
        date: GameDate,
    ) -> Result<DeclarationPreview, CommandError> {
        self.quote_declaration_with_humans(attacker, defender, cb, call_allies, date, None)
    }

    pub(crate) fn quote_declaration_with_humans(
        &self,
        attacker: &str,
        defender: &str,
        cb: Option<CasusBelli>,
        call_allies: &[String],
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<DeclarationPreview, CommandError> {
        self.declaration_diplomat(attacker, defender, date, true)?;
        self.check_diplomatic_action_script(attacker, defender, "declarewar", date, humans)?;
        Ok(self.plan_declaration(
            attacker,
            defender,
            cb,
            call_allies,
            (date, humans, &[]),
            true,
        )?)
    }

    pub(super) fn imperial_defender(
        &self,
        attacker: &str,
        defender: &str,
        cb: CasusBelli,
    ) -> Option<&str> {
        let e = self.hre.emperor.as_deref()?;
        (self.is_hre_member(defender)
            && (cb == CasusBelli::NoCb
                || !self.is_hre_member(attacker)
                || self.hre.free_cities.contains(defender))
            && e != attacker
            && e != defender
            && self.is_hre_member(e)
            && !self.at_war(e, defender)
            && !self.at_war(e, attacker)
            && !self.war_allies(e, attacker)
            && !self.diplomacy.allied(e, attacker))
        .then_some(e)
    }
    fn plan_declaration(
        &self,
        attacker: &str,
        defender: &str,
        cb: Option<CasusBelli>,
        call_allies: &[String],
        (date, humans, players): (GameDate, Option<&[&str]>, &[&str]),
        allow_truce_break: bool,
    ) -> Result<DeclarationPreview, WarActionError> {
        let mut available = self.casus_belli_at(attacker, defender, date, humans);
        if !self
            .diplomacy
            .insult_cb_until(attacker, defender)
            .is_some_and(|until| date < until)
        {
            available.retain(|cb| *cb != CasusBelli::Insult);
        }
        let cb = cb
            .or_else(|| available.first().copied())
            .ok_or(WarActionError::UnavailableCasusBelli)?;
        if !available.contains(&cb) {
            return Err(WarActionError::UnavailableCasusBelli);
        }
        self.plan_war(
            [attacker, defender],
            cb,
            call_allies,
            date,
            allow_truce_break,
            Some(humans.unwrap_or(players)),
        )
    }
    fn plan_war(
        &self,
        [attacker, defender]: [&str; 2],
        cb: CasusBelli,
        call_allies: &[String],
        date: GameDate,
        allow_truce_break: bool,
        seats: Option<&[&str]>,
    ) -> Result<DeclarationPreview, WarActionError> {
        let id = self.war_state.next_id;
        let mut war = War::new(id, attacker, defender, date, cb);
        for side in [WarSide::Attacker, WarSide::Defender] {
            let mut subjects = self.subject_participants(war.leader(side), date);
            if cb == CasusBelli::ColonialIndependence && side == WarSide::Defender {
                subjects.retain(|tag, _| !war.attackers().contains_key(tag));
            }
            self.check_participants(&war, side, &subjects, date, allow_truce_break)?;
            war.participants_mut(side).extend(subjects);
        }
        if let Some((owner, _)) = self.subject_tie(defender)
            && owner != attacker
            && self
                .subject_tie(attacker)
                .is_none_or(|(other, _)| other != owner)
            && self.subject_rules(defender).is_some_and(|rules| {
                rules.overlord_protects_external || !self.subject_can_fight(defender, attacker)
            })
        {
            let group = self.participant_group(owner, WarRole::CoBelligerent, date);
            if self
                .check_participants(&war, WarSide::Defender, &group, date, false)
                .is_ok()
            {
                for (tag, participant) in group {
                    war.participants_mut(WarSide::Defender)
                        .entry(tag)
                        .or_insert(participant);
                }
            }
        }
        let breaks_truce = war.attackers().keys().any(|attacker| {
            war.defenders().keys().any(|defender| {
                self.truce_between(attacker, defender)
                    .is_some_and(|truce| truce.active_on(date))
            })
        });
        if self.coalition_warning(attacker)
            && let Some(members) = self.diplomacy.coalition_members(attacker)
            && members.contains(defender)
        {
            war.activate_coalition_defense();
            self.call_coalition(&mut war, WarSide::Defender, members, date);
        }
        if cb == CasusBelli::Coalition {
            let members = self.diplomacy.coalition_members(defender).unwrap();
            self.call_coalition(&mut war, WarSide::Attacker, members, date);
        }
        if let Some(e) = self.imperial_defender(attacker, defender, cb)
            && war.side_of(e).is_none()
        {
            let group = self.participant_group(e, WarRole::CoBelligerent, date);
            if self
                .check_participants(&war, WarSide::Defender, &group, date, false)
                .is_ok()
            {
                war.participants_mut(WarSide::Defender).extend(group);
            }
        }
        let guarantors = self
            .diplomacy
            .guarantees
            .iter()
            .filter(|(_, protected)| protected == defender)
            .map(|(guarantor, _)| guarantor.as_str());
        for guarantor in guarantors.chain(self.diplomacy.trade_league_defenders(defender)) {
            if !war.involves(guarantor)
                && self.subject_can_fight(guarantor, attacker)
                && self.is_playable_country(guarantor)
            {
                let group = self.participant_group(guarantor, WarRole::Ally, date);
                let _ = self.add_participants(&mut war, WarSide::Defender, group, date);
            }
        }
        let defender_call =
            seats.and_then(|players| self.plan_defender_call(&mut war, date, players));
        let mut refusals = Vec::new();
        let mut dishonoured_allies = BTreeSet::new();
        for ally in self.diplomacy.allies_of(defender) {
            if war.participants(WarSide::Defender).contains_key(ally)
                || defender_call
                    .as_ref()
                    .is_some_and(|call| call.target == ally)
            {
                continue;
            }
            let call = self
                .evaluate_call(&war, defender, ally, date)
                .map(|quote| self.apply_yesman_to_quote(quote));
            if call.as_ref().is_ok_and(|quote| !quote.accepted) {
                dishonoured_allies.insert(ally.to_owned());
            }
            if call.is_err() || dishonoured_allies.contains(ally) {
                refusals.push(ally.to_owned());
            } else {
                let group = self.participant_group(ally, WarRole::Ally, date);
                self.add_participants(&mut war, WarSide::Defender, group, date)?;
            }
        }
        // BTreeSet preserves the existing command's tag-order when calls conflict.
        let selected: BTreeSet<_> = call_allies.iter().map(String::as_str).collect();
        let mut accepted_calls = BTreeSet::new();
        for ally in selected {
            if self
                .evaluate_call(&war, attacker, ally, date)
                .map(|quote| self.apply_yesman_to_quote(quote))
                .is_ok_and(|quote| quote.accepted)
            {
                let group = self.participant_group(ally, WarRole::Ally, date);
                self.add_participants(&mut war, WarSide::Attacker, group, date)?;
                accepted_calls.insert(ally);
            }
        }
        // 夺位报价绑定本次选中的盟友，不能默默丢弃失效邀约后开战。
        if matches!(cb, CasusBelli::TakeMandate { .. }) && accepted_calls.len() != call_allies.len()
        {
            return Err(WarActionError::CallRefused);
        }
        let attacker_allies = self
            .diplomacy
            .allies_of(attacker)
            .map(|ally| {
                let accepted = accepted_calls.contains(ally)
                    || self
                        .evaluate_call(&war, attacker, ally, date)
                        .map(|quote| self.apply_yesman_to_quote(quote))
                        .is_ok_and(|quote| quote.accepted);
                (ally.to_owned(), accepted)
            })
            .collect();
        let marriage_penalty = if self.diplomacy.married(attacker, defender) {
            -self.marriage_cost(crate::MarriageEnd::War).1
        } else {
            0
        };
        // 宣战修正是固定点数。合计所有来源再截去小数，减免不能反向增加稳定度。
        let stability_modifier = self
            .country_flat(attacker, crate::ModifierKey::StabilityCostToDeclareWar)
            .trunc()
            .clamp(i8::MIN.into(), i8::MAX.into());
        let stability_modifier = i8::try_from(stability_modifier).unwrap();
        let nominal = (stability_costs(cb, breaks_truce)
            .map(|(points, _)| i32::from(points))
            .sum::<i32>()
            + i32::from(marriage_penalty)
            + i32::from(stability_modifier))
        .max(0);
        let country = self.country(attacker).unwrap();
        let stability = country.stability;
        let ae = self
            .diplomacy
            .aggressive_expansion_milli(defender, attacker);
        let cost = DeclarationCost {
            stability_delta: -(nominal.min(i32::from(stability - MIN_STABILITY)) as i8),
            // 名义稳定惩罚每点折合 1 厌战度及 10 基础扩张；项目扩张值记录在目标国关系中。
            war_exhaustion_milli: (nominal as u16)
                .saturating_mul(1_000)
                .min(MAX_WAR_EXHAUSTION_MILLI.saturating_sub(country.war_exhaustion_milli)),
            aggressive_expansion_milli: (nominal * 10_000).min(MAX_AE_MILLI - ae),
            breaks_truce,
        };
        let manpower = [WarSide::Attacker, WarSide::Defender].map(|side| {
            war.participants(side)
                .keys()
                .filter_map(|tag| self.country(tag)?.manpower.as_ref())
                .map(|pool| pool.available)
                .sum()
        });
        Ok(DeclarationPreview {
            defender_call,
            marriage_penalty,
            stability_modifier,
            war,
            attacker_allies,
            defender_refusals: refusals,
            dishonoured_allies,
            cost,
            manpower,
        })
    }

    pub(super) fn succession_declaration(
        &self,
        a: &str,
        b: &str,
        date: GameDate,
    ) -> Result<DeclarationPreview, crate::DiplomacyError> {
        self.declaration_error(a, b, date)
            .map_err(|_| crate::DiplomacyError::InvalidDynasticAction)?;
        self.plan_war([a, b], CasusBelli::Succession, &[], date, false, None)
            .map_err(|_| crate::DiplomacyError::InvalidDynasticAction)
    }
    pub(super) fn start_succession_war(
        &mut self,
        a: &str,
        b: &str,
        date: GameDate,
    ) -> Result<u32, crate::DiplomacyError> {
        let plan = self.succession_declaration(a, b, date)?;
        Ok(self.start_war([a, b], plan, date, None))
    }
    fn start_war(
        &mut self,
        [attacker, defender]: [&str; 2],
        plan: DeclarationPreview,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> u32 {
        let DeclarationPreview {
            war,
            defender_refusals,
            dishonoured_allies,
            ..
        } = plan;
        self.end_marriage(attacker, defender, crate::MarriageEnd::War, date);
        let id = war.id();
        let independence = war.casus_belli() == CasusBelli::ColonialIndependence;
        let stocks = self.sailors_before_occupation(
            war.attackers()
                .keys()
                .chain(war.defenders().keys())
                .map(String::as_str),
        );
        self.war_state.insert(war);
        self.prune_defender_calls(date);
        self.prune_sharing(date);
        self.settle_port_stocks(stocks);
        if independence {
            self.sync_shared_sight(attacker, defender);
            for (actor, enemy) in [(attacker, defender), (defender, attacker)] {
                let arrives_on = self
                    .diplomat_return_date(actor, enemy, date)
                    .unwrap_or(date);
                if let Some(pool) = self.diplomacy.diplomats.get_mut(actor) {
                    for slot in 0..pool.tasks().len() {
                        let assigned = match &pool.tasks()[slot] {
                            DiplomatTask::ImprovingRelations { target }
                            | DiplomatTask::FabricatingClaim {
                                target_country: target,
                                ..
                            } => target == enemy,
                            _ => false,
                        };
                        if assigned {
                            pool.assign(slot, DiplomatTask::Returning { arrives_on });
                        }
                    }
                }
            }
        }
        emit(sink.as_deref_mut(), date, || EventKind::WarDeclared {
            war_id: id,
            attacker: attacker.to_owned(),
            defender: defender.to_owned(),
        });
        for side in [WarSide::Attacker, WarSide::Defender] {
            let (leader, opposing_leader) = match side {
                WarSide::Attacker => (attacker, defender),
                WarSide::Defender => (defender, attacker),
            };
            let countries: Vec<_> = self
                .war(id)
                .unwrap()
                .participants(side)
                .iter()
                .map(|(country, participant)| (country.clone(), participant.role))
                .collect();
            for (country, role) in countries {
                self.change_log
                    .country(D::DIPLOMACY | D::MODIFIERS, &country);
                if country != leader {
                    emit(sink.as_deref_mut(), date, || EventKind::WarJoined {
                        war_id: id,
                        country,
                        side,
                        role,
                        leader: leader.to_owned(),
                        opposing_leader: opposing_leader.to_owned(),
                    });
                }
            }
        }
        for ally in defender_refusals {
            self.diplomacy
                .alliances
                .remove(&alliance_key(defender, &ally));
            self.diplomacy.add_opinion_modifier(
                defender,
                &ally,
                OpinionModifier {
                    kind: OpinionModifierKind::DishonoredCall,
                    value_milli: -50_000,
                    yearly_decay_milli: 5_000,
                    max_abs_milli: 50_000,
                },
            );
            if dishonoured_allies.contains(&ally) {
                self.apply_dishonour(&ally, date, sink.as_deref_mut());
            }
            self.change_log.country(D::DIPLOMACY, &ally);
            self.settle_armies_after_passage_loss([defender, &ally], date);
            emit(sink.as_deref_mut(), date, || EventKind::AllianceBroken {
                actor: ally,
                target: defender.to_owned(),
            });
        }
        id
    }

    fn apply_dishonour(&mut self, ally: &str, date: GameDate, sink: Option<&mut EventSink>) {
        let days = self.diplomacy_rules.dishonoured_alliance_days;
        let id = "dishonoured_alliance";
        if days == 0
            || date.checked_add_days(days).is_none()
            || !self
                .script_catalog
                .modifiers
                .get(id)
                .is_some_and(|def| def.invalid_keys.is_empty() && !def.values.is_empty())
        {
            return;
        }
        self.script_change(
            &crate::script::ScopeContext::country(ally),
            &crate::script::EffectStmt::AddModifier {
                id: id.into(),
                duration: Some(days),
                hidden: false,
            },
            date,
            sink,
        )
        .expect("validated country modifier and duration");
    }

    fn call_coalition(
        &self,
        war: &mut War,
        side: WarSide,
        members: &BTreeSet<String>,
        date: GameDate,
    ) {
        for country in members {
            if war.involves(country) || self.diplomacy.subject(country).is_some() {
                continue;
            }
            let group = self.participant_group(country, WarRole::CoBelligerent, date);
            // A conflicting member keeps its membership and the rest of the coalition can join.
            let _ = self.add_participants(war, side, group, date);
        }
    }

    fn subject_participants(&self, root: &str, date: GameDate) -> BTreeMap<String, WarParticipant> {
        let mut participants = BTreeMap::new();
        let mut pending = vec![root];
        while let Some(overlord) = pending.pop() {
            let direct = self
                .diplomacy
                .subjects
                .iter()
                .map(|(tag, tie)| (tag, &tie.overlord, true))
                .chain(
                    self.diplomacy
                        .tributary_overlords
                        .iter()
                        .map(|(tag, owner)| (tag, owner, false)),
                );
            for (subject, owner, ordinary) in direct {
                if owner.as_str() == overlord
                    && subject != root
                    && !participants.contains_key(subject)
                    && self
                        .subject_rules(subject)
                        .map_or(ordinary, |rule| rule.joins_overlords_wars)
                {
                    participants.insert(
                        subject.clone(),
                        WarParticipant {
                            role: WarRole::Subject,
                            joined_on: date,
                            overlord: Some(overlord.to_owned()),
                        },
                    );
                    pending.push(subject.as_str());
                }
            }
        }
        participants
    }

    fn participant_group(
        &self,
        country: &str,
        role: WarRole,
        date: GameDate,
    ) -> BTreeMap<String, WarParticipant> {
        let mut group = self.subject_participants(country, date);
        group.insert(
            country.to_owned(),
            WarParticipant {
                role,
                joined_on: date,
                overlord: None,
            },
        );
        group
    }

    fn check_participants(
        &self,
        war: &War,
        side: WarSide,
        group: &BTreeMap<String, WarParticipant>,
        date: GameDate,
        allow_truce_break: bool,
    ) -> Result<(), WarActionError> {
        let friends = war.participants(side);
        let enemies = war.participants(side.opposite());
        for country in group.keys() {
            if self.country(country).is_none()
                || enemies.keys().any(|enemy| {
                    country == enemy
                        || self.at_war(country, enemy)
                        || self.war_allies(country, enemy)
                        || (!allow_truce_break
                            && self
                                .truce_between(country, enemy)
                                .is_some_and(|truce| truce.active_on(date)))
                })
                || friends
                    .keys()
                    .chain(group.keys())
                    .any(|friend| self.at_war(country, friend))
            {
                return Err(WarActionError::ParticipationConflict);
            }
        }
        Ok(())
    }

    fn add_participants(
        &self,
        war: &mut War,
        side: WarSide,
        group: BTreeMap<String, WarParticipant>,
        date: GameDate,
    ) -> Result<(), WarActionError> {
        self.check_participants(war, side, &group, date, false)?;
        for (country, participant) in group {
            war.participants_mut(side)
                .entry(country)
                .or_insert(participant);
        }
        Ok(())
    }

    pub fn quote_call_to_arms(
        &self,
        war_id: u32,
        caller: &str,
        ally: &str,
        date: GameDate,
    ) -> DiplomaticQuote {
        match self
            .war(war_id)
            .ok_or(WarActionError::UnknownWar)
            .and_then(|war| self.evaluate_call(war, caller, ally, date))
        {
            Ok(quote) => self.apply_yesman_to_quote(quote),
            Err(error) => DiplomaticQuote {
                allowed: false,
                accepted: false,
                score: 0,
                reasons: Vec::new(),
                error_code: Some(error.error_code()),
            },
        }
    }

    fn evaluate_call(
        &self,
        war: &War,
        caller: &str,
        ally: &str,
        date: GameDate,
    ) -> Result<DiplomaticQuote, WarActionError> {
        let side = war
            .side_of(caller)
            .filter(|&side| {
                war.leader(side) == caller
                    || (side == WarSide::Defender
                        && self.hre.emperor.as_deref() == Some(caller)
                        && war.participants(side)[caller].role == WarRole::CoBelligerent)
            })
            .ok_or(WarActionError::NotWarLeader)?;
        if war.involves(ally) {
            return Err(WarActionError::AlreadyParticipating);
        }
        if self.country(ally).is_none() {
            return Err(WarError::UnknownCountry.into());
        }
        if !self.diplomacy.allied(caller, ally)
            || !self.subject_can_ally(ally, caller)
            || (self.subject_tie(ally).is_some()
                && !self.subject_can_fight(ally, war.leader(side.opposite())))
        {
            return Err(WarActionError::ParticipationConflict);
        }
        let group = self.participant_group(ally, WarRole::Ally, date);
        self.check_participants(war, side, &group, date, false)?;
        Ok(self.score_call(side, caller, ally))
    }
    fn score_call(&self, side: WarSide, caller: &str, ally: &str) -> DiplomaticQuote {
        let reasons = vec![
            AcceptanceReason {
                factor: AcceptanceFactor::Base,
                score: if side == WarSide::Defender { 30 } else { -10 },
            },
            AcceptanceReason {
                factor: AcceptanceFactor::Opinion,
                score: self.opinion_milli(ally, caller).unwrap() / 2_000,
            },
            AcceptanceReason {
                factor: AcceptanceFactor::TargetAtWar,
                score: if self.wars_of(ally).next().is_some() {
                    -30
                } else {
                    0
                },
            },
        ];
        let score = reasons.iter().map(|reason| reason.score).sum();
        let accepted = score > 0;
        DiplomaticQuote {
            allowed: true,
            accepted,
            score,
            reasons,
            error_code: (!accepted).then_some(WarActionError::CallRefused.error_code()),
        }
    }

    pub(crate) fn call_to_arms(
        &mut self,
        war_id: u32,
        caller: &str,
        ally: &str,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), WarActionError> {
        let war = self.war(war_id).ok_or(WarActionError::UnknownWar)?;
        let quote = self.apply_yesman_to_quote(self.evaluate_call(war, caller, ally, date)?);
        if !quote.accepted {
            return Err(WarActionError::CallRefused);
        }
        let side = war.side_of(caller).unwrap();
        let mut group = self.participant_group(ally, WarRole::Ally, date);
        group.retain(|country, _| !war.involves(country));
        self.commit_war_participants(war_id, side, group, date, sink);
        Ok(())
    }

    /// 让 `country` 依次加入 `reference` 所在的指定阵营；冲突的战争不变。
    pub(super) fn join_wars_of(
        &mut self,
        country: &str,
        reference: &str,
        side: WarSide,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        if country == reference || self.owned_land_provinces(country).next().is_none() {
            return;
        }
        let war_ids: Vec<_> = self
            .wars_of(reference)
            .filter(|war| war.side_of(reference) == Some(side))
            .map(War::id)
            .collect();
        for war_id in war_ids {
            let war = &self.war_state.active[&war_id];
            if war.involves(country) || war.started_on() > date {
                continue;
            }
            let mut group = self.participant_group(country, WarRole::Ally, date);
            group.retain(|member, _| war.side_of(member) != Some(side));
            if self
                .check_participants(war, side, &group, date, false)
                .is_ok()
            {
                self.commit_war_participants(war_id, side, group, date, sink.as_deref_mut());
            }
        }
    }

    fn commit_war_participants(
        &mut self,
        war_id: u32,
        side: WarSide,
        group: BTreeMap<String, WarParticipant>,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        let stocks = self.sailors_before_occupation(
            group
                .keys()
                .chain(
                    self.war_state.active[&war_id]
                        .participants(side.opposite())
                        .keys(),
                )
                .map(String::as_str),
        );
        for (country, participant) in group {
            let role = participant.role;
            self.war_state
                .add_participant(war_id, side, country.clone(), participant);
            self.change_log
                .country(D::DIPLOMACY | D::MODIFIERS, &country);
            emit(sink.as_deref_mut(), date, || EventKind::WarJoined {
                war_id,
                country,
                side,
                role,
                leader: self.war_state.active[&war_id].leader(side).to_owned(),
                opposing_leader: self.war_state.active[&war_id]
                    .leader(side.opposite())
                    .to_owned(),
            });
        }
        self.settle_port_stocks(stocks);
        self.prune_defender_calls(date);
        self.prune_sharing(date);
        for country in self.war_state.active[&war_id]
            .participants(side.opposite())
            .keys()
        {
            self.change_log
                .country(D::DIPLOMACY | D::MODIFIERS, country);
        }
    }

    pub(crate) fn force_war(
        &mut self,
        attacker: &str,
        defender: &str,
        date: GameDate,
    ) -> Result<u32, WarError> {
        if self.colonial_pair(attacker, defender) {
            return self.declare_war(attacker, defender, date);
        }
        self.check_declaration(attacker, defender, None)
            .map_err(WarActionError::legacy)?;
        self.war_state
            .truces
            .retain(|truce| !truce.binds(attacker, defender));
        for country in [attacker, defender] {
            self.change_log
                .country(D::DIPLOMACY | D::MODIFIERS, country);
        }
        let id = self.war_state.next_id;
        self.war_state
            .insert(War::new(id, attacker, defender, date, CasusBelli::NoCb));
        Ok(id)
    }

    pub(crate) fn restore_wars(
        &mut self,
        mut wars: WarState,
        date: GameDate,
    ) -> Result<(), SaveError> {
        let mut pairs = BTreeMap::new();
        for (&id, war) in &mut wars.active {
            war.restore_leaders();
            if war.historical_goal().is_some_and(|goal| {
                goal.goal.trim().is_empty()
                    || goal
                        .country
                        .as_deref()
                        .is_some_and(|tag| self.country(tag).is_none())
                    || goal
                        .province
                        .is_some_and(|id| self.goal_province(TickingGoal::Province(id)).is_none())
            }) || war.capital_score_milli.unsigned_abs()
                > u64::from(self.diplomacy_rules.goal_cap_milli)
                || (war.capital_score_milli != 0 && self.ticking_goal(war).is_none())
            {
                return Err(SaveError::InvalidWar);
            }
            if war.casus_belli() == CasusBelli::ColonialIndependence {
                if self.diplomacy_rules.independence_cost_milli.is_none()
                    || !self.colonial_pair(war.attacker(), war.defender())
                {
                    return Err(SaveError::InvalidWar);
                }
            } else if let CasusBelli::TakeMandate { reign } = war.casus_belli() {
                let rules = &self.script_catalog.celestial_rules;
                if !rules.enabled
                    || rules.mandate_war.is_none()
                    || reign > self.celestial.reign
                    || matches!(
                        self.celestial.seat,
                        crate::CelestialSeat::Disabled | crate::CelestialSeat::Vacant
                    )
                    || (reign == self.celestial.reign
                        && self
                            .celestial_emperor()
                            .is_some_and(|tag| tag != war.defender()))
                {
                    return Err(SaveError::InvalidWar);
                }
            } else if matches!(
                war.casus_belli(),
                CasusBelli::Covert(crate::espionage::CovertWarGoal::EnforceRebelDemands {
                    faction: 0
                })
            ) {
                return Err(SaveError::InvalidWar);
            }
            if id == 0 || id != war.id() || war.started_on() > date {
                return Err(SaveError::InvalidWar);
            }
            for side in [WarSide::Attacker, WarSide::Defender] {
                let participants = war.participants(side);
                for (country, participant) in participants {
                    if self.country(country).is_none()
                        || participant.joined_on < war.started_on()
                        || participant.joined_on > date
                        || (participant.role == WarRole::Leader) != (country == war.leader(side))
                        || war.participants(side.opposite()).contains_key(country)
                        || (participant.role == WarRole::Subject) != participant.overlord.is_some()
                        || participant.overlord.as_ref().is_some_and(|ruler| {
                            ruler == country || !participants.contains_key(ruler)
                        })
                    {
                        return Err(SaveError::InvalidWar);
                    }
                    for ally in participants.keys().filter(|ally| *ally > country) {
                        let pair = alliance_key(country, ally);
                        if pairs.insert(pair, false) == Some(true) {
                            return Err(SaveError::InvalidWar);
                        }
                    }
                }
                // Every subject must reach a non-subject in this side's validated map.
                for (tag, participant) in participants {
                    if participant.role == WarRole::Subject
                        && !std::iter::successors(Some(tag.as_str()), |tag| {
                            participants[*tag].overlord.as_deref()
                        })
                        .take(participants.len())
                        .any(|tag| participants[tag].role != WarRole::Subject)
                    {
                        return Err(SaveError::InvalidWar);
                    }
                }
                if !participants.contains_key(war.leader(side)) {
                    return Err(SaveError::InvalidWar);
                }
            }
            for attacker in war.attackers().keys() {
                for defender in war.defenders().keys() {
                    if pairs
                        .insert(alliance_key(attacker, defender), true)
                        .is_some()
                    {
                        return Err(SaveError::InvalidWar);
                    }
                }
            }
        }
        if wars.next_id == 0
            || wars
                .active
                .keys()
                .next_back()
                .is_some_and(|id| *id >= wars.next_id)
        {
            return Err(SaveError::InvalidWar);
        }
        let mut proposals = BTreeSet::new();
        for (&id, offer) in &wars.peace_offers {
            let war = wars
                .active
                .get(&offer.war_id)
                .ok_or(SaveError::InvalidWar)?;
            if id == 0
                || id > wars.last_peace_offer
                || offer.sent_on < war.started_on()
                || offer.sent_on > date
                || !war.binds(&offer.proposer, &offer.target)
                || !proposals.insert((&offer.proposer, &offer.target))
            {
                return Err(SaveError::InvalidWar);
            }
        }
        for rejection in &wars.peace_rejections {
            let war = wars
                .active
                .get(&rejection.war_id)
                .ok_or(SaveError::InvalidWar)?;
            if rejection.rejected_on < war.started_on()
                || rejection.rejected_on > date
                || !war.binds(&rejection.proposer, &rejection.target)
                || !proposals.insert((&rejection.proposer, &rejection.target))
            {
                return Err(SaveError::InvalidWar);
            }
        }
        let mut truce_pairs = BTreeSet::new();
        for truce in &wars.truces {
            let [left, right] = truce.countries();
            let mut pair = [left.clone(), right.clone()];
            pair.sort();
            if !truce.valid_terms()
                || left == right
                || self.country(left).is_none()
                || self.country(right).is_none()
                || !truce_pairs.insert((pair[0].clone(), pair[1].clone()))
            {
                return Err(SaveError::InvalidWar);
            }
        }
        wars.reindex();
        self.war_state = wars;
        Ok(())
    }
}

impl World {
    /// Private reasons are independent of the public v19 declaration enum.
    pub fn covert_casus_belli(
        &self,
        actor: &str,
        target: &str,
        date: GameDate,
    ) -> Vec<&'static str> {
        self.covert_war_goals(actor, target, date)
            .into_iter()
            .map(|g| g.reason())
            .collect()
    }
    pub fn covert_war_goals(
        &self,
        actor: &str,
        target: &str,
        date: GameDate,
    ) -> Vec<crate::espionage::CovertWarGoal> {
        use crate::espionage::{CovertEffect, CovertWarGoal as Goal, NetworkKey};
        if self.diplomacy.subject(actor).is_some() {
            return Vec::new();
        }
        let discovered = self
            .spy_network(&NetworkKey::new(target, actor))
            .discovered_until
            .is_some_and(|end| date < end)
            .then_some(Goal::SpyDiscovered);
        self.espionage
            .operations
            .values()
            .filter(|op| {
                op.actor == actor
                    && op.target == target
                    && op.started_on <= date
                    && date < op.expires_on
                    && self.valid_covert_operation(op)
            })
            .filter_map(|op| match &op.effect {
                CovertEffect::CasusBelli(id) => match id.as_str() {
                    "cb_trade_conflict" => Some(Goal::BlockadePorts),
                    "cb_ottoman_subjugation_war" => Some(Goal::EstablishEyalet),
                    "cb_force_tributary_mission" => Some(Goal::ForceTributary),
                    "cb_spread_the_true_faith" => Some(Goal::SpreadFaith),
                    _ => None,
                },
                CovertEffect::Support {
                    uprising: true,
                    faction,
                    ..
                } if self.script_catalog.enabled_dlcs.contains("Art of War") => {
                    Some(Goal::EnforceRebelDemands { faction: *faction })
                }
                _ => None,
            })
            .chain(discovered)
            .filter(|goal| {
                self.diplomacy_rules
                    .covert
                    .goals
                    .contains_key(goal.reason())
            })
            .collect()
    }
}
