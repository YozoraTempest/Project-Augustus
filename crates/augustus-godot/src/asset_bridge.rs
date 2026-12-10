// SPDX-License-Identifier: GPL-3.0-only

//! 把已解析的 EU4 界面定义交给 Godot。这里不创建控件。

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use crate::session::AugustusSession;

use augustus_eu4::interface::{
    GfxCatalog, GuiDocument, InterfaceColors, InterfaceSource, LocalisationCatalog, MessageType,
    RichSegment, SpriteSize, compile_eu4_rich_text, document_json, lower_gui_document,
    resolve_texture_path, window_json,
};
use godot::{
    classes::{Image, ImageTexture},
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
    fn bind_session(&mut self, session: Gd<AugustusSession>) {
        self.session = Some(session);
    }

    #[func]
    fn load_eu4_ui_document(&mut self, root: GString, relative: GString) -> VarDictionary {
        let root = root.to_string();
        load_document(&mut self.ui_sessions, &root, &relative.to_string())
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
    /// 消息类型已解析。界面还没有消息日志，所以暂时只留在会话里。
    #[allow(dead_code)]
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{InterfaceSource, RichSegment, compile_rich, load_ir, localise};

    fn write_document(root: &Path, name: &str) {
        std::fs::create_dir_all(root.join("interface")).unwrap();
        std::fs::write(
            root.join("interface/frontend.gui"),
            format!("guiTypes = {{ windowType = {{ name = {name} }} }}"),
        )
        .unwrap();
    }

    #[test]
    fn repeated_native_loads_compile_once_across_normalized_paths() {
        let base = tempfile::tempdir().unwrap();
        write_document(base.path(), "panel");
        let mut sessions = Vec::new();
        let (first, _) = load_ir(
            &mut sessions,
            base.path(),
            r"interface\.\frontend.gui",
            |doc, relative| {
                assert!(doc.find("panel").is_some());
                relative.replace('\\', "/")
            },
        )
        .unwrap();
        let (again, _) = load_ir(
            &mut sessions,
            base.path(),
            "./interface/frontend.gui",
            |_, _| panic!("already compiled"),
        )
        .unwrap();
        assert_eq!(first, "interface/frontend.gui");
        assert_eq!(again, first);
    }

    fn write_catalogs(root: &Path, key: &str, label: &str, color: u8) {
        std::fs::create_dir_all(root.join("localisation")).unwrap();
        std::fs::write(
            root.join("localisation/ui_l_english.yml"),
            format!("l_english:\n LABEL:0 \"{label}\"\n {key}:0 \"present\"\n"),
        )
        .unwrap();
        std::fs::write(
            root.join("interface/ui.gfx"),
            format!(
                "spriteTypes = {{
                spriteType = {{ name = GFX_text_{key} texturefile = {key}.dds }}
                spriteType = {{ name = GFX_shared texturefile = {key}.dds }}
            }} bitmapfonts = {{ textcolors = {{ Y = {{ {color} 0 0 }} }} }}"
            ),
        )
        .unwrap();
    }

    #[test]
    fn switching_native_roots_replaces_documents_and_resource_catalogs() {
        let base = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        write_document(base.path(), "old");
        write_catalogs(base.path(), "base", "Base", 1);
        write_document(other.path(), "other");
        write_catalogs(other.path(), "other", "Other", 2);
        let relative = "interface/frontend.gui";
        let encode = |doc: &augustus_eu4::interface::GuiDocument, _: &str| {
            doc.roots[0].name.clone().unwrap()
        };
        let mut sessions = Vec::new();
        assert_eq!(
            load_ir(&mut sessions, base.path(), relative, encode)
                .unwrap()
                .0,
            "old"
        );
        // A prior legacy load also caches the parsed document under its absolute path.
        let absolute = base.path().join(relative).canonicalize().unwrap();
        let legacy = InterfaceSource::open(base.path())
            .load_gui(relative)
            .unwrap();
        sessions[0].document_order.push(absolute.clone());
        sessions[0].documents.insert(absolute, legacy);

        assert_eq!(
            load_ir(&mut sessions, other.path(), relative, encode)
                .unwrap()
                .0,
            "other"
        );
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].root, other.path());
        assert_eq!(localise(&sessions, "LABEL"), "Other");
        assert!(localise(&sessions, "base").is_empty());

        write_document(base.path(), "updated");
        write_catalogs(base.path(), "base", "Updated", 3);
        assert_eq!(
            load_ir(&mut sessions, base.path(), relative, encode)
                .unwrap()
                .0,
            "updated"
        );
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].root, base.path());
        assert!(sessions[0].documents.is_empty());
        assert!(sessions[0].document_order.is_empty());
        assert_eq!(sessions[0].ir_documents.len(), 1);
        assert_eq!(localise(&sessions, "LABEL"), "Updated");
        assert!(localise(&sessions, "other").is_empty());
        assert_eq!(
            sessions[0]
                .sprites
                .resolve("GFX_shared")
                .unwrap()
                .texture_file
                .as_deref(),
            Some("base.dds")
        );
        assert_eq!(
            compile_rich("§Y£base£ £other£§!", sessions.last()),
            [
                RichSegment::PushColor(augustus_eu4::interface::Rgb { r: 3, g: 0, b: 0 }),
                RichSegment::InlineIcon {
                    source: "£base£".to_owned(),
                    sprite: "GFX_text_base".to_owned(),
                    frame: 1,
                    height_px: None
                },
                RichSegment::Plain(" £other£".to_owned()),
                RichSegment::PopColor,
            ]
        );
    }

    #[test]
    fn failed_native_loads_keep_the_active_root_and_cache() {
        let base = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        write_document(base.path(), "base");
        write_catalogs(base.path(), "base", "Base", 1);
        write_document(other.path(), "other");
        let relative = "interface/frontend.gui";
        let mut sessions = Vec::new();
        load_ir(&mut sessions, base.path(), relative, |_, _| "active").unwrap();
        for invalid in ["../outside.gui", "interface/missing.gui", "interface"] {
            assert!(
                load_ir(&mut sessions, other.path(), invalid, |_, _| panic!(
                    "invalid document"
                ))
                .is_err()
            );
        }
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].root, base.path());
        assert_eq!(localise(&sessions, "LABEL"), "Base");
        assert_eq!(
            load_ir(&mut sessions, base.path(), relative, |_, _| panic!(
                "already compiled"
            ))
            .unwrap()
            .0,
            "active"
        );
    }

    #[test]
    fn native_load_rejects_traversing_and_absolute_paths() {
        let base = tempfile::tempdir().unwrap();
        let mut sessions = Vec::new();
        for relative in [
            "../outside.gui",
            r"interface\..\outside.gui",
            "C:/outside.gui",
            "C:outside.gui",
            "/outside.gui",
            "",
        ] {
            let result: Result<(String, usize), _> =
                load_ir(&mut sessions, base.path(), relative, |_, _| {
                    panic!("unsafe path")
                });
            assert!(result.is_err(), "accepted {relative}");
        }
        assert!(sessions.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn native_load_rejects_symlinks_outside_the_root() {
        let base = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        write_document(outside.path(), "outside");
        std::os::unix::fs::symlink(
            outside.path().join("interface"),
            base.path().join("interface"),
        )
        .unwrap();
        let result: Result<(String, usize), _> = load_ir(
            &mut Vec::new(),
            base.path(),
            "interface/frontend.gui",
            |_, _| panic!("outside path"),
        );
        assert!(result.unwrap_err().contains("必须位于内容目录内"));
    }

    #[test]
    fn reads_content_bytes_and_rejects_traversal() {
        let directory = tempfile::tempdir().expect("tempdir");
        let base = directory.path().join("game");
        std::fs::create_dir_all(base.join("map")).expect("map directory");
        std::fs::write(base.join("map/example.mesh"), [0, 255, 1]).expect("mesh");
        std::fs::write(directory.path().join("outside.mesh"), b"outside").expect("outside file");
        let root = base.to_str().expect("root");
        assert_eq!(
            super::read_content_bytes(root, r"map\.\example.mesh"),
            Some(vec![0, 255, 1])
        );
        assert_eq!(super::read_content_bytes(root, "../outside.mesh"), None);
    }

    #[test]
    fn reads_content_text_and_rejects_traversal() {
        let directory = tempfile::tempdir().expect("tempdir");
        let base = directory.path().join("game");
        std::fs::create_dir(&base).expect("game directory");
        std::fs::write(
            base.join("launcher-settings.json"),
            "{\"rawVersion\":\"1.37\"}",
        )
        .expect("text");
        std::fs::write(directory.path().join("outside.txt"), "outside").expect("outside file");
        let root = base.to_str().expect("root");
        assert_eq!(
            super::read_content_text(root, "launcher-settings.json").as_deref(),
            Some("{\"rawVersion\":\"1.37\"}")
        );
        assert_eq!(super::read_content_text(root, "../outside.txt"), None);
    }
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
