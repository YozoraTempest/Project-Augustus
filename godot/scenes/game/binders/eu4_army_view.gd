# SPDX-License-Identifier: GPL-3.0-only
extends Control

const FORCE_DOMAINS := AugustusSession.DIRTY_LEADERS | AugustusSession.DIRTY_MERCENARIES

signal fleet_requested(id: int)
signal close_requested
signal focus_requested(army_id: int)
signal unit_selected(id: int)
signal unit_deselected(id: int)
signal disband_requested(army_id: int)
signal command_failed(message: String)
signal retreat_requested(army_id: int)
signal split_requested
signal merge_requested(target: int, sources: PackedInt64Array)
signal reorganize_requested(army_id: int, right_indices: PackedInt32Array, select_right: bool, target_id: int)

const UiValue := preload("res://ui/runtime/ui_value.gd")
const Guard := preload("res://scenes/game/binders/eu4_guard_rows.gd")
var _fallback: VBoxContainer
var _fallback_right := PackedInt32Array()
const REORGANIZATION := preload("res://scenes/game/binders/eu4_army_reorganization.gd")
const ARMY_ROWS := preload("res://scenes/game/binders/eu4_army_rows.gd")
const STOCK_GLOW := preload("res://ui/runtime/ui_stock_glow.gd")
const WINDOW_MOTION := preload("res://ui/runtime/ui_window_motion.gd")
const KINDS := ["infantry", "cavalry", "artillery"]
const ACTIONS := {
	"goto_siege_button": "OPEN_SIEGE_VIEW", "allow_attach": "TOOLTIP_TOGGLE_ALLOW_ATTACH_ARMY", "detach_unit_button": "UNIT_DETACH",
	"reorganize_units_button": "NEW_UNIT", "consolidate_button": "CONSOLIDATE_BUTTON", "detach_marines_button": "UNIT_DETACH_MERC",
	"enable_force_march_button": "FORCED_MARCH_TITLE", "attacknatives_button": "UNIT_ATTACK_NATIVS", "scorch_button": "SCORCH_EARTH_TITLE",
	"burncolony_button": "BURN_COLONY", "enable_rebel_button": "ENABLE_REBEL_SUPPRESSION", "seizecolony_button": "UNIT_SEIZE_COLONY",
	"refill_garrison_button": "REFILL_GARRISON", "supply_depot_button": "BUILD_SUPPLY_DEPOT", "army_drill_button": "ENABLE_ARMY_DRILL",
	"enable_carpet_siege": "MANAGE_CARPET_SIEGE", "next_unit_button": "NEXT_UNIT", "prev_unit_button": "PREV_UNIT",
}
const CARD := [
	"unitpanel_bg_pc", "land_units", "army_professionalism_level", "unit_drill", "unit_drill_frame", "unit_morale_bar_bg", "unit_morale", "unit_morale_yellow",
	"unit_morale_frame", "unit_shattered_retreat_icon", "unit_exile_icon", "unitname", "unitstrength_land",
	"leader_button", "no_leader_glow_button", "unitleader", "unitlocation", "unitattrition", "loot_capability_icon", "loot_capability",
	"siege_capability_icon", "siege_capability", "attach_to_transport_button", "conform_to_template_button",
	"unit_attrition_icon", "disbandbutton", "select_army_button", "detach_siege_button", "newunitbutton02",
	"remove_unit_from_selection_button",
]

var _ui: UiRuntime
var _view: UiView
var _army_id := 0
var _list: ScrollContainer
var _rows: VBoxContainer
var _row_data: Array = []
var _morale: Array[TextureProgressBar]
var _selection_list: ScrollContainer
var _selection_cards: Dictionary = {}
var _selection_tail: Control
var _selected := PackedInt64Array()
var _split_key := KEY_S
var _split_orders: Array[Dictionary] = []
var _reorg := REORGANIZATION.new()
var _reorg_ready := false
var _can_reorganize := false
var _reorg_target_id := 0
var _reorg_target: Dictionary
var _merge_reason := ""
var _can_merge := false
var _army: Dictionary
var _details: Control
var _header: Control
var _card_host: Control
var _card: Control
var _right_card: Control
var _right_morale: Array[TextureProgressBar]
var _details_art: Control
var _header_art: Control
var _card_art: Control
var _hud_scale := 1.0
var _retreat: TextureButton
var _leader_panel: Control
var _leader_options: Dictionary
var _leader_pending := false


func _init() -> void:
	add_child(_reorg)


func setup(directory: String) -> bool:
	if _ui != null or _fallback != null:
		return true
	hide()
	if directory.is_empty():
		return _setup_fallback()
	var assets := GameSession.assets
	var main := assets.load_ui_document(directory, "interface/unitpanel_main.gui")
	var card := assets.load_ui_document(directory, "interface/unitpanel_card.gui")
	var sub := assets.load_ui_document(directory, "interface/unitpanel_sub.gui")
	if not main.ok or not card.ok or not sub.ok:
		return _setup_fallback()
	if not main.document.templates.has_all(["single_unitpanel", "multi_unitpanel"]) \
			or not card.document.templates.has("unitpanel") or not sub.document.templates.has("subunit_entry"):
		return _setup_fallback()
	return _mount(directory, main.document, card.document, sub.document)


