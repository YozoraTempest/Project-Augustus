# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested
signal fleet_requested(id: int)
signal command_failed(message: String)

const KINDS := ["light", "heavy", "galley", "transport"]
const ICONS := [5, 4, 6, 7]
const NAVY_SLOTS := ["heavy", "light", "galley", "transport"]
const ROWS := preload("res://scenes/game/binders/eu4_army_rows.gd")
const REORG := preload("res://scenes/game/binders/eu4_fleet_reorganization.gd")

var _ui: UiRuntime
var _panel: Control
var _header: Control
var _card: Control
var _list: VBoxContainer
var _labels: Array[Label] = []
var _fallback: VBoxContainer
var _title: Label
var _split_button: BaseButton
var _merge_button: BaseButton
var _cycle_button: BaseButton
var _land_button: BaseButton
var _embark_button: BaseButton
var _landing := 0
var _fleet: Dictionary
var _others: Array[int] = []
var _reorg: REORG
var _cargo_button: Button
var _cargo_menu: PopupMenu

func setup(directory: String) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	hide()
	_cargo_menu = PopupMenu.new()
	add_child(_cargo_menu)
	_cargo_menu.index_pressed.connect(_choose_cargo)
	if not _open_original(directory):
		_open_fallback()
	_reorg = REORG.new()
	add_child(_reorg)
	_reorg.setup(directory)
	_reorg.failed.connect(command_failed.emit)
	_reorg.committed.connect(func(id: int) -> void:
		if id > 0: fleet_requested.emit(id))


func _open_fallback() -> void:
	var panel := PanelContainer.new()
	add_child(panel)
	_fallback = VBoxContainer.new()
	panel.add_child(_fallback)
	_title = Label.new()
	_fallback.add_child(_title)
	_split_button = _fallback_button(GameText.label("REORGANIZE_UNITS"), _open_reorg)
	_merge_button = _fallback_button(tr("AUG_MERGE_FLEETS"), _merge)
	_cycle_button = _fallback_button(tr("AUG_NEXT_FLEET"), _cycle)
	_embark_button = _fallback_button(tr("AUG_EMBARK_ARMY"), _embark)
	_land_button = _fallback_button(tr("AUG_DISEMBARK_ARMY"), _land)
	_fallback_button(GameText.label("CLOSE"), close_requested.emit).set_meta("eu4_clicksound", "close_window")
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
	var card := _naval_card(directory)
	var slot := _child(header, "unitlist")
	panel.children = panel.children.filter(func(child: Dictionary) -> bool:
		return child.name in ["regiment_bg", "next_unit_button", "reorganize_units_button", "subunitlist", "nu_top_slots_bg", "mission_desc", "load_capacity", "ship_load_capacity_bg", "detach_unit_button", "attach_unit_button"] \
			or (child.name.begins_with("nu_unit_type_")))
	header.children = header.children.filter(func(child: Dictionary) -> bool:
		return child.name in ["multiselect_bg", "desc", "mergebutton", "deselect_all"])
	var row: Dictionary = sub.document.templates.subunit_entry.duplicate(true)
	row.children = row.children.filter(func(child: Dictionary) -> bool:
		return child.name in ["band_regiment", "icon_type", "subunit_name", "subunit_type"])
	document.roots = [panel, header]
	document.templates = {"ship": row}
	if not card.is_empty() and not slot.is_empty():
		# A single fleet uses one entry at the declared card-list origin. Its transport badge overhangs the row.
		slot.kind = "container"
		header.children.append(slot)
		ROWS.park_at_slot(card)
		document.templates.fleet_card = card
	document.coordinate_space = "baseline_1080"
	GameSession.ui_font_cache.use_directory(directory)
	_ui = UiRuntime.new()
	_ui.responsive = true
	add_child(_ui)
	_ui.open_spec(document, GameSession.ui_font_cache)
	_panel = _ui.view.get_control("single_unitpanel")
	_header = _ui.view.get_control("multi_unitpanel")
	if document.templates.has("fleet_card"):
		_card = _ui.view.mount_template("fleet_card", "unitlist", _header)
	if _card != null:
		var art := _ui.view.get_control_in(_card, "unitpanel_bg_pc") as TextureRect
		if art.texture == null:
			_card.free()
			_card = null
		else:
			art.mouse_filter = Control.MOUSE_FILTER_STOP
			for icon: BaseButton in _card.find_children("*", "BaseButton", true, false):
				icon.focus_mode = Control.FOCUS_NONE
				icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
			_cargo_button = _ui.view.get_control_in(_card, "button_embarked") as Button
			if _cargo_button != null:
				_cargo_button.mouse_filter = Control.MOUSE_FILTER_STOP
				_cargo_button.pressed.connect(_land)
	_panel.hide()
	_header.hide()
	for name in ["regiment_bg", "multiselect_bg"]:
		var background := _ui.view.get_control(name)
		if background != null: background.mouse_filter = Control.MOUSE_FILTER_STOP
	_ui.view.bind_button("reorganize_units_button", _open_reorg)
	_ui.view.bind_button("mergebutton", _merge)
	_ui.view.bind_button("next_unit_button", _cycle)
	_ui.view.bind_button("deselect_all", close_requested.emit)
	var close := _ui.view.get_control("deselect_all") as BaseButton
	if close != null: close.set_meta("eu4_clicksound", "close_window")
	_split_button = _ui.view.get_control("reorganize_units_button") as BaseButton
	_merge_button = _ui.view.get_control("mergebutton") as BaseButton
	_cycle_button = _ui.view.get_control("next_unit_button") as BaseButton
	_land_button = _ui.view.get_control("detach_unit_button") as BaseButton
	_embark_button = _ui.view.get_control("attach_unit_button") as BaseButton
	_ui.view.bind_button("attach_unit_button", _embark)
	_ui.view.bind_button("detach_unit_button", _land)
	for item: Array in [[_split_button, GameText.label("REORGANIZE_UNITS")],
			[_merge_button, tr("AUG_MERGE_FLEETS_TIP")], [_cycle_button, tr("AUG_NEXT_FLEET_TIP")]]:
		if item[0] != null: item[0].tooltip_text = item[1]
	get_viewport().size_changed.connect(_fit)
	AppSettings.gui_scale_changed.connect(_fit)
	_fit()
	return true

