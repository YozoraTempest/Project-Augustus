// SPDX-License-Identifier: GPL-3.0-only

//! 把已解析的 EU4 界面定义交给 Godot。这里不创建控件。

mod async_reader;

use std::{
    cell::RefCell,
    collections::HashMap,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
};

use crate::{
    fx::{Programs, map_arrows},
    session::{AugustusSession, ContentView},
};

use crate::mod_stack::{self, packed, warning_text};
use augustus_eu4::assets::{
    DecodedImage,
    mods::{self, ModCatalog, ModSource, ModWarning},
    music,
    playset::{self, PlaysetSource},
};
use augustus_eu4::content::{AssetOrigin, ContentStack};
use augustus_eu4::interface::{
    GfxCatalog, GuiDocument, InterfaceColors, InterfaceSource, LocalisationCatalog, MessageType,
    RichSegment, SpriteSize, UiOverlayPatch, apply_overlay_patches, compile_eu4_rich_text,
    document_json,
    fx::{FxLoadError, FxSource},
    lower_gui_document, window_json,
};
use augustus_eu4::map::graphics::MapRenderingOptions;
use godot::{
    classes::{Image, ImageTexture, Os, Texture2D, image::Format, os::SystemDir},
    prelude::*,
};

#[derive(PartialEq, Eq, Hash)]
struct DdsRequest {
    view: i64,
    layer: String,
    primary: String,
    fallbacks: Vec<String>,
}

#[derive(Default)]
struct MusicDurationReader {
    next_id: i64,
    job: Option<MusicDurationJob>,
}

struct MusicDurationJob {
    id: i64,
    view: i64,
    updates: Receiver<(String, f64)>,
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct AugustusAssetBridge {
    ui_sessions: Vec<UiSession>,
    textures: HashMap<(i64, PathBuf), Gd<ImageTexture>>,
    preview: RefCell<Option<ContentView>>,
    reader: RefCell<async_reader::Reader>,
    icon_reader: crate::session::ui_reader::Reader,
    music_durations: RefCell<MusicDurationReader>,
    dds_origins: RefCell<HashMap<DdsRequest, AssetOrigin>>,
    dds: RefCell<HashMap<(i64, AssetOrigin), Gd<ImageTexture>>>,
    opening_scope: Option<(String, i64)>,
    fx: std::cell::RefCell<HashMap<i64, ViewFx>>,
    session: Option<Gd<AugustusSession>>,
}

fn mod_catalog(game: &Path) -> (ModCatalog, Option<PathBuf>) {
    let profile = crate::soldier_dlc::profile_dir(&ContentStack::single_base(game));
    (mods::discover_mods(game, profile.as_deref()), profile)
}

fn mod_warnings<'a>(warnings: impl Iterator<Item = &'a ModWarning>) -> PackedStringArray {
    warnings
        .map(|warning| GString::from(&warning_text(warning)))
        .collect()
}

#[godot_api]
impl AugustusAssetBridge {
    #[func]
    fn discover_mods(&self, game_dir: GString) -> VarDictionary {
        let (catalog, profile) = mod_catalog(Path::new(&game_dir.to_string()));
        let mut entries = Array::<VarDictionary>::new();
        for item in &catalog.entries {
            let (kind, path) = match &item.source {
                Some(ModSource::Directory(path)) => ("directory", path.to_string_lossy()),
                Some(ModSource::Archive(path)) => ("zip", path.to_string_lossy()),
                None => (
                    "missing",
                    item.path
                        .as_deref()
                        .or(item.archive.as_deref())
                        .unwrap_or_default()
                        .into(),
                ),
            };
            let warnings = mod_warnings(catalog.warnings.iter().filter(|w| match w {
                ModWarning::BrokenDescriptor { path, .. } => path == &item.descriptor_path,
                ModWarning::CyclicDependency { cycle_mod_ids } => cycle_mod_ids.contains(&item.id),
                ModWarning::MissingContent { mod_id, .. }
                | ModWarning::DualSourcePreferPath { mod_id }
                | ModWarning::MissingDependency { mod_id, .. }
                | ModWarning::InvalidReplacePath { mod_id, .. }
                | ModWarning::UnknownModId { mod_id } => mod_id == &item.id,
            }));
            let paths: PackedStringArray = item
                .replace_paths
                .iter()
                .map(|p| GString::from(p.to_string_lossy().as_ref()))
                .collect();
            let mut row = VarDictionary::new();
            row.set("id", item.id.as_str());
            row.set("name", item.name.as_str());
            row.set(
                "supported_version",
                item.supported_version.as_deref().unwrap_or_default(),
            );
            row.set("source_kind", kind);
            row.set("source_path", path.as_ref());
            row.set("dependencies", &packed(&item.dependencies));
            row.set("replace_paths", &paths);
            row.set("warnings", &warnings);
            entries.push(&row);
        }
        let mut result = VarDictionary::new();
        result.set("mods", &entries);
        result.set("warnings", &mod_warnings(catalog.warnings.iter()));
        result.set(
            "profile_dir",
            profile.unwrap_or_default().to_string_lossy().as_ref(),
        );
        result
    }

    #[func]
    fn resolve_mod_order(
        &self,
        game_dir: GString,
        enabled_ids: PackedStringArray,
    ) -> VarDictionary {
        let (catalog, _) = mod_catalog(Path::new(&game_dir.to_string()));
        let (resolved, warnings) = mod_stack::resolve(catalog, &mod_stack::normalize(&enabled_ids));
        let ids: PackedStringArray = resolved.iter().map(|m| GString::from(&m.id)).collect();
        let mut result = VarDictionary::new();
        result.set("ordered_ids", &ids);
        result.set("warnings", &mod_warnings(warnings.iter()));
        result
    }

    #[func]
    fn import_paradox_playset(&self, game_dir: GString) -> VarDictionary {
        let game = PathBuf::from(game_dir.to_string());
        let (catalog, profile) = mod_catalog(&game);
        let imported = playset::import_paradox_playset(&game, profile.as_deref(), &catalog);
        let source = match imported.source {
            PlaysetSource::Sqlite => "sqlite",
            PlaysetSource::DlcLoad => "dlc_load",
            PlaysetSource::None => "none",
        };
        let mut result = VarDictionary::new();
        result.set("source", source);
        result.set("enabled_mods", &packed(&imported.enabled_mods));
        result.set("missing_ids", &packed(&imported.missing_ids));
        result.set("error", imported.error.as_str());
        result
    }

    #[func]
    fn load_eu4_map_rendering_options(&self) -> VarDictionary {
        let documents = Os::singleton().get_system_dir(SystemDir::DOCUMENTS);
        let options = if documents.is_empty() {
            MapRenderingOptions::default()
        } else {
            MapRenderingOptions::read(Path::new(&documents.to_string()))
        };
        let mut values = VarDictionary::new();
        values.set("draw_postfx", options.draw_postfx);
        values.set("draw_bloom", options.draw_bloom);
        values.set("draw_shadows", options.draw_shadows);
        values
    }