func _mount(directory: String, main: Dictionary, card: Dictionary, sub: Dictionary) -> bool:
	var panel: Dictionary = main.templates.single_unitpanel.duplicate(true)
	var header: Dictionary = main.templates.multi_unitpanel.duplicate(true)
	var card_spec: Dictionary = card.templates.unitpanel.duplicate(true)
	var summary := _spec_child(card_spec, "actual")
	var row: Dictionary = sub.templates.subunit_entry.duplicate(true)
	panel.children = panel.children.filter(func(child: Dictionary) -> bool:
		return child.name in ACTIONS or child.name in ["army_drill_button_glow", "regiment_bg", "subunitlist", "rebel_suppression_icon", "rebel_suppression"] or child.name.begins_with("lu_"))
	summary.children = summary.children.filter(func(child: Dictionary) -> bool: return child.name in CARD)
	row.children = row.children.filter(func(child: Dictionary) -> bool:
		return child.name in ["band_regiment", "band_regiment_revolutionary_guard", "subunit_drill", "icon_type", "subunit_amount", "subunit_name", "subunit_type", "subunit_drill_frame"])
	for name in ["unitname", "subunit_name"]:
		var label := _spec_child(summary if name == "unitname" else row, name)
		label.kind = "text"
	var types := _spec_child(summary, "land_units")
	for index in range(1, 4):
		var icon := _spec_child(types, "unit%d_type" % index)
		icon.kind = "icon"
		var strip := _spec_child(panel, "lu_unit_type_%d" % index)
		if strip.style.frame == null:
			strip.style.frame = index
	var document := main.duplicate()
	document.coordinate_space = "baseline_1080"
	document.roots = [panel, header]
	if sub.templates.has_all(["leader_selection_panel", "leader_entry"]):
		var leaders: Dictionary = sub.templates.leader_selection_panel.duplicate(true)
		var leader_row: Dictionary = sub.templates.leader_entry.duplicate(true)
		leaders.children = leaders.children.filter(func(child: Dictionary) -> bool:
			return child.name in ["regiment_bg", "leaderlist", "recruit_general", "back_button", "noleader_button",
				"fire_icon", "shock_icon", "maneuver_icon", "siege_icon"])
		leader_row.children = leader_row.children.filter(func(child: Dictionary) -> bool:
			return child.name in ["leader_entry_button", "leader_name", "leader_fire", "leader_shock", "leader_maneuever", "leader_siege"])
		document.roots.append(leaders)
		document.templates = {"leader_entry": leader_row}
	else:
		document.templates = {}
	card_spec.children = [summary]
	ARMY_ROWS.park_at_slot(card_spec)
	document.templates.merge({"subunit_entry": row, "army_preview": card_spec})
	GameSession.ui_font_cache.use_directory(directory)
	_ui = UiRuntime.new()
	_ui.responsive = true
	add_child(_ui)
	_ui.open_spec(document, GameSession.ui_font_cache)
	_view = _ui.view
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_card_host = Control.new()
	_card_host.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_ui.add_child(_card_host)
	_ui.move_child(_card_host, 1)
	_card = ARMY_ROWS.mount_template(_ui, "army_preview", _card_host)
	_details_art = _view.get_control_in(_view.get_control("single_unitpanel"), "regiment_bg")
	_header_art = _view.get_control("multiselect_bg")
	_card_art = _view.get_control_in(_card, "unitpanel_bg_pc")
	for art in [_details_art, _header_art, _card_art]:
		art.mouse_filter = Control.MOUSE_FILTER_STOP
	_view.get_control_in(_card, "unitname").autowrap_mode = TextServer.AUTOWRAP_OFF
	_list = _view.get_control("subunitlist")
	_selection_list = _view.get_control("unitlist")
	_selection_list.hide()
	_rows = _list.get_node("Items")
	var template := _ui.top_level_template("subunit_entry")
	ARMY_ROWS.fit_clip(_list, template, false, true)
	ARMY_ROWS.fit_clip(_selection_list, _card)
	_selection_tail = Control.new()
	_selection_tail.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_selection_list.get_node("Items").add_child(_selection_tail)
	_card.resized.connect(_fit_selection_tail, CONNECT_DEFERRED)
	_fit_selection_tail()
	_details = _view.get_control("single_unitpanel")
	_header = _view.get_control("multi_unitpanel")
	for panel_root in [_details, _header, _card_host]:
		panel_root.hide()
	_leader_panel = _view.get_control("leader_selection_panel")
	if _leader_panel != null:
		_leader_panel.hide()
		var background := _view.get_control_in(_leader_panel, "regiment_bg")
		if background != null:
			background.mouse_filter = Control.MOUSE_FILTER_STOP
		_bind_leader_button("back_button", _leader_panel.hide)
		_bind_leader_button("recruit_general", func(): _leader_command("recruit_general", {}))
		_bind_leader_button("noleader_button", func(): _leader_command("assign_general", {"army_id": _army_id}))
		var leader_list := _view.get_control_in(_leader_panel, "leaderlist") as ScrollContainer
		if leader_list != null:
			ARMY_ROWS.fit_clip(leader_list, _ui.top_level_template("leader_entry"))
	_bind_controls()
	var embark := _view.get_control_in(_card, "attach_to_transport_button") as BaseButton
	if embark != null: _bind_embark(embark)
	_morale = _add_morale(_card)
	_retreat = TextureButton.new()
	_retreat.texture_normal = _ui.font_cache.texture_for("GFX_unitpanel_retreat")
	_retreat.focus_mode = Control.FOCUS_NONE
	_retreat.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_retreat.set_meta("eu4_clicksound", "")
	_retreat.pressed.connect(func(): retreat_requested.emit(_army_id))
	_retreat.hide()
	_details.add_child(_retreat)
	# 撤退按钮属于模拟命令，原版军队窗口只有撤退状态图标。
	_retreat.position = Vector2(_view.get_control("detach_unit_button").position.x,
		_details_art.get_rect().end.y - _retreat.get_minimum_size().y)
	_make_reorganization(directory)
	return true


