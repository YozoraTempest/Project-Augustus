# SPDX-License-Identifier: GPL-3.0-only
extends Node

const StockDialog := preload("res://scenes/save/stock_dialog.gd")
var _view: UiView
var _government: bool
var _rows: Array = []
var _lines: VBoxContainer
var _pending := false
var _toggle: Button
var _scroll: ScrollContainer


func setup(view: UiView, government: bool, background: TextureRect) -> void:
	_view = view
	_government = government
	_scroll = ScrollContainer.new()
	_scroll.custom_minimum_size = Vector2(430, 190)
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_lines = VBoxContainer.new()
	_lines.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_scroll.add_child(_lines)
	if background == null:
		view.get_control("fallback").add_child(_scroll)
	else:
		var side := VBoxContainer.new()
		background.add_child(side)
		side.set_anchors_preset(Control.PRESET_TOP_RIGHT)
		_toggle = Button.new()
		_toggle.text = GameText.label("HEADER_GOVERNMENT" if government else "HEADER_RELIGION") + " ▾"
		_toggle.toggle_mode = true
		_toggle.toggled.connect(_scroll.set_visible)
		side.add_child(_toggle)
		_scroll.hide()
		side.add_child(_scroll)
	GameSession.ui_refresh.register(self, [view.root], matches_commit, present.unbind(1))


func matches_commit(change: Dictionary) -> bool:
	var mask := AugustusSession.DIRTY_COURT | AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_SCRIPT | AugustusSession.DIRTY_GOVERNMENT | AugustusSession.DIRTY_TREASURY
	mask |= (AugustusSession.DIRTY_GOVERNMENT_MECHANICS | AugustusSession.DIRTY_POLICIES) if _government else AugustusSession.DIRTY_FAITH | AugustusSession.DIRTY_PAPACY | AugustusSession.DIRTY_PROVINCE_ECO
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
	if _toggle != null:
		_toggle.visible = not rows.is_empty()
		_scroll.visible = _toggle.visible and _toggle.button_pressed
	UiListController.retire_rows(_lines.get_children(), true)
	for item: Dictionary in rows:
		_lines.add_child(_line(item))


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
