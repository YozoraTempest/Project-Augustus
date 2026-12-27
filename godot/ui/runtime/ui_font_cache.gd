# SPDX-License-Identifier: GPL-3.0-only
class_name UiFontCache
extends RefCounted

const TEXT_FX := preload("res://ui/runtime/ui_text_fx.gd")
const FX := preload("res://ui/runtime/fx_shader.gd")

var backend: AugustusAssetBridge
var _fonts: Dictionary = {}
var _textures: Dictionary = {}
var _prepared_icons: Dictionary[String, Texture2D] = {}
var _sprites: Dictionary[String, Dictionary] = {}
var _atlas_frames: Dictionary = {}
var _inline_icons: Dictionary = {}
var _frame_styles: Dictionary = {}
var _progress_shaders: Dictionary[String, Shader] = {}
var _directory := ""
var _view_id := 0
var _tip_directory := ""
var _tip_layout: Dictionary
var _text_fx: TEXT_FX

func _init(asset_backend: AugustusAssetBridge = null) -> void:
	backend = asset_backend

# The shared cache belongs to one bridge. Changing the active install drops lookups,
# while resources already assigned to windows continue to live with those windows.
func use_directory(directory: String) -> void:
	var view_id := backend.content_identity(directory) if backend != null else 0
	if directory == _directory and view_id == _view_id:
		return
	_view_id = view_id
	_directory = directory
	_fonts.clear()
	_textures.clear()
	_prepared_icons.clear()
	_sprites.clear()
	_atlas_frames.clear()
	_frame_styles.clear()
	_progress_shaders.clear()
	_inline_icons.clear()
	_tip_directory = ""
	_tip_layout.clear()
	_text_fx = null

## 大厅、对局和原生弹窗共用 core.gui 的提示框与 frontend.gui 的光标偏移。
func tooltip_layout(directory: String) -> Dictionary:
	use_directory(directory)
	if backend == null or directory.is_empty():
		return {}
	if directory == _tip_directory:
		return _tip_layout
	_tip_directory = directory
	_tip_layout = {}
	var core := backend.load_ui_document(directory, "interface/core.gui")
	if core.ok:
		for spec: Dictionary in core.document.roots:
			if spec.name != "ToolTip":
				continue
			_tip_layout.font = font_for(spec.style.font, true)
			_tip_layout.width = spec.layout.mode.max_size.x
			for field: Dictionary in spec.extensions:
				match str(field.key).to_lower():
					"texturefile":
						var path := directory.path_join(str(field.value.value).replace("\\", "/")).simplify_path()
						path = backend.resolve_tooltip_texture_path(path)
						_tip_layout.texture = texture_from_path(path)
					"bordersize":
						var border := Vector2.ZERO
						for axis: Dictionary in field.value.value:
							if axis.key in ["x", "y"]:
								border[0 if axis.key == "x" else 1] = float(axis.value.value)
						_tip_layout.border = border
			break
	var frontend := backend.load_ui_document(directory, "interface/frontend.gui")
	var offsets := {}
	if frontend.ok:
		for spec: Dictionary in frontend.document.roots:
			if str(spec.source_type).to_lower() == "positiontype" and str(spec.name).begins_with("tooltip_offset_"):
				var point: Dictionary = spec.layout.mode.position
				offsets[spec.name] = Vector2(point.x, point.y)
	_tip_layout.positions = offsets
	return _tip_layout

# Shared frames and style boxes are immutable after creation.
func atlas_frame(sheet: Texture2D, frames: int, index: int) -> AtlasTexture:
	var key := [sheet.get_instance_id(), frames, index]
	if not _atlas_frames.has(key):
		var width := float(sheet.get_width()) / float(frames)
		var frame := AtlasTexture.new()
		frame.atlas = sheet
		frame.region = Rect2(index * width, 0, width, sheet.get_height())
		_atlas_frames[key] = frame
	return _atlas_frames[key]

func frame_style(sheet: Texture2D, frames: int, index: int) -> StyleBoxTexture:
	var key := [sheet.get_instance_id(), frames, index]
	if not _frame_styles.has(key):
		var style := StyleBoxTexture.new()
		style.texture = atlas_frame(sheet, frames, index)
		_frame_styles[key] = style
	return _frame_styles[key]

func inline_icon(sprite_name: String, frame: int = 1) -> AtlasTexture:
	use_directory(_directory)
	if backend == null:
		return null
	var key := [sprite_name, frame]
	if not _inline_icons.has(key):
		var info := sprite_info(sprite_name)
		var sheet := texture_from_path(str(info.get("absolute_path", "")))
		if sheet == null:
			return null
		var frames := maxi(1, int(info.frames)) if info.get("frames") != null else 1
		_inline_icons[key] = atlas_frame(sheet, frames, clampi(frame, 1, frames) - 1)
	return _inline_icons[key]

func texture_from_path(path: String) -> Texture2D:
	use_directory(_directory)
	if backend == null or path.is_empty():
		return null
	if _textures.has(path):
		return _textures[path]
	var texture: Texture2D = backend.load_texture(path)
	_textures[path] = texture
	return texture

func texture_for(sprite_name: String) -> Texture2D:
	if backend == null or sprite_name.is_empty():
		return null
	if _prepared_icons.has(sprite_name):
		use_directory(_directory)
		var texture: Texture2D = _prepared_icons.get(sprite_name)
		if texture != null:
			return texture
	var info := sprite_info(sprite_name)
	return texture_from_path(str(info.get("absolute_path", "")))

