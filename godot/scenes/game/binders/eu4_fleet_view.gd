# SPDX-License-Identifier: GPL-3.0-only
extends Control

const FORCE_DOMAINS := AugustusSession.DIRTY_LEADERS | AugustusSession.DIRTY_BLOCKADES

signal close_requested
signal fleet_requested(id: int, after_order: bool)
signal split_requested
signal focus_requested(id: int)
signal command_failed(message: String)
signal landing_changed(active: bool)

const KINDS := ["light", "heavy", "galley", "transport"]
const ICONS := [5, 4, 6, 7]
const NAVY_SLOTS := ["heavy", "light", "galley", "transport"]
const SHIP_CLASSES := ["BIGSHIP", "SMALLSHIP", "GALLEY", "TRANSPORT"]
const STOCK_ACTIONS := {
	"allow_attach": "TOOLTIP_TOGGLE_ALLOW_ATTACH_NAVY", "toggle_foreign_armies_button": "ALLOW_FOREIGN_ARMIES_TITLE",
	"home_at_war": "GO_HOME_AT_WAR", "detach_obsolete_ships": "DETACH_OBSOLETE_SHIPS",
	"enable_autotransport_button": "MOVE_AUTO_TRANSPORT_TITLE", "upgrade_fleet_button": "UPGRADE_SHIPS",
	"mothball_button": "MOTHBALL_TITLE", "enable_patrol_button": "START_PATROL_MISSION_TOOLTIP",
	"evade_button": "START_EVADE_MISSION", "raidslaves_button": "SLAVE_RAID",
}
const ROWS := preload("res://scenes/game/binders/eu4_army_rows.gd")
const ArmyView := preload("res://scenes/game/binders/eu4_army_view.gd")
const REORG := preload("res://scenes/game/binders/eu4_fleet_reorganization.gd")
const NavalMission := preload("res://scenes/game/binders/eu4_naval_mission_view.gd")
const WindowMotion := preload("res://ui/runtime/ui_window_motion.gd")
const Progress := preload("res://ui/runtime/ui_progress.gd")
const StockDialog := preload("res://scenes/save/stock_dialog.gd")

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
var _previous_button: BaseButton
var _split_half_button: BaseButton
var _leader_button: BaseButton
var _split_key := KEY_S
var _morale: TextureProgressBar
var _land_button: BaseButton
var _embark_button: BaseButton
var _landing := 0:
	set(value):
		if _landing != value:
			_landing = value
			landing_changed.emit(value > 0)
var _admiral_menu: PopupMenu
var _fleet: Dictionary
var _others: Array[int] = []
var _selected_fleets := PackedInt64Array()
var _naming_country := ""
var _fleet_names := PackedStringArray()
var _ship_names := PackedStringArray()
var _fleet_name_slots := {}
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
var _mission_watch := 0

func setup(directory: String) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	hide()
	_cargo_menu = PopupMenu.new()
	add_child(_cargo_menu)
	_cargo_menu.index_pressed.connect(_choose_cargo)
	_mission_menu = PopupMenu.new()
	add_child(_mission_menu)
	_mission_menu.index_pressed.connect(_choose_mission_node)
	_mission_menu.popup_hide.connect(_stop_mission_watch)
	visibility_changed.connect(func() -> void:
		if not is_visible_in_tree(): _mission_menu.hide())
	if not _open_original(directory):
		_open_fallback()
	for button: BaseButton in [_split_half_button, _merge_button, _embark_button, _cycle_button, _previous_button]:
		if button != null and button.get_meta("eu4_clicksound", "click") == "click":
			button.set_meta("eu4_clicksound", "")
	_admiral_menu = PopupMenu.new()
	add_child(_admiral_menu)
	_admiral_menu.index_pressed.connect(_choose_admiral)
	if _mission_view != null:
		_mission_view.mission_changed.connect(_present_latest)
	_reorg = REORG.new()
	add_child(_reorg)
	_reorg.setup(directory)
	_reorg.failed.connect(command_failed.emit)
	_reorg.committed.connect(func(id: int) -> void:
		if id > 0: fleet_requested.emit(id, true))


