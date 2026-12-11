# SPDX-License-Identifier: GPL-3.0-only
extends Node

signal closed
signal save_failed(error: Error)

const Delivery := preload("res://scenes/game/binders/eu4_message_delivery.gd")
const WINDOW := "menu_message_settings"
const LIST := "settings"
const ROW := "message_entry"
const CATEGORIES := ["all", "dynasty", "diplomacy", "trade", "religion", "events",
	"government", "military", "combat", "other"]
const AUDIENCES := ["to_me", "from_me", "interesting", "default"]
const AUDIENCE_LABELS := ["TO_ME", "FROM_ME", "INTERESTING", "OTHERS"]

var _runtime: UiRuntime
var _window: Control
var _background: TextureRect
var _list: ScrollContainer
var _search: LineEdit
var _fallback: AcceptDialog
var _fallback_rows: VBoxContainer
var _catalog: Array[Dictionary] = []
var _rows: Array[Dictionary] = []
var _header_icons: Dictionary[int, Button] = {}
var _pressed_categories: Array[Button] = []
var _pressed_audiences: Array[Button] = []
var _category := 0
var _audience := 0
var _query := ""
var _row_stride := 0.0
var _has_log := false


func setup(runtime: UiRuntime, has_log: bool) -> void:
	_runtime = runtime
	_has_log = has_log
	_catalog = Delivery.load_catalog()
	_window = runtime.find_named(WINDOW, runtime)
	if _window != null:
		_background = runtime.find_named("messagesettings_bg", _window) as TextureRect
		_list = runtime.find_named(LIST, _window) as ScrollContainer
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
	# 原版将这两个废弃按钮放在画面外；同时取消 Tab 键访问。
	for name in ["messagesettings_filter", "disable_all_messages"]:
		var obsolete := _control(name) as Button
		if obsolete != null:
			obsolete.hide()
	for index in CATEGORIES.size():
		var button := _control(CATEGORIES[index]) as Button
		if button != null:
			var caption := _control("messagesettings_label_%02d" % (index + 1)) as RichTextLabel
			if caption != null and not caption.get_parsed_text().is_empty():
				button.text = ""
				caption.mouse_filter = Control.MOUSE_FILTER_IGNORE
			button.pressed.connect(_set_category.bind(index))
		_pressed_categories.append(button)
	for index in AUDIENCES.size():
		var button := _control("filter_button_%02d" % (index + 1)) as Button
		if button != null:
			button.pressed.connect(_set_audience.bind(index))
		_pressed_audiences.append(button)
	for route: int in Delivery.ROUTES:
		var button := _control("messageicon_%s_all" % Delivery.ROUTES[route][2]) as Button
		if button != null:
			_header_icons[route] = button
			button.tooltip_text = Delivery.label_for(Delivery.ROUTES[route])
			button.pressed.connect(_toggle.bind(route, ""))
	# 此模板以行底为原点。保留声明的子件坐标与间距，换算到滚动内容的行顶。
	var row_height: float = row.get_meta("eu4_box", row.size).y
	var drawn_height := 0.0
	for child: Control in row.get_children():
		child.position.y += row_height
		drawn_height = maxf(drawn_height, child.position.y + child.size.y)
	var list_panel := _list.get_theme_stylebox("panel").duplicate() as StyleBox
	list_panel.set_content_margin(SIDE_TOP, 0)
	_list.add_theme_stylebox_override("panel", list_panel)
	var items := _list.get_node("Items") as VBoxContainer
	_row_stride = maxf(row_height, drawn_height + items.get_theme_constant("separation"))
	_window.hide()


func open() -> void:
	if _window != null:
		_window.show()
		_control("close").grab_focus()
	else:
		_fallback.popup_centered()
	_relist()


func art_size() -> Vector2:
	return _background.size if _window != null and _window.visible else Vector2.ZERO


func _close() -> void:
	_window.hide()
	closed.emit()


func _control(key: String) -> Control:
	return _runtime.find_named(key, _window)


func _can_deliver(route: int) -> bool:
	return route == Delivery.POPUP or route == Delivery.PAUSE_POPUP or (route == Delivery.LOG and _has_log)


func _set_category(category: int) -> void:
	_category = category
	_relist()


func _set_audience(audience: int) -> void:
	_audience = audience
	_relist()


func _clear_search() -> void:
	_search.clear()
	_apply_search()


func _apply_search() -> void:
	_query = _search.text.strip_edges().to_lower()
	_relist()


func _relist() -> void:
	_rows.clear()
	var audience: String = AUDIENCES[_audience]
	for index in range(1, CATEGORIES.size()):
		if _category != 0 and _category != index:
			continue
		var category: String = "cat_event" if CATEGORIES[index] == "events" else "cat_" + CATEGORIES[index]
		for definition: Dictionary in _catalog:
			if definition.category != category or not definition.audiences.has(audience):
				continue
			if _query.is_empty() or _query in str(definition.title).to_lower():
				_rows.append(definition)
	if _window != null:
		for index in _pressed_categories.size():
			if _pressed_categories[index] != null:
				_pressed_categories[index].set_pressed_no_signal(index == _category)
		for index in _pressed_audiences.size():
			if _pressed_audiences[index] != null:
				_pressed_audiences[index].set_pressed_no_signal(index == _audience)
		_list.scroll_vertical = 0
	_refresh()


