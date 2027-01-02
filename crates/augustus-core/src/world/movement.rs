// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::{
    cell::RefCell,
    cmp::{Ordering, Reverse},
    collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, hash_map::Entry},
};

use crate::{
    Army, ArmyMovement, GameDate, LandConnection, MilitaryRules, Money, MovementError, MovementLeg,
    Province, ProvinceKind,
    compute::{
        BatchSize,
        adaptive::{Calibration, calibrated_per_owner},
        per_owner,
    },
};

use crate::EventSink;

use super::World;

thread_local! {
    static ROUTE_CALIBRATION: RefCell<Calibration> = RefCell::new(Calibration::default());
}

/// 行军报价沿用的已走路段，以及是否按流放返回计算可通行省份。
/// `blocked` 中的省不能进入。集结在到齐前用它避开已经有敌军的省。
pub(crate) struct RouteRequest<'a> {
    pub kept: Option<&'a ArmyMovement>,
    pub exiled: bool,
    pub retreating: bool,
    pub position: LandPosition,
    pub blocked: &'a BTreeSet<u32>,
}

/// Army position plus the approach and return point of the current fort incursion.
#[derive(Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct LandPosition {
    pub province: u32,
    previous: Option<u32>,
    return_to: Option<u32>,
}

impl From<u32> for LandPosition {
    fn from(province: u32) -> Self {
        Self {
            province,
            previous: None,
            return_to: None,
        }
    }
}

impl From<&Army> for LandPosition {
    fn from(army: &Army) -> Self {
        Self {
            province: army.province,
            previous: army.retreat_previous.or_else(|| {
                let route = army.movement.as_ref()?;
                let previous_leg = route.leg_index().checked_sub(1)?;
                Some(route.legs()[previous_leg].from)
            }),
            return_to: army.retreat_return,
        }
    }
}

/// 一批同国陆路查询共用的通行方式。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Transit {
    Diplomatic,
    DomesticOnly,
    Exiled,
}