    #[func]
    fn province_build_texture(&self, path: GString, texture: Gd<Texture2D>) -> Gd<Texture2D> {
        let path = path.to_string();
        let filename = path.rsplit(['/', '\\']).next().unwrap_or(&path);
        if !filename
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("tga"))
        {
            return texture;
        }
        let mut header = [0; 18];
        if File::open(path)
            .and_then(|mut file| file.read_exact(&mut header))
            .is_err()
            || header[16] != 16
            || header[17] & 0x0f != 1
        {
            return texture;
        }
        // Old building TGAs use RGB555 even when Godot reads the attribute bit as alpha.
        if let Some(mut pixels) = texture.get_image()
            && !pixels.get_used_rect().has_area()
        {
            pixels.convert(Format::RGB8);
            if let Some(replacement) = ImageTexture::create_from_image(&pixels) {
                return replacement.upcast();
            }
        }
        texture
    }

    #[func]
    fn resolve_tooltip_texture_path(&self, path: GString) -> GString {
        self.asset_path(PathBuf::from(path.to_string()))
            .map_or_else(GString::new, |(_, path)| {
                GString::from(path.to_string_lossy().as_ref())
            })
    }

    #[func]
    fn bind_session(&mut self, session: Gd<AugustusSession>) {
        let view = session.bind().content_view("");
        self.retain_assets(view.as_ref().map(|v| v.id));
        if let Some(view) = view {
            let id = view.id;
            let had_ui = !self.ui_sessions.is_empty();
            self.ui_sessions.retain(|ui| ui.view.id == id);
            // 切换房间时大厅已在树上，首批本地化查询会早于下一份 GUI 文档。
            if had_ui
                && self.ui_sessions.is_empty()
                && let Err(error) = session_mut(&mut self.ui_sessions, &view)
            {
                godot_warn!("{error}");
            }
            self.textures
                .retain(|(view, _), _| *view == id || *view == 0);
            self.fx.get_mut().retain(|view, _| *view == id);
            *self.preview.get_mut() = None;
        }
        self.session = Some(session);
    }

    #[func]
    fn content_view_id(&self, root: GString) -> i64 {
        self.view(&root.to_string()).map_or(0, |view| view.id)
    }

    #[func]
    fn request_asset_bytes(&mut self, root: GString, layer_id: GString, relative: GString) -> i64 {
        let Some(view) = self.view(&root.to_string()) else {
            return 0;
        };
        self.reader.get_mut().request(
            view.id,
            view.art_stack,
            layer_id.to_string(),
            relative.to_string(),
        )
    }

    #[func]
    fn poll_asset_bytes(&mut self, job_id: i64) -> Variant {
        self.reader
            .get_mut()
            .poll(job_id)
            .map_or_else(Variant::nil, |bytes| {
                PackedByteArray::from(bytes.as_slice()).to_variant()
            })
    }

    #[func]
    fn wait_asset_bytes(&mut self, job_id: i64) -> PackedByteArray {
        PackedByteArray::from(self.reader.get_mut().wait(job_id).as_slice())
    }

    #[func]
    fn cancel_asset_jobs(&mut self, view_id: i64) {
        self.reader.get_mut().retain_views(|id| id != view_id);
    }

    #[func]
    fn load_relative_dds_texture(
        &mut self,
        root: GString,
        preferred_layer: GString,
        folder: GString,
        name: GString,
        fallbacks: PackedStringArray,
    ) -> Option<Gd<ImageTexture>> {
        let view = self.view(&root.to_string())?;
        let name = name.to_string();
        let primary = if folder.is_empty()
            || name
                .get(..4)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("gfx/"))
        {
            name
        } else {
            format!("{}/{}", folder.to_string().trim_end_matches('/'), name)
        };
        let request = DdsRequest {
            view: view.id,
            layer: preferred_layer.to_string(),
            primary,
            fallbacks: fallbacks
                .as_slice()
                .iter()
                .map(ToString::to_string)
                .collect(),
        };
        if let Some(origin) = self.dds_origins.get_mut().get(&request) {
            return self.dds.get_mut().get(&(view.id, origin.clone())).cloned();
        }
        let preferred = (!request.layer.is_empty()).then_some(request.layer.as_str());
        let refs: Vec<_> = request.fallbacks.iter().map(String::as_str).collect();
        let asset = view
            .art_stack
            .read_relative(preferred, &request.primary, &refs)
            .ok()?;
        let key = (view.id, asset.origin.clone());
        if let Some(texture) = self.dds.get_mut().get(&key) {
            self.dds_origins.get_mut().insert(request, asset.origin);
            return Some(texture.clone());
        }
        let mut image = Image::new_gd();
        if image.load_dds_from_buffer(&PackedByteArray::from(asset.bytes.as_slice()))
            != godot::global::Error::OK
        {
            return None;
        }
        if !image.has_mipmaps() && (image.get_width() > 1 || image.get_height() > 1) {
            if image.is_compressed() {
                image.decompress();
            }
            image.generate_mipmaps();
        }
        let texture = ImageTexture::create_from_image(&image)?;
        self.dds.get_mut().insert(key, texture.clone());
        self.dds_origins.get_mut().insert(request, asset.origin);
        Some(texture)
    }

    #[func]
    fn for_content(&self, root: GString) -> Gd<Self> {
        let mut scoped = Self::new_gd();
        {
            let mut bridge = scoped.bind_mut();
            bridge.session = self.session.clone();
            let root = root.to_string();
            let id = self
                .session
                .as_ref()
                .and_then(|session| session.bind().opening_content_view(&root))
                .map_or(0, |view| view.id);
            bridge.opening_scope = Some((root, id));
        }
        scoped
    }

    #[func]
    fn content_identity(&self, root: GString) -> i64 {
        self.view(&root.to_string()).map_or(0, |view| view.id)
    }

    #[func]
    fn load_music_catalog(&self, directory: GString) -> Array<VarDictionary> {
        let mut tracks = Array::new();
        let Some(view) = self.view(&directory.to_string()) else {
            return tracks;
        };
        for track in music::catalog(&view.art_stack) {
            let mut modifiers = Array::<VarDictionary>::new();
            for rule in track.modifiers {
                let mut row = VarDictionary::new();
                row.set("factor_milli", rule.factor_milli);
                if let Some(war) = rule.is_at_war {
                    row.set("is_at_war", war);
                }
                if let Some(count) = rule.min_colonists {
                    row.set("min_colonists", count);
                }
                modifiers.push(&row);
            }
            tracks.push(&godot::builtin::vdict! {
                "name" => track.name.as_str(),
                "file" => track.file.as_str(),
                "channel" => track.channel.as_str(),
                "channel_fallback" => track.channel_fallback.as_str(),
                "modifiers" => &modifiers,
            });
        }
        tracks
    }

    /// 在后台读取当前内容视图的曲目时长；新请求替换前一个请求。
    #[func]
    fn request_music_durations(&self, directory: GString, files: PackedStringArray) -> i64 {
        let Some(view) = self.view(&directory.to_string()) else {
            return 0;
        };
        let files: Vec<_> = files
            .as_slice()
            .iter()
            .filter_map(|file| {
                let file = file.to_string();
                normalize_relative_path(&file).map(|_| file)
            })
            .collect();
        if files.is_empty() {
            return 0;
        }
        let (send, updates) = mpsc::channel();
        let mut reader = self.music_durations.borrow_mut();
        reader.next_id += 1;
        let id = reader.next_id;
        reader.job = Some(MusicDurationJob {
            id,
            view: view.id,
            updates,
        });
        std::thread::spawn(move || {
            for file in files {
                let duration = music::playlist_duration(&view.art_stack, &file);
                if send.send((file, duration)).is_err() {
                    break;
                }
            }
        });
        id
    }

    /// 返回已读取的 `file → 秒数`，最后一批同时标记 `done`。
    #[func]
    fn poll_music_durations(&self, job_id: i64) -> VarDictionary {
        let mut durations = VarDictionary::new();
        let mut done = true;
        let mut reader = self.music_durations.borrow_mut();
        if let Some(job) = reader.job.as_ref().filter(|job| job.id == job_id) {
            loop {
                match job.updates.try_recv() {
                    Ok((file, duration)) => durations.set(file.as_str(), duration),
                    Err(TryRecvError::Empty) => {
                        done = false;
                        break;
                    }
                    Err(TryRecvError::Disconnected) => break,
                }
            }
            if done {
                reader.job = None;
            }
        }
        godot::builtin::vdict! { "done" => done, "durations" => &durations }
    }

    #[func]
    fn load_sound_catalog(&self, directory: GString) -> VarDictionary {
        let mut sounds = VarDictionary::new();
        if let Some(view) = self.view(&directory.to_string()) {
            for (name, file) in music::sounds(&view.art_stack) {
                sounds.set(name.as_str(), file.as_str());
            }
        }
        sounds
    }

    /// 返回安装目录中普通界面文字的原版 Text 入口。
    #[func]
    fn load_eu4_text_effect(&self, root: GString) -> GString {
        let Some(view) = self.view(&root.to_string()) else {
            return GString::new();
        };
        let mut cache = self.fx.borrow_mut();
        let text = cache
            .entry(view.id)
            .or_default()
            .text
            .get_or_insert_with(|| {
                load_fx("text.lua", &view.stack, |program| program.ui_text_program())
            });
        GString::from(text.as_str())
    }

    /// 返回箭头、地名字形和箭头入射方向。
    #[func]
    fn load_eu4_map_ink_effect(&self, root: GString) -> VarDictionary {
        let Some(view) = self.view(&root.to_string()) else {
            return VarDictionary::new();
        };
        let mut cache = self.fx.borrow_mut();
        let ink = cache
            .entry(view.id)
            .or_default()
            .ink
            .get_or_insert_with(|| {
                let arrows = map_arrows(&view.stack).unwrap_or_else(|error| {
                    godot_warn!("地图箭头效果：{error}");
                    Vec::new()
                });
                let names = load_fx("gfx/FX/mapname.lua", &view.stack, |program| {
                    program.map_name_program()
                });
                let light = augustus_eu4::map::graphics::GraphicsDefines::read(&view.stack)
                    .water_light_direction;
                MapInk {
                    arrows,
                    names,
                    light,
                }
            });
        let mut arrows = VarDictionary::new();
        for arrow in &ink.arrows {
            arrows.set(
                arrow.name.as_str(),
                &godot::builtin::vdict! {
                    "diffuse" => arrow.diffuse.as_str(), "normal" => arrow.normal.as_str(),
                    "specular" => arrow.specular.as_str(), "program" => arrow.program.as_str(),
                },
            );
        }
        let [x, z, y] = ink.light;
        godot::builtin::vdict! {
            "arrows" => &arrows, "map_name" => ink.names.as_str(),
            "light_direction" => Vector3::new(x, y, -z).normalized(),
        }
    }

    /// 完整的海峡着色器与地图墨迹单独惰性生成。
    #[func]
    fn load_eu4_strait_effect(&self, root: GString) -> GString {
        let Some(view) = self.view(&root.to_string()) else {
            return GString::new();
        };
        let mut cache = self.fx.borrow_mut();
        let code = cache
            .entry(view.id)
            .or_default()
            .strait
            .get_or_insert_with(|| {
                load_fx("gfx/FX/strait.lua", &view.stack, |program| {
                    program.strait_shader()
                })
            });
        GString::from(code.as_str())
    }

    /// 返回原版地图模型实际使用的效果、渲染状态和入射方向。
    #[func]
    fn load_eu4_model_effects(&self, root: GString) -> VarDictionary {
        let Some(view) = self.view(&root.to_string()) else {
            return VarDictionary::new();
        };
        let mut cache = self.fx.borrow_mut();
        let model = cache
            .entry(view.id)
            .or_default()
            .models
            .get_or_insert_with(|| model_programs(&view.stack));
        let mut effects = VarDictionary::new();
        for (tag, program) in &model.meshes {
            effects.set(
                *tag,
                &godot::builtin::vdict! {
                    "code" => program.code.as_str(), "skinned" => program.skinned,
                    "blend" => program.blend, "no_depth_write" => program.no_depth_write,
                    "shadow_alpha" => program.shadow_alpha,
                },
            );
        }
        if !model.tree.is_empty() {
            effects.set("tree", model.tree.as_str());
        }
        let [x, z, y] = model.light;
        effects.set("light_direction", Vector3::new(x, y, z).normalized());
        effects
    }

    /// 返回框架摆位及陆军选中环、框架实体的原版模型声明。
    #[func]
    fn load_eu4_map_items(&self, root: GString, with_frames: bool) -> VarDictionary {
        use augustus_eu4::map::items;
        let Some(view) = self.view(&root.to_string()) else {
            return VarDictionary::new();
        };
        let stack = view.art_stack;
        let mut models = VarDictionary::new();
        for (name, model) in items::models(&stack) {
            models.set(
                name.as_str(),
                &godot::builtin::vdict! {
                    "mesh" => model.mesh.as_str(), "scale" => model.scale,
                    "idle" => model.idle.as_deref().unwrap_or_default(),
                },
            );
        }
        let mut frames = Array::<VarDictionary>::new();
        if with_frames {
            for frame in items::frames(&stack) {
                let [x, y, z] = frame.position;
                let [rx, ry, rz] = frame.rotation;
                frames.push(&godot::builtin::vdict! {
                    "entity" => frame.entity.as_str(), "scale" => frame.scale,
                    "position" => Vector3::new(x, y, z),
                    "rotation" => Vector3::new(rx, ry, rz),
                });
            }
        }
        godot::builtin::vdict! {"models" => &models, "frames" => &frames}
    }

    #[func]
    fn load_eu4_ui_document(&mut self, root: GString, relative: GString) -> VarDictionary {
        let root = root.to_string();
        let Some(view) = self.view(&root) else {
            return failure("Content view is unavailable".into());
        };
        load_document(&mut self.ui_sessions, &view, &relative.to_string())
    }

    /// Load the named pass bodies, including their installed FX dependencies.
    #[func]
    fn load_eu4_map_post_effects(&self, root: GString) -> VarDictionary {
        let Some(view) = self.view(&root.to_string()) else {
            return VarDictionary::new();
        };
        let stack = view.stack;
        let mut output = VarDictionary::new();
        for (file, passes) in [
            ("downsample.lua", &[("downsample", &["MainScene"][..])][..]),
            ("bloom.lua", &[("bloom", &["Specular"][..])][..]),
            (
                "restorescene.lua",
                &[
                    ("Restore", &["MainScene"][..]),
                    ("RestoreBloom", &["MainScene", "RestoreBloom"][..]),
                ][..],
            ),
            (
                "shadowblur.lua",
                &[
                    ("ShadowBlurHorizontal", &["BlurSample"][..]),
                    ("ShadowBlurVertical", &["BlurSample"][..]),
                ][..],
            ),
        ] {
            match FxSource::load(&stack, file) {
                Ok(source) => {
                    for (entry, samplers) in passes {
                        if let Some(code) = Programs(&source).map_post_shader(entry, samplers) {
                            output.set(*entry, code.as_str());
                        } else {
                            godot_warn!("无法转译原版后处理入口 {file}:{entry}");
                        }
                    }
                }
                Err(FxLoadError::Missing(_)) => (),
                Err(error) => godot_warn!("{error}"),
            }
        }
        if let Ok(source) = FxSource::load(&stack, "pdxmap.shader")
            && let Some(receiver) = Programs(&source).map_shadow_receiver()
        {
            output.set("shadow_receiver", receiver.as_str());
        }
        let mut cache = self.fx.borrow_mut();
        let cutoff = cache
            .entry(view.id)
            .or_default()
            .shadow_cutoff
            .get_or_insert_with(|| {
                let defines = self
                    .session
                    .as_ref()
                    .and_then(|s| s.bind().view_defines(view.id))
                    .or_else(|| {
                        augustus_eu4::Defines::load(&stack)
                            .ok()
                            .map(std::sync::Arc::new)
                    })?;
                defines
                    .f64("NGraphics", "DRAW_SHADOWS_CUTOFF")
                    .ok()
                    .flatten()
            });
        if let Some(value) = *cutoff {
            output.set("shadow_cutoff", value);
        }
        output
    }

    /// 从安装目录读取地图扩展 pass，按 Order 和源路径返回可用着色器。
    #[func]
    fn load_eu4_custom_map_post_effects(&self, root: GString) -> Array<VarDictionary> {
        use augustus_eu4::interface::fx::{FxTarget, discover_effects};

        let Some(view) = self.view(&root.to_string()) else {
            return Array::new();
        };
        let stack = view.stack;
        let mut output = Array::<VarDictionary>::new();
        let plugins = match discover_effects(&stack, FxTarget::MapPost) {
            Ok(plugins) => plugins,
            Err(error) => {
                godot_warn!("地图后处理扩展：{error}");
                return output;
            }
        };
        let mut plugins: Vec<_> = plugins
            .into_iter()
            .filter_map(|plugin| match plugin {
                Ok(plugin) => Some(plugin),
                Err(error) => {
                    godot_warn!("地图后处理扩展：{error}");
                    None
                }
            })
            .collect();
        plugins.sort_unstable_by(|a, b| {
            a.binding
                .order
                .cmp(&b.binding.order)
                .then_with(|| a.source.path.cmp(&b.source.path))
        });
        for plugin in plugins {
            let source_path = plugin.source.path.to_string_lossy();
            let input = plugin.binding.input.as_deref().unwrap_or("previous");
            if !matches!(input, "scene" | "previous") {
                godot_warn!("地图后处理扩展 {source_path}：Input 必须是 scene 或 previous");
                continue;
            }
            let effect = match plugin.binding.effect.as_deref() {
                Some(effect) => effect,
                None => match plugin.source.effect_names().as_slice() {
                    &[effect] => effect,
                    _ => {
                        godot_warn!("地图后处理扩展 {source_path}：未指定唯一 Effect");
                        continue;
                    }
                },
            };
            match Programs(&plugin.source).custom_map_post_shader(effect) {
                Ok((code, sampler)) => output.push(&godot::builtin::vdict! {
                    "source" => source_path.as_ref(), "code" => code.as_str(),
                    "sampler" => sampler, "input" => input,
                }),
                Err(error) => godot_warn!("地图后处理扩展 {source_path}:{effect}：{error}"),
            }
        }
        output
    }

    /// The cached document and all of its nested collections are read-only.
    #[func]
    fn load_ui_document(&mut self, root: GString, relative: GString) -> VarDictionary {
        let root = root.to_string();
        let relative = relative.to_string();
        let loaded = self
            .view(&root)
            .ok_or_else(|| "Content view is unavailable".to_owned())
            .and_then(|view| {
                load_ir(
                    &mut self.ui_sessions,
                    &view,
                    &relative,
                    ir_variant::document,
                )
            });
        match loaded {
            Ok((document, gfx_errors)) => godot::builtin::vdict! {
                "ok" => true, "error" => "", "document" => &document, "gfx_errors" => gfx_errors as i64,
            },
            Err(error) => godot::builtin::vdict! {
                "ok" => false, "error" => error.as_str(), "document" => &VarDictionary::new(), "gfx_errors" => 0i64,
            },
        }
    }

    #[func]
    fn compile_rich_text(&self, text: GString) -> Array<VarDictionary> {
        ir_variant::segments(&compile_rich(&text.to_string(), self.ui()))
    }

    /// Wraps source text in the named role's EU4 color for later rich-text compilation.
    #[func]
    fn colorize_text(&self, text: GString, role: GString) -> GString {
        Self::styled_text(text, role, 0.0, 0.0)
    }

    #[func]
    fn styled_text(text: GString, rule: GString, value: f64, base: f64) -> GString {
        let role = crate::text_role::Role::resolve(&rule.to_string(), value, base);
        GString::from(role.paint(text).as_str())
    }

    #[func]
    fn text_role_code(rule: GString, value: f64, base: f64) -> GString {
        crate::text_role::Role::resolve(&rule.to_string(), value, base)
            .code()
            .into()
    }

    #[func]
    fn localise_rich_text(&self, key: GString) -> Array<VarDictionary> {
        let Some(ui) = self.ui() else {
            return Array::new();
        };
        let key = key.to_string();
        ui.localisation
            .raw(&key)
            .map(|text| ir_variant::segments(&compile_rich(text, Some(ui))))
            .unwrap_or_default()
    }

    #[func]
    fn get_eu4_ui_window(&self, index: i64, name: GString) -> GString {
        let Some(ui) = self.ui() else {
            return GString::new();
        };
        document_at(&self.ui_sessions, index)
            .filter(|(view, _)| *view == ui.view.id)
            .and_then(|(_, document)| window_json(document, &name.to_string()))
            .unwrap_or_default()
            .as_str()
            .into()
    }

    #[func]
    fn resolve_eu4_sprite(&mut self, name: GString) -> VarDictionary {
        // Map lettering can request a bitmap font before the first GUI document.
        let Some(view) = self.view("") else {
            return VarDictionary::new();
        };
        match session_mut(&mut self.ui_sessions, &view) {
            Ok(ui) => resolve_sprite(&[ui], &name.to_string()),
            Err(_) => VarDictionary::new(),
        }
    }

    /// 返回按钮各状态的 Godot 片元程序，或源不可用的原因。
    #[func]
    fn load_eu4_button_effect(&self, root: GString, effect_file: GString) -> VarDictionary {
        use augustus_eu4::interface::fx::FxTarget;

        let Some(view) = self.view(&root.to_string()) else {
            return VarDictionary::new();
        };
        let mut cache = self.fx.borrow_mut();
        let reference = effect_file.to_string();
        let output = cache
            .entry(view.id)
            .or_default()
            .buttons
            .entry(reference.clone())
            .or_insert_with(|| {
                match FxSource::load(&view.stack, &reference).and_then(|effect| {
                    if let Some((FxTarget::MapPost, _)) = effect.binding()? {
                        return Err(FxLoadError::Binding {
                            path: effect.path,
                            reason: "map_post 声明只能由地图后处理宿主使用".into(),
                        });
                    }
                    Ok(effect)
                }) {
                    Ok(effect) => ButtonProgram::new(&effect),
                    Err(error) => {
                        let status = match error {
                            FxLoadError::Missing(ref path)
                                if path
                                    .extension()
                                    .is_some_and(|ext| ext.eq_ignore_ascii_case("fxh")) =>
                            {
                                "invalid"
                            }
                            FxLoadError::Missing(_) => "missing",
                            FxLoadError::LegacyLua(_) => "legacy_lua",
                            _ => "invalid",
                        };
                        ButtonProgram {
                            status,
                            error: error.to_string(),
                            dependencies: Vec::new(),
                            states: Default::default(),
                            filter: "",
                        }
                    }
                }
            });
        output.output()
    }

    /// 返回当前目录自绑定的按钮效果，键为上游界面实际引用的 GFX 图块名。
    #[func]
    fn discover_eu4_button_effects(&self, root: GString) -> VarDictionary {
        use augustus_eu4::interface::fx::{FxTarget, discover_effects};

        let Some(view) = self.view(&root.to_string()) else {
            return VarDictionary::new();
        };
        let stack = view.stack;
        let mut output = VarDictionary::new();
        let files = match discover_effects(&stack, FxTarget::UiButton) {
            Ok(files) => files,
            Err(error) => {
                godot_warn!("{error}");
                return output;
            }
        };
        let mut plugins = files
            .into_iter()
            .filter_map(|file| match file {
                Ok(plugin) => Some(plugin),
                Err(error) => {
                    godot_warn!("{error}");
                    None
                }
            })
            .collect::<Vec<_>>();
        plugins.sort_by_key(|plugin| std::cmp::Reverse(plugin.binding.order));
        for plugin in plugins {
            let slot = plugin.binding.slot.as_deref().expect("ui_button Slot");
            let program = ButtonProgram::new(&plugin.source).output();
            let error = program.at("error").to::<GString>();
            if !error.is_empty() {
                godot_warn!("{error}");
            }
            if program.at("status").to::<GString>() != "supported" {
                continue;
            }
            if output.contains_key(slot) {
                godot_warn!(
                    "{}：按钮图块 {slot} 已绑定，按 Order 和路径优先级保留前一个效果",
                    plugin.source.path.display()
                );
            } else {
                output.set(slot, &program);
            }
        }
        output
    }

    /// 返回词条原文，保留 EU4 颜色码和占位符，供调用方拼接后一次排版；缺失时返回空串。
    #[func]
    fn localisation_source(&self, key: GString) -> GString {
        let key = key.to_string();
        self.ui()
            .and_then(|ui| ui.localisation.raw(&key))
            .unwrap_or_default()
            .into()
    }

    #[func]
    fn localise_eu4(&self, key: GString) -> GString {
        localise(self.ui().as_slice(), key.to_string().as_str())
            .as_str()
            .into()
    }

    /// 返回当前内容的消息设置目录，保留脚本顺序及各对象的默认投递方式。
    #[func]
    fn message_settings(&self) -> Array<VarDictionary> {
        let Some(ui) = self.ui() else {
            return Array::new();
        };
        ui.message_types
            .iter()
            .filter_map(|message| {
                let category = message.category.as_deref()?;
                let label = ui.localisation.raw(&format!("{}_SETUP", message.name))?;
                let mut audiences = VarDictionary::new();
                for channel in &message.channels {
                    audiences.set(
                        channel.audience.as_str(),
                        i64::from(channel.log == Some(true))
                            | i64::from(channel.popup == Some(true)) << 1
                            | i64::from(channel.pause_popup == Some(true)) << 2
                            | i64::from(channel.icon == Some(true)) << 3
                            | i64::from(channel.on_map == Some(true)) << 4,
                    );
                }
                Some(godot::builtin::vdict! {
                    "id" => message.name.as_str(),
                    "category" => category,
                    "title" => label,
                    "audiences" => &audiences,
                })
            })
            .collect()
    }

    /// 返回该安装目录界面词库中实际存在的加载提示，保留原文和换行。
    #[func]
    fn loading_tips(&self, root: GString) -> PackedStringArray {
        let mut tips = PackedStringArray::new();
        if let Some(view) = self.view(&root.to_string())
            && let Some(ui) = self.ui_sessions.iter().find(|ui| ui.view.id == view.id)
        {
            for (key, text) in &ui.localisation.values {
                if key.starts_with("LOADING_TIP_") && !text.is_empty() {
                    tips.push(text.as_str());
                }
            }
        }
        tips
    }

    #[func]
    fn resolve_color(&self, name: GString) -> VarDictionary {
        let mut result = VarDictionary::new();
        if let Some(rgb) = resolve_color(self.ui().as_slice(), name.to_string().as_str()) {
            result.set("r", i64::from(rgb.r));
            result.set("g", i64::from(rgb.g));
            result.set("b", i64::from(rgb.b));
        }
        result
    }

    /// 从精灵的 .gfx 声明选择进度效果；返回绘制颜色、方向及源加载状态。
    #[func]
    fn load_eu4_progress_effect(&self, sprite_name: GString) -> VarDictionary {
        let Some(session) = self.ui() else {
            return godot::builtin::vdict! { "status" => "missing" };
        };
        let Some(sprite) = session.sprites.resolve(&sprite_name.to_string()) else {
            return godot::builtin::vdict! { "status" => "missing" };
        };
        if !sprite.kind.eq_ignore_ascii_case("progressbartype") {
            return godot::builtin::vdict! { "status" => "unsupported" };
        }
        let field = |key: &str| {
            sprite
                .properties
                .iter()
                .find(|field| field.key.eq_ignore_ascii_case(key))
                .map(|field| &field.value)
        };
        let Some(reference) =
            field("effectFile").and_then(augustus_eu4::interface::UiScalar::from_value)
        else {
            return godot::builtin::vdict! { "status" => "missing" };
        };
        let textured = sprite.texture_file_1.is_some() || sprite.texture_file_2.is_some();
        let vertical = matches!(
            field("horizontal"),
            Some(augustus_eu4::interface::UiValue::Bool(false))
        );
        let reference = reference.to_text();
        let mut cache = self.fx.borrow_mut();
        let program = cache
            .entry(session.view.id)
            .or_default()
            .progress
            .entry((reference.clone(), textured, vertical))
            .or_insert_with(|| match FxSource::load(&session.view.stack, &reference) {
                Ok(source) => Ok(Programs(&source).progress_shader(textured, vertical)),
                Err(error) => {
                    let status = match error {
                        FxLoadError::Missing(_) => "missing",
                        FxLoadError::LegacyLua(_) => "legacy_lua",
                        _ => "invalid",
                    };
                    Err((status, error.to_string()))
                }
            });
        let shader = match program {
            Ok(Some(shader)) => shader,
            Ok(None) => return godot::builtin::vdict! { "status" => "unsupported" },
            Err((status, error)) => {
                return godot::builtin::vdict! { "status" => *status, "error" => error.as_str() };
            }
        };
        let colors = progress_color(field("color")).zip(progress_color(field("colortwo")));
        if !textured && colors.is_none() {
            return godot::builtin::vdict! { "status" => "unsupported" };
        }
        let (first, second) = colors.unwrap_or((Color::WHITE, Color::WHITE));
        godot::builtin::vdict! {
            "status" => "supported",
            "shader" => shader.as_str(),
            "textured" => textured,
            "vertical" => vertical,
            "first_color" => first,
            "second_color" => second,
        }
    }

    /// 返回 linechart 原版 FX 转译后的画布着色器源码，或源加载失败的原因。
    #[func]
    fn load_eu4_linechart_effect(&self) -> VarDictionary {
        let Some(session) = self.ui() else {
            return godot::builtin::vdict! { "status" => "missing" };
        };
        let mut cache = self.fx.borrow_mut();
        let program = cache
            .entry(session.view.id)
            .or_default()
            .linechart
            .get_or_insert_with(
                || match FxSource::load(&session.view.stack, "linechart.shader") {
                    Ok(source) => match Programs(&source).linechart_shader() {
                        Some(shader) => Ok(shader),
                        None => Err(("unsupported", String::new())),
                    },
                    Err(FxLoadError::Missing(_)) => Err(("missing", String::new())),
                    Err(FxLoadError::LegacyLua(_)) => Err(("legacy_lua", String::new())),
                    Err(error) => Err(("invalid", error.to_string())),
                },
            );
        match program {
            Ok(shader) => {
                godot::builtin::vdict! { "status" => "supported", "shader" => shader.as_str() }
            }
            Err((status, error)) => {
                godot::builtin::vdict! { "status" => *status, "error" => error.as_str() }
            }
        }
    }

    /// 根据 FX 路径返回各旗帜状态的蒙版倍率与颜色运算，或源加载失败的原因。
    #[func]
    fn load_eu4_flag_mask_effect(&self, root: GString, effect_file: GString) -> VarDictionary {
        let Some(view) = self.view(&root.to_string()) else {
            return VarDictionary::new();
        };
        let stack = view.stack;
        let source = match FxSource::load(&stack, &effect_file.to_string()) {
            Ok(source) => source,
            Err(error) => {
                let status = match error {
                    FxLoadError::Missing(_) => "missing",
                    FxLoadError::LegacyLua(_) => "legacy_lua",
                    _ => "invalid",
                };
                return godot::builtin::vdict! { "status" => status, "error" => error.to_string().as_str() };
            }
        };
        let mut states = VarDictionary::new();
        let mut alpha_scale = None;
        for (name, state) in source.masked_flag_states() {
            if name == "Up" {
                alpha_scale = Some(state.alpha_scale);
            }
            let [r, g, b] = state.rgb_delta;
            let grey = state
                .grey_weights
                .map_or_else(Variant::nil, |[r, g, b]| Vector3::new(r, g, b).to_variant());
            states.set(
                name,
                &godot::builtin::vdict! {
                    "alpha_scale" => state.alpha_scale,
                    "rgb_delta" => Vector3::new(r, g, b),
                    "grey_weights" => &grey,
                },
            );
        }
        match alpha_scale {
            Some(scale) => godot::builtin::vdict! {
                "status" => "supported_alpha", "alpha_scale" => scale, "states" => &states,
            },
            None => godot::builtin::vdict! { "status" => "unsupported", "states" => &states },
        }
    }

    #[func]
    fn get_bookmarks(&self) -> Array<VarDictionary> {
        let Some(view) = self.view("") else {
            return Array::new();
        };
        let stack = view.stack;
        let Ok(catalog) = augustus_eu4::assets::load_bookmarks(&stack) else {
            return Array::new();
        };
        let mut result = Array::new();
        let default = catalog.default_bookmark();
        for bookmark in &catalog.bookmarks {
            let mut item = VarDictionary::new();
            item.set("id", bookmark.id.as_str());
            item.set("name", bookmark.name.as_str());
            item.set("desc", bookmark.desc.as_str());
            item.set("date", bookmark.date.as_str());
            item.set("default", Some(bookmark) == default);
            if let Some(center) = bookmark.center {
                item.set("center", i64::from(center));
            }
            let mut countries = Array::<GString>::new();
            for country in &bookmark.countries {
                countries.push(country.as_str());
            }
            item.set("countries", &countries);
            let mut easy_countries = Array::<GString>::new();
            for country in &bookmark.easy_countries {
                easy_countries.push(country.as_str());
            }
            item.set("easy_countries", &easy_countries);
            result.push(&item);
        }
        result
    }

    #[func]
    fn get_dlcs(&self) -> Array<VarDictionary> {
        let Some(view) = self.view("") else {
            return Array::new();
        };
        let stack = view.stack;
        let Ok(catalog) = augustus_eu4::assets::load_dlcs(&stack) else {
            return Array::new();
        };
        let mut result = Array::new();
        for dlc in catalog.entries {
            let mut item = VarDictionary::new();
            item.set("id", dlc.id.as_str());
            item.set("name", dlc.name.as_str());
            if let Some(archive) = dlc.archive {
                item.set("archive", archive.as_str());
            }
            if let Some(category) = dlc.category {
                item.set("category", category.as_str());
            }
            result.push(&item);
        }
        result
    }

    /// 用当前内容视图分组读取首屏精灵。返回领取结果的回调；无法预读的素材仍按需加载。
    #[func(gd_self)]
    fn read_ui_icons(this: Gd<Self>, names: PackedStringArray) -> Variant {
        let bridge = this.bind();
        let Some(ui) = bridge.ui() else {
            return VarDictionary::new().to_variant();
        };
        let files: Vec<_> = names
            .as_slice()
            .iter()
            .filter_map(|name| {
                let name = name.to_string();
                let file = match ui.sprites.resolve(&name) {
                    Some(sprite) => sprite.texture_file.as_ref(),
                    None => ui.modifier_pictures.get(&name),
                }?;
                Some((name, file.clone()))
            })
            .collect();
        let stack = ui.view.art_stack.clone();
        let id = ui.view.id;
        let mut owner = this.clone();
        bridge
            .icon_reader
            .submit(
                move || {
                    let source = InterfaceSource::from_stack(stack);
                    let read = |files: &[(String, String)]| {
                        files
                            .iter()
                            .filter_map(|(name, file)| {
                                let path = source.resolve_texture(file).ok()?;
                                if !path.extension()?.eq_ignore_ascii_case("dds") {
                                    return None;
                                }
                                let image = decode_ui_dds(&path)?;
                                Some((name.clone(), path, image))
                            })
                            .collect::<Vec<_>>()
                    };
                    if files.len() < 8 {
                        return read(&files);
                    }
                    std::thread::scope(|scope| {
                        let (a, b) = files.split_at(files.len() / 2);
                        let other = scope.spawn(|| read(b));
                        let mut icons = read(a);
                        icons.extend(other.join().unwrap_or_default());
                        icons
                    })
                },
                move |icons| {
                    let mut bridge = owner.bind_mut();
                    let mut loaded = VarDictionary::new();
                    if bridge.view("").is_some_and(|view| view.id == id) {
                        for (name, path, decoded) in icons {
                            let key = (id, path);
                            if let Some(texture) = bridge.textures.get(&key) {
                                loaded.set(name.as_str(), texture);
                            } else if let Some(image) = ui_image(decoded)
                                && let Some(texture) = ImageTexture::create_from_image(&image)
                            {
                                loaded.set(name.as_str(), &texture);
                                bridge.textures.insert(key, texture);
                            }
                        }
                    }
                    godot::builtin::vdict! { "icons" => &loaded }.to_variant()
                },
            )
            .map_or_else(
                || VarDictionary::new().to_variant(),
                |poll| poll.to_variant(),
            )
    }

    #[func]
    fn load_texture(&mut self, path: GString) -> Option<Gd<ImageTexture>> {
        let path = PathBuf::from(path.to_string());
        let (view, path) = self.asset_path(path)?;
        let key = (view, path.clone());
        if let Some(texture) = self.textures.get(&key) {
            return Some(texture.clone());
        }
        let image = decode_texture_image(&path)?;
        let texture = ImageTexture::create_from_image(&image)?;
        self.textures.insert(key, texture.clone());
        Some(texture)
    }

    /// 按当前内容视图解析 `path`，返回可独立修改的 CPU 图像，供盾徽等合成使用。
    /// 路径无法解析或图像无法解码时返回 `None`。
    #[func]
    fn load_texture_image(&self, path: GString) -> Option<Gd<Image>> {
        let (_, path) = self.asset_path(PathBuf::from(path.to_string()))?;
        decode_texture_image(&path).filter(|image| !image.is_empty())
    }

    #[func]
    fn read_content_text(&self, root: GString, relative: GString) -> GString {
        let bytes = self
            .content_bytes(&root.to_string(), &relative.to_string())
            .unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        GString::from(text.as_ref())
    }

    /// 返回安装目录的盾牌光晕变化幅度，供顶栏和外交页共用。
    #[func]
    fn load_eu4_shield_glow_range(&self, root: GString) -> f32 {
        let Some(view) = self.view(&root.to_string()) else {
            return Default::default();
        };
        let stack = view.stack;
        augustus_eu4::map::graphics::GraphicsDefines::read(&stack).shield_glow_range
    }

    #[func]
    fn read_content_bytes(&self, root: GString, relative: GString) -> PackedByteArray {
        self.content_bytes(&root.to_string(), &relative.to_string())
            .map_or_else(PackedByteArray::new, PackedByteArray::from)
    }

    #[func]
    fn resolve_sprite(&self, name: GString) -> VarDictionary {
        resolve_sprite(self.ui().as_slice(), name.to_string().as_str())
    }

    #[func]
    fn localise(&self, key: GString) -> GString {
        localise(self.ui().as_slice(), key.to_string().as_str())
            .as_str()
            .into()
    }

    #[func]
    fn load_bitmap_font_data(&self, font_name_or_path: GString) -> VarDictionary {
        let path = PathBuf::from(font_name_or_path.to_string().replace('\\', "/"));
        let Some((_, path)) = self.asset_path(path) else {
            return VarDictionary::new();
        };
        let Ok(bytes) = std::fs::read(&path) else {
            return VarDictionary::new();
        };
        let Ok(font) = augustus_eu4::assets::fnt::parse_fnt_bytes(&path, &bytes) else {
            return VarDictionary::new();
        };
        let mut result = VarDictionary::new();
        result.set("face", font.face.as_str());
        result.set("size", i64::from(font.face_size));
        result.set("line_height", i64::from(font.line_height));
        result.set("base", i64::from(font.base));
        if let Some(width) = font.scale_width {
            result.set("scale_width", i64::from(width));
        }
        if let Some(height) = font.scale_height {
            result.set("scale_height", i64::from(height));
        }
        let mut pages = Array::<VarDictionary>::new();
        for page in font.pages {
            let mut item = VarDictionary::new();
            item.set("id", i64::from(page.id));
            item.set("file", page.file.as_str());
            pages.push(&item);
        }
        result.set("pages", &pages);
        let mut glyphs = Array::<VarDictionary>::new();
        for glyph in font.glyphs {
            let mut item = VarDictionary::new();
            item.set("id", i64::from(glyph.id));
            item.set("x", i64::from(glyph.x));
            item.set("y", i64::from(glyph.y));
            item.set("width", i64::from(glyph.width));
            item.set("height", i64::from(glyph.height));
            item.set("xoffset", i64::from(glyph.xoffset));
            item.set("yoffset", i64::from(glyph.yoffset));
            item.set("xadvance", i64::from(glyph.xadvance));
            item.set("page", i64::from(glyph.page));
            if let Some(channel) = glyph.channel {
                item.set("channel", i64::from(channel));
            }
            glyphs.push(&item);
        }
        result.set("glyphs", &glyphs);
        result
    }
}

