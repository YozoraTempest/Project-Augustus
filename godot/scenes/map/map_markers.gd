# SPDX-License-Identifier: GPL-3.0-only
extends Control

const PROGRESS := preload("res://ui/runtime/ui_progress.gd")
const BOUNDS_MARGIN := 80.0

var map: ProvinceMapView
var _ui := UiRuntime.new()
var _icons := {}
var _trade_stamp := ""


func setup(view: ProvinceMapView) -> void:
	map = view
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_ui.responsive = true
	_ui.hide()
	add_child(_ui)
	_ui.open(GameSession.game_directory, "interface/mapicons.gui", GameSession.assets,
		GameSession.ui_font_cache, "fort_mapicon")
	_ui.layout_resolution_changed.connect(_reload_layout)
	refresh()


func _reload_layout(_resolution: Vector2) -> void:
	var retired: Array[Node] = []
	for icon: Dictionary in _icons.values():
		retired.append(icon.holder)
	UiListController.retire_rows(retired)
	_icons.clear()
	if map != null:
		refresh()


func refresh(trade_changed := true) -> void:
	if map == null or _ui.view == null or GameSession.backend == null:
		return
	var stamp := str(GameSession.backend.get_clock_state().get("date", "")).left(7)
	if stamp != _trade_stamp:
		_trade_stamp = stamp
		trade_changed = true
	var data: Dictionary = GameSession.backend.get_map_icons(trade_changed)
	var seen := {}
	_sync_forts(data.get("forts", []), seen)
	_sync_construction(data.get("construction", []), seen)
	if trade_changed:
		_sync_trade(data.get("trade", []), seen)
	else:
		for key: String in _icons:
			if key.begins_with("trade:"):
				seen[key] = true
	_sync_battles(data.get("battles", []), seen)
	var retired: Array[Node] = []
	for key: String in _icons.keys():
		if not seen.has(key):
			retired.append(_icons[key].holder)
			_icons.erase(key)
	UiListController.retire_rows(retired)
	update_positions()


func _icon(key: String, template: String, item: Dictionary, seen: Dictionary) -> Dictionary:
	seen[key] = true
	var existing: Dictionary = _icons.get(key, {})
	if not existing.is_empty():
		existing.data = item
		return existing
	if _ui.view == null:
		return {}
	var holder := Control.new()
	holder.mouse_filter = Control.MOUSE_FILTER_IGNORE
	holder.set_meta("eu4_name", key)
	add_child(holder)
	var base := _ui.instance_template(template, holder)
	if base == null:
		holder.free()
		return {}
	_ignore_mouse(base)
	var icon := {"holder": holder, "base": base, "data": item}
	_icons[key] = icon
	return icon


func _children(base: Control) -> Dictionary:
	var result := {}
	for child: Control in base.get_children():
		result[str(child.get_meta("eu4_name", ""))] = child
	return result


func _ignore_mouse(node: Node) -> void:
	if node is Control:
		(node as Control).mouse_filter = Control.MOUSE_FILTER_IGNORE
	for child in node.get_children():
		_ignore_mouse(child)


func _sync_forts(rows: Array, seen: Dictionary) -> void:
	for item: Dictionary in rows:
		var key := "fort:%d" % int(item.province)
		var icon := _icon(key, "fort_mapicon", item, seen)
		if icon.is_empty():
			continue
		var children := _children(icon.base)
		var fort := children.get("fort_icon") as TextureRect
		if fort != null:
			fort.visible = true
			_ui.view.set_control_frame(fort, 1)
		var previous := children.get("prev_no_zoc_icon") as TextureRect
		if previous != null:
			previous.visible = false


func _sync_construction(rows: Array, seen: Dictionary) -> void:
	for item: Dictionary in rows:
		var key := "construction:%d" % int(item.province)
		var icon := _icon(key, "construction_progress_mapicon", item, seen)
		if icon.is_empty():
			continue
		var children := _children(icon.base)
		_present_progress(children.get("construction_progress_bar") as TextureRect,
			item.get("building", null))
		_present_progress(children.get("army_progress_bar") as TextureRect, item.get("army", null))
		_present_progress(children.get("naval_progress_bar") as TextureRect, item.get("naval", null))
		var frame := children.get("construction_progress_bar_frame") as TextureRect
		if frame != null:
			frame.visible = true


