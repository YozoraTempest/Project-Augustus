// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::collections::{BTreeMap, BTreeSet};

use pathfinding::prelude::{dijkstra, dijkstra_all};

use crate::{
    Army, ArmyMovement, GameDate, LandConnection, MilitaryRules, Money, MovementError, MovementLeg,
    ProvinceKind,
};

use crate::EventSink;

use super::World;

/// 行军报价沿用的已走路段，以及是否按流放返回计算可通行省份。
/// `blocked` 中的省不能进入。集结在到齐前用它避开已经有敌军的省。
pub(crate) struct RouteRequest<'a> {
    pub kept: Option<&'a ArmyMovement>,
    pub exiled: bool,
    pub blocked: &'a BTreeSet<u32>,
}

#[derive(Clone, Copy)]
enum Transit {
    Diplomatic,
    DomesticOnly,
    Exiled,
}

impl World {
    pub fn land_neighbors(&self, province: u32) -> Option<&BTreeMap<u32, u32>> {
        self.land_routes.get(&province)
    }

    pub fn land_connections(&self) -> impl Iterator<Item = LandConnection> + '_ {
        self.land_routes.iter().flat_map(|(&from, neighbors)| {
            neighbors
                .iter()
                .filter(move |&(&to, _)| from < to)
                .map(move |(&to, &distance)| LandConnection { from, to, distance })
        })
    }

    pub fn quote_movement(
        &self,
        country: &str,
        id: u32,
        destination: u32,
        date: GameDate,
    ) -> Result<ArmyMovement, MovementError> {
        self.quote_movement_avoiding(country, id, destination, date, &BTreeSet::new())
    }

    pub(crate) fn quote_movement_avoiding(
        &self,
        country: &str,
        id: u32,
        destination: u32,
        date: GameDate,
        blocked: &BTreeSet<u32>,
    ) -> Result<ArmyMovement, MovementError> {
        let army = self.commanded_army(country, id)?;
        if army.battle_id().is_some() {
            return Err(MovementError::InBattle);
        }
        if army.is_retreating() {
            return Err(MovementError::Retreating);
        }
        if army.movement.is_none() && army.province == destination {
            return Err(MovementError::SameProvince);
        }
        // 改道从当前路段的终点开始，原路段的出发与抵达日期保持不变。
        let (from, started_on) = army
            .movement
            .as_ref()
            .map_or((army.province, date), |movement| {
                let current = movement.current_leg();
                (current.to, current.arrives_on)
            });
        // 先计算完整报价，失败时不改变已经下达的命令。
        // 整支军队使用当前最慢兵种的速度；途中不会更换兵种。
        let speed = army.march_speed(&self.military_rules);
        self.land_route(
            country,
            from,
            destination,
            speed,
            started_on,
            RouteRequest {
                kept: army.movement.as_ref(),
                exiled: army.exiled,
                blocked,
            },
        )
    }

    /// 计算可进入陆地上的路线。不检查交战或撤退，撤退命令由此绕过玩家指令限制。
    /// 流放军队可以经过任何有主或无主的有效陆地，但目的地必须是本国拥有的省份。
    pub(crate) fn land_route(
        &self,
        country: &str,
        from: u32,
        destination: u32,
        speed: Money,
        mut started_on: GameDate,
        request: RouteRequest<'_>,
    ) -> Result<ArmyMovement, MovementError> {
        if !self.is_active_land(destination) {
            return Err(MovementError::InvalidDestination);
        }
        let transit = self.land_transit(country, request.exiled);
        if request.exiled {
            if self
                .province(destination)
                .and_then(|province| province.owner.as_deref())
                != Some(country)
            {
                return Err(MovementError::ExileDestination);
            }
        } else if !self.may_transit(country, destination, transit) {
            return Err(MovementError::NoAccess);
        }
        let (path, _) = dijkstra(
            &from,
            |id| {
                self.land_neighbors(*id)
                    .into_iter()
                    .flatten()
                    .filter(|(next, _)| {
                        !request.blocked.contains(*next)
                            && self.may_transit(country, **next, transit)
                    })
                    .map(|(&next, &distance)| {
                        (next, u64::from(MilitaryRules::travel_days(distance, speed)))
                    })
            },
            |&id| id == destination,
        )
        .ok_or(MovementError::NoRoute)?;
        let mut legs = request.kept.map_or_else(Vec::new, |movement| {
            movement.legs[..=movement.leg_index].to_vec()
        });
        let leg_index = request.kept.map_or(0, ArmyMovement::leg_index);
        legs.reserve(path.len() - 1);
        for pair in path.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let arrives_on = started_on
                .checked_add_days(MilitaryRules::travel_days(
                    self.land_routes[&from][&to],
                    speed,
                ))
                .ok_or(MovementError::DateOutOfRange)?;
            legs.push(MovementLeg {
                from,
                to,
                started_on,
                arrives_on,
            });
            started_on = arrives_on;
        }
        Ok(ArmyMovement { legs, leg_index })
    }

    pub fn move_army(
        &mut self,
        country: &str,
        id: u32,
        destination: u32,
        date: GameDate,
    ) -> Result<(), MovementError> {
        self.move_army_avoiding(country, id, destination, date, &BTreeSet::new())
    }

    /// 与 `move_army` 相同，但路线不进入 `blocked`。目的地本身若在其中，则没有路。
    pub(crate) fn move_army_avoiding(
        &mut self,
        country: &str,
        id: u32,
        destination: u32,
        date: GameDate,
        blocked: &BTreeSet<u32>,
    ) -> Result<(), MovementError> {
        let movement = self.quote_movement_avoiding(country, id, destination, date, blocked)?;
        self.military
            .armies
            .get_mut(&id)
            .expect("core_text")
            .movement = Some(movement);
        Ok(())
    }

    /// 取消后续路段；军队继续完成当前路段，抵达后按正常流程驻扎。
    pub fn stop_army(&mut self, country: &str, id: u32) -> Result<(), MovementError> {
        let army = self.commanded_army(country, id)?;
        if army.battle_id().is_some() {
            return Err(MovementError::InBattle);
        }
        if army.is_retreating() {
            return Err(MovementError::Retreating);
        }
        if army.exiled {
            return Err(MovementError::Exiled);
        }
        let movement = self
            .military
            .armies
            .get_mut(&id)
            .expect("core_text")
            .movement
            .as_mut()
            .ok_or(MovementError::NotMoving)?;
        movement.legs.truncate(movement.leg_index + 1);
        Ok(())
    }

    /// 按军队编号逐支走完今天到期的路段，抵达后立刻接战。
    /// 先到的一方会锁住同省敌军，使它本次移动停止。撤退军队不接战。
    pub(crate) fn complete_movements(&mut self, date: GameDate, mut sink: Option<&mut EventSink>) {
        let ids: Vec<u32> = self.military.armies.keys().copied().collect();
        for id in ids {
            while self.step_army(id, date, sink.as_deref_mut()) {}
        }
    }

    fn step_army(&mut self, id: u32, date: GameDate, sink: Option<&mut EventSink>) -> bool {
        let Some(army) = self.military.armies.get(&id) else {
            return false;
        };
        if army.battle_id().is_some() {
            return false;
        }
        if !army.exiled && !self.has_territorial_passage(&army.country, army.province) {
            self.send_army_home(id, date);
            return false;
        }
        let Some(movement) = army.movement.as_ref() else {
            return false;
        };
        if movement.current_leg().arrives_on > date {
            return false;
        }
        let to = movement.current_leg().to;
        let finished = movement.leg_index + 1 == movement.legs.len();
        let country = army.country.clone();
        let province = army.province;
        let retreating = army.retreating;
        let exiled = army.exiled;
        self.change_log.army(D::MILITARY, id, &country);
        let arrives_home = exiled
            && self
                .province(to)
                .and_then(|province| province.owner.as_deref())
                == Some(country.as_str());
        // 流放返回可以穿过停战后不能进入的土地，抵达本国省份后清除流放。
        if exiled {
            if !self.is_active_land(to) {
                self.clear_movement(id, false);
                return true;
            }
        } else if !self.can_enter(&country, to)
            || (!retreating && self.hostile_present(&country, province))
        {
            self.clear_movement(id, retreating);
            if !retreating {
                self.engage_province(province, date, Some(id), sink);
            }
            return true;
        }
        {
            let army = self.military.armies.get_mut(&id).expect("core_text");
            army.province = to;
            if finished {
                army.movement = None;
                if retreating {
                    army.retreating = false;
                    army.retreat_shattered = Some(false);
                }
                if arrives_home {
                    army.exiled = false;
                }
            } else {
                army.movement.as_mut().expect("core_text").leg_index += 1;
            }
        }
        // 已经走进当前省，后面还有路，但下一段不能进入：先按当前省恢复一次，再清旗。
        if retreating && !finished {
            let next = self.military.armies[&id]
                .movement
                .as_ref()
                .expect("core_text")
                .current_leg()
                .to;
            if !self.can_enter(&country, next) && self.military.armies[&id].is_shattered() {
                self.recover_army_now(id);
                self.clear_movement(id, true);
                return true;
            }
        }
        if exiled {
            return true;
        }
        if self.military.armies[&id].retreating {
            self.maybe_clear_shattered(id);
        }
        if !self.military.armies[&id].retreating {
            if self.hostile_present(&country, to) {
                self.clear_movement(id, false);
            }
            self.engage_province(to, date, Some(id), sink);
        }
        true
    }

    fn clear_movement(&mut self, id: u32, clear_retreat: bool) {
        let Some(army) = self.military.armies.get_mut(&id) else {
            return;
        };
        army.movement = None;
        if clear_retreat {
            army.retreating = false;
            army.retreat_shattered = Some(false);
        }
    }

    /// 该省是否有尚未撤退、且与该国交战的军队。行军中的敌军也算在当前省份。
    pub(crate) fn hostile_present(&self, country: &str, province: u32) -> bool {
        self.military.armies.values().any(|other| {
            other.province == province && !other.retreating && self.at_war(country, &other.country)
        })
    }

    /// Foreign territory requires war, an alliance, a subject tie or explicit access.
    pub fn can_enter(&self, country: &str, province: u32) -> bool {
        self.has_territorial_passage(country, province)
            && (self.provinces[&province].owner.as_deref() == Some(country)
                || self.can_leave_home(country))
    }

    fn can_leave_home(&self, country: &str) -> bool {
        self.liberty_desire(country)
            .is_none_or(|desire| desire < 50)
    }

    fn has_territorial_passage(&self, country: &str, province: u32) -> bool {
        if !self.is_active_land(province) {
            return false;
        }
        let Some(owner) = self.provinces[&province].owner.as_deref() else {
            return false;
        };
        owner == country
            || self.at_war(country, owner)
            || self.war_allies(country, owner)
            || self.provinces[&province]
                .controller
                .as_deref()
                .is_some_and(|controller| self.same_war_side(country, controller))
            || self.diplomacy.allied(country, owner)
            || self.diplomacy.subject_pair(country, owner)
            || self.diplomacy.has_military_access(country, owner)
    }

    pub(super) fn settle_armies_after_passage_loss(
        &mut self,
        countries: [&str; 2],
        date: GameDate,
    ) {
        let affected_armies: Vec<_> = self
            .armies()
            .values()
            .filter(|army| !army.exiled && countries.contains(&army.country.as_str()))
            .map(Army::id)
            .collect();
        for id in affected_armies {
            let army = &self.armies()[&id];
            let country = &army.country;
            if !self.has_territorial_passage(country, army.province) {
                self.send_army_home(id, date);
            } else if army.movement.as_ref().is_some_and(|movement| {
                movement.legs[movement.leg_index..]
                    .iter()
                    .any(|leg| !self.has_territorial_passage(country, leg.to))
            }) {
                let country = country.clone();
                self.clear_movement(id, army.retreating);
                self.change_log.army(D::MILITARY, id, &country);
            }
        }
    }

    /// 无法进入当前土地时返回最近的本国省份。没有陆地或没有陆路时移除军队，避免永远停在境外。
    pub(super) fn send_army_home(&mut self, id: u32, date: GameDate) {
        let Some(army) = self.military.armies.get(&id) else {
            return;
        };
        // A separate war may still have this army in combat. The movement tick
        // can send it home once the battle ends if passage is still closed.
        if army.battle_id().is_some() {
            return;
        }
        let country = army.country.clone();
        let from = army.province;
        let speed = army.march_speed(&self.military_rules);
        self.change_log.army(D::MILITARY, id, &country);
        let Some(home) = self.nearest_owned_land(&country, from) else {
            self.change_log.country(D::TREASURY, &country);
            self.military.armies.remove(&id);
            return;
        };
        match self.land_route(
            &country,
            from,
            home,
            speed,
            date,
            RouteRequest {
                kept: None,
                exiled: true,
                blocked: &BTreeSet::new(),
            },
        ) {
            Ok(movement) => {
                let army = self.military.armies.get_mut(&id).expect("core_text");
                army.movement = Some(movement);
                army.exiled = true;
                army.retreating = false;
                army.retreat_shattered = Some(false);
            }
            Err(_) => {
                self.change_log.country(D::TREASURY, &country);
                self.military.armies.remove(&id);
            }
        }
    }

    pub fn is_active_land(&self, province: u32) -> bool {
        self.province(province).is_some_and(|province_state| {
            self.active_provinces.contains(&province) && province_state.kind == ProvinceKind::Land
        })
    }

    fn land_transit(&self, country: &str, exiled: bool) -> Transit {
        if exiled {
            Transit::Exiled
        } else if self.can_leave_home(country) {
            Transit::Diplomatic
        } else {
            Transit::DomesticOnly
        }
    }

    fn may_transit(&self, country: &str, province: u32, transit: Transit) -> bool {
        match transit {
            Transit::Diplomatic => self.has_territorial_passage(country, province),
            Transit::DomesticOnly => {
                self.is_active_land(province)
                    && self.provinces[&province].owner.as_deref() == Some(country)
            }
            Transit::Exiled => self.is_active_land(province),
        }
    }

    /// 沿当前军队速度可进入的陆地，给出每个省份的最短行军天数。起点为 0。
    /// 不能进入的中立国和无主土地不会出现，调用方因此也不会把它们选成目的地。
    pub(crate) fn land_travel_days(
        &self,
        country: &str,
        from: u32,
        speed: Money,
        exiled: bool,
        blocked: &BTreeSet<u32>,
    ) -> BTreeMap<u32, u32> {
        if !self.is_active_land(from) || speed <= Money::ZERO {
            return BTreeMap::new();
        }
        let transit = self.land_transit(country, exiled);
        let mut days = BTreeMap::from([(from, 0)]);
        for (province, (_, cost)) in dijkstra_all(&from, |id| {
            self.land_neighbors(*id)
                .into_iter()
                .flatten()
                .filter(|(next, _)| {
                    !blocked.contains(*next) && self.may_transit(country, **next, transit)
                })
                .map(|(&next, &distance)| (next, MilitaryRules::travel_days(distance, speed)))
        }) {
            days.insert(province, cost);
        }
        days
    }

    /// 从当前位置沿任意有效陆地走到最近的本国省份。已经站在本国时返回该省。
    pub(crate) fn nearest_owned_land(&self, country: &str, from: u32) -> Option<u32> {
        if !self.is_active_land(from) {
            return None;
        }
        let (path, _) = dijkstra(
            &from,
            |id| {
                self.land_neighbors(*id)
                    .into_iter()
                    .flatten()
                    .filter(|(next, _)| self.is_active_land(**next))
                    .map(|(&next, &distance)| (next, u64::from(distance)))
            },
            |id| {
                self.province(*id)
                    .and_then(|province| province.owner.as_deref())
                    == Some(country)
            },
        )?;
        path.last().copied()
    }

    fn commanded_army(&self, country: &str, id: u32) -> Result<&Army, MovementError> {
        self.country(country).ok_or(MovementError::UnknownCountry)?;
        let army = self.armies().get(&id).ok_or(MovementError::UnknownArmy)?;
        if army.country != country {
            return Err(MovementError::NotPlayerArmy);
        }
        Ok(army)
    }

    pub(super) fn valid_movement(
        &self,
        movement: &ArmyMovement,
        province: u32,
        country: &str,
        date: GameDate,
        exiled: bool,
    ) -> bool {
        // Verify that the saved route has a valid cursor, geometry and ongoing passage.
        // Liberty desire depends on army strength, which is evaluated again on arrival.
        let Some(current) = movement.legs.get(movement.leg_index) else {
            return false;
        };
        current.from == province
            && current.started_on <= date
            && date < current.arrives_on
            && movement.legs.iter().all(|leg| {
                leg.started_on < leg.arrives_on
                    && self
                        .land_neighbors(leg.from)
                        .is_some_and(|neighbors| neighbors.contains_key(&leg.to))
            })
            && (exiled
                || movement.legs[movement.leg_index..]
                    .iter()
                    .all(|leg| self.has_territorial_passage(country, leg.to)))
            && (!exiled
                || movement.legs.last().is_some_and(|leg| {
                    self.province(leg.to)
                        .and_then(|province| province.owner.as_deref())
                        == Some(country)
                }))
            && movement
                .legs
                .windows(2)
                .all(|pair| pair[0].to == pair[1].from && pair[0].arrives_on == pair[1].started_on)
    }
}
