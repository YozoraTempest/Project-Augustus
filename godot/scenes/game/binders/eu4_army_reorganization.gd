# SPDX-License-Identifier: GPL-3.0-only
extends Control

const UiValue := preload("res://ui/runtime/ui_value.gd")
const Guard := preload("res://scenes/game/binders/eu4_guard_rows.gd")

signal draft_changed
signal commit_requested(right_indices: PackedInt32Array, select_right: bool)

const ARMY_ROWS := preload("res://scenes/game/binders/eu4_army_rows.gd")
const KINDS := ["infantry", "cavalry", "artillery"]
const SIDES := ["left", "right"]
const TEMPLATES := ["reorg_entry", "reorg_entry_right"]

var summaries: Array[Dictionary] = [{}, {}]
var _armies: Array[Dictionary] = [{}, {}]
var _regiments: Array = []
var _right := PackedByteArray()
var _ui: UiRuntime
var _panel: Control
var _background: Control
var _lists: Array[ScrollContainer] = []
var _rows: Array[Dictionary] = [{}, {}]
var _error: Label


func _init() -> void:
	hide()


func setup(directory: String) -> bool:
	if directory.is_empty():
		return false
	var assets := GameSession.assets
	var main := assets.load_ui_document(directory, "interface/reorg_window_main.gui")
	var sub := assets.load_ui_document(directory, "interface/reorg_window_sub.gui")
	if not main.ok or not sub.ok:
		return false
	if not main.document.templates.has("reorg_window") or not sub.document.templates.has_all(TEMPLATES):
		return false
	return _mount(main.document, sub.document)


func _mount(main: Dictionary, sub: Dictionary) -> bool:
	var panel: Dictionary = main.templates.reorg_window.duplicate(true)
	panel.children = panel.children.filter(func(child: Dictionary) -> bool: return child.name != "naval_window")
	for spec: Dictionary in panel.children:
		match spec.name:
			"reorg_bg":
				spec.kind = "icon"
			"sort_type_left", "sort_condition_left", "sort_type_right", "sort_condition_right":
				spec.interaction.tooltip_key = ""
			"army_window":
				for item: Dictionary in spec.children:
					if item.name.begins_with("lu_unit_type_") and item.kind == "button":
						item.kind = "icon"
						if item.style.frame == null:
							item.style.frame = int(item.name.split("_")[3])
	var document := main.duplicate()
	document.coordinate_space = "baseline_1080"
	document.roots = [panel]
	for spec: Dictionary in sub.roots:
		if spec.name in ["unitlist_start", "unitlist_offset"]:
			document.roots.append(spec)
	document.templates = {}
	for side in 2:
		var row: Dictionary = sub.templates[TEMPLATES[side]].duplicate(true)
		ARMY_ROWS.park_at_slot(row)
		row.children = row.children.filter(func(child: Dictionary) -> bool:
			return child.name in ["band_reorg_regiment", "band_reorg_regiment_revolutionary_guard", "unit_type", "subunit_drill", "subunit_drill_frame",
				"subunit_name", "subunit_type", "subunit_strength", "transferbutton"])
		document.templates[row.name] = row
	_ui = UiRuntime.new()
	_ui.responsive = true
	add_child(_ui)
	_ui.open_spec(document, GameSession.ui_font_cache)
	_panel = _ui.view.get_control("reorg_window")
	_background = _ui.view.get_control("reorg_bg")
	_background.mouse_filter = Control.MOUSE_FILTER_STOP
	for side in 2:
		var suffix: String = SIDES[side]
		var list := _ui.view.get_control(suffix + "_list") as ScrollContainer
		_lists.append(list)
		var template := _ui.top_level_template(TEMPLATES[side])
		ARMY_ROWS.fit_clip(list, template, true)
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
	_error.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	var error_color := UiValue.palette(_ui.view.get_control("reorg_label"), "negative")
	if error_color != Color.TRANSPARENT:
		_error.add_theme_color_override("font_color", error_color)
	_error.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_error.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_panel.add_child(_error)
	return true


func draft_start() -> Vector2:
	return _ui.position_marker("unitlist_start")


func mount_right_card(card: Control, draft_slot: Control) -> bool:
	return draft_start().is_finite() and _ui.place_template(card, draft_slot, null, PackedStringArray(["unitlist_offset"]))