fn decode_texture_image(path: &Path) -> Option<Gd<Image>> {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("dds"))
    {
        ui_image(decode_ui_dds(path)?)
    } else {
        if !path.is_file() {
            return None;
        }
        Image::load_from_file(&path.to_string_lossy().to_string())
    }
}

fn decode_ui_dds(path: &Path) -> Option<DecodedImage> {
    let bytes = std::fs::read(path).ok()?;
    let mut decoded = augustus_eu4::assets::decode_dds_bytes(path, &bytes).ok()?;
    restore_dxt1_transparency(&bytes, &mut decoded);
    Some(decoded)
}

fn ui_image(decoded: DecodedImage) -> Option<Gd<Image>> {
    let width = i32::try_from(decoded.width).ok()?;
    let height = i32::try_from(decoded.height).ok()?;
    let pixels = PackedByteArray::from(decoded.rgba8.as_slice());
    Image::create_from_data(width, height, false, Format::RGBA8, &pixels)
}

/// DXT1 透明模式（color0 <= color1）的索引 3 在 EU4 贴图中用作抠空点击层；补齐透明通道。
fn restore_dxt1_transparency(bytes: &[u8], image: &mut augustus_eu4::assets::DecodedImage) {
    if bytes.len() < 128 || &bytes[84..88] != b"DXT1" {
        return;
    }
    let width = image.width as usize;
    let height = image.height as usize;
    let blocks_x = width.div_ceil(4);
    let blocks_y = height.div_ceil(4);
    if bytes.len() < 128 + blocks_x * blocks_y * 8 {
        return;
    }
    let mut offset = 128;
    for block_y in 0..blocks_y {
        for block_x in 0..blocks_x {
            let color0 = u16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
            let color1 = u16::from_le_bytes([bytes[offset + 2], bytes[offset + 3]]);
            let indices = u32::from_le_bytes([
                bytes[offset + 4],
                bytes[offset + 5],
                bytes[offset + 6],
                bytes[offset + 7],
            ]);
            offset += 8;
            if color0 > color1 {
                continue;
            }
            for pixel in 0..16 {
                if (indices >> (pixel * 2)) & 3 != 3 {
                    continue;
                }
                let x = block_x * 4 + pixel % 4;
                let y = block_y * 4 + pixel / 4;
                if x < width && y < height {
                    image.rgba8[(y * width + x) * 4 + 3] = 0;
                }
            }
        }
    }
}

