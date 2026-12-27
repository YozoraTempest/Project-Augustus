# SPDX-License-Identifier: GPL-3.0-only
extends Control

const FORCE_DOMAINS := AugustusSession.DIRTY_LEADERS | AugustusSession.DIRTY_BLOCKADES

signal close_requested
signal fleet_requested(id: int)
signal command_failed(message: String)

const KINDS := ["light", "heavy", "galley", "transport"]
const ICONS := [5, 4, 6, 7]
const NAVY_SLOTS := ["heavy", "light", "galley", "transport"]
const ROWS := preload("res://scenes/game/binders/eu4_army_rows.gd")
const REORG := preload("res://scenes/game/binders/eu4_fleet_reorganization.gd")
const NavalMission := preload("res://scenes/game/binders/eu4_naval_mission_view.gd")
const WindowMotion := preload("res://ui/runtime/ui_window_motion.gd")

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
var _admiral_menu: PopupMenu
var _admiral_button: BaseButton
var _fleet: Dictionary
var _others: Array[int] = []
var _reorg: REORG
var _cargo_button: Button
var _cargo_button2: Button
var _cargo_menu: PopupMenu
var _mission_view: Control
var _mission_button: BaseButton
var _mission_icon: TextureRect
var _mission_desc: Control
var _subunit_list: Control
var _mission_menu: PopupMenu
var _mission_info: Dictionary = {}
var _presented_id := 0
var _mission_menu_pending := false
var _mission_poll_elapsed := 0.0

func setup(directory: String) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	hide()
	_cargo_menu = PopupMenu.new()
	add_child(_cargo_menu)
	_cargo_menu.index_pressed.connect(_choose_cargo)
	_mission_menu = PopupMenu.new()
	add_child(_mission_menu)
	_mission_menu.index_pressed.connect(_choose_mission_node)
	set_process(false)
	if not _open_original(directory):
		_open_fallback()
	_admiral_menu = PopupMenu.new()
	add_child(_admiral_menu)
	_admiral_menu.index_pressed.connect(_choose_admiral)
	if _fallback != null:
		_admiral_button = _fallback_button(GameText.label("ADMIRAL"), _show_admirals)
		_fallback.move_child(_admiral_button, 1)
	elif _card != null:
		_admiral_button = _ui.view.get_control_in(_card, "leader_button") as BaseButton
		if _admiral_button != null:
			_admiral_button.pressed.connect(_show_admirals)
	if _mission_view != null:
		_mission_view.mission_changed.connect(_present_latest)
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
	_mission_button = _fallback_button(tr("AUG_NAVAL_MISSION_PROTECT_TRADE"), _toggle_mission_menu)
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
		return child.name in ["naval_mission_window_position", "regiment_bg", "next_unit_button", "reorganize_units_button", "subunitlist", "nu_top_slots_bg", "mission_desc", "mission_icon", "select_mission_button", "mission_settings_button", "load_capacity", "ship_load_capacity_bg", "detach_unit_button", "attach_unit_button"] \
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
			_cargo_button2 = _ui.view.get_control_in(_card, "button_embarked2") as Button
			if _cargo_button2 != null:
				_cargo_button2.mouse_filter = Control.MOUSE_FILTER_STOP
				_cargo_button2.pressed.connect(_land)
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
	_mission_button = _ui.view.get_control("select_mission_button") as BaseButton
	_mission_icon = _ui.view.get_control("mission_icon") as TextureRect
	_mission_desc = _ui.view.get_control("mission_desc")
	for index in NAVY_SLOTS.size():
		var slot_name := "nu_unit_type_%d" % (index + 1)
		var frame := int(ICONS[KINDS.find(NAVY_SLOTS[index])])
		if _ui.view.has_control(slot_name):
			_ui.view.set_sprite_frame(slot_name, frame)
	_configure_mission_desc_line()
	_subunit_list = _ui.view.get_control("subunitlist")
	if _mission_button != null:
		_ui.view.bind_button("select_mission_button", _toggle_mission_menu)
		_mission_button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	var settings := _ui.view.get_control("mission_settings_button") as BaseButton
	if settings != null:
		settings.disabled = true
		settings.mouse_default_cursor_shape = Control.CURSOR_ARROW
		GameSession.ui_tooltip_manager.set_text_tooltip(settings, GameSession.assets.localisation_source("MISSION_SETTINGS_DESC"))
	_mission_view = NavalMission.new()
	_ui.add_child(_mission_view)
	_mission_view.setup(directory, Callable(self, "_mission_dock"))
	_mission_view.closed.connect(_on_mission_closed)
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
	actual.children = actual.children.filter(func(child: Dictionary) -> bool: return child.name in parts or child.name in ["leader_button", "unitleader"])
	card.children = [actual]
	return card