impl Transit {
    /// 将非流放军队所属国的自由渴望（0–100，无属国关系时为空）换算成通行方式。
    pub(super) fn from_liberty_desire(desire: Option<u8>) -> Self {
        if desire.is_none_or(|desire| desire < 50) {
            Self::Diplomatic
        } else {
            Self::DomesticOnly
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FortZone {
    Free,
    Fort,
    InZone,
}

/// 控制者决定是否受要塞约束和采用哪类速度修正，修正值仍按目的省读取。
#[derive(Clone, Copy)]
struct TravelControl {
    hostile: bool,
    speed_key: Option<crate::ModifierKey>,
}

struct TravelCandidate {
    days: u32,
    position: LandPosition,
    zone: FortZone,
}

/// 一省的进入规则与当前最短天数。进入无控制区省份后，各来路合为同一状态。
#[derive(Clone, Copy)]
struct TravelEntry {
    zone: FortZone,
    best_days: Option<u32>,
    movement_rate: i64,
}

type TravelEntries = HashMap<u32, Option<TravelEntry>>;
const PARALLEL_AT: usize = 4;

/// 求路结束后只点查或按省号遍历。每个可达省只保留最短天数。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct TravelDays(Vec<(u32, u32)>);

impl TravelDays {
    pub(super) fn get(&self, province: &u32) -> Option<&u32> {
        let i = self.0.binary_search_by_key(province, |&(id, _)| id).ok()?;
        Some(&self.0[i].1)
    }

    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.0.iter().copied()
    }
}

impl PartialEq for TravelCandidate {
    fn eq(&self, other: &Self) -> bool {
        self.days == other.days
    }
}

impl Eq for TravelCandidate {}

impl PartialOrd for TravelCandidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for TravelCandidate {
    fn cmp(&self, other: &Self) -> Ordering {
        // 与原 dijkstra_all 一样只按累计天数出队，同价不额外排序。
        other.days.cmp(&self.days)
    }
}

type LandPredecessors<S> = HashMap<S, (u64, S)>;

/// 在正边价图中查找最近的目标；同总价按省份编号出队，同价路径保留编号较小的前驱。
/// 返回目标及起点到目标所需的前驱表；找不到目标时返回 `None`。
fn find_land_goal<S: Copy + Ord + std::hash::Hash, I: IntoIterator<Item = (S, u64)>>(
    from: S,
    edges: impl Fn(S) -> I,
    goal: impl Fn(S) -> bool,
) -> Option<(S, LandPredecessors<S>)> {
    let mut best = HashMap::from([(from, (0, from))]);
    let mut queue = BinaryHeap::from([Reverse((0, from))]);
    while let Some(Reverse((cost, id))) = queue.pop() {
        if best[&id].0 != cost {
            continue;
        }
        if goal(id) {
            return Some((id, best));
        }
        for (next, distance) in edges(id) {
            let candidate = (cost + distance, id);
            let current = best.entry(next).or_insert((u64::MAX, id));
            if candidate < *current {
                if candidate.0 < current.0 {
                    queue.push(Reverse((candidate.0, next)));
                }
                *current = candidate;
            }
        }
    }
    None
}

fn leg_days(distance: u32, speed: Money, rate: i64) -> u32 {
    let adjusted = if rate == 0 {
        speed
    } else {
        speed * Money::new(rate.saturating_add(1000).max(1), 3)
    };
    MilitaryRules::travel_days(distance, adjusted)
}

impl World {
    fn hostile_control(&self, country: &str, controller: &str) -> bool {
        if country == crate::REBEL_TAG || controller == crate::REBEL_TAG {
            country != controller
        } else {
            self.at_war(country, controller)
        }
    }
    // 通行资格由调用方判断。中立借道不构成同盟，占领后以目的省控制方为准。
    fn travel_control(
        &self,
        country: &str,
        controller: Option<&str>,
        local_speed: bool,
    ) -> TravelControl {
        use crate::ModifierKey::{LocalFriendlyMovementSpeed, LocalHostileMovementSpeed};
        let hostile = controller.is_some_and(|tag| self.hostile_control(country, tag));
        let speed_key = if !local_speed {
            None
        } else if hostile {
            Some(LocalHostileMovementSpeed)
        } else if controller.is_some_and(|tag| {
            self.same_war_side(country, tag)
                || self.diplomacy.allied(country, tag)
                || self.diplomacy.subject_pair(country, tag)
        }) {
            Some(LocalFriendlyMovementSpeed)
        } else {
            None
        };
        TravelControl { hostile, speed_key }
    }

    fn local_movement_rate(&self, to: u32, key: crate::ModifierKey) -> i64 {
        let damage = self
            .scaled_devastation_by(to, None, || {
                self.economy_rules.devastation_permille.get(&key).copied()
            })
            .unwrap_or_default();
        let damage = if key == crate::ModifierKey::LocalHostileMovementSpeed && self.scorched(to) {
            damage.saturating_add(self.land_supply_rules.scorch_speed.unwrap_or_default())
        } else {
            damage
        };
        self.economy_rules
            .weather
            .values(to, key, self.modifier_date)
            .fold(damage, |total, (_, value)| match value {
                crate::ModifierValue::Permille(rate) => total.saturating_add(rate),
                _ => total,
            })
    }

    /// 已知相邻距离及部队速度时的单段天数。完整路线、通行与改道使用 quote_movement。
    pub fn land_leg_days(&self, country: &str, to: u32, distance: u32, speed: Money) -> u32 {
        let control = self.travel_control(country, self.provinces[&to].controller.as_deref(), true);
        let rate = control
            .speed_key
            .map_or(0, |key| self.local_movement_rate(to, key));
        leg_days(distance, speed, rate)
    }

    fn forts_of_hostile_controller<'a>(
        &'a self,
        province: u32,
        controller: Option<&'a str>,
    ) -> impl Iterator<Item = u32> + 'a {
        let straits = controller.and_then(|_| self.naval_rules.straits.get(&province));
        controller
            .and_then(|_| self.land_neighbors(province))
            .into_iter()
            .flat_map(BTreeMap::keys)
            .copied()
            .filter(move |&id| {
                if straits.is_some_and(|ends| ends.contains_key(&id)) {
                    return false;
                }
                let neighbor = &self.provinces[&id];
                neighbor.controller.as_deref() == controller
                    && !neighbor.fort_mothballed
                    && !neighbor.buildings.is_empty()
                    && self.building_fort_levels(id) > 0
            })
    }

    fn fort_zone(&self, country: &str, province: u32) -> FortZone {
        let data = &self.provinces[&province];
        if data
            .controller
            .as_deref()
            .is_some_and(|tag| self.hostile_control(country, tag))
        {
            self.hostile_fort_zone(province, data)
        } else {
            FortZone::Free
        }
    }

    fn hostile_fort_zone(&self, province: u32, data: &Province) -> FortZone {
        // 首都固有的围城等级不等于堡垒建筑，不投射控制区。
        if !data.fort_mothballed
            && !data.buildings.is_empty()
            && self.building_fort_levels(province) > 0
        {
            FortZone::Fort
        } else if self
            .forts_of_hostile_controller(province, data.controller.as_deref())
            .next()
            .is_some()
        {
            FortZone::InZone
        } else {
            FortZone::Free
        }
    }