func _open_fallback() -> void:
	var panel := PanelContainer.new()
	add_child(panel)
	_fallback = VBoxContainer.new()
	panel.add_child(_fallback)
	_title = Label.new()
	_fallback.add_child(_title)
	_split_button = _fallback_button(GameText.label("REORGANIZE_UNITS"), _open_reorg)
	_split_half_button = _fallback_button(GameText.label("UNIT_SPLIT_HALF"), _split_half)
	_leader_button = _fallback_button(GameText.label("SELECT_LEADER"), _show_admirals)
	_merge_button = _fallback_button(tr("AUG_MERGE_FLEETS"), _merge)
	_cycle_button = _fallback_button(tr("AUG_NEXT_FLEET"), _cycle)
	_fallback_button(GameText.label("GOTO"), _focus)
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
	if card.is_empty() or slot.is_empty():
		return false
	panel.children = panel.children.filter(func(child: Dictionary) -> bool:
		return STOCK_ACTIONS.has(child.name) or child.name in ["naval_mission_window_position", "regiment_bg", "next_unit_button", "prev_unit_button", "reorganize_units_button", "subunitlist", "nu_top_slots_bg", "mission_desc", "mission_icon", "select_mission_button", "mission_settings_button", "load_capacity", "ship_load_capacity_bg", "detach_unit_button", "attach_unit_button"] \
			or child.name.begins_with("nu_unit_type_") or child.name.begins_with("nu_build_unit_"))
	header.children = header.children.filter(func(child: Dictionary) -> bool:
		return child.name in ["unitlist", "multiselect_bg", "desc", "mergebutton", "deselect_all", "reorganizebutton"])
	var row: Dictionary = sub.document.templates.subunit_entry.duplicate(true)
	row.children = row.children.filter(func(child: Dictionary) -> bool:
		return child.name in ["band_regiment", "icon_type", "subunit_name", "subunit_type", "subunit_amount"])
	var ship_name := _child(row, "subunit_name")
	if not ship_name.is_empty():
		ship_name.kind = "text"
	document.roots = [panel, header]
	# The single card uses the declared list origin; the cargo badge can extend past the list.
	slot.kind = "container"
	ROWS.park_at_slot(card)
	document.templates = {"ship": row, "fleet_card": card}
	document.coordinate_space = "baseline_1080"
	GameSession.ui_font_cache.use_directory(directory)
	_ui = UiRuntime.new()
	_ui.responsive = true
	add_child(_ui)
	_ui.open_spec(document, GameSession.ui_font_cache)
	_panel = _ui.view.get_control("single_unitpanel")
	_header = _ui.view.get_control("multi_unitpanel")
	_card = _ui.view.mount_template("fleet_card", "unitlist", _header)
	var art := _ui.view.get_control_in(_card, "unitpanel_bg_pc") as TextureRect
	if art == null or art.texture == null:
		_ui.free()
		_ui = null
		_panel = null
		_header = null
		_card = null
		return false
	art.mouse_filter = Control.MOUSE_FILTER_STOP
	for icon: BaseButton in _card.find_children("*", "BaseButton", true, false):
		icon.focus_mode = Control.FOCUS_NONE
	_cargo_button = _ui.view.get_control_in(_card, "button_embarked") as Button
	_cargo_button2 = _ui.view.get_control_in(_card, "button_embarked2") as Button
	for button in [_cargo_button, _cargo_button2]:
		if button != null: button.pressed.connect(_land)
	var locate := _ui.view.get_control_in(_card, "select_army_button") as Button
	if locate != null:
		locate.text = GameText.label("GOTO")
		locate.pressed.connect(_focus)
	var destination := _ui.view.get_control_in(_card, "unit_destination") as TextureRect
	if destination != null and destination.has_meta("eu4_sprite_sheet"):
		# The declaration previews the red arrow; frame 3 is active movement.
		_ui.view.set_control_frame(destination, 3)
	_ui.view.bind_button_in_any(_card, ["remove_unit_from_selection_button"], close_requested.emit)
	_split_half_button = _ui.view.get_control_in(_card, "newunitbutton02") as BaseButton
	if _split_half_button != null:
		_split_half_button.tooltip_text = GameText.label("UNIT_SPLIT_HALF")
		_split_half_button.pressed.connect(_split_half)
		var key := OS.find_keycode_from_string(str(_split_half_button.get_meta("eu4_shortcut", "")))
		if key != KEY_NONE:
			_split_key = key
	var meter := _ui.view.get_control_in(_card, "unit_morale") as TextureRect
	_morale = Progress.attach(meter, _ui.font_cache)
	if _morale != null:
		_morale.max_value = 1.0
		_morale.step = 0.0
		_morale.fill_mode = TextureProgressBar.FILL_BOTTOM_TO_TOP
		meter.mouse_filter = Control.MOUSE_FILTER_PASS
	for name: String in STOCK_ACTIONS:
		_disable_stock_action(_ui.view.get_control(name) as BaseButton, STOCK_ACTIONS[name])
	_leader_button = _ui.view.get_control_in(_card, "leader_button") as BaseButton
	if _leader_button != null:
		_leader_button.pressed.connect(_show_admirals)
	var card_actions := {"disbandbutton": "DISBAND_UNIT", "detach_blockade_button": "UNIT_DETACH_BLOCKADE",
		"detach_damaged_button": "UNIT_DETACH_DAMAGED"}
	for name: String in card_actions:
		_disable_stock_action(_ui.view.get_control_in(_card, name) as BaseButton, card_actions[name])
	_panel.hide()
	_header.hide()
	for name in ["regiment_bg", "multiselect_bg"]:
		var background := _ui.view.get_control(name)
		if background != null: background.mouse_filter = Control.MOUSE_FILTER_STOP
	_ui.view.bind_button("reorganize_units_button", _open_reorg)
	_ui.view.bind_button("reorganizebutton", _open_reorg)
	_ui.view.bind_button("mergebutton", _merge)
	_ui.view.bind_button("next_unit_button", _cycle)
	_ui.view.bind_button("prev_unit_button", _cycle.bind(-1))
	_ui.view.bind_button("deselect_all", close_requested.emit)
	var close := _ui.view.get_control("deselect_all") as BaseButton
	if close != null: close.set_meta("eu4_clicksound", "close_window")
	_split_button = _ui.view.get_control("reorganize_units_button") as BaseButton
	_merge_button = _ui.view.get_control("mergebutton") as BaseButton
	_cycle_button = _ui.view.get_control("next_unit_button") as BaseButton
	_previous_button = _ui.view.get_control("prev_unit_button") as BaseButton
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
		var strip := _child(panel, slot_name)
		if not strip.is_empty() and strip.style.frame == null:
			_ui.view.set_sprite_frame(slot_name, frame)
		_disable_stock_action(_ui.view.get_control("nu_build_unit_%d_button" % (index + 1)) as BaseButton, "TIP_CONSTR_NAVY")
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


