// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use crate::{
    CommandError, Fleet, LeaderError, LeaderKind, NavalError, NavalRules, SaveError, ShipKind,
};

use super::{Shared, World};

#[cfg(windows)]
mod gpu;

#[derive(Debug, Default)]
struct VisibilityMap {
    #[cfg(windows)]
    projection: Option<gpu::Projection>,
    neighbors: BTreeMap<u32, Vec<u32>>,
    discoveries: BTreeMap<String, Vec<u32>>,
    island_shores: BTreeMap<u32, Vec<u32>>,
    lake_shores: BTreeMap<u32, Vec<u32>>,
}

impl VisibilityMap {
    fn discoveries_for<'a>(
        &'a self,
        tag: &'a str,
        technology_group: Option<&'a str>,
    ) -> impl Iterator<Item = u32> + 'a {
        std::iter::once(tag)
            .chain(technology_group)
            .flat_map(|selector| {
                self.discoveries
                    .get(selector)
                    .into_iter()
                    .flatten()
                    .copied()
            })
    }

    fn direct_sight(&self, province: u32) -> impl Iterator<Item = u32> + '_ {
        std::iter::once(province)
            .chain(self.neighbors.get(&province).into_iter().flatten().copied())
    }

    /// 枚举光源照亮的省份，包括已探索岛屿能够照亮的相接湖面。
    fn source_sight<'a>(
        &'a self,
        memory: &'a BTreeSet<u32>,
        source: u32,
    ) -> impl Iterator<Item = u32> + 'a {
        self.direct_sight(source).flat_map(move |id| {
            std::iter::once(id).chain(self.lakes_beside(id)).chain(
                self.island_shores
                    .get(&id)
                    .into_iter()
                    .flatten()
                    .filter(move |island| memory.contains(island))
                    .flat_map(|&island| self.lakes_beside(island)),
            )
        })
    }

    fn lakes_beside(&self, shore: u32) -> impl Iterator<Item = u32> + '_ {
        self.neighbors
            .get(&shore)
            .into_iter()
            .flatten()
            .copied()
            .filter(move |lake| {
                self.lake_shores
                    .get(lake)
                    .is_some_and(|shores| shores.contains(&shore))
            })
    }
}

#[derive(Debug, Default, Clone)]
pub(super) struct FogOfWar {
    map: Arc<VisibilityMap>,
    player: Option<String>,
    sight_providers: BTreeSet<String>,
    memory: Shared<BTreeMap<String, BTreeSet<u32>>>,
    territory: Option<Arc<[u32]>>,
    army_provinces: BTreeSet<u32>,
    fleet_provinces: BTreeSet<u32>,
    min_exploration_ships: Option<u32>,
    pub(super) explorer_cost: Option<u32>,
    discoveries_changed: bool,
    states: Arc<[u8]>,
    revision: u64,
    // 启用锁步时按视野提供者反查受益国，旁观及切换视角不修改这份关系或探索记录。
    beneficiaries: Option<Shared<BTreeMap<String, BTreeSet<String>>>>,
}

impl FogOfWar {
    pub(super) fn invalidate_territory(&mut self) {
        self.territory = None;
    }

    pub(super) fn opening_data(&self) -> Self {
        Self {
            map: Arc::clone(&self.map),
            min_exploration_ships: self.min_exploration_ships,
            explorer_cost: self.explorer_cost,
            ..Self::default()
        }
    }

    fn remember_lockstep_source(&mut self, tag: &str, province: u32) {
        let Some(beneficiaries) = self.beneficiaries.as_ref().and_then(|index| index.get(tag))
        else {
            return;
        };
        for recipient in beneficiaries {
            let memory = &self.memory[recipient];
            // 常见的本国及近邻路段已探索，保持写时复制的存档记录原位共享。
            let newly_explored: Vec<_> = self
                .map
                .source_sight(memory, province)
                .filter(|id| !memory.contains(id))
                .collect();
            if !newly_explored.is_empty() {
                self.memory
                    .get_mut(recipient)
                    .unwrap()
                    .extend(newly_explored);
                self.discoveries_changed |= self.player.as_deref() == Some(recipient.as_str());
            }
        }
    }

    fn publish_view(&mut self, next: Vec<u8>) {
        if next.as_slice() != self.states.as_ref() {
            self.states = next.into();
            self.revision += 1;
        }
    }
}

pub(super) fn sight_providers<'a>(
    diplomacy: &'a crate::DiplomacyState,
    wars: &crate::WarState,
    country: &'a str,
) -> BTreeSet<&'a str> {
    let mut providers = BTreeSet::from([country]);
    providers.extend(diplomacy.allies_of(country));
    for (subject, tie) in &diplomacy.subjects {
        if tie.overlord == country && !wars.hostile(country, subject) {
            providers.insert(subject.as_str());
        } else if subject == country && !wars.hostile(country, &tie.overlord) {
            providers.insert(tie.overlord.as_str());
        }
    }
    providers
}

fn territory_sources<'a>(
    provinces: impl Iterator<Item = (&'a u32, &'a crate::Province)> + 'a,
    providers: &'a BTreeSet<&'a str>,
) -> impl Iterator<Item = u32> + 'a {
    provinces.filter_map(|(&id, province)| {
        [province.owner.as_deref(), province.controller.as_deref()]
            .into_iter()
            .flatten()
            .any(|tag| providers.contains(tag))
            .then_some(id)
    })
}

