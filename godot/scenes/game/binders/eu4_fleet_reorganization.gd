# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal committed(new_id: int)
signal failed(message: String)

const ROWS := preload("res://scenes/game/binders/eu4_army_rows.gd")
const KINDS := ["heavy", "light", "galley", "transport"]
const FRAMES := [4, 5, 6, 7]
const SIDES := ["left", "right"]
const TEMPLATES := ["reorg_entry", "reorg_entry_right"]

var _ui: UiRuntime
var _view: UiView
var _lists: Array[Control] = []
var _fallback_titles: Array[Label] = []
var _fleet: Dictionary
var _right := {}
var _sort: Array[int] = [0, 0]
var _pending := false


func setup(directory: String) -> void:
	mouse_filter = MOUSE_FILTER_IGNORE
	set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	hide()
	if not _mount(directory):
		_make_fallback()
	get_viewport().size_changed.connect(_fit)
	AppSettings.gui_scale_changed.connect(_fit)
	_fit()


func _mount(directory: String) -> bool:
	if directory.is_empty():
		return false
	var main := GameSession.assets.load_ui_document(directory, "interface/reorg_window_main.gui")
	var sub := GameSession.assets.load_ui_document(directory, "interface/reorg_window_sub.gui")
	if not main.ok or not sub.ok or not main.document.templates.has("reorg_window") \
			or not sub.document.templates.has_all(TEMPLATES):
		return false
	var doc: Dictionary = main.document.duplicate()
	var panel: Dictionary = doc.templates.reorg_window.duplicate(true)
	panel.children = panel.children.filter(func(child: Dictionary) -> bool: return child.name != "army_window")
	for child: Dictionary in panel.children:
		if child.name == "reorg_bg":
			child.kind = "icon"
		elif child.name == "naval_window":
			for icon: Dictionary in child.children:
				if icon.name.begins_with("nu_unit_type_") and icon.kind == "button":
					icon.kind = "icon"
					if icon.style.frame == null:
						icon.style.frame = FRAMES[int(icon.name.split("_")[3]) - 1]
	doc.coordinate_space = "baseline_1080"
	doc.roots = [panel]
	doc.templates = {}
	for key: String in TEMPLATES:
		var row: Dictionary = sub.document.templates[key].duplicate(true)
		ROWS.park_at_slot(row)
		row.children = row.children.filter(func(child: Dictionary) -> bool:
			return child.name in ["band_reorg_regiment", "unit_type", "subunit_name", "subunit_type",
				"subunit_strength", "transferbutton"])
		doc.templates[key] = row
	_ui = UiRuntime.new()
	_ui.responsive = true
	add_child(_ui)
	GameSession.ui_font_cache.use_directory(directory)
	_ui.open_spec(doc, GameSession.ui_font_cache)
	var background := _ui.view.get_control("reorg_bg") as TextureRect
	if background == null or background.texture == null:
		_ui.free()
		_ui = null
		return false
	background.mouse_filter = MOUSE_FILTER_STOP
	_view = _ui.view
	for side in 2:
		var suffix: String = SIDES[side]
		var list := _ui.view.get_control(suffix + "_list") as ScrollContainer
		_lists.append(list)
		ROWS.fit_clip(list, _ui.top_level_template(TEMPLATES[side]), true)
		list.set_meta("ui_list_row_origin_marker", ROWS.ROW_GUTTER)
		_ui.view.bind_button("sort_type_" + suffix, _sort_side.bind(side, 1))
		_ui.view.bind_button("sort_condition_" + suffix, _sort_side.bind(side, 2))
		_ui.view.bind_button("select_button_" + suffix, _commit.bind(side == 1))
		for kind in KINDS.size():
			var key := "naval_transfer_%s%d" % [suffix, kind + 1]
			_ui.view.bind_button(key, _transfer_kind.bind(side, KINDS[kind]))
			_ui.view.get_control(key).tooltip_text = GameSession.assets.localisation_source("UNIT_REORG_TRANSFER").get_slice("\n", 0)
	_ui.view.bind_button("closebutton", _commit)
	return true


func _make_fallback() -> void:
	var panel := PanelContainer.new()
	add_child(panel)
	panel.set_anchors_and_offsets_preset(PRESET_CENTER, PRESET_MODE_MINSIZE)
	var body := VBoxContainer.new()
	var columns := HBoxContainer.new()
	panel.add_child(body)
	body.add_child(columns)
	for side in 2:
		var col := VBoxContainer.new()
		columns.add_child(col)
		var heading := Label.new()
		col.add_child(heading)
		_fallback_titles.append(heading)
		var list := VBoxContainer.new()
		list.set_meta("eu4_name", SIDES[side] + "_list")
		col.add_child(list)
		_lists.append(list)
	_view = UiView.new(panel)
	var confirm := Button.new()
	confirm.text = tr("AUG_CONFIRM_FLEET_REORGANIZATION")
	body.add_child(confirm)
	confirm.pressed.connect(_commit)
	var cancel := Button.new()
	cancel.text = GameText.label("CANCEL")
	body.add_child(cancel)
	cancel.pressed.connect(dismiss)


func _fit() -> void:
	if _ui == null:
		return
	for list: ScrollContainer in _lists:
		ROWS.place_list(list, false)
	_ui.fit_window(get_viewport_rect().size, AppSettings.gui_scale)
	for list: ScrollContainer in _lists:
		ROWS.place_list(list, true)


