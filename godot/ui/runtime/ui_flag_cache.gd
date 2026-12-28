# SPDX-License-Identifier: GPL-3.0-only
class_name UiFlagCache
extends RefCounted

const BANNER_IMAGE_CACHE_LIMIT := 64
const MAX_CACHED_BANNER_BYTES := 64 * 1024

var assets: AugustusAssetBridge
var _cache := {}
var _banner_images := {}
var _layers := {}
var _dynamic := {}
var _content_id := 0
var _identity_epoch := -1

func _init(asset_bridge: AugustusAssetBridge) -> void:
	assets = asset_bridge

func _sync_content() -> void:
	var content_id := assets.content_identity("")
	var epoch := 0
	if GameSession.session != null:
		epoch = int(GameSession.session.get_ui_read_version().get("epoch", 0))
	if content_id == _content_id and epoch == _identity_epoch:
		return
	_content_id = content_id
	_identity_epoch = epoch
	_cache.clear()
	_banner_images.clear()
	_layers.clear()
	_dynamic.clear()

## 动态殖民领没有 `gfx/flags/<tag>.tga`；登记母国与配色供盾旗缓存合成。
func register_dynamic_country(tag: String, parent_tag: String, color: Color) -> void:
	if tag.is_empty():
		return
	_sync_content()
	_dynamic[tag] = {"parent": parent_tag, "color": color}

## 盾旗是按国家合成的纹理；GUI 未指定的尺寸轴跟随实际旗框。
static func fit_host(host: Control, flag: Texture2D) -> void:
	if flag == null:
		return
	var box: Vector2 = host.get_meta("eu4_box", Vector2.ZERO)
	var extent := host.size
	if box.x <= 0:
		extent.x = flag.get_width()
	if box.y <= 0:
		extent.y = flag.get_height()
	host.size = extent

## 绑定按钮原生的普通、悬停、按下、禁用状态，返回用于确定控件尺寸的普通盾旗。
func bind_button(button: BaseButton, root: String, tag: String, sprite: String) -> Texture2D:
	var flag := get_flag(root, tag, sprite)
	if flag == null:
		return null
	var effect: Dictionary = _shield_layers(root, sprite)[2]
	var source_states: bool = effect.status == "supported_alpha"
	button.set_meta("eu4_flag_states", source_states)
	if source_states:
		button.material = null
	if button is TextureButton:
		button.texture_normal = flag
		button.texture_hover = get_flag(root, tag, sprite, "Over") if source_states else null
		button.texture_pressed = get_flag(root, tag, sprite, "Down") if source_states else null
		button.texture_disabled = get_flag(root, tag, sprite, "Disable") if source_states else null
	elif button is Button:
		var normal := StyleBoxTexture.new()
		normal.texture = flag
		button.add_theme_stylebox_override("normal", normal)
		button.add_theme_stylebox_override("focus", StyleBoxEmpty.new() if source_states else normal)
		for pair in [["hover", "Over"], ["pressed", "Down"], ["disabled", "Disable"]]:
			var style := normal
			if source_states:
				style = StyleBoxTexture.new()
				style.texture = get_flag(root, tag, sprite, pair[1])
			button.add_theme_stylebox_override(pair[0], style)
		button.add_theme_stylebox_override("hover_pressed", button.get_theme_stylebox("pressed"))
	return flag

func get_flag(root: String, tag: String, shield_sprite: String = "GFX_shield_thin", state: String = "Up") -> Texture2D:
	_sync_content()
	var key := [root, tag, shield_sprite, state]
	if _cache.has(key):
		return _cache[key]
	var layers := _shield_layers(root, shield_sprite)
	var mask: Image = layers[0]
	var overlay: Image = layers[1]
	var effect: Dictionary = layers[2]
	var rules: Dictionary = effect.get("states", {}).get(state, {}) if effect.status == "supported_alpha" else {}
	if rules.is_empty() and state != "Up":
		return get_flag(root, tag, shield_sprite)
	var flag := _banner_image(root, tag)
	if flag == null:
		return null
	if mask != null:
		var source := flag
		flag = Image.new()
		flag.copy_from(source)
		flag.resize(mask.get_width(), mask.get_height(), Image.INTERPOLATE_NEAREST)
		flag.convert(Image.FORMAT_RGBA8)
		var size := overlay.get_size() if overlay != null else mask.get_size()
		var canvas := Image.create(size.x, size.y, false, Image.FORMAT_RGBA8)
		var origin := (size - mask.get_size()) / 2
		if not rules.is_empty():
			var opacity: float = rules.alpha_scale
			var delta: Vector3 = rules.rgb_delta
			var grey: Variant = rules.grey_weights
			for y in mask.get_height():
				for x in mask.get_width():
					var pixel := flag.get_pixel(x, y)
					var rgb := Vector3(pixel.r, pixel.g, pixel.b)
					if grey != null:
						var tone := rgb.dot(grey)
						rgb = Vector3(tone, tone, tone)
					else:
						rgb += delta
					pixel = Color(clampf(rgb.x, 0.0, 1.0), clampf(rgb.y, 0.0, 1.0), clampf(rgb.z, 0.0, 1.0))
					pixel.a = clampf(mask.get_pixel(x, y).a * opacity, 0.0, 1.0)
					flag.set_pixel(x, y, pixel)
			canvas.blit_rect(flag, Rect2i(Vector2i.ZERO, mask.get_size()), origin)
		else:
			canvas.blit_rect_mask(flag, mask, Rect2i(Vector2i.ZERO, mask.get_size()), origin)
		if overlay != null:
			canvas.blend_rect(overlay, Rect2i(Vector2i.ZERO, overlay.get_size()), Vector2i.ZERO)
		flag = canvas
	var composed := ImageTexture.create_from_image(flag)
	composed.set_meta("eu4_fx_status", effect.status)
	_cache[key] = composed
	return composed