    /// The same edge rule is used for a planned path and for a crossing on arrival day.
    fn fort_step(
        &self,
        country: &str,
        at: LandPosition,
        to: u32,
        bypass: bool,
        route: bool,
        zone_at: impl Fn(u32) -> FortZone,
    ) -> Option<LandPosition> {
        let from = at.province;
        if bypass {
            return Some(to.into());
        }
        let source = zone_at(from);
        let destination = zone_at(to);
        let in_zone = source != FortZone::Free;
        let back = at.return_to.or(at.previous);
        // Older v4 saves can have an army inside a zone but no entry history.
        // Permit adjacent friendly-controlled ground, not an invented hostile return point.
        let safe_legacy_exit = in_zone
            && back.is_none()
            && self.provinces[&to]
                .controller
                .as_deref()
                .is_some_and(|controller| {
                    !self.hostile_control(country, controller)
                        && self.same_war_side(country, controller)
                });
        if in_zone
            && !safe_legacy_exit
            && !(if source == FortZone::Fort {
                at.previous == Some(to)
            } else {
                // 两端来自同一条陆路边。控制区内只能退回，或进入同一控制者、不隔海峡的相邻堡垒。
                back == Some(to)
                    || (destination == FortZone::Fort
                        && self.strait_sea(from, to).is_none()
                        && self.provinces[&from].controller == self.provinces[&to].controller)
            })
        {
            return None;
        }
        let in_dest_zone = destination != FortZone::Free;
        // 搜索时合并没有进攻方向约束的状态，实际过边时仍记录来路。
        if route && !in_dest_zone {
            Some(to.into())
        } else {
            Some(LandPosition {
                province: to,
                previous: Some(from),
                return_to: in_dest_zone
                    .then_some(if in_zone { back } else { Some(from) })
                    .flatten(),
            })
        }
    }

    fn land_step(
        &self,
        country: &str,
        at: LandPosition,
        to: u32,
        bypass_fort: bool,
    ) -> Result<LandPosition, MovementError> {
        if self.strait_blockaded(country, at.province, to) {
            return Err(MovementError::StraitBlockade);
        }
        self.fort_step(country, at, to, bypass_fort, false, |id| {
            self.fort_zone(country, id)
        })
        .ok_or(MovementError::FortZone)
    }

    fn route_step(
        &self,
        country: &str,
        at: LandPosition,
        to: u32,
        bypass: bool,
        check_blockade: bool,
        zone_at: impl Fn(u32) -> FortZone,
    ) -> Option<LandPosition> {
        if check_blockade && self.strait_blockaded(country, at.province, to) {
            return None;
        }
        self.fort_step(country, at, to, bypass, true, zone_at)
    }
    pub fn with_river_edges(mut self, edges: BTreeSet<(u32, u32)>) -> Self {
        self.river_edges = edges.into();
        self
    }