func present(id: int, selected_ids: PackedInt64Array = PackedInt64Array()) -> void:
	_split_orders = []
	if _ui == null and _fallback == null:
		return
	var army := Guard.army(id) if id > 0 else {}
	if _fallback != null:
		if _army_id != id or army.get("regiments", []) != _army.get("regiments", []):
			_fallback_right.clear()
		_selected.clear()
		_present_fallback(army)
		return
	if _leader_panel != null and (id != _army_id or not army.get("can_command", false)):
		_leader_panel.hide()
	if not army.get("can_command", false):
		_dismiss_reorganization()
		_army = {}
		_reorg_target = {}
		var glow := _view.get_control_in(_details, "army_drill_button_glow")
		if glow != null: glow.hide()
		var drill := _view.get_control_in(_details, "army_drill_button") as BaseButton
		if drill != null: drill.disabled = true
		for card: Control in _selection_cards.values():
			Guard.paint(_ui, card, "unit_drill", -1)
		if _right_card != null:
			Guard.paint(_ui, _right_card, "unit_drill", -1)
		_present_rows([])
		Guard.paint(_ui, _card, "unit_drill", -1)
		_army_id = 0
		_selected.clear()
		_retreat.hide()
		for panel_root in [_details, _card_host, _header]:
			UiRuntime.set_window_shown(panel_root, false, _card if panel_root == _card_host else panel_root, _hide_after_slide)
		return
	var selected := PackedInt64Array([id])
	var armies := {}
	armies[id] = army
	for other in selected_ids:
		if armies.has(other):
			continue
		var other_army := Guard.army(other)
		if other_army.get("can_command", false):
			armies[other] = other_army
			selected.append(other)
	if _army_id != id or _selected != selected:
		_dismiss_reorganization()
		_list.scroll_vertical = 0
		_selection_list.scroll_vertical = 0
		show_error("")
	_army_id = id
	_army = army
	_selected = selected
	show()
	UiRuntime.set_window_shown(_header, not _reorg.visible)
	var multiple := _selected.size() > 1
	var org_data := GameSession.backend.get_army_organization_info(id) if not multiple else {}
	for selected_id: int in _selected:
		var selected_army: Dictionary = armies[selected_id]
		var can_split_army: bool = _stationary(selected_army) and selected_army.regiments.size() > 1 \
			if multiple else org_data.get("can_split", false)
		if can_split_army:
			_split_orders.append({"army_id": selected_id, "count": (selected_army.regiments.size() + 1) >> 1})
	_merge_reason = _selection_merge_reason(armies)
	_can_reorganize = _reorg_ready and not _is_company(army) and (_can_merge if multiple else _stationary(army))
	if multiple:
		_can_reorganize = _can_reorganize and _selected.size() == 2
	_set_panel_mode(multiple)
	if _leader_panel != null and _leader_panel.visible:
		if multiple or _reorg.visible or _is_company(army):
			_leader_panel.hide()
		else:
			_refresh_leaders()
	if multiple:
		_present_selection(armies)
	else:
		_present_summary(army)
		_present_rows(army.regiments)
	var can_split := not _split_orders.is_empty()
	var reason := _stationary_reason(army)
	_set_action("newunitbutton02", can_split, reason if not reason.is_empty() else str(org_data.get("split_reason", "")))
	var pair_reason := _loc("REORGANIZE_WRONG_NUMBER_OF_UNITS") if _selected.size() != 2 else _merge_reason
	_set_action("reorganizebutton", multiple and _can_reorganize, pair_reason)
	_set_action("reorganize_units_button", not multiple and _can_reorganize, reason)
	_set_action("mergebutton", _can_merge, _merge_reason)
	if _reorg.visible:
		if _can_reorganize and _reorg.refresh(army, armies.get(_reorg_target_id, {})):
			_reorg_target = armies.get(_reorg_target_id, {})
			_present_draft()
		else:
			_dismiss_reorganization()
			var draft_reason := _merge_reason if multiple else reason
			show_error(draft_reason if not draft_reason.is_empty() else tr("AUG_REORGANIZATION_CANCELED"))


func _hide_after_slide() -> void:
	if _army_id == 0 and not (_details.visible or _card_host.visible or _header.visible):
		hide()


func _selection_merge_reason(armies: Dictionary) -> String:
	_can_merge = false
	if _selected.size() < 2:
		return _loc("NO_REORGANISE_SINGLE_UNIT")
	for army: Dictionary in armies.values():
		if _is_company(army):
			return _loc("CANT_SPLIT_MERCENARY_COMPANY")
		if army.province != _army.province:
			return _loc("NO_REORGANISE_UNITS_DIFFERENT_LOCATION")
		if not _stationary(army):
			var reason := _stationary_reason(army)
			return reason if not reason.is_empty() else _loc("ARMY_NONE")
	_can_merge = true
	return ""


static func _is_company(army: Dictionary) -> bool:
	return not str(army.get("training", {}).get("reserve", "")).is_empty()


static func _stationary_reason(army: Dictionary) -> String:
	if army.get("in_battle", false):
		return _loc("NO_REORGANISE_UNIT_IN_COMBAT")
	if army.get("retreating", false):
		return _loc("NO_REORGANISE_UNIT_RETREATING")
	if army.get("movement") != null:
		return _movement_tooltip(army.movement)
	return ""


static func _stationary(army: Dictionary) -> bool:
	return army.get("can_command", false) and army.movement == null and not army.in_battle and not army.retreating and not army.regiments.is_empty()


func _set_panel_mode(multiple: bool) -> void:
	UiRuntime.set_window_shown(_details, not multiple and not _reorg.visible)
	UiRuntime.set_window_shown(_card_host, not multiple or _reorg.visible, _card)
	_selection_list.visible = multiple and not _reorg.visible
	if multiple:
		_retreat.hide()
	_view.set_text("desc", _army_count(_selected.size()))


func show_error(message: String) -> void:
	if _reorg.visible:
		_reorg.show_error(message)
	elif not message.is_empty():
		command_failed.emit(message)


func _bind_controls() -> void:
	var commands := {
		"army_drill_button": ["ENABLE_ARMY_DRILL", _toggle_drill],
		"mergebutton": ["MERGE_UNITS", _merge_selection], "reorganizebutton": ["REORGANISE_UNITS", _reorganize_pair],
		"reorganize_units_button": ["NEW_UNIT", _toggle_reorganization], "newunitbutton02": ["UNIT_SPLIT_HALF", _split_in_half],
		"remove_unit_from_selection_button": ["CLOSE", _close], "deselect_all": ["DESELECT_ALL", _close],
		"select_army_button": ["GOTO", _select_left],
		"disbandbutton": ["DISBAND_UNIT", func(): disband_requested.emit(_army_id)],
	}
	var unavailable := ACTIONS.duplicate()
	if _leader_panel != null:
		commands["leader_button"] = ["SELECT_LEADER", _toggle_leaders]
	unavailable.merge({"leader_button": "SELECT_LEADER", "detach_siege_button": "UNIT_DETACH_SIEGE",
		"attach_to_transport_button": "CONNECT_TO_SHIP", "conform_to_template_button": "CONFORM_TO_TEMPLATE"})
	for index in range(1, 4):
		unavailable["lu_build_unit_%d_button" % index] = "TIP_CONSTR_UNIT"
	for button: Button in _ui.find_children("*", "Button", true, false):
		button.focus_mode = Control.FOCUS_NONE
		var key: String = button.get_meta("eu4_name")
		if commands.has(key):
			button.tooltip_text = _loc(commands[key][0])
			button.pressed.connect(commands[key][1])
		elif unavailable.has(key):
			button.tooltip_text = tr("AUG_UNIT_ACTION_UNAVAILABLE").format({"action": GameText.label(unavailable[key])})
			button.disabled = true
			button.material = GameSession.ui_feedback.disabled_material()
	var locate := _view.get_control("select_army_button") as Button
	locate.text = GameSession.assets.localise_eu4("GOTO")
	var split := _view.get_control_in(_card, "newunitbutton02") as Button
	if split != null:
		if split.get_meta("eu4_clicksound", "click") == "click":
			split.set_meta("eu4_clicksound", "")
		var key := OS.find_keycode_from_string(str(split.get_meta("eu4_shortcut", "")))
		if key != KEY_NONE:
			_split_key = key
	_view.set_text("unitleader", GameSession.assets.localise_eu4("NO_LEADER"))
	_view.set_text("desc", _army_count(1))
	for name in ["loot_capability", "siege_capability", "rebel_suppression"]:
		_view.set_text(name, "—")


