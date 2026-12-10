# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested
signal focus_requested(army_id: int)
signal unit_selected(id: int)
signal unit_deselected(id: int)
signal disband_requested(army_id: int)
signal command_failed(message: String)
signal retreat_requested(army_id: int)
signal split_requested(army_id: int, count: int)
signal merge_requested(target: int, sources: PackedInt64Array)
signal reorganize_requested(army_id: int, right_indices: PackedInt32Array, select_right: bool, target_id: int)

const REORGANIZATION := preload("res://scenes/game/binders/eu4_army_reorganization.gd")
const TEXT_LAYOUT := preload("res://scenes/game/binders/eu4_economy_art.gd")
const UNIT_SPRITE := "GFX_unit_types_strip"
const KINDS := ["infantry", "cavalry", "artillery"]
const ACTIONS := {
	"goto_siege_button": "查看围城", "allow_attach": "允许友军跟随", "detach_unit_button": "脱离友军",
	"reorganize_units_button": "调整编组", "consolidate_button": "整编兵团", "detach_marines_button": "分离海军陆战队",
	"enable_force_march_button": "强行军", "attacknatives_button": "攻击原住民", "scorch_button": "焦土",
	"burncolony_button": "烧毁殖民地", "enable_rebel_button": "镇压叛乱", "seizecolony_button": "夺取殖民地",
	"refill_garrison_button": "补充守军", "supply_depot_button": "建造补给站", "army_drill_button": "操练",
	"enable_carpet_siege": "分兵围城", "next_unit_button": "下一支军队", "prev_unit_button": "上一支军队",
}
const CARD := [
	"unitpanel_bg_pc", "land_units", "army_professionalism_level", "unit_drill_frame", "unit_morale_bar_bg",
	"unit_morale_frame", "unit_shattered_retreat_icon", "unit_exile_icon", "unitname", "unitstrength_land",
	"leader_button", "no_leader_glow_button", "unitleader", "unitlocation", "unitattrition", "loot_capability_icon", "loot_capability",
	"siege_capability_icon", "siege_capability", "attach_to_transport_button", "conform_to_template_button",
	"unit_attrition_icon", "disbandbutton", "select_army_button", "detach_siege_button", "newunitbutton02",
	"remove_unit_from_selection_button",
]

var native_size := Vector2(515, 548)
var _ui: UiRuntime
var _view: UiView
var _army_id := 0
var _list: ScrollContainer
var _rows: VBoxContainer
var _row_data: Array = []
var _morale: TextureProgressBar
var _morale_green: Texture2D
var _morale_yellow: Texture2D
var _selection_list: ScrollContainer
var _selection_cards: Dictionary = {}
var _selected := PackedInt64Array()
var _org_data: Dictionary
var _reorg := REORGANIZATION.new()
var _reorg_ready := false
var _can_reorganize := false
var _reorg_target_id := 0
var _reorg_target: Dictionary
var _merge_reason := ""
var _can_merge := false
var _army: Dictionary
var _details: Control
var _card: Control
var _right_card: Control
var _right_morale: TextureProgressBar
var _hud_scale := 1.0
var _retreat: TextureButton


func _init() -> void:
	add_child(_reorg)