func _naval_card(directory: String) -> Dictionary:
	var loaded := GameSession.assets.load_ui_document(directory, "interface/unitpanel_card.gui")
	if not loaded.ok or not loaded.document.templates.has("unitpanel"):
		return {}
	var card: Dictionary = loaded.document.templates.unitpanel.duplicate(true)
	var actual := _child(card, "actual")
	if actual.is_empty():
		return {}
	var parts := ["unitpanel_bg_pc", "embarked_unit", "naval_units", "navy_seperate", "unitstrength_ship"]
	for part: String in parts:
		if _child(actual, part).is_empty():
			return {}
	var embarked := _child(actual, "embarked_unit")
	embarked.children = embarked.children.filter(func(child: Dictionary) -> bool:
		return child.name in ["icon_embarked", "button_embarked", "regiment_count", "free_count"])
	actual.children = actual.children.filter(func(child: Dictionary) -> bool: return child.name in parts)
	card.children = [actual]
	return card

static func _child(parent: Dictionary, name: String) -> Dictionary:
	for child: Dictionary in parent.children:
		if child.name == name:
			return child
	return {}

func _fit() -> void:
	if _ui != null: _ui.fit_window(get_viewport_rect().size, AppSettings.gui_scale, get_viewport_rect().size)

func present(id: int, fleets: Dictionary) -> void:
	if _fleet.get("id", 0) != id: _landing = 0
	_fleet = fleets.get(id, {})
	_reorg.refresh(_fleet)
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
	if not can_regroup or not _fleet.cargo.any(func(army: Dictionary) -> bool: return army.id == _landing):
		_landing = 0
	if _land_button != null:
		_land_button.disabled = not can_regroup or _fleet.cargo.is_empty()
		_land_button.tooltip_text = tr("AUG_DISEMBARK_TARGET_TIP") if _landing else tr("AUG_DISEMBARK_ARMY_TIP")
		if _ui != null: _land_button.visible = not _fleet.cargo.is_empty()
	if _embark_button != null:
		_embark_button.disabled = _fleet.embark_army == 0
		_embark_button.tooltip_text = tr("AUG_EMBARK_ARMY_OFFER").format({"army": _fleet.embark_army}) \
			if _fleet.embark_army > 0 else tr("AUG_EMBARK_NO_ARMY_IN_PORT")
		if _ui != null: _embark_button.visible = _fleet.cargo.is_empty() and _fleet.embark_army > 0
	var name := tr("AUG_FLEET_ID").format({"id": id})
	var load := tr("AUG_FLEET_LOAD").format({"loaded": _fleet.loaded, "capacity": _fleet.capacity})
	var position_text: String = "%s → %s" % [_fleet.location, _fleet.destination] if not stationary else _fleet.location
	if _fleet.engaged: position_text += " · " + GameText.label("NAVAL_BATTLE")
	if _fleet.retreating: position_text += " · " + tr("AUG_FLEET_RETREATING")
	if _landing > 0: position_text += " · " + tr("AUG_DISEMBARK_ARMY_TARGET").format({"army": _landing})
	if _ui != null:
		UiRuntime.set_window_shown(_panel, true)
		UiRuntime.set_window_shown(_header, true)
		_ui.view.set_text("desc", name if _card != null else name + " · " + str(_fleet.ships.size()))
		_ui.view.set_text("mission_desc", position_text)
		_ui.view.set_text("load_capacity", load)
		var units := PackedStringArray()
		for army: Dictionary in _fleet.cargo:
			units.append(_cargo_label(army))
		var capacity_label := _ui.view.get_control("load_capacity")
		if capacity_label != null:
			capacity_label.mouse_filter = Control.MOUSE_FILTER_PASS
			capacity_label.tooltip_text = "\n".join(units)
		if _card != null:
			_present_card(load, units)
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