func _bind_leader_button(name: String, action: Callable) -> void:
	var button := _view.get_control_in(_leader_panel, name) as Button
	if button != null:
		button.pressed.connect(action)


func _toggle_leaders() -> void:
	if _is_company(_army) or _army_id == 0 or _selected.size() != 1 or _reorg.visible:
		return
	if _leader_panel.visible:
		_leader_panel.hide()
	else:
		_leader_options = {}
		_refresh_leaders()
		_leader_panel.show()


func _refresh_leaders() -> void:
	var options := GameSession.backend.get_general_options(_army_id)
	if options == _leader_options:
		return
	_leader_options = options
	var recruit := _view.get_control_in(_leader_panel, "recruit_general") as Button
	if recruit != null:
		recruit.disabled = not options.get("can_recruit", false)
		recruit.tooltip_text = options.get("recruit_reason", "") if recruit.disabled else \
			_loc("RECRUIT_GENERAL_IRO").replace("$COST$", str(options.recruit_cost)).strip_edges()
	var unassign := _view.get_control_in(_leader_panel, "noleader_button") as Button
	if unassign != null:
		unassign.disabled = not options.get("may_unassign", false)
	var list := _view.get_control_in(_leader_panel, "leaderlist") as ScrollContainer
	if list == null:
		return
	_view.bind_keyed_list("leaderlist", "leader_entry", options.get("generals", []), "id", _bind_leader_row)


func _bind_leader_row(row: Control, entry: Dictionary) -> void:
	var list := _view.get_control_in(_leader_panel, "leaderlist") as ScrollContainer
	row.position.x = float(list.get_meta("army_row_inset", 0.0))
	_view.set_text_in_any(row, ["leader_name"], entry.name)
	for skill: String in ["fire", "shock", "maneuver", "siege"]:
		var slot := "leader_maneuever" if skill == "maneuver" else "leader_" + skill
		var icon := _view.get_control_in(row, slot) as TextureRect
		if icon != null and icon.has_meta("eu4_sprite_sheet"):
			_view.set_control_frame(icon, int(entry[skill]) + 1)
	var button := _view.get_control_in(row, "leader_entry_button") as Button
	if button == null:
		return
	button.tooltip_text = entry.name + "\n" + leader_stats(entry)
	button.disabled = not entry.may_assign
	if not button.has_meta("general_id"):
		button.pressed.connect(func(): _leader_command("assign_general", {"army_id": _army_id, "general_id": button.get_meta("general_id")}))
	button.set_meta("general_id", entry.id)


static func leader_stats(entry: Dictionary, naval := false) -> String:
	return GameText.label("AUG_LEADER_STATS").format({
		"fire": GameText.label("FIRE"), "fire_pips": entry.fire,
		"shock": GameText.label("SHOCK"), "shock_pips": entry.shock,
		"maneuver": GameText.label("MANEUVER"), "maneuver_pips": entry.maneuver,
		"siege": GameText.label("BLOCKADE" if naval else "SIEGE"), "siege_pips": entry.siege,
	})


func _paint_leader(card: Control, army: Dictionary, empty := false) -> void:
	var assigned := not empty and army.has("general_name")
	var title: String = army.general_name if assigned else GameText.label("NO_LEADER")
	_view.set_text_in_any(card, ["unitleader"], title)
	var glow := _view.get_control_in(card, "no_leader_glow_button")
	if glow != null:
		glow.visible = not empty and not assigned
	var button := _view.get_control_in(card, "leader_button") as BaseButton
	if button != null:
		var tip := _loc("SELECT_LEADER") if not button.disabled and not _reorg.visible else ""
		if assigned:
			tip = title + "\n" + leader_stats(army.general_stats) + ("\n" + tip if not tip.is_empty() else "")
		button.tooltip_text = tip


func _leader_command(kind: String, args: Dictionary) -> void:
	if _leader_pending:
		return
	_leader_pending = true
	var id := _army_id
	var result := await GameSession.dispatch_command(kind, args)
	_leader_pending = false
	if id == _army_id and _leader_panel.visible:
		_refresh_leaders()
		show_error(result.message)


func _present_selection(armies: Dictionary) -> void:
	var host := _selection_list.get_node("Items")
	var retired: Array[Node] = []
	for id: int in _selection_cards.keys():
		if not armies.has(id):
			var old: Control = _selection_cards[id]
			var slot := old.get_parent()
			retired.append(slot)
			_selection_cards.erase(id)
	UiListController.retire_rows(retired)
	for index in _selected.size():
		var id := _selected[index]
		var army: Dictionary = armies[id]
		if not _selection_cards.has(id):
			_selection_cards[id] = _make_selection_card(id)
		var entry: Control = _selection_cards[id]
		host.move_child(entry.get_parent(), index)
		_paint_card(entry, army, entry.get_meta("morale"))
		_present_embark(entry, id)
		var reason := _stationary_reason(army)
		_set_button(_view.get_control_in(entry, "newunitbutton02"), not _split_orders.is_empty(), _loc("UNIT_SPLIT_HALF"))
		_set_button(_view.get_control_in(entry, "disbandbutton"), _stationary(army), _loc("DISBAND_UNIT"), reason)