#[derive(Default)]
struct ViewFx {
    shadow_cutoff: Option<Option<f64>>,
    text: Option<String>,
    ink: Option<MapInk>,
    strait: Option<String>,
    models: Option<ModelPrograms>,
    linechart: Option<LinechartResult>,
    progress: HashMap<(String, bool, bool), ProgressProgram>,
    buttons: HashMap<String, ButtonProgram>,
}

type LinechartResult = Result<String, (&'static str, String)>;

struct MapInk {
    arrows: Vec<crate::fx::MapArrow>,
    names: String,
    light: [f32; 3],
}

struct ModelPrograms {
    meshes: Vec<(&'static str, crate::fx::ModelEffect)>,
    tree: String,
    light: [f32; 3],
}

fn model_programs(stack: &augustus_eu4::content::ContentStack) -> ModelPrograms {
    const TAGS: &[&str] = &[
        "PdxMeshStandard",
        "PdxMeshStandardSkinned",
        "PdxMeshAdvanced",
        "PdxMeshAdvancedSkinned",
        "PdxMeshSnow",
        "PdxMeshSnowSkinned",
        "PdxMeshTextureAtlas",
        "PdxMeshTextureAtlasSkinned",
        "PdxMeshColor",
        "PdxMeshColorSkinned",
        "PdxMeshAlphaBlend",
        "PdxMeshAlphaBlendSkinned",
        "PdxMeshAlphaBlendNoZWriteSkinned",
        "PdxMeshStandard_NoFoW_NoTI",
        "PdxMeshStandard_NoFoW_NoTISkinned",
    ];

    let meshes = match FxSource::load(stack, "pdxmesh.shader") {
        Ok(source) => TAGS
            .iter()
            .filter_map(|&tag| Some((tag, Programs(&source).model_effect(tag)?)))
            .collect(),
        Err(FxLoadError::Missing(_)) => Vec::new(),
        Err(error) => {
            godot_warn!("{error}");
            Vec::new()
        }
    };
    let tree = load_fx("tree.shader", stack, |program| program.tree_effect());
    let light = augustus_eu4::map::graphics::GraphicsDefines::read(stack).water_light_direction;
    ModelPrograms {
        meshes,
        tree,
        light,
    }
}

type ProgressProgram = Result<Option<String>, (&'static str, String)>;

struct ButtonProgram {
    status: &'static str,
    error: String,
    dependencies: Vec<String>,
    states: std::collections::BTreeMap<&'static str, String>,
    filter: &'static str,
}

fn load_fx(
    reference: &str,
    stack: &augustus_eu4::content::ContentStack,
    translate: impl FnOnce(Programs<'_>) -> Option<String>,
) -> String {
    match FxSource::load(stack, reference) {
        Ok(source) => translate(Programs(&source)).unwrap_or_else(|| {
            godot_warn!("{reference}: source program is unsupported");
            String::new()
        }),
        Err(FxLoadError::Missing(path)) if path.extension().is_some_and(|ext| ext != "fxh") => {
            String::new()
        }
        Err(error) => {
            godot_warn!("{error}");
            String::new()
        }
    }
}

impl AugustusAssetBridge {
    fn retain_assets(&self, view: Option<i64>) {
        self.reader.borrow_mut().retain_views(|id| Some(id) == view);
        let mut reader = self.music_durations.borrow_mut();
        if reader
            .job
            .as_ref()
            .is_some_and(|job| Some(job.view) != view)
        {
            reader.job = None;
        }
        self.dds_origins
            .borrow_mut()
            .retain(|request, _| Some(request.view) == view);
        self.dds.borrow_mut().retain(|(id, _), _| Some(*id) == view);
    }

    fn view(&self, root: &str) -> Option<ContentView> {
        if let Some((scoped, id)) = &self.opening_scope {
            if !root.is_empty() && root != scoped {
                return None;
            }
            return self
                .session
                .as_ref()?
                .bind()
                .opening_content_view(scoped)
                .filter(|view| view.id == *id);
        }
        if let Some(session) = &self.session {
            let session = session.bind();
            if let Some(view) = session.content_view(root) {
                return Some(view);
            }
            if session.content_view("").is_some() {
                return None;
            }
        }
        let mut preview = self.preview.borrow_mut();
        if !root.is_empty() && preview.as_ref().is_none_or(|view| view.directory != root) {
            self.retain_assets(None);
            *preview = Some(ContentView::open(root.to_owned()));
        }
        preview.clone()
    }

    fn ui(&self) -> Option<&UiSession> {
        let view = self.view("")?;
        self.ui_sessions.iter().find(|ui| ui.view.id == view.id)
    }

    fn asset_path(&self, path: PathBuf) -> Option<(i64, PathBuf)> {
        if let Some(view) = self.view("") {
            if path.is_relative() {
                return resolve_texture(&view, &path.to_string_lossy())
                    .ok()
                    .map(|path| (view.id, path));
            }
            for layer in view.art_stack.layers().iter().rev() {
                if let augustus_eu4::content::MountSource::Directory(root) = &layer.source
                    && let Some(relative) = mounted_relative(&path, root)
                {
                    return resolve_texture(&view, &relative.to_string_lossy())
                        .ok()
                        .map(|path| (view.id, path));
                }
            }
        }
        path.is_absolute().then_some((0, path))
    }

    fn content_bytes(&self, root: &str, relative: &str) -> Option<Vec<u8>> {
        let path = normalize_relative_path(relative)?;
        let view = self.view(root)?;
        let stack = if path.starts_with("gfx")
            || path.starts_with("sound")
            || path.starts_with("music")
            || path.starts_with("map/terrain")
            || path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("gfx"))
        {
            view.art_stack
        } else {
            view.stack
        };
        stack.read(path).ok().map(|file| file.bytes)
    }
}

fn mounted_relative(path: &Path, root: &Path) -> Option<PathBuf> {
    use augustus_eu4::content::content_suffix;
    let absolute_root = std::path::absolute(root).ok()?;
    let absolute_path = std::path::absolute(path).ok()?;
    if let Some(relative) = content_suffix(&absolute_path, &absolute_root) {
        return Some(relative.to_path_buf());
    }

    // Resolve aliases of the mount directory, retaining the original virtual
    // suffix even if the leaf is missing or is itself a symlink.
    let canonical_root = absolute_root.canonicalize().ok()?;
    for ancestor in absolute_path.ancestors().skip(1) {
        if let Ok(directory) = ancestor.canonicalize()
            && let Some(relative) = content_suffix(&directory, &canonical_root)
        {
            return Some(relative.join(absolute_path.strip_prefix(ancestor).ok()?));
        }
    }
    None
}

impl ButtonProgram {
    fn new(effect: &FxSource) -> Self {
        let (states, rejected) = Programs(effect).button_programs();
        let (status, error) = if states.is_empty() && rejected.is_empty() {
            (
                "unsupported",
                format!(
                    "{}：没有声明按钮状态 Up、Over、Down、Disable 或 Greyed 系列",
                    effect.path.display()
                ),
            )
        } else if !rejected.is_empty() {
            let status = if states.is_empty() {
                "unsupported"
            } else {
                "supported"
            };
            (
                status,
                format!(
                    "{}：无法转译按钮状态 {}；需要已绑定的顶点入口，以及只使用 MapTexture、UV、Color 和受支持算术的片元程序",
                    effect.path.display(),
                    rejected.join("、")
                ),
            )
        } else {
            ("supported", String::new())
        };
        let dependencies = effect
            .units
            .iter()
            .map(|unit| unit.path.to_string_lossy().replace('\\', "/"))
            .collect();
        Self {
            status,
            error,
            dependencies,
            states,
            filter: Programs(effect).button_filter().unwrap_or_default(),
        }
    }

    fn output(&self) -> VarDictionary {
        if self.states.is_empty() && self.dependencies.is_empty() {
            return godot::builtin::vdict! { "status" => self.status, "error" => self.error.as_str() };
        }
        let mut states = VarDictionary::new();
        for (name, code) in &self.states {
            states.set(*name, code.as_str());
        }
        let dependencies =
            PackedStringArray::from_iter(self.dependencies.iter().map(GString::from));
        godot::builtin::vdict! {
            "status" => self.status, "error" => self.error.as_str(), "dependencies" => &dependencies,
            "states" => &states, "filter" => self.filter,
        }
    }
}

fn compile_rich<T>(text: &str, session: Option<&UiSession<T>>) -> Vec<RichSegment> {
    match session {
        Some(ui) => compile_eu4_rich_text(text, &ui.colors, Some(&ui.sprites)),
        None => compile_eu4_rich_text(text, &InterfaceColors::default(), None),
    }
}

pub(crate) struct UiSession<T = VarDictionary> {
    view: ContentView,
    documents: HashMap<PathBuf, (GuiDocument, String)>,
    ir_documents: HashMap<PathBuf, T>,
    indices: HashMap<PathBuf, i64>,
    sprites: GfxCatalog,
    modifier_pictures: HashMap<String, String>,
    overlay_patches: Vec<UiOverlayPatch>,
    localisation: std::sync::Arc<LocalisationCatalog>,
    colors: InterfaceColors,
    message_types: Vec<MessageType>,
}

fn read_gui(view: &ContentView, relative: &Path) -> Result<(GuiDocument, String), String> {
    let source = view
        .stack
        .resolve(relative)
        .map_err(|error| error.to_string())?;
    let absolute = source
        .source_path
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if !absolute.starts_with(
        source
            .layer_root
            .canonicalize()
            .map_err(|error| error.to_string())?,
    ) {
        return Err("界面路径必须位于内容目录内".to_owned());
    }
    let bytes = std::fs::read(&absolute).map_err(|error| error.to_string())?;
    let document = augustus_eu4::interface::parse_gui_bytes(&absolute, &bytes)
        .map_err(|error| error.to_string())?;
    Ok((document, source.layer_id))
}

fn load_ir<T: Clone>(
    sessions: &mut Vec<UiSession<T>>,
    view: &ContentView,
    relative: &str,
    encode: impl FnOnce(&augustus_eu4::interface::UiDocument) -> T,
) -> Result<(T, usize), String> {
    let relative = normalize_relative_path(relative)
        .ok_or_else(|| "界面路径必须是安全的相对路径".to_owned())?;
    let session = session_mut(sessions, view)?;
    if let Some(document) = session.ir_documents.get(&relative) {
        return Ok((document.clone(), session.sprites.errors.len()));
    }
    let (doc, layer) = gui_entry(session, &relative)?;
    let mut ir = lower_gui_document(doc, &relative.to_string_lossy(), layer);
    apply_overlay_patches(&mut ir, &session.overlay_patches);
    let document = encode(&ir);
    session.ir_documents.insert(relative, document.clone());
    Ok((document, session.sprites.errors.len()))
}

fn gui_entry<'a, T>(
    session: &'a mut UiSession<T>,
    path: &Path,
) -> Result<&'a (GuiDocument, String), String> {
    match session.documents.entry(path.to_path_buf()) {
        std::collections::hash_map::Entry::Occupied(entry) => Ok(entry.into_mut()),
        std::collections::hash_map::Entry::Vacant(entry) => {
            Ok(entry.insert(read_gui(&session.view, path)?))
        }
    }
}

fn load_document(
    sessions: &mut Vec<UiSession>,
    view: &ContentView,
    relative: &str,
) -> VarDictionary {
    let Some(path) = normalize_relative_path(relative) else {
        return failure("界面路径必须是安全的相对路径".to_owned());
    };
    let session = match session_mut(sessions, view) {
        Ok(session) => session,
        Err(error) => return failure(error),
    };
    let json = match gui_entry(session, &path) {
        Ok((document, _)) => document_json(document),
        Err(error) => return failure(error),
    };
    // Indices are allocated independently of the order views were opened.
    let index = *session.indices.entry(path.clone()).or_insert_with(|| {
        static NEXT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    });
    godot::builtin::vdict! {
        "ok" => true, "error" => "", "index" => index, "json" => json.as_str(),
        "gfx_errors" => session.sprites.errors.len() as i64,
    }
}

pub(crate) fn resolve_sprite(sessions: &[&UiSession], name: &str) -> VarDictionary {
    let mut info = VarDictionary::new();
    if name.is_empty() {
        return info;
    }
    for session in sessions.iter().rev() {
        let Some(sprite) = session.sprites.resolve(name) else {
            if let Some(texture) = session.modifier_pictures.get(name)
                && let Ok(path) = resolve_texture(&session.view, texture)
            {
                info.set("name", name);
                info.set("texture_file", texture.as_str());
                info.set("absolute_path", path.display().to_string().as_str());
                return info;
            }
            continue;
        };
        info.set("name", sprite.name.as_str());
        match sprite.declared_size() {
            Some(SpriteSize::Extent([width, height])) => {
                info.set("size", Vector2::new(width, height))
            }
            Some(SpriteSize::Radius(radius)) => info.set("size", radius),
            None => {}
        }
        if sprite.kind.eq_ignore_ascii_case("linecharttype") {
            let property = |key: &str| {
                sprite
                    .properties
                    .iter()
                    .find(|field| field.key.eq_ignore_ascii_case(key))
                    .map(|field| &field.value)
            };
            if let Some(augustus_eu4::interface::UiValue::Object(fields)) = property("size") {
                let axis = |name: &str| {
                    fields
                        .iter()
                        .find(|field| field.key.eq_ignore_ascii_case(name))
                        .and_then(|field| {
                            augustus_eu4::interface::UiScalar::from_value(&field.value)
                        })
                        .and_then(|value| value.to_text().trim().parse::<f32>().ok())
                };
                if let (Some(x), Some(y)) = (axis("x"), axis("y"))
                    && x > 0.0
                    && y > 0.0
                {
                    info.set("size", Vector2::new(x, y));
                }
            }
            if let Some(width) = property("linewidth")
                .and_then(augustus_eu4::interface::UiScalar::from_value)
                .and_then(|value| value.to_text().trim().parse::<f32>().ok())
                .filter(|value| *value > 0.0)
            {
                info.set("line_width", f64::from(width));
            }
        }
        if let Some([x, y]) = sprite.declared_border_size() {
            info.set(
                "border_size",
                &godot::builtin::vdict! { "x" => x, "y" => y },
            );
        }
        if let Some(effect) = sprite
            .properties
            .iter()
            .find(|f| f.key.eq_ignore_ascii_case("effectFile"))
            .and_then(|f| augustus_eu4::interface::UiScalar::from_value(&f.value))
        {
            let file = effect.to_text().replace('\\', "/");
            info.set("effect_file", file.as_str());
        }
        if sprite.kind.eq_ignore_ascii_case("bitmapfont") {
            let mut palette = VarDictionary::new();
            for (code, color) in sprite.font_text_colors() {
                palette.set(code.as_str(), color.hex().as_str());
            }
            info.set("text_colors", &palette);
            for (field, key) in [("color", "font_color"), ("border_color", "text_border")] {
                if let Some(color) = sprite
                    .properties
                    .iter()
                    .find(|property| property.key.eq_ignore_ascii_case(field))
                    .and_then(|property| bitmap_color(&property.value))
                {
                    info.set(key, color);
                }
            }
        }
        match sprite.texture_file.as_deref() {
            Some(texture) => {
                info.set("texture_file", texture);
                match resolve_texture(&session.view, texture) {
                    Ok(path) => info.set("absolute_path", path.display().to_string().as_str()),
                    Err(error) => info.set("error", error.to_string().as_str()),
                }
            }
            None => info.set("texture_file", &Variant::nil()),
        }
        match sprite.frames {
            Some(frames) => info.set("frames", i64::from(frames)),
            None => info.set("frames", &Variant::nil()),
        }
        if sprite.kind.eq_ignore_ascii_case("frameAnimatedSpriteType") {
            for field in &sprite.properties {
                if field.key.eq_ignore_ascii_case("animation_rate_fps")
                    && let Some(rate) = augustus_eu4::interface::UiScalar::from_value(&field.value)
                    && let Ok(rate) = rate.to_text().parse::<f64>()
                {
                    info.set("animation_rate_fps", rate);
                }
                if field.key.eq_ignore_ascii_case("looping")
                    && let augustus_eu4::interface::UiValue::Bool(looping) = &field.value
                {
                    info.set("looping", *looping);
                }
            }
        }
        set_texture_slot(
            &mut info,
            &session.view,
            "1",
            sprite.texture_file_1.as_deref(),
        );
        set_texture_slot(
            &mut info,
            &session.view,
            "2",
            sprite.texture_file_2.as_deref(),
        );
        set_texture_slot(
            &mut info,
            &session.view,
            "3",
            sprite.texture_file_3.as_deref(),
        );
        return info;
    }
    info
}

pub(crate) fn resolve_color(
    sessions: &[&UiSession],
    name: &str,
) -> Option<augustus_eu4::interface::Rgb> {
    sessions
        .iter()
        .rev()
        .find_map(|session| session.colors.resolve(name))
}

pub(crate) fn localise<T>(sessions: &[&UiSession<T>], key: &str) -> String {
    if key.is_empty() {
        return String::new();
    }
    for session in sessions.iter().rev() {
        if let Some(text) = session.localisation.format_key_with(key, &session.colors) {
            return text;
        }
    }
    String::new()
}

fn bitmap_color(value: &augustus_eu4::interface::UiValue) -> Option<Color> {
    use augustus_eu4::interface::{UiScalar, UiValue};
    if matches!(value, UiValue::Array(_)) {
        return progress_color(Some(value));
    }
    let text = UiScalar::from_value(value)?.to_text();
    let hex = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))?;
    let [a, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some(Color::from_rgba8(r, g, b, a))
}

