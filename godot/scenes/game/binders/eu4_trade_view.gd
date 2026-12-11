# SPDX-License-Identifier: GPL-3.0-only
extends Control

const StockDialog := preload("res://scenes/save/stock_dialog.gd")

signal close_requested

var _runtime: UiRuntime
var _fallback_rows: VBoxContainer
var _fallback_list: UiListController
var _refresh_id := 0
var _feedback: AcceptDialog
var _popup: PopupMenu
var _merchant_window: Control
var _selected_node := ""
var _selected_row: Dictionary = {}

func setup(directory: String, shell_origin: Variant = null, document: Dictionary = {}) -> void:
	_popup = PopupMenu.new()
	add_child(_popup)
	if not _open_original(directory, shell_origin, document):
		var panel := PanelContainer.new()
		add_child(panel)
		var content := VBoxContainer.new()
		panel.add_child(content)
		var close := Button.new()
		close.text = GameText.label("CLOSE")
		close.pressed.connect(close_requested.emit)
		content.add_child(close)
		var scroll := ScrollContainer.new()
		scroll.custom_minimum_size = Vector2(440, 420)
		content.add_child(scroll)
		_fallback_rows = VBoxContainer.new()
		scroll.add_child(_fallback_rows)
		var template := Button.new()
		template.hide()
		add_child(template)
		_fallback_list = UiListController.new(_fallback_rows, UiListController.Mode.POOLED, template)
		size = panel.get_combined_minimum_size()
	_refresh_id = GameSession.ui_refresh.register(self, [self], _matches_commit, _refresh)

func _matches_commit(change: Dictionary) -> bool:
	return change.get("date_changed", false) or (int(change.get("domains", 0)) & ~AugustusSession.DIRTY_CLOCK) != 0

func _open_original(directory: String, shell_origin: Variant, declared: Dictionary) -> bool:
	if directory.is_empty() or GameSession.assets == null:
		return false
	var document := declared.duplicate()
	if document.is_empty():
		var loaded := GameSession.assets.load_ui_document(directory, "interface/countrytradeview.gui")
		if not loaded.ok:
			return false
		document = loaded.document.duplicate()
	var templates: Dictionary = document.templates
	for name in ["countrytradeview", "trade_node_item"]:
		if not templates.has(name):
			return false
	document.coordinate_space = "baseline_1080"
	_runtime = UiRuntime.new()
	add_child(_runtime)
	GameSession.ui_font_cache.use_directory(directory)
	if not _runtime.open_spec(document, GameSession.ui_font_cache, "countrytradeview"):
		_runtime.queue_free()
		_runtime = null
		return false
	_runtime.show_window("countrytradeview")
	var view := _runtime.view
	var row_template := _runtime.top_level_template("trade_node_item")
	if row_template != null:
		row_template.custom_minimum_size.y = row_template.size.y
		view.alias_template("trade_row", row_template)
	var bg := view.get_control("domesticpanel_bg")
	if bg == null or not view.get_control("tradenode_list") is ScrollContainer:
		_runtime.queue_free()
		_runtime = null
		return false
	_runtime.focus.position -= shell_origin if shell_origin is Vector2 else _runtime.focus.position + bg.position
	size = (_runtime.focus.position + bg.position + bg.size).max(bg.size)
	bg.mouse_filter = Control.MOUSE_FILTER_STOP
	for slot in ["sort_name", "sort_income", "sort_current_value", "sort_send"]:
		var sort_header := view.get_control(slot) as BaseButton
		if sort_header != null:
			sort_header.disabled = true
			sort_header.focus_mode = Control.FOCUS_NONE
	view.bind_button("close_button", close_requested.emit)
	_merchant_window = view.get_control("send_merchant_window")
	if _merchant_window != null:
		_merchant_window.hide()
		_runtime.layout_resolution_changed.connect(_update_merchant_resolution)
	for name in ["trade_range", "trade_steering", "mercantilism", "privateer", "inland_merchant", "global_tradegoods", "global_trade_power"]:
		for suffix in ["_label", "_icon", "_value"]:
			if view.has_control(name + suffix):
				view.set_visible(name + suffix, false)
	for name in ["promote_mercantilism", "trade_income_from_trade_pie", "trade_pie_overlay",
			"trade_our_embargoes_efficiency_value", "transferring_trade_none", "sort_shield", "sort_trader",
			"sort_income_indicator", "sort_total_power", "sort_current_power"]:
		if view.has_control(name):
			view.set_visible(name, false)
	return true

func motion_definition() -> Control:
	return _runtime.focus if _runtime != null else null

func _refresh(_change: Dictionary) -> void:
	if not is_visible_in_tree() or not GameSession.is_started():
		return
	if _runtime != null:
		var view := _runtime.view
		var budget: Dictionary = GameSession.session.get_trade_panel()
		for entry in [["trade_income_from_trade_value", "monthly_trade"], ["trade_efficiency_value", "trade_modifier_percent"]]:
			if view.has_control(entry[0]):
				view.set_text(entry[0], str(budget.get(entry[1], "")))
		view.bind_keyed_list("tradenode_list", "trade_row", budget.rows, "id", _bind_row)
	elif _fallback_rows != null:
		var rows: Array = GameSession.session.get_trade_overview()
		_fallback_list.bind_items(rows, "id", _bind_fallback_row)

func _bind_fallback_row(button: Button, row: Dictionary, _new: bool) -> void:
	button.text = "%s  %s  %s" % [_name(row.id), row.value, _mission_label(row.mission)]
	_bind_action(button, row)

func _name(id: String) -> String:
	return GameSession.assets.localise_eu4(id)