func _make_selection_card(id: int) -> Control:
	var entry := ARMY_ROWS.mount_template(_ui, "army_preview", _selection_list)
	var background := _view.get_control_in(entry, "unitpanel_bg_pc")
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	var title := _view.get_control_in(entry, "unitname")
	title.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	title.gui_input.connect(_on_card_input.bind(id, MOUSE_BUTTON_LEFT))
	title.autowrap_mode = TextServer.AUTOWRAP_OFF
	for button: Button in entry.find_children("*", "Button", true, false):
		button.focus_mode = Control.FOCUS_NONE
		match button.get_meta("eu4_name"):
			"select_army_button":
				button.text = GameSession.assets.localise_eu4("GOTO")
				button.tooltip_text = _loc("GOTO")
				button.pressed.connect(func(): focus_requested.emit(id))
			"remove_unit_from_selection_button":
				button.tooltip_text = "%s\n%s" % [_loc("DESELECT_UNIT"), _loc("DESELECT_UNIT_DRO")]
				button.pressed.connect(func(): unit_deselected.emit(id))
				button.gui_input.connect(_on_card_input.bind(id, MOUSE_BUTTON_RIGHT))
			"newunitbutton02":
				if button.get_meta("eu4_clicksound", "click") == "click":
					button.set_meta("eu4_clicksound", "")
				button.pressed.connect(_split_in_half)
			"disbandbutton":
				button.pressed.connect(func(): disband_requested.emit(id))
			"attach_to_transport_button":
				_bind_embark(button, id)
			_:
				_set_button(button, false, tr("AUG_UNIT_UNAVAILABLE"))
	for name in ["loot_capability", "siege_capability"]:
		_view.set_text_in_any(entry, [name], "—")
	entry.set_meta("morale", _add_morale(entry))
	return entry


func _fit_selection_tail() -> void:
	_selection_tail.custom_minimum_size.y = maxf(0.0, ARMY_ROWS.content_bounds(_card).end.y - _card.size.y)


func _on_card_input(event: InputEvent, id: int, button: MouseButton) -> void:
	if event is InputEventMouseButton and event.button_index == button and not event.pressed:
		get_viewport().set_input_as_handled()
		unit_selected.emit(id)


func _present_summary(army: Dictionary) -> void:
	_paint_card(_card, army, _morale)
	var data: Dictionary = army.get("training", {})
	var button := _view.get_control_in(_details, "army_drill_button") as BaseButton
	if button != null:
		_set_button(button, data.get("can_toggle", false), _loc("DISABLE_ARMY_DRILL" if data.get("drilling", false) else "ENABLE_ARMY_DRILL"), "")
	var glow := _view.get_control_in(_details, "army_drill_button_glow")
	if glow != null:
		glow.visible = data.get("drilling", false)
		glow.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_present_embark(_card, _army_id)
	for index in range(1, 4):
		var total := 0
		var count := 0
		for entry: Dictionary in army.composition:
			if entry.kind_id == KINDS[index - 1]:
				total = entry.strength
				count = entry.regiment_count
				break
		_view.set_text("lu_unit_type_%d_count" % index, _number(count))
		_view.set_text("lu_unit_type_%d_value" % index, _number(total))
	_set_action("disbandbutton", _stationary(army), _stationary_reason(army))
	if _leader_panel != null:
		_set_action("leader_button", not _is_company(army))
	_retreat.visible = _retreat.texture_normal != null and army.get("in_battle", false)
	GameSession.ui_tooltip_manager.set_text_tooltip(_retreat, str(army.get("retreat_tooltip", "")),
		str(army.get("retreat_delayed_tooltip", "")))


func _present_embark(card: Control, army: int) -> void:
	var offer := GameSession.backend.get_embark_offer(army)
	var button := _view.get_control_in(card, "attach_to_transport_button") as BaseButton
	if button == null: return
	var fleet: int = offer.get("fleet", 0)
	var title := GameText.label("CONNECT_TO_SHIP")
	if fleet > 0:
		title = tr("AUG_EMBARK_FLEET_OFFER").format({
			"fleet": fleet, "loaded": offer.get("loaded", 0), "capacity": offer.get("capacity", 0),
		})
	_set_button(button, fleet > 0, title, offer.get("reason", ""))


func _bind_embark(button: BaseButton, army := 0) -> void:
	var cue := str(button.get_meta("eu4_clicksound", "attach_transport"))
	button.set_meta("eu4_clicksound", "")
	button.pressed.connect(_embark.bind(army, cue))


func _embark(army: int, cue: String) -> void:
	if _reorg.visible: return
	if army == 0: army = _army_id
	var offer := GameSession.backend.get_embark_offer(army)
	var fleet: int = offer.get("fleet", 0)
	if fleet == 0:
		command_failed.emit(offer.get("reason", tr("AUG_EMBARK_UNAVAILABLE")))
		return
	var receipt := await GameSession.dispatch_command("embark_army", {"army_id": army, "fleet_id": fleet})
	if receipt.ok:
		GameSession.ui_feedback.play_cue(cue)
		fleet_requested.emit(fleet)
	else:
		command_failed.emit(receipt.message)