fn progress_color(value: Option<&augustus_eu4::interface::UiValue>) -> Option<Color> {
    use augustus_eu4::interface::{UiScalar, UiValue};
    let UiValue::Array(values) = value? else {
        return None;
    };
    let channel = |value| {
        UiScalar::from_value(value)?
            .to_text()
            .trim_end_matches(['f', 'F'])
            .parse::<f32>()
            .ok()
            .filter(|value| value.is_finite())
    };
    match values.as_slice() {
        [r, g, b] => Some(Color::from_rgb(channel(r)?, channel(g)?, channel(b)?)),
        [r, g, b, a] => Some(Color::from_rgba(
            channel(r)?,
            channel(g)?,
            channel(b)?,
            channel(a)?,
        )),
        _ => None,
    }
}

fn session_mut<'a, T>(
    sessions: &'a mut Vec<UiSession<T>>,
    view: &ContentView,
) -> Result<&'a mut UiSession<T>, String> {
    if let Some(index) = sessions
        .iter()
        .position(|session| session.view.id == view.id)
    {
        return Ok(&mut sessions[index]);
    }
    let source = InterfaceSource::from_stack(view.stack.clone());
    let sprites = InterfaceSource::from_stack(view.art_stack.clone())
        .load_gfx_catalog()
        .map_err(|error| error.to_string())?;
    let localisation = view
        .ui_text
        .load(&view.stack)
        .map_err(|error| error.to_string())?;
    let (mut colors, color_errors) = source.load_colors();
    if let Some(error) = color_errors.into_iter().next() {
        return Err(error);
    }
    augustus_eu4::interface::absorb_text_colors(&sprites, &mut colors);
    let (message_types, message_errors) = source.load_message_types();
    if let Some(error) = message_errors.into_iter().next() {
        return Err(error);
    }
    let (overlay_patches, diagnostics) = source.overlay_patches();
    for diagnostic in diagnostics {
        godot_warn!("{}", diagnostic);
    }
    // The stock modifier pictures share the colony icon's texture directory,
    // but most of them have no individual spriteType declaration.
    let mut modifier_pictures = HashMap::new();
    if let Some(texture) = sprites
        .resolve("GFX_colony_icon")
        .and_then(|s| s.texture_file.as_deref())
    {
        let path = Path::new(texture);
        if let (Some(dir), Some(ext)) = (path.parent(), path.extension().and_then(|e| e.to_str()))
            && let Ok(files) = view.art_stack.list_files(dir, ext, false)
        {
            for file in files {
                if let Some(stem) = file.file_stem().and_then(|s| s.to_str()) {
                    modifier_pictures.insert(
                        format!("GFX_modifier_{stem}"),
                        file.to_string_lossy().into_owned(),
                    );
                }
            }
        }
    }
    sessions.push(UiSession {
        modifier_pictures,
        overlay_patches,
        view: view.clone(),
        documents: HashMap::new(),
        ir_documents: HashMap::new(),
        indices: HashMap::new(),
        sprites,
        localisation,
        colors,
        message_types,
    });
    Ok(sessions.last_mut().expect("会话刚插入"))
}