func setup(directory: String) -> bool:
	if _ui != null:
		return true
	hide()
	if directory.is_empty():
		return false
	var assets := GameSession.assets
	var main := assets.load_ui_document(directory, "interface/unitpanel_main.gui")
	var card := assets.load_ui_document(directory, "interface/unitpanel_card.gui")
	var sub := assets.load_ui_document(directory, "interface/unitpanel_sub.gui")
	if not main.ok or not card.ok or not sub.ok:
		return false
	var panel: Dictionary = main.document.templates.single_unitpanel.duplicate(true)
	var header: Dictionary = main.document.templates.multi_unitpanel.duplicate(true)
	var summary := _spec_child(card.document.templates.unitpanel, "actual").duplicate(true)
	var row: Dictionary = sub.document.templates.subunit_entry.duplicate(true)
	_place_spec(panel, Vector2(2, 56), native_size)
	_place_spec(header, Vector2(83, -58), Vector2(500, 100))
	_place_spec(summary, Vector2(0, -12), Vector2(515, 104))
	panel.children = panel.children.filter(func(child: Dictionary) -> bool:
		return child.name in ACTIONS or child.name in ["regiment_bg", "subunitlist", "rebel_suppression_icon", "rebel_suppression"] or child.name.begins_with("lu_"))
	_place_spec(_spec_child(header, "unitlist"), Vector2(-83, 81), Vector2(513, 473))
	summary.children = summary.children.filter(func(child: Dictionary) -> bool: return child.name in CARD)
	row.children = row.children.filter(func(child: Dictionary) -> bool:
		return child.name in ["band_regiment", "icon_type", "subunit_amount", "subunit_name", "subunit_type", "subunit_drill_frame"])
	_swap_sprite(panel, "regiment_bg", "GFX_ap1_regiment_bg")
	_swap_sprite(summary, "unitpanel_bg_pc", "GFX_ap1_unitpanel_bg")
	_swap_sprite(header, "multiselect_bg", "GFX_ap1_multiselection_bg")
	_as_readonly_text(_spec_child(summary, "unitname"), Vector2(156, 22))
	_as_readonly_text(_spec_child(row, "subunit_name"), Vector2(195, 20))
	_spec_child(row, "subunit_amount").layout.mode.max_size.y = 20
	var types := _spec_child(summary, "land_units")
	for index in range(1, 4):
		var icon := _spec_child(types, "unit%d_type" % index)
		icon.kind = "icon"
		icon.style.sprite = UNIT_SPRITE
		icon.style.frame = index
		icon.style.scale = 0.6
		_spec_child(panel, "lu_unit_type_%d" % index).style.frame = index
	_spec_child(panel, "rebel_suppression_icon").layout.mode.anchor = "UPPER_LEFT"
	_spec_child(panel, "rebel_suppression_icon").layout.mode.position.y = 207
	_spec_child(panel, "subunitlist").layout.mode.position = {"x": 17, "y": 146}
	_spec_child(panel, "subunitlist").layout.mode.size = {"x": 345, "y": 302}
	row.layout.mode.size = {"x": 330, "y": 50}
	for item: Dictionary in row.children:
		item.layout.mode.position.x += 33
	for spec: Dictionary in [panel, summary, header, row]:
		TEXT_LAYOUT.prepare_text(spec)
	var selection_card := summary.duplicate(true)
	for child: Dictionary in selection_card.children:
		child.layout.mode.position.y -= 35
	var document: Dictionary = main.document.duplicate()
	document.coordinate_space = "baseline_1080"
	document.roots = [panel, summary, header]
	document.templates = {"subunit_entry": row, "army_preview": summary, "army_selection": selection_card}
	GameSession.ui_font_cache.use_directory(directory)
	_ui = UiRuntime.new()
	add_child(_ui)
	_ui.open_spec(document, GameSession.ui_font_cache)
	_view = _ui.view
	size = native_size
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	for name in ["regiment_bg", "unitpanel_bg_pc", "multiselect_bg"]:
		_view.get_control(name).mouse_filter = Control.MOUSE_FILTER_STOP
	for label: RichTextLabel in _ui.find_children("*", "RichTextLabel", true, false):
		label.autowrap_mode = TextServer.AUTOWRAP_OFF
	_list = _view.get_control("subunitlist")
	_selection_list = _view.get_control("unitlist")
	_selection_list.hide()
	_rows = _list.get_node("Items")
	_rows.add_theme_constant_override("separation", 0)
	_card = _view.get_control("actual")
	_details = _view.get_control("single_unitpanel")
	_bind_controls()
	_make_morale_bar()
	_retreat = TextureButton.new()
	_retreat.texture_normal = _ui.font_cache.texture_for("GFX_unitpanel_retreat")
	_retreat.position = Vector2(379, 514)
	_retreat.focus_mode = Control.FOCUS_NONE
	_retreat.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_retreat.set_meta("eu4_clicksound", "")
	_retreat.pressed.connect(func(): retreat_requested.emit(_army_id))
	_retreat.hide()
	add_child(_retreat)
	_make_reorganization(directory)
	return true


