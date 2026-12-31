// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    ShipCondition, WarSide,
    naval::{NavalBattle, NavalBattleReport, PendingShipLoss},
};

use augustus_engine::rng::RandomStream;

const CAPTURED_SHIP_STRENGTH: u32 = 300;
const CAPTURED_SHIP_MORALE: u32 = 300;

type NavalCommanders = BTreeMap<(u32, u32), [Option<(u32, crate::leaders::LeaderContext)>; 2]>;
type BattleGroups = BTreeMap<(u32, u32), [BTreeSet<u32>; 2]>;

impl World {
    pub fn strait_sea(&self, from: u32, to: u32) -> Option<u32> {
        self.naval_rules.straits.get(&from)?.get(&to).copied()
    }

    pub fn straits(&self) -> impl Iterator<Item = (u32, u32, u32)> + '_ {
        self.naval_rules.straits.iter().flat_map(|(&a, ends)| {
            ends.range((std::ops::Bound::Excluded(a), std::ops::Bound::Unbounded))
                .map(move |(&b, &sea)| (a, b, sea))
        })
    }

    /// Until a voyage leg lands, the fleet occupies its source province.
    pub fn strait_blockaded(&self, country: &str, a: u32, b: u32) -> bool {
        let Some(sea) = self.strait_sea(a, b) else {
            return false;
        };
        self.fleets().values().any(|fleet| {
            fleet.province == sea
                && !fleet.retreating
                && self
                    .wars_of(country)
                    .filter(|war| war.binds(country, &fleet.country))
                    .any(|war| !self.controls_both_strait_banks(country, war, a, b))
        })
    }

    pub(super) fn controls_both_strait_banks(
        &self,
        country: &str,
        war: &crate::War,
        a: u32,
        b: u32,
    ) -> bool {
        let side = war.side_of(country);
        [a, b].into_iter().all(|bank| {
            self.province(bank)
                .and_then(|p| p.controller.as_deref())
                .is_some_and(|tag| war.side_of(tag) == side)
        })
    }

    /// 把海峡按控制岸边的参战国分组，只有准备派舰的对手需要判断该场战争的双岸例外。
    pub(super) fn straits_by_controller(&self) -> BTreeMap<&str, Vec<(u32, u32, u32)>> {
        let mut banks = BTreeMap::<&str, Vec<_>>::new();
        for (a, b, sea) in self.straits() {
            for bank in [a, b] {
                if let Some(tag) = self.provinces[&bank].controller.as_deref()
                    && self.war_state.by_country.contains_key(tag)
                {
                    banks.entry(tag).or_default().push((a, b, sea));
                }
            }
        }
        banks
    }

    pub(crate) fn hostile_fleet_seas(&self, tag: &str) -> BTreeSet<u32> {
        if self.wars_of(tag).next().is_none() {
            return BTreeSet::new();
        }
        self.fleets()
            .values()
            .filter(|fleet| {
                self.naval_rules.sea_edges.contains_key(&fleet.province)
                    && !fleet.retreating
                    && self.at_war(tag, &fleet.country)
            })
            .map(|fleet| fleet.province)
            .collect()
    }

    pub fn inland_sea(&self, province: u32) -> bool {
        self.naval_rules.inland_seas.contains(&province)
    }

    pub fn fleet_engaged(&self, id: u32) -> bool {
        let Some(fleet) = self.fleets().get(&id) else {
            return false;
        };
        !fleet.retreating
            && self.naval_rules.sea_edges.contains_key(&fleet.province)
            && self.wars_of(&fleet.country).next().is_some()
            && self.fleets().values().any(|other| {
                other.province == fleet.province
                    && !other.retreating
                    && self.at_war(&fleet.country, &other.country)
            })
    }

    pub fn naval_battle_at(&self, sea: u32) -> bool {
        self.fleets()
            .iter()
            .any(|(&id, fleet)| fleet.province == sea && self.fleet_engaged(id))
    }

    fn naval_engagements(&self) -> BTreeMap<u32, Vec<(u32, u32)>> {
        if self.war_state.by_country.is_empty() {
            return BTreeMap::new();
        }
        let mut present: Vec<_> = self
            .fleets()
            .iter()
            .filter(|(_, fleet)| {
                !fleet.retreating && self.naval_rules.sea_edges.contains_key(&fleet.province)
            })
            .map(|(&id, fleet)| (fleet.province, id))
            .collect();
        present.sort_unstable();
        present
            .chunk_by(|a, b| a.0 == b.0)
            .filter_map(|ids| {
                let mut pairs = Vec::new();
                for (i, &(_, a)) in ids.iter().enumerate() {
                    for &(_, b) in &ids[i + 1..] {
                        if self.at_war(&self.fleets()[&a].country, &self.fleets()[&b].country) {
                            pairs.push((a, b));
                        }
                    }
                }
                (!pairs.is_empty()).then_some((ids[0].0, pairs))
            })
            .collect()
    }

    /// 返回当前舰队在同一片海域交火的双方舰队，按进攻方、防守方排列。
    pub fn active_naval_battle(&self, fleet: u32) -> Option<(u32, u32, [BTreeSet<u32>; 2])> {
        let unit = self.fleets().get(&fleet)?;
        if !self.fleet_engaged(fleet) {
            return None;
        }
        let sea = unit.province;
        let groups = self.naval_battle_groups(&self.naval_engagements());
        groups.into_iter().find_map(|((province, war), sides)| {
            (province == sea && sides.iter().any(|ships| ships.contains(&fleet)))
                .then_some((sea, war, sides))
        })
    }

    /// 按结束顺序读取序号大于 `cursor` 的海战记录。
    pub fn naval_battle_reports(&self, cursor: u64) -> impl Iterator<Item = &NavalBattleReport> {
        self.naval
            .battle_reports
            .iter()
            .filter(move |report| report.seq > cursor)
    }

    pub fn latest_naval_battle_report(&self) -> u64 {
        self.naval
            .battle_reports
            .back()
            .map_or(0, |report| report.seq)
    }

    fn naval_battle_groups(&self, engagements: &BTreeMap<u32, Vec<(u32, u32)>>) -> BattleGroups {
        let mut groups = BattleGroups::new();
        for (&sea, pairs) in engagements {
            for &(a, b) in pairs {
                let left = &self.fleets()[&a].country;
                let right = &self.fleets()[&b].country;
                for war in self.wars_of(left).filter(|war| war.binds(left, right)) {
                    let side = usize::from(war.side_of(left) == Some(WarSide::Defender));
                    let fleets = groups.entry((sea, war.id())).or_default();
                    fleets[side].insert(a);
                    fleets[1 - side].insert(b);
                }
            }
        }
        groups
    }

    /// 每日按当前海区和本方最高外交科技重新部署，不保留跨日队列。
    fn naval_line(&self, sea: u32, fleets: &BTreeSet<u32>) -> BTreeMap<u32, u32> {
        let rules = &self.naval_rules;
        let tech = fleets
            .iter()
            .filter_map(|id| self.country(&self.fleets()[id].country)?.dip_tech)
            .max()
            .unwrap_or_default();
        let mut width = rules.engagement_by_tech.range(..=tech).fold(
            rules.engagement_base.unwrap_or_default(),
            |sum, (_, value)| sum.saturating_add(*value),
        );
        let coastal = rules.coastal_supply.as_ref().map_or_else(
            || {
                rules
                    .landing_coasts
                    .values()
                    .any(|waters| waters.contains(&sea))
            },
            |waters| waters.contains_key(&sea),
        );
        if coastal {
            let factor = Money::ONE
                .saturating_add(rules.coastal_engagement_modifier)
                .max(Money::ZERO);
            width = u32::try_from(Money::from(width).saturating_mul(factor).floor())
                .unwrap_or(u32::MAX);
        }
        let mut candidates = Vec::new();
        for id in fleets {
            let fleet = &self.fleets()[id];
            for (&ship, model) in &fleet.ships {
                if fleet.ship_condition(ship).morale > 0 {
                    let kind = rules.ships[model].kind;
                    candidates.push((ship, *id, rules.engagement_cost[&kind]));
                }
            }
        }
        candidates.sort_unstable();
        let mut line = BTreeMap::new();
        // 没有一艘有士气的船能入列时，仍派编号最小的一艘接战，避免双方永远空射。
        let first = candidates.first().copied();
        for (ship, fleet, cost) in candidates {
            if let Some(left) = width.checked_sub(cost) {
                width = left;
                line.insert(ship, fleet);
            }
        }
        if line.is_empty()
            && let Some((ship, fleet, _)) = first
        {
            line.insert(ship, fleet);
        }
        line
    }

    /// 双方只向前列开火。同舰同时涉及多场战争时仍然每日只开火一次。
    fn open_naval_battle_records(
        &mut self,
        groups: &BattleGroups,
        date: GameDate,
    ) -> BTreeMap<u32, (u32, u32)> {
        let mut targets = BTreeMap::new();
        for (&(sea, war), sides) in groups {
            let lines = self
                .naval_rules
                .engagement_base
                .map(|_| sides.each_ref().map(|side| self.naval_line(sea, side)));
            let naval = &mut *self.naval;
            let index = naval
                .battles
                .iter()
                .position(|battle| battle.sea == sea && battle.war == war)
                .unwrap_or_else(|| {
                    let index = naval.battles.len();
                    naval.battles.push(NavalBattle {
                        sea,
                        war,
                        started: date,
                        sides: Default::default(),
                    });
                    index
                });
            let battle = &mut naval.battles[index];
            for (side, fleets) in sides.iter().enumerate() {
                let summary = &mut battle.sides[side];
                for id in fleets {
                    let fleet = &naval.fleets[id];
                    let deployed =
                        |ship: &u32| lines.as_ref().is_none_or(|l| l[side].contains_key(ship));
                    if let Some(lines) = &lines {
                        for (&ship, (&target, &enemy)) in fleet
                            .ships
                            .keys()
                            .filter(|s| deployed(s))
                            .zip(lines[1 - side].iter().cycle())
                        {
                            targets.entry(ship).or_insert((target, enemy));
                        }
                    }
                    summary.countries.insert(fleet.country.clone());
                    summary.ships.extend(
                        fleet
                            .ships
                            .iter()
                            .filter(|(ship, _)| deployed(ship))
                            .map(|(&ship, model)| (ship, self.naval_rules.ships[model].kind)),
                    );
                }
            }
        }
        targets
    }

    /// One roll per lost ship, after the winner is known. The battle date and
    /// stable ship ID make reloads independent of unrelated random streams.
    fn capture_ship(
        &mut self,
        ship: u32,
        loss: PendingShipLoss,
        winners: &BTreeSet<u32>,
        date: GameDate,
        fleet_bonus: impl Fn(u32) -> i64,
    ) -> bool {
        let Some(&id) = winners.intersection(&loss.attackers).find(|id| {
            self.fleets().get(id).is_some_and(|fleet| {
                !fleet.retreating
                    && fleet.province == loss.sea
                    && self
                        .war(loss.war)
                        .is_some_and(|war| war.binds(&loss.owner, &fleet.country))
            })
        }) else {
            return false;
        };
        let tag = &self.fleets()[&id].country;
        let chance = (self.country_rate(tag, crate::ModifierKey::CaptureShipChance)
            + self.fleet_leader_rate(id, "capture_ship_chance")
            + fleet_bonus(id))
        .clamp(0, 1000);
        let day =
            (i64::from(date.year()) * 12 + i64::from(date.month())) * 32 + i64::from(date.day());
        let mut stream = RandomStream::seeded((day as u64) << 32 | u64::from(ship));
        if stream.next_bounded(1000) >= chance as u64 {
            return false;
        }
        let fleet = self.naval.fleets.get_mut(&id).unwrap();
        if let Some(origin) = loss.flagship {
            fleet.flagships.insert(ship, origin);
        }
        fleet.ships.insert(ship, loss.model);
        fleet.condition.insert(
            ship,
            ShipCondition {
                hull: CAPTURED_SHIP_STRENGTH,
                morale: CAPTURED_SHIP_MORALE,
            },
        );
        self.change_log.country(
            D::TREASURY | D::MILITARY | D::BLOCKADES | D::PROVINCE_ECO,
            &fleet.country,
        );
        true
    }

    fn finish_naval_battle_records(
        &mut self,
        groups: &BattleGroups,
        commanders: &NavalCommanders,
        date: GameDate,
        fleet_bonus: impl Fn(u32) -> i64,
    ) {
        if self.naval.battles.is_empty() {
            return;
        }
        let after = self.naval_battle_groups(&self.naval_engagements());
        for mut battle in std::mem::take(&mut self.naval.battles) {
            let key = (battle.sea, battle.war);
            let before = groups.get(&key);
            if after.contains_key(&key) {
                self.naval.battles.push(battle);
                continue;
            }
            let winner = before.and_then(|sides| {
                let held = sides.each_ref().map(|fleets| {
                    fleets.iter().any(|id| {
                        self.fleets()
                            .get(id)
                            .is_some_and(|fleet| !fleet.retreating && fleet.province == battle.sea)
                    })
                });
                (held[0] != held[1]).then_some(usize::from(held[1]))
            });
            let mut captured = [[0; 4]; 2];
            for (index, side) in battle.sides.iter_mut().enumerate() {
                for (&ship, &kind) in &side.ships {
                    if !self
                        .naval
                        .pending_ship_losses
                        .get(&ship)
                        .is_some_and(|loss| (loss.sea, loss.war) == key)
                    {
                        continue;
                    }
                    let loss = self.naval.pending_ship_losses.remove(&ship).unwrap();
                    if let (Some(win), Some(sides)) = (winner, before)
                        && win != index
                        && self.capture_ship(ship, loss, &sides[win], date, &fleet_bonus)
                    {
                        captured[index][kind as usize] += 1;
                    } else {
                        self.naval.special_ships.remove(&ship);
                        side.sunk.insert(ship);
                    }
                }
            }
            let mut sides = battle.sides.each_ref().map(|side| side.report());
            for (side, counts) in sides.iter_mut().zip(captured) {
                side.captured = counts;
            }
            let report = NavalBattleReport {
                seq: self.latest_naval_battle_report() + 1,
                sea: battle.sea,
                ended: date,
                winner,
                sides,
            };
            self.settle_naval_tradition(&report, commanders.get(&key));
            self.naval.battle_reports.push_back(report);
            if self.naval.battle_reports.len() > 256 {
                self.naval.battle_reports.pop_front();
            }
        }
    }

    // 与陆战相同，双方共享按总损失占比折算的传统，每方按参战国分摊。
    fn settle_naval_tradition(
        &mut self,
        report: &NavalBattleReport,
        commanders: Option<&[Option<(u32, crate::leaders::LeaderContext)>; 2]>,
    ) {
        use crate::tradition::{Branch, MICRO_PER_POINT, TraditionSource};
        let entered: i64 = report
            .sides
            .iter()
            .flat_map(|s| s.entered)
            .map(i64::from)
            .sum();
        let lost: i64 = report
            .sides
            .iter()
            .flat_map(|s| s.sunk.into_iter().chain(s.captured))
            .map(i64::from)
            .sum();
        if lost == 0 || entered == 0 {
            return;
        }
        let pool = lost.min(entered) * MICRO_PER_POINT / entered;
        for (i, side) in report.sides.iter().enumerate() {
            for tag in &side.countries {
                let gained = self
                    .change_tradition(
                        tag,
                        Branch::Navy,
                        pool / side.countries.len() as i64,
                        TraditionSource::Battle(report.seq as u32),
                        report.ended,
                    )
                    .unwrap_or_default();
                if let Some((fleet, ctx)) = commanders.and_then(|cs| cs[i].as_ref())
                    && self.generals()[&ctx.leader_id].country == *tag
                {
                    crate::leaders::try_grant_naval_battle_leader_trait(self, *fleet, gained, ctx);
                }
            }
        }
    }

    pub(super) fn resolve_naval_combat(&mut self, date: GameDate) {
        self.resolve_naval_combat_with_bonus(date, |_| 0);
    }

    pub(in crate::world) fn resolve_naval_combat_with_bonus(
        &mut self,
        date: GameDate,
        fleet_bonus: impl Fn(u32) -> i64,
    ) {
        let engagements = self.naval_engagements();
        let groups = self.naval_battle_groups(&engagements);
        let mut targets = self.open_naval_battle_records(&groups, date);
        let commanders: BTreeMap<_, _> = groups
            .iter()
            .map(|(&key, sides)| {
                (
                    key,
                    sides.each_ref().map(|ids| {
                        ids.iter()
                            .filter_map(|&id| Some((id, self.naval_leader_context(id)?)))
                            .max_by_key(|(id, ctx)| {
                                let l = &self.generals()[&ctx.leader_id];
                                (l.fire + l.shock, l.maneuver, std::cmp::Reverse(*id))
                            })
                    }),
                )
            })
            .collect();
        let mut opponents = BTreeMap::<u32, BTreeSet<u32>>::new();
        for &(a, b) in engagements.values().flatten() {
            opponents.entry(a).or_default().insert(b);
            opponents.entry(b).or_default().insert(a);
        }
        let mut damage = BTreeMap::<(u32, u32), (u32, u32, BTreeSet<u32>)>::new();
        for (&id, enemies) in &opponents {
            self.clear_protection(id);
            let fleet = &self.fleets()[&id];
            if self.naval_rules.engagement_base.is_none() {
                let all: BTreeMap<_, _> = enemies
                    .iter()
                    .flat_map(|&enemy| {
                        self.fleets()[&enemy]
                            .ships
                            .keys()
                            .map(move |&ship| (ship, enemy))
                    })
                    .collect();
                targets.extend(
                    fleet
                        .ships
                        .keys()
                        .copied()
                        .zip(all.iter().map(|(&ship, &fleet)| (ship, fleet)).cycle()),
                );
            }
            let inland = self.inland_sea(fleet.province);
            let heavy = self.country_rate(&fleet.country, crate::ModifierKey::HeavyShipPower);
            let galley = self.country_rate(&fleet.country, crate::ModifierKey::GalleyPower);
            for (&ship, model) in &fleet.ships {
                let Some(&(target, enemy)) = targets.get(&ship) else {
                    continue;
                };
                let health = fleet.ship_condition(ship);
                if health.morale == 0 {
                    continue;
                }
                let attack = &self.naval_rules.ships[model];
                let defense = &self.naval_rules.ships[&self.fleets()[&enemy].ships[&target]];
                let bonus = if inland && attack.kind == ShipKind::Galley {
                    self.naval_rules.galley_inland_bonus
                } else {
                    Money::ZERO
                };
                let offense = self.ship_effects(ship);
                let target_stats = self.ship_effects(target);
                use crate::revolution::guard::ShipEffects;
                let power = Money::from(attack.cannons)
                    * ShipEffects::factor(offense.cannons)
                    * ShipEffects::factor(
                        offense.power
                            + match attack.kind {
                                ShipKind::Heavy => heavy,
                                ShipKind::Galley => galley,
                                _ => 0,
                            },
                    )
                    * Money::from(health.hull)
                    * (Money::ONE + bonus)
                    * self.naval_leader_damage_factor(id, enemy, attack.kind)
                    / (Money::from(defense.hull)
                        * Money::from(20)
                        * ShipEffects::factor(target_stats.hull).max(Money::new(1, 3)));
                let hull = u32::try_from(power.ceil()).unwrap_or(0);
                let morale = 20u32.saturating_add(hull.saturating_mul(2));
                let morale = u32::try_from(
                    (Money::from(morale) * ShipEffects::factor(offense.morale_damage)).ceil(),
                )
                .unwrap_or(u32::MAX);
                let total = damage.entry((enemy, target)).or_default();
                total.0 = total.0.saturating_add(hull);
                total.1 = total.1.saturating_add(morale);
                if hull > 0 {
                    total.2.insert(id);
                }
            }
        }
        for (id, enemies) in &opponents {
            if !enemies.is_empty() {
                let fleet = self.naval.fleets.get_mut(id).unwrap();
                fleet.movement = None;
                self.change_log
                    .country(D::MILITARY | D::BLOCKADES, &fleet.country);
            }
        }
        for ((id, ship), (hull, morale, attackers)) in damage {
            let tag = &self.fleets()[&id].country;
            let durability = (self.country_factor(tag, crate::ModifierKey::ShipDurability)
                + self.ship_effects(ship).durability)
                .max(1) as u64;
            let hull = (u64::from(hull) * 1000).div_ceil(durability).min(1000) as u32;
            let hit = (self.country_factor(tag, crate::ModifierKey::SunkShipMoraleHitRecieved) / 20)
                .min(1000) as u32;
            // Ship morale is stored as a fraction of maximum morale.
            let factor = self
                .country_factor(
                    &self.fleets()[&id].country,
                    crate::ModifierKey::NavalMoraleModifier,
                )
                .max(1) as u64;
            let morale = (u64::from(morale) * 1000).div_ceil(factor).min(1000) as u32;
            let fleet = self.naval.fleets.get_mut(&id).unwrap();
            let health = fleet.condition.entry(ship).or_default();
            health.hull = health.hull.saturating_sub(hull);
            health.morale = health.morale.saturating_sub(morale);
            if health.hull == 0 {
                fleet.condition.remove(&ship);
                let flagship = fleet.flagships.remove(&ship);
                let model = fleet.ships.remove(&ship).unwrap();
                for &other in fleet.ships.keys() {
                    let condition = fleet.condition.entry(other).or_default();
                    condition.morale = condition.morale.saturating_sub(hit);
                }
                let kind = self.naval_rules.ships[&model].kind;
                let sea = fleet.province;
                self.change_log.country(
                    D::TREASURY | D::MILITARY | D::BLOCKADES | D::PROVINCE_ECO,
                    &fleet.country,
                );
                let country = fleet.country.clone();
                let enemies: BTreeSet<_> = attackers
                    .iter()
                    .map(|id| self.naval.fleets[id].country.clone())
                    .collect();
                let war = self
                    .wars_of(&country)
                    .find(|war| enemies.iter().any(|tag| war.binds(&country, tag)))
                    .unwrap()
                    .id();
                self.naval.pending_ship_losses.insert(
                    ship,
                    PendingShipLoss {
                        flagship,
                        model,
                        owner: country.clone(),
                        war,
                        sea,
                        attackers,
                    },
                );
                self.record_war_ship_loss(&country, enemies.iter().map(String::as_str), kind);
            }
        }
        for &id in opponents.keys() {
            self.settle_transport_losses(id);
            let fleet = self.naval.fleets.get_mut(&id).unwrap();
            if fleet.ships.is_empty() {
                self.change_log.country(D::TREASURY, &fleet.country);
                self.naval.fleets.remove(&id);
            } else if fleet
                .ships
                .keys()
                .all(|&ship| fleet.ship_condition(ship).morale == 0)
            {
                fleet.retreating = true;
            }
        }
        self.finish_naval_battle_records(&groups, &commanders, date, fleet_bonus);
        let ids: Vec<_> = self
            .fleets()
            .iter()
            .filter_map(|(&id, fleet)| {
                (fleet.retreating
                    || (!opponents.contains_key(&id)
                        && !fleet.condition.is_empty()
                        && (self.port_sea(fleet.province).is_some()
                            || fleet.condition.values().any(|ship| ship.morale < 1000))))
                .then_some(id)
            })
            .collect();
        for id in ids {
            self.recover_or_retreat_fleet(id, date);
        }
    }

    /// Existing hull recovery per combat tick, in thousandths of full strength.
    pub fn port_repair_points(&self, id: u32) -> u32 {
        self.province_modifier_breakdown(id, crate::ModifierKey::LocalShipRepair)
            .map_or(0, |m| {
                ((1000 + m.permille_total) * 30 / 1000).clamp(0, 1000) as u32
            })
    }

    fn recover_or_retreat_fleet(&mut self, id: u32, date: GameDate) {
        let fleet = &self.fleets()[&id];
        let port = self.controls_port(&fleet.country, fleet.province);
        if fleet.retreating {
            if fleet.movement.is_some() {
                return;
            }
            let threats = self.hostile_fleet_seas(&fleet.country);
            if !port && threats.contains(&fleet.province) {
                let safe_path = self
                    .naval_rules
                    .ports
                    .iter()
                    .filter_map(|(&port, &sea)| {
                        if sea == fleet.province && self.controls_port(&fleet.country, port) {
                            Some(vec![port])
                        } else {
                            self.naval_path_avoiding(&fleet.country, fleet.province, port, &threats)
                                .ok()
                        }
                    })
                    .min_by_key(|path| (path.len(), *path.last().unwrap()))
                    .or_else(|| {
                        self.naval_rules.sea_edges[&fleet.province]
                            .keys()
                            .find(|sea| !threats.contains(sea))
                            .map(|&sea| vec![sea])
                    });
                if let Some(path) = safe_path
                    && let Ok(leg) = self.naval_leg(fleet, path[0], date)
                {
                    self.start_voyage(id, Voyage { path, leg });
                }
                return;
            }
        }
        let recovery = (self.country_factor(
            &self.fleets()[&id].country,
            crate::ModifierKey::RecoverNavyMoraleSpeed,
        ) * if port { 80 } else { 20 }
            / 1000)
            .min(1000) as u32;
        let repair = if port && !fleet.condition.is_empty() {
            self.port_repair_points(fleet.province)
        } else {
            0
        };
        let fleet = self.naval.fleets.get_mut(&id).unwrap();
        fleet.retreating = false;
        for condition in fleet.condition.values_mut() {
            condition.morale = (condition.morale + recovery).min(1000);
            if port {
                condition.hull = (condition.hull + repair).min(1000);
            }
        }
        fleet
            .condition
            .retain(|_, condition| *condition != ShipCondition::default());
        self.change_log
            .country(D::MILITARY | D::BLOCKADES, &fleet.country);
    }
}