/// 声明的扩展名经常和磁盘上的文件不一致，例如 `.tga` 实际是 `.dds`。
fn set_texture_slot(
    info: &mut VarDictionary,
    view: &ContentView,
    slot: &str,
    texture: Option<&str>,
) {
    let Some(texture) = texture.filter(|text| !text.is_empty()) else {
        return;
    };
    info.set(format!("texture_file_{slot}").as_str(), texture);
    match resolve_texture(view, texture) {
        Ok(path) => info.set(
            format!("absolute_path_{slot}").as_str(),
            path.display().to_string().as_str(),
        ),
        Err(error) => info.set("error", error.to_string().as_str()),
    }
}

fn resolve_texture(view: &ContentView, texture: &str) -> Result<PathBuf, augustus_eu4::Error> {
    InterfaceSource::from_stack(view.art_stack.clone()).resolve_texture(texture)
}

fn failure(message: String) -> VarDictionary {
    let mut result = VarDictionary::new();
    result.set("ok", false);
    result.set("error", message.as_str());
    result.set("index", -1i64);
    result.set("json", "");
    result.set("gfx_errors", 0i64);
    result
}

fn document_at(sessions: &[UiSession], index: i64) -> Option<(i64, &GuiDocument)> {
    for session in sessions {
        if let Some((path, _)) = session.indices.iter().find(|(_, id)| **id == index) {
            return Some((session.view.id, &session.documents[path].0));
        }
    }
    None
}