func _disable_stock_action(button: BaseButton, key: String) -> void:
	if button == null:
		return
	button.disabled = true
	button.material = GameSession.ui_feedback.disabled_material()
	button.tooltip_text = tr("AUG_UNIT_ACTION_UNAVAILABLE").format({"action": GameText.label(key)})

func _naval_card(directory: String) -> Dictionary:
	var loaded := GameSession.assets.load_ui_document(directory, "interface/unitpanel_card.gui")
	if not loaded.ok or not loaded.document.templates.has("unitpanel"):
		return {}
	var card: Dictionary = loaded.document.templates.unitpanel.duplicate(true)
	var actual := _child(card, "actual")
	if actual.is_empty():
		return {}
	var parts := ["unitpanel_bg_pc", "embarked_unit", "naval_units", "navy_seperate", "unitstrength_ship",
		"unitname", "unitlocation", "unit_destination", "unit_morale_bar_bg", "unit_morale", "unit_morale_frame",
		"unitleader", "leader_button", "no_leader_glow_button", "unit_shattered_retreat_icon", "select_army_button",
		"disbandbutton", "newunitbutton02", "detach_blockade_button", "detach_damaged_button", "remove_unit_from_selection_button"]
	actual.children = actual.children.filter(func(child: Dictionary) -> bool: return child.name in parts)
	var name := _child(actual, "unitname")
	if not name.is_empty():
		name.kind = "text"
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