func present(id: int, selected_ids: PackedInt64Array = PackedInt64Array()) -> void:
	if _ui == null:
		return
	var army := GameSession.backend.get_army_info(id) if id > 0 else {}
	if not army.get("can_command", false):
		_dismiss_reorganization()
		_army_id = 0
		_selected.clear()
		hide()
		return
	var selected := PackedInt64Array([id])
	var armies := {}
	armies[id] = army
	for other in selected_ids:
		if armies.has(other):
			continue
		var other_army := GameSession.backend.get_army_info(other)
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
	var multiple := _selected.size() > 1
	_org_data = GameSession.backend.get_army_organization_info(id)
	_merge_reason = _selection_merge_reason(armies)
	_can_reorganize = _reorg_ready and (_can_merge if multiple else _stationary(army))
	if multiple:
		_can_reorganize = _can_reorganize and _selected.size() == 2
	_set_panel_mode(multiple)
	if multiple:
		_present_selection(armies)
	else:
		_present_summary(army)
		_present_rows(army.regiments)
	var can_split: bool = _org_data.get("can_split", false)
	var reason := _stationary_reason(army)
	_set_action("newunitbutton02", can_split, reason if not reason.is_empty() else str(_org_data.get("split_reason", "")))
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
			show_error(draft_reason if not draft_reason.is_empty() else _loc("UNIT_PANEL") + " · " + _loc("CANCEL"))


func _selection_merge_reason(armies: Dictionary) -> String:
	_can_merge = false
	if _selected.size() < 2:
		return _loc("NO_REORGANISE_SINGLE_UNIT")
	for army: Dictionary in armies.values():
		if army.province != _army.province:
			return _loc("NO_REORGANISE_UNITS_DIFFERENT_LOCATION")
		if not _stationary(army):
			var reason := _stationary_reason(army)
			return reason if not reason.is_empty() else _loc("ARMY_NONE")
	_can_merge = true
	return ""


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
	_details.visible = not multiple and not _reorg.visible
	_card.visible = not multiple or _reorg.visible
	_selection_list.visible = multiple and not _reorg.visible
	if multiple:
		_retreat.hide()
	_view.set_text("desc", "%d %s" % [_selected.size(), GameSession.assets.localise_eu4("ARMIES")])


func show_error(message: String) -> void:
	if _reorg.visible:
		_reorg.show_error(message)
	elif not message.is_empty():
		command_failed.emit(message)


func _bind_controls() -> void:
	var commands := {
		"mergebutton": ["MERGE_UNITS", _merge_selection], "reorganizebutton": ["REORGANISE_UNITS", _reorganize_pair],
		"reorganize_units_button": ["NEW_UNIT", _toggle_reorganization], "newunitbutton02": ["UNIT_SPLIT_HALF", _split_in_half],
		"remove_unit_from_selection_button": ["CLOSE", _close], "deselect_all": ["DESELECT_ALL", _close],
		"select_army_button": ["GOTO", _select_left],
		"disbandbutton": ["DISBAND_UNIT", func(): disband_requested.emit(_army_id)],
	}
	var unavailable := ACTIONS.duplicate()
	unavailable.merge({"leader_button": "指派将领", "detach_siege_button": "分离围城兵团",
		"attach_to_transport_button": "搭乘运输船", "conform_to_template_button": "套用军队模板"})
	for index in range(1, 4):
		unavailable["lu_build_unit_%d_button" % index] = "增募兵团"
	for button: Button in _ui.find_children("*", "Button", true, false):
		button.focus_mode = Control.FOCUS_NONE
		var key: String = button.get_meta("eu4_name")
		if commands.has(key):
			button.tooltip_text = _loc(commands[key][0])
			button.pressed.connect(commands[key][1])
		elif unavailable.has(key):
			button.tooltip_text = unavailable[key] + " · 未开放"
			button.disabled = true
			button.material = GameSession.ui_feedback.disabled_material()
	var locate := _view.get_control("select_army_button") as Button
	locate.text = GameSession.assets.localise_eu4("GOTO")
	_view.set_text("unitleader", GameSession.assets.localise_eu4("NO_LEADER"))
	_view.set_text("desc", "1 " + GameSession.assets.localise_eu4("ARMIES"))
	for name in ["loot_capability", "siege_capability", "rebel_suppression"]:
		_view.set_text(name, "—")