fn project_fog(
    map: &VisibilityMap,
    next: &mut [u8],
    memory: Option<&BTreeSet<u32>>,
    discovered: impl Iterator<Item = u32>,
    sources: impl Iterator<Item = u32>,
    known_only: impl Iterator<Item = u32>,
) -> Vec<u32> {
    let discovered = project_levels(
        map,
        next,
        memory,
        discovered,
        sources.flat_map(|id| map.direct_sight(id)),
    );
    for source in known_only {
        for id in map.direct_sight(source) {
            if light_known(next, id) {
                for lake in map.lakes_beside(id) {
                    light_known(next, lake);
                }
                for &island in map.island_shores.get(&id).into_iter().flatten() {
                    if light_known(next, island) {
                        for lake in map.lakes_beside(island) {
                            light_known(next, lake);
                        }
                    }
                }
            }
        }
    }
    discovered
}

fn light_known(levels: &mut [u8], id: u32) -> bool {
    let level = &mut levels[id as usize];
    if *level == 0 {
        return false;
    }
    *level = 2;
    true
}

fn has_exploration_ships(fleet: &Fleet, rules: &NavalRules, minimum: Option<u32>) -> bool {
    let Some(minimum) = minimum else {
        return false;
    };
    let minimum = minimum as usize;
    fleet.ships.len() >= minimum
        && fleet
            .ships
            .values()
            .filter(|&model| {
                rules.ships.get(model).is_some_and(|definition| {
                    matches!(definition.kind, ShipKind::Heavy | ShipKind::Light)
                })
            })
            .take(minimum)
            .count()
            == minimum
}

fn fleet_can_explore(
    fleet: &Fleet,
    military: &crate::MilitaryState,
    rules: &NavalRules,
    minimum: Option<u32>,
) -> bool {
    fleet.explorer
        && fleet.admiral.is_some_and(|id| {
            military.generals.get(&id).is_some_and(|leader| {
                leader.country == fleet.country && leader.kind() == crate::LeaderKind::Explorer
            })
        })
        && has_exploration_ships(fleet, rules, minimum)
}

// CPU 与 GPU 共用历史探索、岛岸和湖面的顺序，只有直接视野的求并方式不同。
fn project_levels(
    map: &VisibilityMap,
    next: &mut [u8],
    memory: Option<&BTreeSet<u32>>,
    discovered: impl Iterator<Item = u32>,
    direct: impl Iterator<Item = u32>,
) -> Vec<u32> {
    let mut newly_explored = Vec::new();
    for &id in memory.into_iter().flatten() {
        next[id as usize] = 1;
    }
    for id in discovered {
        if next[id as usize] == 0 {
            newly_explored.push(id);
            next[id as usize] = 1;
        }
    }
    for id in direct {
        if next[id as usize] == 0 {
            newly_explored.push(id);
        }
        next[id as usize] = 2;
    }
    for (sea, islands) in &map.island_shores {
        if next[*sea as usize] == 2 {
            for &id in islands {
                if next[id as usize] == 1 {
                    next[id as usize] = 2;
                }
            }
        }
    }
    // 湖面接收湖岸的当前视野，不把视野反传到另一岸。
    for (&lake, shores) in &map.lake_shores {
        if shores.iter().any(|&id| next[id as usize] == 2) {
            if next[lake as usize] == 0 {
                newly_explored.push(lake);
            }
            next[lake as usize] = 2;
        }
    }
    newly_explored
}

impl World {
    /// Sets the active fleet exploration limits and explorer commissioning cost from content defines.
    pub fn with_fleet_exploration_rules(mut self, minimum: Option<u32>, cost: Option<u32>) -> Self {
        self.visibility.min_exploration_ships = minimum;
        self.visibility.explorer_cost = cost;
        self
    }

    /// Returns the diplomatic power needed to assign a new explorer to a stationary fleet at home.
    pub fn quote_fleet_explorer(&self, country: &str, fleet: u32) -> Result<u32, CommandError> {
        let fleet_row = self
            .fleets()
            .get(&fleet)
            .filter(|f| f.country == country)
            .ok_or(NavalError::Fleet)?;
        if fleet_row.explorer || fleet_row.admiral.is_some() {
            return Err(NavalError::ExplorerAssigned.into());
        }
        self.check_officer_port(country, fleet)?;
        if self.visibility.min_exploration_ships.is_none() {
            return Err(NavalError::ExplorerUnavailable.into());
        }
        self.quote_recruit_officer(country, LeaderKind::Explorer)
            .map_err(|error| match error {
                LeaderError::Exploration | LeaderError::Recruitment => {
                    NavalError::ExplorerUnavailable.into()
                }
                LeaderError::Politics(error) => error.into(),
                other => other.into(),
            })
    }

    pub(super) fn check_officer_port(&self, country: &str, fleet: u32) -> Result<(), NavalError> {
        let fleet_row = self
            .fleets()
            .get(&fleet)
            .filter(|f| f.country == country && !f.ships.is_empty())
            .ok_or(NavalError::Fleet)?;
        if fleet_row.movement.is_some() || fleet_row.retreating || self.fleet_engaged(fleet) {
            return Err(NavalError::Stationary);
        }
        if self.port_sea(fleet_row.province).is_none()
            || !self.province(fleet_row.province).is_some_and(|port| {
                port.owner.as_deref() == Some(country)
                    && port.controller.as_deref() == Some(country)
            })
        {
            return Err(NavalError::Control);
        }
        Ok(())
    }