func present(id: int, fleets: Dictionary, selected_fleets: PackedInt64Array = PackedInt64Array()) -> void:
	_selected_fleets = selected_fleets
	if _fleet.get("id", 0) != id or selected_fleets.size() > 1: _landing = 0
	if _presented_id != id:
		_presented_id = id
		_cargo_menu.hide()
		_mission_menu.hide()
		_admiral_menu.hide()
		if _mission_view != null and _mission_view.is_open():
			_mission_view.close(true)
	_fleet = fleets.get(id, {})
	_reorg.refresh(_fleet)
	_others.clear()
	if _fleet.is_empty():
		_mission_menu.hide()
		if _panel != null: UiRuntime.set_window_shown(_panel, false)
		if _header != null: UiRuntime.set_window_shown(_header, false)
		if _fallback != null: hide()
		if _mission_view != null and _mission_view.is_open():
			_mission_view.close(true)
		return
	show()
	_refresh_names(fleets)
	for key: int in fleets:
		if key != id and fleets[key].province == _fleet.province:
			_others.append(key)
	_others.sort()
	var stationary := not _fleet.has("next")
	var can_regroup: bool = stationary and not _fleet.engaged and not _fleet.retreating
	var can_merge := can_regroup and _merge_target(fleets) > 0
	var leader := str(_fleet.get("admiral_name", ""))
	if leader.is_empty() and _fleet.get("explorer", false):
		leader = GameText.label("EXPLORER")
	if _leader_button != null:
		var roster: Dictionary = GameSession.session.get_leader_roster(id) if GameSession.is_started() else {}
		_leader_button.disabled = roster.is_empty() and not _fleet.has("explorer_cost")
		var effects := ""
		for row: Dictionary in roster.get("leaders", []):
			if row.id == roster.current:
				if leader.is_empty():
					leader = str(row.label)
				effects = str(row.effects)
				break
		var tip := leader
		if _fleet.has("admiral_stats"):
			var role := GameText.label("EXPLORER" if _fleet.explorer else "ADMIRAL")
			tip = role + " · " + leader + "\n" + ArmyView.leader_stats(_fleet.admiral_stats, true)
		elif leader.is_empty():
			tip = GameText.label("SELECT_LEADER")
			if _fleet.has("explorer_cost"): tip += "\n" + _explorer_price()
		GameSession.ui_tooltip_manager.set_text_tooltip(_leader_button, tip, effects)
	if _split_button != null: _split_button.disabled = not can_regroup or _fleet.ships.size() < 2
	if _merge_button != null: _merge_button.disabled = not can_merge
	if _cycle_button != null: _cycle_button.disabled = _others.is_empty()
	if _previous_button != null: _previous_button.disabled = _others.is_empty()
	if _split_half_button != null:
		_split_half_button.disabled = true
		for selected_id in _selected_fleets:
			if _can_split(fleets.get(selected_id, {})):
				_split_half_button.disabled = false
				break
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
		if _fleet.capacity == 0:
			_embark_button.tooltip_text = GameText.label("AUTO_TRANSPORT_NO_COG")
		if _ui != null: _embark_button.visible = _fleet.cargo.is_empty()
	var name := _fleet_name()
	var load := tr("AUG_FLEET_LOAD").format({"loaded": _fleet.loaded, "capacity": _fleet.capacity})
	var position_text: String = "%s → %s" % [_fleet.location, _fleet.destination] if not stationary else _fleet.location
	if _fleet.engaged: position_text += " · " + GameText.label("NAVAL_BATTLE")
	if _fleet.retreating: position_text += " · " + tr("AUG_FLEET_RETREATING")
	if _landing > 0: position_text += " · " + tr("AUG_DISEMBARK_ARMY_TARGET").format({"army": _landing})
	if _ui != null:
		UiRuntime.set_window_shown(_panel, true)
		UiRuntime.set_window_shown(_header, true)
		var count := maxi(1, _selected_fleets.size())
		_ui.view.set_text("desc", tr("AUG_ARMY_COUNT").format({"count": count, "unit": GameText.label("NAVIES")}))
		var reorg := _ui.view.get_control("reorganizebutton") as BaseButton
		if reorg != null: reorg.disabled = not can_regroup or _fleet.ships.size() < 2
		_present_mission(position_text)
		_ui.view.set_text("load_capacity", GameText.label("LOAD_CAPACITY_LABEL").replace("$NUM$", str(_fleet.capacity)))
		var units := PackedStringArray()
		for army: Dictionary in _fleet.cargo:
			units.append(_cargo_label(army))
		var capacity_label := _ui.view.get_control("load_capacity")
		if capacity_label != null:
			capacity_label.mouse_filter = Control.MOUSE_FILTER_PASS
			var capacity_tip := PackedStringArray([load])
			capacity_tip.append_array(units)
			capacity_label.tooltip_text = "\n".join(capacity_tip)
		if _card != null:
			_present_card(name, position_text, load, units, leader)
		for index in 4:
			_ui.view.set_text("nu_unit_type_%d_count" % (index + 1), str(_fleet.counts[KINDS.find(NAVY_SLOTS[index])]))
	else:
		_present_mission(position_text, false)
		var mission_text := position_text
		if not _mission_info.is_empty():
			mission_text += "\n" + str(_mission_info.get("desc", ""))
		_title.text = name + " · " + load + "\n" + mission_text
		if not leader.is_empty():
			_title.text += "\n" + leader
	var ships: Array[Dictionary] = []
	for kind: String in NAVY_SLOTS:
		for ship: Dictionary in _fleet.ships:
			if ship.kind == kind: ships.append(ship)
	if _ui != null:
		if _ui.view.has_control("subunitlist"):
			_ui.view.bind_keyed_list("subunitlist", "ship", ships, "id", _bind_ship)
			if _mission_view != null and _mission_view.is_open() and _subunit_list != null:
				_subunit_list.hide()
	else:
		while _labels.size() < ships.size():
			var label := Label.new()
			_list.add_child(label)
			_labels.append(label)
		for index in _labels.size():
			var label := _labels[index]
			label.visible = index < ships.size()
			if label.visible:
				var ship := ships[index]
				label.text = "%s · %s · %s" % [_ship_name(ship), ship.name, _ship_strength(ship)]
				label.tooltip_text = _ship_condition(ship)


