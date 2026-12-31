// SPDX-License-Identifier: GPL-3.0-only

//! 将 EU4 的国家定义、地理分类和省份历史组合为固定日期的开局。

pub mod army_counters;
mod buildings;
mod celestial_history;
mod colonial_goods;
mod colonies;
mod combat;
mod countries;
mod diplomacy;
mod economy;
mod forcelimit;
mod geography;
mod government_names;
mod great_projects;
mod history;
mod hre_history;
mod ideas;
mod institutions;
mod liberty;
mod manpower;
mod military;
mod natives;
mod naval;
mod navigation;
pub(crate) mod opinions;
mod peace_rules;
mod politics;
mod preview;
mod prices;
mod province_chronicle;
mod province_view;
mod rebels;
mod religions;
mod rivals;
pub mod static_modifiers;
mod subject_types;
mod subject_upgrades;
mod technologies;
mod terrain;
mod trade;
mod trade_centers;
pub mod trade_companies;
pub mod ui_budget;
mod unit_effects;
mod war_goals;
mod wars;
pub use preview::CountryCard;
pub use province_chronicle::ProvinceChronicleEntry;
pub use terrain::TerrainLayers;
pub use trade_companies::compile_trade_companies;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Arc, Mutex, OnceLock},
};

use augustus_core::{Country, GameDate, Province, ProvinceKind, World};
use jomini::common::{Date, PdsDate};

use crate::{
    Error,
    content::{ContentRoot, ContentStack},
    interface::{LocalisationCatalog, load_localisation_from_stack},
    map::ProvinceMap,
};

/// 缓存同一个内容视图的英文词库，供开局线程和界面共享。
#[derive(Default)]
pub struct OpeningTextCache {
    catalog: OnceLock<Arc<LocalisationCatalog>>,
    init: Mutex<()>,
}

impl OpeningTextCache {
    pub fn get(&self) -> Option<&Arc<LocalisationCatalog>> {
        self.catalog.get()
    }

    /// 第一次从当前内容栈解析词库；读取错误交给调用者，保留重试机会。
    pub fn load(&self, stack: &ContentStack) -> Result<Arc<LocalisationCatalog>, Error> {
        let _guard = self.init.lock().expect("localisation cache");
        if let Some(catalog) = self.get() {
            return Ok(catalog.clone());
        }
        let catalog = Arc::new(load_localisation_from_stack(stack)?);
        Ok(self.catalog.get_or_init(|| catalog).clone())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateBounds {
    pub start: GameDate,
    pub end: GameDate,
    pub default: GameDate,
}

impl Default for DateBounds {
    fn default() -> Self {
        let start = crate::module_descriptor().default_start_date;
        Self {
            start,
            end: GameDate::new(1821, 1, 1).unwrap(),
            default: start,
        }
    }
}

fn company_rules(
    stack: &ContentStack,
    defines: &crate::Defines,
    macros: &crate::script::Macros,
    diagnostics: &mut Vec<crate::ScriptDiagnostic>,
    index: &trade_companies::CompanyIndex,
    enabled: bool,
    scripts: bool,
) -> Result<augustus_core::TradeCompanyRules, Error> {
    use crate::script::{declarations, scaled_define_or};
    use augustus_core::{AutonomyCurve, TradeCompanyRules};
    let cooldown = defines
        .u32("NEconomy", "TRADE_COMPANY_COOLDOWN")?
        .unwrap_or(60);
    let mut rules = TradeCompanyRules {
        enabled,
        cooldown_months: cooldown,
        penalty_months: cooldown,
        strong_permille: scaled_define_or(
            defines,
            "NEconomy",
            "TRADE_COMPANY_STRONG_LIMIT",
            1000,
            510,
        )?,
        control_permille: scaled_define_or(
            defines,
            "NEconomy",
            "TRADE_COMPANY_CONTROL_LIMIT",
            1000,
            600,
        )?,
        leader_swap_days: defines
            .u32("NEconomy", "TRADE_COMPANY_DAYS_TO_SWAP_LEADER")?
            .unwrap_or(30),
        religion_restriction: defines
            .u32("NEconomy", "TRADE_COMPANY_RELIGION_RESTRICTION")?
            .unwrap_or_default()
            != 0,
        ..Default::default()
    };
    trade_companies::load_investments(stack, index, &mut rules)?;
    for &id in index.provinces.keys() {
        if let Some(region) = index.company_for_land(id) {
            rules.regions.entry(region.into()).or_default().insert(id);
        }
    }
    declarations(
        stack,
        "common/static_modifiers",
        macros,
        diagnostics,
        |c, f| {
            let rate = |name| f.get(name).and_then(|v| v.number(1000)).unwrap_or_default();
            let curve = || AutonomyCurve {
                tax: rate("local_tax_modifier"),
                production: rate("local_production_efficiency"),
                manpower: rate("local_manpower_modifier"),
                sailors: rate("local_sailors_modifier"),
                trade_power: rate("province_trade_power_modifier"),
                land_limit: rate("land_forcelimit_modifier"),
                naval_limit: rate("naval_forcelimit_modifier"),
            };
            match f.key.as_str() {
                "local_autonomy_multiplicative" => rules.ordinary = curve(),
                "local_autonomy_trade_company_multiplicative" => rules.company = curve(),
                "in_trade_company" => {
                    rules.member_modifiers.clear();
                    for field in &f.fields {
                        if let Some((key, value)) = field
                            .value
                            .as_deref()
                            .and_then(|v| crate::script::parse_modifier_value(&field.key, v))
                        {
                            rules.member_modifiers.insert(key, value);
                        } else {
                            c.invalid(field);
                            rules.enabled = false;
                        }
                    }
                }
                "left_trade_company" => rules.left_permille = rate("trade_goods_size_modifier"),
                "trade_company_bonus" => rules.bonus_permille = rate("trade_goods_size_modifier"),
                "trade_company_strong" => {
                    rules.strong_merchants = augustus_core::Money::new(rate("merchants"), 3)
                }
                _ => {}
            }
        },
    );
    if !scripts {
        return Ok(rules);
    }
    declarations(stack, "common/on_actions", macros, diagnostics, |c, f| {
        let body = match f.key.as_str() {
            "on_added_to_trade_company" => &mut rules.hooks.added,
            "on_removed_from_company" => &mut rules.hooks.removed,
            "on_company_formed" => &mut rules.hooks.formed,
            "on_company_disolved" => &mut rules.hooks.dissolved,
            _ => return,
        };
        body.extend(c.effects(f, &[]));
    });
    Ok(rules)
}

fn game_date(date: Date, path: &Path) -> Result<GameDate, Error> {
    GameDate::new(date.year(), date.month(), date.day())
        .ok_or_else(|| Error::invalid(path, "invalid historical date"))
}

impl DateBounds {
    pub fn from_stack(stack: &ContentStack) -> Result<Self, Error> {
        Self::read(stack, &crate::Defines::load(stack)?).map(|(bounds, _)| bounds)
    }

    fn read(
        stack: &ContentStack,
        defines: &crate::Defines,
    ) -> Result<(Self, crate::assets::BookmarkCatalog), Error> {
        let parse = |raw: &str, path: &Path| {
            Date::parse(raw)
                .ok()
                .and_then(|d| GameDate::new(d.year(), d.month(), d.day()))
                .ok_or_else(|| Error::invalid(path, format!("invalid date: {raw}")))
        };
        let bound = |key| {
            defines
                .str("NGame", key)?
                .map(|raw| parse(raw, defines.source_path("NGame", key)))
                .transpose()
        };
        let fallback = Self::default();
        let start = bound("START_DATE")?.unwrap_or(fallback.start);
        let end = bound("END_DATE")?.unwrap_or(fallback.end);
        if start > end {
            return Err(Error::invalid(
                defines.source_path("NGame", "END_DATE"),
                format!("END_DATE {end} precedes START_DATE {start}"),
            ));
        }
        let catalog = match crate::assets::load_bookmarks(stack) {
            Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
                Default::default()
            }
            other => other?,
        };
        let default = catalog
            .default_bookmark()
            .map(|b| parse(&b.date, Path::new("common/bookmarks")))
            .transpose()?
            .unwrap_or(start)
            .clamp(start, end);
        Ok((
            Self {
                start,
                end,
                default,
            },
            catalog,
        ))
    }
}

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
    ruler_regent: bool,
}