func _present_selection(armies: Dictionary) -> void:
	var host := _selection_list.get_node("Items")
	for id: int in _selection_cards.keys():
		if not armies.has(id):
			var old: Control = _selection_cards[id]
			host.remove_child(old)
			old.queue_free()
			_selection_cards.erase(id)
	for index in _selected.size():
		var id := _selected[index]
		var army: Dictionary = armies[id]
		if not _selection_cards.has(id):
			_selection_cards[id] = _make_selection_card(id, host)
		var entry: Control = _selection_cards[id]
		host.move_child(entry, index)
		_paint_card(entry, army, entry.get_meta("morale"))
		var split := GameSession.backend.get_army_organization_info(id)
		var reason := _stationary_reason(army)
		_set_button(_view.get_control_in(entry, "newunitbutton02"), split.get("can_split", false),
			_loc("UNIT_SPLIT_HALF"), reason if not reason.is_empty() else str(split.get("split_reason", "")))
		_set_button(_view.get_control_in(entry, "disbandbutton"), _stationary(army), _loc("DISBAND_UNIT"), reason)


func _make_selection_card(id: int, host: Node) -> Control:
	var entry := _ui.instance_template("army_selection", host)
	entry.custom_minimum_size.y = 94
	var background := _view.get_control_in(entry, "unitpanel_bg_pc")
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	var title := _view.get_control_in(entry, "unitname")
	title.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	title.gui_input.connect(_on_card_input.bind(id, MOUSE_BUTTON_LEFT))
	for label: RichTextLabel in entry.find_children("*", "RichTextLabel", true, false):
		label.autowrap_mode = TextServer.AUTOWRAP_OFF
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
				button.pressed.connect(_split_selection_army.bind(id))
			"disbandbutton":
				button.pressed.connect(func(): disband_requested.emit(id))
			_:
				_set_button(button, false, "未开放")
	for name in ["loot_capability", "siege_capability"]:
		_view.set_text_in_any(entry, [name], "—")
	entry.set_meta("morale", _add_morale(entry, _morale.texture_under))
	return entry


func _on_card_input(event: InputEvent, id: int, button: MouseButton) -> void:
	if event is InputEventMouseButton and event.button_index == button and not event.pressed:
		get_viewport().set_input_as_handled()
		unit_selected.emit(id)


func _present_summary(army: Dictionary) -> void:
	_paint_card(_card, army, _morale)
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
	_retreat.visible = _retreat.texture_normal != null and army.get("in_battle", false)
	GameSession.ui_tooltip_manager.set_text_tooltip(_retreat, str(army.get("retreat_tooltip", "")),
		str(army.get("retreat_delayed_tooltip", "")))