func _refresh() -> void:
	if _window == null:
		_relist_fallback()
		return
	for route: int in _header_icons:
		var active := not _rows.is_empty() and _rows.all(
			func(row: Dictionary) -> bool: return bool(_row_routes(row) & route))
		_paint(_header_icons[route], active, _can_deliver(route) and not _rows.is_empty())
	_runtime.view.bind_virtual_list(LIST, ROW, _rows.size(), _row_stride, _fetch_rows, _bind_row, 3, _window)


func _fetch_rows(start: int, count: int) -> Array:
	return _rows.slice(start, start + count)


func _bind_row(row: Control, data: Dictionary) -> void:
	row.set_meta("delivery_kind", data.id)
	var view := _runtime.view
	view.set_text_in_any(row, ["text"], data.title)
	var background := view.get_control_in(row, "message") as Button
	if background != null:
		background.mouse_filter = Control.MOUSE_FILTER_IGNORE
		background.focus_mode = Control.FOCUS_NONE
	var preferences := _row_routes(data)
	for route: int in Delivery.ROUTES:
		var button := view.get_control_in(row, "messageicon_" + Delivery.ROUTES[route][2]) as Button
		if button == null:
			continue
		if not button.pressed.is_connected(_toggle_row.bind(row, route)):
			button.pressed.connect(_toggle_row.bind(row, route))
		button.tooltip_text = Delivery.label_for(Delivery.ROUTES[route])
		_paint(button, bool(preferences & route), _can_deliver(route))


func _paint(button: Button, active: bool, available: bool) -> void:
	button.toggle_mode = true
	button.set_pressed_no_signal(available and active)
	button.disabled = not available
	button.focus_mode = Control.FOCUS_ALL if available else Control.FOCUS_NONE
	var sheet: Texture2D = button.get_meta("eu4_sprite_sheet", null)
	if sheet != null:
		# 消息图标的首帧是启用态，第二帧是关闭态；焦点沿用当前帧。
		var style := _runtime.font_cache.frame_style(sheet, int(button.get_meta("eu4_sprite_frames")), 0 if available and active else 1)
		for state in ["normal", "hover", "pressed", "hover_pressed", "focus", "disabled"]:
			button.add_theme_stylebox_override(state, style)


func _row_routes(row: Dictionary) -> int:
	var audience: String = AUDIENCES[_audience]
	return Delivery.settings_routes(row.id, audience, row.audiences[audience])


func _toggle_row(row: Control, route: int) -> void:
	_toggle(route, row.get_meta("delivery_kind"))


func _toggle(route: int, id: String) -> void:
	if not _can_deliver(route):
		return
	var rows := _rows if id.is_empty() else _rows.filter(func(row: Dictionary) -> bool: return row.id == id)
	var enable := rows.any(func(row: Dictionary) -> bool: return not (_row_routes(row) & route))
	var prefs := AppSettings.message_delivery.duplicate()
	for row: Dictionary in rows:
		var old := _row_routes(row)
		var audience: String = AUDIENCES[_audience]
		var updated := old | route if enable else old & ~route
		var key := Delivery.settings_key(row.id, audience)
		if updated == row.audiences[audience]:
			prefs.erase(key)
		else:
			prefs[key] = updated
	_save(prefs)


func _save(prefs: Dictionary) -> void:
	var error := AppSettings.save_message_delivery(prefs)
	if error != OK:
		save_failed.emit(error)
	_refresh()


func _setup_fallback() -> void:
	_fallback = AcceptDialog.new()
	_fallback.title = GameSession.assets.localise_eu4("MENU_BAR_MESSAGE_SETTINGS")
	_fallback.transient = true
	_fallback.exclusive = true
	_fallback.visibility_changed.connect(func() -> void:
		if not _fallback.visible:
			closed.emit())
	var layout := VBoxContainer.new()
	_fallback.add_child(layout)
	var filters := HBoxContainer.new()
	layout.add_child(filters)
	var categories := OptionButton.new()
	for category: String in CATEGORIES:
		var key := "DIPLOMACY_FILTER_ALL" if category == "all" else ("ME_CATEGORY_DYNASTY" if category == "dynasty" else "MENU_MESSAGES_" + category.to_upper())
		categories.add_item(GameSession.assets.localise_eu4(key))
	filters.add_child(categories)
	categories.item_selected.connect(_set_category)
	var audiences := OptionButton.new()
	for key: String in AUDIENCE_LABELS:
		audiences.add_item(GameSession.assets.localise_eu4(key))
	filters.add_child(audiences)
	audiences.item_selected.connect(_set_audience)
	_search = LineEdit.new()
	_search.placeholder_text = GameSession.assets.localise_eu4("MESSAGE_BUTTON_SEARCH")
	_search.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_search.text_changed.connect(func(_text: String) -> void: _apply_search())
	filters.add_child(_search)
	var reset := Button.new()
	reset.text = GameSession.assets.localise_eu4("PW_RESET")
	reset.pressed.connect(_save.bind({}))
	filters.add_child(reset)
	var scroll := ScrollContainer.new()
	scroll.custom_minimum_size = Vector2(620, 380)
	layout.add_child(scroll)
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
		title.custom_minimum_size.x = 330
		group.add_child(title)
		for route: int in Delivery.ROUTES:
			var button := CheckBox.new()
			button.tooltip_text = Delivery.label_for(Delivery.ROUTES[route])
			button.disabled = not _can_deliver(route)
			button.set_pressed_no_signal(not button.disabled and bool(_row_routes(data) & route))
			button.pressed.connect(_toggle.bind(route, data.id))
			group.add_child(button)
