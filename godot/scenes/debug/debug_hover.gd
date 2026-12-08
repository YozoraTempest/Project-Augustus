# SPDX-License-Identifier: GPL-3.0-only
extends Label

const PROVINCE_TOOLTIP := "debug.province"

var session_host: Node
var _manager: UiTooltipManager
var _source: Control
var _province_id := -1

func _ready() -> void:
	_manager = session_host.ui_tooltip_manager
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_theme_color_override("font_shadow_color", Color.BLACK)
	add_theme_constant_override("shadow_offset_x", 2)
	add_theme_constant_override("shadow_offset_y", 2)
	hide()
	set_process(false)

func _exit_tree() -> void:
	_update_province(null, -1)

func _unhandled_key_input(event: InputEvent) -> void:
	if session_host.session.is_debug_enabled() and event is InputEventKey and event.pressed and not event.echo and event.keycode == KEY_F9:
		set_process(not is_processing())
		if not is_processing():
			_update_province(null, -1)
			hide()
		get_viewport().set_input_as_handled()

func _process(_delta: float) -> void:
	var hovered := get_viewport().gui_get_hovered_control()
	if Input.is_key_pressed(KEY_ALT):
		_update_province(null, -1)
		text = _ui_detail(hovered)
		visible = not text.is_empty()
		var mouse := get_viewport().get_mouse_position()
		position = (mouse + Vector2(18, 22)).clamp(Vector2.ZERO, (get_viewport_rect().size - get_minimum_size()).max(Vector2.ZERO))
		return
	hide()
	if hovered != null and _manager.is_ancestor_of(hovered):
		return
	var map := UiDriver.map_view(get_tree().current_scene)
	if map == null or map._backend == null or hovered == null or (map != hovered and not map.is_ancestor_of(hovered)):
		_update_province(null, -1)
		return
	var pixel: Vector2i = map.texture_pixel_at(map.get_local_mouse_position())
	_update_province(map, map._backend.province_at(pixel))

func _update_province(source: Control, province_id: int) -> void:
	if is_instance_valid(_source) and _source == source and _province_id == province_id:
		return
	if is_instance_valid(_source):
		_manager.detach_source(_source)
	_source = source if province_id > 0 else null
	_province_id = province_id
	if _source != null:
		_manager.begin_hover(_source, PROVINCE_TOOLTIP, {"province_id": province_id})

func _ui_detail(hovered: Control) -> String:
	var node := hovered as Node
	var control: Control
	var logical_name := ""
	while node != null:
		if logical_name.is_empty() and node.has_meta("eu4_name"):
			control = node as Control
			logical_name = str(node.get_meta("eu4_name"))
		if node is UiRuntime:
			var detail := UiInspector.describe(control, logical_name, node) if control != null else {}
			return "eu4_name: %s\n%s · disabled: %s\n%s\n%s" % [logical_name, node.source_file, detail.get("disabled", false),
				JSON.stringify(detail.get("bindings", {})), JSON.stringify(node.diagnostic_snapshot())]
		node = node.get_parent()
	return "" if logical_name.is_empty() else "eu4_name: %s" % logical_name