## 复用加载器的图块缓存。预读只覆盖首屏，在途或无法预读的图块仍可随时按需取用。
func prepare_icons(reads: Node, anchor: Control, sprites: PackedStringArray) -> void:
	if backend == null or reads.pending(self):
		return
	use_directory(_directory)
	var missing := {}
	for sprite in sprites:
		if not sprite.is_empty() and not _prepared_icons.has(sprite) and not _sprites.has(sprite):
			missing[sprite] = true
	if not missing.is_empty():
		var names := PackedStringArray(missing.keys())
		reads.read_source(self, anchor, backend.read_ui_icons.bind(names),
			_accept_icons.bind(_view_id, names), true)


func _accept_icons(result: Dictionary, view: int, names: PackedStringArray) -> void:
	if view == _view_id:
		var icons: Dictionary = result.get("icons", {})
		for sprite in names:
			_prepared_icons[sprite] = icons.get(sprite)


## 复用当前内容视图的精灵声明，实际控件各自绑定帧、边框和着色器。
func sprite_info(sprite_name: String) -> Dictionary:
	if backend == null or sprite_name.is_empty():
		return {}
	use_directory(_directory)
	if not _sprites.has(sprite_name):
		var info := backend.resolve_eu4_sprite(sprite_name)
		info.make_read_only()
		_sprites[sprite_name] = info
	return _sprites[sprite_name]

## 相同的进度条程序只编译和校验一次；填充纹理、颜色和进度由各控件单独持有。
func progress_shader(code: String, sprite: String) -> Shader:
	use_directory(_directory)
	if _progress_shaders.has(code):
		return _progress_shaders[code]
	var shader := FX.candidate(code, Shader.MODE_CANVAS_ITEM, "progress " + sprite,
		{"eu4_progress": TYPE_FLOAT, "eu4_fill": FX.SAMPLER_2D, "eu4_empty": FX.SAMPLER_2D,
		"eu4_first_color": TYPE_COLOR, "eu4_second_color": TYPE_COLOR})
	if shader != null:
		_progress_shaders[code] = shader
	return shader

func font_for(font_name: String, paint_text := false) -> Font:
	use_directory(_directory)
	if font_name.is_empty() or backend == null:
		return null
	var key := [font_name, paint_text]
	if _fonts.has(key):
		return _fonts[key]
	var info := sprite_info(font_name)
	var font_path := str(info.get("texture_file", ""))
	if font_path.is_empty():
		font_path = font_name
	var data: Dictionary = backend.load_bitmap_font_data(font_path)
	if data.is_empty():
		return null
	var pages: Array = data.get("pages", [])
	var images := {}
	for page_index in pages.size():
		var page: Dictionary = pages[page_index]
		var texture: Texture2D
		if page_index == 0:
			texture = texture_from_path(str(info.get("texture_file_1", "")))
		if texture == null:
			texture = texture_from_path(font_path.get_base_dir().path_join(str(page.file)))
		if texture == null:
			return null
		images[int(page.id)] = texture.get_image()
	if images.is_empty():
		var page_path := str(info.get("texture_file_1", ""))
		if page_path.is_empty():
			page_path = font_path.get_basename() + ".tga"
		var texture := texture_from_path(page_path)
		if texture == null:
			return null
		images[0] = texture.get_image()
	var font := FontFile.new()
	var face := maxi(absi(int(data.get("size", 17))), 1)
	font.fixed_size = face
	var cache_size := Vector2i(face, 0)
	var text_material: ShaderMaterial
	if paint_text and images.values().all(func(image: Image) -> bool: return image.get_width() >= 3):
		if _text_fx == null:
			_text_fx = TEXT_FX.new(backend, _directory)
		text_material = _text_fx.material_for()
		if text_material != null:
			font.set_meta("eu4_text_material", text_material)
	for page: int in images:
		var image: Image = images[page]
		if text_material != null:
			image = TEXT_FX.mark_atlas(image, info.get("text_border", Color.TRANSPARENT))
		font.set_texture_image(0, cache_size, page, image)
	var baseline := maxi(int(data.get("base", data.get("line_height", face))), 0)
	var line_height := maxi(int(data.get("line_height", face)), 1)
	font.set_cache_ascent(0, face, float(baseline))
	font.set_cache_descent(0, face, float(maxi(line_height - baseline, 0)))
	for glyph_value in data.get("glyphs", []):
		var glyph: Dictionary = glyph_value
		var id := int(glyph.get("id", 0))
		font.set_glyph_texture_idx(0, cache_size, id, int(glyph.get("page", 0)))
		font.set_glyph_uv_rect(0, cache_size, id, Rect2(int(glyph.get("x", 0)), int(glyph.get("y", 0)), int(glyph.get("width", 0)), int(glyph.get("height", 0))))
		font.set_glyph_size(0, cache_size, id, Vector2(int(glyph.get("width", 0)), int(glyph.get("height", 0))))
		font.set_glyph_offset(0, cache_size, id, Vector2(int(glyph.get("xoffset", 0)), int(glyph.get("yoffset", 0)) - baseline))
		font.set_glyph_advance(0, face, id, Vector2(int(glyph.get("xadvance", 0)), 0))
	font.set_meta("eu4_font_color", info.get("font_color", Color.WHITE))
	font.set_meta("eu4_text_colors", info.get("text_colors", {}))
	font.set_meta("eu4_face", face)
	font.set_meta("eu4_line_height", line_height)
	_fonts[key] = font
	return font