func _paint_card(card: Control, army: Dictionary, morale: Array[TextureProgressBar]) -> void:
	var training: Dictionary = army.get("training", {})
	var reserve: String = training.get("reserve", "")
	var manpower: Control = _ui.view.get_control_in(card, "mercenary_manpower")
	if manpower != null:
		_ui.view.set_control_text(manpower, reserve)
		manpower.visible = not reserve.is_empty()
		manpower.modulate = Color.SALMON if training.get("low_reserve", false) else Color.WHITE
	var reserve_icon: Control = _ui.view.get_control_in(card, "mercenary_manpower_icon")
	if reserve_icon != null: reserve_icon.visible = not reserve.is_empty()
	Guard.paint(_ui, card, "unit_drill", army.get("training", {}).get("average", -1))
	var movement: Variant = army.get("movement")
	var supply: Variant = army.get("supply")
	var location_tip := str(army.province_name)
	if movement != null:
		location_tip += "\n" + _movement_tooltip(movement)
	var strength_tip := _loc("MIL_SCORE_MEN").replace("$VAL$", _number(army.strength)).strip_edges()
	var reinforcement := str(army.get("reinforcement", ""))
	if not reinforcement.is_empty():
		strength_tip += "\n" + reinforcement
	var loss_tip := ""
	var attrition := "—"
	if supply != null:
		loss_tip = "%s · %s\n%s: %s" % [supply.date, supply.province_name, _loc("ATTRITION"), _number(supply.loss)]
		if army.strength != 0:
			attrition = UiValue.styled("%.1f%%" % (100.0 * float(supply.loss) / army.strength), "equal_positive_white", supply.loss)
	for item: Array in [["unitname", army.name, "%s\n%s" % [army.name, army.combat_status]],
			["unitlocation", army.province_name, location_tip],
			["unitstrength_land", _number(army.strength), strength_tip],
			["unitattrition", attrition, loss_tip]]:
		_view.set_text_in_any(card, [item[0]], item[1])
		var label := _view.get_control_in(card, item[0])
		label.mouse_filter = Control.MOUSE_FILTER_PASS
		label.tooltip_text = item[2]
	_paint_leader(card, army)
	_view.get_control_in(card, "unit_exile_icon").visible = army.get("exiled", false)
	_view.get_control_in(card, "unit_shattered_retreat_icon").visible = army.get("retreating", false)
	for item: Array in [["unit_exile_icon", "UNIT_EXILE_DESC"], ["unit_shattered_retreat_icon", "UNIT_MOVEMENT_RETREATING"]]:
		var icon := _view.get_control_in(card, item[0])
		icon.mouse_filter = Control.MOUSE_FILTER_PASS
		icon.tooltip_text = _loc(item[1])
	_paint_morale(morale, army.morale_ratio, army.get("morale_reduced_maintenance", false), army.morale_tooltip)
	for kind in KINDS.size():
		var total := 0
		for entry: Dictionary in army.composition:
			if entry.kind_id == KINDS[kind]:
				total = entry.strength
				break
		_view.set_text_in_any(card, ["unit%d_count" % (kind + 1)], _number(total))


func _present_rows(regiments: Array) -> void:
	if _row_data == regiments:
		return
	_row_data = regiments
	while _rows.get_child_count() > regiments.size():
		var child := _rows.get_child(-1)
		_rows.remove_child(child)
		child.queue_free()
	for index in regiments.size():
		var row: Control
		if index < _rows.get_child_count():
			row = _rows.get_child(index).get_child(0)
		else:
			row = ARMY_ROWS.mount_template(_ui, "subunit_entry", _list)
			_ui.clip_template_list_cross_axis(row)
		var data: Dictionary = regiments[index]
		Guard.regiment(_ui, row, data)
		var kind := KINDS.find(str(data.get("kind_id", "")))
		var icon := _view.get_control_in(row, "icon_type") as TextureRect
		icon.texture = _ui.font_cache.inline_icon(str(icon.get_meta("eu4_sprite")), maxi(1, kind + 1))
		var unit := str(data.kind) if data.unit == null else GameSession.assets.localise_eu4(str(data.unit))
		var title := str(data.name)
		_view.get_control_in(row, "subunit_name").autowrap_mode = TextServer.AUTOWRAP_OFF
		for pair: Array in [["subunit_name", title], ["subunit_type", unit], ["subunit_amount", _number(data.strength)]]:
			_view.set_text_in_any(row, [pair[0]], pair[1])
		row.mouse_filter = Control.MOUSE_FILTER_PASS
		row.tooltip_text = "%s · %s\n%s" % [title, unit + " · " + Guard.describe(data), _loc("REGIMENT_STRENGTH").replace("$VALUE$", _number(data.strength))]


func _add_morale(card: Control) -> Array[TextureProgressBar]:
	var bars: Array[TextureProgressBar] = []
	for key in ["unit_morale", "unit_morale_yellow"]:
		var source := _view.get_control_in(card, key) as TextureRect
		var sprite := str(source.get_meta("eu4_sprite"))
		var fill := GameSession.assets.resolve_eu4_sprite(sprite)
		var morale := TextureProgressBar.new()
		morale.max_value = 1.0
		morale.step = 0.0
		morale.fill_mode = TextureProgressBar.FILL_BOTTOM_TO_TOP
		morale.mouse_filter = Control.MOUSE_FILTER_STOP
		morale.texture_progress = _ui.font_cache.texture_from_path(str(fill.get("absolute_path_1", "")))
		morale.texture_under = _ui.font_cache.texture_from_path(str(fill.get("absolute_path_2", "")))
		morale.nine_patch_stretch = source.size.x > 0.0 and source.size.y > 0.0
		source.self_modulate.a = 0.0
		source.add_child(morale)
		if morale.nine_patch_stretch:
			morale.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		preload("res://ui/runtime/ui_progress.gd").bind(morale, _ui.font_cache, sprite)
		bars.append(morale)
	return bars


func _paint_morale(bars: Array[TextureProgressBar], ratio: float, yellow: bool, tooltip: String) -> void:
	for index in bars.size():
		var bar := bars[index]
		bar.visible = index == int(yellow)
		bar.value = ratio
		bar.tooltip_text = tooltip


func _merge_selection() -> void:
	if not _reorg.visible and _can_merge:
		merge_requested.emit(_army_id, _selected.slice(1))


func _make_reorganization(directory: String) -> void:
	STOCK_GLOW.linear(self, _leader_pulse, 0.2, 0.75)
	move_child(_reorg, -1)
	_reorg.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if not _reorg.setup(directory):
		return
	_right_card = UiRuntime.clone_template(_ui.top_level_template("army_preview"), _ui.font_cache)
	if not _reorg.mount_right_card(_right_card, _card_host):
		_right_card.free()
		_right_card = null
		return
	_right_card.hide()
	_view.get_control_in(_right_card, "unitname").autowrap_mode = TextServer.AUTOWRAP_OFF
	for button: Button in _right_card.find_children("*", "Button", true, false):
		button.focus_mode = Control.FOCUS_NONE
		button.disabled = true
		button.material = GameSession.ui_feedback.disabled_material()
	_view.get_control_in(_right_card, "unitpanel_bg_pc").mouse_filter = Control.MOUSE_FILTER_STOP
	_view.get_control_in(_right_card, "select_army_button").pressed.connect(func(): _reorg.commit(true))
	for name in ["unit_shattered_retreat_icon", "unit_exile_icon"]:
		_view.get_control_in(_right_card, name).hide()
	_right_morale = _add_morale(_right_card)
	_reorg_ready = true
	_reorg.commit_requested.connect(_commit_reorganization)
	_reorg.draft_changed.connect(_present_draft)


