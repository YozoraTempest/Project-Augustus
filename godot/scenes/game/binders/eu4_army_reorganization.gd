# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal draft_changed
signal commit_requested(right_indices: PackedInt32Array, select_right: bool)

const NATIVE_SIZE := Vector2(762, 565)
const TEXT_LAYOUT := preload("res://scenes/game/binders/eu4_economy_art.gd")
const KINDS := ["infantry", "cavalry", "artillery"]
const SIDES := ["left", "right"]
const TEMPLATES := ["reorg_entry", "reorg_entry_right"]

var summaries: Array[Dictionary] = [{}, {}]
var _armies: Array[Dictionary] = [{}, {}]
var _regiments: Array = []
var _right := PackedByteArray()
var _ui: UiRuntime
var _lists: Array[ScrollContainer] = []
var _rows: Array[Dictionary] = [{}, {}]
var _error: Label


func _init() -> void:
	hide()


func setup(directory: String) -> bool:
	var assets := GameSession.assets
	var main := assets.load_ui_document(directory, "interface/reorg_window_main.gui")
	var sub := assets.load_ui_document(directory, "interface/reorg_window_sub.gui")
	if not main.ok or not sub.ok:
		return false
	var panel: Dictionary = main.document.templates.reorg_window.duplicate(true)
	_place(panel, Vector2.ZERO, NATIVE_SIZE)
	panel.children = panel.children.filter(func(child: Dictionary) -> bool: return child.name != "naval_window")
	for spec: Dictionary in panel.children:
		match spec.name:
			"reorg_bg":
				spec.kind = "icon"
			"reorg_label":
				_place(spec, Vector2(125, 8), Vector2(512, 30))
			"unitname_1", "unitname_2":
				_place(spec, Vector2(65 if spec.name == "unitname_1" else 424, 32), Vector2(260, 23))
				spec.style.font = "vic_18"
			"closebutton":
				_place(spec, Vector2(310, 526))
			"select_button_left", "select_button_right":
				_place(spec, Vector2(100 if spec.name == "select_button_left" else 459, 526))
			"left_list", "right_list":
				_place(spec, Vector2(32 if spec.name == "left_list" else 391, 157), Vector2(339, 364))
			"sort_type_left", "sort_condition_left", "sort_type_right", "sort_condition_right":
				spec.interaction.tooltip_key = ""
			"army_window":
				for item: Dictionary in spec.children:
					if item.name.begins_with("lu_unit_type_") and item.kind == "button":
						item.kind = "icon"
						item.style.frame = int(item.name.split("_")[3])
	TEXT_LAYOUT.prepare_text(panel)
	var document: Dictionary = main.document.duplicate()
	document.coordinate_space = "baseline_1080"
	document.roots = [panel]
	document.templates = {}
	for side in 2:
		var row: Dictionary = sub.document.templates[TEMPLATES[side]].duplicate(true)
		_place(row, Vector2.ZERO, Vector2(321, 36))
		row.children = row.children.filter(func(child: Dictionary) -> bool:
			return child.name in ["band_reorg_regiment", "unit_type", "subunit_drill_frame",
				"subunit_name", "subunit_type", "subunit_strength", "transferbutton"])
		TEXT_LAYOUT.prepare_text(row)
		for item: Dictionary in row.children:
			item.layout.mode.position.x += 20 if side == 0 else 15
			match item.name:
				"subunit_name", "subunit_type":
					item.layout.mode.max_size = {"x": 174 if side == 0 else 155, "y": 20}
					if item.name == "subunit_name":
						item.layout.mode.position.y = 1
				"subunit_strength":
					_place(item, Vector2(200 if side == 0 else 230, 10), Vector2(67, 22))
		document.templates[row.name] = row
	_ui = UiRuntime.new()
	add_child(_ui)
	size = NATIVE_SIZE
	_ui.open_spec(document, GameSession.ui_font_cache)
	_ui.view.get_control("reorg_window").mouse_filter = Control.MOUSE_FILTER_STOP
	for label: RichTextLabel in _ui.find_children("*", "RichTextLabel", true, false):
		label.autowrap_mode = TextServer.AUTOWRAP_OFF
	for side in 2:
		var suffix: String = SIDES[side]
		_lists.append(_ui.view.get_control(suffix + "_list") as ScrollContainer)
		for heading in ["sort_type_", "sort_condition_"]:
			var button := _ui.view.get_control(heading + suffix) as Button
			button.mouse_filter = Control.MOUSE_FILTER_IGNORE
			button.focus_mode = Control.FOCUS_NONE
		_bind("select_button_" + suffix, _select.bind(side))
		for kind in KINDS.size():
			var button := _bind("land_transfer_%s%d" % [suffix, kind + 1], _transfer_kind.bind(side, kind))
			button.tooltip_text = GameSession.assets.localisation_source("UNIT_REORG_TRANSFER").get_slice("\n", 0)
	_bind("closebutton", commit)
	_error = Label.new()
	_error.position = Vector2(165, 495)
	_error.size = Vector2(432, 24)
	_error.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_error.add_theme_color_override("font_color", Color(1.0, 0.73, 0.61))
	_error.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_error.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_error)
	return true


func begin(army: Dictionary, target: Dictionary = {}) -> void:
	_armies = [army, target]
	_regiments = army.regiments + target.get("regiments", [])
	_right.resize(_regiments.size())
	for index in _right.size():
		_right[index] = int(index >= army.regiments.size())
	for side in 2:
		_lists[side].scroll_vertical = 0
		for index: int in _rows[side]:
			var row: Control = _rows[side][index]
			row.hide()
			if index < _regiments.size():
				_bind_regiment(row, _regiments[index])
	show_error("")
	show()
	_render()


