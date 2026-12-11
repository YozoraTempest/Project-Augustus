// SPDX-License-Identifier: GPL-3.0-only

//! 将 EU4 的国家定义、地理分类和省份历史组合为固定日期的开局。

mod buildings;
mod colonial_goods;
mod combat;
mod countries;
mod diplomacy;
mod economy;
mod forcelimit;
mod geography;
mod government_names;
mod great_projects;
mod history;
mod ideas;
mod manpower;
mod military;
mod naval;
mod navigation;
mod prices;
mod province_view;
mod religions;
mod technologies;
mod terrain;
mod trade;
pub use terrain::TerrainLayers;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use augustus_core::{Country, GameDate, Province, ProvinceKind, World};
use jomini::common::{Date, PdsDate};

use crate::{
    Error,
    content::{ContentRoot, ContentStack},
    interface::load_localisation_from_stack,
    map::ProvinceMap,
};

pub const START_DATE: &str = "1444.11.11";

/// 政治地图的两格颜色：所有者底色、占领者条纹色。条纹色的 alpha 为零时不绘制。
pub type ProvincePigments = [[u8; 4]; 2];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiplomaticTie {
    pub allied_or_subject: bool,
    /// 历史中尚未进入外交模拟的属国类型（例如朝贡国）。
    pub presentation_only_subject: bool,
    pub label: String,
    pub other: String,
    pub icon: String,
    pub tooltip: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NationalIdeaEffect {
    pub name: String,
    pub value: String,
    pub benefit: i8,
    pub supported: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CountryPresentation {
    pub dynasty: Option<String>,
    pub government: Option<String>,
    pub government_rank: Option<u8>,
    pub government_reforms: Vec<String>,
    pub diplomacy: Vec<DiplomaticTie>,
}

#[derive(Debug)]
pub struct ScenarioGeography {
    province_view: province_view::Catalog,
    colonial_goods: colonial_goods::Catalog,
    river_edges: BTreeSet<(u32, u32)>,
    inland_seas: BTreeSet<u32>,
    terrain_names: BTreeMap<u32, String>,
    map: ProvinceMap,
    timeline: history::PoliticalTimeline,
    country_defs: countries::CountryDefinitions,
    wasteland_neighbors: BTreeMap<u32, Vec<u32>>,
    provinces: BTreeMap<u32, Province>,
    names: BTreeMap<String, String>,
}

impl ScenarioGeography {
    /// 借用共享的省份地图，供后台生成地图显示数据。
    pub fn map(&self) -> &ProvinceMap {
        &self.map
    }

    pub fn ink_paths(&self, owners: Option<&[u32]>) -> Vec<crate::map::InkPath> {
        self.ink_paths_near(owners, &BTreeMap::new())
    }

    pub fn ink_paths_near(
        &self,
        owners: Option<&[u32]>,
        capitals: &BTreeMap<u32, u32>,
    ) -> Vec<crate::map::InkPath> {
        self.label_layout(owners, capitals).paths
    }

    pub fn label_layout(
        &self,
        owners: Option<&[u32]>,
        capitals: &BTreeMap<u32, u32>,
    ) -> crate::map::InkLayout {
        self.map.letter_paths(owners, capitals, |id, region| {
            let text = if owners.is_some() {
                let tag = self
                    .timeline
                    .tags
                    .get(id as usize)
                    .map(String::as_str)
                    .unwrap_or("");
                let regional = region.and_then(|key| {
                    let adjective = self
                        .names
                        .get(&format!("{tag}_ADJ"))
                        .filter(|s| !s.is_empty())?;
                    let place = self
                        .names
                        .get(&format!("{key}_name"))
                        .or_else(|| self.names.get(key))
                        .filter(|s| !s.is_empty())?;
                    Some(format!("{adjective} {place}"))
                });
                regional.unwrap_or_else(|| {
                    self.names
                        .get(tag)
                        .cloned()
                        .unwrap_or_else(|| tag.to_owned())
                })
            } else {
                self.province_name(id)
            };
            let aspect = text
                .chars()
                .map(|c| match c {
                    'i' | 'l' | 'I' | ' ' => 0.47,
                    'm' | 'w' | 'M' | 'W' => 1.24,
                    _ => 0.88,
                })
                .sum();
            (text, aspect)
        })
    }

    fn province_name(&self, id: u32) -> String {
        self.names
            .get(&format!("PROV{id}"))
            .cloned()
            .or_else(|| self.map.definition_name(id).map(str::to_owned))
            .unwrap_or_else(|| format!("#{id}"))
    }
}

/// 书签日期上生效的原住民、待解锁商品和常驻省份修正，仅供展示。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ColonyHistory {
    /// 原版脚本以百人为单位；界面人数是此值乘一百。
    pub native_size: Option<u32>,
    pub native_aggressiveness: Option<u32>,
    pub native_ferocity: Option<u32>,
    pub latent_trade_goods: Vec<String>,
    is_city: Option<bool>,
    modifiers: BTreeSet<String>,
}

#[derive(Debug, Clone)]
pub struct OpeningWorld {
    province_projects: BTreeMap<u32, Vec<(String, u32)>>,
    colony_histories: BTreeMap<u32, ColonyHistory>,
    capital_history: history::CapitalHistory,
    geography: std::sync::Arc<ScenarioGeography>,
    opening_date: GameDate,
    state: World,
    // 内容中的国家颜色单独保存，核心状态不依赖任何绘图接口。
    country_colors: BTreeMap<String, [u8; 3]>,
    country_history_conflicts: BTreeSet<String>,
    country_presentations: BTreeMap<String, CountryPresentation>,
    country_rank_names: BTreeMap<String, String>,
    religion_icons: BTreeMap<String, u32>,
    /// 顾问池。没有在职顾问，右栏不画。
    advisors: history::AdvisorBook,
    national_ideas: BTreeMap<String, ideas::NationalIdeas>,
    /// `common/technology.txt` 里 `groups` 的书写顺序。
    technology_groups: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct CountrySummary {
    pub provinces: usize,
    /// 有领土省份缺少发展度时，合计也保持未知。
    pub development: Option<u64>,
    /// 本国已映射省份的要塞等级之和。只给选国家右栏显示，不进入围城或经济。
    pub fort_level: u32,
}

impl OpeningWorld {
    pub fn load(game_dir: impl AsRef<Path>) -> Result<Self, Error> {
        let stack = ContentStack::single_base(game_dir.as_ref().to_path_buf());
        Self::load_from_stack(&stack)
    }

    pub fn load_from_stack(stack: &ContentStack) -> Result<Self, Error> {
        Self::load_with_terrain(stack, START_DATE, None).map(|(world, _)| world)
    }

    /// 从指定目录读取该历史日期的世界。
    pub fn load_at(game_dir: impl AsRef<Path>, date: &str) -> Result<Self, Error> {
        Self::load_with_terrain(
            &ContentStack::single_base(game_dir.as_ref().to_path_buf()),
            date,
            None,
        )
        .map(|(world, _)| world)
    }

    /// 按内容栈和日期组装世界，同时移交已解码的地表索引图；提供缓存目录时复用静态省份接壤表。
    pub fn load_with_terrain(
        stack: &ContentStack,
        date: &str,
        cache_dir: Option<&Path>,
    ) -> Result<(Self, TerrainLayers), Error> {
        let content = ContentRoot::from_stack(stack.clone());
        let mut map = ProvinceMap::load_cached(stack, cache_dir)?;
        let mut provinces = map
            .defined_province_ids()
            .iter()
            .map(|&id| (id, Province::new(ProvinceKind::Land)))
            .collect();
        let (regions, attributes) = geography::apply(&content, &mut provinces)?;
        map.regions = regions;
        let mut water =
            vec![false; map.defined_province_ids().last().copied().unwrap_or(0) as usize + 1];
        for (&id, province) in &provinces {
            water[id as usize] = matches!(province.kind, ProvinceKind::Sea | ProvinceKind::Lake);
        }
        map.prepare_ink_straits(water);
        let mut wasteland_neighbors = BTreeMap::<u32, Vec<u32>>::new();
        for &(a, b) in map.contacts() {
            for (w, land) in [(a, b), (b, a)] {
                if provinces
                    .get(&w)
                    .is_some_and(|p| p.kind == ProvinceKind::Wasteland)
                    && provinces
                        .get(&land)
                        .is_some_and(|p| p.kind == ProvinceKind::Land)
                {
                    wasteland_neighbors.entry(w).or_default().push(land);
                }
            }
        }
        let (names, (country_defs, units), files, read_status, mut layers) =
            std::thread::scope(|scope| {
                let definitions = scope.spawn(|| countries::load(&content));
                let history = scope.spawn(|| {
                    let paths = content.text_files("history/provinces")?;
                    let mut files = Vec::with_capacity(paths.len());
                    let status = paths.into_iter().try_for_each(|path| {
                        files.push(content.read(path)?);
                        Ok::<_, Error>(())
                    });
                    Ok::<_, Error>((files, status))
                });
                let names = scope.spawn(|| load_localisation_from_stack(stack));
                let layers = terrain::apply(&content, &map, &mut provinces)?;
                let names = names.join().expect("localisation worker")?.values;
                let definitions = definitions.join().expect("country definitions worker")?;
                let (files, status) = history.join().expect("province files worker")?;
                Ok::<_, Error>((names, definitions, files, status, layers))
            })?;
        let (timeline, parsed) = history::PoliticalTimeline::read(
            &files,
            &country_defs.colors,
            map.defined_province_ids().last().copied().unwrap_or(0),
            read_status,
        )?;
        let world = Self::assemble(
            stack,
            std::sync::Arc::new(ScenarioGeography {
                province_view: province_view::Catalog::load(&content, stack, attributes)?,
                colonial_goods: colonial_goods::Catalog::load(&content, &map)?,
                river_edges: std::mem::take(&mut layers.river_edges),
                inland_seas: std::mem::take(&mut layers.inland_seas),
                terrain_names: std::mem::take(&mut layers.names),
                map,
                provinces,
                names,
                timeline,
                wasteland_neighbors,
                country_defs,
            }),
            date,
            Some(&parsed),
            Some(units),
        )?;
        Ok((world, layers))
    }

    /// 同一安装的书签共享地表、地理类型、省份编号与本地化文本。
    pub fn shared_geography(&self) -> std::sync::Arc<ScenarioGeography> {
        self.geography.clone()
    }

    pub fn from_geography(
        stack: &ContentStack,
        geography: std::sync::Arc<ScenarioGeography>,
        date: &str,
    ) -> Result<Self, Error> {
        Self::assemble(stack, geography, date, None, None)
    }

    fn assemble(
        stack: &ContentStack,
        geography: std::sync::Arc<ScenarioGeography>,
        date: &str,
        prepared: Option<&[history::ParsedProvince<'_>]>,
        units: Option<Result<countries::HistoricalUnits, Error>>,
    ) -> Result<Self, Error> {
        let at = Date::parse(date).map_err(|_| Error::invalid("opening date", date))?;
        let opening_date = GameDate::new(at.year(), at.month(), at.day())
            .ok_or_else(|| Error::invalid("opening date", date))?;
        if at < Date::from_ymd(1444, 11, 11) || at >= Date::from_ymd(1821, 1, 2) {
            return Err(Error::invalid("opening date", date));
        }
        let content = ContentRoot::from_stack(stack.clone());
        let map = &geography.map;
        let mut countries = geography.country_defs.clone();
        let (
            buildings,
            mut construction_rules,
            monument_garrisons,
            country_history,
            religions,
            advisors,
        ) = std::thread::scope(|scope| {
            let buildings = scope.spawn(|| {
                let mut rules = buildings::slot_rules(&content)?;
                let definitions = buildings::load(&content, &mut rules)?;
                Ok::<_, Error>((definitions, rules))
            });
            let monuments = scope.spawn(|| great_projects::load(&content, at));
            let people =
                scope.spawn(|| (religions::load(&content), history::load_advisors(&content)));
            let histories = history::apply_countries(&content, at, &mut countries.states);
            let (definitions, rules) = buildings.join().expect("buildings worker")?;
            let (religions, advisors) = people.join().expect("religion and advisor worker");
            Ok::<_, Error>((
                definitions,
                rules,
                monuments.join().expect("great projects worker")?,
                histories?,
                religions?,
                advisors,
            ))
        })?;
        let mut provinces = geography.provinces.clone();
        let (national_ideas, idea_rules) = ideas::load(
            &content,
            &countries.states,
            &country_history,
            &geography.province_view.cultures,
        )?;
        let country_rank_names = government_names::load(
            &content,
            &countries.states,
            &country_history,
            &geography.province_view.cultures,
        )?;
        let country_history_conflicts = country_history.conflicts;
        let mut country_presentations = country_history.presentations;
        let diplomacy = diplomacy::apply(
            &content,
            at,
            &countries.states,
            &mut country_presentations,
            &geography.names,
        )?;
        let histories = history::apply_provinces(
            &content,
            prepared,
            at,
            &countries.colors,
            &mut provinces,
            &buildings,
        )?;
        // 已绘制的陆地必须有历史文件；缺失内容不能被误当成未殖民省份。
        for id in map.mapped_province_ids() {
            if provinces
                .get(id)
                .is_some_and(|province| province.kind == ProvinceKind::Land)
                && !histories.loaded.contains(id)
            {
                return Err(Error::invalid(
                    content.path().join("history/provinces"),
                    format!("mapped land province {id} has no history"),
                ));
            }
        }
        // 旧档没有分国配置，统一兵种仍取法国历史，只填 MilitaryRules。各国开局不读它。
        let historical = units.unwrap_or_else(|| countries::all_historical_units(&content))?;
        let (legacy_group, legacy_units) = france_legacy(&country_history.groups, &historical)?;
        let military_rules = military::load(&content, &legacy_group, legacy_units)?;
        let opening_military = combat::OpeningMilitary::load(&content)?;
        let tech_tables = technologies::load(&content, at.year())?;
        for building in buildings.values() {
            if building.constructible
                && let Some(unlock) = tech_tables.building_unlock(&building.id)
            {
                construction_rules
                    .technology_requirements
                    .insert(building.id.clone(), unlock);
            }
            let mut predecessor = building.replaces.as_deref();
            for _ in 0..buildings.len() {
                let Some(previous) = predecessor.and_then(|id| buildings.get(id)) else {
                    break;
                };
                if previous.constructible {
                    if let Some(unlock) = tech_tables.building_unlock(&building.id) {
                        construction_rules
                            .upgrades
                            .insert(building.id.clone(), unlock);
                    }
                    break;
                }
                predecessor = previous.replaces.as_deref();
            }
        }
        let advisors = advisors?;
        let technology_military = assign_opening_military(
            &opening_military,
            &tech_tables,
            &country_history.groups,
            &historical,
            &provinces,
            &mut countries.states,
        )?;
        let mut economy_rules = economy::load(&content)?;
        economy::load_country_income(
            &mut economy_rules,
            &content,
            &countries.states,
            &country_presentations,
            &national_ideas,
            &religions.income,
        )?;
        let technology_groups = tech_tables.group_order().to_vec();
        let mut technology_rules = tech_tables.into_rules(&content)?;
        technology_rules.military = technology_military;
        technology_rules.unit_models = opening_military.unit_models();
        let mut naval_rules = naval::load(&content, map, &provinces)?;
        naval_rules.inland_seas.clone_from(&geography.inland_seas);
        let connections = navigation::connections(map, &provinces);
        let mut state = World::with_garrison_monuments(
            countries.states.into_values(),
            provinces,
            map.mapped_province_ids().iter().copied(),
            buildings.into_values(),
            military_rules,
            connections,
            monument_garrisons.garrisons,
        )
        .map_err(|error| Error::invalid(content.path(), error.to_string()))?
        .with_naval_rules(naval_rules)
        .with_river_edges(geography.river_edges.clone())
        .with_economy_rules(economy_rules)
        .with_trade_graph(trade::load(&content)?)
        .with_technology_rules(technology_rules)
        .with_idea_rules(idea_rules)
        .with_religion_rules(religions.rules)
        .with_culture_groups(geography.province_view.cultures.clone())
        .with_construction_rules(construction_rules)
        .with_diplomacy(diplomacy)
        .with_province_regions(map.regions.province_regions())
        .with_visibility_geography(
            map.contacts().iter().copied(),
            histories.discoveries,
            &geography.province_view.geography.mainland_seeds,
        );
        if let Some(speed) = diplomacy::diplomat_speed(&content)? {
            state = state.with_diplomat_travel(
                map.summary().width,
                map.mapped_province_ids()
                    .iter()
                    .filter_map(|&id| map.province_anchor(id).map(|position| (id, position)))
                    .collect(),
                speed,
            );
        }
        // 1444 的国家历史没有 army 编制。规模只读取 defines 的 STARTING_ARMY_SIZE；
        // 叛军威胁没有对应状态，因此不使用 STARTING_ARMY_SIZE_REBEL_THREAT。
        state.spawn_starting_armies();
        Ok(Self {
            province_projects: monument_garrisons.sites,
            colony_histories: histories.colonies,
            capital_history: country_history.capitals,
            opening_date,
            geography,
            state,
            country_colors: countries.colors,
            country_history_conflicts,
            country_presentations,
            country_rank_names,
            religion_icons: religions.icons,
            advisors,
            national_ideas,
            technology_groups,
        })
    }

    /// 按省 ID 填充当日所有者、底色和占领色；首项为地图背景，国家编号顺序同国家定义。
    pub fn political_preview(
        &self,
        date: &str,
    ) -> Result<(Vec<u32>, Vec<ProvincePigments>), Error> {
        let at = Date::parse(date).map_err(|_| Error::invalid("opening date", date))?;
        let n = self
            .map()
            .defined_province_ids()
            .last()
            .copied()
            .unwrap_or(0) as usize
            + 1;
        let mut owners = vec![0; n];
        let mut colors = vec![province_pigments(None, [0; 3], None); n];
        for (&id, p) in &self.geography.provinces {
            let (owner, land, occupation) = self.geography.timeline.sample(id as usize, at);
            owners[id as usize] = owner;
            colors[id as usize] = province_pigments(Some(p.kind), land, occupation);
        }
        Ok((owners, colors))
    }

    /// 根据相邻陆地的真实所有者返回荒地的显示归属。无主陆地参与分母，海和湖不投票。
    pub fn wasteland_fills<T: Copy + Ord>(
        &self,
        owner: impl Fn(u32) -> Option<T>,
    ) -> Vec<(u32, T)> {
        self.geography
            .wasteland_neighbors
            .iter()
            .filter_map(|(&id, land)| strict_majority(land, &owner).map(|tag| (id, tag)))
            .collect()
    }

    /// 从当日国家历史取首都；多份历史只采用该日一致的省号。
    pub fn label_capitals(&self, date: &str, owners: &[u32]) -> BTreeMap<u32, u32> {
        let Ok(at) = Date::parse(date) else {
            return BTreeMap::new();
        };
        self.geography
            .timeline
            .tags
            .iter()
            .enumerate()
            .filter_map(|(id, tag)| {
                let mut files = self.capital_history.get(tag)?.iter().map(|seats| {
                    let end = seats.partition_point(|(day, _)| day.is_none_or(|day| day <= at));
                    end.checked_sub(1).map(|i| seats[i].1)
                });
                let seat = files.next()??;
                (owners.get(seat as usize) == Some(&(id as u32))
                    && files.all(|other| other == Some(seat)))
                .then_some((id as u32, seat))
            })
            .collect()
    }

    pub fn historical_tag(&self, render_id: u32) -> &str {
        self.geography
            .timeline
            .tags
            .get(render_id as usize)
            .map_or("", String::as_str)
    }

    pub fn map(&self) -> &ProvinceMap {
        &self.geography.map
    }

    pub fn state(&self) -> &World {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut World {
        &mut self.state
    }

    pub fn country_presentation(&self, tag: &str) -> Option<&CountryPresentation> {
        self.country_presentations.get(tag)
    }

    pub fn country_rank_name(&self, tag: &str) -> Option<&str> {
        self.loaded_text(self.country_rank_names.get(tag)?)
    }

    pub fn start_date(&self) -> GameDate {
        self.opening_date
    }

    /// GFX_icon_religion 的帧号，从 1 起。对照来自 common/religions。
    pub fn stored_advisors(&self) -> usize {
        self.advisors.stored()
    }

    pub fn national_idea_group(&self, tag: &str) -> Option<&str> {
        self.national_ideas.get(tag).map(|ideas| ideas.id.as_str())
    }

    pub fn national_idea_effect_lines(&self, tag: &str) -> Vec<Vec<String>> {
        self.national_idea_effects(tag)
            .into_iter()
            .map(|idea| {
                idea.into_iter()
                    .map(|effect| format!("{}: {}", effect.name, effect.value))
                    .collect()
            })
            .collect()
    }

    /// 按理念顺序返回修正名称、带单位的数值和利弊方向（1、0、-1）。
    pub fn national_idea_effects(&self, tag: &str) -> Vec<Vec<NationalIdeaEffect>> {
        let Some(group) = self.national_ideas.get(tag) else {
            return Vec::new();
        };
        group
            .ideas
            .iter()
            .map(|idea| {
                idea.modifiers
                    .iter()
                    .map(|modifier| NationalIdeaEffect {
                        name: self.modifier_name(&modifier.key),
                        value: modifier.value_text(),
                        benefit: modifier.benefit(),
                        supported: modifier.supported().is_some(),
                    })
                    .collect()
            })
            .collect()
    }

    fn modifier_name(&self, key: &str) -> String {
        let upper = key.to_uppercase();
        for candidate in [format!("MODIFIER_{upper}"), key.to_owned(), upper] {
            let name = self.display_name(&candidate);
            if name != candidate {
                return name;
            }
        }
        key.replace('_', " ")
    }

    pub fn national_idea_icons(&self, tag: &str) -> Vec<&str> {
        self.national_ideas
            .get(tag)
            .map(|ideas| ideas.ideas.iter().map(|idea| idea.icon.as_str()).collect())
            .unwrap_or_default()
    }

    pub fn national_idea_ids(&self, tag: &str) -> Vec<&str> {
        self.national_ideas
            .get(tag)
            .map(|ideas| ideas.ideas.iter().map(|idea| idea.id.as_str()).collect())
            .unwrap_or_default()
    }

    pub fn province_landscape(&self, id: u32) -> (Option<&str>, Option<&str>, Option<&str>) {
        let (area, region) = self.map().regions.province_keys(id);
        (
            self.geography.terrain_names.get(&id).map(String::as_str),
            area,
            region,
        )
    }

    /// 按省份编号查所属地区的全部省份；无地区时返回空列表。
    pub fn area_members(&self, id: u32) -> &[u32] {
        self.map().regions.area_members(id)
    }

    /// 从当前内容栈的商品键取得原版图集帧号；未定义商品没有图标。
    pub fn trade_good_frame(&self, key: &str) -> Option<u32> {
        self.geography.colonial_goods.frames.get(key).copied()
    }

    /// 返回未指定殖民者时编号 `id` 的候选商品及百分比，按概率从高到低排列。
    pub fn colonial_trade_good_chances(&self, id: u32) -> Vec<(&str, f64)> {
        self.geography.colonial_goods.chances(self, id)
    }

    pub fn province_projects(&self, id: u32) -> &[(String, u32)] {
        self.province_projects
            .get(&id)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// 指定编号的殖民史；未写过相关字段时返回 None。
    pub fn colony_history(&self, id: u32) -> Option<&ColonyHistory> {
        self.colony_histories.get(&id)
    }

    /// 未殖民陆地返回 Some(false)，已归属但历史明示尚未建成的殖民地返回 Some(true)。
    /// 已建成的国土、非陆地和无效编号返回 None。
    pub fn colony_status(&self, id: u32) -> Option<bool> {
        let province = self.state.province(id)?;
        if province.kind != ProvinceKind::Land {
            return None;
        }
        if province.owner.is_none() {
            return Some(false);
        }
        self.colony_history(id)
            .is_some_and(|history| history.is_city == Some(false))
            .then_some(true)
    }

    /// 指定省份所属的原版殖民区域键；区域外没有键。
    pub fn colonial_region(&self, id: u32) -> Option<&str> {
        self.geography
            .province_view
            .colonial_regions
            .get(&id)
            .map(String::as_str)
    }

    /// 指定省份所属的原版大陆键；未列入大陆脚本时没有键。
    pub fn province_continent(&self, id: u32) -> Option<&str> {
        self.geography
            .province_view
            .geography
            .continents
            .get(&id)
            .map(String::as_str)
    }

    /// 指定省份的常驻修正和地理气候；每项附带原版图标基名（若定义了 picture）。
    pub fn colony_modifiers(&self, id: u32) -> impl Iterator<Item = (&str, Option<&str>)> {
        let catalog = &self.geography.province_view;
        self.colony_history(id)
            .into_iter()
            .flat_map(|history| &history.modifiers)
            .chain(catalog.geography.climates.get(&id))
            .map(|key| {
                (
                    key.as_str(),
                    catalog.modifier_pictures.get(key).map(String::as_str),
                )
            })
    }

    pub fn religion_icon(&self, religion: &str) -> Option<u32> {
        self.religion_icons.get(religion).copied()
    }

    pub fn display_name(&self, key: &str) -> String {
        self.geography
            .names
            .get(key)
            .cloned()
            .unwrap_or_else(|| key.to_owned())
    }

    /// 已载入的英文界面文本。没有这个键就空着，不退回键名本身。
    pub fn loaded_text(&self, key: &str) -> Option<&str> {
        self.geography.names.get(key).map(String::as_str)
    }

    /// 选国家外交名单。关系名来自已载入的英文，后面是对方国名。
    pub fn diplomacy_lines(&self, tag: &str) -> Vec<String> {
        let Some(presentation) = self.country_presentations.get(tag) else {
            return Vec::new();
        };
        presentation
            .diplomacy
            .iter()
            .filter_map(|tie| {
                let label = self.loaded_text(&tie.label)?;
                Some(format!("{label} {}", self.display_name(&tie.other)))
            })
            .collect()
    }

    /// 科技组图标帧，按 `groups` 书写顺序从 1 起。
    pub fn technology_group_frame(&self, group: &str) -> Option<u32> {
        self.technology_groups
            .iter()
            .position(|name| name == group)
            .and_then(|index| u32::try_from(index + 1).ok())
    }

    pub fn building_name(&self, id: &str) -> String {
        self.geography
            .names
            .get(&format!("building_{id}"))
            .cloned()
            .unwrap_or_else(|| id.to_owned())
    }

    /// 根据当前拥有者查询省名；无专名时使用该省的本地化名称。
    pub fn province_name(&self, id: u32) -> String {
        self.state
            .province_owner(id)
            .and_then(|owner| self.geography.province_view.name(owner, id))
            .map(str::to_owned)
            .unwrap_or_else(|| self.geography.province_name(id))
    }

    /// 返回指定国家政体在州窗口中使用的帕夏、耶尼切里入口；无对应改革时两者都隐藏。
    pub fn state_view_actions(&self, tag: &str) -> (bool, bool) {
        self.country_presentation(tag).map_or((false, false), |p| {
            self.geography.province_view.actions(&p.government_reforms)
        })
    }

    pub fn country_color(&self, tag: &str) -> Option<[u8; 3]> {
        self.country_colors.get(tag).copied()
    }

    pub fn country_history_has_conflicts(&self, tag: &str) -> bool {
        self.country_history_conflicts.contains(tag)
    }

    /// 只汇总地图上实际存在的本国省份，排除废弃定义和仅有控制权的省份。
    pub fn country_summary(&self, tag: &str) -> Option<CountrySummary> {
        self.state.country(tag)?;
        let mut summary = CountrySummary {
            provinces: 0,
            development: Some(0),
            fort_level: 0,
        };
        for id in self.geography.map.mapped_province_ids() {
            let province = self.state.province(*id).expect("mapped province");
            if province.owner.as_deref() == Some(tag) {
                summary.provinces += 1;
                summary.development = summary
                    .development
                    .and_then(|total| province.development.total().map(|value| total + value));
                summary.fort_level = summary
                    .fort_level
                    .saturating_add(self.state.province_fort_level(*id));
            }
        }
        Some(summary)
    }

    /// 只统计开局持有省份的国家；注册但尚未出现的国家不计入此数。
    pub fn landed_country_count(&self) -> usize {
        self.map()
            .mapped_province_ids()
            .iter()
            .filter_map(|id| self.state.province_owner(*id))
            .map(Country::tag)
            .collect::<BTreeSet<_>>()
            .len()
    }

    /// 返回省份的政治底色及占领条纹色。只有陆地被另一个国家控制时才绘制条纹。
    pub fn province_colors(&self, id: u32) -> ProvincePigments {
        let Some(province) = self.state.province(id) else {
            return province_pigments(None, [0; 3], None);
        };
        let color = |tag| self.country_color(tag).unwrap_or([170, 164, 145]);
        let owner = province.owner.as_deref();
        let occupation = province
            .controller
            .as_deref()
            .filter(|&tag| owner.is_some() && Some(tag) != owner)
            .map(color);
        province_pigments(
            Some(province.kind),
            owner.map_or([170, 164, 145], color),
            occupation,
        )
    }
}

fn province_pigments(
    kind: Option<ProvinceKind>,
    land: [u8; 3],
    occupation: Option<[u8; 3]>,
) -> ProvincePigments {
    match kind {
        None => [[15, 20, 26, 255], [0; 4]],
        Some(ProvinceKind::Sea) => [[48, 78, 108, 0], [0; 4]],
        Some(ProvinceKind::Lake) => [[63, 98, 130, 0], [0; 4]],
        Some(ProvinceKind::Wasteland) => [[83, 80, 72, 254], [0; 4]],
        Some(ProvinceKind::Land) => [
            [land[0], land[1], land[2], 255],
            occupation.map_or([0; 4], |[r, g, b]| [r, g, b, 255]),
        ],
    }
}

fn strict_majority<T: Copy + Ord>(land: &[u32], owner: impl Fn(u32) -> Option<T>) -> Option<T> {
    let mut votes = BTreeMap::<T, usize>::new();
    for &id in land {
        if let Some(tag) = owner(id) {
            let count = votes.entry(tag).or_default();
            *count += 1;
            if *count > land.len() / 2 {
                return Some(tag);
            }
        }
    }
    None
}

/// 只给旧档保留的统一兵种。新开局的国家各自使用自己的科技组和兵种组。
fn france_legacy<'a>(
    groups: &'a BTreeMap<String, history::CountryGroups>,
    historical: &'a BTreeMap<String, Vec<String>>,
) -> Result<(String, &'a [String]), Error> {
    let origin = groups.get("FRA").ok_or_else(|| {
        Error::invalid(
            Path::new("history/countries"),
            "legacy military snapshot requires FRA history",
        )
    })?;
    let group = origin
        .unit_type
        .clone()
        .or_else(|| origin.technology_group.clone())
        .ok_or_else(|| {
            Error::invalid(
                Path::new("history/countries"),
                "legacy military snapshot requires FRA unit group",
            )
        })?;
    Ok((
        group,
        historical.get("FRA").map(Vec::as_slice).unwrap_or(&[]),
    ))
}

type MilitaryTechProfile = std::sync::Arc<[Option<augustus_core::CountryMilitary>]>;
type MilitaryTechProfiles = BTreeMap<String, MilitaryTechProfile>;

fn assign_opening_military(
    military: &combat::OpeningMilitary,
    technologies: &technologies::TechTables,
    groups: &BTreeMap<String, history::CountryGroups>,
    historical: &BTreeMap<String, Vec<String>>,
    provinces: &BTreeMap<u32, Province>,
    countries: &mut BTreeMap<String, Country>,
) -> Result<MilitaryTechProfiles, Error> {
    let mut profiles = BTreeMap::new();
    let mut cache: BTreeMap<_, MilitaryTechProfile> = BTreeMap::new();
    let landed: BTreeSet<String> = provinces
        .values()
        .filter(|province| province.kind == ProvinceKind::Land)
        .filter_map(|province| province.owner.clone())
        .collect();
    for (tag, country) in countries.iter_mut() {
        let Some(origin) = groups.get(tag) else {
            if landed.contains(tag) {
                return Err(Error::invalid(
                    Path::new("history/countries"),
                    format!("{tag} has land but no technology_group"),
                ));
            }
            continue;
        };
        let Some(technology_group) = origin.technology_group.clone() else {
            if landed.contains(tag) {
                return Err(Error::invalid(
                    Path::new("history/countries"),
                    format!("{tag} has land but no technology_group"),
                ));
            }
            continue;
        };
        let unit_group = origin
            .unit_type
            .clone()
            .unwrap_or_else(|| technology_group.clone());
        let units = historical.get(tag).map(Vec::as_slice).unwrap_or(&[]);
        let [adm, dip, mil] = technologies.levels(&technology_group)?;
        let key = (
            technology_group.clone(),
            unit_group.clone(),
            units.to_vec(),
            mil,
        );
        let profile = match cache.entry(key) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.get().clone(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let mut levels = vec![None; mil as usize];
                let mut preferred = units.to_vec();
                for level in mil..technologies.military_level_count() as u32 {
                    let resolved =
                        military.resolve(tag, &technology_group, &unit_group, &preferred, level)?;
                    // Research updates country-wide values and fills empty unit slots.
                    // Already selected models continue to be recruited until C02 adds selection.
                    for kind in augustus_core::UnitKind::ALL {
                        let name = resolved.unit_name(kind);
                        if !name.is_empty() && preferred.last().is_none_or(|last| last != name) {
                            preferred.retain(|unit| unit != name);
                            preferred.push(name.to_owned());
                        }
                    }
                    levels.push(Some(resolved));
                }
                entry.insert(levels.into()).clone()
            }
        };
        let resolved = profile[mil as usize]
            .clone()
            .expect("opening military level");
        profiles.insert(tag.clone(), profile);
        country.adm_tech = Some(adm);
        country.dip_tech = Some(dip);
        country.mil_tech = Some(resolved.level);
        country.military = Some(resolved);
    }
    Ok(profiles)
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, time::Duration};

    use augustus_core::{
        GameDate, GameSpeed, Money, ProvinceKind, REGIMENT_STRENGTH, SavedGame, Simulation,
        UnitKind, World,
    };

    use super::{ContentStack, OpeningWorld};

    #[test]
    #[ignore = "需要本机 EU4 目录，设置 AUGUSTUS_EU4_DIR"]
    fn vanilla_1444_fog_tracks_discoveries_and_real_army_arrivals() {
        let dir = std::env::var("AUGUSTUS_EU4_DIR").expect("设置 AUGUSTUS_EU4_DIR");
        let opening = OpeningWorld::load(dir).unwrap();
        let date = opening.start_date();
        let mut state = opening.state().clone();
        assert!(state.player_visibility().is_empty());
        let mut diplomacy = state.diplomacy().clone();
        diplomacy.grant_military_access("FRA", "BUR");
        state = state.with_diplomacy(diplomacy);
        state.track_player_visibility(Some("FRA"));
        let initial = state.player_visibility();
        for (id, expected) in [(183, 2), (236, 1), (1272, 1), (852, 0)] {
            assert_eq!(initial[id], expected, "{id}");
        }
        let coastal_sea = opening
            .map()
            .contacts()
            .iter()
            .flat_map(|&(a, b)| [(a, b), (b, a)])
            .find_map(|(land, sea)| {
                (state.province_owner(land).is_some_and(|c| c.tag() == "FRA")
                    && state
                        .province(sea)
                        .is_some_and(|p| p.kind == ProvinceKind::Sea))
                .then_some(sea)
            })
            .expect("法国拥有与海区接壤的省");
        assert_eq!(initial[coastal_sea as usize], 2);
        let (army, home, target, revealed, days) = opening
            .map()
            .contacts()
            .iter()
            .flat_map(|&(a, b)| [(a, b), (b, a)])
            .filter(|&(target, revealed)| {
                state
                    .province_owner(target)
                    .is_some_and(|c| c.tag() == "BUR")
                    && initial[revealed as usize] != 2
            })
            .find_map(|(target, revealed)| {
                state
                    .armies()
                    .values()
                    .filter(|army| army.country == "FRA")
                    .find_map(|army| {
                        let route = state.quote_movement("FRA", army.id(), target, date).ok()?;
                        Some((
                            army.id(),
                            army.province,
                            target,
                            revealed,
                            route.days_remaining(date),
                        ))
                    })
            })
            .expect("军队可到达边境外并获得新视野");

        state.move_army("FRA", army, target, date).unwrap();
        assert_ne!(state.player_visibility()[revealed as usize], 2);
        let mut simulation = Simulation::new(date);
        simulation.advance_days(&mut state, days, None);
        assert_eq!(state.armies()[&army].province, target);
        assert_eq!(state.player_visibility()[revealed as usize], 2);
        let date = simulation.clock().date();
        let route = state.quote_movement("FRA", army, home, date).unwrap();
        state.move_army("FRA", army, home, date).unwrap();
        simulation.advance_days(&mut state, route.days_remaining(date), None);
        assert_eq!(state.player_visibility()[revealed as usize], 1);
        let save = SavedGame::capture(&state, &simulation, "FRA");
        let restored = serde_json::from_slice::<SavedGame>(&serde_json::to_vec(&save).unwrap())
            .unwrap()
            .restore(opening.state())
            .unwrap();
        assert_eq!(
            restored.world.player_visibility(),
            state.player_visibility()
        );
        println!(
            "France: Paris=2, London=1, English Channel=1, coastal sea {coastal_sea}=2, Mexico=0; army {army} marched {home}->{target}, revealing {revealed}; returned and kept it explored."
        );
    }

    #[test]
    fn vanilla_1444_diplomacy_keeps_core_treaties_and_lobby_relations() {
        let Ok(dir) = std::env::var("AUGUSTUS_EU4_DIR") else {
            return;
        };
        let opening = OpeningWorld::load(dir).unwrap();
        let state = opening.state();
        assert!(state.diplomacy().allied("ENG", "POR"));
        for subject in ["ORL", "AMG", "AUV", "FOI", "BOU"] {
            let relation = state.diplomacy().subject(subject).unwrap();
            assert_eq!(relation.overlord, "FRA");
            assert_eq!(relation.kind, augustus_core::SubjectKind::Vassal);
        }
        assert_eq!(state.diplomacy().subject("LOI").unwrap().overlord, "SCO");
        // The 1444 Auld Alliance is encoded as a French guarantee in vanilla.
        assert!(!state.diplomacy().allied("FRA", "SCO"));
        assert!(
            opening
                .diplomacy_lines("FRA")
                .iter()
                .any(|line| line == "Guaranteeing Scotland")
        );
        assert!(state.opinion_milli("TUR", "MAM").unwrap() < 25_000);
    }

    #[test]
    fn wasteland_requires_more_than_half_including_unowned_land() {
        let land = [1, 2, 3, 4, 5];
        assert_eq!(
            super::strict_majority(&land, |id| (id < 4).then_some("MOR")),
            Some("MOR")
        );
        assert_eq!(
            super::strict_majority(&land[..4], |id| (id < 3).then_some("MOR")),
            None
        );
        assert_eq!(
            super::strict_majority(&land, |id| [
                Some("ARA"),
                Some("ARA"),
                Some("FRA"),
                Some("NAV"),
                None
            ][id as usize - 1]),
            None
        );
    }

    #[test]
    fn american_independence_bookmark_starts_with_landed_usa() {
        let Ok(dir) = std::env::var("AUGUSTUS_EU4_DIR") else {
            return;
        };
        let world = OpeningWorld::load_at(dir, "1776.7.4").unwrap();
        assert_eq!(world.start_date().to_string(), "1776.7.4");
        assert!(world.country_summary("USA").unwrap().provinces > 0);
        assert!(world.state().country("USA").unwrap().mil_tech.unwrap() > 20);
    }

    #[test]
    fn constantinople_replays_cores_at_1444_and_a_later_bookmark() {
        let Ok(dir) = std::env::var("AUGUSTUS_EU4_DIR") else {
            return;
        };
        let opening = OpeningWorld::load(&dir).unwrap();
        assert_eq!(
            opening.state().province(151).unwrap().cores,
            BTreeSet::from(["BYZ".into()])
        );
        let later = OpeningWorld::load_at(&dir, "1503.1.1").unwrap();
        assert_eq!(
            later.state().province(151).unwrap().cores,
            BTreeSet::from(["TUR".into()])
        );
    }

    #[test]
    fn vanilla_colonial_orinoco_delta_uses_history_and_geography() {
        let Ok(dir) = std::env::var("AUGUSTUS_EU4_DIR") else {
            return;
        };
        let opening = OpeningWorld::load(&dir).unwrap();
        let id = 2803;
        assert_eq!(opening.colony_status(id), Some(false));
        let colony = opening.colony_history(id).unwrap();
        assert_eq!(
            (
                colony.native_size,
                colony.native_aggressiveness,
                colony.native_ferocity
            ),
            (Some(15), Some(2), Some(1))
        );
        assert_eq!(opening.colonial_region(id), Some("colonial_colombia"));
        assert_eq!(opening.province_continent(id), Some("south_america"));
        assert!(opening.map().has_strait(id));
        assert!(
            opening
                .colony_modifiers(id)
                .any(|entry| entry == ("orinoco_estuary_modifier", Some("estuary_icon")))
        );
        assert!(
            opening
                .colony_modifiers(id)
                .any(|entry| entry == ("tropical", Some("climate_tropical")))
        );
        assert_eq!(opening.colony_status(151), None);
        for kind in [
            ProvinceKind::Sea,
            ProvinceKind::Lake,
            ProvinceKind::Wasteland,
        ] {
            let other = opening
                .map()
                .mapped_province_ids()
                .iter()
                .copied()
                .find(|&id| opening.state().province(id).unwrap().kind == kind)
                .unwrap();
            assert_eq!(opening.colony_status(other), None);
        }
        let stack = ContentStack::single_base(dir);
        let later =
            OpeningWorld::from_geography(&stack, opening.shared_geography(), "1595.12.21").unwrap();
        assert_eq!(
            later
                .state()
                .province_owner(id)
                .map(|country| country.tag()),
            Some("SPA")
        );
        assert_eq!(later.colony_status(id), None);
    }

    #[test]
    fn vanilla_country_income_modifiers_follow_tag_and_bookmark() {
        use augustus_core::ModifierKey::{
            GlobalTariffs, GlobalTaxModifier, ProductionEfficiency, TradeEfficiency, VassalIncome,
        };

        let Ok(dir) = std::env::var("AUGUSTUS_EU4_DIR") else {
            return;
        };
        let opening = OpeningWorld::load(&dir).expect("1444 开局");
        let state = opening.state();
        let rate = |tag, key| {
            state
                .country_modifier_breakdown(tag, key)
                .unwrap()
                .permille_total
        };
        assert_eq!(rate("TUR", GlobalTaxModifier), 0);
        assert_eq!(rate("TUR", ProductionEfficiency), 20);
        assert_eq!(rate("TUR", TradeEfficiency), 20);
        assert_eq!(rate("TUR", GlobalTariffs), 0);
        assert_eq!(rate("TUR", VassalIncome), 0);
        assert_eq!(state.vassal_tribute_rate("TUR"), Some(Money::new(10, 2)));
        assert_eq!(rate("FRA", VassalIncome), 200);
        assert_eq!(state.vassal_tribute_rate("FRA"), Some(Money::new(30, 2)));
        let later = OpeningWorld::load_at(&dir, "1480.1.1").expect("1480 开局");
        let state = later.state();
        assert_eq!(
            state
                .country_modifier_breakdown("TUR", ProductionEfficiency)
                .unwrap()
                .permille_total,
            40
        );
        assert_eq!(
            state
                .country_modifier_breakdown("TUR", TradeEfficiency)
                .unwrap()
                .permille_total,
            40
        );
    }

    #[test]
    fn opening_ottoman_tech_and_ruler_when_the_game_directory_is_set() {
        let Ok(dir) = std::env::var("AUGUSTUS_EU4_DIR") else {
            return;
        };
        let world = OpeningWorld::load(dir).expect("EU4 开局");
        let country = world.state().country("TUR").expect("TUR");
        assert_eq!(country.adm_tech, Some(3));
        assert_eq!(country.dip_tech, Some(3));
        assert_eq!(country.mil_tech, Some(3));
        let ruler = country.monarch.as_ref().expect("monarch");
        assert_eq!(ruler.name, "Mehmed II Fatih");
        assert_eq!((ruler.adm, ruler.dip, ruler.mil), (6, 4, 6));
        assert!(country.heir.is_none());
        assert!(world.stored_advisors() > 0);
        assert_eq!(world.national_idea_group("TUR"), Some("TUR_ideas"));
        assert_eq!(world.national_idea_icons("TUR").len(), 7);
        assert_eq!(world.display_name("TUR_ideas"), "Ottoman Ideas");
        assert_eq!(world.national_idea_group("LIT"), Some("LIT_ideas"));
        assert_eq!(world.national_idea_icons("LIT").len(), 7);
        assert_eq!(world.display_name("LIT_ideas"), "Lithuanian Ideas");
        assert_eq!(
            world.national_idea_group("AMG"),
            Some("french_culture_ideas")
        );
        for (tag, first) in [
            ("WAL", "cunning_diplomacy"),
            ("HAB", "imperial_ambitions"),
            ("STY", "imperial_ambitions"),
            ("FRA", "fra_taille"),
        ] {
            assert_eq!(
                world.national_idea_ids(tag).first().copied(),
                Some(first),
                "{tag}"
            );
        }
        assert_eq!(world.display_name("default_ideas"), "National Ideas");
        assert!(
            world
                .country_summary("AMG")
                .is_some_and(|summary| summary.provinces > 0)
        );
        assert_eq!(
            world.national_idea_ids("TUR").first().copied(),
            Some("millets")
        );
        assert_eq!(world.display_name("millets"), "Kanunnames");
        assert!(
            world
                .display_name("millets_desc")
                .starts_with("By establishing unique codes of law")
        );
        assert_eq!(world.display_name("TUR_ideas"), "Ottoman Ideas");
        let summary = world.country_summary("TUR").expect("TUR summary");
        assert_eq!(summary.provinces, 41);
        assert_eq!(summary.development, Some(320));
        assert_eq!(summary.fort_level, 12);
        assert_eq!(
            world
                .state()
                .country("TUR")
                .and_then(|country| country.military.as_ref())
                .map(|military| military.technology_group.as_str()),
            Some("ottoman")
        );
        assert_eq!(world.technology_group_frame("ottoman"), Some(3));
        assert_eq!(world.loaded_text("ottoman"), Some("Anatolian"));
        let presentation = world.country_presentation("TUR").expect("TUR presentation");
        assert_eq!(presentation.government.as_deref(), Some("monarchy"));
        assert_eq!(
            presentation.government_reforms,
            ["ottoman_government".to_owned()]
        );
        assert_eq!(
            world.loaded_text("ottoman_government"),
            Some("Ottoman Government")
        );
        assert_eq!(world.loaded_text("monarchy_name"), Some("Monarchy"));
        assert_eq!(
            world.diplomacy_lines("TUR"),
            [
                "Guaranteeing Ragusa".to_owned(),
                "Historical Rival Mamluks".to_owned(),
                "Historical Rival Byzantium".to_owned(),
                "Historical Rival Austria".to_owned(),
                "Historical Rival Timurids".to_owned(),
            ]
        );
        assert!(
            world
                .diplomacy_lines("ARL")
                .iter()
                .any(|line| line == "Alliance Gilan")
        );
        assert_eq!(
            world
                .national_idea_effect_lines("TUR")
                .first()
                .map(Vec::as_slice),
            Some(
                [
                    "Core-Creation Cost: -25%".to_owned(),
                    "Number of accepted Cultures: +1".to_owned(),
                ]
                .as_slice()
            )
        );
    }

    #[test]
    #[ignore = "需要本机 EU4 目录，设置 AUGUSTUS_EU4_DIR"]
    fn vanilla_opening_places_armies_on_owned_land() {
        let dir = std::env::var("AUGUSTUS_EU4_DIR").expect("设置 AUGUSTUS_EU4_DIR");
        let world = OpeningWorld::load(dir).expect("EU4 开局");
        let state = world.state();
        let combat = &state.military_rules().combat;
        assert_eq!(combat.tactics, Money::new(5, 1));
        assert_eq!(combat.infantry.fire_damage, Money::new(25, 2));
        assert_eq!(combat.infantry.shock_damage, Money::new(2, 1));
        assert_eq!(combat.cavalry.fire_damage, Money::ZERO);
        assert_eq!(combat.cavalry.shock_damage, Money::new(8, 1));
        assert_eq!(combat.max_morale, Money::from(2));
        // 法国历史名单在科技 1 选中 western_medieval_infantry 和 chevauchee。
        assert_eq!(combat.infantry.offensive_morale, 1);
        assert_eq!(combat.infantry.defensive_morale, 1);
        assert_eq!(combat.infantry.offensive_shock, 0);
        assert_eq!(combat.cavalry.offensive_shock, 1);
        assert_eq!(combat.cavalry.defensive_shock, 1);
        assert_eq!(combat.cavalry.defensive_morale, 0);
        assert_eq!(combat.width, 15);
        let fra = state.country_military("FRA").expect("法国有军事配置");
        assert_eq!(fra.level, 3);
        assert_eq!(fra.technology_group, "western");
        assert_eq!(fra.unit_group, "western");
        assert_eq!(fra.infantry_unit, "western_medieval_infantry");
        assert_eq!(fra.cavalry_unit, "chevauchee");
        assert_eq!(fra.width, 20);
        assert_eq!(fra.max_morale, Money::new(25, 1));
        assert_eq!(fra.tactics, Money::new(5, 1));
        assert_eq!(fra.infantry.fire_damage, Money::new(35, 2));
        assert_eq!(fra.infantry.shock_damage, Money::new(5, 1));
        assert_eq!(fra.cavalry.as_ref().unwrap().shock_damage, Money::from(1));
        assert_eq!(fra.infantry.offensive_morale, 1);
        assert_eq!(fra.infantry.offensive_shock, 0);
        let lit = state.country_military("LIT").expect("立陶宛有军事配置");
        assert_eq!(lit.level, 3);
        assert_eq!(lit.technology_group, "eastern");
        assert_eq!(lit.unit_group, "eastern");
        assert_eq!(lit.infantry_unit, "bardiche_infantry");
        assert_eq!(lit.cavalry_unit, "eastern_knights");
        assert_eq!(lit.width, fra.width);
        assert_eq!(lit.max_morale, fra.max_morale);
        assert_eq!(lit.infantry.offensive_shock, 0);
        assert_eq!(lit.cavalry.as_ref().unwrap().defensive_shock, 0);
        let azt = state.country_military("AZT").expect("阿兹特克有军事配置");
        assert_eq!(azt.level, 1);
        assert_eq!(azt.technology_group, "mesoamerican");
        assert_eq!(azt.unit_group, "mesoamerican");
        assert_eq!(azt.infantry_unit, "mesoamerican_spearmen");
        assert!(azt.cavalry.is_none());
        assert_eq!(azt.width, 15);
        assert_eq!(azt.max_morale, Money::from(2));
        assert_eq!(azt.infantry.fire_damage, Money::new(35, 2));
        assert_eq!(azt.infantry.shock_damage, Money::new(3, 1));
        assert_eq!(azt.infantry.offensive_shock, 1);
        let fraction = state.military_rules().starting_army_size;
        let owners: BTreeSet<_> = state
            .armies()
            .values()
            .map(|army| army.country.clone())
            .collect();
        assert_eq!(owners.len(), state.armies().len());
        for army in state.armies().values() {
            let province = state.province(army.province).expect("驻地存在");
            assert_eq!(province.kind, ProvinceKind::Land);
            assert_eq!(province.owner.as_deref(), Some(army.country.as_str()));
            let military = state
                .country_military(&army.country)
                .expect("有军队的国家有军事配置");
            assert!(army.regiments.iter().all(|regiment| {
                regiment.kind == UnitKind::Infantry
                    && regiment.strength == REGIMENT_STRENGTH
                    && regiment.unit == military.infantry_unit
                    && regiment.morale == military.morale_milli().unwrap()
            }));
            let limit = state.country_land_force_limit(&army.country).unwrap();
            let expected = (Money::from(limit) * fraction).floor();
            assert_eq!(Money::from(army.regiments.len() as u64), expected);
        }
        for tag in state.countries().keys() {
            let limit = state.country_land_force_limit(tag).unwrap();
            let expected = (Money::from(limit) * fraction).floor();
            let has = state.armies().values().any(|army| &army.country == tag);
            assert_eq!(has, expected > Money::ZERO, "{tag}");
        }
        let mut adjacent = false;
        for army in state.armies().values() {
            let Some(neighbors) = state.land_neighbors(army.province) else {
                continue;
            };
            for province in neighbors.keys() {
                let Some(owner) = state
                    .province(*province)
                    .and_then(|province| province.owner.as_deref())
                else {
                    continue;
                };
                if owner != army.country && owners.contains(owner) {
                    adjacent = true;
                }
            }
        }
        assert!(adjacent);
        assert_eq!(
            state.country("FRA").unwrap().finances.treasury(),
            Money::ZERO
        );
        let manpower = state.country_manpower("FRA").unwrap();
        assert_eq!(manpower.available, manpower.capacity);
    }

    struct BorderFort {
        army: u32,
        country: String,
        owner: String,
        fort: u32,
        foreign_neighbors: usize,
    }

    /// 邻接、兵力够、省内没有军队的外国要塞。外国邻省更少的排在前面。
    fn border_forts(state: &World) -> Vec<BorderFort> {
        let mut found = Vec::new();
        for army in state.armies().values() {
            if army.movement.is_some() || army.is_retreating() || army.battle_id().is_some() {
                continue;
            }
            let Some(neighbors) = state.land_neighbors(army.province) else {
                continue;
            };
            let mut foreign = Vec::new();
            for &province in neighbors.keys() {
                let Some(owner) = state
                    .province(province)
                    .and_then(|province| province.owner.clone())
                else {
                    continue;
                };
                if owner != army.country {
                    foreign.push((province, owner));
                }
            }
            for (fort, owner) in &foreign {
                if state.province_fort_level(*fort) == 0 {
                    continue;
                }
                let need = state.siege_required_men(*fort).unwrap_or(u64::MAX);
                if army.strength() < need {
                    continue;
                }
                let blocked = state.armies().values().any(|other| {
                    other.province == *fort && other.strength() > 0 && !other.is_retreating()
                });
                if blocked {
                    continue;
                }
                found.push(BorderFort {
                    army: army.id(),
                    country: army.country.clone(),
                    owner: owner.clone(),
                    fort: *fort,
                    foreign_neighbors: foreign.len(),
                });
            }
        }
        found
            .sort_by_key(|candidate| (candidate.foreign_neighbors, candidate.fort, candidate.army));
        found
    }

    fn restore_opening(opening: &mut OpeningWorld, snapshot: &serde_json::Value) {
        let restored = serde_json::from_value::<SavedGame>(snapshot.clone())
            .unwrap()
            .restore(opening.state())
            .expect("开局快照可以读回");
        opening.state = restored.world;
    }

    fn clock(date: GameDate) -> Simulation {
        let mut simulation = Simulation::new(date);
        simulation.set_paused(false);
        simulation.set_speed(GameSpeed::Two);
        simulation
    }

    /// 玩家用行军命令围城，白和平后进度清除、控制者回到所有者。
    fn player_siege(opening: &mut OpeningWorld, candidate: &BorderFort, date: GameDate) -> bool {
        let state = &mut opening.state;
        if state
            .declare_war(&candidate.country, &candidate.owner, date)
            .is_err()
        {
            return false;
        }
        if state
            .move_army(&candidate.country, candidate.army, candidate.fort, date)
            .is_err()
        {
            return false;
        }
        let mut simulation = clock(date);
        for _ in 0..40 {
            simulation.advance(state, Duration::from_secs(1));
            let started = state
                .province_siege(candidate.fort)
                .map(|progress| (progress.besieger.clone(), progress.days));
            let Some((besieger, _)) = started else {
                continue;
            };
            if besieger != candidate.country {
                return false;
            }
            let province = state.province(candidate.fort).unwrap();
            if province.owner.as_deref() != Some(candidate.owner.as_str())
                || province.controller.as_deref() != Some(candidate.owner.as_str())
            {
                return false;
            }
            if state
                .make_peace(&candidate.country, &candidate.owner, &[], date)
                .is_err()
            {
                return false;
            }
            let province = state.province(candidate.fort).unwrap();
            return province.siege.is_none()
                && province.controller.as_deref() == Some(candidate.owner.as_str())
                && province.owner.as_deref() == Some(candidate.owner.as_str());
        }
        false
    }

    /// 非玩家交战国自己走到要塞并留下围城，白和平后清除。
    fn ai_siege(opening: &mut OpeningWorld, candidate: &BorderFort, date: GameDate) -> bool {
        let state = &mut opening.state;
        if state
            .declare_war(&candidate.country, &candidate.owner, date)
            .is_err()
        {
            return false;
        }
        let mut simulation = clock(date);
        for _ in 0..40 {
            simulation.advance_for(state, Duration::from_secs(1), Some(&candidate.owner));
            let started = state
                .province_siege(candidate.fort)
                .map(|progress| progress.besieger.clone());
            let Some(besieger) = started else {
                continue;
            };
            if besieger != candidate.country {
                return false;
            }
            if state
                .make_peace(&candidate.country, &candidate.owner, &[], date)
                .is_err()
            {
                return false;
            }
            return state.province_siege(candidate.fort).is_none()
                && state
                    .province(candidate.fort)
                    .unwrap()
                    .controller
                    .as_deref()
                    == Some(candidate.owner.as_str());
        }
        false
    }

    #[test]
    #[ignore = "需要本机 EU4 目录，设置 AUGUSTUS_EU4_DIR"]
    fn opening_player_and_ai_can_besiege_a_real_fort() {
        let dir = std::env::var("AUGUSTUS_EU4_DIR").expect("设置 AUGUSTUS_EU4_DIR");
        let mut opening = OpeningWorld::load(dir).expect("EU4 开局");
        let capital = opening
            .state()
            .country("FRA")
            .and_then(|country| country.capital)
            .expect("法国有首都");
        let level = opening.state().province_fort_level(capital);
        assert_eq!(level, 2);
        assert_eq!(opening.state().province_garrison(capital), Some(1_000));
        assert_eq!(opening.state().province_garrison_cap(capital), 1_000);
        assert!(!opening.state().province(capital).unwrap().fort_mothballed);

        let plain = opening
            .state()
            .provinces()
            .iter()
            .find_map(|(&id, province)| {
                if province.kind != ProvinceKind::Land || province.owner.is_none() {
                    return None;
                }
                if province
                    .buildings
                    .iter()
                    .any(|building| building.contains("fort"))
                {
                    return None;
                }
                let owner = province.owner.as_deref().unwrap();
                if opening
                    .state()
                    .country(owner)
                    .and_then(|country| country.capital)
                    == Some(id)
                {
                    return None;
                }
                (opening.state().province_fort_level(id) == 0).then_some(id)
            });
        let plain = plain.expect("存在无要塞陆地");
        assert_eq!(opening.state().province_garrison(plain), None);

        let candidates = border_forts(opening.state());
        assert!(
            !candidates.is_empty(),
            "1444 没有邻接空要塞且兵力足够的军队"
        );
        let date = opening.start_date();
        let snapshot = serde_json::to_value(SavedGame::capture(
            opening.state(),
            &Simulation::new(date),
            &candidates[0].country,
        ))
        .unwrap();

        let mut player_done = false;
        let mut ai_done = false;
        for candidate in candidates.iter().take(12) {
            if !player_done && player_siege(&mut opening, candidate, date) {
                player_done = true;
            }
            restore_opening(&mut opening, &snapshot);
            if !ai_done && ai_siege(&mut opening, candidate, date) {
                ai_done = true;
            }
            restore_opening(&mut opening, &snapshot);
            if player_done && ai_done {
                break;
            }
        }
        assert!(player_done, "玩家没能从开局军队开始一次合法围城");
        assert!(ai_done, "AI 没能维持一次合法围城");
    }

    #[test]
    #[ignore = "需要本机 EU4 目录，设置 AUGUSTUS_EU4_DIR"]
    fn teutonic_opening_garrison_includes_the_monument_modifier() {
        let dir = std::env::var("AUGUSTUS_EU4_DIR").expect("设置 AUGUSTUS_EU4_DIR");
        let opening = OpeningWorld::load(dir).expect("EU4 开局");
        let state = opening.state();
        let capital = state
            .country("TEU")
            .and_then(|country| country.capital)
            .expect("条顿有首都");
        assert_eq!(state.province_garrison(capital), Some(1_150));
        assert_eq!(state.province_garrison_cap(capital), 1_150);
        assert_eq!(state.siege_required_men(capital), Some(6_000));

        let france = state
            .country("FRA")
            .and_then(|country| country.capital)
            .expect("法国有首都");
        assert_eq!(state.province_garrison(france), Some(1_000));
        assert_eq!(state.province_garrison_cap(france), 1_000);

        let castle = state.provinces().iter().find_map(|(&id, province)| {
            if id == capital || province.owner.as_deref() != Some("TEU") {
                return None;
            }
            if province.buildings.len() != 1 || !province.buildings.contains("fort_15th") {
                return None;
            }
            (state.province_fort_level(id) == 2).then_some(id)
        });
        let castle = castle.expect("条顿有非首都的 15 世纪城堡");
        assert_eq!(state.province_garrison(castle), Some(2_300));
        assert_eq!(state.province_garrison_cap(castle), 2_300);
        assert_eq!(state.siege_required_men(castle), Some(6_000));
    }
}
