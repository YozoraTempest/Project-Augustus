// SPDX-License-Identifier: GPL-3.0-only

//! 把已解析的 EU4 界面定义交给 Godot。这里不创建控件。

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use crate::session::AugustusSession;

use augustus_eu4::interface::{
    GfxCatalog, GuiDocument, InterfaceColors, InterfaceSource, LocalisationCatalog, MessageType,
    document_json, resolve_texture_path, window_json,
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
        load_document(
            &mut self.ui_sessions,
            root.to_string().as_str(),
            relative.to_string().as_str(),
        )
    }

    #[func]
    fn get_eu4_ui_window(&self, index: i64, name: GString) -> GString {
        window_document(&self.ui_sessions, index, name.to_string().as_str())
    }

    #[func]
    fn resolve_eu4_sprite(&self, name: GString) -> VarDictionary {
        resolve_sprite(&self.ui_sessions, name.to_string().as_str())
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
        let Some(session) = &self.session else {
            return VarDictionary::new();
        };
        let session_ref = session.bind();
        let Some(root) = session_ref.content_root() else {
            return VarDictionary::new();
        };
        let path = Path::new(root).join(font_name_or_path.to_string().replace('\\', "/"));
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

pub(crate) struct UiSession {
    root: PathBuf,
    documents: HashMap<PathBuf, GuiDocument>,
    document_order: Vec<PathBuf>,
    sprites: GfxCatalog,
    localisation: LocalisationCatalog,
    colors: InterfaceColors,
    /// 消息类型已解析。界面还没有消息日志，所以暂时只留在会话里。
    #[allow(dead_code)]
    message_types: Vec<MessageType>,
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
    if sessions
        .first()
        .is_some_and(|session| session.root != root_path)
    {
        sessions.clear();
    }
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

pub(crate) fn localise(sessions: &[UiSession], key: &str) -> String {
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

fn session_mut<'a>(
    sessions: &'a mut Vec<UiSession>,
    source: &InterfaceSource,
) -> Result<&'a mut UiSession, String> {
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
    sessions.push(UiSession {
        root,
        documents: HashMap::new(),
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

fn normalize_relative_path(relative: &str) -> Option<PathBuf> {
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

/// Pure-Rust document cache used by the Godot bridge and its regression tests.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct AssetCacheCore<T> {
    documents: HashMap<PathBuf, T>,
    parse_count: usize,
}

#[cfg(test)]
impl<T> AssetCacheCore<T> {
    pub(crate) fn get_or_insert_with<F>(&mut self, path: PathBuf, parse: F) -> &T
    where
        F: FnOnce() -> T,
    {
        if !self.documents.contains_key(&path) {
            self.documents.insert(path.clone(), parse());
            self.parse_count += 1;
        }
        self.documents.get(&path).expect("文档缓存条目")
    }

    pub(crate) fn len(&self) -> usize {
        self.documents.len()
    }

    pub(crate) fn parse_count(&self) -> usize {
        self.parse_count
    }

    pub(crate) fn clear(&mut self) {
        self.documents.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{AssetCacheCore, normalize_relative_path};

    #[test]
    fn repeated_document_requests_are_deduplicated() {
        let mut cache: AssetCacheCore<String> = AssetCacheCore::default();
        for _ in 0..20 {
            let _ =
                cache.get_or_insert_with("interface/frontend.gui".into(), || "parsed".to_owned());
        }
        assert_eq!(cache.parse_count(), 1);
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn distinct_documents_and_normalized_separators_have_stable_entries() {
        let mut cache: AssetCacheCore<String> = AssetCacheCore::default();
        let first = normalize_relative_path("interface\\./frontend.gui").expect("safe path");
        let same = normalize_relative_path("interface/frontend.gui").expect("safe path");
        let second = normalize_relative_path("interface/ledger.gui").expect("safe path");
        assert_eq!(first, same);
        assert_eq!(first, Path::new("interface/frontend.gui"));
        let _ = cache.get_or_insert_with(first, || "first".to_owned());
        let _ = cache.get_or_insert_with(same, || "duplicate".to_owned());
        let _ = cache.get_or_insert_with(second, || "second".to_owned());
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.parse_count(), 2);
    }

    #[test]
    fn switching_content_root_clears_old_documents() {
        let mut cache: AssetCacheCore<String> = AssetCacheCore::default();
        let path = Path::new("interface/frontend.gui").to_owned();
        let _ = cache.get_or_insert_with(path.clone(), || "base".to_owned());
        assert_eq!(cache.len(), 1);
        cache.clear();
        let parsed = cache.get_or_insert_with(path, || "mod".to_owned());
        assert_eq!(parsed, "mod");
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.parse_count(), 2);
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

    #[test]
    fn invalid_or_traversing_paths_are_rejected_without_cache_entries() {
        let cache: AssetCacheCore<String> = AssetCacheCore::default();
        assert!(normalize_relative_path("../outside.gui").is_none());
        assert!(normalize_relative_path("interface/../../outside.gui").is_none());
        assert!(normalize_relative_path("C:/outside.gui").is_none());
        assert!(normalize_relative_path("/outside.gui").is_none());
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.parse_count(), 0);
    }
}