func refresh(army: Dictionary, target: Dictionary = {}) -> bool:
	var armies: Array[Dictionary] = [army, target]
	for side in 2:
		var old := _armies[side]
		var current := armies[side]
		if current.get("id") != old.get("id") or current.get("province") != old.get("province"):
			return false
		var before: Array = old.get("regiments", [])
		var after: Array = current.get("regiments", [])
		if before.size() != after.size():
			return false
		for index in before.size():
			if before[index].unit != after[index].unit or before[index].kind_id != after[index].kind_id or before[index].name != after[index].name:
				return false
	if armies != _armies:
		_armies = armies
		_regiments = army.regiments + target.get("regiments", [])
		_render()
	return true


func dismiss() -> void:
	hide()
	_armies = [{}, {}]
	_regiments = []
	_right.clear()


func show_error(message: String) -> void:
	_error.text = message
	_error.tooltip_text = message
	_error.mouse_filter = Control.MOUSE_FILTER_STOP if not message.is_empty() else Control.MOUSE_FILTER_IGNORE
	_error.visible = not message.is_empty()


func commit(select_right := false) -> void:
	var indices := PackedInt32Array()
	for index in _right.size():
		if _right[index] == 1:
			indices.append(index)
	commit_requested.emit(indices, select_right)


func _select(side: int) -> void:
	if summaries[side].count > 0:
		commit(side == 1)


func _transfer_kind(side: int, kind: int) -> void:
	for index in _right.size():
		if _right[index] == side and _regiments[index].kind_id == KINDS[kind]:
			_right[index] = 1 - side
	_render()


func _transfer_one(index: int) -> void:
	_right[index] = 1 - _right[index]
	_render()


func _render() -> void:
	var view := _ui.view
	var names := [str(_armies[0].name), str(_armies[1].get("name", GameSession.assets.localisation_source("NEW_UNIT")))]
	for side in 2:
		var suffix: String = SIDES[side]
		var counts := [0, 0, 0]
		var strengths := [0, 0, 0]
		var count := 0
		var strength := 0
		var host := _lists[side].get_node("Items")
		for index in _right.size():
			var row: Control = _rows[side].get(index)
			if _right[index] != side:
				if row != null:
					row.hide()
				continue
			var regiment: Dictionary = _regiments[index]
			var kind := KINDS.find(regiment.kind_id)
			if kind >= 0:
				counts[kind] += 1
				strengths[kind] += regiment.strength
			strength += regiment.strength
			if row == null:
				row = _ui.instance_template(TEMPLATES[side], host)
				_rows[side][index] = row
				_setup_row(row, index)
				_bind_regiment(row, regiment)
			row.show()
			host.move_child(row, count)
			count += 1
			view.set_text_in_any(row, ["subunit_strength"], number(regiment.strength))
		summaries[side] = {"name": names[side], "count": count, "strength": strength, "strengths": strengths}
		view.set_text("unitname_%d" % (side + 1), names[side])
		for kind in KINDS.size():
			view.set_text("lu_unit_type_%d_count_%s" % [kind + 1, suffix], number(counts[kind]))
			view.set_text("lu_unit_type_%d_value_%s" % [kind + 1, suffix], number(strengths[kind]))
			_set_enabled("land_transfer_%s%d" % [suffix, kind + 1], counts[kind] > 0)
		_set_enabled("select_button_" + suffix, count > 0)
	draft_changed.emit()


func _setup_row(row: Control, index: int) -> void:
	var view := _ui.view
	row.custom_minimum_size.y = 36
	row.set_meta("regiment_index", index)
	for label: RichTextLabel in row.find_children("*", "RichTextLabel", true, false):
		label.autowrap_mode = TextServer.AUTOWRAP_OFF
	row.mouse_filter = Control.MOUSE_FILTER_PASS
	var transfer := view.get_control_in(row, "transferbutton") as Button
	transfer.focus_mode = Control.FOCUS_NONE
	transfer.tooltip_text = GameSession.assets.localisation_source("TRANSFER_SUB_DRO")
	transfer.pressed.connect(_transfer_one.bind(index))


func _bind_regiment(row: Control, regiment: Dictionary) -> void:
	var view := _ui.view
	var kind := KINDS.find(regiment.kind_id)
	var icon := view.get_control_in(row, "unit_type") as TextureRect
	icon.texture = _ui.font_cache.inline_icon("GFX_unit_types_strip", maxi(1, kind + 1))
	var unit := str(regiment.kind) if regiment.unit == null else GameSession.assets.localise_eu4(str(regiment.unit))
	view.set_text_in_any(row, ["subunit_name"], regiment.name)
	view.set_text_in_any(row, ["subunit_type"], unit)
	row.tooltip_text = "%s\n%s" % [regiment.name, unit]


func _bind(key: String, action: Callable) -> Button:
	var button := _ui.view.get_control(key) as Button
	button.focus_mode = Control.FOCUS_NONE
	button.pressed.connect(action)
	return button


func _set_enabled(key: String, enabled: bool) -> void:
	var button := _ui.view.get_control(key) as Button
	button.disabled = not enabled
	button.material = null if enabled else GameSession.ui_feedback.disabled_material()


static func _place(spec: Dictionary, point: Vector2, dimensions := Vector2.ZERO) -> void:
	spec.layout.mode.position = {"x": point.x, "y": point.y}
	spec.layout.mode.anchor = "UPPER_LEFT"
	if dimensions != Vector2.ZERO:
		spec.layout.mode.size = {"x": dimensions.x, "y": dimensions.y}


static func number(amount: int) -> String:
	var digits := str(amount)
	for index in range(digits.length() - 3, 0, -3):
		digits = digits.insert(index, ",")
	return digits