    pub(crate) fn recruit_fleet_explorer(
        &mut self,
        country: &str,
        fleet: u32,
    ) -> Result<(), CommandError> {
        self.quote_fleet_explorer(country, fleet)?;
        let id = self.military.next_general_id;
        self.commission_officer(country, LeaderKind::Explorer, self.modifier_date)?;
        self.assign_admiral(country, fleet, Some(id))?;
        Ok(())
    }

    pub(crate) fn is_island(&self, id: u32) -> bool {
        self.map_contacts(id).iter().any(|sea| {
            self.visibility
                .map
                .island_shores
                .get(sea)
                .is_some_and(|ids| ids.contains(&id))
        })
    }
    pub(crate) fn map_contacts(&self, id: u32) -> &[u32] {
        self.visibility
            .map
            .neighbors
            .get(&id)
            .map_or(&[], Vec::as_slice)
    }

    /// Sets the physical province contacts and bookmark discoveries by country tag or technology group.
    /// Inactive map IDs are ignored when computing what the player can see.
    pub fn with_visibility_map(
        self,
        contacts: impl IntoIterator<Item = (u32, u32)>,
        discoveries: BTreeMap<String, Vec<u32>>,
    ) -> Self {
        self.with_visibility_geography(contacts, discoveries, &[])
    }

    /// Builds sight contacts from physical map edges and the mainland seed IDs in continent.txt.
    /// Visible seas light explored island shores, without relaying sight across a strait or onto a mainland.
    pub fn with_visibility_geography(
        mut self,
        contacts: impl IntoIterator<Item = (u32, u32)>,
        mut discoveries: BTreeMap<String, Vec<u32>>,
        mainland_seeds: &[u32],
    ) -> Self {
        let mut neighbors: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (a, b) in contacts {
            if self.active_provinces.contains(&a) && self.active_provinces.contains(&b) {
                neighbors.entry(a).or_default().push(b);
                neighbors.entry(b).or_default().push(a);
            }
        }
        for contacts in neighbors.values_mut() {
            contacts.sort_unstable();
            contacts.dedup();
        }
        discoveries.retain(|_, provinces| {
            provinces.retain(|id| self.active_provinces.contains(id));
            provinces.sort_unstable();
            provinces.dedup();
            !provinces.is_empty()
        });
        use crate::ProvinceKind::{Lake, Land, Sea, Wasteland};
        let dry = |id: &u32| {
            matches!(
                self.provinces.get(id).map(|p| p.kind),
                Some(Land | Wasteland)
            )
        };
        let mut mainland = BTreeSet::new();
        let mut stack = mainland_seeds
            .iter()
            .copied()
            .filter(&dry)
            .collect::<Vec<_>>();
        while let Some(id) = stack.pop() {
            if mainland.insert(id) {
                stack.extend(
                    neighbors
                        .get(&id)
                        .into_iter()
                        .flatten()
                        .copied()
                        .filter(&dry),
                );
            }
        }
        let mut island_shores = BTreeMap::new();
        let mut lake_shores = BTreeMap::new();
        for (&sea, coasts) in &neighbors {
            if self.provinces[&sea].kind == Lake {
                lake_shores.insert(sea, coasts.iter().copied().filter(&dry).collect());
                continue;
            }
            if self.provinces[&sea].kind != Sea {
                continue;
            }
            let islands: Vec<u32> = coasts
                .iter()
                .copied()
                .filter(|id| {
                    self.provinces[id].kind == Land
                        && if mainland.is_empty() {
                            !neighbors[id].iter().any(&dry)
                        } else {
                            !mainland.contains(id)
                        }
                })
                .collect();
            if !islands.is_empty() {
                island_shores.insert(sea, islands);
            }
        }
        self.visibility.map = Arc::new(VisibilityMap {
            #[cfg(windows)]
            projection: gpu::Projection::prepare(&self, &neighbors),
            neighbors,
            discoveries,
            island_shores,
            lake_shores,
        });
        self.visibility.discoveries_changed = true;
        self
    }

    /// 启用锁步探索：所有注册国家共享同一份更新顺序，原有探索历史一并保留。
    /// 首次调用登记开局发现、领土及驻军，随后只有规则事件写入历史。重复调用无变化。
    pub fn enable_lockstep_exploration(&mut self) {
        if self.visibility.beneficiaries.is_some() {
            return;
        }
        self.rebuild_lockstep_beneficiaries();
        let fog = &mut self.visibility;
        for country in self.countries.values() {
            let tag = country.tag();
            let group = country
                .military
                .as_ref()
                .map(|military| military.technology_group.as_str());
            let discovered = fog.map.discoveries_for(tag, group);
            fog.memory
                .entry(tag.to_owned())
                .or_default()
                .extend(discovered);
        }
        for &id in &self.active_provinces {
            let province = &self.provinces[&id];
            if let Some(owner) = province.owner.as_deref() {
                fog.remember_lockstep_source(owner, id);
            }
            if let Some(controller) = province
                .controller
                .as_deref()
                .filter(|_| province.controller != province.owner)
            {
                fog.remember_lockstep_source(controller, id);
            }
        }
        for army in self.military.armies.values() {
            fog.remember_lockstep_source(&army.country, army.province);
        }
        for fleet in self.naval.fleets.values() {
            if fleet_can_explore(
                fleet,
                &self.military,
                &self.naval_rules,
                fog.min_exploration_ships,
            ) {
                fog.remember_lockstep_source(&fleet.country, fleet.province);
            }
        }
        fog.discoveries_changed = true;
        self.refresh_player_visibility();
    }

