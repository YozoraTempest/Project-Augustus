// SPDX-License-Identifier: GPL-3.0-only

//! 把已解析的 EU4 界面定义交给 Godot。这里不创建控件。

use std::{
    collections::HashMap,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

use crate::session::AugustusSession;

use augustus_eu4::interface::{
    GfxCatalog, GuiDocument, InterfaceColors, InterfaceSource, LocalisationCatalog, MessageType,
    RichSegment, SpriteSize, compile_eu4_rich_text, document_json,
    fx::{FxLoadError, FxSource},
    lower_gui_document, resolve_texture_path, window_json,
};
use augustus_eu4::map::graphics::MapRenderingOptions;
use godot::{
    classes::{Image, ImageTexture, Os, Texture2D, image::Format, os::SystemDir},
    prelude::*,
};

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct AugustusAssetBridge {
    ui_sessions: Vec<UiSession>,
    textures: HashMap<PathBuf, Gd<ImageTexture>>,
    session: Option<Gd<AugustusSession>>,
}

#[godot_api]
impl AugustusAssetBridge {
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
        let original = path.to_string();
        if Path::new(&original).is_file() {
            return path;
        }
        let basename = original
            .rsplit_once('.')
            .map_or(original.as_str(), |(base, suffix)| {
                if suffix.contains(['/', '\\']) {
                    &original
                } else {
                    base
                }
            });
        format!("{basename}.dds").as_str().into()
    }

    #[func]
    fn bind_session(&mut self, session: Gd<AugustusSession>) {
        self.session = Some(session);
    }

    /// 返回安装目录中普通界面文字的原版 Text 入口。
    #[func]
    fn load_eu4_text_effect(&self, root: GString) -> GString {
        let stack = InterfaceSource::open(root.to_string()).content_stack();
        match FxSource::load(&stack, "text.lua") {
            Ok(source) => source
                .ui_text_program()
                .unwrap_or_else(|| {
                    godot_warn!("无法转译原版文字入口 text:Text");
                    String::new()
                })
                .as_str()
                .into(),
            Err(FxLoadError::Missing(_)) => GString::new(),
            Err(error) => {
                godot_warn!("{error}");
                GString::new()
            }
        }
    }

    /// 返回地图箭头模板与地名字形入口的已转译代码，及箭头光照使用的原版方向。
    #[func]
    fn load_eu4_map_ink_effect(&self, root: GString) -> VarDictionary {
        use augustus_eu4::{interface::fx::load_map_arrows, map::graphics::GraphicsDefines};
        const MAP_NAME: &str = "gfx/FX/mapname.lua";
        let stack = InterfaceSource::open(root.to_string()).content_stack();
        let mut arrows = VarDictionary::new();
        match load_map_arrows(&stack) {
            Ok(declared) => {
                for arrow in declared {
                    arrows.set(arrow.name.as_str(), &godot::builtin::vdict! {
                        "diffuse" => arrow.diffuse.as_str(), "normal" => arrow.normal.as_str(),
                        "specular" => arrow.specular.as_str(), "program" => arrow.program.as_str(),
                    });
                }
            }
            Err(error) => godot_error!("地图箭头效果：{error}"),
        }
        let map_name = match FxSource::load(&stack, MAP_NAME) {
            Ok(source) => source.map_name_program().unwrap_or_else(|| {
                godot_error!("{MAP_NAME} 的 mapname 缺少顶点、片元或迷雾函数");
                String::new()
            }),
            Err(FxLoadError::Missing(path)) if path == Path::new("gfx/FX/mapname.shader") => {
                String::new()
            }
            Err(error) => {
                godot_error!("地图地名效果：{error}");
                String::new()
            }
        };
        let [x, z, y] = GraphicsDefines::read(&stack).water_light_direction;
        godot::builtin::vdict! {
            "arrows" => &arrows, "map_name" => map_name.as_str(),
            "light_direction" => Vector3::new(x, y, -z).normalized(),
        }
    }

    /// 用 `root` 下的原版程序组装海峡标记着色器，读不到原版入口时返回空串。
    #[func]
    fn load_eu4_strait_effect(&self, root: GString) -> GString {
        const PATH: &str = "gfx/FX/strait.lua";
        const TEMPLATE: &str = include_str!("../../../godot/scenes/map/strait_marks.gdshader");
        let stack = InterfaceSource::open(root.to_string()).content_stack();
        match FxSource::load(&stack, PATH) {
            Ok(source) => match source.strait_program() {
                Some(program) => {
                    GString::from(&TEMPLATE.replace("// EU4_STRAIT_PROGRAM", &program))
                }
                None => {
                    godot_error!("{} 缺少海峡标记的着色入口", source.path.display());
                    GString::new()
                }
            },
            Err(error) => {
                godot_warn!("海峡标记：{error}");
                GString::new()
            }
        }
    }

    /// 返回原版地图模型实际使用的效果、渲染状态和入射方向。
    #[func]
    fn load_eu4_model_effects(&self, root: GString) -> VarDictionary {
        use augustus_eu4::map::graphics::GraphicsDefines;
        let stack = InterfaceSource::open(root.to_string()).content_stack();
        let mut effects = VarDictionary::new();
        match FxSource::load(&stack, "pdxmesh.shader") {
            Ok(source) => {
                for tag in [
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
                ] {
                    if let Some(program) = source.model_effect(tag) {
                        effects.set(tag, &godot::builtin::vdict! {
                            "code" => program.code.as_str(), "skinned" => program.skinned,
                            "blend" => program.blend, "no_depth_write" => program.no_depth_write,
                            "shadow_alpha" => program.shadow_alpha,
                        });
                    }
                }
            }
            Err(FxLoadError::Missing(_)) => (),
            Err(error) => godot_warn!("{error}"),
        }
        match FxSource::load(&stack, "tree.shader") {
            Ok(source) => {
                if let Some(program) = source.tree_effect() {
                    effects.set("tree", program.as_str());
                } else {
                    godot_warn!("无法转译原版树冠效果");
                }
            }
            Err(FxLoadError::Missing(_)) => (),
            Err(error) => godot_warn!("{error}"),
        }
        let [x, z, y] = GraphicsDefines::read(&stack).water_light_direction;
        effects.set("light_direction", Vector3::new(x, y, z).normalized());
        effects
    }

    /// 返回框架摆位及陆军选中环、框架实体的原版模型声明。
    #[func]
    fn load_eu4_map_items(&self, root: GString, with_frames: bool) -> VarDictionary {
        use augustus_eu4::map::items;
        let stack = InterfaceSource::open(root.to_string()).content_stack();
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
        load_document(&mut self.ui_sessions, &root, &relative.to_string())
    }

    /// Load the named pass bodies, including their installed FX dependencies.
    #[func]
    fn load_eu4_map_post_effects(&self, root: GString) -> VarDictionary {
        let stack = InterfaceSource::open(root.to_string()).content_stack();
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
                        if let Some(code) = source.map_post_shader(entry, samplers) {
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
            && let Some(receiver) = source.map_shadow_receiver()
        {
            output.set("shadow_receiver", receiver.as_str());
        }
        if let Ok(defines) = stack.read("common/defines.lua") {
            let source = String::from_utf8_lossy(&defines.bytes);
            let cutoff = source.lines().find_map(|line| {
                let (key, value) = line.split("--").next()?.split_once('=')?;
                (key.trim() == "DRAW_SHADOWS_CUTOFF")
                    .then(|| {
                        value
                            .trim()
                            .trim_end_matches(',')
                            .trim()
                            .parse::<f64>()
                            .ok()
                    })
                    .flatten()
            });
            if let Some(cutoff) = cutoff {
                output.set("shadow_cutoff", cutoff);
            }
        }
        output
    }

    /// 从安装目录读取地图扩展 pass，按 Order 和源路径返回可用着色器。
    #[func]
    fn load_eu4_custom_map_post_effects(&self, root: GString) -> Array<VarDictionary> {
        use augustus_eu4::interface::fx::{FxTarget, discover_effects};

        let stack = InterfaceSource::open(root.to_string()).content_stack();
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
            match plugin.source.custom_map_post_shader(effect) {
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
        match load_ir(
            &mut self.ui_sessions,
            Path::new(&root),
            &relative,
            |doc, relative| ir_variant::document(&lower_gui_document(doc, relative, "base")),
        ) {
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
        ir_variant::segments(&compile_rich(&text.to_string(), self.ui_sessions.last()))
    }

    /// Wraps source text in the named role's EU4 color for later rich-text compilation.
    #[func]
    fn colorize_text(&self, text: GString, role: GString) -> GString {
        let code = match role.to_string().as_str() {
            "positive" => 'G',
            "negative" => 'R',
            "highlight" => 'Y',
            _ => return text,
        };
        GString::from(&format!("§{code}{text}§!"))
    }

    #[func]
    fn localise_rich_text(&self, key: GString) -> Array<VarDictionary> {
        let Some(ui) = self.ui_sessions.last() else {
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
        window_document(&self.ui_sessions, index, name.to_string().as_str())
    }

    #[func]
    fn resolve_eu4_sprite(&self, name: GString) -> VarDictionary {
        resolve_sprite(&self.ui_sessions, name.to_string().as_str())
    }

    /// 返回按钮各状态的 Godot 片元程序，或源不可用的原因。
    #[func]
    fn load_eu4_button_effect(&self, root: GString, effect_file: GString) -> VarDictionary {
        use augustus_eu4::interface::fx::FxTarget;

        let source = InterfaceSource::open(root.to_string()).content_stack();
        let effect = match FxSource::load(&source, &effect_file.to_string()).and_then(|effect| {
            if let Some((FxTarget::MapPost, _)) = effect.binding()? {
                return Err(FxLoadError::Binding {
                    path: effect.path,
                    reason: "map_post 声明只能由地图后处理宿主使用".into(),
                });
            }
            Ok(effect)
        }) {
            Ok(effect) => effect,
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
                return godot::builtin::vdict! { "status" => status, "error" => error.to_string().as_str() };
            }
        };
        button_effect_output(&effect)
    }

    /// 返回当前目录自绑定的按钮效果，键为上游界面实际引用的 GFX 图块名。
    #[func]
    fn discover_eu4_button_effects(&self, root: GString) -> VarDictionary {
        use augustus_eu4::interface::fx::{FxTarget, discover_effects};

        let stack = InterfaceSource::open(root.to_string()).content_stack();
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
            let program = button_effect_output(&plugin.source);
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
        self.ui_sessions
            .last()
            .and_then(|ui| ui.localisation.raw(&key))
            .unwrap_or_default()
            .into()
    }

    #[func]
    fn localise_eu4(&self, key: GString) -> GString {
        localise(&self.ui_sessions, key.to_string().as_str())
            .as_str()
            .into()
    }

    /// 返回当前内容的消息设置目录，保留脚本顺序及各对象的默认投递方式。
    #[func]
    fn message_settings(&self) -> Array<VarDictionary> {
        let Some(ui) = self.ui_sessions.last() else {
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
        let path = PathBuf::from(root.to_string());
        if let Some(ui) = self.ui_sessions.iter().find(|ui| ui.root == path) {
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
        if let Some(rgb) = resolve_color(&self.ui_sessions, name.to_string().as_str()) {
            result.set("r", i64::from(rgb.r));
            result.set("g", i64::from(rgb.g));
            result.set("b", i64::from(rgb.b));
        }
        result
    }

    /// 从精灵的 .gfx 声明选择进度效果；返回绘制颜色、方向及源加载状态。
    #[func]
    fn load_eu4_progress_effect(&self, sprite_name: GString) -> VarDictionary {
        let Some(session) = self.ui_sessions.last() else {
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
        let stack = InterfaceSource::open(&session.root).content_stack();
        let source = match FxSource::load(&stack, &reference.to_text()) {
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
        let Some(shader) = source.progress_shader(textured, vertical) else {
            return godot::builtin::vdict! { "status" => "unsupported" };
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

    /// 根据 FX 路径返回各旗帜状态的蒙版倍率与颜色运算，或源加载失败的原因。
    #[func]
    fn load_eu4_flag_mask_effect(&self, root: GString, effect_file: GString) -> VarDictionary {
        let stack = InterfaceSource::open(root.to_string()).content_stack();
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
        let Some(session) = &self.session else {
            return Array::new();
        };
        let session_ref = session.bind();
        let Some(root) = session_ref.content_root() else {
            return Array::new();
        };
        let stack = augustus_eu4::content::ContentStack::single_base(root);
        let Ok(catalog) = augustus_eu4::assets::load_bookmarks(&stack) else {
            return Array::new();
        };
        let mut result = Array::new();
        for bookmark in catalog.bookmarks {
            let mut item = VarDictionary::new();
            item.set("id", bookmark.id.as_str());
            item.set("name", bookmark.name.as_str());
            item.set("desc", bookmark.desc.as_str());
            item.set("date", bookmark.date.as_str());
            item.set("default", bookmark.default);
            if let Some(center) = bookmark.center {
                item.set("center", i64::from(center));
            }
            let mut countries = Array::<GString>::new();
            for country in bookmark.countries {
                countries.push(country.as_str());
            }
            item.set("countries", &countries);
            let mut easy_countries = Array::<GString>::new();
            for country in bookmark.easy_countries {
                easy_countries.push(country.as_str());
            }
            item.set("easy_countries", &easy_countries);
            result.push(&item);
        }
        result
    }

    #[func]
    fn get_dlcs(&self) -> Array<VarDictionary> {
        let Some(session) = &self.session else {
            return Array::new();
        };
        let session_ref = session.bind();
        let Some(root) = session_ref.content_root() else {
            return Array::new();
        };
        let stack = augustus_eu4::content::ContentStack::single_base(root);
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

    #[func]
    fn load_texture(&mut self, path: GString) -> Option<Gd<ImageTexture>> {
        let path = PathBuf::from(path.to_string());
        if let Some(texture) = self.textures.get(&path) {
            return Some(texture.clone());
        }
        let bytes = std::fs::read(&path).ok()?;
        let image = if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("dds"))
        {
            let decoded = augustus_eu4::assets::decode_dds_bytes(&path, &bytes).ok()?;
            let width = i32::try_from(decoded.width).ok()?;
            let height = i32::try_from(decoded.height).ok()?;
            let pixels = PackedByteArray::from(decoded.rgba8.as_slice());
            Image::create_from_data(
                width,
                height,
                false,
                godot::classes::image::Format::RGBA8,
                &pixels,
            )?
        } else {
            Image::load_from_file(&path.to_string_lossy().to_string())?
        };
        let texture = ImageTexture::create_from_image(&image)?;
        self.textures.insert(path, texture.clone());
        Some(texture)
    }

    #[func]
    fn read_content_text(&self, root: GString, relative: GString) -> GString {
        let text = read_content_text(root.to_string().as_str(), relative.to_string().as_str())
            .unwrap_or_default();
        GString::from(&text)
    }

    /// 返回安装目录的盾牌光晕变化幅度，供顶栏和外交页共用。
    #[func]
    fn load_eu4_shield_glow_range(&self, root: GString) -> f32 {
        let stack = InterfaceSource::open(root.to_string()).content_stack();
        augustus_eu4::map::graphics::GraphicsDefines::read(&stack).shield_glow_range
    }

    #[func]
    fn read_content_bytes(&self, root: GString, relative: GString) -> PackedByteArray {
        read_content_bytes(root.to_string().as_str(), relative.to_string().as_str())
            .map_or_else(PackedByteArray::new, PackedByteArray::from)
    }

    #[func]
    fn resolve_sprite(&self, name: GString) -> VarDictionary {
        resolve_sprite(&self.ui_sessions, name.to_string().as_str())
    }

    #[func]
    fn localise(&self, key: GString) -> GString {
        localise(&self.ui_sessions, key.to_string().as_str())
            .as_str()
            .into()
    }

    #[func]
    fn load_bitmap_font_data(&self, font_name_or_path: GString) -> VarDictionary {
        let mut path = PathBuf::from(font_name_or_path.to_string().replace('\\', "/"));
        if path.is_relative() {
            let Some(session) = &self.session else {
                return VarDictionary::new();
            };
            let session = session.bind();
            let Some(root) = session.content_root() else {
                return VarDictionary::new();
            };
            path = Path::new(root).join(path);
        }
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

fn button_effect_output(effect: &FxSource) -> VarDictionary {
    let (programs, rejected) = effect.button_programs();
    let mut states = VarDictionary::new();
    for (name, code) in programs {
        states.set(name, code.as_str());
    }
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
    let dependencies = PackedStringArray::from_iter(
        effect
            .units
            .iter()
            .map(|unit| GString::from(unit.path.to_string_lossy().replace('\\', "/").as_str())),
    );
    godot::builtin::vdict! {
        "status" => status,
        "error" => error.as_str(),
        "dependencies" => &dependencies,
        "states" => &states,
        "filter" => effect.button_filter().unwrap_or_default(),
    }
}

fn compile_rich<T>(text: &str, session: Option<&UiSession<T>>) -> Vec<RichSegment> {
    match session {
        Some(ui) => compile_eu4_rich_text(text, &ui.colors, Some(&ui.sprites)),
        None => compile_eu4_rich_text(text, &InterfaceColors::default(), None),
    }
}

pub(crate) struct UiSession<T = VarDictionary> {
    root: PathBuf,
    documents: HashMap<PathBuf, GuiDocument>,
    ir_documents: HashMap<PathBuf, T>,
    document_order: Vec<PathBuf>,
    sprites: GfxCatalog,
    localisation: LocalisationCatalog,
    colors: InterfaceColors,
    message_types: Vec<MessageType>,
}

fn load_ir<T: Clone>(
    sessions: &mut Vec<UiSession<T>>,
    root: &Path,
    relative: &str,
    encode: impl FnOnce(&GuiDocument, &str) -> T,
) -> Result<(T, usize), String> {
    let relative = normalize_relative_path(relative)
        .ok_or_else(|| "界面路径必须是安全的相对路径".to_owned())?;
    let active = sessions.last().filter(|session| session.root == root);
    if let Some(session) = active
        && let Some(document) = session.ir_documents.get(&relative)
    {
        return Ok((document.clone(), session.sprites.errors.len()));
    }
    let absolute = root
        .join(&relative)
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let root_dir = root.canonicalize().map_err(|error| error.to_string())?;
    if !absolute.starts_with(&root_dir) {
        return Err("界面路径必须位于内容目录内".to_owned());
    }
    let source = InterfaceSource::open(root);
    let loaded;
    let doc = match active.and_then(|session| session.documents.get(&absolute)) {
        Some(doc) => doc,
        None => {
            loaded = source
                .load_gui(&relative)
                .map_err(|error| error.to_string())?;
            &loaded
        }
    };
    let document = encode(doc, &relative.to_string_lossy());
    let session = session_mut(sessions, &source)?;
    session.ir_documents.insert(relative, document.clone());
    Ok((document, session.sprites.errors.len()))
}

pub(crate) fn load_document(
    sessions: &mut Vec<UiSession>,
    root: &str,
    relative: &str,
) -> VarDictionary {
    let source = InterfaceSource::open(root);
    let root_path = Path::new(root);
    let Some(relative_path) = normalize_relative_path(relative) else {
        return failure("界面路径必须是安全的相对路径".to_owned());
    };
    let path = normalize_document_path(root_path, &relative_path);
    if let Some(session_index) = sessions
        .iter()
        .position(|session| session.root == root_path)
        && sessions[session_index].documents.contains_key(&path)
    {
        let index = document_index(sessions, session_index, &path);
        let mut result = VarDictionary::new();
        result.set("ok", true);
        result.set("error", "");
        result.set("index", index);
        result.set(
            "json",
            document_json(
                sessions[session_index]
                    .documents
                    .get(&path)
                    .expect("文档缓存条目"),
            )
            .as_str(),
        );
        result.set(
            "gfx_errors",
            sessions[session_index].sprites.errors.len() as i64,
        );
        return result;
    }
    let document = match source.load_gui(&relative_path) {
        Ok(document) => document,
        Err(error) => return failure(error.to_string()),
    };
    let index = match session_mut(sessions, &source) {
        Ok(session) => {
            session.documents.insert(path.clone(), document);
            session.document_order.push(path.clone());
            document_count(sessions) - 1
        }
        Err(error) => return failure(error),
    };
    let Some(session) = sessions.iter().find(|session| session.root == root_path) else {
        return failure("界面会话没有写入".to_owned());
    };
    let Some(stored) = session.documents.get(&path) else {
        return failure("界面文档没有写入会话".to_owned());
    };
    let mut result = VarDictionary::new();
    result.set("ok", true);
    result.set("error", "");
    result.set("index", index);
    result.set("json", document_json(stored).as_str());
    result.set("gfx_errors", session.sprites.errors.len() as i64);
    result
}

pub(crate) fn window_document(sessions: &[UiSession], index: i64, name: &str) -> GString {
    let json = document_at(sessions, index)
        .and_then(|document| window_json(document, name))
        .unwrap_or_default();
    json.as_str().into()
}

pub(crate) fn resolve_sprite(sessions: &[UiSession], name: &str) -> VarDictionary {
    let mut info = VarDictionary::new();
    if name.is_empty() {
        return info;
    }
    for session in sessions.iter().rev() {
        let Some(sprite) = session.sprites.resolve(name) else {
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
            if let Some(border) = sprite
                .properties
                .iter()
                .find(|field| field.key.eq_ignore_ascii_case("border_color"))
                .and_then(|field| augustus_eu4::interface::UiScalar::from_value(&field.value))
                .and_then(|value| {
                    let text = value.to_text();
                    u32::from_str_radix(text.strip_prefix("0x")?, 16).ok()
                })
            {
                let [a, r, g, b] = border.to_be_bytes();
                info.set("text_border", Color::from_rgba8(r, g, b, a));
            }
        }
        match sprite.texture_file.as_deref() {
            Some(texture) => {
                info.set("texture_file", texture);
                match resolve_texture_path(&session.root, texture) {
                    Ok(path) => info.set(
                        "absolute_path",
                        existing_texture(path).display().to_string().as_str(),
                    ),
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
            &session.root,
            "1",
            sprite.texture_file_1.as_deref(),
        );
        set_texture_slot(
            &mut info,
            &session.root,
            "2",
            sprite.texture_file_2.as_deref(),
        );
        set_texture_slot(
            &mut info,
            &session.root,
            "3",
            sprite.texture_file_3.as_deref(),
        );
        return info;
    }
    info
}

pub(crate) fn resolve_color(
    sessions: &[UiSession],
    name: &str,
) -> Option<augustus_eu4::interface::Rgb> {
    sessions
        .iter()
        .rev()
        .find_map(|session| session.colors.resolve(name))
}

pub(crate) fn localise<T>(sessions: &[UiSession<T>], key: &str) -> String {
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
    source: &InterfaceSource,
) -> Result<&'a mut UiSession<T>, String> {
    let root = source.root().to_path_buf();
    if let Some(index) = sessions.iter().position(|session| session.root == root) {
        return Ok(&mut sessions[index]);
    }
    let sprites = source
        .load_gfx_catalog()
        .map_err(|error| error.to_string())?;
    let localisation = source
        .load_localisation()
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
    // Replace the active root only after the new catalogs load successfully.
    sessions.clear();
    sessions.push(UiSession {
        root,
        documents: HashMap::new(),
        ir_documents: HashMap::new(),
        document_order: Vec::new(),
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
    root: &std::path::Path,
    slot: &str,
    texture: Option<&str>,
) {
    let Some(texture) = texture.filter(|text| !text.is_empty()) else {
        return;
    };
    info.set(format!("texture_file_{slot}").as_str(), texture);
    match resolve_texture_path(root, texture) {
        Ok(path) => info.set(
            format!("absolute_path_{slot}").as_str(),
            existing_texture(path).display().to_string().as_str(),
        ),
        Err(error) => info.set("error", error.to_string().as_str()),
    }
}

fn existing_texture(path: PathBuf) -> PathBuf {
    if path.is_file() {
        return path;
    }
    let Some(parent) = path.parent() else {
        return path;
    };
    let Some(stem) = path.file_stem() else {
        return path;
    };
    for extension in ["dds", "tga", "png", "bmp"] {
        let candidate = parent.join(stem).with_extension(extension);
        if candidate.is_file() {
            return candidate;
        }
    }
    path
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

fn document_index(sessions: &[UiSession], session_index: usize, path: &Path) -> i64 {
    let before = sessions
        .iter()
        .take(session_index)
        .map(|session| session.document_order.len())
        .sum::<usize>();
    let offset = sessions[session_index]
        .document_order
        .iter()
        .position(|candidate| candidate == path)
        .expect("文档缓存索引");
    (before + offset) as i64
}

fn document_count(sessions: &[UiSession]) -> i64 {
    sessions
        .iter()
        .map(|session| session.documents.len() as i64)
        .sum()
}

fn document_at(sessions: &[UiSession], index: i64) -> Option<&GuiDocument> {
    if index < 0 {
        return None;
    }
    let mut cursor = 0i64;
    for session in sessions {
        let length = session.document_order.len() as i64;
        if index < cursor + length {
            let path = session.document_order.get((index - cursor) as usize)?;
            return session.documents.get(path);
        }
        cursor += length;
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

fn read_content_bytes(root: &str, relative: &str) -> Option<Vec<u8>> {
    let relative = normalize_relative_path(relative)?;
    let stack = augustus_eu4::content::ContentStack::single_base(root);
    stack.read(relative).ok().map(|file| file.bytes)
}

fn read_content_text(root: &str, relative: &str) -> Option<String> {
    let bytes = read_content_bytes(root, relative)?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn normalize_document_path(root: &Path, relative: &Path) -> PathBuf {
    let candidate = root.join(relative);
    std::fs::canonicalize(&candidate).unwrap_or(candidate)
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
            RichSegment::PushColor(rgb) => vdict! {
                "kind" => "push_color", "r" => i64::from(rgb.r), "g" => i64::from(rgb.g), "b" => i64::from(rgb.b),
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