#[derive(Debug)]
pub struct ScenarioGeography {
    sources: preview::Sources,
    date_bounds: DateBounds,
    bookmarks: crate::assets::BookmarkCatalog,
    defines: std::sync::Arc<crate::Defines>,
    province_view: province_view::Catalog,
    colonial_goods: colonial_goods::Catalog,
    river_edges: BTreeSet<(u32, u32)>,
    inland_seas: BTreeSet<u32>,
    terrain_names: BTreeMap<u32, String>,
    map: ProvinceMap,
    timeline: history::PoliticalTimeline,
    country_defs: countries::CountryDefinitions,
    wasteland_neighbors: BTreeMap<u32, Vec<u32>>,
    land_to_wastelands: BTreeMap<u32, Vec<u32>>,
    provinces: BTreeMap<u32, Province>,
    localisation: Arc<LocalisationCatalog>,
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
        self.label_layout_with_overrides(owners, capitals, &BTreeMap::new())
    }

    /// 按省份所有者编号和各国首都排字，`overrides` 将国家标签映射到当前国名键。
    /// 返回按本地化名称测量的路径和地块分组；`owners` 为 None 时只排省名。
    pub fn label_layout_with_overrides(
        &self,
        owners: Option<&[u32]>,
        capitals: &BTreeMap<u32, u32>,
        overrides: &BTreeMap<String, String>,
    ) -> crate::map::InkLayout {
        let names = &self.localisation.values;
        self.map.letter_paths(owners, capitals, |id, region| {
            let text = if owners.is_some() {
                let tag = self
                    .timeline
                    .tags
                    .get(id as usize)
                    .map(String::as_str)
                    .unwrap_or("");
                let name_key = overrides.get(tag).map(String::as_str);
                let regional = region.and_then(|key| {
                    let adjective =
                        country_text(&self.localisation, &format!("{tag}_ADJ"), name_key)
                            .filter(|s| !s.is_empty())?;
                    let place = names
                        .get(&format!("{key}_name"))
                        .or_else(|| names.get(key))
                        .filter(|s| !s.is_empty())?;
                    Some(format!("{adjective} {place}"))
                });
                regional.unwrap_or_else(|| {
                    country_text(&self.localisation, tag, name_key)
                        .unwrap_or(tag)
                        .to_owned()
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
        self.localisation
            .values
            .get(&format!("PROV{id}"))
            .cloned()
            .or_else(|| self.map.definition_name(id).map(str::to_owned))
            .unwrap_or_else(|| format!("#{id}"))
    }
}

/// 书签日期上生效的原住民、城市状态和待解锁商品。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ColonyHistory {
    /// 原版脚本以百人为单位；界面人数是此值乘一百。
    pub native_size: Option<u32>,
    pub native_aggressiveness: Option<u32>,
    pub native_ferocity: Option<u32>,
    pub latent_trade_goods: Vec<String>,
    is_city: Option<bool>,
}

#[derive(Debug, Default, Clone)]
pub struct SubjectPresentation {
    pub sprite: String,
    pub diplomacy_overlord_sprite: String,
    pub diplomacy_subject_sprite: String,
    pub diplomacy_view_class: i32,
}

/// 账本与主界面共用的只读名称资料。后台只需持有这份资料和当日状态。
#[derive(Debug)]
pub struct WorldNames {
    pub subject_presentations: BTreeMap<String, SubjectPresentation>,
    pub project_requirement_tooltips: BTreeMap<String, String>,
    pub diplomatic_alerts: crate::script::DiplomaticAlerts,
    localisation: Arc<LocalisationCatalog>,
    countries: BTreeMap<String, CountryPresentation>,
}

fn country_text<'a>(
    catalog: &'a LocalisationCatalog,
    key: &str,
    override_name: Option<&str>,
) -> Option<&'a str> {
    override_name
        .and_then(|name| {
            if key.ends_with("_ADJ") {
                catalog.raw(&format!("{name}_ADJ"))
            } else {
                catalog.raw(name)
            }
        })
        .filter(|text| !text.is_empty())
        .or_else(|| catalog.raw(key))
}

impl WorldNames {
    pub fn loaded_text(&self, key: &str) -> Option<&str> {
        self.localisation.raw(key)
    }

    pub fn country_presentation(&self, tag: &str) -> Option<&CountryPresentation> {
        self.countries.get(tag)
    }

    /// 根据 `state` 的改名记录查询 `TAG` 或 `TAG_ADJ`，覆盖词条缺失时查原键。
    /// 其他键直接查询词库；词库缺少对应文本时返回 None。
    pub fn current_text(&self, state: &World, key: &str) -> Option<&str> {
        let tag = key.strip_suffix("_ADJ").unwrap_or(key);
        if tag.len() != 3 {
            return self.loaded_text(key);
        }
        let name = state.country(tag).and_then(|c| c.override_name.as_deref());
        country_text(&self.localisation, key, name)
    }

    pub fn display_name(&self, state: &World, key: &str) -> String {
        if let Some(name) = self.current_text(state, key) {
            return name.to_owned();
        }
        if let Some(meta) = state.country(key).and_then(|c| c.dynamic_meta.as_ref())
            && let Some(template) = self.loaded_text(&meta.name_key)
        {
            let parent = self
                .current_text(state, &meta.parent_tag)
                .unwrap_or(&meta.parent_tag);
            let adjective = self
                .current_text(state, &format!("{}_ADJ", meta.parent_tag))
                .filter(|text| !text.is_empty())
                .unwrap_or(parent);
            return template
                .replace("[Root.GetName]", parent)
                .replace("[Root.GetAdjective]", adjective);
        }
        key.to_owned()
    }
}

/// 政府命名规则中的三种宫廷角色。
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CourtTitle {
    Ruler,
    Heir,
    Consort,
}

#[derive(Debug, Clone)]
pub struct OpeningWorld {
    mission_diagnostics: crate::script::missions::MissionDiagnostics,
    script_diagnostics: Vec<crate::ScriptDiagnostic>,
    province_projects: BTreeMap<u32, Vec<(String, u32)>>,
    parliament_history: BTreeMap<u32, bool>,
    colony_histories: BTreeMap<u32, ColonyHistory>,
    province_chronicles: BTreeMap<u32, Vec<province_chronicle::Record>>,
    capital_history: history::CapitalHistory,
    geography: std::sync::Arc<ScenarioGeography>,
    opening_date: GameDate,
    state: World,
    country_history_conflicts: BTreeSet<String>,
    names: Arc<WorldNames>,
    government_names: Vec<government_names::Rule>,
    religion_icons: BTreeMap<String, u32>,
    /// 顾问池。没有在职顾问，右栏不画。
    advisors: history::AdvisorBook,
    national_ideas: BTreeMap<String, ideas::NationalIdeas>,
    idea_selector: Arc<ideas::Selector>,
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

impl Default for CountrySummary {
    fn default() -> Self {
        Self {
            provinces: 0,
            development: Some(0),
            fort_level: 0,
        }
    }
}

impl CountrySummary {
    fn add(&mut self, province: &Province, fort_level: u32) {
        self.provinces += 1;
        self.development = self
            .development
            .and_then(|n| province.development.total().map(|v| n + v));
        self.fort_level = self.fort_level.saturating_add(fort_level);
    }
}

impl OpeningWorld {
    pub fn load(game_dir: impl AsRef<Path>) -> Result<Self, Error> {
        let stack = ContentStack::single_base(game_dir.as_ref().to_path_buf());
        Self::load_from_stack(&stack)
    }

    pub fn load_from_stack(stack: &ContentStack) -> Result<Self, Error> {
        Self::load_requested(stack, None, None, None).map(|(world, _)| world)
    }

    pub fn mission_diagnostics(&self, id: &str) -> &[crate::ScriptDiagnostic] {
        self.mission_diagnostics
            .get(id)
            .map_or(&[], |r| &self.script_diagnostics[r.clone()])
    }
    pub fn script_diagnostics(&self) -> &[crate::ScriptDiagnostic] {
        &self.script_diagnostics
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
        Self::load_requested(stack, Some(date), None, cache_dir)
    }

    pub fn date_bounds(&self) -> DateBounds {
        self.geography.date_bounds
    }

    pub fn bookmark_catalog(&self) -> &crate::assets::BookmarkCatalog {
        &self.geography.bookmarks
    }

    pub fn load_requested(
        stack: &ContentStack,
        date: Option<&str>,
        bookmark: Option<&str>,
        cache_dir: Option<&Path>,
    ) -> Result<(Self, TerrainLayers), Error> {
        Self::load_requested_with_scripts(stack, date, bookmark, cache_dir, true)
    }

    /// 关闭脚本时仍使用相同的书签、日期边界和直接历史数据，决议效果需要脚本目录。
    pub fn load_requested_with_scripts(
        stack: &ContentStack,
        date: Option<&str>,
        bookmark: Option<&str>,
        cache_dir: Option<&Path>,
        scripts: bool,
    ) -> Result<(Self, TerrainLayers), Error> {
        Self::load_opening(
            stack,
            date,
            bookmark,
            cache_dir,
            scripts,
            &OpeningTextCache::default(),
        )
    }

    /// 与界面共用同一内容视图的英文词库。`text_cache` 只能用于当前 `stack`，读取错误正常返回。
    pub fn load_requested_with_text_cache(
        stack: &ContentStack,
        date: Option<&str>,
        bookmark: Option<&str>,
        cache_dir: Option<&Path>,
        text_cache: &OpeningTextCache,
    ) -> Result<(Self, TerrainLayers), Error> {
        Self::load_opening(stack, date, bookmark, cache_dir, true, text_cache)
    }

    fn load_opening(
        stack: &ContentStack,
        date: Option<&str>,
        bookmark: Option<&str>,
        cache_dir: Option<&Path>,
        scripts: bool,
        text_cache: &OpeningTextCache,
    ) -> Result<(Self, TerrainLayers), Error> {
        let content = ContentRoot::from_stack(stack);
        let defines = std::sync::Arc::new(crate::Defines::load(stack)?);
        let (date_bounds, catalog) = DateBounds::read(stack, &defines)?;
        let default = date_bounds.default.to_string();
        let date = match (date, bookmark) {
            (Some(_), Some(_)) => {
                return Err(Error::invalid(
                    "opening",
                    "start_date and bookmark are mutually exclusive",
                ));
            }
            (Some(date), None) => date.to_owned(),
            (None, Some(query)) => catalog
                .resolve_date(query)
                .ok_or_else(|| {
                    Error::invalid("common/bookmarks", format!("unknown bookmark: {query}"))
                })?
                .date
                .clone(),
            (None, None) => default,
        };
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
        let mut land_to_wastelands = BTreeMap::<u32, Vec<u32>>::new();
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
                    land_to_wastelands.entry(land).or_default().push(w);
                    wasteland_neighbors.entry(w).or_default().push(land);
                }
            }
        }
        let (localisation, (country_defs, units), files, read_status, mut layers, inputs) =
            std::thread::scope(|scope| {
                let definitions = scope.spawn(|| countries::load(&content));
                let inputs = scope.spawn(|| preview::Inputs::read(&content, &defines));
                let history = scope.spawn(|| {
                    let paths = content.text_files("history/provinces")?;
                    let mut files = Vec::with_capacity(paths.len());
                    let status = paths.into_iter().try_for_each(|path| {
                        files.push(content.read(path)?);
                        Ok::<_, Error>(())
                    });
                    Ok::<_, Error>((files, status))
                });
                let localisation = scope.spawn(|| text_cache.load(stack));
                let layers = terrain::apply(&content, &map, &mut provinces)?;
                let localisation = localisation.join().expect("localisation worker")?;
                let definitions = definitions.join().expect("country definitions worker")?;
                let (files, status) = history.join().expect("province files worker")?;
                let inputs = inputs.join().expect("scenario sources worker")?;
                Ok::<_, Error>((localisation, definitions, files, status, layers, inputs))
            })?;
        let files = Arc::new(files);
        let (timeline, parsed) = history::PoliticalTimeline::read(
            &files,
            &country_defs.colors,
            map.defined_province_ids().last().copied().unwrap_or(0),
            read_status,
            date_bounds.end,
        )?;
        let world = Self::assemble(
            stack,
            std::sync::Arc::new(ScenarioGeography {
                sources: preview::Sources::new(inputs, files.clone(), &parsed),
                defines,
                date_bounds,
                bookmarks: catalog,
                province_view: province_view::Catalog::load(&content, attributes)?,
                colonial_goods: colonial_goods::Catalog::load(&content, &map)?,
                river_edges: std::mem::take(&mut layers.river_edges),
                inland_seas: std::mem::take(&mut layers.inland_seas),
                terrain_names: std::mem::take(&mut layers.names),
                map,
                provinces,
                localisation,
                timeline,
                wasteland_neighbors,
                land_to_wastelands,
                country_defs,
            }),
            &date,
            Some(&parsed),
            Some(units),
            scripts,
        )?;
        Ok((world, layers))
    }

    /// 同一安装的书签共享地表、地理类型、省份编号与本地化文本。
    pub fn shared_geography(&self) -> std::sync::Arc<ScenarioGeography> {
        self.geography.clone()
    }

    /// 把本局已经解析的词库交给同一内容栈的界面，切换房间时无需再读文件。
    pub fn opening_text_cache(&self) -> OpeningTextCache {
        OpeningTextCache {
            catalog: OnceLock::from(self.geography.localisation.clone()),
            init: Mutex::new(()),
        }
    }

    pub fn defines(&self) -> &crate::Defines {
        &self.geography.defines
    }

    pub fn shared_defines(&self) -> std::sync::Arc<crate::Defines> {
        self.geography.defines.clone()
    }

    pub fn from_geography(
        stack: &ContentStack,
        geography: std::sync::Arc<ScenarioGeography>,
        date: &str,
    ) -> Result<Self, Error> {
        Self::assemble(stack, geography, date, None, None, true)
    }

    fn assemble(
        stack: &ContentStack,
        geography: std::sync::Arc<ScenarioGeography>,
        date: &str,
        prepared: Option<&[history::ParsedProvince<'_>]>,
        units: Option<Result<countries::HistoricalUnits, Error>>,
        scripts: bool,
    ) -> Result<Self, Error> {
        let at = Date::parse(date).map_err(|_| Error::invalid("opening date", date))?;
        let opening_date = GameDate::new(at.year(), at.month(), at.day())
            .ok_or_else(|| Error::invalid("opening date", date))?;
        let bounds = geography.date_bounds;
        if opening_date < bounds.start || opening_date > bounds.end {
            return Err(Error::invalid("opening date", date));
        }
        let content = ContentRoot::from_stack(stack);
        let defines = geography.defines.as_ref();
        let map = &geography.map;
        let mut countries = geography.country_defs.clone();
        let script_geography_table: BTreeMap<u32, augustus_core::script::ProvinceGeography> = map
            .mapped_province_ids()
            .iter()
            .map(|&id| {
                let (area, region) = map.regions.province_keys(id);
                let attrs = &geography.province_view.geography;
                (
                    id,
                    augustus_core::script::ProvinceGeography {
                        area: area.map(String::from),
                        region: region.map(String::from),
                        superregion: region.and_then(|k| attrs.superregions.get(k)).cloned(),
                        continent: attrs.continents.get(&id).cloned(),
                        terrain: geography.terrain_names.get(&id).cloned(),
                    },
                )
            })
            .collect();
        let mut script_diagnostics = vec![];
        let (mut macros, definitions) =
            crate::script::load_macros_and_institutions(stack, &mut script_diagnostics);
        macros
            .geography
            .extend(region_names(&script_geography_table));
        let dlcs = crate::script::enabled_dlcs(stack, &mut script_diagnostics);
        let (mut catalog, diplomatic_alerts) = if scripts {
            crate::script::compile_with_macros(stack, &macros, defines, &mut script_diagnostics)
        } else {
            let mut catalog = augustus_core::script::ScriptCatalog::default();
            let (rules, report) = crate::script::governments::compile(
                stack,
                &macros,
                &dlcs,
                defines,
                &mut script_diagnostics,
            );
            crate::script::compile_static_power_sources(
                stack,
                &macros,
                &mut script_diagnostics,
                &mut catalog,
                &rules,
            );
            catalog.government_rules = rules;
            catalog.government_report = report;
            let (mut faith_rules, mut faith_report) = crate::script::faith_resources::compile(
                stack,
                &macros,
                defines,
                &mut script_diagnostics,
            );
            crate::script::faith_resources::link_minimal(&mut faith_rules, &mut faith_report);
            catalog.faith_rules = faith_rules;
            catalog.faith_report = faith_report;
            let (mut policy_rules, mut policy_report) =
                crate::script::policies::compile(stack, &macros, defines, &mut script_diagnostics);
            crate::script::policies::link_minimal(&mut policy_rules, &mut policy_report);
            catalog.policy_rules = policy_rules;
            catalog.policy_report = policy_report;
            (catalog, Default::default())
        };
        catalog.enabled_dlcs = dlcs.clone();
        let government_progress_rules = read_government_progress_rules(defines)?;
        let formal_government_content = !catalog.government_rules.governments.is_empty();
        let (
            buildings,
            mut construction_rules,
            mut monument_garrisons,
            country_history,
            religions,
            advisors,
        ) = std::thread::scope(|scope| {
            let buildings = scope.spawn(|| {
                let mut rules = buildings::slot_rules(&content, defines)?;
                let definitions = buildings::load(&content, &mut rules)?;
                Ok::<_, Error>((definitions, rules))
            });
            let monuments = scope.spawn(|| great_projects::load(&content, at, &macros));
            let people = scope.spawn(|| {
                (
                    religions::load(stack, defines, bounds.start.year()),
                    history::load_advisors(&content),
                )
            });
            let histories = history::apply_countries(
                &geography.sources.inputs.countries,
                at,
                &mut countries.states,
                &dlcs,
                &macros,
                &mut script_diagnostics,
            );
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
        let mut country_history = country_history;
        let catalog_only = history::link_initial_modifiers(
            stack,
            &macros,
            &country_history.initial_modifiers,
            &mut catalog,
            &mut script_diagnostics,
        );
        if !catalog_only.is_empty() {
            country_history.initial_modifiers.retain(|_, entries| {
                entries.retain(|entry| !catalog_only.contains(&entry.id));
                !entries.is_empty()
            });
        }
        let mut provinces = geography.provinces.clone();
        let government_history = history::apply_governments(
            &mut countries.states,
            &mut country_history,
            &catalog.government_rules,
            &mut script_diagnostics,
        );
        let (national_ideas, mut idea_rules, policy_slot_issues, idea_selector) = geography
            .sources
            .inputs
            .ideas
            .compile(&macros, &mut script_diagnostics);
        for issue in &policy_slot_issues {
            script_diagnostics.push(crate::ScriptDiagnostic::InvalidValue {
                path: std::path::PathBuf::from("common/ideas"),
                key: issue.script_key.clone(),
                value: issue.raw.clone(),
            });
        }
        if scripts {
            let mut policy_rules = std::mem::take(&mut catalog.policy_rules);
            let mut policy_report = std::mem::take(&mut catalog.policy_report);
            crate::script::policies::link(
                &mut policy_rules,
                &mut policy_report,
                Some(&catalog),
                Some(&idea_rules),
            );
            catalog.policy_rules = policy_rules;
            catalog.policy_report = policy_report;
        }
        if !scripts {
            crate::script::celestial::compile(
                stack,
                &macros,
                defines,
                &mut script_diagnostics,
                &mut catalog,
            );
            crate::script::parliament::compile(
                stack,
                &macros,
                defines,
                &mut script_diagnostics,
                &mut catalog,
            );
        }
        crate::script::celestial::link_projects(
            stack,
            &macros,
            &mut script_diagnostics,
            &mut catalog,
            &monument_garrisons.sites,
        );
        script_diagnostics.append(&mut monument_garrisons.diagnostics);
        construction_rules.great_projects = monument_garrisons.definitions;
        let mut sharing_growth = None;
        crate::script::declarations(
            stack,
            "common/static_modifiers",
            &macros,
            &mut script_diagnostics,
            |_, field| {
                let (target, key) = match field.key.as_str() {
                    "knowledge_sharing" => {
                        sharing_growth = match field.text("institution_growth") {
                            Some(value) => value.parse::<augustus_core::Money>().ok(),
                            None if field.get("monthly_russian_modernization").is_some() => {
                                Some(augustus_core::Money::ZERO)
                            }
                            None => None,
                        };
                        return;
                    }
                    "provincial_tax_income" => (
                        &mut construction_rules.great_project_time_per_tax,
                        "local_great_project_upgrade_time",
                    ),
                    "inflation" => (
                        &mut construction_rules.great_project_cost_per_inflation,
                        "great_project_upgrade_cost",
                    ),
                    "bankruptcy" => (
                        &mut construction_rules.bankrupt_great_project_cost,
                        "great_project_upgrade_cost",
                    ),
                    _ => return,
                };
                *target = field
                    .text(key)
                    .and_then(|value| value.parse().ok())
                    .unwrap_or_default();
            },
        );
        crate::script::parliament::link(&mut catalog, &idea_rules, stack, &mut script_diagnostics);
        catalog.policy_rules.slot_value_issues = policy_slot_issues;
        let government_names = government_names::load(stack, &macros, &mut script_diagnostics);
        let country_history_conflicts = std::mem::take(&mut country_history.conflicts);
        let mut histories = history::apply_provinces(
            &geography.sources.provinces,
            prepared,
            at,
            &countries.colors,
            &mut provinces,
            &buildings,
        )?;
        catalog.country_colors = countries.colors;
        history::link_history_modifiers(
            stack,
            &macros,
            histories.initial_modifiers.values().flatten(),
            augustus_core::script::ScopeKind::Province,
            &mut catalog,
            &mut script_diagnostics,
        );
        let mut scoped_relations = history::country_scope::apply(
            std::mem::take(&mut country_history.scoped_effects),
            &script_geography_table,
            &mut provinces,
            &mut histories,
            &dlcs,
            defines,
            bounds.start,
            opening_date,
        )?;
        script_diagnostics.extend(histories.diagnostics);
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
        let landed: BTreeSet<_> = map
            .mapped_province_ids()
            .iter()
            .filter_map(|id| provinces.get(id))
            .filter(|p| p.kind == ProvinceKind::Land)
            .filter_map(|p| p.owner.clone())
            .filter(|tag| countries.states.contains_key(tag))
            .collect();
        catalog.celestial_report.opening = celestial_history::opening(
            &content,
            opening_date,
            catalog.celestial_rules.enabled,
            |tag| countries.states.contains_key(tag),
            &landed,
        )?;
        let mut emperor_history = BTreeMap::new();
        let mut hre = hre_history::opening(
            &content,
            opening_date,
            &mut emperor_history,
            std::mem::take(&mut country_history.electors),
            country_history.hre_religion_treaty,
            &country_history.presentations,
            &landed,
        )?;
        for province in provinces.values_mut() {
            if hre.dissolved {
                province.hre = false;
            }
            // 有些省份在取得首位所有者以前就写入自治度，按所选日期的最终归属落地。
            if province.kind != ProvinceKind::Land || province.owner.is_none() {
                province.local_autonomy_milli = 0;
            }
        }
        let mut maintenance = augustus_core::StateMaintenanceRules {
            capital_state: augustus_core::Money::ZERO,
            ..Default::default()
        };
        let (mut economy_rules, subject_values) = economy::load(
            &content,
            defines,
            &mut maintenance,
            geography.province_view.geography.weather.clone(),
        )?;
        let mut diplomacy_rules = diplomacy::rules(defines, stack, &mut script_diagnostics)?;
        diplomacy_rules.liberty = liberty::load(defines)?;
        diplomacy_rules.opinions = opinions::load(stack)?;
        diplomacy_rules.war_goals = war_goals::load(stack, &macros, &mut script_diagnostics)?;
        diplomacy_rules.rivals = rivals::load(defines)?;
        let subjects = subject_types::load(stack, &macros, &catalog, &mut script_diagnostics)?;
        if [
            "Wealth of Nations",
            "El Dorado",
            "Mare Nostrum",
            "Golden Century",
            "Lions of the North",
        ]
        .iter()
        .any(|name| dlcs.contains(*name))
            && let (Some(power), Some(collection)) = (
                defines.money("NEconomy", "PIRATES_TRADE_POWER_FACTOR")?,
                defines.money("NEconomy", "PRIVATEER_INCOME_COLLECTION_EFF")?,
            )
        {
            economy_rules.privateering = Some(augustus_core::PrivateeringRules {
                power,
                collection: collection.clamp(augustus_core::Money::ZERO, augustus_core::Money::ONE),
                monopoly: defines
                    .money("NEconomy", "PIRATES_MONOPOLY_BONUS")?
                    .unwrap_or_default(),
                truce_threshold: defines
                    .money("NDiplomacy", "MINIMUM_TRADE_POWER_TO_PREVENT_PRIVATEER")?
                    .unwrap_or(augustus_core::Money::new(2, 1)),
            });
        }
        if !dlcs.contains("Dharma") {
            economy_rules.weather.monsoon.clear();
        }
        if !dlcs.contains("Leviathan")
            || economy_rules
                .centralization
                .as_ref()
                .is_some_and(|r| r.effects.is_empty())
        {
            economy_rules.centralization = None;
        }
        if !dlcs.contains("Leviathan")
            || economy_rules
                .infrastructure
                .as_ref()
                .is_some_and(|r| r.effects.is_empty())
        {
            economy_rules.infrastructure = None;
        }
        economy_rules.subject_nation_by_type = subjects.subject_nation;
        economy_rules.subject_benefits = subjects.benefits;
        diplomacy_rules.subject_types = subjects.rules;
        diplomacy_rules.subject_upgrades =
            subject_upgrades::load(stack, &macros, &mut script_diagnostics)?;
        for kind in [
            augustus_core::SubjectKind::Vassal,
            augustus_core::SubjectKind::March,
            augustus_core::SubjectKind::Colony,
            augustus_core::SubjectKind::PersonalUnion,
        ] {
            let types = &diplomacy_rules.subject_types;
            if let Some(rule) = types.get(kind.script_id()).or_else(|| types.get("default")) {
                economy_rules
                    .liberty_desire_per_development
                    .insert(kind, rule.liberty_desire_development_ratio);
            }
        }
        let mut truces = std::mem::take(&mut scoped_relations.truces);
        let (mut diplomacy, diplomacy_diagnostics) = diplomacy::apply(
            &geography.sources.inputs.relations,
            at,
            &landed,
            &diplomacy_rules.subject_types,
            &subjects.presentations,
            dlcs.contains("Mandate of Heaven")
                && diplomacy_rules
                    .subject_types
                    .get("tributary_state")
                    .is_some_and(|rule| rule.can_send_tribute),
            &mut truces,
            &mut country_history.presentations,
            &geography.localisation.values,
        )?;
        script_diagnostics.extend(diplomacy_diagnostics);
        for (id, tags) in histories.claims {
            for tag in tags {
                if countries.states.contains_key(&tag)
                    && provinces[&id].owner.as_ref() != Some(&tag)
                {
                    diplomacy.add_claim(&tag, id);
                }
            }
        }
        let wars = wars::apply(&content, at, defines, &landed, &provinces, &mut truces)?;
        // 共享战斗规则沿用法国的基础兵种，参与内容指纹。开局军队按各国科技组和兵种组装配。
        let historical = units.unwrap_or_else(|| countries::all_historical_units(&content))?;
        let (shared_group, shared_units) =
            shared_unit_defaults(&country_history.groups, &historical)?;
        let (military_rules, goods_naval_forcelimit) =
            military::load(&content, defines, &shared_group, shared_units)?;
        let opening_military = combat::OpeningMilitary::load(&content, defines)?;
        let mut tech_tables = geography.sources.inputs.tech.clone();
        diplomacy_rules.rivals.tech_group_cost_permille =
            std::mem::take(&mut tech_tables.start_cost_permille);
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
            (at.year(), bounds.start.year() as u32),
            &country_history.groups,
            &historical,
            &provinces,
            &mut countries.states,
        )?;
        let technology_groups = tech_tables.group_order().to_vec();
        let primitive_technology_groups = tech_tables.primitive_groups.clone();
        let mut technology_rules = tech_tables.into_rules(defines, bounds)?;
        technology_rules.military = technology_military;
        technology_rules.unit_models = opening_military.unit_models();
        let mut naval_rules = naval::load(&content, defines, map, &provinces)?;
        naval_rules.goods_naval_forcelimit = goods_naval_forcelimit;
        naval_rules.inland_seas.clone_from(&geography.inland_seas);
        let connections = navigation::connections(map, &provinces);
        let initial_country_modifiers = std::mem::take(&mut country_history.initial_modifiers);
        let history_requires_seat = std::mem::take(&mut country_history.history_requires_seat);
        let faith_history = std::mem::take(&mut country_history.faith_history);
        let faith_history_conflicts = std::mem::take(&mut country_history.faith_history_conflicts);
        let companies = trade_companies::compile_trade_companies_for_map(stack, map)?;
        let company_rules = company_rules(
            stack,
            defines,
            &macros,
            &mut script_diagnostics,
            &companies,
            dlcs.contains("Wealth of Nations") || dlcs.contains("Dharma"),
            scripts,
        )?;
        let trading_policies = if scripts && dlcs.contains("Cradle of Civilization") {
            Some(crate::script::trading_policies::load_rules(
                stack,
                defines,
                &macros,
                &mut script_diagnostics,
            )?)
        } else {
            None
        };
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
        .with_government_progress_rules(government_progress_rules)
        .with_government_history(government_history)
        .with_naval_rules(naval_rules)
        .with_fleet_exploration_rules(
            defines.u32("NCountry", "MIN_SHIPS_TO_EXPLORE")?,
            defines.u32("NCountry", "PS_BUY_EXPLORER")?,
        )
        .with_river_edges(geography.river_edges.clone())
        .with_economy_rules(economy_rules)
        .with_trade_graph(companies.graph)
        .with_trade_company_rules(company_rules)
        .with_technology_rules(technology_rules)
        .with_religion_rules(religions.rules)
        .with_culture_groups(geography.province_view.cultures.clone())
        .with_construction_rules(construction_rules)
        .with_diplomacy(diplomacy)
        .with_politics_rules(politics::load(defines)?)
        .with_diplomacy_rules(diplomacy_rules)
        .with_spy_rules(diplomacy::espionage::load(
            defines,
            stack,
            &mut script_diagnostics,
        )?)
        .with_historical_wars(wars, truces)
        .with_province_regions(map.regions.province_regions())
        .with_script_geography(script_geography_table)
        .with_script_colonial_regions(&geography.province_view.colonial_regions)
        .with_visibility_geography(
            map.contacts().iter().copied(),
            histories.discoveries,
            &geography.province_view.geography.mainland_seeds,
        );
        let mut rebel_rules = rebels::load(stack, defines, &macros, &mut script_diagnostics)?;
        let mut settlement = augustus_core::SettlementRules::default();
        let climate_growth = static_modifiers::local_rates(
            stack,
            &mut rebel_rules,
            &mut settlement,
            &mut script_diagnostics,
        );
        settlement.register_modifiers(&mut catalog);
        state = state.with_script_catalog(catalog);
        let idea_selector = Arc::new(idea_selector);
        idea_selector.assign(&state, opening_date, &country_history, &mut idea_rules);
        let mut country_presentations = country_history.presentations;
        state = state
            .with_idea_rules(idea_rules)
            .with_national_idea_selector(idea_selector.clone());
        let manpower_baseline = state.opening_manpower_baseline();
        for (tag, presentation) in &mut country_presentations {
            presentation
                .diplomacy
                .retain(|tie| tie.label != "alliance" || state.diplomacy().allied(tag, &tie.other));
        }

        for (key, value) in [
            ("STATE_MAINTENANCE_DEV_FACTOR", &mut maintenance.development),
            (
                "STATE_MAINTENANCE_DISTANCE_FACTOR",
                &mut maintenance.distance,
            ),
            (
                "STATE_MAINTENANCE_CONTINENT_FACTOR",
                &mut maintenance.continent,
            ),
            ("STATE_MAINTENANCE_CULTURE_FACTOR", &mut maintenance.culture),
        ] {
            if let Some(factor) = defines.money("NCountry", key)? {
                *value = factor;
            }
        }
        let anchors: BTreeMap<_, _> = map
            .mapped_province_ids()
            .iter()
            .filter_map(|&id| map.province_anchor(id).map(|position| (id, position)))
            .collect();
        if let Some(speed) = diplomacy::envoy_speed(defines, "NDiplomacy", "DIPLOMAT_SPEED")? {
            state = state.with_diplomat_travel(map.summary().width, anchors.clone(), speed);
        }
        state = state
            .with_state_maintenance(maintenance, map.summary().width, anchors)
            .map_err(|id| {
                Error::invalid(
                    content.path(),
                    format!("invalid maintenance coordinates for province {id}"),
                )
            })?;
        if let Some(cap) = diplomacy::peace_cost_cap(defines)? {
            state = state.with_peace_cost_cap(cap);
        }
        state = advisors.install(
            state,
            defines,
            opening_date,
            bounds.start.year(),
            dlcs.contains("Women in History"),
        )?;
        state = state
            .with_history_country_modifiers(initial_country_modifiers)
            .with_history_province_modifiers(histories.initial_modifiers, opening_date)
            .with_history_requires_seat(history_requires_seat)
            .with_initial_country_flags(country_history.flags)
            .with_initial_global_flags(country_history.global_flags)
            .with_opening_states()
            .with_celestial_opening(opening_date);
        scoped_relations.install_opinions(&mut state, opening_date);
        let mut hre_rules =
            crate::script::hre::compile(stack, defines, &macros, &mut script_diagnostics)?;
        let mut papacy_rules =
            crate::script::papacy::compile(stack, defines, &macros, &mut script_diagnostics)?;
        religions::load_imperial_and_papal_rules(
            stack,
            &macros,
            &mut script_diagnostics,
            &mut hre_rules,
            &mut papacy_rules,
        );
        hre_rules.emperor_history = emperor_history;
        if !hre.dissolved {
            hre.dominant_religion
                .clone_from(&hre_rules.default_dominant_religion);
            hre.heretic_religion
                .clone_from(&hre_rules.default_heretic_religion);
        }
        if dlcs.contains("Emperor") {
            hre.reform_track = augustus_core::HreReformTrack::Emperor;
        }
        let (missions, mission_diagnostics) = if scripts {
            crate::script::missions::compile(stack, &macros, &mut script_diagnostics)
        } else {
            Default::default()
        };
        let mut institutions = institutions::load(
            stack,
            defines,
            definitions,
            histories.trade_centers,
            &country_presentations,
            country_history.groups,
            !formal_government_content,
        )?;
        institutions.knowledge_sharing = institutions::knowledge_sharing(defines, sharing_growth)?;
        institutions.primitive_technology_groups = primitive_technology_groups;

        state = state
            .with_rebel_rules(rebel_rules)
            .with_hre(hre_rules, hre)
            .with_mission_catalog(missions)
            .with_capital_rules(trade_centers::load(stack, defines)?)
            .with_institution_rules(institutions, opening_date)
            .with_disasters(
                crate::script::disasters::compile(stack, &macros, &mut script_diagnostics),
                Default::default(),
            );
        let age_rules =
            crate::script::ages::compile(stack, defines, &macros, &mut script_diagnostics)?;
        let mut opening = Self {
            mission_diagnostics,
            script_diagnostics,
            province_projects: monument_garrisons.sites,
            parliament_history: histories.parliament,
            colony_histories: histories.colonies,
            province_chronicles: histories.chronicles,
            capital_history: country_history.capitals,
            opening_date,
            names: Arc::new(WorldNames {
                subject_presentations: subjects.presentations,
                project_requirement_tooltips: monument_garrisons.requirement_tooltips,
                diplomatic_alerts,
                localisation: geography.localisation.clone(),
                countries: country_presentations,
            }),
            geography,
            state,
            country_history_conflicts,
            government_names,
            religion_icons: religions.icons,
            advisors,
            national_ideas,
            idea_selector,
            technology_groups,
        };
        let mut rules = natives::load(&content, &opening)?;
        rules.settlement = settlement;
        rules.climate_growth = climate_growth;
        colonies::configure(
            &mut rules,
            &opening.geography,
            &macros,
            &mut opening.script_diagnostics,
        )?;
        rules.subject_nation_modifiers.extend(subject_values);
        opening.state = crate::script::estates::attach(
            opening.state.with_colony_rules(rules),
            stack,
            opening.geography.defines.as_ref(),
            &macros,
            opening_date,
            &country_history.estate_history,
            &mut opening.script_diagnostics,
        )?
        .with_age_rules(age_rules, opening_date)
        .with_opening_papacy(papacy_rules, opening_date);
        opening.state.install_opening_companies(
            &histories.trade_company_members,
            &histories.trade_company_investments,
            opening_date,
        );
        opening.state.seed_military_experience(
            &country_history.army_tradition,
            &country_history.navy_tradition,
            &country_history.army_professionalism,
            opening
                .geography
                .defines
                .money("NCountry", "ARMY_PROFESSIONALISM_PER_AGE")?
                .unwrap_or_default(),
        );
        history::install_faith_states(
            &mut opening.state,
            &faith_history,
            &faith_history_conflicts,
            &mut opening.script_diagnostics,
        );
        for (id, reason) in opening
            .state
            .install_opening_parliament_seats(&opening.parliament_history, opening_date)
        {
            opening
                .script_diagnostics
                .push(crate::ScriptDiagnostic::File {
                    path: "history/provinces".into(),
                    message: format!("seat_in_parliament {id}: {reason}"),
                });
        }
        if scripts {
            for tag in &landed {
                for role in augustus_core::court::Role::ALL {
                    opening.state.award_personalities(tag, role, opening_date);
                }
            }
        }
        opening.state.seed_opening_reserves(&landed);
        if scripts {
            history::decisions::install(
                &mut opening.state,
                &country_history.decisions,
                opening_date,
                &mut opening.script_diagnostics,
            );
        }
        military::install_supply_rules(
            &mut opening.state,
            stack,
            opening.geography.defines.as_ref(),
        )?;
        military::seed_opening_forces(
            &mut opening.state,
            &content,
            opening.geography.defines.as_ref(),
        )?;
        let adulthood = opening
            .geography
            .defines
            .u32("NCountry", "AGE_OF_ADULTHOOD")?;
        let leaders = country_history
            .leaders
            .into_iter()
            .filter(|(tag, _)| landed.contains(tag))
            .flat_map(|(tag, records)| {
                records
                    .into_iter()
                    .filter_map(move |r| r.into_leader(&tag, adulthood))
            })
            .collect();
        opening.state.install_opening_leaders(leaders, opening_date);
        if scripts {
            opening.state = crate::script::revolution::great_powers::attach(
                opening.state,
                stack,
                opening_date,
                &dlcs,
            );
            opening.state = opening.state.with_rivalry(crate::script::rivalry::compile(
                stack,
                opening.geography.defines.as_ref(),
                &mut opening.script_diagnostics,
            )?);
        }
        if scripts
            && opening
                .state
                .script_catalog()
                .enabled_dlcs
                .contains("Emperor")
        {
            let declarations = crate::script::revolution::compile(stack);
            if declarations.target_province_weights.is_some() {
                opening.state = declarations
                    .attach_domestic_revolution(opening.state, stack, 1)
                    .map_err(|reason| Error::invalid("common/revolution", reason))?;
            }
        }
        opening
            .state
            .install_opening_revolution_target(&country_history.revolution_targets, opening_date);
        trade::seed_opening(&mut opening.state, &landed);
        if scripts {
            let covert = crate::script::covert_actions::compile_covert_actions(stack);
            opening.state = covert.install(opening.state);
            opening.script_diagnostics.extend(covert.diagnostics);
        }
        if let Some(rules) = trading_policies {
            opening.state = opening.state.with_trading_policy_rules(rules, opening_date);
        }
        opening.state.finalize_opening_manpower(manpower_baseline);
        opening.state.settle_opening_power(&landed);
        let campaign = crate::script::campaign::load(
            stack,
            opening.geography.defines.as_ref(),
            &macros,
            &mut opening.script_diagnostics,
            &opening.state,
            opening_date,
        )?;
        opening.state = opening.state.with_campaign_rules(campaign);
        Ok(opening)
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

    pub fn adjacent_wastelands(&self, land_province: u32) -> &[u32] {
        self.geography
            .land_to_wastelands
            .get(&land_province)
            .map_or(&[], Vec::as_slice)
    }

    pub fn wasteland_fill_for<T: Copy + Ord>(
        &self,
        id: u32,
        owner: impl Fn(u32) -> Option<T>,
    ) -> Option<T> {
        strict_majority(self.geography.wasteland_neighbors.get(&id)?, owner)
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

    /// 外交盾徽使用 country_tags 中的声明顺序；动态国家排在历史国家之后。
    pub fn country_order(&self, tag: &str) -> usize {
        self.geography
            .country_defs
            .order
            .get(tag)
            .copied()
            .unwrap_or(usize::MAX)
    }

    /// 返回国家定义中的陆军名称，按脚本顺序排列；未声明名单时使用本国编号。
    pub fn army_names(&self, tag: &str) -> &[String] {
        self.geography
            .country_defs
            .army_names
            .get(tag)
            .map_or(&[], Vec::as_slice)
    }

    pub fn map(&self) -> &ProvinceMap {
        &self.geography.map
    }

    pub fn state(&self) -> &World {
        &self.state
    }

    pub fn into_world(self) -> World {
        self.state
    }
    pub fn state_mut(&mut self) -> &mut World {
        &mut self.state
    }

    pub fn names(&self) -> &Arc<WorldNames> {
        &self.names
    }

    pub fn country_presentation(&self, tag: &str) -> Option<&CountryPresentation> {
        self.names.country_presentation(tag)
    }

    pub fn country_rank_name(&self, tag: &str) -> Option<&str> {
        self.loaded_text(self.government_name_key(tag, self.opening_date)?)
    }

    /// 根据指定日期与当前国家状态返回匹配的政体等级本地化键。
    pub fn government_name_key(&self, tag: &str, date: GameDate) -> Option<&str> {
        let (rule, rank) = self.government_names_for(tag, date)?;
        rule.ranks.get(&rank).map(String::as_str)
    }

    /// 返回当前君主的本地化称谓。
    pub fn ruler_title(&self, tag: &str) -> Option<&str> {
        self.loaded_text(self.court_title_key(tag, self.opening_date, CourtTitle::Ruler)?)
            .filter(|title| !title.is_empty())
    }

    /// 从实际命名规则获取指定国家角色的称谓键；角色不存在时返回 None。
    pub fn court_title_key(&self, tag: &str, date: GameDate, title: CourtTitle) -> Option<&str> {
        let country = self.state.country(tag)?;
        let female = match title {
            CourtTitle::Ruler => country.monarch.as_ref(),
            CourtTitle::Heir => country.heir.as_ref(),
            CourtTitle::Consort => country.consort.as_ref(),
        }?
        .female;
        if title == CourtTitle::Ruler
            && self
                .country_presentation(tag)
                .is_some_and(|country| country.ruler_regent)
        {
            return Some(if female { "regent_female" } else { "regent" });
        }
        let (rule, rank) = self.government_names_for(tag, date)?;
        rule.titles
            .get(&(title, female, rank))
            .or_else(|| rule.titles.get(&(title, false, 1)))
            .map(String::as_str)
    }

    fn government_names_for(
        &self,
        tag: &str,
        date: GameDate,
    ) -> Option<(&government_names::Rule, u8)> {
        if self.government_names.is_empty() {
            return None;
        }
        let rank = self
            .state
            .effective_rank(tag)
            .or_else(|| self.country_presentation(tag)?.government_rank)
            .unwrap_or_else(|| augustus_core::default_base_rank(self.state.government_rules()));
        let eval = augustus_core::script::Evaluator::new(&self.state, date, None);
        let scope = augustus_core::script::ScopeContext::country(tag);
        self.government_names
            .iter()
            .find(|rule| rule.ranks.contains_key(&rank) && eval.eval_bool(&scope, &rule.condition))
            .map(|rule| (rule, rank))
    }

    /// 返回省份所属区域的本地化键；海域或未定义区域的省份返回 None。
    pub fn province_area_key(&self, id: u32) -> Option<&str> {
        self.geography.map.regions.province_keys(id).0
    }

    pub fn start_date(&self) -> GameDate {
        self.opening_date
    }

    /// GFX_icon_religion 的帧号，从 1 起。对照来自 common/religions。
    pub fn stored_advisors(&self) -> usize {
        self.advisors.stored()
    }

    pub fn national_idea_group(&self, tag: &str) -> Option<&str> {
        self.state
            .effective_national_ideas(tag)
            .map(|ideas| ideas.id.as_str())
    }
    fn national_pack(&self, tag: &str) -> Option<&ideas::NationalIdeas> {
        self.national_ideas.get(self.national_idea_group(tag)?)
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
        let Some(group) = self.national_pack(tag) else {
            return Vec::new();
        };
        self.idea_effects(group)
    }

    fn idea_effects(&self, group: &ideas::NationalIdeas) -> Vec<Vec<NationalIdeaEffect>> {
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
        self.national_pack(tag)
            .map(|ideas| ideas.ideas.iter().map(|idea| idea.icon.as_str()).collect())
            .unwrap_or_default()
    }

    pub fn national_idea_ids(&self, tag: &str) -> Vec<&str> {
        self.national_pack(tag)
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

    /// 开局日有效的议席历史声明，尚未按省份归属和政府资格筛选。
    pub fn parliament_history(&self) -> &BTreeMap<u32, bool> {
        &self.parliament_history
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
        let Some(owner) = &province.owner else {
            return Some(false);
        };
        (self.state.colonies().active_colonies.contains_key(&id)
            || self.colony_history(id).is_some_and(|history| {
                history.is_city == Some(false) && !province.cores.contains(owner)
            }))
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

    /// 返回指定省份当前公开的修正和气候，附带内容声明的图标基名。
    pub fn colony_modifiers(&self, id: u32) -> impl Iterator<Item = (&str, Option<&str>)> {
        let climate = self
            .geography
            .province_view
            .geography
            .weather
            .climate
            .get(&id);
        self.state
            .script_state()
            .province_modifiers
            .get(&id)
            .into_iter()
            .flatten()
            .filter(move |entry| !entry.hidden && Some(&entry.id) != climate)
            .map(|entry| &entry.id)
            .chain(climate)
            .map(|key| (key.as_str(), self.province_modifier_picture(key)))
    }

    /// 返回省份修正 `id` 在当前内容中声明的图标基名；未声明 picture 时返回 None。
    pub fn province_modifier_picture(&self, id: &str) -> Option<&str> {
        self.geography
            .province_view
            .modifier_pictures
            .get(id)
            .map(String::as_str)
    }

    pub fn religion_icon(&self, religion: &str) -> Option<u32> {
        self.religion_icons.get(religion).copied()
    }

    /// 返回指定属国类型在游戏内容中声明的图标名。
    pub fn subject_type_sprite(&self, kind: &str) -> Option<&str> {
        let sprite = &self.names.subject_presentations.get(kind)?.sprite;
        (!sprite.is_empty()).then_some(sprite.as_str())
    }

    pub fn display_name(&self, key: &str) -> String {
        self.names.display_name(&self.state, key)
    }

    /// 已载入的英文界面文本。没有这个键就空着，不退回键名本身。
    pub fn loaded_text(&self, key: &str) -> Option<&str> {
        self.names.current_text(&self.state, key)
    }

    /// 选国家外交名单。关系名来自已载入的英文，后面是对方国名。
    pub fn diplomacy_lines(&self, tag: &str) -> Vec<String> {
        let Some(presentation) = self.country_presentation(tag) else {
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
        self.loaded_text(&format!("building_{id}"))
            .unwrap_or(id)
            .to_owned()
    }

    /// 根据当前拥有者查询省名；无专名时使用该省的本地化名称。
    pub fn province_name(&self, id: u32) -> String {
        if let Some(name) = self.state.script_province_name(id) {
            return self.loaded_text(name).unwrap_or(name).to_owned();
        }
        if let Some(name) = self.state.province_name_override(id) {
            return name.to_owned();
        }
        self.state
            .province_owner(id)
            .and_then(|owner| self.geography.province_view.name(owner, id))
            .map(str::to_owned)
            .unwrap_or_else(|| self.geography.province_name(id))
    }

    /// 返回指定国家政体在州窗口中使用的帕夏、耶尼切里入口；无对应改革时两者都隐藏。
    pub fn state_view_actions(&self, tag: &str) -> (bool, bool) {
        (
            self.state
                .government_flag(tag, "has_pashas")
                .unwrap_or(false),
            self.state
                .government_flag(tag, "has_janissaries")
                .unwrap_or(false),
        )
    }

    pub fn country_color(&self, tag: &str) -> Option<[u8; 3]> {
        let country = self.state.country(tag)?;
        country
            .override_color
            .or_else(|| country.dynamic_meta.as_ref().map(|meta| meta.color_rgb))
            .or_else(|| self.geography.country_defs.colors.get(tag).copied())
    }

    pub fn country_history_has_conflicts(&self, tag: &str) -> bool {
        self.country_history_conflicts.contains(tag)
    }

    /// 只汇总地图上实际存在的本国省份，排除废弃定义和仅有控制权的省份。
    pub fn country_summary(&self, tag: &str) -> Option<CountrySummary> {
        self.state.country(tag)?;
        let mut summary = CountrySummary::default();
        for id in self.geography.map.mapped_province_ids() {
            let province = self.state.province(*id).expect("mapped province");
            if province.owner.as_deref() == Some(tag) {
                summary.add(province, self.state.province_fort_level(*id));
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

fn region_names(
    table: &BTreeMap<u32, augustus_core::script::ProvinceGeography>,
) -> BTreeMap<String, augustus_core::script::GeoKind> {
    use augustus_core::script::GeoKind::{Area, Continent, Region, Superregion};
    let mut names = BTreeMap::new();
    for geography in table.values() {
        for (kind, name) in [
            (Area, &geography.area),
            (Region, &geography.region),
            (Superregion, &geography.superregion),
            (Continent, &geography.continent),
        ] {
            if let Some(name) = name {
                names.entry(name.clone()).or_insert(kind);
            }
        }
    }
    names
}

fn read_government_progress_rules(
    defines: &crate::Defines,
) -> Result<augustus_core::GovernmentProgressRules, Error> {
    let mut rules = augustus_core::GovernmentProgressRules::default();
    let read = |key: &str, target: &mut i64| -> Result<(), Error> {
        let Some(value) = defines.money("NGovernment", key)? else {
            return Ok(());
        };
        let scaled = value
            .checked_mul(augustus_core::Money::from(1000))
            .map(|value| value.round())
            .ok_or_else(|| {
                Error::invalid(
                    defines.source_path("NGovernment", key),
                    format!("NGovernment.{key} overflows its supported range"),
                )
            })?;
        let converted = i64::try_from(scaled)
            .ok()
            .filter(|value| *value >= 0)
            .ok_or_else(|| {
                Error::invalid(
                    defines.source_path("NGovernment", key),
                    format!("NGovernment.{key} must be a nonnegative number within range"),
                )
            })?;
        *target = converted;
        Ok(())
    };
    read("GOVERNMENT_REFORM_BASE_COST", &mut rules.base_cost_milli)?;
    read(
        "GOVERNMENT_REFORM_COST_INCREASE",
        &mut rules.cost_increase_milli,
    )?;
    read(
        "GOVERNMENT_REFORM_CHANGE_PROGRESS_COST",
        &mut rules.change_progress_cost_milli,
    )?;
    read(
        "GOVERNMENT_REFORM_YEARLY_BASE_PROGRESS",
        &mut rules.yearly_base_progress_milli,
    )?;
    read(
        "GOVERNMENT_REFORM_HISTORIC_AUTONOMY",
        &mut rules.historic_autonomy_permille,
    )?;
    rules.development_scale = match defines.money("NCountry", "COUNTRY_DEVELOPMENT_SCALE")? {
        Some(value) => {
            if value != value.trunc() {
                return Err(Error::invalid(
                    defines.source_path("NCountry", "COUNTRY_DEVELOPMENT_SCALE"),
                    "NCountry.COUNTRY_DEVELOPMENT_SCALE must be an integer",
                ));
            }
            i64::try_from(value)
                .ok()
                .filter(|value| *value >= 0)
                .ok_or_else(|| {
                    Error::invalid(
                        defines.source_path("NCountry", "COUNTRY_DEVELOPMENT_SCALE"),
                        "NCountry.COUNTRY_DEVELOPMENT_SCALE must be a nonnegative integer",
                    )
                })?
        }
        None => 0,
    };
    Ok(rules)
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

/// 无国家兵种资料时，战斗结算使用共享兵种。
fn shared_unit_defaults<'a>(
    groups: &'a BTreeMap<String, history::CountryGroups>,
    historical: &'a BTreeMap<String, Vec<String>>,
) -> Result<(String, &'a [String]), Error> {
    let origin = groups.get("FRA").ok_or_else(|| {
        Error::invalid(
            Path::new("history/countries"),
            "shared combat rules requires FRA history",
        )
    })?;
    let group = origin
        .unit_type
        .clone()
        .or_else(|| origin.technology_group.clone())
        .ok_or_else(|| {
            Error::invalid(
                Path::new("history/countries"),
                "shared combat rules requires FRA unit group",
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
    years: (i16, u32),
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
        let [adm, dip, mil] = technologies.levels_at(&technology_group, years.0, years.1)?;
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
#[path = "../tests/unit/world_company_tests.rs"]
mod company_tests;

#[cfg(test)]
pub(crate) fn policy_test_rules(
    stack: &ContentStack,
) -> (augustus_core::IdeaRules, augustus_core::TechnologyRules) {
    let content = ContentRoot::from_stack(stack);
    let defines = crate::Defines::load(stack).unwrap();
    let ideas = ideas::catalog(&content, &defines)
        .unwrap()
        .compile(&Default::default(), &mut vec![])
        .1;
    let tech = technologies::load(&content)
        .unwrap()
        .into_rules(&defines, DateBounds::from_stack(stack).unwrap())
        .unwrap();
    (ideas, tech)
}