static func _child(parent: Dictionary, name: String) -> Dictionary:
	for child: Dictionary in parent.children:
		if child.name == name:
			return child
	return {}

func _fit() -> void:
	if _ui != null: _ui.fit_window(get_viewport_rect().size, AppSettings.gui_scale, get_viewport_rect().size)
	if _mission_view != null: _mission_view.reposition()


func _mission_dock() -> Vector2:
	if _ui == null or _panel == null:
		return Vector2.ZERO
	var marker: Vector2 = _ui.position_marker("naval_mission_window_position", _panel, Vector2.ZERO)
	return _panel.position - WindowMotion.current_offset(_panel) + marker

func _on_mission_closed() -> void:
	if _subunit_list != null:
		_subunit_list.show()

func present(id: int, fleets: Dictionary) -> void:
	if _fleet.get("id", 0) != id: _landing = 0
	if _presented_id != id:
		_presented_id = id
		_admiral_menu.hide()
		if _mission_view != null and _mission_view.is_open():
			_mission_view.close()
	_fleet = fleets.get(id, {})
	_reorg.refresh(_fleet)
	_others.clear()
	if _fleet.is_empty():
		if _panel != null: UiRuntime.set_window_shown(_panel, false)
		if _header != null: UiRuntime.set_window_shown(_header, false)
		if _fallback != null: hide()
		if _mission_view != null and _mission_view.is_open():
			_mission_view.close()
		return
	show()
	_present_admiral()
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
		_present_mission(position_text)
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
		_present_mission(position_text, false)
		var mission_text := position_text
		if not _mission_info.is_empty():
			mission_text += "\n" + str(_mission_info.get("desc", ""))
		_title.text = name + " · " + load + "\n" + mission_text
	if _ui != null:
		if _ui.view.has_control("subunitlist"):
			_ui.view.bind_keyed_list("subunitlist", "ship", _fleet.ships, "id", _bind_ship)
			if _mission_view != null and _mission_view.is_open() and _subunit_list != null:
				_subunit_list.hide()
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


func _present_mission(position_text: String, original := true) -> void:
	var mission: Variant = _fleet.get("mission")
	_mission_info = mission if mission is Dictionary else {}
	var active := not _mission_info.is_empty()
	var has_light := _fleet_has_light()
	var embarked := _fleet_embarked()
	var engaged := bool(_fleet.get("engaged", false))
	var retreating := bool(_fleet.get("retreating", false))
	var can_start := has_light and not embarked and not engaged and not retreating
	var can_cancel := active and not engaged and not retreating
	var can_open := can_start or can_cancel
	if _mission_button != null:
		_mission_button.disabled = not can_open
		_mission_button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if can_open else Control.CURSOR_ARROW
		var tip := ""
		if active:
			tip = str(_mission_info.get("desc", ""))
			if not has_light:
				tip += "\n" + tr("AUG_FLEET_HAS_NO_LIGHT_SHIPS")
			if embarked:
				tip += "\n" + tr("AUG_NAVAL_MISSION_EMBARKED")
		elif not has_light:
			tip = tr("AUG_FLEET_HAS_NO_LIGHT_SHIPS")
		elif embarked:
			tip = tr("AUG_NAVAL_MISSION_EMBARKED")
		else:
			tip = GameSession.assets.localisation_source("SELECT_TRADENODE_PATROL_DESC")
		GameSession.ui_tooltip_manager.set_text_tooltip(_mission_button, tip)
		if _fallback != null:
			_mission_button.text = tr("AUG_NAVAL_MISSION_CANCEL") if active else tr("AUG_NAVAL_MISSION_PROTECT_TRADE")
	var page_desc := position_text
	var tooltip_desc := position_text
	if active:
		var mission_desc := str(_mission_info.get("desc", ""))
		var node_name := str(_mission_info.get("node_name", ""))
		page_desc = tr("AUG_NAVAL_MISSION_ACTIVE_LINE").format({"node": node_name}) if not node_name.is_empty() else mission_desc
		tooltip_desc = position_text + "\n" + mission_desc
	if original and _ui != null:
		_ui.view.set_text("mission_desc", page_desc)
		if _mission_icon != null:
			_mission_icon.visible = active
		if _mission_desc != null:
			_configure_mission_desc_line()
			GameSession.ui_tooltip_manager.set_text_tooltip(_mission_desc, tooltip_desc)
	if _mission_view != null and _mission_view.is_open() and active:
		_mission_view.reposition()


