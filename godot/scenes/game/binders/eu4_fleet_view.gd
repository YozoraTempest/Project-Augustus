# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested
signal fleet_requested(id: int)
signal command_failed(message: String)

const KINDS := ["light", "heavy", "galley", "transport"]
const ICONS := [5, 4, 6, 7]
const NAVY_SLOTS := ["heavy", "light", "galley", "transport"]

var _ui: UiRuntime
var _panel: Control
var _header: Control
var _list: VBoxContainer
var _labels: Array[Label] = []
var _fallback: VBoxContainer
var _title: Label
var _split_button: BaseButton
var _merge_button: BaseButton
var _cycle_button: BaseButton
var _land_button: BaseButton
var _embark_button: BaseButton
var _landing := false
var _fleet: Dictionary
var _others: Array[int] = []

func setup(directory: String) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	hide()
	if _open_original(directory):
		return
	var panel := PanelContainer.new()
	add_child(panel)
	_fallback = VBoxContainer.new()
	panel.add_child(_fallback)
	_title = Label.new()
	_fallback.add_child(_title)
	_split_button = _fallback_button("平分舰队", _split)
	_merge_button = _fallback_button("合并舰队", _merge)
	_cycle_button = _fallback_button("下一支舰队", _cycle)
	_embark_button = _fallback_button("装船", _embark)
	_land_button = _fallback_button("登陆", _toggle_landing)
	_fallback_button("关闭", close_requested.emit)
	_list = VBoxContainer.new()
	_fallback.add_child(_list)

func _fallback_button(caption: String, callback: Callable) -> BaseButton:
	var button := Button.new()
	button.text = caption
	button.pressed.connect(callback)
	_fallback.add_child(button)
	return button

func _open_original(directory: String) -> bool:
	if directory.is_empty():
		return false
	var main := GameSession.assets.load_ui_document(directory, "interface/unitpanel_main.gui")
	var sub := GameSession.assets.load_ui_document(directory, "interface/unitpanel_sub.gui")
	if not main.ok or not sub.ok or not main.document.templates.has_all(["single_unitpanel", "multi_unitpanel"]) \
			or not sub.document.templates.has("subunit_entry"):
		return false
	var document: Dictionary = main.document.duplicate(true)
	var panel: Dictionary = document.templates.single_unitpanel
	var header: Dictionary = document.templates.multi_unitpanel
	panel.children = panel.children.filter(func(child: Dictionary) -> bool:
		return child.name in ["regiment_bg", "next_unit_button", "reorganize_units_button", "subunitlist", "nu_top_slots_bg", "mission_desc", "load_capacity", "ship_load_capacity_bg", "detach_unit_button"] \
			or (child.name.begins_with("nu_unit_type_")))
	header.children = header.children.filter(func(child: Dictionary) -> bool:
		return child.name in ["multiselect_bg", "desc", "mergebutton", "deselect_all"])
	var row: Dictionary = sub.document.templates.subunit_entry.duplicate(true)
	row.children = row.children.filter(func(child: Dictionary) -> bool:
		return child.name in ["band_regiment", "icon_type", "subunit_name", "subunit_type"])
	document.roots = [panel, header]
	document.templates = {"ship": row}
	document.coordinate_space = "baseline_1080"
	GameSession.ui_font_cache.use_directory(directory)
	_ui = UiRuntime.new()
	_ui.responsive = true
	add_child(_ui)
	_ui.open_spec(document, GameSession.ui_font_cache)
	_panel = _ui.view.get_control("single_unitpanel")
	_header = _ui.view.get_control("multi_unitpanel")
	_panel.hide()
	_header.hide()
	for name in ["regiment_bg", "multiselect_bg"]:
		var background := _ui.view.get_control(name)
		if background != null: background.mouse_filter = Control.MOUSE_FILTER_STOP
	_ui.view.bind_button("reorganize_units_button", _split)
	_ui.view.bind_button("mergebutton", _merge)
	_ui.view.bind_button("next_unit_button", _cycle)
	_ui.view.bind_button("deselect_all", close_requested.emit)
	_split_button = _ui.view.get_control("reorganize_units_button") as BaseButton
	_merge_button = _ui.view.get_control("mergebutton") as BaseButton
	_cycle_button = _ui.view.get_control("next_unit_button") as BaseButton
	_land_button = _ui.view.get_control("detach_unit_button") as BaseButton
	_ui.view.bind_button("detach_unit_button", _toggle_landing)
	for item: Array in [[_split_button, "平分舰队"], [_merge_button, "合并同地停泊舰队"], [_cycle_button, "切换同地舰队"]]:
		if item[0] != null: item[0].tooltip_text = item[1]
	get_viewport().size_changed.connect(_fit)
	_fit()
	return true

func _fit() -> void:
	if _ui != null: _ui.fit_window(get_viewport_rect().size, AppSettings.gui_scale, get_viewport_rect().size)