    /// Checkpoints already contain exploration history. Replaying sight sources
    /// here could reveal additional shores using discoveries made since opening.
    pub(crate) fn restore_lockstep_exploration(&mut self) {
        self.rebuild_lockstep_beneficiaries();
        for tag in self.countries.keys() {
            self.visibility.memory.entry(tag.clone()).or_default();
        }
        self.visibility.discoveries_changed = true;
        self.refresh_player_visibility();
    }

    fn rebuild_lockstep_beneficiaries(&mut self) {
        let mut beneficiaries = BTreeMap::new();
        for country in self.countries.values() {
            let tag = country.tag();
            beneficiaries.insert(tag.to_owned(), BTreeSet::from([tag.to_owned()]));
        }
        let pairs = self
            .diplomacy
            .alliances
            .iter()
            .map(|(left, right)| (left, right))
            .chain(
                self.diplomacy
                    .subjects
                    .iter()
                    .map(|(subject, tie)| (subject, &tie.overlord)),
            );
        for (left, right) in pairs {
            if beneficiaries.contains_key(left)
                && beneficiaries.contains_key(right)
                && !self.at_war(left, right)
            {
                beneficiaries.get_mut(left).unwrap().insert(right.clone());
                beneficiaries.get_mut(right).unwrap().insert(left.clone());
            }
        }
        self.visibility.beneficiaries = Some(beneficiaries.into());
    }

    /// 按国家只读投影视野。每个省编号索引对应 0 未知、1 已探索、2 正可见；无有效国家时返回空。
    pub fn visibility_for(&self, country: Option<&str>) -> Vec<u8> {
        let Some(country) = country.and_then(|tag| self.country(tag)) else {
            return Vec::new();
        };
        let tag = country.tag();
        let providers = sight_providers(&self.diplomacy, &self.war_state, tag);
        let territory = providers.iter().flat_map(|tag| self.territory_ids(tag));
        let arms = self
            .military
            .armies
            .values()
            .filter(|army| providers.contains(army.country.as_str()))
            .map(|army| army.province);
        let (exploring, fleets): (Vec<_>, Vec<_>) = self
            .fleets()
            .values()
            .filter(|fleet| providers.contains(fleet.country.as_str()))
            .partition(|fleet| self.can_fleet_explore(fleet));
        self.project_visibility(
            tag,
            territory
                .chain(arms)
                .chain(exploring.into_iter().map(|fleet| fleet.province)),
            fleets.into_iter().map(|fleet| fleet.province),
        )
    }

    /// 航段抵达后能首次测绘海区或海岸才计入探索耗时；已知区域的战雾不计。
    pub(super) fn charts_new_water(&self, fleet: &Fleet, target: u32) -> bool {
        if !self.can_fleet_explore(fleet) || self.port_sea(target).is_some() {
            return false;
        }
        let fog = &self.visibility;
        let Some(memory) = fog.memory.get(&fleet.country) else {
            return false;
        };
        fog.map.direct_sight(target).any(|id| !memory.contains(&id))
    }

    /// 按当前舰型与剧本最低船数判断舰队编制，未定义探索门槛时返回 false。无需已任命探险家。
    pub(super) fn exploration_ready(&self, fleet: &Fleet) -> bool {
        has_exploration_ships(
            fleet,
            &self.naval_rules,
            self.visibility.min_exploration_ships,
        )
    }

    fn can_fleet_explore(&self, fleet: &Fleet) -> bool {
        fleet_can_explore(
            fleet,
            &self.military,
            &self.naval_rules,
            self.visibility.min_exploration_ships,
        )
    }

    /// Indexes sources that can expand discovery for script tests of `has_discovered`.
    pub(crate) fn sight_sources_by_country(&self) -> BTreeMap<String, Vec<u32>> {
        let mut sources = self.territory_by_country();
        Self::append_unit_sources(&self.military, &mut sources);
        for fleet in self
            .naval
            .fleets
            .values()
            .filter(|fleet| self.can_fleet_explore(fleet))
        {
            sources
                .entry(&fleet.country)
                .or_default()
                .push(fleet.province);
        }
        sources
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect()
    }

    fn territory_by_country(&self) -> BTreeMap<&str, Vec<u32>> {
        Self::territory_index(&self.active_provinces, &self.provinces)
    }