func fit_window(viewport: Vector2, factor: float) -> Rect2:
	for list in _lists:
		ARMY_ROWS.place_list(list, false)
	_ui.fit_window(viewport, factor)
	for list in _lists:
		ARMY_ROWS.place_list(list, true)
	var close := _ui.view.get_control("closebutton")
	var title := _ui.view.get_control("reorg_label")
	_error.size = title.size
	_error.position = Vector2(title.position.x, close.position.y - _error.size.y)
	return Rect2((_panel.position + _background.position) * factor, _background.size * factor)


func anchor_point(viewport: Vector2) -> Vector2:
	return viewport * Vector2(_panel.anchor_left, _panel.anchor_top)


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
			row.get_parent().hide()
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
	for side in 2:
		for row: Control in _rows[side].values():
			Guard.regiment(_ui, row, {}, true)
			row.tooltip_text = ""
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
	var names := [str(_armies[0].name), str(_armies[1].get("name", tr("AUG_NEW_ARMY")))]
	for side in 2:
		var suffix: String = SIDES[side]
		var counts := [0, 0, 0]
		var strengths := [0, 0, 0]
		var count := 0
		var strength := 0
		var drill := 0
		var known := true
		var host := _lists[side].get_node("Items")
		for index in _right.size():
			var row: Control = _rows[side].get(index)
			if _right[index] != side:
				if row != null:
					Guard.regiment(_ui, row, {}, true)
					row.get_parent().hide()
				continue
			var regiment: Dictionary = _regiments[index]
			var kind := KINDS.find(regiment.kind_id)
			if kind >= 0:
				counts[kind] += 1
				strengths[kind] += regiment.strength
			strength += regiment.strength
			known = known and regiment.has("drill_milli")
			drill += int(regiment.get("drill_milli", 0))
			if row == null:
				row = ARMY_ROWS.mount_template(_ui, TEMPLATES[side], _lists[side])
				_rows[side][index] = row
				_setup_row(row, index)
			_bind_regiment(row, regiment)
			Guard.regiment(_ui, row, regiment, true)
			row.get_parent().show()
			host.move_child(row.get_parent(), count)
			count += 1
			view.set_text_in_any(row, ["subunit_strength"], number(regiment.strength))
		summaries[side] = {"name": names[side], "count": count, "strength": strength, "strengths": strengths, "average": floori(float(drill) / count) if known and count > 0 else -1}
		view.set_text("unitname_%d" % (side + 1), names[side])
		for kind in KINDS.size():
			view.set_text("lu_unit_type_%d_count_%s" % [kind + 1, suffix], number(counts[kind]))
			view.set_text("lu_unit_type_%d_value_%s" % [kind + 1, suffix], number(strengths[kind]))
			_set_enabled("land_transfer_%s%d" % [suffix, kind + 1], counts[kind] > 0)
		_set_enabled("select_button_" + suffix, count > 0)
	draft_changed.emit()


func _setup_row(row: Control, index: int) -> void:
	var view := _ui.view
	row.set_meta("regiment_index", index)
	row.mouse_filter = Control.MOUSE_FILTER_PASS
	var transfer := view.get_control_in(row, "transferbutton") as Button
	transfer.focus_mode = Control.FOCUS_NONE
	transfer.tooltip_text = GameSession.assets.localisation_source("TRANSFER_SUB_DRO")
	transfer.pressed.connect(_transfer_one.bind(index))


func _bind_regiment(row: Control, regiment: Dictionary) -> void:
	var view := _ui.view
	var kind := KINDS.find(regiment.kind_id)
	var icon := view.get_control_in(row, "unit_type") as TextureRect
	icon.texture = _ui.font_cache.inline_icon(str(icon.get_meta("eu4_sprite")), maxi(1, kind + 1))
	var unit := str(regiment.kind) if regiment.unit == null else GameSession.assets.localise_eu4(str(regiment.unit))
	view.set_text_in_any(row, ["subunit_name"], regiment.name)
	view.set_text_in_any(row, ["subunit_type"], unit)
	row.tooltip_text = "%s\n%s" % [regiment.name, unit + " · " + Guard.describe(regiment)]


func _bind(key: String, action: Callable) -> Button:
	var button := _ui.view.get_control(key) as Button
	button.focus_mode = Control.FOCUS_NONE
	button.pressed.connect(action)
	return button


func _set_enabled(key: String, enabled: bool) -> void:
	var button := _ui.view.get_control(key) as Button
	button.disabled = not enabled
	button.material = null if enabled else GameSession.ui_feedback.disabled_material()


static func number(amount: int) -> String:
	var digits := str(amount)
	for index in range(digits.length() - 3, 0, -3):
		digits = digits.insert(index, ",")
	return digits