func _present_mission(position_text: String, original := true) -> void:
	var mission: Variant = _fleet.get("mission")
	_mission_info = mission if mission is Dictionary else {}
	var active := not _mission_info.is_empty()
	var has_light := NavalMission.fleet_has_light(_fleet)
	var embarked := NavalMission.fleet_embarked(_fleet)
	var can_start := NavalMission.fleet_can_start(_fleet)
	var can_cancel := active and NavalMission.fleet_can_order(_fleet)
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


func _fleet_mission_block_reason(fleet: Dictionary) -> String:
	if not NavalMission.fleet_has_light(fleet):
		return "AUG_FLEET_HAS_NO_LIGHT_SHIPS"
	if NavalMission.fleet_embarked(fleet):
		return "AUG_NAVAL_MISSION_EMBARKED"
	return ""


func _toggle_mission_menu() -> void:
	if not is_visible_in_tree():
		return
	if _mission_view != null:
		if _mission_view.is_open():
			_mission_view.close()
		elif _mission_button != null and not _mission_button.disabled:
			_mission_view.open(_fleet)
			if _mission_view.is_open() and _subunit_list != null:
				_subunit_list.hide()
		return
	if _mission_menu.visible:
		_mission_menu.hide()
		return
	_present_latest()
	if _fleet.is_empty() or _mission_button.disabled:
		return
	_mission_watch = GameSession.ui_refresh.register(self, [self], _mission_changed, _refresh_mission_menu)
	_mission_menu.popup()


func _mission_quote() -> Dictionary:
	if not is_visible_in_tree() or not NavalMission.fleet_can_start(_fleet):
		return {}
	return GameSession.session.get_fleet_trade_mission_quote(int(_fleet.id))


func _mission_changed(change: Dictionary) -> bool:
	return (int(change.get("domains", 0)) & NavalMission.DIRTY) != 0


func _stop_mission_watch() -> void:
	GameSession.ui_refresh.remove(_mission_watch)
	_mission_watch = 0


func _refresh_mission_menu(_change: Dictionary) -> void:
	if _mission_watch != 0:
		_present_latest()
		if not _mission_menu.visible:
			return
	var data := _mission_quote()
	_fill_mission_menu(data)
	_mission_menu.reset_size()
	_mission_menu.position = _mission_menu_position()


func _fill_mission_menu(data: Dictionary) -> void:
	_mission_menu.clear()
	var has_mission := not _mission_info.is_empty()
	if has_mission:
		_mission_menu.add_item(tr("AUG_NAVAL_MISSION_CANCEL"))
		_mission_menu.set_item_metadata(0, "")
		_mission_menu.set_item_disabled(0, not NavalMission.fleet_can_order(_fleet))
		_mission_menu.add_separator()
	if bool(data.get("loading", false)):
		var loading_index := _mission_menu.item_count
		_mission_menu.add_item(tr("AUG_NAVAL_MISSION_LOADING"))
		_mission_menu.set_item_disabled(loading_index, true)
		return
	var nodes_added := 0
	var can_start := NavalMission.fleet_can_start(_fleet)
	if can_start:
		for node: Dictionary in data.get("nodes", []):
			var name := str(node.get("name", node.get("node_id", "")))
			var label := "%s  %s (%s)" % [name, str(node.get("income_text", "")), str(node.get("share_text", ""))]
			_mission_menu.add_item(label)
			var index := _mission_menu.item_count - 1
			_mission_menu.set_item_metadata(index, str(node.get("node_id", "")))
			nodes_added += 1
	else:
		var reason := _fleet_mission_block_reason(_fleet)
		if not reason.is_empty():
			var reason_index := _mission_menu.item_count
			_mission_menu.add_item(tr(reason))
			_mission_menu.set_item_disabled(reason_index, true)
			nodes_added += 1
	if _mission_menu.item_count == 0:
		_mission_menu.add_item(tr("AUG_NAVAL_MISSION_NO_NODES"))
		_mission_menu.set_item_metadata(0, "")
		_mission_menu.set_item_disabled(0, true)
	elif nodes_added == 0 and can_start:
		var empty_index := _mission_menu.item_count
		_mission_menu.add_item(tr("AUG_NAVAL_MISSION_NO_NODES"))
		_mission_menu.set_item_metadata(empty_index, "")
		_mission_menu.set_item_disabled(empty_index, true)


