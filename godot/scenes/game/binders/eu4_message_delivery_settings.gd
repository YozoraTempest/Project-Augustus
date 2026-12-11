# SPDX-License-Identifier: GPL-3.0-only
extends Node

signal closed
signal save_failed(error: Error)

const Delivery := preload("res://scenes/game/binders/eu4_message_delivery.gd")
const WINDOW := "menu_message_settings"
const ROW := "message_entry"
const CATEGORIES := {"all": "01", "diplomacy": "03", "military": "08"}

var _runtime: UiRuntime
var _window: Control
var _background: TextureRect
var _list: ScrollContainer
var _search: LineEdit
var _fallback: AcceptDialog
var _fallback_rows: VBoxContainer
var _rows: Array[Dictionary] = []
var _category := "all"
var _query := ""
var _has_log := false


func setup(runtime: UiRuntime, has_log: bool) -> void:
	_runtime = runtime
	_has_log = has_log
	_window = runtime.find_named(WINDOW, runtime)
	if _window != null:
		_background = runtime.find_named("messagesettings_bg", _window) as TextureRect
		_list = runtime.find_named("settings", _window) as ScrollContainer
		_search = runtime.find_named("search_edit", _window) as LineEdit
	var row := runtime.top_level_template(ROW) if _window != null else null
	if _background == null or _background.texture == null or _list == null or row == null or _search == null:
		if _window != null:
			_window.hide()
		_window = null
		_setup_fallback()
		return
	var close := _control("close") as Button
	close.pressed.connect(_close)
	var key := OS.find_keycode_from_string(str(close.get_meta("eu4_shortcut", "")))
	if key != KEY_NONE:
		var event := InputEventKey.new()
		event.keycode = key
		close.shortcut = Shortcut.new()
		close.shortcut.events = [event]
	_control("reset").pressed.connect(_save.bind({}))
	_control("button_search").pressed.connect(_apply_search)
	_search.text_submitted.connect(func(_text: String) -> void: _apply_search())
	_control("button_clear").pressed.connect(_clear_search)
	var visible_controls := ["messagesettings_bg", "settings", "messagesettings_label", "close", "close_label",
		"reset", "reset_label", "search_edit", "header_search", "button_search", "button_clear"]
	for category: String in CATEGORIES:
		var button := _control(category) as Button
		var caption_name: String = "messagesettings_label_" + CATEGORIES[category]
		var caption := _control(caption_name) as RichTextLabel
		if button != null:
			if caption != null and not caption.get_parsed_text().is_empty() and button.get_rect().intersects(caption.get_rect()):
				button.text = ""
				caption.mouse_filter = Control.MOUSE_FILTER_IGNORE
			button.pressed.connect(_set_category.bind(category))
		visible_controls.append_array([category, caption_name])
	for route: int in _routes():
		var name := "messageicon_%s_all" % Delivery.ROUTES[route][2]
		var button := _control(name) as Button
		if button != null:
			button.tooltip_text = "%s · %s" % [Delivery.label_for(Delivery.ROUTES[route]),
				GameSession.assets.localise_eu4("DIPLOMACY_FILTER_ALL")]
			button.pressed.connect(_toggle.bind(route, ""))
		visible_controls.append(name)
	for child: Control in _window.get_children():
		if child.get_meta("eu4_name", "") not in visible_controls:
			child.hide()
	# 原版行模板的可见控件画在行原点上方一个行高，移到滚动内容的第一行内。
	row.custom_minimum_size.y = row.size.y
	for child: Control in row.get_children():
		child.position.y += row.size.y
	_window.hide()


func open() -> void:
	_relist()
	if _window != null:
		_window.show()
		_control("close").grab_focus()
	else:
		_fallback.popup_centered()


func art_size() -> Vector2:
	return _background.size if _window != null and _window.visible else Vector2.ZERO


func _close() -> void:
	_window.hide()
	closed.emit()


func _control(key: String) -> Control:
	return _runtime.find_named(key, _window)


func _routes() -> Array:
	return Delivery.ROUTES.keys() if _has_log else [Delivery.POPUP, Delivery.PAUSE_POPUP]


func _set_category(category: String) -> void:
	_category = category
	_relist()


func _clear_search() -> void:
	_search.clear()
	_apply_search()


func _apply_search() -> void:
	_query = _search.text.strip_edges().to_lower()
	_relist()