func _configure_mission_desc_line() -> void:
	if _mission_desc is RichTextLabel:
		var text := _mission_desc as RichTextLabel
		text.autowrap_mode = TextServer.AUTOWRAP_OFF
		text.clip_contents = true
	elif _mission_desc is Label:
		var label := _mission_desc as Label
		label.autowrap_mode = TextServer.AUTOWRAP_OFF
		label.clip_text = true


func _fleet_has_light() -> bool:
	var has := bool(_fleet.get("has_light_ships", false))
	if not _fleet.has("has_light_ships") and _fleet.get("counts") is Array:
		var counts: Array = _fleet.get("counts")
		has = not counts.is_empty() and int(counts[0]) > 0
	return has


func _fleet_embarked() -> bool:
	var cargo: Variant = _fleet.get("cargo", [])
	return cargo is Array and not (cargo as Array).is_empty()


func _fleet_can_start_mission() -> bool:
	return _fleet_has_light() and not _fleet_embarked() \
		and not bool(_fleet.get("engaged", false)) and not bool(_fleet.get("retreating", false))


func _fleet_mission_block_reason() -> String:
	if not _fleet_has_light():
		return "AUG_FLEET_HAS_NO_LIGHT_SHIPS"
	if _fleet_embarked():
		return "AUG_NAVAL_MISSION_EMBARKED"
	return ""


func _toggle_mission_menu() -> void:
	if _mission_button != null and _mission_button.disabled:
		return
	if _mission_view != null:
		if _mission_view.is_open():
			_mission_view.close()
		else:
			_mission_view.open(_fleet)
			if _subunit_list != null:
				_subunit_list.hide()
		return
	if _mission_menu == null:
		return
	if _mission_menu.visible:
		_mission_menu.hide()
		_mission_menu_pending = false
		set_process(false)
		return
	var data: Variant = GameSession.session.get_fleet_trade_mission_quote(int(_fleet.get("id", 0)))
	_fill_mission_menu(data)
	_mission_menu.position = _mission_menu_position()
	_mission_menu.popup()
	var loading := data is Dictionary and bool(data.get("loading", false))
	_mission_menu_pending = loading
	_mission_poll_elapsed = 0.0
	set_process(loading)


