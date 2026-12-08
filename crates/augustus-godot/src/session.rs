// SPDX-License-Identifier: GPL-3.0-only

use std::{
<<<<<<< Updated upstream
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
=======
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
>>>>>>> Stashed changes
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use augustus_core::{Command, CommandOutcome, GameSpeed, ProvinceKind, SavedGame, Simulation};
use augustus_eu4::{
    content::ContentStack,
    world::{OpeningWorld, START_DATE, TerrainLayers},
};
use godot::{
    classes::{Image, ImageTexture, image::Format},
    prelude::*,
};

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub(crate) struct AugustusSession {
    world: Option<OpeningWorld>,
    opening_state: Option<augustus_core::World>,
    map_colors_changed: bool,
    texture: Option<Gd<ImageTexture>>,
    political_texture: Option<Gd<ImageTexture>>,
    owner_texture: Option<Gd<ImageTexture>>,
    terrain_color: Option<Gd<ImageTexture>>,
    terrain_atlas: Option<Gd<ImageTexture>>,
    terrain_index: Option<Gd<ImageTexture>>,
    water_color: Option<Gd<ImageTexture>>,
    water_detail: Option<Gd<ImageTexture>>,
    country_border: Option<Gd<ImageTexture>>,
    province_border: Option<Gd<ImageTexture>>,
    surface_details: Option<crate::terrain_textures::SurfaceTextures>,
    preparing_map: Arc<AtomicBool>,
    scenario: Option<JoinHandle<Result<Scenario, String>>>,
    recent_openings: std::collections::VecDeque<OpeningWorld>,
    preview_owners: Vec<u32>,
    ink_owners: Vec<u32>,
    ink_groups: Vec<u32>,
    bookmark_ink: BTreeMap<String, augustus_eu4::map::InkLayout>,
    opening_ink: Option<augustus_eu4::map::InkLayout>,
    preview_date: String,
    ink_ground: crate::ink_fit::Ground,
    preview_pixels: Vec<u8>,
    committed_pixels: Vec<u8>,
    lettering: Option<JoinHandle<augustus_eu4::map::InkLayout>>,
    opening: Option<JoinHandle<Result<PreparedOpening, String>>>,
    // 渲染编号只在本次载入内使用；核心国家身份仍然是标签。
    country_render_ids: BTreeMap<String, u32>,
    // 玩家身份只在正式开局时确定，与地图上的浏览选择分开保存。
    player_country: Option<String>,
    simulation: Option<Simulation>,
    game_directory: String,
    // 军队标签的上次指纹。跨日只为变了的军队重建字典。
    army_marker_fp: HashMap<u32, u64>,
    shared: Arc<RwLock<SessionSharedState>>,
}

#[derive(Debug, Default)]
struct SessionSharedState {
    game_directory: String,
}

#[godot_api]
impl AugustusSession {
    #[func]
    fn load_opening(&mut self, game_dir: GString) -> GString {
        self.load_map(game_dir)
    }

    #[func]
    fn validate_eu4_dir(&self, dir: GString) -> VarDictionary {
        let validation = augustus_eu4::assets::install::validate_eu4_install(Path::new(
            dir.to_string().as_str(),
        ));
        let mut result = VarDictionary::new();
        result.set("valid", validation.valid);
        result.set("root", validation.root.display().to_string().as_str());
        let mut missing = Array::<GString>::new();
        for path in validation.missing {
            missing.push(path.display().to_string().as_str());
        }
        let mut errors = Array::<GString>::new();
        for error in validation.errors {
            errors.push(error.as_str());
        }
        result.set("missing", &missing);
        result.set("errors", &errors);
        result
    }

    #[func]
    fn load_map(&mut self, game_dir: GString) -> GString {
        let prepared = match PreparedOpening::read(game_dir.to_string(), &map_cache_dir(), || {}) {
            Ok(prepared) => prepared,
            Err(error) => return error.to_string().as_str().into(),
        };
        self.install_world(prepared)
    }

    /// 在工作线程读取指定 EU4 目录并准备地图像素，返回空串或启动错误。
    #[func]
    fn begin_opening(&mut self, game_dir: GString) -> GString {
        if self.opening.is_some() {
            return "已有开局正在载入".into();
        }
        let directory = game_dir.to_string();
        let cache_dir = map_cache_dir();
        self.preparing_map.store(false, Ordering::Relaxed);
        let preparing_map = Arc::clone(&self.preparing_map);
        match thread::Builder::new()
            .name("eu4-opening".into())
            .spawn(move || {
                PreparedOpening::read(directory, &cache_dir, || {
                    preparing_map.store(true, Ordering::Relaxed)
                })
            }) {
            Ok(task) => {
                self.opening = Some(task);
                GString::new()
            }
            Err(error) => error.to_string().as_str().into(),
        }
    }

    /// 移交本次开局或读档的地表高度与树种 Image；地表构建完即可释放 CPU 图像。
    #[func]
    fn take_landscape_images(&mut self) -> VarDictionary {
        self.surface_details
            .as_mut()
            .map_or_else(VarDictionary::new, |details| {
                std::mem::take(&mut details.landscape_images)
            })
    }

    /// 返回后台当前工作的 EU4 本地化键，供启动页按真实阶段更新。
    #[func]
    fn opening_stage_key(&self) -> GString {
        if self.preparing_map.load(Ordering::Relaxed) {
            "LOAD_GFX_PDXMAP_TERRAIN".into()
        } else {
            "CREATING_THE_WORLD".into()
        }
    }

    /// 返回工作线程是否已退出；没有待提交的开局时返回 false。
    #[func]
    fn opening_is_prepared(&self) -> bool {
        self.opening.as_ref().is_some_and(JoinHandle::is_finished)
    }

    /// 在 Godot 主线程提交已准备的开局与 GPU 纹理，返回空串或错误。
    #[func]
    fn finish_opening(&mut self) -> GString {
        if !self.opening_is_prepared() {
            return "开局数据尚未准备好".into();
        }
        match self.opening.take().expect("开局线程存在").join() {
            Ok(Ok(prepared)) => self.install_world(prepared),
            Ok(Err(error)) => error.as_str().into(),
            Err(_) => "开局载入线程意外退出".into(),
        }
    }

    /// 同步按日期更新省级归属和填色；两格 RGBA 分别存一省的所有者、显示色。
    #[func]
    fn preview_scenario(&mut self, date: GString) -> VarDictionary {
        let mut result = VarDictionary::new();
        let Some(world) = &self.world else {
            return result;
        };
        let Ok((owners, mut colors)) = world.political_preview(&date.to_string()) else {
            return result;
        };
        let mut pixels = vec![0u8; (owners.len() * 2).div_ceil(256) * 1024];
        let mut first = BTreeMap::<u32, u32>::new();
        for &id in world.map().mapped_province_ids() {
            let n = owners[id as usize];
            if n != 0 {
                first.entry(n).or_insert(id);
            }
        }
        let mut anchors = VarDictionary::new();
        for (n, id) in first {
            anchors.set(world.historical_tag(n), id as i64);
        }
        let mut display = owners.clone();
        for (id, n) in world.wasteland_fills(|i| Some(owners[i as usize]).filter(|&n| n != 0)) {
            display[id as usize] = n;
            if let Some(rgb) = world.country_color(world.historical_tag(n)) {
                colors[id as usize][..3].copy_from_slice(&rgb);
            }
        }
        for ((pixel, owner), color) in pixels.chunks_exact_mut(8).zip(&display).zip(colors) {
            pixel[..4].copy_from_slice(&owner.to_le_bytes());
            pixel[4..].copy_from_slice(&color);
        }
        self.preview_date = date.to_string();
        self.preview_owners = owners;
        result.set("colors", &PackedByteArray::from(pixels.as_slice()));
        result.set("landed", &anchors);
        self.preview_pixels = pixels;
        result
    }

    #[func]
    fn end_scenario_preview(&mut self) {
        self.preview_date.clear();
        self.preview_owners.clear();
    }

    #[func]
    fn begin_scenario(&mut self, date: GString) -> GString {
        let Some(world) = &self.world else {
            return "请先载入地图".into();
        };
        if self.scenario.is_some() || self.simulation.is_some() {
            return "当前不能切换剧本".into();
        }
        let geography = world.shared_geography();
        let stack = augustus_eu4::content::ContentStack::single_base(std::path::PathBuf::from(
            &self.game_directory,
        ));
        let date = date.to_string();
        let redraw = self.preview_pixels.is_empty() || self.preview_pixels != self.committed_pixels;
        let cached = self
            .recent_openings
            .iter()
            .position(|w| w.start_date().to_string() == date)
            .and_then(|i| self.recent_openings.remove(i));
        match thread::Builder::new()
            .name("eu4-scenario".into())
            .spawn(move || {
                let world = match cached {
                    Some(w) => w,
                    None => OpeningWorld::from_geography(&stack, geography, &date)
                        .map_err(|e| e.to_string())?,
                };
                let ids = country_render_ids(&world);
                let (owners, colors, _) = if redraw {
                    paint_maps(&world, &ids, false)
                } else {
                    Default::default()
                };
                Ok(Scenario {
                    world,
                    ids,
                    owners,
                    colors,
                })
            }) {
            Ok(task) => {
                self.scenario = Some(task);
                GString::new()
            }
            Err(e) => e.to_string().as_str().into(),
        }
    }

    #[func]
    fn scenario_ready(&self) -> bool {
        self.scenario.as_ref().is_some_and(JoinHandle::is_finished)
    }

    #[func]
    fn finish_scenario(&mut self, apply: bool) -> GString {
        if !self.scenario_ready() {
            return "剧本尚未就绪".into();
        }
        let result = self.scenario.take().unwrap().join();
        if !apply {
            return GString::new();
        }
        let data = match result {
            Ok(Ok(data)) => data,
            Ok(Err(e)) => return e.as_str().into(),
            Err(_) => return "剧本读取线程意外退出".into(),
        };
        let size = data.world.map().summary();
        let image = |bytes: &[u8]| {
            Image::create_from_data(
                size.width as i32,
                size.height as i32,
                false,
                Format::RGBA8,
                &PackedByteArray::from(bytes),
            )
        };
        if !data.owners.is_empty() {
            let (Some(owners), Some(colors), Some(ot), Some(ct)) = (
                image(&data.owners),
                image(&data.colors),
                &mut self.owner_texture,
                &mut self.political_texture,
            ) else {
                return "无法更新剧本地图".into();
            };
            ot.update(&owners);
            ct.update(&colors);
        }
        self.committed_pixels = std::mem::take(&mut self.preview_pixels);
        if let Some(old) = self.world.replace(data.world) {
            self.recent_openings.push_back(old);
            if self.recent_openings.len() > 3 {
                self.recent_openings.pop_front();
            }
        }
        self.country_render_ids = data.ids;
        self.opening_state = None;
        self.map_colors_changed = false;
        self.army_marker_fp.clear();
        GString::new()
    }

    /// 结束本局并恢复选国初始状态，地形、纹理与安装目录继续由本会话持有。
    #[func]
    fn return_to_opening(&mut self) {
        if let (Some(world), Some(initial)) = (&mut self.world, self.opening_state.take()) {
            *world.state_mut() = initial;
        }
        self.player_country = None;
        self.simulation = None;
        self.army_marker_fp.clear();
        if self.map_colors_changed {
            self.refresh_map_colors();
            self.map_colors_changed = false;
        }
    }

    #[func]
    fn get_game_directory(&self) -> GString {
        self.game_directory.as_str().into()
    }

    #[func]
    fn save_game(&self, path: GString) -> GString {
        let (Some(world), Some(simulation), Some(player)) =
            (&self.world, &self.simulation, &self.player_country)
        else {
            return "请先开始游戏".into();
        };
        let save = crate::save::SaveFile::new(
            self.game_directory.clone(),
            world.start_date(),
            SavedGame::capture(world.state(), simulation, player),
        );
        match save.write(Path::new(&path.to_string())) {
            Ok(()) => GString::new(),
            Err(error) => error.as_str().into(),
        }
    }

    #[func]
    fn load_saved_game(&mut self, path: GString) -> GString {
        match self.restore_saved_game(Path::new(&path.to_string())) {
            Ok(()) => GString::new(),
            Err(error) => error.as_str().into(),
        }
    }

    /// 只有地图上拥有领土的国家可以开局；开始后不能通过浏览或重复调用换国。
    #[func]
    fn start_game(&mut self, tag: GString) -> GString {
        if self.player_country.is_some() {
            return "游戏已经开始，玩家国家不能更改".into();
        }
        let Some(world) = &self.world else {
            return "请先载入开局".into();
        };
        let tag = tag.to_string();
        let Some(summary) = world.country_summary(&tag) else {
            return "请选择有效的国家".into();
        };
        if summary.provinces == 0 {
            return "只能选择开局时拥有领土的国家".into();
        }
        self.opening_state = Some(world.state().clone());
        self.player_country = Some(tag);
        self.simulation = Some(Simulation::new(world.start_date()));
        GString::new()
    }

    /// 日期、暂停与倍速都来自同一个核心时钟，界面只读取结果。
    #[func]
    fn get_clock_state(&self) -> VarDictionary {
        let Some(simulation) = &self.simulation else {
            return VarDictionary::new();
        };
        let clock = simulation.clock();
        let mut state = VarDictionary::new();
        state.set("date", clock.date().to_string().as_str());
        state.set("paused", clock.is_paused());
        state.set("speed", i64::from(clock.speed().multiplier()));
        state
    }

    /// 供可见行军部队共享，每帧只读一个浮点值，不重建时钟或军队字典。
    #[func]
    fn movement_day_fraction(&self) -> f64 {
        self.simulation
            .as_ref()
            .map_or(0., |s| s.clock().day_fraction())
    }

    #[func]
    fn set_game_paused(&mut self, paused: bool) {
        if let Some(simulation) = &mut self.simulation {
            simulation.set_paused(paused);
        }
    }

    #[func]
    fn set_game_speed(&mut self, multiplier: i64) -> GString {
        let Some(speed) = u32::try_from(multiplier)
            .ok()
            .and_then(GameSpeed::from_multiplier)
        else {
            return "只支持 1×、2×、4×、8× 倍速".into();
        };
        let Some(simulation) = &mut self.simulation else {
            return "请先开始游戏".into();
        };
        simulation.set_speed(speed);
        GString::new()
    }

    /// 只传入单调时钟的实际经过时间，返回推进与渲染刷新信息。
    #[func]
    fn advance_time(&mut self, elapsed_usec: i64) -> VarDictionary {
        let mut result = VarDictionary::new();
        result.set("advanced", false);
        result.set("control_changed", false);
        let dirty_provinces = PackedInt64Array::new();
        result.set("dirty_provinces", &dirty_provinces);
        let Ok(elapsed) = u64::try_from(elapsed_usec) else {
            return result;
        };
        let player = self.player_country.clone();
        let (advanced, control_changed) = {
            let (Some(simulation), Some(world)) = (&mut self.simulation, &mut self.world) else {
                return result;
            };
            // 玩家标签只用来排除本人。敌国命令仍走核心里的招募、行军与和谈接口。
            let advanced = simulation.advance_one_day_for(
                world.state_mut(),
                Duration::from_micros(elapsed),
                player.as_deref(),
            ) > 0;
            let control_changed = world.state_mut().take_control_changed();
            (advanced, control_changed)
        };
        if control_changed {
            self.refresh_map_colors();
        }
        result.set("advanced", advanced);
        result.set("control_changed", control_changed);
        result
    }

    #[func]
    fn get_country_manpower(&self, tag: GString) -> VarDictionary {
        self.world
            .as_ref()
            .map_or_else(VarDictionary::new, |world| {
                crate::manpower::info(world, &tag.to_string())
            })
    }

    #[func]
    fn get_country_finances(&self, tag: GString) -> VarDictionary {
        self.world
            .as_ref()
            .map_or_else(VarDictionary::new, |world| {
                crate::info::country_finances(world, &tag.to_string())
            })
    }

    #[func]
    fn get_construction_info(&self, id: i64) -> VarDictionary {
        let (Some(world), Ok(id)) = (&self.world, u32::try_from(id)) else {
            return VarDictionary::new();
        };
        let date = self.simulation.as_ref().map_or_else(
            || world.start_date(),
            |simulation| simulation.clock().date(),
        );
        crate::construction::construction_info(world, id, self.player_country.as_deref(), date)
    }

<<<<<<< Updated upstream
=======
    /// Commands always act on behalf of the active player.
    #[func]
    fn dispatch_command(&mut self, kind: GString, args: VarDictionary) -> VarDictionary {
        let (Some(world), Some(simulation), Some(country)) =
            (&mut self.world, &self.simulation, &self.player_country)
        else {
            return bridge_command_failure(BridgeCommandError::NotStarted);
        };
        let command = match parse_player_command(&kind.to_string(), country, |name| {
            dispatch_arg(args.get(name)?)
        }) {
            Ok(command) => command,
            Err(error) => return bridge_command_failure(error),
        };
        let outcome = match world
            .state_mut()
            .execute(command, simulation.clock().date())
        {
            Ok(outcome) => outcome,
            Err(error) => {
                return command_response(
                    false,
                    error.error_code(),
                    &crate::error_text::command(&error),
                    VarDictionary::new(),
                );
            }
        };
        if world.state_mut().take_control_changed() {
            self.refresh_map_colors();
        }
        let mut payload = VarDictionary::new();
        if let CommandOutcome::ArmySplit { new_army_id } = outcome {
            payload.set("new_army_id", i64::from(new_army_id));
        }
        command_response(true, "", "", payload)
    }

>>>>>>> Stashed changes
    #[func]
    fn start_construction(&mut self, id: i64, building: GString) -> GString {
        let (Some(world), Some(simulation), Some(country)) =
            (&mut self.world, &self.simulation, &self.player_country)
        else {
            return "请先开始游戏".into();
        };
        let Ok(id) = u32::try_from(id) else {
            return "请选择有效的省份".into();
        };
        let command = Command::StartConstruction {
            country: country.clone(),
            province: id,
            building: building.to_string(),
        };
        match world
            .state_mut()
            .execute(command, simulation.clock().date())
        {
            Ok(_) => GString::new(),
            Err(error) => crate::error_text::command(&error).as_str().into(),
        }
    }

    #[func]
    fn get_player_country(&self) -> GString {
        self.player_country.as_deref().unwrap_or("").into()
    }

    #[func]
    fn start_recruitment(&mut self, province: i64, kind: GString) -> GString {
        let (Some(world), Some(simulation), Some(country)) =
            (&mut self.world, &self.simulation, &self.player_country)
        else {
            return "请先开始游戏".into();
        };
        let Ok(province) = u32::try_from(province) else {
            return "请选择有效的省份".into();
        };
        let Some(kind) = crate::military::parse_unit_kind(kind.to_string().as_str()) else {
            return "请选择有效的兵种".into();
        };
        let command = Command::StartRecruitment {
            country: country.clone(),
            province,
            kind,
        };
        match world
            .state_mut()
            .execute(command, simulation.clock().date())
        {
            Ok(_) => GString::new(),
            Err(error) => crate::error_text::command(&error).as_str().into(),
        }
    }

    #[func]
    fn get_recruitment_info(&self, province: i64) -> VarDictionary {
        let (Some(world), Ok(province)) = (&self.world, u32::try_from(province)) else {
            return VarDictionary::new();
        };
        let date = self.simulation.as_ref().map_or_else(
            || world.start_date(),
            |simulation| simulation.clock().date(),
        );
        crate::military::recruitment_info(world, province, self.player_country.as_deref(), date, None)
    }

    #[func]
    fn get_recruitment_panel(&self, province: i64, selected: VarDictionary) -> VarDictionary {
        let (Some(world), Ok(province)) = (&self.world, u32::try_from(province)) else {
            return VarDictionary::new();
        };
        let date = self.simulation.as_ref().map_or(world.start_date(), |s| s.clock().date());
        crate::military::recruitment_info(world, province, self.player_country.as_deref(), date, Some(&selected))
    }

    #[func]
    fn has_army(&self, id: i64) -> bool {
        self.world.as_ref().is_some_and(|w| u32::try_from(id).is_ok_and(|id| w.state().armies().contains_key(&id)))
    }

    #[func]
    fn get_army_order(&self, id: i64) -> VarDictionary {
        let mut data = VarDictionary::new();
        let Some(world) = &self.world else { return data; };
        let Some(army) = u32::try_from(id).ok().and_then(|id| world.state().armies().get(&id)) else { return data; };
        data.set("id", id);
        data.set("position", crate::movement::anchor(world, army.province));
        data.set("retreating", army.is_retreating());
        if let Some(m) = &army.movement {
            let date = self.simulation.as_ref().map_or(world.start_date(), |s| s.clock().date());
            data.set("movement", &crate::movement::details(world, m, date));
            data.set("destination_position", crate::movement::anchor(world, m.current_leg().to));
        } else {
            data.set("movement", &Variant::nil());
        }
        data
    }

    #[func]
    fn get_player_military_info(&self) -> VarDictionary {
        let (Some(world), Some(simulation), Some(country)) =
            (&self.world, &self.simulation, &self.player_country)
        else {
            return VarDictionary::new();
        };
        crate::military_overview::info(world, country, simulation.clock().date())
    }

    #[func]
    fn get_army_info(&self, id: i64) -> VarDictionary {
        self.world
            .as_ref()
            .and_then(|world| {
                let army = world.state().armies().get(&u32::try_from(id).ok()?)?;
                let date = self.simulation.as_ref().map_or_else(
                    || world.start_date(),
                    |simulation| simulation.clock().date(),
                );
                Some(crate::military::army_info(
                    world,
                    army,
                    date,
                    self.player_country.as_deref(),
                ))
            })
            .unwrap_or_default()
    }

    #[func]
    fn cancel_recruitment(&mut self, province: i64, order_id: i64) -> GString {
        let (Some(world), Some(simulation), Some(country)) =
            (&mut self.world, &self.simulation, &self.player_country)
        else {
            return "请先开始游戏".into();
        };
        let (Ok(province), Ok(order_id)) = (u32::try_from(province), u32::try_from(order_id))
        else {
            return "请选择有效的招募订单".into();
        };
        let command = Command::CancelRecruitment {
            country: country.clone(),
            province,
            order_id: u64::from(order_id),
        };
        match world
            .state_mut()
            .execute(command, simulation.clock().date())
        {
            Ok(_) => GString::new(),
            Err(error) => crate::error_text::command(&error).as_str().into(),
        }
    }

    #[func]
    fn get_army_counter(&self, id: i64) -> VarDictionary {
        let Some(world) = &self.world else { return VarDictionary::new(); };
        let army = u32::try_from(id).ok().and_then(|id| world.state().armies().get(&id));
        army.map_or_else(VarDictionary::new, |a| crate::military::counter_info(world, a, self.player_country.as_deref()))
    }

    #[func]
    fn army_counter_locations(&self, bounds: Rect2) -> Array<VarDictionary> {
        let mut rows = Array::new();
        let Some(world) = &self.world else { return rows; };
        let width = world.map().summary().width as f32;
        let half = bounds.size * 0.5;
        let center = bounds.position + half;
        for army in world.state().armies().values() {
            let anchor = crate::movement::anchor(world, army.province);
            let dx = (anchor.x - center.x + width * 0.5).rem_euclid(width) - width * 0.5;
            if half.x > 0.0 && (dx.abs() > half.x || (anchor.y - center.y).abs() > half.y) {
                continue;
            }
            let mut row = VarDictionary::new();
            row.set("id", i64::from(army.id()));
            row.set("province", i64::from(army.province));
            row.set("position", anchor);
            rows.push(&row);
        }
        rows
    }

    #[func]
    fn get_army_markers(&self) -> Array<VarDictionary> {
        self.world.as_ref().map_or_else(Array::new, |world| {
            let date = self.simulation.as_ref().map_or_else(
                || world.start_date(),
                |simulation| simulation.clock().date(),
            );
            crate::military::markers(world, date, self.player_country.as_deref())
        })
    }

    /// 只为指纹变了或调用方标明在屏幕内的军队建字典。其余军队不进入返回值。
    #[func]
    fn changed_army_markers(&mut self, visible: Array<i64>) -> VarDictionary {
        let Some(world) = &self.world else {
            return VarDictionary::new();
        };
        let date = self.simulation.as_ref().map_or_else(
            || world.start_date(),
            |simulation| simulation.clock().date(),
        );
        let player = self.player_country.clone();
        let on_screen: HashSet<u32> = visible
            .iter_shared()
            .filter_map(|id| u32::try_from(id).ok())
            .collect();
<<<<<<< Updated upstream
=======
        let mut status_by_country = BTreeMap::new();
        let current_fingerprints: Vec<_> = world
            .state()
            .armies()
            .values()
            .map(|army| {
                let (max, stance) = *status_by_country
                    .entry(army.country.as_str())
                    .or_insert_with(|| (
                        world.state().country_morale_milli(&army.country),
                        crate::military::stance(world, player.as_deref(), &army.country),
                    ));
                (
                    army.id(),
                    crate::military::marker_fingerprint(army, date, max, stance),
                )
            })
            .collect();
        let diff = crate::map_renderer::diff_army_markers(
            &mut self.army_marker_fp,
            &current_fingerprints,
            &on_screen,
        );
        let changed: HashSet<u32> = diff.changed.into_iter().collect();
>>>>>>> Stashed changes
        let mut markers: Array<VarDictionary> = Array::new();
        let mut seen = HashSet::new();
        for army in world.state().armies().values() {
            let id = army.id();
            seen.insert(id);
            let fingerprint = crate::military::marker_fingerprint(army, date);
            let changed = self.army_marker_fp.get(&id).copied() != Some(fingerprint);
            if !changed && !on_screen.contains(&id) {
                continue;
            }
            self.army_marker_fp.insert(id, fingerprint);
            markers.push(&crate::military::one_marker(
                world,
                army,
                date,
                player.as_deref(),
            ));
        }
        let mut removed = PackedInt64Array::new();
        self.army_marker_fp.retain(|id, _| {
            let keep = seen.contains(id);
            if !keep {
                removed.push(i64::from(*id));
            }
            keep
        });
        let mut result = VarDictionary::new();
        result.set("markers", &markers);
        result.set("removed", &removed);
        result
    }

    #[func]
    fn move_army(&mut self, id: i64, destination: i64) -> GString {
        let (Some(world), Some(simulation), Some(country)) =
            (&mut self.world, &self.simulation, &self.player_country)
        else {
            return "请先开始游戏".into();
        };
        let (Ok(id), Ok(destination)) = (u32::try_from(id), u32::try_from(destination)) else {
            return "请选择有效的军队和目标省份".into();
        };
        let command = Command::MoveArmy {
            country: country.clone(),
            army_id: id,
            destination,
        };
        match world
            .state_mut()
            .execute(command, simulation.clock().date())
        {
            Ok(_) => GString::new(),
            Err(error) => crate::error_text::command(&error).as_str().into(),
        }
    }

    #[func]
    fn retreat_army(&mut self, id: i64) -> GString {
        let (Some(world), Some(simulation), Some(country)) =
            (&mut self.world, &self.simulation, &self.player_country)
        else {
            return "请先开始游戏".into();
        };
        let Ok(id) = u32::try_from(id) else {
            return "请选择有效的军队".into();
        };
        let command = Command::RetreatArmy {
            country: country.clone(),
            army_id: id,
        };
        match world
            .state_mut()
            .execute(command, simulation.clock().date())
        {
            Ok(_) => GString::new(),
            Err(error) => crate::error_text::command(&error).as_str().into(),
        }
    }

    #[func]
    fn stop_army(&mut self, id: i64) -> GString {
        let (Some(world), Some(country)) = (&mut self.world, &self.player_country) else {
            return "请先开始游戏".into();
        };
        let Ok(id) = u32::try_from(id) else {
            return "请选择有效的军队".into();
        };
        let command = Command::StopArmy {
            country: country.clone(),
            army_id: id,
        };
        let date = world.start_date();
        match world.state_mut().execute(command, date) {
            Ok(_) => GString::new(),
            Err(error) => crate::error_text::command(&error).as_str().into(),
        }
    }

    #[func]
    fn get_army_disband_info(&self, id: i64) -> VarDictionary {
        let error = |message: &str| {
            let mut info = VarDictionary::new();
            info.set("error", message);
            info
        };
        let (Some(world), Some(country)) = (&self.world, &self.player_country) else {
            return error("请先开始游戏");
        };
        let Ok(id) = u32::try_from(id) else {
            return error("请选择有效的军队");
        };
        crate::organization::disband_info(world, id, country)
    }

    #[func]
    fn disband_army(&mut self, id: i64) -> GString {
        let (Some(world), Some(country)) = (&mut self.world, &self.player_country) else {
            return "请先开始游戏".into();
        };
        let Ok(id) = u32::try_from(id) else {
            return "请选择有效的军队".into();
        };
        let command = Command::DisbandArmy {
            country: country.clone(),
            army_id: id,
        };
        let date = world.start_date();
        match world.state_mut().execute(command, date) {
            Ok(_) => GString::new(),
            Err(error) => crate::error_text::command(&error).as_str().into(),
        }
    }

    #[func]
    fn get_army_organization_info(&self, id: i64) -> VarDictionary {
        let (Some(world), Ok(id)) = (&self.world, u32::try_from(id)) else {
            return VarDictionary::new();
        };
        crate::organization::info(world, id, self.player_country.as_deref())
    }

    #[func]
    fn merge_armies(&mut self, target: i64, sources: PackedInt64Array) -> GString {
        let (Some(world), Some(country)) = (&mut self.world, &self.player_country) else {
            return "请先开始游戏".into();
        };
        let sources: Result<Vec<_>, _> = sources
            .as_slice()
            .iter()
            .copied()
            .map(u32::try_from)
            .collect();
        let (Ok(target), Ok(sources)) = (u32::try_from(target), sources) else {
            return "请选择有效的军队".into();
        };
        let command = Command::MergeArmies {
            country: country.clone(),
            target,
            sources,
        };
        let date = world.start_date();
        match world.state_mut().execute(command, date) {
            Ok(_) => GString::new(),
            Err(error) => crate::error_text::command(&error).as_str().into(),
        }
    }

    #[func]
    fn split_army(&mut self, id: i64, count: i64) -> VarDictionary {
        let result = (|| {
            let (Some(world), Some(country)) = (&mut self.world, &self.player_country) else {
                return Err("请先开始游戏".to_owned());
            };
            let id = u32::try_from(id).map_err(|_| "请选择有效的军队".to_owned())?;
            let count = usize::try_from(count).map_err(|_| "请选择有效的团数".to_owned())?;
            let command = Command::SplitArmy {
                country: country.clone(),
                army_id: id,
                count,
            };
            let date = world.start_date();
            match world.state_mut().execute(command, date) {
                Ok(CommandOutcome::ArmySplit { new_army_id }) => Ok(new_army_id),
                Ok(CommandOutcome::Applied) => Err("军队拆分结果无效".to_owned()),
                Err(error) => Err(crate::error_text::command(&error)),
            }
        })();
        crate::organization::split_result(result)
    }

    #[func]
    fn get_land_neighbors(&self, province: i64) -> Array<VarDictionary> {
        let (Some(world), Ok(province)) = (&self.world, u32::try_from(province)) else {
            return Array::new();
        };
        crate::movement::neighbors(world, province)
    }

    #[func]
    fn get_map_texture(&self) -> Option<Gd<ImageTexture>> {
        self.texture.clone()
    }

    #[func]
    fn get_political_texture(&self) -> Option<Gd<ImageTexture>> {
        self.political_texture.clone()
    }

    #[func]
    fn get_owner_texture(&self) -> Option<Gd<ImageTexture>> {
        self.owner_texture.clone()
    }

    #[func]
    fn get_terrain_color_texture(&self) -> Option<Gd<ImageTexture>> {
        self.terrain_color.clone()
    }

    #[func]
    fn get_terrain_atlas_texture(&self) -> Option<Gd<ImageTexture>> {
        self.terrain_atlas.clone()
    }

    #[func]
    fn get_terrain_index_texture(&self) -> Option<Gd<ImageTexture>> {
        self.terrain_index.clone()
    }

    #[func]
    fn get_water_color_texture(&self) -> Option<Gd<ImageTexture>> {
        self.water_color.clone()
    }

    #[func]
    fn get_water_detail_texture(&self) -> Option<Gd<ImageTexture>> {
        self.water_detail.clone()
    }

    #[func]
    fn get_country_border_texture(&self) -> Option<Gd<ImageTexture>> {
        self.country_border.clone()
    }

    #[func]
    fn get_province_border_texture(&self) -> Option<Gd<ImageTexture>> {
        self.province_border.clone()
    }

    /// 编号 0 表示无国家，与归属纹理的空白、海洋和无主区域一致。
    #[func]
    fn get_country_render_id(&self, tag: GString) -> i64 {
        self.country_render_ids
            .get(&tag.to_string())
            .copied()
            .map_or(0, i64::from)
    }

    #[func]
    fn get_start_date(&self) -> GString {
        self.world.as_ref().map_or_else(
            || START_DATE.into(),
            |w| w.start_date().to_string().as_str().into(),
        )
    }

    #[func]
    fn get_peace_info(&self, tag: GString) -> VarDictionary {
        let tag = tag.to_string();
        let (Some(world), Some(offerer)) = (&self.world, &self.player_country) else {
            return crate::info::peace_error("请先开始游戏");
        };
        let date = self.simulation.as_ref().map_or_else(
            || world.start_date(),
            |simulation| simulation.clock().date(),
        );
        match world.state().peace_sheet(offerer, &tag, date) {
            Ok(sheet) => crate::info::peace_sheet(&sheet, world, &tag),
            Err(error) => crate::info::peace_error(&error.to_string()),
        }
    }

    #[func]
    fn quote_peace(&self, tag: GString, provinces: PackedInt64Array) -> VarDictionary {
        let tag = tag.to_string();
        let (Some(world), Some(offerer)) = (&self.world, &self.player_country) else {
            return crate::info::peace_error("请先开始游戏");
        };
        let Some(provinces) = province_ids(&provinces) else {
            return crate::info::peace_error("只能割让对方拥有的陆地省份");
        };
        let date = self.simulation.as_ref().map_or_else(
            || world.start_date(),
            |simulation| simulation.clock().date(),
        );
        match world.state().quote_peace(offerer, &tag, &provinces, date) {
            Ok(quote) => crate::info::peace_quote(&quote),
            Err(error) => crate::info::peace_error(&error.to_string()),
        }
    }

    #[func]
    fn make_peace(&mut self, tag: GString, provinces: PackedInt64Array) -> GString {
        let tag = tag.to_string();
        let Some(provinces) = province_ids(&provinces) else {
            return "只能割让对方拥有的陆地省份".into();
        };
        let (Some(world), Some(simulation), Some(offerer)) =
            (&mut self.world, &self.simulation, &self.player_country)
        else {
            return "请先开始游戏".into();
        };
        let command = Command::MakePeace {
            proposer: offerer.clone(),
            target: tag,
            provinces,
        };
        let changed = match world
            .state_mut()
            .execute(command, simulation.clock().date())
        {
            Ok(_) => world.state_mut().take_control_changed(),
            Err(error) => return crate::error_text::command(&error).as_str().into(),
        };
        if changed {
            self.refresh_map_colors();
        }
        GString::new()
    }

    #[func]
    fn declare_war(&mut self, defender: GString) -> GString {
        let defender = defender.to_string();
        let (Some(world), Some(simulation), Some(attacker)) =
            (&mut self.world, &self.simulation, &self.player_country)
        else {
            return "请先开始游戏".into();
        };
        let command = Command::DeclareWar {
            attacker: attacker.clone(),
            defender,
        };
        match world
            .state_mut()
            .execute(command, simulation.clock().date())
        {
            Ok(_) => GString::new(),
            Err(error) => crate::error_text::command(&error).as_str().into(),
        }
    }

    /// 返回该历史日期在地图上有领土的国家标签，用来过滤自选日期的推荐名单。
    #[func]
    fn get_landed_country_tags(&self) -> PackedStringArray {
        let mut tags = PackedStringArray::new();
        if let Some(world) = &self.world {
            let owners: std::collections::BTreeSet<_> = world
                .map()
                .mapped_province_ids()
                .iter()
                .filter_map(|id| world.state().province_owner(*id))
                .map(|c| c.tag())
                .collect();
            for tag in owners {
                tags.push(&GString::from(tag));
            }
        }
        tags
    }

    #[func]
    fn set_ink_ground(
        &mut self,
        cells: Vector2i,
        dimensions: Vector2,
        heights: PackedFloat32Array,
    ) {
        self.ink_ground = crate::ink_fit::Ground {
            cells,
            dimensions,
            heights: heights.as_slice().to_vec(),
        };
    }

    #[func]
    fn fit_ink(
        &self,
        points: PackedVector2Array,
        pivot: Vector2,
        normal: Vector2,
        id: i64,
        countries: bool,
        #[opt(default = 0)] group: i64,
    ) -> Vector3 {
<<<<<<< Updated upstream
        let map = self.world.as_ref().unwrap().map();
        let w = map.summary().width as i32;
        self.ink_ground.fit(points.as_slice(), pivot, normal, |p| {
            let y = p.y.floor() as i32;
            if y < 0 || y >= map.summary().height as i32 {
                return false;
            }
            let n = map.province_ids()[(y * w + (p.x.floor() as i32).rem_euclid(w)) as usize];
            id == i64::from(if countries {
                self.ink_owners[n as usize]
            } else {
                n
            })
        })
=======
        let Some(world) = &self.world else {
            return Vector3::ZERO;
        };
        let map = world.map();
        let width = map.summary().width as usize;
        let (regions, target) = if group != 0 {
            (&self.ink_groups, group)
        } else {
            (&self.ink_owners, id)
        };
        if width == 0 || (countries && regions.is_empty()) {
            return Vector3::ZERO;
        }
        self.ink_ground
            .fit(points.as_slice(), pivot, normal, countries, |p| {
                let y = p.y.floor() as i32;
                if y < 0 || y >= map.summary().height as i32 {
                    return false;
                }
                let x = (p.x.floor() as i64).rem_euclid(width as i64) as usize;
                let Some(&province) = map.province_ids().get(y as usize * width + x) else {
                    return false;
                };
                if countries {
                    i64::from(map.ink_region(x, y as usize, regions)) == target
                } else {
                    i64::from(province) == id
                }
            })
>>>>>>> Stashed changes
    }

    /// 工作线程只持有不可变地理和当次归属；缩放、平移均不提交排版工作。
    #[func]
    fn begin_lettering(&mut self, countries: bool) {
        let Some(world) = &self.world else {
            return;
        };
        let geo = world.shared_geography();
        let owners = if countries {
            let owners = label_owners(world, &self.country_render_ids, &self.preview_owners);
            self.ink_owners.clone_from(&owners);
            Some(owners)
        } else {
            None
        };
        let capitals = owners.as_ref().map_or_else(BTreeMap::new, |owners| {
            if self.preview_date.is_empty() {
                current_capitals(world, owners)
            } else {
                world.label_capitals(&self.preview_date, owners)
            }
        });
        self.lettering = Some(thread::spawn(move || {
            geo.label_layout(owners.as_deref(), &capitals)
        }));
    }

    #[func]
    fn lettering_ready(&self) -> bool {
        self.lettering.as_ref().is_some_and(JoinHandle::is_finished)
    }

    #[func]
    fn finish_lettering(
        &mut self,
        countries: bool,
        #[opt(default = false)] discard: bool,
    ) -> Array<VarDictionary> {
        let mut rows = Array::new();
        let Some(job) = self.lettering.take() else {
            return rows;
        };
<<<<<<< Updated upstream
        let Some(world) = &self.world else {
            return rows;
        };
        let Ok(paths) = job.join() else {
            return rows;
        };
        for path in paths {
            let label = if countries {
                let tag = world.historical_tag(path.id);
                world.loaded_text(tag).unwrap_or(tag).to_owned()
            } else {
                world.province_name(path.id)
            };
            let mut row = VarDictionary::new();
            row.set("text", label.as_str());
            row.set("id", path.id as i64);
            row.set("height", path.height);
            let mut spine = PackedVector2Array::new();
            for [x, y] in path.spine {
                spine.push(Vector2::new(x, y));
=======
        let Ok(layout) = job.join() else {
            return rows;
        };
        if !discard {
            rows = letter_rows(&layout);
            if countries {
                self.ink_groups = layout.groups;
>>>>>>> Stashed changes
            }
        }
        rows
    }

    #[func]
    fn opening_labels(&mut self) -> Array<VarDictionary> {
        let Some(layout) = self.opening_ink.take() else {
            return Array::new();
        };
        let rows = letter_rows(&layout);
        self.ink_groups = layout.groups;
        rows
    }

    #[func]
    fn has_bookmark_labels(&self, date: GString) -> bool {
        self.bookmark_ink.contains_key(&date.to_string())
    }

    #[func]
    fn bookmark_labels(&mut self, date: GString) -> Array<VarDictionary> {
        let Some(layout) = self.bookmark_ink.get(&date.to_string()) else {
            return Array::new();
        };
        self.ink_groups.clone_from(&layout.groups);
        if let Some(world) = &self.world {
            self.ink_owners = label_owners(world, &self.country_render_ids, &self.preview_owners);
        }
        letter_rows(layout)
    }

    #[func]
    fn get_country_count(&self) -> i64 {
        self.world
            .as_ref()
            .map_or(0, |world| world.landed_country_count() as i64)
    }

    /// 信息字典是当前世界的只读结果；未知编号或未载入时返回空字典。
    #[func]
    fn get_province_info(&self, id: i64) -> VarDictionary {
        let (Some(world), Ok(id)) = (self.world.as_ref(), u32::try_from(id)) else {
            return VarDictionary::new();
        };
        crate::info::province_info(world, id)
    }

    #[func]
    fn get_country_preview(&self, tag: GString) -> VarDictionary {
        self.world
            .as_ref()
            .map(|world| crate::info::country_preview(world, &tag.to_string()))
            .unwrap_or_default()
    }

    #[func]
    fn get_map_province_name(&self, id: i64) -> GString {
        self.world
            .as_ref()
            .and_then(|world| {
                Some(GString::from(
                    world.province_name(u32::try_from(id).ok()?).as_str(),
                ))
            })
            .unwrap_or_default()
    }

    #[func]
    fn get_country_info(&self, tag: GString) -> VarDictionary {
        let Some(world) = self.world.as_ref() else {
            return VarDictionary::new();
        };
        let date = self.simulation.as_ref().map_or_else(
            || world.start_date(),
            |simulation| simulation.clock().date(),
        );
        crate::info::country_info(
            world,
            &tag.to_string(),
            self.player_country.as_deref(),
            date,
        )
    }

    /// 返回安装目录中的模型文件及原版比例；按实体名索引，供视图复用网格。
    #[func]
    fn settlement_catalog(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        if let Some(d) = &self.surface_details {
            for (name, model) in &d.settlements.models {
                let mut entry = VarDictionary::new();
                entry.set("file", model.file.as_str());
                entry.set("scale", model.scale);
                out.set(name.as_str(), &entry);
            }
        }
        out
    }

    /// 在首次摆放奇观时检查世界坐标占地：半开像素矩形内必须全是本省且不含海、湖或河岸。
    #[func]
    fn settlement_plot_dry(&self, province: u32, plot: Rect2i) -> bool {
        let (Some(world), Some(surface)) = (&self.world, &self.surface_details) else {
            return false;
        };
        let map = world.map();
        let size = map.summary();
        let (w, h) = (size.width as i32, size.height as i32);
        let end = plot.end();
        if plot.size.x <= 0 || plot.size.y <= 0 || plot.position.y < 0 || end.y > h {
            return false;
        }
        let ids = map.province_ids();
        (plot.position.y..end.y).all(|y| {
            (plot.position.x..end.x).all(|x| {
                let i = y as usize * w as usize + x.rem_euclid(w) as usize;
                ids[i] == province && surface.settlements.is_dry(i)
            })
        })
    }

    /// 按 128 像素块和类别（堡垒、港口、城市、旗）读取当前世界；无主省和在建堡垒不生成实例。
    #[func]
    fn settlement_tile(&self, tile: Vector2i, group: i32) -> Array<VarDictionary> {
        use augustus_eu4::map::settlements::Kind;
        let mut out = Array::new();
        let (Some(world), Some(surface)) = (&self.world, &self.surface_details) else {
            return out;
        };
        let data = &surface.settlements;
        let Some(sites) = data.tiles.get(&[tile.x, tile.y]) else {
            return out;
        };
        let state = world.state();
        for s in sites {
            if !matches!((s.kind, group), (Kind::City, 0 | 2 | 3) | (Kind::Port, 1)) {
                continue;
            }
            let Some(country) = state.province_owner(s.province) else {
                continue;
            };
            let p = state.province(s.province).expect("owner has province");
            let style = p
                .culture
                .as_ref()
                .and_then(|c| data.styles.get(c))
                .map_or("westerngfx", String::as_str);
            let mut row = VarDictionary::new();
            if group == 1 {
                row.set("model", format!("{style}_port").as_str());
            } else if group == 3 {
                if self.player_country.is_none() {
                    continue;
                }
                row.set("tag", country.tag());
                row.set("capital", country.capital == Some(s.province));
            } else {
                let tier = match p.development.total().unwrap_or(0) {
                    0..=9 => 1,
                    10..=19 => 2,
                    _ => 3,
                };
                row.set("tier", tier);
                let stage = |value: Option<u32>| (value.unwrap_or(0) / 5).min(4) as i32;
                row.set(
                    "districts",
                    Vector3i::new(
                        stage(p.development.tax),
                        stage(p.development.production),
                        stage(p.development.manpower),
                    ),
                );
                row.set("style", style);
                let mut fort = None;
                if let Some((key, level)) = p
                    .buildings
                    .iter()
                    .filter_map(|key| {
                        let level = state.building_definitions().get(key)?.fort_level;
                        (level > 0).then_some((key, level))
                    })
                    .max_by_key(|(_, level)| *level)
                {
                    let fallback = format!("fort_{}th", 14 + level.div_ceil(2).clamp(1, 4));
                    fort = [
                        format!("{style}_{key}"),
                        format!("{style}_{fallback}"),
                        format!("westerngfx_{fallback}"),
                    ]
                    .into_iter()
                    .find(|name| data.models.contains_key(name));
                }
                if group == 0 && fort.is_none() {
                    continue;
                }
                row.set("fort", fort.as_deref().unwrap_or(""));
            }
            row.set("province", i64::from(s.province));
            row.set(
                "site",
                Vector4::new(s.point[0], s.point[1], s.radius, s.yaw),
            );
            out.push(&row);
        }
        out
    }

    // 返回省份内部的地图像素，列表定位与地图上的部队锚点保持一致。
    #[func]
    fn get_province_position(&self, id: i64) -> Vector2 {
        self.world
            .as_ref()
            .and_then(|world| world.map().province_anchor(u32::try_from(id).ok()?))
            .map_or(Vector2::new(-1.0, -1.0), |[x, y]| {
                Vector2::new(x as f32 + 0.5, y as f32 + 0.5)
            })
    }

    /// 空字符串表示无所有者；海洋、湖泊和荒地由类型查询区分。
    #[func]
    fn get_province_owner(&self, id: i64) -> GString {
        if let (Some(world), Some(&n)) = (&self.world, self.preview_owners.get(id as usize)) {
            return world.historical_tag(n).into();
        }
        self.world
            .as_ref()
            .and_then(|world| {
                u32::try_from(id)
                    .ok()
                    .and_then(|id| world.state().province_owner(id))
            })
            .map(|country| country.tag())
            .unwrap_or("")
            .into()
    }

    #[func]
    fn get_province_kind(&self, id: i64) -> GString {
        let province = self.world.as_ref().and_then(|world| {
            u32::try_from(id)
                .ok()
                .and_then(|id| world.state().province(id))
        });
        province
            .map_or("", |province| crate::info::kind_name(province.kind))
            .into()
    }

    #[func]
    fn get_map_size(&self) -> Vector2i {
        self.world.as_ref().map_or(Vector2i::ZERO, |world| {
            let map = world.map();
            Vector2i::new(map.summary().width as i32, map.summary().height as i32)
        })
    }

    #[func]
    fn get_province_count(&self) -> i64 {
        self.world
            .as_ref()
            .map_or(0, |world| world.map().summary().mapped_provinces as i64)
    }

    /// 将按地图像素给出的树根坐标批量映射到省份，按输入顺序返回；图外或未定义像素为 0。
    #[func]
    fn provinces_at_roots(&self, roots: PackedVector2Array) -> PackedInt32Array {
        let map = self.world.as_ref().map(OpeningWorld::map);
        roots
            .as_slice()
            .iter()
            .map(|point| {
                map.filter(|_| point.x >= 0.0 && point.y >= 0.0)
                    .and_then(|m| m.province_at(point.x as u32, point.y as u32).ok().flatten())
                    .unwrap_or(0) as i32
            })
            .collect()
    }

    /// 返回按省份编号索引的政治填色标记（1 有色，0 无色），包括当前预览和投票着色的荒地。
    #[func]
    fn forest_fill_mask(&self) -> PackedByteArray {
        if !self.preview_date.is_empty() {
            return self
                .preview_pixels
                .chunks_exact(8)
                .map(|pixel| u8::from(pixel[..4] != [0; 4]))
                .collect();
        }
        self.world
            .as_ref()
            .map_or_else(PackedByteArray::new, |world| {
                label_owners(world, &self.country_render_ids, &[])
                    .into_iter()
                    .map(|id| u8::from(id != 0))
                    .collect()
            })
    }

    /// 返回省份编号；0 表示无省份，-1 表示未载入地图或坐标越界。
    #[func]
    fn province_at(&self, pixel: Vector2i) -> i64 {
        let (Some(world), Ok(x), Ok(y)) = (
            self.world.as_ref(),
            u32::try_from(pixel.x),
            u32::try_from(pixel.y),
        ) else {
            return -1;
        };
        match world.map().province_at(x, y) {
            Ok(Some(id)) => i64::from(id),
            Ok(None) => 0,
            Err(_) => -1,
        }
    }
}

impl AugustusSession {
    pub(crate) fn content_root(&self) -> Option<&str> {
        (!self.game_directory.is_empty()).then_some(self.game_directory.as_str())
    }

    pub(crate) fn texture_snapshot(&self) -> [Option<Gd<ImageTexture>>; 9] {
        [
            self.texture.clone(),
            self.political_texture.clone(),
            self.owner_texture.clone(),
            self.terrain_color.clone(),
            self.terrain_atlas.clone(),
            self.terrain_index.clone(),
            self.water_color.clone(),
            self.water_detail.clone(),
            self.country_border.clone(),
        ]
    }

    pub(crate) fn province_border_texture(&self) -> Option<Gd<ImageTexture>> {
        self.province_border.clone()
    }

    pub(crate) fn surface_details(&self) -> VarDictionary {
        self.surface_details
            .as_ref()
            .map_or_else(VarDictionary::new, |details| details.shader_parameters())
    }

    fn restore_saved_game(&mut self, path: &Path) -> Result<(), String> {
        let save = crate::save::SaveFile::read(path)?;
        let (mut world, layers) = OpeningWorld::load_with_terrain(
            &ContentStack::single_base(&save.game_directory),
            &save.opening_date.to_string(),
            Some(&map_cache_dir()),
        )
        .map_err(|error| {
            format!(
                "无法载入存档使用的游戏目录 {}：{error}",
                save.game_directory
            )
        })?;
        if save.opening_date != world.start_date() {
            return Err("存档使用的开局日期与当前内容不一致".to_owned());
        }
        let restored = save
            .game
            .restore(world.state())
            .map_err(|error| error.to_string())?;
        if restored.simulation.clock().date() < world.start_date() {
            return Err("存档日期早于开局日期".to_owned());
        }
        let opening_state = std::mem::replace(world.state_mut(), restored.world);
        // 使用恢复后的省份归属生成政治地图和选中国家纹理。
        let error = self.install_world(PreparedOpening::new(world, save.game_directory, layers));
        if !error.is_empty() {
            return Err(error.to_string());
        }
        self.opening_state = Some(opening_state);
        self.map_colors_changed = true;
        self.simulation = Some(restored.simulation);
        self.player_country = Some(restored.player_country);
        Ok(())
    }

    fn install_world(&mut self, prepared: PreparedOpening) -> GString {
        let PreparedOpening {
            opening_ink,
            bookmark_ink,
            world,
            game_directory,
            ids,
            political,
            owners,
            country_render_ids,
            terrain,
        } = prepared;
        let summary = world.map().summary();
        let (Ok(width), Ok(height)) = (i32::try_from(summary.width), i32::try_from(summary.height))
        else {
            return "地图尺寸超出 Godot 图像范围".into();
        };
        let bytes = PackedByteArray::from(ids.as_slice());
        let Some(image) = Image::create_from_data(width, height, false, Format::RGBA8, &bytes)
        else {
            return "无法创建省份编号图像".into();
        };
        let Some(texture) = ImageTexture::create_from_image(&image) else {
            return "无法创建省份编号纹理".into();
        };
        let bytes = PackedByteArray::from(political.as_slice());
        let Some(image) = Image::create_from_data(width, height, false, Format::RGBA8, &bytes)
        else {
            return "无法创建政治地图图像".into();
        };
        let Some(political_texture) = ImageTexture::create_from_image(&image) else {
            return "无法创建政治地图纹理".into();
        };
        let bytes = PackedByteArray::from(owners.as_slice());
        let Some(image) = Image::create_from_data(width, height, false, Format::RGBA8, &bytes)
        else {
            return "无法创建省份归属图像".into();
        };
        let Some(owner_texture) = ImageTexture::create_from_image(&image) else {
            return "无法创建省份归属纹理".into();
        };
        let terrain = match terrain.and_then(crate::terrain_textures::TerrainImages::upload) {
            Ok(terrain) => Some(terrain),
            Err(error) => {
                godot_print!("地形纹理未载入：{error}");
                None
            }
        };
        // 全部完成后再替换，读取失败时保留当前会话。
        self.recent_openings.clear();
        self.committed_pixels.clear();
        self.preview_pixels.clear();
        self.preview_owners.clear();
        self.ink_owners = label_owners(&world, &country_render_ids, &[]);
        self.preview_date.clear();
        self.opening_ink = Some(opening_ink);
        self.bookmark_ink = bookmark_ink;
        self.world = Some(world);
        self.opening_state = None;
        self.map_colors_changed = false;
        self.texture = Some(texture);
        self.political_texture = Some(political_texture);
        self.owner_texture = Some(owner_texture);
        self.terrain_color = terrain.as_ref().map(|item| item.color.clone());
        self.terrain_atlas = terrain.as_ref().map(|item| item.atlas.clone());
        self.terrain_index = terrain.as_ref().map(|item| item.indices.clone());
        self.water_color = terrain.as_ref().map(|item| item.water_color.clone());
        self.water_detail = terrain.as_ref().map(|item| item.water_detail.clone());
        self.country_border = terrain
            .as_ref()
            .and_then(|item| item.country_border.clone());
        self.province_border = terrain
            .as_ref()
            .and_then(|item| item.province_border.clone());
        self.surface_details = terrain.and_then(|item| item.details);
        self.country_render_ids = country_render_ids;
        self.game_directory = game_directory.clone();
        if let Ok(mut shared) = self.shared.write() {
            shared.game_directory = game_directory;
        }
        self.player_country = None;
        self.simulation = None;
        self.army_marker_fp.clear();
        GString::new()
    }

    /// 同步政治色与真实所有者；两张纹理共用一次荒地投票和像素遍历，原有纹理句柄不变。
    fn refresh_map_colors(&mut self) {
        self.map_colors_changed = true;
        let Some(world) = self.world.as_ref() else {
            return;
        };
        let summary = world.map().summary();
        let (Ok(w), Ok(h)) = (i32::try_from(summary.width), i32::try_from(summary.height)) else {
            return;
        };
        let (owners, colors, _) = paint_maps(world, &self.country_render_ids, false);
        for (target, pixels) in [
            (&mut self.owner_texture, owners),
            (&mut self.political_texture, colors),
        ] {
            if let Some(texture) = target
                && let Some(image) = Image::create_from_data(
                    w,
                    h,
                    false,
                    Format::RGBA8,
                    &PackedByteArray::from(pixels.as_slice()),
                )
            {
                texture.update(&image);
            }
        }
    }
}

fn province_ids(values: &PackedInt64Array) -> Option<Vec<u32>> {
    let mut ids = Vec::with_capacity(values.len());
    for value in values.as_slice() {
        ids.push(u32::try_from(*value).ok()?);
    }
    Some(ids)
}

/// 工作线程生成开局状态和纹理字节，Godot 主线程负责上传和提交。
struct Scenario {
    world: OpeningWorld,
    ids: BTreeMap<String, u32>,
    owners: Vec<u8>,
    colors: Vec<u8>,
}

struct PreparedOpening {
    opening_ink: augustus_eu4::map::InkLayout,
    bookmark_ink: BTreeMap<String, augustus_eu4::map::InkLayout>,
    world: OpeningWorld,
    game_directory: String,
    ids: Vec<u8>,
    political: Vec<u8>,
    owners: Vec<u8>,
    country_render_ids: BTreeMap<String, u32>,
    terrain: Result<crate::terrain_textures::TerrainImages, String>,
}

fn map_cache_dir() -> PathBuf {
    PathBuf::from(
        godot::classes::Os::singleton()
            .get_user_data_dir()
            .to_string(),
    )
    .join("cache")
}

impl PreparedOpening {
    fn read(
        game_directory: String,
        cache_dir: &Path,
        world_ready: impl FnOnce(),
    ) -> Result<Self, String> {
        let (world, layers) = OpeningWorld::load_with_terrain(
            &ContentStack::single_base(&game_directory),
            START_DATE,
            Some(cache_dir),
        )
        .map_err(|error| error.to_string())?;
        world_ready();
        Ok(Self::new(world, game_directory, layers))
    }

    fn new(world: OpeningWorld, game_directory: String, layers: TerrainLayers) -> Self {
        let country_render_ids = country_render_ids(&world);
        let (opening_ink, bookmark_ink, (owners, political, ids), terrain) =
            thread::scope(|scope| {
                let names = scope.spawn(|| {
                    let geo = world.shared_geography();
                    let owners = label_owners(&world, &country_render_ids, &[]);
                    let opening =
                        geo.label_layout(Some(&owners), &current_capitals(&world, &owners));
                    let mut by_date = BTreeMap::new();
                    let stack = ContentStack::single_base(&game_directory);
                    if let Ok(book) = augustus_eu4::assets::load_bookmarks(&stack) {
                        for date in book
                            .bookmarks
                            .into_iter()
                            .map(|b| b.date)
                            .collect::<BTreeSet<_>>()
                        {
                            let Ok((owners, _)) = world.political_preview(&date) else {
                                continue;
                            };
                            let owners = label_owners(&world, &country_render_ids, &owners);
                            let caps = world.label_capitals(&date, &owners);
                            by_date.insert(date, geo.label_layout(Some(&owners), &caps));
                        }
                    }
                    (opening, by_date)
                });
                let (owners, political, ids) = paint_maps(&world, &country_render_ids, true);
                let terrain = crate::terrain_textures::TerrainImages::read(
                    Path::new(&game_directory),
                    &world,
                    &political,
                    layers,
                );
                let (opening, bookmarks) = names.join().expect("opening labels worker");
                (opening, bookmarks, (owners, political, ids), terrain)
            });
        Self {
            opening_ink,
            bookmark_ink,
            world,
            game_directory,
            ids,
            political,
            owners,
            country_render_ids,
            terrain,
        }
    }
}

fn letter_rows(layout: &augustus_eu4::map::InkLayout) -> Array<VarDictionary> {
    let mut rows = Array::new();
    for path in &layout.paths {
        let mut row = VarDictionary::new();
        row.set("text", path.text.as_str());
        row.set("group", path.group as i64);
        row.set("id", path.id as i64);
        row.set("height", path.height);
        let mut spine = PackedVector2Array::new();
        for &[x, y] in &path.spine {
            spine.push(Vector2::new(x, y));
        }
        row.set("spine", &spine);
        rows.push(&row);
    }
    rows
}

fn label_owners(world: &OpeningWorld, ids: &BTreeMap<String, u32>, preview: &[u32]) -> Vec<u32> {
    let mut owners = preview.to_vec();
    if owners.is_empty() {
        owners.resize(
            world
                .map()
                .defined_province_ids()
                .last()
                .copied()
                .unwrap_or(0) as usize
                + 1,
            0,
        );
        for &p in world.map().mapped_province_ids() {
            owners[p as usize] = world
                .state()
                .province_owner(p)
                .and_then(|c| ids.get(c.tag()).copied())
                .unwrap_or(0);
        }
    }
    for (p, n) in world.wasteland_fills(|p| Some(owners[p as usize]).filter(|&n| n != 0)) {
        owners[p as usize] = n;
    }
    owners
}

fn current_capitals(world: &OpeningWorld, owners: &[u32]) -> BTreeMap<u32, u32> {
    world
        .state()
        .countries()
        .iter()
        .filter_map(|(tag, c)| {
            let p = c.capital?;
            let n = *owners.get(p as usize)?;
            (n != 0 && world.historical_tag(n) == tag).then_some((n, p))
        })
        .collect()
}

fn country_render_ids(world: &OpeningWorld) -> BTreeMap<String, u32> {
    world
        .state()
        .countries()
        .keys()
        .enumerate()
        .map(|(index, tag)| (tag.clone(), index as u32 + 1))
        .collect()
}

/// 从开局或当日世界生成归属与政治色的 RGBA 字节；仅首次建图时附带省份编号图。
/// 连续同省的一段像素共用一次查表，表只为实际定义的编号分配空间。
fn paint_maps(
    world: &OpeningWorld,
    countries: &BTreeMap<String, u32>,
    include_ids: bool,
) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut table = HashMap::new();
    for &id in world
        .map()
        .defined_province_ids()
        .iter()
        .chain(std::iter::once(&0))
    {
        let owner = world
            .state()
            .province_owner(id)
            .map_or(0, |c| countries[c.tag()]);
        let [r, g, b] = world.province_color(id);
        let alpha = match world.state().province(id).map(|p| p.kind) {
            Some(ProvinceKind::Sea | ProvinceKind::Lake) => 0,
            Some(ProvinceKind::Wasteland) => 254,
            _ => 255,
        };
        table.insert(id, (owner.to_le_bytes(), [r, g, b, alpha]));
    }
    for (id, tag) in world.wasteland_fills(|i| world.state().province_owner(i).map(|c| c.tag())) {
        let (owner, color) = table.get_mut(&id).expect("defined wasteland");
        *owner = countries[tag].to_le_bytes();
        if let Some([r, g, b]) = world.country_color(tag) {
            *color = [r, g, b, 254];
        }
    }
    let pixels = world.map().province_ids();
    let mut owners = Vec::with_capacity(pixels.len());
    let mut colors = Vec::with_capacity(pixels.len());
    let mut ids = Vec::with_capacity(if include_ids { pixels.len() } else { 0 });
    for run in pixels.chunk_by(|a, b| a == b) {
        let id = run[0];
        let end = owners.len() + run.len();
        let (owner, color) = table[&id];
        owners.resize(end, owner);
        colors.resize(end, color);
        if include_ids {
            ids.resize(end, id.to_le_bytes());
        }
    }
    (
        owners.into_flattened(),
        colors.into_flattened(),
        ids.into_flattened(),
    )
}