func _paint_card(card: Control, army: Dictionary, morale: TextureProgressBar) -> void:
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
	if supply != null:
		loss_tip = "%s · %s\n%s: %s" % [supply.date, supply.province_name, _loc("ATTRITION"), _number(supply.loss)]
	for item: Array in [["unitname", army.name, "%s\n%s" % [army.name, army.combat_status]],
			["unitlocation", army.province_name, location_tip],
			["unitstrength_land", _number(army.strength), strength_tip],
			["unitattrition", "—" if supply == null or army.strength == 0 else "%.1f%%" % (100.0 * float(supply.loss) / army.strength),
				loss_tip]]:
		_view.set_text_in_any(card, [item[0]], item[1])
		var label := _view.get_control_in(card, item[0])
		label.mouse_filter = Control.MOUSE_FILTER_PASS
		label.tooltip_text = item[2]
	_view.set_text_in_any(card, ["unitleader"], GameSession.assets.localise_eu4("NO_LEADER"))
	var attrition := _view.get_control_in(card, "unitattrition") as RichTextLabel
	attrition.add_theme_color_override("default_color", Color.PALE_GREEN if supply != null and supply.loss == 0 else Color.WHITE)
	_view.get_control_in(card, "unit_exile_icon").visible = army.get("exiled", false)
	_view.get_control_in(card, "unit_shattered_retreat_icon").visible = army.get("retreating", false)
	for item: Array in [["unit_exile_icon", "UNIT_EXILE_DESC"], ["unit_shattered_retreat_icon", "UNIT_MOVEMENT_RETREATING"]]:
		var icon := _view.get_control_in(card, item[0])
		icon.mouse_filter = Control.MOUSE_FILTER_PASS
		icon.tooltip_text = _loc(item[1])
	morale.texture_progress = _morale_yellow if army.morale_ratio < 0.5 else _morale_green
	morale.value = army.morale_ratio
	morale.tooltip_text = army.morale_tooltip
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
		var row: Control = _rows.get_child(index) if index < _rows.get_child_count() else _ui.instance_template("subunit_entry", _rows)
		row.custom_minimum_size.y = 50
		var data: Dictionary = regiments[index]
		var kind := KINDS.find(str(data.get("kind_id", "")))
		var icon := _view.get_control_in(row, "icon_type") as TextureRect
		icon.texture = _ui.font_cache.inline_icon(UNIT_SPRITE, maxi(1, kind + 1))
		var unit := str(data.kind) if data.unit == null else GameSession.assets.localise_eu4(str(data.unit))
		var title := str(data.name)
		for pair: Array in [["subunit_name", title], ["subunit_type", unit], ["subunit_amount", _number(data.strength)]]:
			var label := _view.get_control_in(row, pair[0]) as RichTextLabel
			label.autowrap_mode = TextServer.AUTOWRAP_OFF
			_view.set_text_in_any(row, [pair[0]], pair[1])
		row.mouse_filter = Control.MOUSE_FILTER_PASS
		row.tooltip_text = "%s · %s\n%s" % [title, unit, _loc("REGIMENT_STRENGTH").replace("$VALUE$", _number(data.strength))]


func _make_morale_bar() -> void:
	var fill := GameSession.assets.resolve_eu4_sprite("GFX_unitpanel_morale_progressbar")
	var yellow := GameSession.assets.resolve_eu4_sprite("GFX_unitpanel_morale_progressbar_yellow")
	_morale_green = _ui.font_cache.texture_from_path(str(fill.get("absolute_path_1", "")))
	_morale_yellow = _ui.font_cache.texture_from_path(str(yellow.get("absolute_path_1", "")))
	var under := _ui.font_cache.texture_from_path(str(fill.get("absolute_path_2", "")))
	_morale = _add_morale(_card, under)


func _add_morale(card: Control, under: Texture2D) -> TextureProgressBar:
	var back := _view.get_control_in(card, "unit_morale_bar_bg")
	var frame := _view.get_control_in(card, "unit_morale_frame")
	var morale := TextureProgressBar.new()
	morale.max_value = 1.0
	morale.step = 0.0
	morale.fill_mode = TextureProgressBar.FILL_BOTTOM_TO_TOP
	morale.mouse_filter = Control.MOUSE_FILTER_STOP
	morale.texture_under = under
	morale.position = back.position - Vector2(0, 2)
	back.get_parent().add_child(morale)
	back.get_parent().move_child(morale, frame.get_index())
	return morale


func _merge_selection() -> void:
	if not _reorg.visible and _can_merge:
		merge_requested.emit(_army_id, _selected.slice(1))