func get_banner(root: String, tag: String) -> Texture2D:
	_sync_content()
	var key := [root, tag]
	if _cache.has(key):
		return _cache[key]
	var flag := _banner_image(root, tag)
	if flag == null:
		return null
	var banner := ImageTexture.create_from_image(flag)
	if banner != null:
		_cache[key] = banner
	return banner

## 缓存的旗面仅供读取；改像素的合成路径先复制图像。
## 图集可直接缩放这份副本，避免从显卡读回纹理或改写缓存原图。缺旗时返回空值。
func banner_copy(root: String, tag: String) -> Image:
	_sync_content()
	var flag := _banner_image(root, tag)
	return flag.duplicate() as Image if flag != null else null


func _banner_image(root: String, tag: String) -> Image:
	var key := [root, tag]
	if _banner_images.has(key):
		return _banner_images[key]
	var stem := root.path_join("gfx/flags").path_join(tag)
	var flag := assets.load_texture_image(stem + ".tga")
	if flag == null:
		flag = assets.load_texture_image(stem + ".dds")
	if flag == null:
		var meta := _dynamic_meta(tag)
		if meta.is_empty():
			return null
		flag = _compose_colonial_banner(root, tag, meta)
	else:
		# EU4 的 16 位 RLE 旗面不使用属性位作为透明度。
		flag.convert(Image.FORMAT_RGB8)
	if flag.get_data_size() <= MAX_CACHED_BANNER_BYTES:
		if _banner_images.size() == BANNER_IMAGE_CACHE_LIMIT:
			_banner_images.erase(_banner_images.keys()[0])
		_banner_images[key] = flag
	return flag

func _dynamic_meta(tag: String) -> Dictionary:
	if _dynamic.has(tag):
		return _dynamic[tag]
	if tag.is_empty() or GameSession.session == null:
		return {}
	var info: Dictionary = GameSession.session.get_dynamic_country_flag(tag)
	if info.is_empty():
		return {}
	var meta := {
		"parent": str(info.get("parent", "")),
		"color": info.get("color", Color(0.66, 0.64, 0.57)),
	}
	_dynamic[tag] = meta
	return meta

## 经典 EU4 殖民领半拼旗：左半母国旗面，右半殖民领颜色；无母国旗则整面纯色。
func _compose_colonial_banner(root: String, tag: String, meta: Dictionary) -> Image:
	var color: Color = meta.get("color", Color(0.66, 0.64, 0.57))
	var parent := str(meta.get("parent", ""))
	var image: Image
	if not parent.is_empty() and parent != tag:
		var source := _banner_image(root, parent)
		if source != null:
			image = Image.new()
			image.copy_from(source)
			if image.is_compressed():
				image.decompress()
			image.convert(Image.FORMAT_RGBA8)
			var half := image.get_width() / 2
			for y in image.get_height():
				for x in range(half, image.get_width()):
					image.set_pixel(x, y, color)
	if image == null:
		image = Image.create(128, 128, false, Image.FORMAT_RGBA8)
		image.fill(color)
	return image

func _shield_layers(root: String, sprite: String) -> Array:
	var key := [root, sprite]
	if _layers.has(key):
		return _layers[key]
	var mask: Image
	var overlay: Image
	var info := assets.resolve_eu4_sprite(sprite)
	var reference := str(info.get("effect_file", ""))
	var effect := assets.load_eu4_flag_mask_effect(root, reference) if not reference.is_empty() else {"status": "missing"}
	var source_bound: bool = effect.status == "supported_alpha"
	for field in ["absolute_path", "absolute_path_1", "absolute_path_2", "absolute_path_3"]:
		var path := str(info.get(field, ""))
		var name := path.get_file().to_lower()
		var source_mask: bool = source_bound and field == "absolute_path_2"
		if source_bound and not field in ["absolute_path_1", "absolute_path_2"]:
			continue
		if not (source_bound or "mask" in name or "overlay" in name or "frame" in name):
			continue
		if path.is_empty():
			continue
		var image := assets.load_texture_image(path)
		if image == null:
			continue
		if image.is_compressed():
			image.decompress()
		image.convert(Image.FORMAT_RGBA8)
		if source_mask or (not source_bound and "mask" in name):
			mask = image
		else:
			overlay = image
	if effect.status == "supported_alpha" and mask == null:
		effect.status = "missing_texture"
	_layers[key] = [mask, overlay, effect]
	return _layers[key]
