// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
    sync::{Arc, RwLock},
    time::Duration,
};

use augustus_core::{Command, CommandOutcome, GameSpeed, ProvinceKind, SavedGame, Simulation};
use augustus_eu4::world::{OpeningWorld, START_DATE};
use godot::{
    classes::{Image, ImageTexture, image::Format},
    prelude::*,
};

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub(crate) struct AugustusSession {
    world: Option<OpeningWorld>,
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
        let world = match OpeningWorld::load(game_dir.to_string()) {
            Ok(world) => world,
            Err(error) => return error.to_string().as_str().into(),
        };
        self.install_world(world, game_dir.to_string())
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
            self.refresh_political_texture();
            self.refresh_owner_texture();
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
        crate::military::recruitment_info(world, province, self.player_country.as_deref(), date)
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
        START_DATE.into()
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
            self.refresh_political_texture();
            self.refresh_owner_texture();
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

    fn restore_saved_game(&mut self, path: &Path) -> Result<(), String> {
        let save = crate::save::SaveFile::read(path)?;
        let mut world = OpeningWorld::load(&save.game_directory).map_err(|error| {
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
        *world.state_mut() = restored.world;
        // 使用恢复后的省份归属生成政治地图和选中国家纹理。
        let error = self.install_world(world, save.game_directory);
        if !error.is_empty() {
            return Err(error.to_string());
        }
        self.simulation = Some(restored.simulation);
        self.player_country = Some(restored.player_country);
        Ok(())
    }

    fn install_world(&mut self, world: OpeningWorld, game_directory: String) -> GString {
        let map = world.map();
        let summary = map.summary();
        let (Ok(width), Ok(height)) = (i32::try_from(summary.width), i32::try_from(summary.height))
        else {
            return "地图尺寸超出 Godot 图像范围".into();
        };
        let bytes = PackedByteArray::from(encode_ids(map.province_ids()).as_slice());
        let Some(image) = Image::create_from_data(width, height, false, Format::RGBA8, &bytes)
        else {
            return "无法创建省份编号图像".into();
        };
        let Some(texture) = ImageTexture::create_from_image(&image) else {
            return "无法创建省份编号纹理".into();
        };
        let bytes = PackedByteArray::from(political_colors(&world).as_slice());
        let Some(image) = Image::create_from_data(width, height, false, Format::RGBA8, &bytes)
        else {
            return "无法创建政治地图图像".into();
        };
        let Some(political_texture) = ImageTexture::create_from_image(&image) else {
            return "无法创建政治地图纹理".into();
        };
        let country_render_ids = country_render_ids(&world);
        let bytes = PackedByteArray::from(owner_ids(&world, &country_render_ids).as_slice());
        let Some(image) = Image::create_from_data(width, height, false, Format::RGBA8, &bytes)
        else {
            return "无法创建省份归属图像".into();
        };
        let Some(owner_texture) = ImageTexture::create_from_image(&image) else {
            return "无法创建省份归属纹理".into();
        };
        let terrain = match crate::terrain_textures::load(&game_directory) {
            Ok(terrain) => Some(terrain),
            Err(error) => {
                godot_print!("地形纹理未载入：{error}");
                None
            }
        };
        // 全部完成后再替换，读取失败时保留当前会话。
        self.world = Some(world);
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

    /// 原地更新省份所有者。割让后平面和球面地图共用这一张纹理。
    fn refresh_owner_texture(&mut self) {
        let Some(image) = self.owner_image() else {
            return;
        };
        if let Some(texture) = &mut self.owner_texture {
            texture.update(&image);
        }
    }

    fn owner_image(&self) -> Option<Gd<Image>> {
        let world = self.world.as_ref()?;
        let summary = world.map().summary();
        let width = i32::try_from(summary.width).ok()?;
        let height = i32::try_from(summary.height).ok()?;
        let bytes = PackedByteArray::from(owner_ids(world, &self.country_render_ids).as_slice());
        Image::create_from_data(width, height, false, Format::RGBA8, &bytes)
    }

    /// 原地更新政治填色。平面和球面地图持有同一张纹理，因此一次更新两边一致。
    fn refresh_political_texture(&mut self) {
        let Some(image) = self.political_image() else {
            return;
        };
        if let Some(texture) = &mut self.political_texture {
            texture.update(&image);
        }
    }

    fn political_image(&self) -> Option<Gd<Image>> {
        let world = self.world.as_ref()?;
        let summary = world.map().summary();
        let width = i32::try_from(summary.width).ok()?;
        let height = i32::try_from(summary.height).ok()?;
        let bytes = PackedByteArray::from(political_colors(world).as_slice());
        Image::create_from_data(width, height, false, Format::RGBA8, &bytes)
    }
}

fn province_ids(values: &PackedInt64Array) -> Option<Vec<u32>> {
    let mut ids = Vec::with_capacity(values.len());
    for value in values.as_slice() {
        ids.push(u32::try_from(*value).ok()?);
    }
    Some(ids)
}

fn encode_ids(ids: &[u32]) -> Vec<u8> {
    // RGBA 四通道保存完整的 32 位编号；使用最近邻采样，禁止颜色插值。
    ids.iter().flat_map(|id| id.to_le_bytes()).collect()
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

fn owner_ids(world: &OpeningWorld, countries: &BTreeMap<String, u32>) -> Vec<u8> {
    // 按省份缓存归属，避免逐像素查国家；使用所有者而非控制者。
    let owners: HashMap<_, _> = world
        .map()
        .defined_province_ids()
        .iter()
        .chain(std::iter::once(&0))
        .map(|&id| {
            let owner = world
                .state()
                .province_owner(id)
                .map_or(0, |country| countries[country.tag()]);
            (id, owner)
        })
        .collect();
    world
        .map()
        .province_ids()
        .iter()
        .flat_map(|id| owners[id].to_le_bytes())
        .collect()
}

fn political_colors(world: &OpeningWorld) -> Vec<u8> {
    // 同一省份只解析一次颜色；编号保持稀疏，不按最大编号分配颜色表。
    let colors: HashMap<_, _> = world
        .map()
        .defined_province_ids()
        .iter()
        .chain(std::iter::once(&0))
        .map(|&id| {
            let [r, g, b] = world.province_color(id);
            // pdxmap.shader 在颜色 alpha 低于 0.82 时不叠政治纸面。海和湖走海面着色。
            let alpha = match world.state().province(id).map(|province| province.kind) {
                Some(ProvinceKind::Sea | ProvinceKind::Lake) => 0,
                _ => 255,
            };
            (id, [r, g, b, alpha])
        })
        .collect();
    world
        .map()
        .province_ids()
        .iter()
        .flat_map(|id| colors[id])
        .collect()
}