func _leader_pulse(alpha: float) -> void:
	for card in [_card, _right_card]:
		if card != null:
			_view.get_control_in(card, "no_leader_glow_button").self_modulate.a = alpha
	for card: Control in _selection_cards.values():
		_view.get_control_in(card, "no_leader_glow_button").self_modulate.a = alpha


func _split_in_half() -> void:
	if not split_orders().is_empty():
		split_requested.emit()


func try_split_shortcut(key: Key) -> bool:
	if key != _split_key or not _has_split_selection():
		return false
	_split_in_half()
	return true


func split_orders() -> Array[Dictionary]:
	return _split_orders if _has_split_selection() else []


func _has_split_selection() -> bool:
	return is_visible_in_tree() and not _selected.is_empty() and not _reorg.visible \
		and (_leader_panel == null or not _leader_panel.visible)


func _select_left() -> void:
	if _reorg.visible:
		_reorg.commit(false)
	else:
		focus_requested.emit(_army_id)


func _toggle_reorganization() -> void:
	if close_reorganization() or not _can_reorganize:
		return
	if _leader_panel != null:
		_leader_panel.hide()
	_reorg_target_id = _selected[1] if _selected.size() == 2 else 0
	_reorg_target = Guard.army(_reorg_target_id) if _reorg_target_id > 0 else {}
	show_error("")
	# 编组卡占用单独的原版位置，普通选中栏不再盖在卡片上。
	WINDOW_MOTION.set_immediate(_header, false)
	WINDOW_MOTION.set_immediate(_details, false)
	WINDOW_MOTION.set_immediate(_card_host, true)
	_selection_list.hide()
	_retreat.hide()
	_right_card.show()
	_reorg.begin(_army, _reorg_target)
	_layout()


func _reorganize_pair() -> void:
	if _selected.size() == 2:
		_toggle_reorganization()


func layout_hud(topbar_scale: float) -> void:
	_hud_scale = topbar_scale
	_layout()


func _layout() -> void:
	if _ui == null:
		return
	var viewport := get_viewport_rect().size
	var army_scale := _hud_scale
	_fit_army(viewport, army_scale)
	var detail_end := _details.position - WINDOW_MOTION.current_offset(_details) + _details_art.get_rect().end
	var header_end := _header.position - WINDOW_MOTION.current_offset(_header) + _header_art.get_rect().end
	var edge := detail_end.max(header_end)
	army_scale = minf(army_scale, minf(viewport.x / maxf(1.0, edge.x), viewport.y / maxf(1.0, edge.y)))
	if _reorg.visible:
		var bounds: Rect2 = _reorg.fit_window(viewport, 1.0)
		var reference: Vector2 = _reorg.anchor_point(viewport)
		var left := reference - bounds.position
		var right := bounds.end - reference
		var limit := minf(_axis_fit(reference, left), _axis_fit(viewport - reference, right))
		var cards_right := _card_host.position.x - WINDOW_MOTION.current_offset(_card_host).x + ARMY_ROWS.content_bounds(_card).end.x
		# 在原版锚点处缩放两层；不平移编组窗口，也不让它遮住草稿卡按钮。
		if reference.x > 0.0 and cards_right + left.x > 0.0:
			limit = minf(limit, reference.x / (cards_right + left.x))
		army_scale = minf(army_scale, limit)
	_fit_army(viewport, army_scale)
	if _reorg.visible:
		_reorg.fit_window(viewport, army_scale)


static func _axis_fit(space: Vector2, extent: Vector2) -> float:
	return minf(space.x / extent.x if extent.x > 0.0 else INF, space.y / extent.y if extent.y > 0.0 else INF)


func _fit_army(viewport: Vector2, factor: float) -> void:
	var lists := [_list, _selection_list]
	var leader_list := _view.get_control_in(_leader_panel, "leaderlist") as ScrollContainer
	if leader_list != null:
		lists.append(leader_list)
	for list in lists:
		ARMY_ROWS.place_list(list, false)
	_ui.fit_window(viewport, factor)
	for list in lists:
		ARMY_ROWS.place_list(list, true)
	# 摘要是独立模板：用多选列表起点落位，单选时与详情栏对齐。
	var origin := _header.position - WINDOW_MOTION.current_offset(_header) + ARMY_ROWS.row_origin(_selection_list)
	if _reorg.visible:
		origin = _reorg.draft_start()
	else:
		origin.x = _details.position.x - WINDOW_MOTION.current_offset(_details).x
	_card_host.position = origin
	WINDOW_MOTION.rebase(_card_host)


func close_reorganization() -> bool:
	if not _reorg.visible:
		return false
	_reorg.commit()
	return true


func _commit_reorganization(indices: PackedInt32Array, select_right: bool) -> void:
	var current := Guard.army(_army_id)
	var target := Guard.army(_reorg_target_id) if _reorg_target_id > 0 else {}
	if _stationary(current) and (_reorg_target_id == 0 or _stationary(target)) and _reorg.refresh(current, target):
		reorganize_requested.emit(_army_id, indices, select_right, _reorg_target_id)
	else:
		present(_army_id, _selected)


func finish_reorganization() -> void:
	_fallback_right.clear()
	_dismiss_reorganization()
	show_error("")


func _dismiss_reorganization() -> void:
	if not _reorg.visible:
		return
	_reorg.dismiss()
	_reorg_target_id = 0
	_reorg_target = {}
	_layout()
	_right_card.hide()
	UiRuntime.set_window_shown(_header, true)
	_set_panel_mode(_selected.size() > 1)
	_paint_leader(_card, _army)
	var select_button := _view.get_control("select_army_button") as Button
	select_button.text = GameSession.assets.localise_eu4("GOTO")
	select_button.tooltip_text = _loc("GOTO")
	_set_action("select_army_button", true)
	_set_action("remove_unit_from_selection_button", true)
	if _selected.size() == 1: _present_embark(_card, _army_id)