pub(crate) fn normalize_relative_path(relative: &str) -> Option<PathBuf> {
    let normalized = relative.replace('\\', "/");
    let has_drive_prefix = normalized.as_bytes().get(1) == Some(&b':')
        && normalized
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic);
    let path = Path::new(&normalized);
    if has_drive_prefix
        || path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir
                    | std::path::Component::Prefix(_)
                    | std::path::Component::RootDir
            )
        })
    {
        return None;
    }
    let mut result = PathBuf::new();
    for component in path.components() {
        if let std::path::Component::Normal(value) = component {
            result.push(value);
        }
    }
    (!result.as_os_str().is_empty()).then_some(result)
}

/// Native wire format for the renderer. Frozen collections keep the cached tree shared.
mod ir_variant {
    use augustus_eu4::interface::{RichSegment, UiField, UiScalar, UiValue, UiVec2, ir::*};
    use godot::{builtin::vdict, prelude::*};

    fn array<T: godot::meta::Element + ToGodot>(items: impl Iterator<Item = T>) -> Array<T> {
        items.collect::<Array<T>>().into_read_only()
    }

    fn optional<T: ToGodot>(value: Option<T>) -> Variant {
        value.map_or_else(Variant::nil, |value| value.to_variant())
    }

    fn text(value: &Option<String>) -> Variant {
        optional(value.as_deref().map(GString::from))
    }

    pub(super) fn document(doc: &UiDocument) -> VarDictionary {
        let mut templates = VarDictionary::new();
        for (name, template) in &doc.templates {
            templates.set(name.as_str(), &node(template));
        }
        let coordinate_space = match doc.coordinate_space {
            UiCoordSpace::Baseline1080 => "baseline_1080",
            UiCoordSpace::ViewportAnchored => "viewport_anchored",
            UiCoordSpace::FlowLayout => "flow_layout",
        };
        vdict! {
            "id" => doc.id.as_str(), "source_layer" => doc.source_layer.as_str(),
            "coordinate_space" => coordinate_space, "roots" => &array(doc.roots.iter().map(node)),
            "templates" => &templates.into_read_only(), "properties" => &fields(&doc.properties),
        }
        .into_read_only()
    }