func _fill_mission_menu(data: Variant) -> void:
	if _mission_menu == null:
		return
	_mission_menu.clear()
	var has_mission := not _mission_info.is_empty()
	if has_mission:
		_mission_menu.add_item(tr("AUG_NAVAL_MISSION_CANCEL"))
		_mission_menu.set_item_metadata(0, "")
		_mission_menu.add_separator()
	if data is Dictionary and bool(data.get("loading", false)):
		var loading_index := _mission_menu.item_count
		_mission_menu.add_item(tr("AUG_NAVAL_MISSION_LOADING"))
		_mission_menu.set_item_disabled(loading_index, true)
		return
	var nodes_added := 0
	if _fleet_can_start_mission():
		if data is Dictionary:
			for node: Dictionary in data.get("nodes", []):
				var name := str(node.get("name", node.get("node_id", "")))
				var label := "%s  %s (%s)" % [name, str(node.get("income_text", "")), str(node.get("share_text", ""))]
				_mission_menu.add_item(label)
				var index := _mission_menu.item_count - 1
				_mission_menu.set_item_metadata(index, str(node.get("node_id", "")))
				nodes_added += 1
	else:
		var reason := _fleet_mission_block_reason()
		if not reason.is_empty():
			var reason_index := _mission_menu.item_count
			_mission_menu.add_item(tr(reason))
			_mission_menu.set_item_disabled(reason_index, true)
			nodes_added += 1
	if _mission_menu.item_count == 0:
		_mission_menu.add_item(tr("AUG_NAVAL_MISSION_NO_NODES"))
		_mission_menu.set_item_metadata(0, "")
		_mission_menu.set_item_disabled(0, true)
	elif nodes_added == 0 and _fleet_can_start_mission():
		var empty_index := _mission_menu.item_count
		_mission_menu.add_item(tr("AUG_NAVAL_MISSION_NO_NODES"))
		_mission_menu.set_item_metadata(empty_index, "")
		_mission_menu.set_item_disabled(empty_index, true)


func _mission_menu_position() -> Vector2i:
	if _mission_button == null:
		return Vector2i.ZERO
	return Vector2i(_mission_button.global_position + Vector2(_mission_button.size.x, 0))


func _process(delta: float) -> void:
	if _mission_view != null or _mission_menu == null or not _mission_menu.visible:
		_mission_menu_pending = false
		set_process(false)
		return
	if not _mission_menu_pending:
		set_process(false)
		return
	_mission_poll_elapsed += delta
	if _mission_poll_elapsed < 0.2:
		return
	_mission_poll_elapsed = 0.0
	var data: Variant = GameSession.session.get_fleet_trade_mission_quote(int(_fleet.get("id", 0)))
	if data is Dictionary and not bool(data.get("loading", false)):
		_mission_menu_pending = false
		set_process(false)
		_fill_mission_menu(data)
		_mission_menu.reset_size()
		_mission_menu.position = _mission_menu_position()


func _choose_mission_node(index: int) -> void:
	var node_id := str(_mission_menu.get_item_metadata(index))
	if node_id.is_empty():
		if not _mission_info.is_empty():
			await _fallback_mission_command("cancel_fleet_mission", {"fleet_id": int(_fleet.id)})
		return
	await _fallback_mission_command("assign_fleet_protect_trade", {"fleet_id": int(_fleet.id), "node_id": node_id})


func _fallback_mission_command(kind: String, args: Dictionary) -> void:
	var result := await GameSession.dispatch_command(kind, args)
	if bool(result.get("ok", false)):
		_present_latest()
	else:
		command_failed.emit(str(result.get("message", "")))

func _present_card(load: String, units: PackedStringArray) -> void:
	var view := _ui.view
	view.set_text_in_any(_card, ["unitstrength_ship"], str(_fleet.ships.size()))
	var naval := view.get_control_in(_card, "naval_units")
	var slot_titles := ["BIGSHIP", "SMALLSHIP", "GALLEY", "TRANSPORT"]
	if naval != null:
		for index in NAVY_SLOTS.size():
			view.set_text_in_any(naval, ["unit%d_count" % (index + 1)],
				str(_fleet.counts[KINDS.find(NAVY_SLOTS[index])]))
			var slot := view.get_control_in(naval, "unit%d_type" % (index + 1)) as BaseButton
			if slot != null:
				slot.mouse_filter = Control.MOUSE_FILTER_PASS
				GameSession.ui_tooltip_manager.set_text_tooltip(slot,
					GameSession.assets.localise_eu4(slot_titles[index]))
	var embarked := view.get_control_in(_card, "embarked_unit")
	embarked.visible = _fleet.capacity > 0 or _fleet.loaded > 0
	var tip := ""
	if embarked.visible:
		view.set_text_in_any(embarked, ["regiment_count"], str(_fleet.loaded))
		view.set_text_in_any(embarked, ["free_count"], str(maxi(0, _fleet.capacity - _fleet.loaded)))
		embarked.mouse_filter = Control.MOUSE_FILTER_PASS
		var lines := PackedStringArray([load])
		lines.append_array(units)
		var original := _embarked_tooltip()
		if not original.is_empty():
			lines.append(original)
		tip = "\n".join(lines)
		GameSession.ui_tooltip_manager.set_text_tooltip(embarked, tip)
	if _cargo_button != null:
		_cargo_button.disabled = _land_button.disabled
		GameSession.ui_tooltip_manager.set_text_tooltip(_cargo_button, tip)
	if _cargo_button2 != null:
		_cargo_button2.disabled = _fleet.cargo.is_empty() or _land_button.disabled
		GameSession.ui_tooltip_manager.set_text_tooltip(_cargo_button2, tip)