func _present_draft() -> void:
	_view.set_text("desc", _army_count(2))
	_set_action("mergebutton", false)
	_set_action("disbandbutton", false)
	_set_action("newunitbutton02", false)
	_set_action("remove_unit_from_selection_button", false)
	for side in 2:
		var draft: Dictionary = _reorg.summaries[side]
		var card := _card if side == 0 else _right_card
		Guard.paint(_ui, card, "unit_drill", draft.average)
		var embark := _view.get_control_in(card, "attach_to_transport_button") as BaseButton
		if embark != null: _set_button(embark, false, GameText.label("CONNECT_TO_SHIP"), tr("AUG_FINISH_REORGANIZATION_FIRST"))
		var morale := _morale if side == 0 else _right_morale
		var empty: bool = draft.count == 0
		var army := _reorg_target if side == 1 and not _reorg_target.is_empty() else _army
		for pair: Array in [["unitname", draft.name], ["unitlocation", _army.province_name],
				["unitstrength_land", _number(draft.strength)]]:
			_view.set_text_in_any(card, [pair[0]], pair[1])
		_view.get_control_in(card, "unitname").tooltip_text = draft.name
		_view.get_control_in(card, "unitname").mouse_filter = Control.MOUSE_FILTER_PASS
		for index in range(1, 4):
			_view.set_text_in_any(card, ["unit%d_count" % index], _number(draft.strengths[index - 1]))
		var commander := _army if side == 0 or (_reorg_target.is_empty() and _reorg.summaries[0].count == 0) else _reorg_target
		_paint_leader(card, commander, empty)
		_paint_morale(morale, 0.0 if empty else army.morale_ratio,
			not empty and army.get("morale_reduced_maintenance", false), "" if empty else str(army.morale_tooltip))
		var select_button := _view.get_control_in(card, "select_army_button") as Button
		select_button.text = GameSession.assets.localise_eu4("SELECT")
		select_button.tooltip_text = GameSession.assets.localise_eu4("SELECT_THIS_UNIT")
		select_button.disabled = empty
		select_button.material = GameSession.ui_feedback.disabled_material() if empty else null
		var attrition := _view.get_control_in(card, "unitattrition")
		attrition.tooltip_text = ""
		_view.set_text_in_any(card, ["unitattrition"], "0.0%" if empty else "—")
		if side == 1:
			_view.set_text_in_any(card, ["loot_capability"], "—")
			_view.set_text_in_any(card, ["siege_capability"], "—")


static func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)


func _army_count(count: int) -> String:
	return tr("AUG_ARMY_COUNT").format({"count": count, "unit": GameText.label("ARMY" if count == 1 else "ARMIES")})


static func _movement_tooltip(movement: Dictionary) -> String:
	return _loc("UNIT_RELOCATION").replace("$PROVINCE$", movement.destination_name).replace("$DATE$", movement.arrives_on)


func _set_action(name: String, enabled: bool, reason := "") -> void:
	var button := _view.get_control(name) as BaseButton
	if not button.has_meta("action_title"):
		button.set_meta("action_title", button.tooltip_text)
	_set_button(button, enabled, button.get_meta("action_title"), reason)


func _set_button(button: BaseButton, enabled: bool, title: String, reason := "") -> void:
	button.disabled = not enabled
	button.material = null if enabled else GameSession.ui_feedback.disabled_material()
	button.tooltip_text = title + (" · " + reason if not enabled and not reason.is_empty() else "")


func _close() -> void:
	if close_reorganization():
		return
	present(0)
	close_requested.emit()


static func _spec_child(spec: Dictionary, name: String) -> Dictionary:
	for child: Dictionary in spec.children:
		if child.name == name:
			return child
	return {}


static func _number(amount: int) -> String:
	var digits := str(amount)
	for index in range(digits.length() - 3, 0, -3):
		digits = digits.insert(index, ",")
	return digits


func _toggle_drill() -> void:
	var data: Dictionary = _army.get("training", {})
	if not data.get("can_toggle", false): return
	var result := await GameSession.dispatch_command("set_army_drill", {
		"army_id": _army_id, "enabled": not data.drilling, "expected": data.expected,
	})
	if not result.ok: show_error(result.message)
	present(_army_id, _selected)


func _setup_fallback() -> bool:
	_fallback = Guard.fallback(self, "ARMY", _close)
	return true


func _present_fallback(army: Dictionary) -> void:
	UiListController.replace_contents(_fallback)
	visible = army.get("can_command", false)
	_army = army if visible else {}
	_army_id = _army.get("id", 0)
	if not visible: return
	if army.has("general_name"):
		var leader := Label.new()
		leader.text = army.general_name + "\n" + leader_stats(army.general_stats)
		_fallback.add_child(leader)
	var data: Dictionary = army.get("training", {})
	if not str(data.get("reserve", "")).is_empty():
		Guard.action(_fallback, "%s · %s" % [GameText.label("PW_MANPOWER"), data.reserve], false, Callable())
	var title := GameText.label("DISABLE_ARMY_DRILL" if data.get("drilling", false) else "ENABLE_ARMY_DRILL")
	Guard.action(_fallback, title, data.get("can_toggle", false), _toggle_drill)
	var can_split: bool = not _is_company(army) and _stationary(army) and army.regiments.size() > 1
	if _is_company(army):
		Guard.action(_fallback, GameText.label("DISBAND_UNIT"), _stationary(army), disband_requested.emit.bind(_army_id))
	for index in army.regiments.size():
		var regiment: Dictionary = army.regiments[index]
		var side := "→" if index in _fallback_right else "←"
		Guard.action(_fallback, "%s %s · %s" % [side, regiment.name, Guard.describe(regiment)], can_split, _move_fallback_row.bind(index))
	var changed: bool = not _fallback_right.is_empty() and _fallback_right.size() < army.regiments.size()
	Guard.action(_fallback, GameText.label("NEW_UNIT"), changed and can_split, _split_fallback)


func _move_fallback_row(index: int) -> void:
	if index in _fallback_right:
		_fallback_right.remove_at(_fallback_right.find(index))
	else:
		_fallback_right.append(index)
	_present_fallback.call_deferred(_army)


func _split_fallback() -> void:
	reorganize_requested.emit(_army_id, _fallback_right.duplicate(), false, 0)
