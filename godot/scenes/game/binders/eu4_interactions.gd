# SPDX-License-Identifier: GPL-3.0-only
extends Node

const TEMPLATE := "countryreligionview_provincelistitem"
const LIST := "province_listbox"
const StockDialog := preload("res://scenes/save/stock_dialog.gd")
var _view: UiView
var _government: bool
var _rows: Array = []
var _fallback: VBoxContainer
var _pending := false
var _toggle: Button
var _scroll: ScrollContainer


func setup(view: UiView, government: bool) -> void:
	_view = view
	_government = government
	if view.has_control(LIST) and view.runtime.top_level_template(TEMPLATE) != null:
		return
	_scroll = ScrollContainer.new()
	_scroll.custom_minimum_size = Vector2(430, 190)
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_fallback = VBoxContainer.new()
	_fallback.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_scroll.add_child(_fallback)
	if view.root is Container:
		view.root.add_child(_scroll)
	else:
		_toggle = Button.new()
		_toggle.text = tr("CATEGORY_GOVERNMENT" if government else "HEADER_RELIGION") + " ▾"
		_toggle.position = Vector2(290, 66)
		_toggle.toggle_mode = true
		_toggle.toggled.connect(_scroll.set_visible)
		view.root.add_child(_toggle)
		_scroll.position = Vector2(34, 105)
		_scroll.hide()
		view.root.add_child(_scroll)


func matches_commit(change: Dictionary) -> bool:
	var mask := AugustusSession.DIRTY_COURT | AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_SCRIPT | AugustusSession.DIRTY_GOVERNMENT | AugustusSession.DIRTY_TREASURY
	mask |= AugustusSession.DIRTY_GOVERNMENT_MECHANICS if _government else AugustusSession.DIRTY_FAITH | AugustusSession.DIRTY_PAPACY | AugustusSession.DIRTY_PROVINCE_ECO
	return change.get("reset", false) or change.get("date_changed", false) or (int(change.get("domains", 0)) & mask) != 0


func present() -> void:
	var model: Dictionary = GameSession.session.get_country_interactions(_government)
	var rows: Array = model.get("rows", [])
	if rows == _rows and not rows.is_empty():
		return
	_rows = rows
	if _view.has_control("church_power_label"):
		_view.set_visible("church_power_label", false)
		for item: Dictionary in rows:
			if item.get("resource") == "church_power":
				_view.set_visible("church_power_label", true)
				_view.set_text("church_power_label", _amount(item))
				_view.set_tooltip("church_power_label", item.tip)
	if _fallback == null:
		_view.bind_list(LIST, TEMPLATE, rows, _bind_original)
		return
	if _toggle != null:
		_toggle.visible = not rows.is_empty()
		_scroll.visible = _toggle.visible and _toggle.button_pressed
	UiListController.retire_rows(_fallback.get_children(), true)
	for item: Dictionary in rows:
		_fallback.add_child(_line(item))


func _bind_original(row: Control, item: Dictionary) -> void:
	for node in row.get_children():
		if node is Control:
			node.hide()
		if node.name == "Interaction":
			UiListController.retire_rows([node], true)
	var line := _line(item)
	line.name = "Interaction"
	line.size = Vector2(480, 30)
	row.add_child(line)


func _amount(item: Dictionary) -> String:
	var scale := float(item.get("scale", 10))
	return "%.2f / %.2f" % [float(item.value) / scale, float(item.max) / scale]


func _line(item: Dictionary) -> Control:
	var line := HBoxContainer.new()
	var button := Button.new()
	button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	button.alignment = HORIZONTAL_ALIGNMENT_LEFT
	button.clip_text = true
	button.text = item.title
	button.disabled = not item.has("order")
	button.flat = not item.has("cost")
	if item.has("icon"):
		button.icon = _view.runtime.font_cache.texture_for("GFX_" + str(item.icon))
		button.expand_icon = true
	if item.has("order"):
		button.pressed.connect(_submit.bind(item))
	line.add_child(button)
	if item.get("value") != null:
		var meter := ProgressBar.new()
		meter.custom_minimum_size.x = 94
		meter.min_value = item.get("min", 0)
		meter.max_value = item.max
		meter.value = item.value
		line.add_child(meter)
		button.text += "   " + _amount(item)
	elif item.has("cost"):
		var cost := Label.new()
		cost.text = str(item.cost)
		line.add_child(cost)
	var tip := "\n".join(PackedStringArray([item.title, item.get("reason", ""), item.get("tip", "")]))
	GameSession.ui_tooltip_manager.set_text_tooltip(button, tip)
	return line


func _submit(item: Dictionary) -> void:
	if _pending:
		return
	_pending = true
	var result := await GameSession.dispatch_command("country_interaction", item.order)
	_pending = false
	if not is_inside_tree():
		return
	present()
	if not result.ok and _view.root.is_visible_in_tree():
		StockDialog.open_notice(_view.root, item.title, result.message)