    fn node(node: &UiNode) -> VarDictionary {
        use UiWidgetKind::*;
        let kind = match &node.kind {
            Window => "window",
            Container => "container",
            Text => "text",
            Icon => "icon",
            Shield => "shield",
            Button => "button",
            CheckBox => "check_box",
            EditBox => "edit_box",
            Slider => "slider",
            ProgressBar => "progress_bar",
            List => "list",
            Grid => "grid",
            OverlappingBox => "overlapping_box",
            Scrollbar => "scrollbar",
            SlotAnchor => "slot_anchor",
            Unknown(_) => "unknown",
        };
        let interaction = &node.interaction;
        let interaction = vdict! {
            "pass_through" => &optional(interaction.pass_through), "moveable" => interaction.moveable,
            "shortcut" => &text(&interaction.shortcut), "click_sound" => &text(&interaction.click_sound),
            "tooltip_key" => &text(&interaction.tooltip_key), "tooltip_ref" => &text(&interaction.tooltip_ref),
            "delayed_tooltip_key" => &text(&interaction.delayed_tooltip_key),
        }.into_read_only();
        let unknown_kind = if let Unknown(name) = &node.kind {
            Some(GString::from(name.as_str()))
        } else {
            None
        };
        vdict! {
            "name" => &text(&node.name), "source_type" => &text(&node.source_type),
            "kind" => kind, "unknown_kind" => &optional(unknown_kind),
            "layout" => &layout(&node.layout), "style" => &style(&node.style), "interaction" => &interaction,
            "bindings" => &array(node.bindings.iter().map(binding)), "actions" => &array(node.actions.iter().map(action)),
            "slots" => &array(node.slots.iter().map(|name| GString::from(name.as_str()))),
            "children" => &array(node.children.iter().map(self::node)), "extensions" => &fields(&node.extensions),
        }.into_read_only()
    }

    fn layout(spec: &UiLayoutSpec) -> VarDictionary {
        let mode = match &spec.mode {
            UiLayoutMode::Absolute(layout) => vdict! {
                "kind" => "absolute", "anchor" => layout.anchor.as_str(),
                "position" => &optional(layout.position.as_ref().map(vec2)),
                "show_position" => &optional(layout.show_position.as_ref().map(vec2)),
                "hide_position" => &optional(layout.hide_position.as_ref().map(vec2)),
                "size" => &optional(layout.size.as_ref().map(vec2)), "max_size" => &axes(&layout.max_size),
                "fullscreen" => layout.fullscreen,
            },
            UiLayoutMode::Flex(layout) => vdict! {
                "kind" => "flex", "direction" => match layout.direction {
                    FlexDirection::Row => "row", FlexDirection::Column => "column",
                }, "gap" => layout.gap, "padding" => &array(layout.padding.into_iter()),
                "align_items" => match layout.align_items {
                    FlexAlign::Start => "start", FlexAlign::Center => "center", FlexAlign::End => "end", FlexAlign::Stretch => "stretch",
                }, "justify" => match layout.justify {
                    FlexJustify::Start => "start", FlexJustify::Center => "center", FlexJustify::End => "end", FlexJustify::SpaceBetween => "space_between",
                }, "grow" => layout.grow, "min_size" => &optional(layout.min_size.map(|[x, y]| Vector2::new(x, y))),
            },
            UiLayoutMode::Grid(layout) => vdict! {
                "kind" => "grid", "columns" => i64::from(layout.columns), "max_rows" => &optional(layout.max_rows.map(i64::from)),
                "slot_size" => &optional(layout.slot_size.map(|[x, y]| Vector2::new(x, y))), "h_gap" => layout.h_gap, "v_gap" => layout.v_gap,
            },
        }.into_read_only();
        let items = spec.items.as_ref().map(|items| {
            vdict! {
                "spacing" => &optional(items.spacing.as_ref().map(scalar)),
                "slot_size" => &optional(items.slot_size.as_ref().map(vec2)),
                "max_columns" => &optional(items.max_columns.as_ref().map(scalar)),
                "max_rows" => &optional(items.max_rows.as_ref().map(scalar)),
                "alignment" => &alignment(items.alignment.as_ref()),
            }
            .into_read_only()
        });
        let rules = array(spec.responsive_rules.iter().map(|rule| {
            vdict! {
            "min_width" => &optional(rule.min_width), "max_width" => &optional(rule.max_width),
            "min_height" => &optional(rule.min_height), "max_height" => &optional(rule.max_height),
            "offset_override" => &optional(rule.offset_override.as_ref().map(axes)),
            "size_override" => &optional(rule.size_override.as_ref().map(axes)),
        }.into_read_only()
        }));
        vdict! {
            "mode" => &mode, "visible" => spec.visible, "clipping" => spec.clipping,
            "items" => &optional(items), "responsive_rules" => &rules,
        }
        .into_read_only()
    }

    fn style(style: &UiStyleSpec) -> VarDictionary {
        vdict! {
            "sprite" => &text(&style.sprite), "frame" => &optional(style.frame.map(i64::from)),
            "scale" => &optional(style.scale), "rotation_deg" => &optional(style.rotation_deg),
            "font" => &text(&style.font), "text" => &text(&style.text),
            "text_align" => &alignment(style.text_align.as_ref()), "theme_token" => &text(&style.theme_token),
        }.into_read_only()
    }

    fn alignment(align: Option<&TextAlign>) -> Variant {
        align.map_or_else(Variant::nil, |align| {
            GString::from(match align {
                TextAlign::Left => "left",
                TextAlign::Center => "center",
                TextAlign::Right => "right",
                TextAlign::Fill => "fill",
                TextAlign::Unknown(raw) => raw,
            })
            .to_variant()
        })
    }

    fn binding(binding: &UiBinding) -> VarDictionary {
        use UiBindingTarget::*;
        let target = match binding.target {
            Text => "text",
            Visible => "visible",
            Disabled => "disabled",
            SpriteFrame => "sprite_frame",
            ColorToken => "color_token",
            Progress => "progress",
            ContextScope => "context_scope",
            ListItems => "list_items",
        };
        let transform = binding.transform.as_ref().map(|transform| {
            let mut args = VarDictionary::new();
            for (key, val) in &transform.args {
                args.set(key.as_str(), &value(val));
            }
            vdict! { "id" => transform.id.as_str(), "args" => &args.into_read_only() }
                .into_read_only()
        });
        vdict! { "target" => target, "source_path" => binding.source_path.as_str(), "transform" => &optional(transform) }.into_read_only()
    }

    fn action(action: &UiActionBinding) -> VarDictionary {
        let trigger = match action.trigger {
            UiActionTrigger::Click => "click",
            UiActionTrigger::Toggle => "toggle",
            UiActionTrigger::SliderCommit => "slider_commit",
            UiActionTrigger::TextSubmit => "text_submit",
        };
        let kind = match &action.kind {
            UiActionKind::Command { id, args_map } => {
                let mut args = VarDictionary::new();
                for (key, val) in args_map { args.set(key.as_str(), val.as_str()); }
                vdict! { "kind" => "command", "id" => id.as_str(), "args_map" => &args.into_read_only() }
            }
            UiActionKind::LocalEvent(id) => vdict! { "kind" => "local_event", "id" => id.as_str() },
            UiActionKind::OpenPanel(id) => vdict! { "kind" => "open_panel", "id" => id.as_str() },
        }.into_read_only();
        vdict! { "trigger" => trigger, "kind" => &kind }.into_read_only()
    }

    fn axes(axes: &UiAxes) -> VarDictionary {
        let mut result = VarDictionary::new();
        if let Some(x) = &axes.x {
            result.set("x", &scalar(x));
        }
        if let Some(y) = &axes.y {
            result.set("y", &scalar(y));
        }
        result.into_read_only()
    }

    fn vec2(vec: &UiVec2) -> VarDictionary {
        vdict! { "x" => &scalar(&vec.x), "y" => &scalar(&vec.y), "properties" => &fields(&vec.properties) }.into_read_only()
    }

    fn scalar(scalar: &UiScalar) -> Variant {
        match scalar {
            UiScalar::Integer(integer) => integer.to_variant(),
            UiScalar::Decimal(text) | UiScalar::Atom(text) | UiScalar::String(text) => {
                GString::from(text.as_str()).to_variant()
            }
        }
    }

    fn fields(fields: &[UiField]) -> Array<VarDictionary> {
        array(fields.iter().map(|field| vdict! {
            "key" => field.key.as_str(), "operator" => field.operator.symbol(), "value" => &value(&field.value),
        }.into_read_only()))
    }

    fn value(val: &UiValue) -> VarDictionary {
        let (kind, val) = match val {
            UiValue::Atom(text) => ("atom", GString::from(text.as_str()).to_variant()),
            UiValue::String(text) => ("string", GString::from(text.as_str()).to_variant()),
            UiValue::Decimal(text) => ("decimal", GString::from(text.as_str()).to_variant()),
            UiValue::Bool(flag) => ("bool", flag.to_variant()),
            UiValue::Integer(integer) => ("integer", integer.to_variant()),
            UiValue::Object(object) => ("object", fields(object).to_variant()),
            UiValue::Array(values) => ("array", array(values.iter().map(value)).to_variant()),
        };
        vdict! { "type" => kind, "value" => &val }.into_read_only()
    }

    pub(super) fn segments(segments: &[RichSegment]) -> Array<VarDictionary> {
        segments.iter().map(|segment| match segment {
            RichSegment::Plain(text) => vdict! { "kind" => "plain", "text" => text.as_str() },
            RichSegment::PushColor(code, rgb) => vdict! {
                "kind" => "push_color", "code" => code.to_string().as_str(), "r" => i64::from(rgb.r), "g" => i64::from(rgb.g), "b" => i64::from(rgb.b),
            },
            RichSegment::PopColor => vdict! { "kind" => "pop_color" },
            RichSegment::InlineIcon { source, sprite, frame, height_px } => vdict! {
                "kind" => "icon", "source" => source.as_str(), "sprite" => sprite.as_str(), "frame" => i64::from(*frame), "height_px" => &optional(height_px.map(i64::from)),
            },
            RichSegment::ConceptLink { target_id, label } => vdict! {
                "kind" => "concept", "target_id" => target_id.as_str(), "label" => label.as_str(),
            },
        }).collect()
    }
}
