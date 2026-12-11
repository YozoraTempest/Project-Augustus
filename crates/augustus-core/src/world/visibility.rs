// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use crate::{DiplomacyState, SaveError};

use super::{Shared, World};

#[derive(Debug, Default)]
struct VisibilityMap {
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

fn sight_providers<'a>(diplomacy: &'a DiplomacyState, country: &'a str) -> BTreeSet<&'a str> {
    let mut providers = BTreeSet::from([country]);
    providers.extend(diplomacy.allies_of(country));
    for (subject, tie) in &diplomacy.subjects {
        if tie.overlord == country {
            providers.insert(subject.as_str());
        } else if subject == country {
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
    for source in sources {
        for id in map.direct_sight(source) {
            if next[id as usize] == 0 {
                newly_explored.push(id);
            }
            next[id as usize] = 2;
        }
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
        let mut beneficiaries = BTreeMap::new();
        let fog = &mut self.visibility;
        for country in self.countries.values() {
            let tag = country.tag();
            beneficiaries.insert(tag.to_owned(), BTreeSet::from([tag.to_owned()]));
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
            if beneficiaries.contains_key(left) && beneficiaries.contains_key(right) {
                beneficiaries.get_mut(left).unwrap().insert(right.clone());
                beneficiaries.get_mut(right).unwrap().insert(left.clone());
            }
        }
        fog.beneficiaries = Some(beneficiaries.into());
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
        fog.discoveries_changed = true;
        self.refresh_player_visibility();
    }

    /// 按国家只读投影视野。每个省编号索引对应 0 未知、1 已探索、2 正可见；无有效国家时返回空。
    pub fn visibility_for(&self, country: Option<&str>) -> Vec<u8> {
        let Some(country) = country.and_then(|tag| self.country(tag)) else {
            return Vec::new();
        };
        let tag = country.tag();
        let fog = &self.visibility;
        let providers = sight_providers(&self.diplomacy, tag);
        let territory = territory_sources(
            self.active_provinces
                .iter()
                .map(|id| (id, &self.provinces[id])),
            &providers,
        );
        let arms = self
            .military
            .armies
            .values()
            .filter(|army| providers.contains(army.country.as_str()))
            .map(|army| army.province);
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
            territory.chain(arms).chain(
                self.fleets()
                    .values()
                    .filter(|fleet| providers.contains(fleet.country.as_str()))
                    .map(|fleet| fleet.province),
            ),
        );
        next
    }

    /// 控制权交接时，把该省即时视野记给新控制者及其直接共享视野的国家。
    pub(super) fn remember_lockstep_control(&mut self, country: &str, province: u32) {
        self.visibility.remember_lockstep_source(country, province);
    }

    /// 关系变动后更新两国之间的索引，并当场记下新共享的领地和驻军视野。
    pub(super) fn sync_shared_sight(&mut self, left: &str, right: &str) {
        let fog = &mut self.visibility;
        let Some(beneficiaries) = fog.beneficiaries.as_mut() else {
            return;
        };
        let shared = self.diplomacy.allied(left, right) || self.diplomacy.subject_pair(left, right);
        for (provider, recipient) in [(left, right), (right, left)] {
            if shared == beneficiaries[provider].contains(recipient) {
                continue;
            }
            let recipients = beneficiaries.get_mut(provider).unwrap();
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
            let map = &fog.map;
            let memory = fog.memory.get_mut(recipient).unwrap();
            let before = memory.len();
            for id in territory.chain(armies) {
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
            && !self.diplomacy.subject_pair(player, country)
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

    pub(crate) fn refresh_player_visibility(&mut self) {
        let fog = &mut self.visibility;
        let Some(player) = fog.player.as_deref() else {
            return;
        };
        // 只共享直接关系的实时视野，不复制对方的探索档案或盟友的盟友。
        let providers = sight_providers(&self.diplomacy, player);
        if !providers
            .iter()
            .copied()
            .eq(fog.sight_providers.iter().map(String::as_str))
        {
            fog.territory = None;
            fog.sight_providers = providers.iter().map(|tag| (*tag).to_owned()).collect();
        }
        let army_provinces: BTreeSet<_> = self
            .military
            .armies
            .values()
            .filter_map(|army| {
                providers
                    .contains(army.country.as_str())
                    .then_some(army.province)
            })
            .chain(self.naval.fleets.values().filter_map(|fleet| {
                providers
                    .contains(fleet.country.as_str())
                    .then_some(fleet.province)
            }))
            .collect();
        if fog.territory.is_some()
            && army_provinces == fog.army_provinces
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
        );
        // 锁步只展示规则事件已写入的探索历史，投影不能反写历史。
        if fog.beneficiaries.is_none() && !newly_explored.is_empty() {
            fog.memory.get_mut(player).unwrap().extend(newly_explored);
        }
        fog.army_provinces = army_provinces;
        fog.discoveries_changed = false;
        fog.publish_view(next);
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::debug::tests::{date, world};

    #[test]
    fn visible_sea_lights_known_island_and_lit_shore_lights_lake_without_chaining() {
        let mut w = world();
        w.provinces.get_mut(&7).unwrap().kind = crate::ProvinceKind::Lake;
        // 1 是己方岸，6 是海；2/3 是双省岛，5 接同一海域但属于大陆。
        let mut w = w.with_visibility_geography(
            [(1, 6), (6, 2), (2, 3), (3, 6), (2, 7), (5, 7), (6, 5)],
            BTreeMap::from([("AAA".into(), vec![2, 5])]),
            &[1, 5],
        );
        w.track_player_visibility(Some("AAA"));
        assert_eq!(&w.player_visibility()[1..=7], &[2, 2, 0, 2, 1, 2, 2]);
        w.provinces.get_mut(&1).unwrap().owner = Some("BBB".into());
        w.set_province_controller(1, "BBB");
        w.refresh_player_visibility();
        assert_eq!(&w.player_visibility()[1..=7], &[1, 1, 0, 2, 1, 1, 1]);
    }

    #[test]
    fn ending_shared_sight_keeps_discoveries_and_other_active_sources() {
        use crate::{Army, SubjectKind};
        let mut w = world().with_visibility_map([(7, 6)], BTreeMap::new());
        w.track_player_visibility(Some("AAA"));
        assert_eq!(w.player_visibility()[2], 0);
        w.military.armies.insert(
            1,
            Army {
                id: 1,
                country: "BBB".into(),
                province: 7,
                regiments: vec![],
                movement: None,
                battle_id: None,
                retreating: false,
                retreat_shattered: None,
                exiled: false,
                retreat_previous: None,
                retreat_return: None,
                general: None,
            },
        );
        w.diplomacy.add_alliance("BBB", "AAA");
        w.refresh_player_visibility();
        assert_eq!((w.player_visibility()[2], w.player_visibility()[6]), (2, 2));
        w.diplomacy.add_subject("AAA", "BBB", SubjectKind::Vassal);
        w.diplomacy.alliances.clear();
        w.refresh_player_visibility();
        assert_eq!(w.player_visibility()[7], 2);
        w.military.armies.get_mut(&1).unwrap().province = 2;
        w.refresh_player_visibility();
        assert_eq!(&w.player_visibility()[6..8], &[1, 1]);
        w.set_province_controller(5, "AAA");
        w.diplomacy.subjects.clear();
        w.refresh_player_visibility();
        assert_eq!((w.player_visibility()[2], w.player_visibility()[5]), (1, 2));
        w.diplomacy.add_subject("BBB", "AAA", SubjectKind::March);
        w.refresh_player_visibility();
        assert_eq!(w.player_visibility()[2], 2);
    }

    #[test]
    fn visibility_remembers_arrivals_and_rebuilds_after_control_changes() {
        let mut world = world()
            .with_visibility_map([(1, 6), (2, 3)], BTreeMap::from([("AAA".into(), vec![5])]));
        world.track_player_visibility(Some("AAA"));
        assert_eq!(world.player_visibility(), [0, 2, 0, 0, 2, 1, 2, 0]);
        let revision = world.player_visibility_revision();
        world.refresh_player_visibility();
        assert_eq!(world.player_visibility_revision(), revision);

        world.remember_player_arrival("AAA", 2);
        world.refresh_player_visibility();
        assert_eq!(&world.player_visibility()[2..4], [1, 1]);
        world.set_province_controller(2, "AAA");
        world.set_province_controller(1, "BBB");
        world.refresh_player_visibility();
        assert_eq!(&world.player_visibility()[1..4], [2, 2, 2]);
        world.set_province_controller(2, "BBB");
        world.refresh_player_visibility();
        assert_eq!(&world.player_visibility()[2..4], [1, 1]);

        world.track_player_visibility(None);
        assert!(world.player_visibility().is_empty());
        world.track_player_visibility(Some("BBB"));
        assert_eq!(world.player_visibility()[4], 0);
        world.track_player_visibility(Some("AAA"));
        assert_eq!(&world.player_visibility()[2..4], [1, 1]);
    }

    #[test]
    fn lockstep_view_reuses_territory_until_the_view_or_sources_change() {
        use crate::{Command, Simulation};
        use std::sync::Arc;

        let mut world = world().with_visibility_map([(2, 6)], BTreeMap::new());
        world.enable_lockstep_exploration();
        world.track_player_visibility(Some("AAA"));
        let territory = world.visibility.territory.clone().unwrap();
        let revision = world.player_visibility_revision();
        world
            .execute(
                Command::TakeLoan {
                    country: "AAA".into(),
                },
                date(),
            )
            .unwrap();
        let mut sim = Simulation::new(date());
        assert!(sim.advance_sealed_day(&mut world, None, None));
        assert!(Arc::ptr_eq(
            &territory,
            world.visibility.territory.as_ref().unwrap()
        ));
        assert_eq!(world.player_visibility_revision(), revision);

        // 已越过 2 号省，当前光源未变，刚探索的省份仍应进入显示。
        world.remember_player_arrival("AAA", 2);
        world.refresh_player_visibility();
        assert_eq!(world.player_visibility()[6], 1);
        assert!(Arc::ptr_eq(
            &territory,
            world.visibility.territory.as_ref().unwrap()
        ));

        world.set_yesman(true);
        world
            .execute(
                Command::OfferAlliance {
                    actor: "AAA".into(),
                    target: "BBB".into(),
                },
                date(),
            )
            .unwrap();
        assert_eq!(world.player_visibility()[6], 2);
        world
            .execute(
                Command::BreakAlliance {
                    actor: "BBB".into(),
                    target: "AAA".into(),
                },
                date(),
            )
            .unwrap();
        assert_eq!(world.player_visibility()[6], 1);

        let memory = world.exploration_memory().clone();
        world.track_player_visibility(Some("BBB"));
        assert_eq!(world.player_visibility()[6], 2);
        assert_eq!(world.exploration_memory(), &memory);
    }

    #[test]
    fn lockstep_explores_each_crossing_without_a_view_and_restores_the_history() {
        use crate::{Money, SavedGame, Simulation};
        let content = world().with_visibility_map([(2, 6)], BTreeMap::new());
        let mut content = content.with_diplomacy({
            let mut diplomacy = crate::DiplomacyState::default();
            diplomacy.grant_military_access("AAA", "BBB");
            diplomacy
        });
        content.land_routes = BTreeMap::from([
            (1, BTreeMap::from([(2, 1)])),
            (2, BTreeMap::from([(1, 1), (4, 1)])),
            (4, BTreeMap::from([(2, 1)])),
        ])
        .into();
        content.military_rules.starting_army_size = Money::from(1);
        let mut observer = content.clone();
        observer.spawn_starting_armies();
        observer.enable_lockstep_exploration();
        let mut player = observer.clone();
        player.track_player_visibility(Some("AAA"));
        assert_eq!(player.player_visibility()[6], 0);
        let army = observer
            .armies()
            .values()
            .find(|army| army.country == "AAA")
            .unwrap()
            .id;
        let arrival = observer
            .quote_movement("AAA", army, 4, date())
            .unwrap()
            .legs
            .last()
            .unwrap()
            .arrives_on;
        for world in [&mut observer, &mut player] {
            world.move_army("AAA", army, 4, date()).unwrap();
            world.complete_movements(arrival, None);
            world.refresh_player_visibility();
            assert_eq!(world.armies()[&army].province, 4);
            assert_eq!(world.visibility_for(Some("AAA"))[6], 1);
        }
        let sim = Simulation::new(arrival);
        let saved = SavedGame::capture_observing(&player, &sim);
        assert_eq!(observer.exploration_memory(), player.exploration_memory());
        player.track_player_visibility(Some("BBB"));
        player.track_player_visibility(None);
        assert_eq!(observer.exploration_memory(), player.exploration_memory());
        let mut restored = saved.restore_with_observer(&content).unwrap().world;
        restored.enable_lockstep_exploration();
        assert_eq!(observer.exploration_memory(), restored.exploration_memory());
        assert_eq!(restored.visibility_for(Some("AAA"))[6], 1);
    }

    #[test]
    fn lockstep_remembers_shared_sight_even_if_the_relationship_ends_before_refresh() {
        use crate::Command;
        let mut state = world().with_visibility_map([(2, 6)], BTreeMap::new());
        state.enable_lockstep_exploration();
        assert_eq!(&state.visibility_for(Some("AAA"))[6..], &[0, 0]);
        state.set_yesman(true);
        state
            .execute(
                Command::OfferAlliance {
                    actor: "AAA".into(),
                    target: "BBB".into(),
                },
                date(),
            )
            .unwrap();
        state
            .execute(
                Command::BreakAlliance {
                    actor: "BBB".into(),
                    target: "AAA".into(),
                },
                date(),
            )
            .unwrap();
        assert_eq!(&state.visibility_for(Some("AAA"))[6..], &[1, 0]);
        // 解除关系后的新途经省只写行军国，不能再写旧盟友。
        state.remember_player_arrival("AAA", 7);
        assert_eq!(state.visibility_for(Some("AAA"))[7], 1);
        assert_eq!(state.visibility_for(Some("BBB"))[7], 0);

        let mut state = world().with_visibility_map([(2, 6)], BTreeMap::new());
        state.enable_lockstep_exploration();
        state.set_province_controller(2, "AAA");
        state.set_province_controller(2, "BBB");
        assert_eq!(state.visibility_for(Some("AAA"))[6], 1);
    }
}
