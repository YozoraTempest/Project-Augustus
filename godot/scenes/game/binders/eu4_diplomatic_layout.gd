# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

# 底图透明区露出地图和同一页眉里的其他控件。
class ArtHit extends TextureRect:
	var _image_source: Texture2D
	var _image: Image

	func art_image() -> Image:
		if texture != _image_source:
			_image_source = texture
			_image = texture.get_image() if texture != null else null
		return _image

	func _has_point(point: Vector2) -> bool:
		if texture == null or not Rect2(Vector2.ZERO, size).has_point(point):
			return false
		var image := art_image()
		var pixel := Vector2i(point * Vector2(image.get_size()) / size)
		return image.get_pixelv(pixel).a > 0.0


static func child(spec: Dictionary, name: String) -> Dictionary:
	for item: Dictionary in spec.children:
		if item.name == name:
			return item
	return {}


static func point(axes: Variant) -> Vector2:
	return Vector2(float(axes.get("x", 0)), float(axes.get("y", 0))) if axes is Dictionary else Vector2.ZERO


static func shown(spec: Dictionary) -> Vector2:
	var mode: Dictionary = spec.layout.mode
	return point(mode.show_position if mode.show_position != null else mode.position)

## 外交正文使用模板族的停放原点，而不是当前实例的根坐标。
static func dock_sheet(slot: Control, header: Control, reference: Dictionary, art_origin: Vector2, align_left: bool) -> void:
	if slot.get_parent() == null:
		header.get_parent().add_child(slot)
	var origin := header.position - art_origin
	if not align_left:
		origin.x = 0.0
	slot.position = origin - (shown(reference) if not reference.is_empty() else Vector2.ZERO)
	slot.size = header.get_parent().size


static func shift(spec: Dictionary, offset: Vector2) -> void:
	var mode: Dictionary = spec.layout.mode
	for key: String in ["position", "show_position", "hide_position"]:
		if mode[key] is Dictionary:
			var start := point(mode[key]) + offset
			mode[key] = {"x": start.x, "y": start.y}
	for rule: Dictionary in spec.layout.responsive_rules:
		if rule.offset_override is Dictionary:
			for key: String in rule.offset_override:
				rule.offset_override[key] = float(rule.offset_override[key]) + (offset.x if key == "x" else offset.y)


# positionType 的 x 是视口高度门槛，y 是超出标准档的列表长度。
static func diplomacy_band(positions: Dictionary, height: float) -> Array:
	for band: String in ["huge", "large"]:
		var rule: Vector2 = positions.get("countrydiploview_scaling_" + band + "_min_inc", Vector2.INF)
		if height >= rule.x:
			return [band, rule.y]
	return ["standard", 0.0]


static func art_left_top(frame: Dictionary, background: Dictionary) -> Vector2:
	return shown(frame) + shown(background)

static func anchor_reference(spec: Dictionary, extent: Vector2) -> Vector2:
	var anchor := str(spec.layout.mode.anchor).to_upper()
	var horizontal := 0.5 if anchor.begins_with("CENTER") else 0.0
	var vertical := 0.5 if anchor.begins_with("CENTER") else 0.0
	if anchor.ends_with("_LEFT"):
		horizontal = 0.0
	elif anchor.ends_with("_RIGHT"):
		horizontal = 1.0
	if anchor.begins_with("UPPER") or anchor.ends_with("_UP"):
		vertical = 0.0
	elif anchor.begins_with("LOWER") or anchor.ends_with("_DOWN"):
		vertical = 1.0
	return Vector2(horizontal, vertical) * extent


static func fit_intrinsic_art(control: Control, art: Texture2D) -> void:
	if art == null:
		return
	var extent := art.get_size()
	if control is TextureRect:
		var scale_value := float(control.get_meta("eu4_style_scale", 1.0))
		if scale_value > 0.0:
			extent *= scale_value
	var declared: Vector2 = control.get_meta("eu4_box", Vector2.ZERO)
	if declared.x > 0.0:
		extent.x = control.size.x
	if declared.y > 0.0:
		extent.y = control.size.y
	control.size = extent


static func flag_icon(spec: Dictionary) -> void:
	spec.kind = "icon"
	spec.interaction.pass_through = true