func _mission_menu_position() -> Vector2i:
	if _mission_button == null:
		return Vector2i.ZERO
	return Vector2i(_mission_button.global_position + Vector2(_mission_button.size.x, 0))


func _choose_mission_node(index: int) -> void:
	var node_id := str(_mission_menu.get_item_metadata(index))
	if node_id.is_empty():
		if not _mission_info.is_empty() and NavalMission.fleet_can_order(_fleet):
			await _dispatch_and_present("cancel_fleet_mission", {"fleet_id": int(_fleet.id)})
		return
	if NavalMission.fleet_can_start(_fleet):
		await _dispatch_and_present("assign_fleet_protect_trade", {"fleet_id": int(_fleet.id), "node_id": node_id})


func _explorer_price() -> String:
	return GameSession.assets.localise_eu4("RECRUIT_EXPLORER_IRO").replace("$COST$", str(_fleet.explorer_cost))


func _recruit_explorer() -> void:
	if not _fleet.has("explorer_cost"): return
	var title := GameText.label("RECRUIT_EXPLORER")
	var apply := _dispatch_and_present.bind("recruit_fleet_explorer", {"fleet_id": _fleet.id})
	if StockDialog.open(self, title, _explorer_price(), apply) != null: return
	var dialog := ConfirmationDialog.new()
	dialog.title = title
	dialog.dialog_text = GameText.label("RECRUIT_EXPLORER_IRO").replace("$COST$",str(_fleet.explorer_cost)).replace("£dip",GameText.label("DIP"))
	dialog.confirmed.connect(apply)
	dialog.visibility_changed.connect(func() -> void:
		if not dialog.visible: dialog.queue_free())
	add_child(dialog)
	dialog.popup_centered()


func _dispatch_and_present(kind: String, args: Dictionary) -> void:
	var result := await GameSession.dispatch_command(kind, args)
	if bool(result.get("ok", false)):
		if kind == "recruit_fleet_explorer":
			GameSession.ui_feedback.play_cue("hire_explorer")
		_present_latest()
	else:
		command_failed.emit(str(result.get("message", "")))

func _present_card(name: String, position_text: String, load: String, units: PackedStringArray, leader: String) -> void:
	var view := _ui.view
	view.set_text_in_any(_card, ["unitname"], name)
	view.set_text_in_any(_card, ["unitlocation"], _fleet.location)
	view.set_text_in_any(_card, ["unitleader"], GameText.label("NO_LEADER") if leader.is_empty() else leader)
	for entry: Array in [["no_leader_glow_button", leader.is_empty()], ["unit_destination", _fleet.has("next")],
		["unit_shattered_retreat_icon", _fleet.retreating]]:
		var icon := view.get_control_in(_card, entry[0])
		if icon != null: icon.visible = entry[1]
	var location := view.get_control_in(_card, "unitlocation")
	if location != null:
		location.mouse_filter = Control.MOUSE_FILTER_PASS
		location.tooltip_text = position_text
	if _morale != null:
		_morale.value = float(_fleet.get("morale_ratio", 0.0))
		(_morale.get_parent() as Control).tooltip_text = "%s: %.1f%%" % [GameText.label("MORALE"), _morale.value * 100.0]
	view.set_text_in_any(_card, ["unitstrength_ship"], str(_fleet.ships.size()))
	var naval := view.get_control_in(_card, "naval_units")
	if naval != null:
		for index in NAVY_SLOTS.size():
			view.set_text_in_any(naval, ["unit%d_count" % (index + 1)],
				str(_fleet.counts[KINDS.find(NAVY_SLOTS[index])]))
			var slot := view.get_control_in(naval, "unit%d_type" % (index + 1)) as BaseButton
			if slot != null:
				slot.mouse_filter = Control.MOUSE_FILTER_PASS
				GameSession.ui_tooltip_manager.set_text_tooltip(slot,
					GameSession.assets.localise_eu4(SHIP_CLASSES[index]))
	var embarked := view.get_control_in(_card, "embarked_unit")
	if embarked == null:
		return
	embarked.visible = not _fleet.cargo.is_empty()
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
		_cargo_button.disabled = _land_button == null or _land_button.disabled
		GameSession.ui_tooltip_manager.set_text_tooltip(_cargo_button, tip)
	if _cargo_button2 != null:
		_cargo_button2.disabled = _land_button == null or _land_button.disabled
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
	if is_new:
		row.custom_minimum_size.y = row.size.y
		row.mouse_filter = Control.MOUSE_FILTER_PASS
		var ship_name := _ui.view.get_control_in(row, "subunit_name") as RichTextLabel
		if ship_name != null: ship_name.autowrap_mode = TextServer.AUTOWRAP_OFF
	_ui.view.set_text_in_any(row, ["subunit_name"], _ship_name(ship))
	_ui.view.set_text_in_any(row, ["subunit_type"], ship.name if not _ship_names.is_empty() else _ship_class(ship.kind))
	_ui.view.set_text_in_any(row, ["subunit_amount"], _ship_strength(ship))
	row.tooltip_text = _ship_condition(ship)
	var icon := _ui.view.get_control_in(row, "icon_type") as TextureRect
	if icon != null:
		icon.texture = _ui.font_cache.inline_icon(str(icon.get_meta("eu4_sprite", "")), ICONS[KINDS.find(ship.kind)])