func _mission_label(mission: String) -> String:
	match mission:
		"Home":
			return GameText.label("TRADEMAP_MAINPORT_TITLE")
		"Collect":
			return GameText.label("TRADE_MISSION_OFFICE")
	if mission.begins_with("→ "):
		return GameText.label("TRADE_STEER").replace("$NAME$", _name(mission.trim_prefix("→ ")))
	return mission

func _bind_row(control: Control, row: Dictionary) -> void:
	var view := _runtime.view
	for entry in [["location", _name(row.id)], ["income", row.collection], ["current_value", row.value], ["total_power", ""], ["current_power", ""]]:
		var label := view.get_control_in(control, entry[0])
		if label is RichTextLabel or label is Label:
			view.set_text_in_any(control, [entry[0]], entry[1])
	for name in ["shield", "goto_tradenode_button", "trader_mission", "income_indicator"]:
		var child := view.get_control_in(control, name)
		if child != null:
			child.hide()
	var send := view.get_control_in(control, "send_merchant") as BaseButton
	if send != null:
		send.tooltip_text = _mission_label(row.mission)
		_bind_action(send, row)

func _bind_action(button: BaseButton, row: Dictionary) -> void:
	if button.has_meta("trade_action"):
		button.pressed.disconnect(button.get_meta("trade_action"))
	var callback := _show_actions.bind(button, row)
	button.set_meta("trade_action", callback)
	button.pressed.connect(callback)
	button.disabled = row.actions.is_empty()

func _show_actions(button: BaseButton, row: Dictionary) -> void:
	if _merchant_window != null and _show_stock_actions(row):
		return
	_popup.clear()
	for callback: Dictionary in _popup.id_pressed.get_connections():
		_popup.id_pressed.disconnect(callback.callable)
	for action: String in row.actions:
		var title := GameText.label("RECALL" if action == "recall" else "TRADE_MISSION_OFFICE")
		if action.begins_with("steer:"):
			title = "%s → %s" % [GameText.label("TRADE_MISSION_TRANSIT"), _name(action.get_slice(":", 1))]
		_popup.add_item(title)
	_popup.id_pressed.connect(func(index: int) -> void: _dispatch(row.id, row.actions[index]))
	_popup.position = Vector2i(button.get_screen_position() + Vector2(0, button.size.y))
	_popup.popup()

func _show_stock_actions(row: Dictionary) -> bool:
	var view := _runtime.view
	var band := "normal"
	for candidate in ["huge", "large"]:
		var rule := _runtime.position_marker("countrytradeview_scaling_" + candidate + "_min_inc", _merchant_window)
		if _runtime.layout_resolution.y >= rule.x:
			band = candidate
			break
	var panel := view.get_control_in(_merchant_window, band)
	if panel == null:
		return false
	var office := view.get_control_in(panel, "office_list") as ScrollContainer
	var transit := view.get_control_in(panel, "transit_list") as ScrollContainer
	var cancel := view.get_control_in(panel, "cancel_button") as BaseButton
	var recall := view.get_control_in(panel, "recall_button") as BaseButton
	if office == null or transit == null or cancel == null or (recall == null and "recall" in row.actions):
		return false
	_selected_node = row.id
	_selected_row = row
	for variant in ["normal", "large", "huge"]:
		var control := view.get_control_in(_merchant_window, variant)
		if control != null:
			control.visible = control == panel
	var backdrop := view.get_control_in(panel, "send_merchant_bg")
	if backdrop != null:
		backdrop.mouse_filter = Control.MOUSE_FILTER_STOP
	view.set_text_in_any(_merchant_window, ["trade_node"], _name(row.id))
	if not cancel.pressed.is_connected(_merchant_window.hide):
		cancel.pressed.connect(_merchant_window.hide)
	if recall != null:
		recall.disabled = not ("recall" in row.actions)
		if not recall.pressed.is_connected(_recall_selected):
			recall.pressed.connect(_recall_selected)
	var collections: Array = []
	var routes: Array = []
	for action: String in row.actions:
		if action == "collect":
			collections.append({"id": action, "title": GameSession.assets.localise_eu4("TRADE_MISSION_OFFICE")})
		elif action.begins_with("steer:"):
			routes.append({"id": action, "title": _name(action.get_slice(":", 1))})
	view.bind_keyed_list("office_list", "", collections, "id", _bind_mission, panel)
	view.bind_keyed_list("transit_list", "", routes, "id", _bind_mission, panel)
	_merchant_window.show()
	return true


func _update_merchant_resolution(_resolution: Vector2) -> void:
	if _merchant_window.visible and not _show_stock_actions(_selected_row):
		_merchant_window.hide()


func _bind_mission(item: BaseButton, action: Dictionary) -> void:
	item.text = action.title
	if item.has_meta("trade_mission_action"):
		item.pressed.disconnect(item.get_meta("trade_mission_action"))
	var callback := _dispatch_selected.bind(action.id)
	item.set_meta("trade_mission_action", callback)
	item.pressed.connect(callback)


func _dispatch_selected(action: String) -> void:
	_dispatch(_selected_node, action)


func _recall_selected() -> void:
	_dispatch(_selected_node, "recall")


func _dispatch(node: String, action: String) -> void:
	var args := {"node": node, "mode": action.get_slice(":", 0)}
	if action.begins_with("steer:"):
		args.target = action.get_slice(":", 1)
	var result := await GameSession.dispatch_command("recall_merchant" if action == "recall" else "set_merchant", args)
	if not result.ok:
		if StockDialog.open(self, "", result.message) == null:
			if _feedback == null:
				_feedback = AcceptDialog.new()
				add_child(_feedback)
			_feedback.dialog_text = result.message
			_feedback.popup_centered()
	else:
		if _merchant_window != null:
			_merchant_window.hide()
		GameSession.ui_refresh.request(_refresh_id)
