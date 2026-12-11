# SPDX-License-Identifier: GPL-3.0-only
extends Control

const COUNTER := preload("res://scenes/map/army_counter.gd")

var map: ProvinceMapView
var fleets := {}
var _markers := {}
var _layout: Dictionary
var _flags: UiFlagCache
var _strait_blockades: Array

func setup(view: ProvinceMapView) -> void:
	map = view
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_flags = UiFlagCache.new(GameSession.assets)
	_reload_layout()
	get_viewport().size_changed.connect(_reload_layout)
	refresh()

func _reload_layout() -> void:
	var loaded := GameSession.assets.load_ui_document(GameSession.game_directory, "interface/mapicons.gui")
	_layout = loaded.document.templates.get("navy_mapicon", {}) if loaded.ok else {}
	for button: Control in _markers.values(): button.queue_free()
	_markers.clear()
	if map != null: refresh()

func refresh() -> void:
	_strait_blockades = GameSession.backend.get_strait_blockades()
	fleets.clear()
	var groups := {}
	for fleet: Dictionary in GameSession.backend.get_fleets():
		fleets[fleet.id] = fleet
		var key := Vector2i(fleet.province, fleet.get("next", 0))
		if not groups.has(key): groups[key] = []
		groups[key].append(fleet)
	for key in _markers.keys():
		if not groups.has(key):
			_markers[key].queue_free()
			_markers.erase(key)
	for key in groups:
		if not _markers.has(key):
			_markers[key] = _make(key)
		var badge: Control = _markers[key]
		var ships := 0
		var tip := PackedStringArray()
		for fleet: Dictionary in groups[key]:
			ships += fleet.ships.size()
			tip.append("舰队 %d · %d" % [fleet.id, fleet.ships.size()])
			if fleet.engaged: tip.append("正在交战")
			if fleet.retreating: tip.append("正在撤退")
		badge.set_meta("fleets", groups[key])
		var button := badge.get_meta("hit") as BaseButton
		button.tooltip_text = "\n".join(tip)
		var ui := badge.get_meta("ui") as UiRuntime if badge.has_meta("ui") else null
		if ui != null:
			ui.view.set_text("unit_strength", str(ships))
		else:
			button.text = "⚓ %d" % ships
	update_positions()

func _make(key: Vector2i) -> Control:
	var holder := Control.new()
	holder.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(holder)
	var button: BaseButton
	if not _layout.is_empty():
		var root := _layout.duplicate(true)
		root.children = root.children.filter(func(child: Dictionary) -> bool:
			return child.name in ["unit_panel_bg", "unit_strength", "holder_shield", "connected_to_ship"])
		var ui := UiRuntime.new()
		holder.add_child(ui)
		ui.open_spec({"id": "eu4.navy_mapicon", "coordinate_space": "baseline_1080", "source_layer": "base",
			"templates": {}, "roots": [root]}, GameSession.ui_font_cache)
		button = ui.view.get_control("unit_panel_bg") as BaseButton
		if button != null and button.size.x > 0:
			holder.set_meta("ui", ui)
			var base := ui.view.get_control("navy_mapicon")
			# Use the stock counter anchor relative to the projected map point.
			var resolved := UiBuilder.resolve_node_for_resolution(root, get_viewport_rect().size)
			var mode: Dictionary = resolved.layout.mode
			var builder := UiBuilder.new()
			var extent := COUNTER._axes(mode.size)
			base.set_anchors_preset(Control.PRESET_TOP_LEFT)
			base.position = COUNTER._position(mode) - builder._baseline_reference(mode.anchor.to_upper(), extent)
			base.position -= builder._baseline_reference(builder._extension_text(resolved.extensions, "origo").to_upper(), extent)
			var shield := ui.view.get_control("holder_shield") as BaseButton
			if shield != null:
				shield.mouse_filter = Control.MOUSE_FILTER_IGNORE
				var texture := _flags.get_flag(GameSession.game_directory, GameSession.get_player_country(), "GFX_Navy_shield_small")
				if texture != null:
					var flag := TextureRect.new()
					flag.texture = texture
					flag.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
					flag.mouse_filter = Control.MOUSE_FILTER_IGNORE
					shield.add_child(flag)
					flag.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		else:
			holder.remove_child(ui)
			ui.queue_free()
			button = null
	if button == null:
		button = Button.new()
		holder.add_child(button)
		button.position.y = -24
	button.set_meta("fleet_marker", true)
	button.focus_mode = Control.FOCUS_NONE
	holder.set_meta("hit", button)
	button.pressed.connect(_select.bind(holder))
	button.gui_input.connect(func(event: InputEvent) -> void:
		if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_RIGHT:
			if map.selected_fleet != 0:
				map.move_selected_to(key.x)
				button.accept_event())
	return holder

func _select(holder: Control) -> void:
	var choices: Array = holder.get_meta("fleets")
	for fleet: Dictionary in choices:
		if fleet.id > map.selected_fleet:
			map.select_fleet(fleet.id)
			return
	map.select_fleet(choices[0].id)

func update_positions() -> void:
	queue_redraw()
	for holder: Control in _markers.values():
		var group: Array = holder.get_meta("fleets")
		var fleet: Dictionary = group[0]
		var point: Vector2 = fleet.position
		var local := map.project_marker(point)
		if fleet.has("next"):
			local = map.project_path_point(point, fleet.next_position, float(fleet.progress) / 1000.0)
		holder.visible = local.is_finite() and Rect2(Vector2.ZERO, map.size).grow(80.0).has_point(local)
		if holder.visible:
			holder.position = local
		var button := holder.get_meta("hit") as BaseButton
		var engaged := group.any(func(item: Dictionary) -> bool: return item.engaged)
		var selected := group.any(func(item: Dictionary) -> bool: return item.id == map.selected_fleet)
		button.modulate = Color(1.3, 0.55, 0.45) if engaged else (Color(1.2, 1.2, 0.8) if selected else Color.WHITE)


# The red bar is a geographic overlay, not a GUI panel or a selectable counter.
func _draw() -> void:
	for crossing: Dictionary in _strait_blockades:
		var middle := map.project_path_point(crossing.from, crossing.to, 0.5)
		var left := map.project_path_point(crossing.from, crossing.to, 0.4)
		var right := map.project_path_point(crossing.from, crossing.to, 0.6)
		if not middle.is_finite() or not left.is_finite() or not right.is_finite(): continue
		if not Rect2(Vector2.ZERO, map.size).has_point(middle): continue
		var cross := (right - left).normalized().orthogonal() * 8.0
		draw_line(middle - cross, middle + cross, Color(0.15, 0.04, 0.03), 6.0, true)
		draw_line(middle - cross, middle + cross, Color(1.0, 0.28, 0.19), 3.0, true)