    pub fn crosses_river(&self, from: u32, to: u32) -> bool {
        self.river_edges.contains(&(from.min(to), from.max(to)))
    }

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
        let army = self.march_commanded_army(country, id)?;
        if army.movement.is_none() && army.province == destination {
            return Err(MovementError::SameProvince);
        }
        // 改道从当前路段的终点开始，原路段的出发与抵达日期保持不变。
        let mut cached_transit = None;
        let mut transit =
            || *cached_transit.get_or_insert_with(|| self.land_transit(country, army.exiled));
        let position = self.command_route_start(army, &mut transit)?;
        let started_on = army
            .movement
            .as_ref()
            .map_or(date, |movement| movement.current_leg().arrives_on);
        // 先计算完整报价，失败时不改变已经下达的命令。
        // 整支军队使用当前最慢兵种的速度；途中不会更换兵种。
        let speed = self.army_march_speed(army);
        self.land_route_with_transit(
            country,
            destination,
            speed,
            started_on,
            RouteRequest {
                kept: army.movement.as_ref(),
                exiled: army.exiled,
                retreating: false,
                position,
                blocked,
            },
            transit,
        )
    }

    /// 返回新命令的起点；已在行军时用 `transit` 验证当前路段的终点并保留来路。
    pub(super) fn command_route_start(
        &self,
        army: &Army,
        transit: impl FnOnce() -> Transit,
    ) -> Result<LandPosition, MovementError> {
        let at = LandPosition::from(army);
        if let Some(movement) = &army.movement {
            let to = movement.current_leg().to;
            if !self.may_transit(&army.country, to, transit()) {
                return Err(MovementError::NoAccess);
            }
            self.land_step(&army.country, at, to, army.exiled || army.retreating)
        } else {
            Ok(at)
        }
    }

    /// 计算可进入陆地上的路线。不检查交战或撤退，撤退命令由此绕过玩家指令限制。
    /// 流放军队可以经过任何有主或无主的有效陆地，但目的地必须是本国拥有的省份。
    pub(crate) fn land_route(
        &self,
        country: &str,
        destination: u32,
        speed: Money,
        started_on: GameDate,
        request: RouteRequest<'_>,
    ) -> Result<ArmyMovement, MovementError> {
        let exiled = request.exiled;
        self.land_route_with_transit(country, destination, speed, started_on, request, || {
            self.land_transit(country, exiled)
        })
    }

    /// 计算完整行军报价；同一报价的各路段共用 `transit` 返回的通行方式。
    fn land_route_with_transit(
        &self,
        country: &str,
        destination: u32,
        speed: Money,
        mut started_on: GameDate,
        request: RouteRequest<'_>,
        transit: impl FnOnce() -> Transit,
    ) -> Result<ArmyMovement, MovementError> {
        if !self.is_active_land(destination) {
            return Err(MovementError::InvalidDestination);
        }
        let transit = transit();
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
        let passable = RefCell::new(HashMap::new());
        let zones = RefCell::new(HashMap::new());
        let zone_at = |id| {
            *zones
                .borrow_mut()
                .entry(id)
                .or_insert_with(|| self.fort_zone(country, id))
        };
        let search = |bypass, ignore_blockade| {
            find_land_goal(
                request.position,
                |at| {
                    let straits = if ignore_blockade {
                        None
                    } else {
                        self.naval_rules.straits.get(&at.province)
                    };
                    self.land_neighbors(at.province)
                        .into_iter()
                        .flatten()
                        .filter(|(next, _)| {
                            *passable.borrow_mut().entry(**next).or_insert_with(|| {
                                !request.blocked.contains(*next)
                                    && self.may_transit_on_land(country, **next, transit)
                            })
                        })
                        .filter_map(move |(&next, &distance)| {
                            let check_blockade =
                                straits.is_some_and(|ends| ends.contains_key(&next));
                            self.route_step(country, at, next, bypass, check_blockade, zone_at)
                                .map(|next| {
                                    (
                                        next,
                                        u64::from(self.land_leg_days(
                                            country,
                                            next.province,
                                            distance,
                                            speed,
                                        )),
                                    )
                                })
                        })
                },
                |at| at.province == destination,
            )
        };
        let bypass = request.exiled || request.retreating;
        let Some((mut target, predecessors)) = search(bypass, false) else {
            return Err(if search(bypass, true).is_some() {
                MovementError::StraitBlockade
            } else if !bypass && search(true, false).is_some() {
                MovementError::FortZone
            } else {
                MovementError::NoRoute
            });
        };
        let mut path = vec![target];
        while target != request.position {
            target = predecessors[&target].1;
            path.push(target);
        }
        path.reverse();
        let mut legs = request.kept.map_or_else(Vec::new, |movement| {
            movement.legs[..=movement.leg_index].to_vec()
        });
        let leg_index = request.kept.map_or(0, ArmyMovement::leg_index);
        legs.reserve(path.len() - 1);
        for pair in path.windows(2) {
            let (from, to) = (pair[0].province, pair[1].province);
            // 直接沿用寻路的逐段耗时，避免二次计价。
            let days = predecessors[&pair[1]].0 - predecessors[&pair[0]].0;
            let arrives_on = started_on
                .checked_add_days(days.try_into().map_err(|_| MovementError::DateOutOfRange)?)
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
        let army = self.march_commanded_army(country, id)?;
        if army.province == destination
            && army
                .movement
                .as_ref()
                .is_some_and(|movement| movement.current_leg().started_on == date)
        {
            if army.exiled {
                return Err(MovementError::Exiled);
            }
            self.military.armies.get_mut(&id).unwrap().movement = None;
            return Ok(());
        }
        self.move_army_avoiding(country, id, destination, date, &BTreeSet::new())
    }

    /// 追加到军队现有路线的终点，保留全部路段及其日期；驻军直接从当前省出发。
    pub(crate) fn append_army_waypoint(
        &mut self,
        country: &str,
        id: u32,
        destination: u32,
        date: GameDate,
    ) -> Result<(), MovementError> {
        let army = self.march_commanded_army(country, id)?;
        let Some(movement) = &army.movement else {
            return self.move_army(country, id, destination, date);
        };
        if movement.destination() == destination {
            return Ok(());
        }
        let mut position = LandPosition::from(army);
        let transit = self.land_transit(country, army.exiled);
        for leg in &movement.legs[movement.leg_index..] {
            if !self.may_transit(country, leg.to, transit) {
                return Err(MovementError::NoAccess);
            }
            position = self.land_step(country, position, leg.to, army.exiled)?;
        }
        let extension = self.land_route_with_transit(
            country,
            destination,
            self.army_march_speed(army),
            movement.arrives_on(),
            RouteRequest {
                kept: None,
                exiled: army.exiled,
                retreating: false,
                position,
                blocked: &BTreeSet::new(),
            },
            || transit,
        )?;
        self.military
            .armies
            .get_mut(&id)
            .unwrap()
            .movement
            .as_mut()
            .unwrap()
            .legs
            .extend(extension.legs);
        Ok(())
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
        self.stop_drilling(id);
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
        let next_position = self
            .land_step(&country, LandPosition::from(army), to, exiled || retreating)
            .ok();
        if exiled {
            if next_position.is_none() || !self.is_active_land(to) {
                self.clear_movement(id, false);
                return true;
            }
        } else if next_position.is_none()
            || !self.can_enter(&country, to)
            || (!retreating
                && self.army_rows().values().any(|other| {
                    other.province == province
                        && !other.is_retreating()
                        && self.armies_hostile(id, other.id())
                }))
        {
            self.clear_movement(id, retreating);
            if !retreating {
                self.engage_province(province, date, id, None, sink);
            }
            return true;
        }
        {
            let army = self.military.armies.get_mut(&id).expect("core_text");
            army.province = to;
            let next_position = next_position.unwrap();
            army.retreat_previous = next_position.previous;
            army.retreat_return = next_position.return_to;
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
        self.remember_player_arrival(&country, to);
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
            self.engage_province(to, date, id, Some(province), sink);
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
            other.province == province
                && !other.retreating
                && self.hostile_to_state(other.id(), country)
        })
    }

    /// Foreign territory requires war, an alliance, a subject tie or explicit access.
    pub fn can_enter(&self, country: &str, province: u32) -> bool {
        self.has_territorial_passage(country, province)
            && (self.provinces[&province].owner.as_deref() == Some(country)
                || self.can_leave_home(country))
    }

    fn can_leave_home(&self, country: &str) -> bool {
        matches!(
            Transit::from_liberty_desire(self.liberty_desire(country)),
            Transit::Diplomatic
        )
    }

    fn has_territorial_passage(&self, country: &str, province: u32) -> bool {
        self.is_active_land(province)
            && self.territorial_passage_on_land(country, &self.provinces[&province])
    }

    fn territorial_passage_on_land(&self, country: &str, province: &Province) -> bool {
        let Some(owner) = province.owner.as_deref() else {
            return false;
        };
        let controller = province.controller.as_deref();
        country == crate::REBEL_TAG
            || owner == country
            || self.at_war(country, owner)
            || self.war_allies(country, owner)
            || controller.is_some_and(|tag| self.same_war_side(country, tag))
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
            .army_rows()
            .values()
            .filter(|army| !army.exiled && countries.contains(&army.country.as_str()))
            .map(Army::id)
            .collect();
        for id in affected_armies {
            let army = &self.army_rows()[&id];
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
        self.stop_drilling(id);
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
        let speed = self.army_march_speed(army);
        self.change_log.army(D::MILITARY, id, &country);
        let Some(home) = self.nearest_owned_land(&country, from) else {
            self.change_log.country(D::TREASURY, &country);
            self.military.armies.remove(&id);
            self.end_mercenary(id);
            return;
        };
        match self.land_route(
            &country,
            home,
            speed,
            date,
            RouteRequest {
                kept: None,
                exiled: true,
                retreating: false,
                position: from.into(),
                blocked: &BTreeSet::new(),
            },
        ) {
            Ok(movement) => {
                let army = self.military.armies.get_mut(&id).expect("core_text");
                army.movement = Some(movement);
                army.exiled = true;
                army.retreating = false;
                army.retreat_shattered = Some(false);
                army.retreat_previous = None;
                army.retreat_return = None;
            }
            Err(_) => {
                self.change_log.country(D::TREASURY, &country);
                self.military.armies.remove(&id);
                self.end_mercenary(id);
            }
        }
    }

    pub fn is_active_land(&self, province: u32) -> bool {
        self.province(province).is_some_and(|province_state| {
            self.active_provinces.contains(&province) && province_state.kind == ProvinceKind::Land
        })
    }

    /// 按所属国和流放状态返回本次查询的陆路通行规则。
    pub(super) fn land_transit(&self, country: &str, exiled: bool) -> Transit {
        if exiled {
            Transit::Exiled
        } else {
            Transit::from_liberty_desire(self.liberty_desire(country))
        }
    }

    /// 判断省份是不是有效陆地，以及所属国能否按本次观察的通行方式进入。
    pub(super) fn may_transit(&self, country: &str, province: u32, transit: Transit) -> bool {
        self.is_active_land(province) && self.may_transit_on_land(country, province, transit)
    }

    /// 陆路图的端点在建图时已验证为有效陆地，寻路时只需判断通行规则。
    fn may_transit_on_land(&self, country: &str, province: u32, transit: Transit) -> bool {
        self.may_transit_province(country, &self.provinces[&province], transit)
    }

    fn may_transit_province(&self, country: &str, province: &Province, transit: Transit) -> bool {
        match transit {
            Transit::Diplomatic => self.territorial_passage_on_land(country, province),
            Transit::DomesticOnly => province.owner.as_deref() == Some(country),
            Transit::Exiled => true,
        }
    }

    /// 按 `(起点上下文, 速度)` 的输入顺序返回可通行省份的最短行军天数，起点为 0。
    /// 一批只使用同一国家当前的通行规则；`blocked` 中的省份不作为后续路段。
    pub(super) fn land_travel_batch(
        &self,
        country: &str,
        routes: &[(LandPosition, Money)],
        blocked: &BTreeSet<u32>,
        transit: Transit,
    ) -> Vec<TravelDays> {
        if routes.is_empty() {
            return Vec::new();
        }
        let local_speed = self.has_local_movement_rates();
        if routes.len() < PARALLEL_AT {
            let mut entries = TravelEntries::new();
            let mut entry_for = self.travel_entries(country, transit, blocked, local_speed);
            return routes
                .iter()
                .map(|&route| self.land_travel_days(country, route, &mut entries, &mut entry_for))
                .collect();
        }
        let heavy_batch = routes.len() >= 20;
        let reachable =
            |id| !blocked.contains(&id) && self.may_transit_on_land(country, id, transit);
        let mut components = HashMap::new();
        let mut regions = Vec::new();
        if heavy_batch {
            // 沿用分包估算的连通域遍历。只准备本批起点所在的区域，边界不可通行的省份也只判定一次。
            let mut entry_for = self.travel_entries(country, transit, blocked, local_speed);
            for &(position, speed) in routes {
                let from = position.province;
                if speed <= Money::ZERO
                    || components.contains_key(&from)
                    || !self.is_active_land(from)
                {
                    continue;
                }
                let Some(first) = entry_for(from) else {
                    continue;
                };
                let mut entries = TravelEntries::new();
                let mut pending = vec![from];
                entries.insert(from, Some(first));
                let mut cost = 0;
                while let Some(id) = pending.pop() {
                    components.insert(id, regions.len());
                    cost += 1;
                    if let Some(neighbors) = self.land_neighbors(id) {
                        cost += neighbors.len();
                        for &next in neighbors.keys() {
                            entries
                                .entry(next)
                                .or_insert_with(|| entry_for(next).inspect(|_| pending.push(next)));
                        }
                    }
                }
                regions.push((cost, entries));
            }
        }
        let estimate = |&(position, speed): &(LandPosition, Money)| {
            let from = position.province;
            if speed <= Money::ZERO || !self.is_active_land(from) {
                return 1;
            }
            if let Some(&index) = components.get(&from) {
                return regions[index].0;
            }
            self.land_neighbors(from)
                .filter(|neighbors| neighbors.keys().copied().any(reachable))
                .map_or(1, |_| 32)
        };
        let travel = |&(from, speed): &(LandPosition, Money)| {
            let prepared = components.get(&from.province).map(|&idx| &regions[idx].1);
            let mut entries = prepared.cloned().unwrap_or_default();
            let mut entry_for =
                self.travel_entries(country, transit, blocked, prepared.is_none() && local_speed);
            self.land_travel_days(country, (from, speed), &mut entries, &mut entry_for)
        };
        if heavy_batch {
            ROUTE_CALIBRATION.with_borrow_mut(|calibration| {
                calibrated_per_owner(
                    calibration,
                    routes,
                    PARALLEL_AT,
                    BatchSize::Heavy,
                    estimate,
                    travel,
                )
            })
        } else {
            per_owner(routes, PARALLEL_AT, BatchSize::Ordinary, estimate, travel)
        }
    }

    /// 合批查询多个国家的行军天数，每个起点仍按其所属国家的通行规则求解。
    pub(super) fn land_travel_by_country(
        &self,
        routes: &[(&str, LandPosition, Money, Transit)],
    ) -> Vec<TravelDays> {
        let blocked = BTreeSet::new();
        let Some(&(country, _, _, transit)) = routes.first() else {
            return Vec::new();
        };
        if let &[(_, from, speed, _)] = routes {
            return self.land_travel_batch(country, &[(from, speed)], &blocked, transit);
        }
        if routes
            .iter()
            .all(|&(tag, _, _, mode)| tag == country && mode == transit)
        {
            let routes: Vec<_> = routes
                .iter()
                .map(|&(_, from, speed, _)| (from, speed))
                .collect();
            return self.land_travel_batch(country, &routes, &blocked, transit);
        }
        let local_speed = self.has_local_movement_rates();
        per_owner(
            routes,
            PARALLEL_AT,
            BatchSize::Heavy,
            |&(tag, from, _, mode)| {
                self.land_neighbors(from.province)
                    .filter(|neighbors| {
                        neighbors
                            .keys()
                            .any(|&id| self.may_transit_on_land(tag, id, mode))
                    })
                    .map_or(1, |_| 32)
            },
            |&(tag, from, speed, mode)| {
                let mut entry_for = self.travel_entries(tag, mode, &blocked, local_speed);
                self.land_travel_days(
                    tag,
                    (from, speed),
                    &mut TravelEntries::new(),
                    &mut entry_for,
                )
            },
        )
    }

    fn has_local_movement_rates(&self) -> bool {
        use crate::ModifierKey::{LocalFriendlyMovementSpeed, LocalHostileMovementSpeed};
        let damaged = if self.shadow_target.is_some() {
            !self.shadow_forces.devastation_units.is_empty()
        } else {
            !self.land_conditions.devastation.is_empty()
        };
        !self.economy_rules.weather.monsoon.is_empty()
            || (self.land_supply_rules.scorch_speed.is_some()
                && self
                    .script_state
                    .province_modifiers
                    .values()
                    .flatten()
                    .any(Self::land_record))
            || damaged
                && [LocalFriendlyMovementSpeed, LocalHostileMovementSpeed]
                    .into_iter()
                    .any(|key| {
                        self.economy_rules
                            .devastation_permille
                            .get(&key)
                            .is_some_and(|&rate| rate != 0)
                    })
    }

    /// 只在本次同国、同通行方式的只读查询内复用外交判断。
    fn travel_entries<'a>(
        &'a self,
        country: &'a str,
        transit: Transit,
        blocked: &'a BTreeSet<u32>,
        local_speed: bool,
    ) -> impl FnMut(u32) -> Option<TravelEntry> + 'a {
        let mut passage = BTreeMap::new();
        move |id| {
            if blocked.contains(&id) {
                return None;
            }
            let province: &'a Province = &self.provinces[&id];
            let owner = province.owner.as_deref();
            let controller = province.controller.as_deref();
            let control = if owner == Some(country) && controller == owner {
                self.travel_control(country, controller, local_speed)
            } else {
                (*passage.entry((owner, controller)).or_insert_with(|| {
                    self.may_transit_province(country, province, transit)
                        .then(|| self.travel_control(country, controller, local_speed))
                }))?
            };
            Some(TravelEntry {
                zone: if control.hostile {
                    self.hostile_fort_zone(id, province)
                } else {
                    FortZone::Free
                },
                best_days: None,
                movement_rate: control
                    .speed_key
                    .map_or(0, |key| self.local_movement_rate(id, key)),
            })
        }
    }

    fn land_travel_days(
        &self,
        country: &str,
        (from, speed): (LandPosition, Money),
        entries: &mut TravelEntries,
        entry_for: &mut impl FnMut(u32) -> Option<TravelEntry>,
    ) -> TravelDays {
        if !self.is_active_land(from.province) || speed <= Money::ZERO {
            return TravelDays(Vec::new());
        }
        let Some(mut edges) = self.land_neighbors(from.province) else {
            return TravelDays(vec![(from.province, 0)]);
        };
        let mut reached = 1;
        // 每个省只算一次进入资格和堡垒状态；同一速度下，相同边长及目的省修正只换算一次天数。
        let mut edge_days = HashMap::new();
        let mut zone_best = HashMap::new();
        let mut queue = BinaryHeap::<TravelCandidate>::new();
        let mut current = TravelCandidate {
            days: 0,
            position: from,
            zone: entries.get(&from.province).copied().flatten().map_or_else(
                || self.fort_zone(country, from.province),
                |entry| entry.zone,
            ),
        };
        loop {
            let TravelCandidate {
                days: elapsed,
                position: at,
                zone: source_zone,
            } = current;
            let straits = self.naval_rules.straits.get(&at.province);
            for (&province, &distance) in edges {
                let Some(entry) = entries
                    .entry(province)
                    .or_insert_with(|| entry_for(province))
                    .as_mut()
                else {
                    continue;
                };
                let destination_zone = entry.zone;
                // 行军边非负，自由省无来路状态，已知天数不大于当前值时不可能改善。
                // 控制区内每个来路和返回点仍须单独比较。
                if destination_zone == FortZone::Free
                    && entry.best_days.is_some_and(|known| known <= elapsed)
                {
                    continue;
                }
                let check_blockade = straits.is_some_and(|ends| ends.contains_key(&province));
                let Some(next) =
                    self.route_step(country, at, province, false, check_blockade, |id| {
                        if id == at.province {
                            source_zone
                        } else {
                            destination_zone
                        }
                    })
                else {
                    continue;
                };
                let cost = elapsed
                    + *edge_days
                        .entry((distance, entry.movement_rate))
                        .or_insert_with(|| leg_days(distance, speed, entry.movement_rate));
                // 起始状态的成本固定为零；同省带不同来路的状态仍独立扩展。
                if next == from {
                    continue;
                }
                if destination_zone == FortZone::Free {
                    if entry.best_days.is_some_and(|known| cost >= known) {
                        continue;
                    }
                } else {
                    match zone_best.entry(next) {
                        Entry::Vacant(slot) => {
                            slot.insert(cost);
                        }
                        Entry::Occupied(mut slot) if cost < *slot.get() => {
                            slot.insert(cost);
                        }
                        Entry::Occupied(_) => continue,
                    }
                }
                // 只计首次到达的非起点省份，不计同省其他来路或共享表里的不可达项。
                entry.best_days = Some(match entry.best_days {
                    Some(known) => known.min(cost),
                    None => {
                        reached += usize::from(province != from.province);
                        cost
                    }
                });
                queue.push(TravelCandidate {
                    days: cost,
                    position: next,
                    zone: destination_zone,
                });
            }
            let Some(next) = std::iter::from_fn(|| queue.pop()).find(|next| {
                let best = if next.zone == FortZone::Free {
                    entries[&next.position.province]
                        .as_ref()
                        .and_then(|entry| entry.best_days)
                } else {
                    Some(zone_best[&next.position])
                };
                best == Some(next.days)
            }) else {
                break;
            };
            // 所有入堆状态都来自现有陆路边，端点均有相邻表。
            edges = &self.land_routes[&next.position.province];
            current = next;
        }
        // 下一起点只复用进入规则。起点若经另一来路回到自身也要清掉暂存天数。
        let mut days = Vec::with_capacity(reached);
        days.push((from.province, 0));
        days.extend(entries.iter_mut().filter_map(|(&province, entry)| {
            let best = entry.as_mut()?.best_days.take()?;
            (province != from.province).then_some((province, best))
        }));
        days.sort_unstable_by_key(|&(id, _)| id);
        TravelDays(days)
    }

    /// 从当前位置沿任意有效陆地走到最近的本国省份。已经站在本国时返回该省。
    pub(crate) fn nearest_owned_land(&self, country: &str, from: u32) -> Option<u32> {
        if !self.is_active_land(from) {
            return None;
        }
        let (target, _) = find_land_goal(
            from,
            |id| {
                self.land_neighbors(id)
                    .into_iter()
                    .flatten()
                    .filter(|(next, _)| self.is_active_land(**next))
                    .map(|(&next, &distance)| (next, u64::from(distance)))
            },
            |id| {
                self.province(id)
                    .and_then(|province| province.owner.as_deref())
                    == Some(country)
            },
        )?;
        Some(target)
    }

    fn commanded_army(&self, country: &str, id: u32) -> Result<&Army, MovementError> {
        self.country(country).ok_or(MovementError::UnknownCountry)?;
        let army = self
            .army_rows()
            .get(&id)
            .ok_or(MovementError::UnknownArmy)?;
        if army.country != country {
            return Err(MovementError::NotPlayerArmy);
        }
        Ok(army)
    }

    pub(super) fn march_commanded_army(
        &self,
        country: &str,
        id: u32,
    ) -> Result<&Army, MovementError> {
        let army = self.commanded_army(country, id)?;
        if army.battle_id().is_some() {
            return Err(MovementError::InBattle);
        }
        if army.is_retreating() {
            return Err(MovementError::Retreating);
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