func _embarked_tooltip() -> String:
	var loaded := int(_fleet.get("loaded", 0))
	var free := maxi(0, int(_fleet.get("capacity", 0)) - loaded)
	var units := str(_fleet.get("cargo", []).size())
	var first := GameSession.assets.localise_eu4("EMBARKED_UNITS") \
		.replace("$REGIMENTS$", str(loaded)).replace("$UNITS$", units)
	var second := GameSession.assets.localise_eu4("EMBARKED_UNITS_FREE_SLOTS") \
		.replace("$VAL|Y$", str(free))
	var lines := PackedStringArray()
	if not first.is_empty() and not first.begins_with("EMBARKED_UNITS"):
		lines.append(first)
	if not second.is_empty() and not second.begins_with("EMBARKED_UNITS"):
		lines.append(second)
	return "\n".join(lines)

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


func _present_admiral() -> void:
	if _admiral_button == null or not GameSession.is_started():
		return
	var data: Dictionary = GameSession.session.get_leader_roster(_presented_id)
	_admiral_button.disabled = data.is_empty()
	var caption: String = GameText.label("NO_LEADER")
	var effects: String = ""
	for row: Dictionary in data.get("leaders", []):
		if row.id == data.current:
			caption = str(row.label)
			effects = str(row.effects)
			break
	_admiral_button.tooltip_text = caption + "\n" + effects
	if _fallback != null:
		(_admiral_button as Button).text = caption
	else:
		_ui.view.set_text_in_any(_card, ["unitleader"], caption)


func _show_admirals() -> void:
	var data: Dictionary = GameSession.session.get_leader_roster(_presented_id)
	if data.is_empty():
		return
	_admiral_menu.clear()
	_admiral_menu.add_item(GameText.label("RECRUIT_ADMIRAL") + "  (%d DIP)" % int(data.cost))
	_admiral_menu.set_item_disabled(0, not data.can_recruit)
	_admiral_menu.add_item(GameText.label("NO_LEADER"))
	_admiral_menu.set_item_disabled(1, not data.can_detach or data.current == 0)
	_admiral_menu.add_item(GameText.label("DISMISS_LEADER"))
	_admiral_menu.set_item_disabled(2, not data.can_detach or data.current == 0)
	_admiral_menu.set_item_metadata(2, data.current)
	for row: Dictionary in data.leaders:
		var index: int = _admiral_menu.item_count
		_admiral_menu.add_item("%s  %s" % [row.label, row.effects])
		_admiral_menu.set_item_metadata(index, row.id)
		_admiral_menu.set_item_disabled(index, not row.available or row.id == data.current)
	_admiral_menu.position = Vector2i(_admiral_button.get_screen_position())
	_admiral_menu.popup()


func _choose_admiral(index: int) -> void:
	var args: Dictionary = {"fleet_id": _presented_id}
	if index >= 2:
		args["admiral_id"] = _admiral_menu.get_item_metadata(index)
	if index == 0:
		await _fallback_mission_command("recruit_admiral", {})
	elif index == 2:
		await _fallback_mission_command("dismiss_admiral", {"admiral_id": args.admiral_id})
	else:
		await _fallback_mission_command("assign_admiral", args)