    fn territory_index<'a>(
        active: &BTreeSet<u32>,
        provinces: &'a super::ProvinceTable,
    ) -> BTreeMap<&'a str, Vec<u32>> {
        let mut sources = BTreeMap::<&str, Vec<u32>>::new();
        for &id in active {
            let province = &provinces[&id];
            if let Some(owner) = province.owner.as_deref() {
                sources.entry(owner).or_default().push(id);
            }
            if province.controller != province.owner
                && let Some(controller) = province.controller.as_deref()
            {
                sources.entry(controller).or_default().push(id);
            }
        }
        sources
    }

    fn append_unit_sources<'a>(
        military: &'a crate::MilitaryState,
        sources: &mut BTreeMap<&'a str, Vec<u32>>,
    ) {
        for army in military.armies.values() {
            sources
                .entry(&army.country)
                .or_default()
                .push(army.province);
        }
    }

    fn append_fleet_sources<'a>(
        naval: &'a crate::naval::NavalState,
        military: &crate::MilitaryState,
        rules: &NavalRules,
        minimum: Option<u32>,
        units: &mut BTreeMap<&'a str, Vec<u32>>,
        fleets: &mut BTreeMap<&'a str, Vec<u32>>,
    ) {
        for fleet in naval.fleets.values() {
            let index = if fleet_can_explore(fleet, military, rules, minimum) {
                &mut *units
            } else {
                &mut *fleets
            };
            index
                .entry(&fleet.country)
                .or_default()
                .push(fleet.province);
        }
    }

    /// Projects a country's own and shared sight using the current script pass's index.
    pub(crate) fn indexed_visibility(
        &self,
        tag: &str,
        sources: &BTreeMap<String, Vec<u32>>,
    ) -> Vec<u8> {
        let providers = sight_providers(&self.diplomacy, &self.war_state, tag);
        self.project_visibility(
            tag,
            providers
                .into_iter()
                .filter_map(|t| sources.get(t))
                .flatten()
                .copied(),
            std::iter::empty(),
        )
    }

    /// 批量投影同一时点的各国视野，按输入国家顺序返回逐省等级。
    pub(super) fn batch_visibility(
        &self,
        tags: &[&String],
        sources: &BTreeMap<String, Vec<u32>>,
    ) -> Vec<Vec<u8>> {
        use crate::compute::{BatchSize, map_batch};
        let cpu = || {
            map_batch(tags, 8, BatchSize::Ordinary, |tag| {
                self.indexed_visibility(tag, sources)
            })
        };
        #[cfg(windows)]
        if let Some(device) = &self.visibility.map.projection
            && let Some(levels) = device.project(self, tags, sources, cpu)
        {
            return levels;
        }
        cpu()
    }

    fn project_visibility(
        &self,
        tag: &str,
        sources: impl Iterator<Item = u32>,
        known_only: impl Iterator<Item = u32>,
    ) -> Vec<u8> {
        let Some(country) = self.country(tag) else {
            return Vec::new();
        };
        let fog = &self.visibility;
        let group = country
            .military
            .as_ref()
            .map(|military| military.technology_group.as_str());
        let mut next = vec![0; self.active_provinces.last().copied().unwrap_or(0) as usize + 1];
        project_fog(
            &fog.map,
            &mut next,
            fog.memory.get(tag),
            fog.map.discoveries_for(tag, group),
            sources,
            known_only,
        );
        next
    }

    /// 控制权交接时，把该省即时视野记给新控制者及其直接共享视野的国家。
    pub(super) fn remember_lockstep_control(&mut self, country: &str, province: u32) {
        self.visibility.remember_lockstep_source(country, province);
    }

    /// 关系变动后更新两国之间的索引，并当场记下新共享的领地和驻军视野。
    pub(super) fn sync_shared_sight(&mut self, left: &str, right: &str) {
        let hostile = self.at_war(left, right);
        let fog = &mut self.visibility;
        let Some(beneficiaries) = fog.beneficiaries.as_mut() else {
            return;
        };
        let shared = !hostile
            && (self.diplomacy.allied(left, right) || self.diplomacy.subject_pair(left, right));
        for (provider, recipient) in [(left, right), (right, left)] {
            // Only registered recipients have a self edge in a partial roster.
            if !beneficiaries
                .get(recipient)
                .is_some_and(|tags| tags.contains(recipient))
                || shared
                    == beneficiaries
                        .get(provider)
                        .is_some_and(|tags| tags.contains(recipient))
            {
                continue;
            }
            let recipients = beneficiaries.entry(provider.to_owned()).or_default();
            if !shared {
                recipients.remove(recipient);
                continue;
            }
            recipients.insert(recipient.to_owned());
            let providers = BTreeSet::from([provider]);
            let territory = territory_sources(
                self.active_provinces
                    .iter()
                    .map(|id| (id, &self.provinces[id])),
                &providers,
            );
            let armies = self
                .military
                .armies
                .values()
                .filter(|army| army.country == provider)
                .map(|army| army.province);
            let minimum = fog.min_exploration_ships;
            let fleets = self.naval.fleets.values().filter_map(|fleet| {
                (fleet.country == provider
                    && fleet_can_explore(fleet, &self.military, &self.naval_rules, minimum))
                .then_some(fleet.province)
            });
            let map = &fog.map;
            let memory = fog.memory.get_mut(recipient).unwrap();
            let before = memory.len();
            for id in territory.chain(armies).chain(fleets) {
                let explored: Vec<_> = map
                    .source_sight(memory, id)
                    .filter(|id| !memory.contains(id))
                    .collect();
                memory.extend(explored);
            }
            fog.discoveries_changed |=
                memory.len() != before && fog.player.as_deref() == Some(recipient);
        }
    }

    /// Tracks one country's view, or clears it in observer mode without forgetting explored provinces.
    pub fn track_player_visibility(&mut self, player: Option<&str>) {
        let player = player.filter(|tag| self.countries.contains_key(*tag));
        let fog = &mut self.visibility;
        if fog.player.as_deref() == player {
            return;
        }
        fog.player = player.map(str::to_owned);
        fog.invalidate_territory();
        if let Some(player) = player {
            if fog.beneficiaries.is_none() {
                fog.memory.entry(player.to_owned()).or_default();
            }
            self.refresh_player_visibility();
        } else {
            fog.states = Arc::default();
            fog.revision += 1;
        }
    }

    /// Borrows the current view by province ID: 0 unknown, 1 explored, 2 visible.
    /// Returns an empty slice if no player is tracked.
    pub fn player_visibility(&self) -> &[u8] {
        &self.visibility.states
    }

    /// Changes when the scores in [`Self::player_visibility`] change within this game.
    pub fn player_visibility_revision(&self) -> u64 {
        self.visibility.revision
    }

    /// Records each actual arrival, including a province crossed before the next visibility refresh.
    pub(super) fn remember_player_arrival(&mut self, country: &str, province: u32) {
        let fog = &mut self.visibility;
        if fog.beneficiaries.is_some() {
            fog.remember_lockstep_source(country, province);
            return;
        }
        let Some(player) = fog.player.as_deref() else {
            return;
        };
        if country != player
            && !self.diplomacy.allied(player, country)
            && (!self.diplomacy.subject_pair(player, country)
                || self.war_state.hostile(player, country))
        {
            return;
        }
        let neighbors = fog.map.neighbors.get(&province).into_iter().flatten();
        for id in std::iter::once(province).chain(neighbors.copied()) {
            if !fog.memory[player].contains(&id) {
                fog.memory.get_mut(player).unwrap().insert(id);
                fog.discoveries_changed = true;
            }
        }
    }

    /// 舰队抵达、合并或任命探险家时，按当前指挥官和存活舰船判断是否记入探索历史。
    pub(super) fn remember_fleet_arrival(&mut self, id: u32) {
        let fleet = &self.naval.fleets[&id];
        if self.can_fleet_explore(fleet) {
            let country = fleet.country.clone();
            self.remember_player_arrival(&country, fleet.province);
        }
    }

    pub(crate) fn refresh_player_visibility(&mut self) {
        let fog = &mut self.visibility;
        let Some(player) = fog.player.as_deref() else {
            return;
        };
        // 只共享直接关系的实时视野，不复制对方的探索档案或盟友的盟友。
        let providers = sight_providers(&self.diplomacy, &self.war_state, player);
        if !providers
            .iter()
            .copied()
            .eq(fog.sight_providers.iter().map(String::as_str))
        {
            fog.territory = None;
            fog.sight_providers = providers.iter().map(|tag| (*tag).to_owned()).collect();
        }
        let mut army_provinces: BTreeSet<_> = self
            .military
            .armies
            .values()
            .filter_map(|army| {
                providers
                    .contains(army.country.as_str())
                    .then_some(army.province)
            })
            .collect();
        let mut fleet_provinces = BTreeSet::new();
        for fleet in self
            .naval
            .fleets
            .values()
            .filter(|fleet| providers.contains(fleet.country.as_str()))
        {
            let provinces = if fleet_can_explore(
                fleet,
                &self.military,
                &self.naval_rules,
                fog.min_exploration_ships,
            ) {
                &mut army_provinces
            } else {
                &mut fleet_provinces
            };
            provinces.insert(fleet.province);
        }
        if fog.territory.is_some()
            && army_provinces == fog.army_provinces
            && fleet_provinces == fog.fleet_provinces
            && !fog.discoveries_changed
        {
            return;
        }
        let territory = fog.territory.get_or_insert_with(|| {
            territory_sources(
                self.active_provinces
                    .iter()
                    .map(|id| (id, &self.provinces[id])),
                &providers,
            )
            .collect()
        });
        let mut next = vec![0; self.active_provinces.last().copied().unwrap_or(0) as usize + 1];
        let group = self.countries[player]
            .military
            .as_ref()
            .map(|military| military.technology_group.as_str());
        let newly_explored = project_fog(
            &fog.map,
            &mut next,
            fog.memory.get(player),
            fog.map.discoveries_for(player, group),
            territory.iter().chain(&army_provinces).copied(),
            fleet_provinces.iter().copied(),
        );
        // 锁步只展示规则事件已写入的探索历史，投影不能反写历史。
        if fog.beneficiaries.is_none() && !newly_explored.is_empty() {
            fog.memory.get_mut(player).unwrap().extend(newly_explored);
        }
        fog.army_provinces = army_provinces;
        fog.fleet_provinces = fleet_provinces;
        fog.discoveries_changed = false;
        fog.publish_view(next);
    }

    /// Only bookmark discoveries and committed memory can be a source of stolen maps.
    pub(super) fn permanent_exploration(&self, tag: &str) -> BTreeSet<u32> {
        let group = self
            .country(tag)
            .and_then(|c| c.military.as_ref())
            .map(|m| m.technology_group.as_str());
        let fog = &self.visibility;
        let mut known = fog.memory.get(tag).cloned().unwrap_or_default();
        known.extend(fog.map.discoveries_for(tag, group));
        known
    }

    pub(super) fn remember_stolen_maps(&mut self, actor: &str, ids: &[u32]) {
        self.visibility
            .memory
            .entry(actor.into())
            .or_default()
            .extend(ids.iter().copied());
        self.visibility.discoveries_changed = true;
        self.refresh_player_visibility();
        self.change_log
            .country(crate::DirtyDomains::MAP_CONTROL, actor);
    }

    pub(crate) fn exploration_memory(&self) -> &BTreeMap<String, BTreeSet<u32>> {
        &self.visibility.memory
    }

    /// 返回决定视野的开局规则，用于在连接时比较地图接触和初始探索。
    pub(crate) fn visibility_rules(&self) -> impl serde::Serialize + '_ {
        let map = &self.visibility.map;
        (
            &map.neighbors,
            &map.discoveries,
            &map.island_shores,
            &map.lake_shores,
            self.visibility.min_exploration_ships,
            self.visibility.explorer_cost,
        )
    }

    pub(crate) fn restore_exploration(
        &mut self,
        memory: BTreeMap<String, BTreeSet<u32>>,
    ) -> Result<(), SaveError> {
        if memory.iter().any(|(country, provinces)| {
            !self.countries.contains_key(country) || !provinces.is_subset(&self.active_provinces)
        }) {
            return Err(SaveError::InvalidExploration);
        }
        self.visibility.memory = memory.into();
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum SeatViewKind {
    Country(String),
    Observer,
}

/// One projection per distinct point of view. Peers sharing a view can reuse its bitmap.
#[derive(Debug, Default)]
pub struct SeatVisibility {
    pub states: Arc<[u8]>,
    pub revision: u64,
    pub sight_providers: BTreeSet<String>,
    /// Separate from states, even during synchronization and discovery.
    pub military_overlay: BTreeSet<u32>,
    pub military_changes: Vec<(u32, bool)>,
    territory: BTreeSet<u32>,
    units: BTreeSet<u32>,
    fleets: BTreeSet<u32>,
    remembered: usize,
}

#[derive(Debug)]
pub struct SightDelta {
    pub revision: u64,
    pub changes: Vec<(u32, u8)>,
    pub discovered: Vec<u32>,
}

/// Owned by the authority. Only exploration history lives in the simulation.
#[derive(Debug, Default)]
pub struct MultiSeatFog {
    seats: BTreeMap<SeatViewKind, SeatVisibility>,
}

impl MultiSeatFog {
    pub fn seats(&self) -> &BTreeMap<SeatViewKind, SeatVisibility> {
        &self.seats
    }

    /// Register once per distinct view, before advancing the simulation.
    pub fn add_seat(&mut self, world: &mut World, view: SeatViewKind) -> bool {
        if self.seats.contains_key(&view) {
            return false;
        }
        let mut seat = SeatVisibility::default();
        let mut states =
            vec![0; world.provinces.keys().next_back().copied().unwrap_or(0) as usize + 1];
        match &view {
            SeatViewKind::Observer => {
                for &id in world.provinces.keys() {
                    states[id as usize] = 2;
                }
            }
            SeatViewKind::Country(tag) => {
                let Some(country) = world.countries.get(tag) else {
                    return false;
                };
                let group = country
                    .military
                    .as_ref()
                    .map(|m| m.technology_group.as_str());
                let fog = &mut world.visibility;
                fog.memory
                    .entry(tag.clone())
                    .or_default()
                    .extend(fog.map.discoveries_for(tag, group));
                seat.sight_providers = sight_providers(&world.diplomacy, &world.war_state, tag)
                    .into_iter()
                    .map(str::to_owned)
                    .collect();
                seat.refresh_sources(world);
                seat.project(&mut world.visibility, tag, &mut states);
                seat.military_overlay = world.current_infiltration(tag, &states);
            }
        }
        seat.states = states.into();
        seat.revision = 1;
        self.seats.insert(view, seat);
        self.update_roster(world);
        true
    }

    pub fn remove_seat(&mut self, world: &mut World, view: &SeatViewKind) -> bool {
        if self.seats.remove(view).is_none() {
            return false;
        }
        self.update_roster(world);
        true
    }

    fn update_roster(&self, world: &mut World) {
        let mut index = BTreeMap::<String, BTreeSet<String>>::new();
        for view in self.seats.keys() {
            if let SeatViewKind::Country(tag) = view {
                for provider in sight_providers(&world.diplomacy, &world.war_state, tag) {
                    index
                        .entry(provider.to_owned())
                        .or_default()
                        .insert(tag.clone());
                }
            }
        }
        world.visibility.beneficiaries = (!index.is_empty()).then(|| index.into());
    }

    /// Pass all control changes since the previous call. An absent key means no
    /// projection. A present key can have no changes if sight sources overlap.
    pub fn sync(
        &mut self,
        world: &mut World,
        log: &crate::WorldChangeLog,
    ) -> BTreeMap<SeatViewKind, SightDelta> {
        let mut result = BTreeMap::new();
        if self
            .seats
            .keys()
            .all(|view| matches!(view, SeatViewKind::Observer))
        {
            return result;
        }
        let mut land = None;
        let mut units = BTreeMap::new();
        World::append_unit_sources(&world.military, &mut units);
        let mut fleets: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
        World::append_fleet_sources(
            &world.naval,
            &world.military,
            &world.naval_rules,
            world.visibility.min_exploration_ships,
            &mut units,
            &mut fleets,
        );
        let mut roster_changed = false;
        for (view, seat) in &mut self.seats {
            let SeatViewKind::Country(tag) = view else {
                continue;
            };
            let providers = sight_providers(&world.diplomacy, &world.war_state, tag);
            let relation_dirty = !providers
                .iter()
                .copied()
                .eq(seat.sight_providers.iter().map(String::as_str));
            let mut territory_dirty = relation_dirty;
            if relation_dirty {
                roster_changed = true;
                seat.sight_providers = providers.into_iter().map(str::to_owned).collect();
                let index = land.get_or_insert_with(|| {
                    World::territory_index(&world.active_provinces, &world.provinces)
                });
                seat.territory = seat.source_provinces(index);
            } else {
                for id in &log.map_control_provinces {
                    let Some(p) = world.provinces.get(id) else {
                        continue;
                    };
                    let lit = [&p.owner, &p.controller]
                        .into_iter()
                        .flatten()
                        .any(|t| seat.sight_providers.contains(t));
                    territory_dirty |= if lit {
                        seat.territory.insert(*id)
                    } else {
                        seat.territory.remove(id)
                    };
                }
            }
            let current = seat.source_provinces(&units);
            let current_fleets = seat.source_provinces(&fleets);
            let units_dirty = current != seat.units || current_fleets != seat.fleets;
            let discovery_dirty = world.visibility.memory[tag].len() != seat.remembered;
            seat.military_changes.clear();
            let refresh = units_dirty || territory_dirty || discovery_dirty;
            let mut next = Vec::new();
            if refresh {
                seat.units = current;
                seat.fleets = current_fleets;
                next.resize(seat.states.len(), 0);
                seat.project(&mut world.visibility, tag, &mut next);
            }
            // War participation, operation expiry and ownership may change without unit movement.
            let overlay =
                world.current_infiltration(tag, if refresh { &next } else { &seat.states });
            seat.military_changes.extend(
                seat.military_overlay
                    .symmetric_difference(&overlay)
                    .map(|&p| (p, overlay.contains(&p))),
            );
            seat.military_overlay = overlay;
            if !refresh && seat.military_changes.is_empty() {
                continue;
            }
            let mut changes = Vec::new();
            let mut discovered = Vec::new();
            for (i, (&old, &new)) in seat.states.iter().zip(&next).enumerate() {
                if old != new {
                    changes.push((i as u32, new));
                    if old == 0 {
                        discovered.push(i as u32);
                    }
                }
            }
            if !changes.is_empty() || !seat.military_changes.is_empty() {
                seat.revision += 1;
            }
            if !changes.is_empty() {
                seat.states = next.into();
            }
            result.insert(
                view.clone(),
                SightDelta {
                    revision: seat.revision,
                    changes,
                    discovered,
                },
            );
        }
        if roster_changed {
            self.update_roster(world);
        }
        result
    }
}

impl SeatVisibility {
    pub fn military_visible(&self, id: u32) -> bool {
        self.states.get(id as usize) == Some(&2) || self.military_overlay.contains(&id)
    }

    fn refresh_sources(&mut self, world: &World) {
        let land = world.territory_by_country();
        self.territory = self.source_provinces(&land);
        let mut units = BTreeMap::new();
        World::append_unit_sources(&world.military, &mut units);
        let mut fleets = BTreeMap::new();
        World::append_fleet_sources(
            &world.naval,
            &world.military,
            &world.naval_rules,
            world.visibility.min_exploration_ships,
            &mut units,
            &mut fleets,
        );
        self.units = self.source_provinces(&units);
        self.fleets = self.source_provinces(&fleets);
    }

    fn source_provinces(&self, index: &BTreeMap<&str, Vec<u32>>) -> BTreeSet<u32> {
        self.sight_providers
            .iter()
            .filter_map(|tag| index.get(tag.as_str()))
            .flatten()
            .copied()
            .collect()
    }

    fn project(&mut self, fog: &mut FogOfWar, tag: &str, next: &mut [u8]) {
        let new = project_fog(
            &fog.map,
            next,
            fog.memory.get(tag),
            std::iter::empty(),
            self.territory.iter().chain(&self.units).copied(),
            self.fleets.iter().copied(),
        );
        if !new.is_empty() {
            fog.memory.get_mut(tag).unwrap().extend(new);
        }
        self.remembered = fog.memory[tag].len();
    }
}

impl World {
    fn current_infiltration(&self, tag: &str, base: &[u8]) -> BTreeSet<u32> {
        self.modifier_date
            .or_else(|| {
                self.espionage
                    .operations
                    .values()
                    .map(|o| o.started_on)
                    .max()
            })
            .map(|date| self.infiltration_sight(tag, base, date))
            .unwrap_or_default()
    }

    pub(super) fn replace_shadow_sight(&mut self, states: Vec<u8>, previous: u64) {
        let revision = previous + 1;
        self.visibility = self.visibility.opening_data();
        self.visibility.revision = revision;
        self.visibility.states = states.into();
    }

    pub(super) fn patch_shadow_sight(&mut self, changes: &[(u32, u8)]) {
        if !changes.is_empty() {
            let states = Arc::make_mut(&mut self.visibility.states);
            for &(id, v) in changes {
                states[id as usize] = v;
            }
            self.visibility.revision += 1;
        }
    }
}

impl World {
    pub(super) fn migrate_visibility(&mut self, m: &crate::identity::Move) {
        let v = &mut self.visibility;
        m.opt(&mut v.player);
        m.set(&mut v.sight_providers);
        m.account(&mut v.memory);
        v.invalidate_territory();
        if v.beneficiaries.is_some() {
            self.rebuild_lockstep_beneficiaries()
        }
        self.refresh_player_visibility()
    }
}