func _merge_target(fleets: Dictionary) -> int:
	for id in _others:
		if not _selected_fleets.is_empty() and not id in _selected_fleets: continue
		if fleets.has(id) and not fleets[id].has("next") and not fleets[id].engaged and not fleets[id].retreating: return id
	return 0


func _ship_class(kind: String) -> String:
	return GameText.label(SHIP_CLASSES[NAVY_SLOTS.find(kind)])


func _refresh_names(fleets: Dictionary) -> void:
	var country := GameSession.get_player_country()
	if _naming_country != country:
		_naming_country = country
		_fleet_name_slots.clear()
		var names := GameSession.backend.get_player_outliner_names()
		_fleet_names = names.get("fleet_names", PackedStringArray())
		_ship_names = names.get("ship_names", PackedStringArray())
	for id: int in fleets:
		if not _fleet_name_slots.has(id):
			_fleet_name_slots[id] = _fleet_name_slots.size()


func _fleet_name() -> String:
	var slot: int = _fleet_name_slots[_fleet.id]
	if slot < _fleet_names.size():
		return _fleet_names[slot].replace("$PROVINCE$", _fleet.location)
	var number := slot + 1
	var template := GameText.label("NAVY_NAME")
	if template == "NAVY_NAME":
		return tr("AUG_FLEET_ID").format({"id": _fleet.id})
	var order := "TH"
	if (number % 100 < 11 or number % 100 > 13) and number % 10 <= 3:
		order = ["TH", "ST", "ND", "RD"][number % 10]
	return template.replace("$NUM$", str(number)).replace("$ORDER$", GameText.label(order))


func _ship_name(ship: Dictionary) -> String:
	var title: String = ship.name if _ship_names.is_empty() else _ship_names[(int(ship.id) - 1) % _ship_names.size()]
	return tr("AUG_FLAGSHIP_NAME").format({"name": title}) if ship.get("flagship", false) else title


func _ship_strength(ship: Dictionary) -> String:
	return "%d%%" % roundi(ship.hull / 10.0)


func _ship_condition(ship: Dictionary) -> String:
	return tr("AUG_SHIP_CONDITION").format({
		"hull": "%.1f%%" % (ship.hull / 10.0),
		"morale": GameText.label("MORALE"), "current": "%.1f%%" % (ship.morale / 10.0),
	})

func _cycle(direction := 1) -> void:
	if _others.is_empty():
		return
	var start := 0 if direction > 0 else _others.size() - 1
	for index in _others.size():
		var id := _others[start + index * direction]
		if (id - int(_fleet.id)) * direction > 0:
			fleet_requested.emit(id, false)
			return
	fleet_requested.emit(_others[start], false)


func _focus() -> void:
	if not _fleet.is_empty():
		focus_requested.emit(int(_fleet.id))


func _split_half() -> void:
	if _has_split_selection():
		split_requested.emit()


func try_split_shortcut(key: Key) -> bool:
	if key != _split_key or not _has_split_selection():
		return false
	_split_half()
	return true


func _has_split_selection() -> bool:
	return is_visible_in_tree() and not _selected_fleets.is_empty() and not _fleet.is_empty() \
		and not _reorg.visible and not _cargo_menu.visible and not _mission_menu.visible


static func _can_split(fleet: Dictionary) -> bool:
	return not fleet.is_empty() and fleet.get("stance", "own") == "own" \
		and not fleet.has("next") and not fleet.engaged and not fleet.retreating \
		and fleet.ships.size() > 1 and int(fleet.loaded) <= ((fleet.ships.size() + 1) >> 1)


func split_orders(fleets: Dictionary) -> Array[Dictionary]:
	var orders: Array[Dictionary] = []
	if not _has_split_selection():
		return orders
	for id in _selected_fleets:
		var fleet: Dictionary = fleets.get(id, {})
		if not _can_split(fleet):
			continue
		orders.append({"fleet_id": id, "ships": _split_ships(fleet)})
	return orders


