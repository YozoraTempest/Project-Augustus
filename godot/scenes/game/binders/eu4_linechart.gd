# SPDX-License-Identifier: GPL-3.0-only
extends Control

const FX := preload("res://ui/runtime/fx_shader.gd")
const SAMPLES := 40
const LINE_COLOR := Color(0.18, 0.42, 0.18)

var _material: ShaderMaterial
var _shader_checked := false
var _ratios := PackedFloat32Array()
var _indices := PackedInt32Array()
var _points := PackedVector2Array()
var _colors := PackedColorArray()
var _uvs := PackedVector2Array()
var _line_width := 1.0


func _ready() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	resized.connect(_rebuild)


func present(history: Variant, fallback_value: float) -> void:
	var values: Array = []
	if history is PackedFloat64Array:
		for value: float in history:
			if is_finite(value):
				values.append(value)
	elif history is PackedFloat32Array:
		for value: float in history:
			if is_finite(value):
				values.append(value)
	elif history is Array:
		for value: Variant in history:
			if value is int or value is float:
				var number := float(value)
				if is_finite(number):
					values.append(number)
	if values.is_empty():
		values.append(fallback_value)
	if values.size() == 1:
		values.append(values[0])
	if values.size() > SAMPLES:
		values = values.slice(values.size() - SAMPLES)
	var highest := 0.0
	for value in values:
		highest = maxf(highest, value)
	var ceiling := maxf(1.0, ceilf(highest))
	_ratios.clear()
	for value in values:
		var ratio := clampf(value / ceiling, 0.0, 1.0)
		_ratios.append(0.08 + ratio * 0.84)
	_ensure_shader()
	_rebuild()


func _ensure_shader() -> void:
	if _shader_checked:
		return
	_shader_checked = true
	var source: Dictionary = GameSession.assets.load_eu4_linechart_effect()
	if str(source.get("status", "")) != "supported":
		return
	var shader := FX.candidate(str(source.get("shader", "")), Shader.MODE_CANVAS_ITEM, "linechart", {
		"vColorHeight": TYPE_PACKED_VECTOR4_ARRAY,
		"vScreenPosWidthHeight": TYPE_VECTOR4,
		"vHalfLineWidthScale": TYPE_VECTOR2,
	})
	if shader == null:
		return
	_material = ShaderMaterial.new()
	_material.shader = shader
	material = _material
	var sprite: Dictionary = GameSession.assets.resolve_eu4_sprite("GFX_economy_inflation_linechart")
	if sprite.get("line_width") != null:
		_line_width = maxf(float(sprite.line_width), 0.5)


func _rebuild() -> void:
	_indices = PackedInt32Array()
	_points = PackedVector2Array()
	_colors = PackedColorArray()
	_uvs = PackedVector2Array()
	if _material == null or _ratios.size() < 2 or size.x <= 0.0 or size.y <= 0.0:
		queue_redraw()
		return
	var count := _ratios.size()
	var spacing := size.x / float(maxi(count - 1, 1))
	for index in count - 1:
		var base := _points.size()
		for corner in [
			[index, 1.0, 1.0, _ratios[index]],
			[index, 1.0, -1.0, _ratios[index]],
			[index + 1, -1.0, 1.0, _ratios[index + 1]],
			[index + 1, -1.0, -1.0, _ratios[index + 1]],
		]:
			_points.append(Vector2(float(corner[0]) * spacing, size.y * (1.0 - float(corner[3]))))
			_uvs.append(Vector2(float(corner[0]), float(corner[1])))
			_colors.append(Color(0.0 if float(corner[2]) < 0.0 else 1.0, 0.0, 0.0, 1.0))
		_indices.append_array(PackedInt32Array([base, base + 1, base + 2, base + 2, base + 1, base + 3]))
	var colors := PackedVector4Array()
	for index in SAMPLES:
		var height_value := _ratios[index] if index < count else 0.0
		colors.append(Vector4(LINE_COLOR.r, LINE_COLOR.g, LINE_COLOR.b, height_value))
	_material.set_shader_parameter("vColorHeight", colors)
	_material.set_shader_parameter("vScreenPosWidthHeight", Vector4(0.0, 0.0, size.x, size.y))
	_material.set_shader_parameter("vHalfLineWidthScale", Vector2(maxf(_line_width * 0.5, 0.5), spacing))
	queue_redraw()


func _draw() -> void:
	if _material == null or _indices.is_empty():
		return
	RenderingServer.canvas_item_add_triangle_array(get_canvas_item(), _indices, _points, _colors, _uvs)