func present(id: int, fleets: Dictionary) -> void:
	if _fleet.get("id", 0) != id: _landing = false
	_fleet = fleets.get(id, {})
	_others.clear()
	if _fleet.is_empty():
		if _panel != null: UiRuntime.set_window_shown(_panel, false)
		if _header != null: UiRuntime.set_window_shown(_header, false)
		if _fallback != null: hide()
		return
	show()
	for key: int in fleets:
		if key != id and fleets[key].province == _fleet.province:
			_others.append(key)
	var stationary := not _fleet.has("next")
	var can_regroup: bool = stationary and not _fleet.engaged and not _fleet.retreating
	var can_merge := can_regroup and _merge_target(fleets) > 0
	if _split_button != null: _split_button.disabled = not can_regroup or _fleet.ships.size() < 2
	if _merge_button != null: _merge_button.disabled = not can_merge
	if _cycle_button != null: _cycle_button.disabled = _others.is_empty()
	if _fleet.cargo.is_empty(): _landing = false
	if _land_button != null:
		_land_button.disabled = not can_regroup or _fleet.cargo.is_empty()
		_land_button.tooltip_text = "右键选择登陆点，再点击此处可取消" if _landing else "登陆 · 选择舰载陆军的上岸地点"
	if _embark_button != null:
		_embark_button.disabled = _fleet.embark_army == 0
		_embark_button.tooltip_text = "装载陆军 %d" % _fleet.embark_army if _fleet.embark_army > 0 else "没有可在此港口装船的陆军"
	var name := "舰队 %d" % id
	var load := "载运 %d/%d 团" % [_fleet.loaded, _fleet.capacity]
	var position_text: String = "%s → %s" % [_fleet.location, _fleet.destination] if not stationary else _fleet.location
	if _fleet.engaged: position_text += " · 海战"
	if _fleet.retreating: position_text += " · 撤退"
	if _landing and not _fleet.cargo.is_empty(): position_text += " · 为陆军 %d 选择登陆点" % _fleet.cargo[0].id
	if _ui != null:
		UiRuntime.set_window_shown(_panel, true)
		UiRuntime.set_window_shown(_header, true)
		_ui.view.set_text("desc", name + " · " + str(_fleet.ships.size()))
		_ui.view.set_text("mission_desc", position_text)
		_ui.view.set_text("load_capacity", load)
		var capacity_label := _ui.view.get_control("load_capacity")
		if capacity_label != null:
			var units := PackedStringArray()
			for army: Dictionary in _fleet.cargo: units.append("陆军 %d · %d 团" % [army.id, army.regiments])
			capacity_label.mouse_filter = Control.MOUSE_FILTER_PASS
			capacity_label.tooltip_text = "\n".join(units)
		for index in 4:
			_ui.view.set_text("nu_unit_type_%d_count" % (index + 1), str(_fleet.counts[KINDS.find(NAVY_SLOTS[index])]))
	else:
		_title.text = name + " · " + load + "\n" + position_text
	if _ui != null:
		if _ui.view.has_control("subunitlist"):
			_ui.view.bind_keyed_list("subunitlist", "ship", _fleet.ships, "id", _bind_ship)
	else:
		while _labels.size() < _fleet.ships.size():
			var label := Label.new()
			_list.add_child(label)
			_labels.append(label)
		for index in _labels.size():
			var label := _labels[index]
			label.visible = index < _fleet.ships.size()
			if label.visible:
				label.text = _fleet.ships[index].name
				label.tooltip_text = _ship_condition(_fleet.ships[index])

func _bind_ship(row: Control, ship: Dictionary, is_new: bool) -> void:
	if is_new: row.custom_minimum_size.y = row.size.y
	_ui.view.set_text_in_any(row, ["subunit_name"], ship.name)
	row.tooltip_text = _ship_condition(ship)
	var icon := _ui.view.get_control_in(row, "icon_type") as TextureRect
	if icon != null:
		icon.texture = _ui.font_cache.inline_icon(str(icon.get_meta("eu4_sprite", "")), ICONS[KINDS.find(ship.kind)])

func _merge_target(fleets: Dictionary) -> int:
	for id in _others:
		if fleets.has(id) and not fleets[id].has("next") and not fleets[id].engaged and not fleets[id].retreating: return id
	return 0


func _ship_condition(ship: Dictionary) -> String:
	return "船体 %.1f%% · 士气 %.1f%%" % [float(ship.hull) / 10.0, float(ship.morale) / 10.0]

func _cycle() -> void:
	if not _others.is_empty():
		for id in _others:
			if id > _fleet.id:
				fleet_requested.emit(id)
				return
		fleet_requested.emit(_others[0])

func _split() -> void:
	var ships := PackedInt64Array()
	for index in range(floori(float(_fleet.ships.size()) / 2.0)):
		ships.append(_fleet.ships[index].id)
	var result := await GameSession.dispatch_command("split_fleet", {"fleet_id": _fleet.id, "ships": ships})
	if not result.ok: command_failed.emit(result.message)

func _embark() -> void:
	var result := await GameSession.dispatch_command("embark_army", {"army_id": _fleet.embark_army, "fleet_id": _fleet.id})
	if not result.ok: command_failed.emit(result.message)


func _toggle_landing() -> void:
	_landing = not _landing
	var fleets := {}
	for fleet in GameSession.backend.get_fleets(): fleets[fleet.id] = fleet
	present(_fleet.id, fleets)


func landing_army(fleet: int) -> int:
	return _fleet.cargo[0].id if _landing and _fleet.get("id", 0) == fleet and not _fleet.cargo.is_empty() else 0


func finish_landing(fleet: int) -> void:
	if _fleet.get("id", 0) == fleet: _landing = false


func _merge() -> void:
	var fleets := {}
	for fleet in GameSession.backend.get_fleets(): fleets[fleet.id] = fleet
	var result := await GameSession.dispatch_command("merge_fleets", {"fleet_id": _fleet.id, "other": _merge_target(fleets)})
	if not result.ok: command_failed.emit(result.message)