@warning_ignore("integer_division")
static func _split_ships(fleet: Dictionary) -> PackedInt64Array:
	var count: int = fleet.ships.size()
	var target := mini((count + 1) >> 1, count - int(fleet.loaded))
	var ratio := target * 1000 / count
	var counts: PackedInt64Array = fleet.counts.duplicate()
	var quotas := PackedInt64Array()
	quotas.resize(counts.size())
	# 舰种按千分比配额拆分；母舰队保留运送已登舰部队所需的船位。
	counts[KINDS.find("transport")] -= int(fleet.loaded)
	var remaining := target
	for slot in counts.size():
		quotas[slot] = mini(counts[slot], int(fleet.counts[slot]) * ratio / 1000)
		remaining -= quotas[slot]
	for kind in NAVY_SLOTS:
		var slot := KINDS.find(kind)
		var extra := mini(counts[slot] - quotas[slot], remaining)
		quotas[slot] += extra
		remaining -= extra
	var ships := PackedInt64Array()
	for ship: Dictionary in fleet.ships:
		var slot := KINDS.find(ship.kind)
		if quotas[slot] > 0:
			ships.append(int(ship.id))
			quotas[slot] -= 1
	assert(ships.size() == target)
	return ships


func _open_reorg() -> void:
	if not _split_button.disabled:
		_reorg.begin(_fleet)


func close_reorganization() -> bool:
	return _reorg.dismiss()

func _embark() -> void:
	var result := await GameSession.dispatch_command("embark_army", {"army_id": _fleet.embark_army, "fleet_id": _fleet.id})
	if result.ok: GameSession.ui_feedback.play_cue("attach_transport")
	else: command_failed.emit(result.message)


func _land() -> void:
	if _land_button == null or _land_button.disabled:
		return
	if _landing > 0:
		_landing = 0
	elif _fleet.cargo.size() == 1:
		_choose_cargo(0)
		return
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
		var army: Dictionary = _fleet.cargo[index]
		if army.has("landing"):
			var result := await GameSession.dispatch_command("cancel_landing", {"fleet_id": _fleet.id, "army_id": army.id, "destination": army.landing})
			if not result.ok: command_failed.emit(result.message)
			return
		_landing = army.id
		_present_latest()


func _cargo_label(army: Dictionary) -> String:
	var label := tr("AUG_FLEET_CARGO").format({
		"army": army.get("name", tr("AUG_ARMY_ID").format({"id": army.id})),
		"regiments": army.regiments, "soldiers": army.strength,
	})
	if army.has("landing"):
		label += " · " + tr("AUG_LANDING_CANCEL").format({"port": army.destination_name, "date": army.ready})
	return label

func _present_latest() -> void:
	if _fleet.is_empty(): return
	var fleets := {}
	for fleet in GameSession.backend.get_fleets(): fleets[fleet.id] = fleet
	present(_fleet.id, fleets, _selected_fleets)


func landing_army(fleet: int) -> int:
	return _landing if _fleet.get("id", 0) == fleet else 0


func finish_landing(fleet: int) -> void:
	if _fleet.get("id", 0) == fleet: _landing = 0


func _merge() -> void:
	var fleets := {}
	for fleet in GameSession.backend.get_fleets(): fleets[fleet.id] = fleet
	var result := await GameSession.dispatch_command("merge_fleets", {"fleet_id": _fleet.id, "other": _merge_target(fleets)})
	if result.ok: GameSession.ui_feedback.play_cue("mergearmynavy")
	else: command_failed.emit(result.message)


func _show_admirals() -> void:
	var data: Dictionary = GameSession.session.get_leader_roster(_presented_id)
	if data.is_empty():
		_recruit_explorer()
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
	if _fleet.has("explorer_cost"):
		_admiral_menu.add_item(GameText.label("RECRUIT_EXPLORER") + "  (%d DIP)" % int(_fleet.explorer_cost))
		_admiral_menu.set_item_metadata(_admiral_menu.item_count - 1, "explorer")
	_admiral_menu.position = Vector2i(_leader_button.get_screen_position())
	_admiral_menu.popup()


func _choose_admiral(index: int) -> void:
	if _admiral_menu.get_item_metadata(index) is String:
		_recruit_explorer()
		return
	var args: Dictionary = {"fleet_id": _presented_id}
	if index >= 2:
		args["admiral_id"] = _admiral_menu.get_item_metadata(index)
	if index == 0:
		await _dispatch_and_present("recruit_admiral", {})
	elif index == 2:
		await _dispatch_and_present("dismiss_admiral", {"admiral_id": args.admiral_id})
	else:
		await _dispatch_and_present("assign_admiral", args)