func _make_reorganization(directory: String) -> void:
	_right_card = _ui.instance_template("army_preview", self)
	_right_card.position = _card.position + Vector2(0, 94)
	_right_card.hide()
	for label: RichTextLabel in _right_card.find_children("*", "RichTextLabel", true, false):
		label.autowrap_mode = TextServer.AUTOWRAP_OFF
	for button: Button in _right_card.find_children("*", "Button", true, false):
		button.focus_mode = Control.FOCUS_NONE
		button.disabled = true
		button.material = GameSession.ui_feedback.disabled_material()
	_view.get_control_in(_right_card, "unitpanel_bg_pc").mouse_filter = Control.MOUSE_FILTER_STOP
	_view.get_control_in(_right_card, "select_army_button").pressed.connect(func(): _reorg.commit(true))
	for name in ["unit_shattered_retreat_icon", "unit_exile_icon"]:
		_view.get_control_in(_right_card, name).hide()
	_right_morale = _add_morale(_right_card, _morale.texture_under)
	var pulse := create_tween().set_loops().set_trans(Tween.TRANS_SINE).set_ease(Tween.EASE_IN_OUT)
	pulse.tween_method(_leader_pulse, 0.20, 1.0, 0.85)
	pulse.tween_method(_leader_pulse, 1.0, 0.20, 0.85)
	move_child(_reorg, -1)
	_reorg.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_reorg_ready = _reorg.setup(directory)
	if _reorg_ready:
		_reorg.commit_requested.connect(_commit_reorganization)
		_reorg.draft_changed.connect(_present_draft)


func _leader_pulse(alpha: float) -> void:
	for card in [_card, _right_card]:
		_view.get_control_in(card, "no_leader_glow_button").self_modulate.a = alpha
	for card: Control in _selection_cards.values():
		_view.get_control_in(card, "no_leader_glow_button").self_modulate.a = alpha


func _split_in_half() -> void:
	_split_selection_army(_army_id)


func try_split_selected() -> bool:
	if not is_visible_in_tree() or _selected.size() != 1 or _reorg.visible:
		return false
	return _split_selection_army(_army_id)


func _split_selection_army(id: int) -> bool:
	if _reorg.visible:
		return false
	var data := GameSession.backend.get_army_organization_info(id)
	if data.get("can_split", false):
		split_requested.emit(id, int(data.regiment_count) >> 1)
		return true
	return false


func _select_left() -> void:
	if _reorg.visible:
		_reorg.commit(false)
	else:
		focus_requested.emit(_army_id)


func _toggle_reorganization() -> void:
	if close_reorganization() or not _can_reorganize:
		return
	_reorg_target_id = _selected[1] if _selected.size() == 2 else 0
	_reorg_target = GameSession.backend.get_army_info(_reorg_target_id) if _reorg_target_id > 0 else {}
	show_error("")
	_details.hide()
	_card.show()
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
	var viewport := get_viewport_rect().size
	var army_origin := Vector2(17, 178 if viewport.y < 750 else 208)
	var army_scale := minf(_hud_scale, viewport.y / (army_origin.y + native_size.y))
	var dimensions: Vector2 = REORGANIZATION.NATIVE_SIZE
	var draft_scale := minf(_hud_scale, (viewport.y - 24.0) / dimensions.y)
	var cards_edge := army_origin.x + native_size.x + 10.0
	if _reorg.visible:
		var beside := (viewport.x - 12.0 - cards_edge * army_scale) / dimensions.x
		if beside < draft_scale * 0.8:
			# 窄屏一起缩小摘要和编组窗口，保留两侧摘要的完整点击区。
			var compact := (viewport.x - 12.0) / (cards_edge + dimensions.x)
			army_scale = minf(army_scale, compact)
			draft_scale = minf(draft_scale, compact)
		else:
			draft_scale = minf(draft_scale, beside)
	position = (army_origin * army_scale).round()
	scale = Vector2.ONE * army_scale
	if not _reorg.visible:
		return
	var cards_right := position.x + (native_size.x + 10.0) * army_scale
	var centered := (viewport - dimensions * draft_scale) * 0.5
	var origin := Vector2(maxf(cards_right, centered.x), centered.y).round()
	_reorg.position = get_global_transform().affine_inverse() * origin
	_reorg.scale = Vector2.ONE * (draft_scale / army_scale)