func _present_progress(meter: TextureRect, value: Variant) -> void:
	if meter == null:
		return
	if value == null:
		meter.visible = false
		return
	meter.visible = true
	var bar: TextureProgressBar = null
	if meter.has_meta("ui_progress_bar"):
		bar = meter.get_meta("ui_progress_bar") as TextureProgressBar
	if bar == null or not is_instance_valid(bar):
		bar = PROGRESS.attach(meter, _ui.font_cache)
		if bar == null:
			meter.visible = false
			return
		meter.set_meta("ui_progress_bar", bar)
	bar.max_value = 100.0
	bar.value = clampf(float(value), 0.0, 100.0)


func _sync_trade(rows: Array, seen: Dictionary) -> void:
	for item: Dictionary in rows:
		var node_id := str(item.id)
		var key := "trade:" + node_id
		var icon := _icon(key, "trade_mapicon", item, seen)
		if icon.is_empty():
			continue
		var children := _children(icon.base)
		var small := children.get("trade_small_mapicon") as Control
		var big := children.get("trade_big_mapicon") as Control
		var has_power := bool(item.get("has_power", false))
		if small != null:
			small.visible = not has_power
		if big != null:
			big.visible = has_power
		var active := big if has_power else small
		if active == null:
			continue
		_present_trade(active, node_id, item)


func _present_trade(active: Control, node_id: String, item: Dictionary) -> void:
	var view := _ui.view
	var children := _children(active)
	view.set_text_in_any(active, ["total_value"], str(item.get("total_value", "0")))
	var inland := bool(item.get("inland", false))
	var inland_icon := children.get("inland_icon") as Control
	if inland_icon != null:
		inland_icon.visible = inland
	var port_icon := children.get("trade_port_icon") as Control
	if port_icon != null:
		port_icon.visible = not inland
	if children.get("influence") != null:
		view.set_text_in_any(active, ["influence"], str(item.get("influence", "0/0")))
	var merchant := children.get("merchant") as Control
	if merchant != null:
		merchant.visible = bool(item.get("merchant", false))
	var ships := int(item.get("ships", 0))
	var ship_icon := children.get("trade_ship") as Control
	if ship_icon != null:
		ship_icon.visible = ships > 0
	var ship_count := children.get("trade_ship_count") as RichTextLabel
	if ship_count != null:
		ship_count.visible = ships > 0
		view.set_text_in_any(active, ["trade_ship_count"], str(ships))
	var potential := children.get("trade_panel_potential_bar") as TextureRect
	if potential != null:
		_present_progress(potential, float(item.get("potential", 0.0)))
	var expand := children.get("expand_interface") as BaseButton
	if expand != null:
		expand.focus_mode = Control.FOCUS_NONE
		expand.mouse_filter = Control.MOUSE_FILTER_STOP
		GameSession.ui_tooltip_manager.set_text_tooltip(expand, str(item.get("name", node_id)))
		expand.set_meta("trade_node", node_id)
		if not expand.pressed.is_connected(_open_trade):
			expand.pressed.connect(_open_trade.bind(expand))


func _open_trade(button: BaseButton) -> void:
	if map != null:
		map.trade_requested.emit(str(button.get_meta("trade_node", "")))


func _sync_battles(rows: Array, seen: Dictionary) -> void:
	for item: Dictionary in rows:
		var kind := str(item.get("kind", "land"))
		var key := "battle:%s:%d" % [kind, int(item.province)]
		var icon := _icon(key, "battle_mapicon", item, seen)
		if icon.is_empty():
			continue
		var children := _children(icon.base)
		var picture := children.get("icon") as TextureRect
		if picture != null:
			_ui.view.set_control_frame(picture, 2 if kind == "naval" else 1)
		var modifier := children.get("attacker_combat_mod") as TextureRect
		if modifier != null:
			modifier.visible = false


func update_positions() -> void:
	if map == null:
		return
	var bound := Rect2(Vector2.ZERO, map.size).grow(BOUNDS_MARGIN)
	var player_battles := {}
	if map.fleet_markers != null:
		for fleet: Dictionary in map.fleet_markers.fleets.values():
			if fleet.get("engaged", false):
				player_battles[int(fleet.province)] = true
	var counters_shown := map.army_markers != null and map.army_markers.visible
	for icon: Dictionary in _icons.values():
		var holder: Control = icon.holder
		var item: Dictionary = icon.data
		var local := map.project_marker(item.get("position", Vector2.ZERO))
		var show := local.is_finite() and bound.has_point(local)
		var battle_kind := str(item.get("kind", ""))
		if show and not battle_kind.is_empty():
			if battle_kind == "naval" and player_battles.has(int(item.province)):
				show = false
			elif battle_kind == "land" and counters_shown:
				show = false
		holder.visible = show
		if show:
			holder.position = local