func begin(fleet: Dictionary) -> void:
	_fleet = fleet
	_right.clear()
	for list: Control in _lists:
		if list is ScrollContainer:
			list.scroll_vertical = 0
	show()
	_render()


func refresh(fleet: Dictionary) -> void:
	if not visible or _pending:
		return
	if fleet.is_empty() or fleet.id != _fleet.id or fleet.province != _fleet.province \
			or fleet.ships.size() != _fleet.ships.size() or fleet.engaged or fleet.retreating or fleet.has("next"):
		dismiss()
		return
	for index in fleet.ships.size():
		if fleet.ships[index].id != _fleet.ships[index].id:
			dismiss()
			return
	if _fleet != fleet:
		_fleet = fleet
		_render()


func dismiss() -> bool:
	if not visible:
		return false
	if not _pending:
		hide()
	return true


func _sort_side(side: int, by: int) -> void:
	_sort[side] = -by if _sort[side] == by else by
	_render()


func _transfer_kind(side: int, kind: String) -> void:
	if _pending:
		return
	for ship: Dictionary in _fleet.ships:
		if ship.kind == kind and int(_right.has(ship.id)) == side:
			if side == 1:
				_right.erase(ship.id)
			else:
				_right[ship.id] = true
	_render()


func _transfer_one(id: int) -> void:
	if _pending:
		return
	if _right.has(id):
		_right.erase(id)
	else:
		_right[id] = true
	_render()


func _render() -> void:
	for side in 2:
		var items: Array = _fleet.ships.filter(func(ship: Dictionary) -> bool: return int(_right.has(ship.id)) == side)
		var order := _sort[side]
		if order != 0:
			items.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
				var x: int = KINDS.find(a.kind) if absi(order) == 1 else a.hull
				var y: int = KINDS.find(b.kind) if absi(order) == 1 else b.hull
				return a.id < b.id if x == y else (x < y if order > 0 else x > y))
		var title := tr("AUG_FLEET_ID").format({"id": _fleet.id}) if side == 0 else tr("AUG_NEW_FLEET")
		var suffix: String = SIDES[side]
		var list_name := suffix + "_list"
		if _ui == null:
			_fallback_titles[side].text = title
			_view.bind_keyed_list(list_name, "", items, "id", _bind_fallback_ship)
			continue
		_view.set_text("unitname_%d" % (side + 1), title)
		_view.bind_keyed_list(list_name, TEMPLATES[side], items, "id", _bind_ship)
		var counts := [0, 0, 0, 0]
		for ship: Dictionary in items:
			counts[KINDS.find(ship.kind)] += 1
		for kind in counts.size():
			_ui.view.set_text("nu_unit_type_%d_count_%s" % [kind + 1, suffix], str(counts[kind]))
			_set_enabled("naval_transfer_%s%d" % [suffix, kind + 1], counts[kind] > 0)
		_set_enabled("select_button_" + suffix, not items.is_empty())


func _bind_fallback_ship(row: Button, ship: Dictionary, fresh: bool) -> void:
	row.text = "%s · %.1f%% %s" % [ship.name, ship.hull / 10.0, "←" if _right.has(ship.id) else "→"]
	if fresh:
		row.set_meta("eu4_name", "transferbutton")
		_view.bind_button_in_any(row, ["transferbutton"], _transfer_one.bind(ship.id))


func _bind_ship(row: Control, ship: Dictionary, fresh: bool) -> void:
	var view := _ui.view
	view.set_text_in_any(row, ["subunit_name"], ship.name)
	view.set_text_in_any(row, ["subunit_type"], GameSession.assets.localise_eu4(_class_key(ship.kind)))
	view.set_text_in_any(row, ["subunit_strength"], "%.1f%%" % (ship.hull / 10.0))
	row.tooltip_text = tr("AUG_SHIP_CONDITION").format({
		"hull": "%.1f%%" % (ship.hull / 10.0),
		"morale": GameText.label("MORALE"), "current": "%.1f%%" % (ship.morale / 10.0),
	})
	if fresh:
		var icon := view.get_control_in(row, "unit_type") as TextureRect
		icon.texture = _ui.font_cache.inline_icon(str(icon.get_meta("eu4_sprite")), FRAMES[KINDS.find(ship.kind)])
		var transfer := view.get_control_in(row, "transferbutton") as Button
		view.bind_button_in_any(row, ["transferbutton"], _transfer_one.bind(ship.id))
		transfer.tooltip_text = tr("AUG_TRANSFER_SHIP")


func _set_enabled(key: String, enabled: bool) -> void:
	var button := _ui.view.get_control(key) as Button
	button.disabled = not enabled
	button.material = null if enabled else GameSession.ui_feedback.disabled_material()


func _commit(select_right := false) -> void:
	if _pending:
		return
	if _right.is_empty():
		hide()
		return
	_pending = true
	var result := await GameSession.dispatch_command("split_fleet", {
		"fleet_id": _fleet.id, "ships": PackedInt64Array(_right.keys())})
	_pending = false
	if not result.ok:
		failed.emit(result.message)
		return
	hide()
	GameSession.ui_feedback.play_cue("split_army_fleet")
	committed.emit(int(result.outcome.get("new_fleet_id", 0)) if select_right else 0)


func _class_key(kind: String) -> String:
	match kind:
		"heavy": return "BIGSHIP"
		"light": return "SMALLSHIP"
		_: return kind.to_upper()