func _relist() -> void:
	_rows.clear()
	for kind: String in Delivery.TYPES:
		var definition: Array = Delivery.TYPES[kind]
		var title := Delivery.label_for(definition)
		if (_category == "all" or _category == definition[2]) and (_query.is_empty() or _query in title.to_lower()):
			_rows.append({"kind": kind, "title": title})
	if _window != null:
		for category: String in CATEGORIES:
			var button := _control(category) as Button
			if button != null:
				button.toggle_mode = true
				button.set_pressed_no_signal(category == _category)
		_runtime.view.bind_keyed_list("settings", ROW, _rows, "kind", _bind_row, _window)
		_list.scroll_vertical = 0
	else:
		_relist_fallback()


func _bind_row(row: Control, data: Dictionary, created: bool) -> void:
	row.set_meta("delivery_kind", data.kind)
	var view := _runtime.view
	view.set_text_in_any(row, ["text"], data.title)
	var background := view.get_control_in(row, "message") as Button
	if background != null:
		background.mouse_filter = Control.MOUSE_FILTER_IGNORE
		background.focus_mode = Control.FOCUS_NONE
	for route: int in Delivery.ROUTES:
		var button := view.get_control_in(row, "messageicon_" + Delivery.ROUTES[route][2]) as Button
		if button == null:
			continue
		button.visible = route in _routes()
		if button.visible:
			if created and not button.pressed.is_connected(_toggle_row.bind(row, route)):
				button.pressed.connect(_toggle_row.bind(row, route))
			button.tooltip_text = Delivery.label_for(Delivery.ROUTES[route])
			_paint(button, bool(Delivery.routes(data.kind) & route))
	for name: String in ["messageicon_icon", "messageicon_map"]:
		var unavailable := view.get_control_in(row, name)
		if unavailable != null:
			unavailable.hide()


func _paint(button: Button, active: bool) -> void:
	button.toggle_mode = true
	button.set_pressed_no_signal(active)
	var sheet: Texture2D = button.get_meta("eu4_sprite_sheet", null)
	if sheet != null:
		var style := _runtime.font_cache.frame_style(sheet, int(button.get_meta("eu4_sprite_frames")), int(active))
		for state: String in ["normal", "hover", "pressed", "hover_pressed"]:
			button.add_theme_stylebox_override(state, style)


func _toggle_row(row: Control, route: int) -> void:
	_toggle(route, row.get_meta("delivery_kind"))


func _toggle(route: int, kind: String) -> void:
	var prefs := AppSettings.message_delivery.duplicate()
	var rows: Array = _rows if kind.is_empty() else [{"kind": kind}]
	var enable := rows.any(func(row: Dictionary) -> bool: return not (Delivery.routes(row.kind) & route))
	for row: Dictionary in rows:
		var old := Delivery.routes(row.kind)
		prefs[row.kind] = old | route if enable else old & ~route
	_save(prefs)


func _save(prefs: Dictionary) -> void:
	var error := AppSettings.save_message_delivery(prefs)
	if error != OK:
		save_failed.emit(error)
	if _window != null:
		_runtime.view.bind_keyed_list("settings", ROW, _rows, "kind", _bind_row, _window)
	else:
		_relist_fallback()


func _setup_fallback() -> void:
	_fallback = AcceptDialog.new()
	_fallback.title = _title()
	_fallback.transient = true
	_fallback.exclusive = true
	_fallback.visibility_changed.connect(func() -> void:
		if not _fallback.visible:
			closed.emit())
	var scroll := ScrollContainer.new()
	scroll.custom_minimum_size = Vector2(490, 380)
	_fallback.add_child(scroll)
	_fallback_rows = VBoxContainer.new()
	scroll.add_child(_fallback_rows)
	add_child(_fallback)


func _relist_fallback() -> void:
	for child: Node in _fallback_rows.get_children():
		_fallback_rows.remove_child(child)
		child.queue_free()
	for data: Dictionary in _rows:
		var group := HBoxContainer.new()
		_fallback_rows.add_child(group)
		var title := Label.new()
		title.text = data.title
		title.custom_minimum_size.x = 218
		group.add_child(title)
		for route: int in _routes():
			var button := CheckBox.new()
			button.text = ["Log", "Popup", "Pause"][[Delivery.LOG, Delivery.POPUP, Delivery.PAUSE_POPUP].find(route)]
			button.tooltip_text = Delivery.label_for(Delivery.ROUTES[route])
			button.set_pressed_no_signal(bool(Delivery.routes(data.kind) & route))
			button.pressed.connect(_toggle.bind(route, data.kind))
			group.add_child(button)


func _title() -> String:
	return Delivery.label_for(["MENU_BAR_MESSAGE_SETTINGS", "Message Settings"])