func _present_card(load: String, units: PackedStringArray) -> void:
	var view := _ui.view
	view.set_text_in_any(_card, ["unitstrength_ship"], str(_fleet.ships.size()))
	for index in NAVY_SLOTS.size():
		view.set_text_in_any(_card, ["unit%d_count" % (index + 1)], str(_fleet.counts[KINDS.find(NAVY_SLOTS[index])]))
	var embarked := view.get_control_in(_card, "embarked_unit")
	embarked.visible = _fleet.capacity > 0 or _fleet.loaded > 0
	if embarked.visible:
		view.set_text_in_any(embarked, ["regiment_count"], str(_fleet.loaded))
		view.set_text_in_any(embarked, ["free_count"], str(maxi(0, _fleet.capacity - _fleet.loaded)))
		embarked.mouse_filter = Control.MOUSE_FILTER_PASS
		embarked.tooltip_text = "\n".join(PackedStringArray([load]) + units)
	if _cargo_button != null:
		_cargo_button.disabled = _land_button.disabled
		_cargo_button.tooltip_text = embarked.tooltip_text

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
	return tr("AUG_SHIP_CONDITION").format({
		"hull": "%.1f%%" % (ship.hull / 10.0),
		"morale": GameText.label("MORALE"), "current": "%.1f%%" % (ship.morale / 10.0),
	})

func _cycle() -> void:
	if not _others.is_empty():
		for id in _others:
			if id > _fleet.id:
				fleet_requested.emit(id)
				return
		fleet_requested.emit(_others[0])

func _open_reorg() -> void:
	if not _split_button.disabled:
		_reorg.begin(_fleet)


func close_reorganization() -> bool:
	return _reorg.dismiss()

func _embark() -> void:
	var result := await GameSession.dispatch_command("embark_army", {"army_id": _fleet.embark_army, "fleet_id": _fleet.id})
	if result.ok: GameSession.ui_feedback.play_cue("attach_unit_ship")
	else: command_failed.emit(result.message)


func _land() -> void:
	if _landing > 0:
		_landing = 0
	elif _fleet.cargo.size() == 1:
		_landing = _fleet.cargo[0].id
	elif _fleet.cargo.size() > 1:
		_cargo_menu.clear()
		for army: Dictionary in _fleet.cargo:
			_cargo_menu.add_item(_cargo_label(army))
		_cargo_menu.position = Vector2i(get_global_mouse_position())
		_cargo_menu.popup()
		return
	_present_latest()


func _choose_cargo(index: int) -> void:
	if index < _fleet.get("cargo", []).size():
		_landing = _fleet.cargo[index].id
		_present_latest()


func _cargo_label(army: Dictionary) -> String:
	return tr("AUG_FLEET_CARGO").format({
		"army": army.get("name", tr("AUG_ARMY_ID").format({"id": army.id})),
		"regiments": army.regiments, "soldiers": army.strength,
	})


func _present_latest() -> void:
	var fleets := {}
	for fleet in GameSession.backend.get_fleets(): fleets[fleet.id] = fleet
	present(_fleet.id, fleets)


func landing_army(fleet: int) -> int:
	return _landing if _fleet.get("id", 0) == fleet else 0


func finish_landing(fleet: int) -> void:
	if _fleet.get("id", 0) == fleet: _landing = 0


func _merge() -> void:
	var fleets := {}
	for fleet in GameSession.backend.get_fleets(): fleets[fleet.id] = fleet
	var result := await GameSession.dispatch_command("merge_fleets", {"fleet_id": _fleet.id, "other": _merge_target(fleets)})
	if not result.ok: command_failed.emit(result.message)
