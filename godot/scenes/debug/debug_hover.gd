# SPDX-License-Identifier: GPL-3.0-only
extends Label

var session_host: Node
var _active := false

func _ready() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_theme_color_override("font_shadow_color", Color.BLACK)
	add_theme_constant_override("shadow_offset_x", 2)
	add_theme_constant_override("shadow_offset_y", 2)
	hide()
	set_process(false)

func _unhandled_key_input(event: InputEvent) -> void:
	if session_host.session.is_debug_enabled() and event is InputEventKey and event.pressed and not event.echo and event.keycode == KEY_F9:
		_active = not _active
		set_process(_active)
		if not _active:
			hide()
		get_viewport().set_input_as_handled()

func _process(_delta: float) -> void:
	var scene := get_tree().current_scene
	var detail := _ui_detail() if Input.is_key_pressed(KEY_ALT) else _province_detail(scene)
	text = detail
	visible = not detail.is_empty()
	var mouse := get_viewport().get_mouse_position()
	position = (mouse + Vector2(18, 22)).clamp(Vector2.ZERO, (get_viewport_rect().size - get_minimum_size()).max(Vector2.ZERO))

func _province_detail(scene: Node) -> String:
	var map := UiDriver.map_view(scene)
	if map == null or map._backend == null:
		return ""
	var pixel: Vector2i = map.texture_pixel_at(map.get_local_mouse_position())
	var id: int = map._backend.province_at(pixel)
	var info: Dictionary = map._backend.get_province_info(id)
	if info.is_empty():
		return ""
	var owner: Variant = info.get("owner")
	var controller: Variant = info.get("controller")
	var fort_level: Variant = info.get("fort_level")
	var garrison: Variant = info.get("garrison")
	var garrison_cap: Variant = info.get("garrison_cap")
	return "#%d  %s\n%s / %s\nFort %s · Garrison %s/%s" % [id, info.get("name", ""),
		"—" if owner == null else owner, "—" if controller == null else controller,
		0 if fort_level == null else fort_level, 0 if garrison == null else garrison,
		0 if garrison_cap == null else garrison_cap]

func _ui_detail() -> String:
	var node := get_viewport().gui_get_hovered_control() as Node
	var logical_name := ""
	while node != null:
		if logical_name.is_empty():
			logical_name = str(node.get_meta("eu4_name", ""))
		if node is UiRuntime:
			var diagnostics: Dictionary = node.diagnostic_snapshot()
			return "eu4_name: %s\n%s" % [logical_name, JSON.stringify(diagnostics)]
		node = node.get_parent()
	return "" if logical_name.is_empty() else "eu4_name: %s" % logical_name