func close_reorganization() -> bool:
	if not _reorg.visible:
		return false
	_reorg.commit()
	return true


func _commit_reorganization(indices: PackedInt32Array, select_right: bool) -> void:
	var current := GameSession.backend.get_army_info(_army_id)
	var target := GameSession.backend.get_army_info(_reorg_target_id) if _reorg_target_id > 0 else {}
	if _stationary(current) and (_reorg_target_id == 0 or _stationary(target)) and _reorg.refresh(current, target):
		reorganize_requested.emit(_army_id, indices, select_right, _reorg_target_id)
	else:
		present(_army_id, _selected)


func finish_reorganization() -> void:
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
	_set_panel_mode(_selected.size() > 1)
	_view.get_control("no_leader_glow_button").show()
	var select_button := _view.get_control("select_army_button") as Button
	select_button.text = GameSession.assets.localise_eu4("GOTO")
	select_button.tooltip_text = _loc("GOTO")
	_set_action("select_army_button", true)
	_set_action("remove_unit_from_selection_button", true)


func _present_draft() -> void:
	_view.set_text("desc", "2 " + GameSession.assets.localise_eu4("ARMIES"))
	_set_action("mergebutton", false)
	_set_action("disbandbutton", false)
	_set_action("newunitbutton02", false)
	_set_action("remove_unit_from_selection_button", false)
	for side in 2:
		var draft: Dictionary = _reorg.summaries[side]
		var card := _card if side == 0 else _right_card
		var morale := _morale if side == 0 else _right_morale
		var empty: bool = draft.count == 0
		var army := _reorg_target if side == 1 and not _reorg_target.is_empty() else _army
		for pair: Array in [["unitname", draft.name], ["unitlocation", _army.province_name],
				["unitleader", GameSession.assets.localise_eu4("NO_LEADER")],
				["unitstrength_land", _number(draft.strength)]]:
			_view.set_text_in_any(card, [pair[0]], pair[1])
		_view.get_control_in(card, "unitname").tooltip_text = draft.name
		_view.get_control_in(card, "unitname").mouse_filter = Control.MOUSE_FILTER_PASS
		for index in range(1, 4):
			_view.set_text_in_any(card, ["unit%d_count" % index], _number(draft.strengths[index - 1]))
		_view.get_control_in(card, "no_leader_glow_button").visible = not empty
		morale.texture_progress = _morale_yellow if army.morale_ratio < 0.5 else _morale_green
		morale.value = 0.0 if empty else army.morale_ratio
		morale.tooltip_text = "" if empty else str(army.morale_tooltip)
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


static func _place_spec(spec: Dictionary, point: Vector2, dimensions: Vector2) -> void:
	spec.layout.mode.position = {"x": point.x, "y": point.y}
	spec.layout.mode.show_position = null
	spec.layout.mode.hide_position = null
	spec.layout.mode.size = {"x": dimensions.x, "y": dimensions.y}
	spec.layout.responsive_rules = []


static func _swap_sprite(spec: Dictionary, child_name: String, sprite: String) -> void:
	_spec_child(spec, child_name).style.sprite = sprite


static func _as_readonly_text(spec: Dictionary, dimensions: Vector2) -> void:
	spec.kind = "text"
	spec.layout.mode.size = {"x": dimensions.x, "y": dimensions.y}
	spec.layout.mode.max_size = {"x": dimensions.x, "y": dimensions.y}


static func _number(amount: int) -> String:
	var digits := str(amount)
	for index in range(digits.length() - 3, 0, -3):
		digits = digits.insert(index, ",")
	return digits
