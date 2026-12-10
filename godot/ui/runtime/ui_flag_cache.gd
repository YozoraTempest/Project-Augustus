# SPDX-License-Identifier: GPL-3.0-only
class_name UiFlagCache
extends RefCounted

var assets: AugustusAssetBridge
var _cache := {}
var _layers := {}

func _init(asset_bridge: AugustusAssetBridge) -> void:
	assets = asset_bridge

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

func get_flag(root: String, tag: String, shield_sprite: String = "GFX_shield_thin") -> Texture2D:
	var key := tag + ":" + shield_sprite
	if _cache.has(key):
		return _cache[key]
	var banner := get_banner(root, tag)
	if banner == null:
		return null
	var flag := banner.get_image()
	var layers := _shield_layers(shield_sprite)
	var mask: Image = layers[0]
	var overlay: Image = layers[1]
	if mask != null:
		flag.resize(mask.get_width(), mask.get_height(), Image.INTERPOLATE_NEAREST)
		flag.convert(Image.FORMAT_RGBA8)
		var size := overlay.get_size() if overlay != null else mask.get_size()
		var canvas := Image.create(size.x, size.y, false, Image.FORMAT_RGBA8)
		var origin := (size - mask.get_size()) / 2
		canvas.blit_rect_mask(flag, mask, Rect2i(Vector2i.ZERO, mask.get_size()), origin)
		if overlay != null:
			canvas.blend_rect(overlay, Rect2i(Vector2i.ZERO, overlay.get_size()), Vector2i.ZERO)
		flag = canvas
	var composed := ImageTexture.create_from_image(flag)
	_cache[key] = composed
	return composed

func get_banner(root: String, tag: String) -> Texture2D:
	if _cache.has(tag):
		return _cache[tag]
	var stem := root.path_join("gfx/flags").path_join(tag)
	var texture := assets.load_texture(stem + ".tga")
	if texture == null:
		texture = assets.load_texture(stem + ".dds")
	if texture == null:
		return null
	var flag := texture.get_image()
	# The attribute bit of EU4's 16-bit RLE flag is not its transparency mask.
	flag.convert(Image.FORMAT_RGB8)
	var banner := ImageTexture.create_from_image(flag)
	_cache[tag] = banner
	return banner

func _shield_layers(sprite: String) -> Array:
	if _layers.has(sprite):
		return _layers[sprite]
	var mask: Image
	var overlay: Image
	var info := assets.resolve_eu4_sprite(sprite)
	for field in ["absolute_path", "absolute_path_1", "absolute_path_2", "absolute_path_3"]:
		var path := str(info.get(field, ""))
		var name := path.get_file().to_lower()
		if not ("mask" in name or "overlay" in name or "frame" in name):
			continue
		var texture := assets.load_texture(path)
		if texture == null:
			continue
		var image := texture.get_image()
		if image.is_compressed():
			image.decompress()
		image.convert(Image.FORMAT_RGBA8)
		if "mask" in name:
			mask = image
		else:
			overlay = image
	_layers[sprite] = [mask, overlay]
	return _layers[sprite]
