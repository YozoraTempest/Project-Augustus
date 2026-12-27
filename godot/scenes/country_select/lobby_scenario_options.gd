# SPDX-License-Identifier: GPL-3.0-only
extends Control

const WINDOW := "option_window"
const ROW := "option_list_item"
const TABS := ["sp_options_tab", "mp_options_tab"]
const PAGES := ["singleplayer_tab", "multiplayer_tab"]

var _screen: Control
var _ui: UiRuntime
var _return_focus: Control
var _bookmarks: Array[int] = []
var _initial := 0
var _date := 0
var _limited := false
var _initial_limited := false
var _network := false


## 显示当前开局的剧本选项；确认时才应用可写的变更。
func open(screen: Control) -> void:
	_screen = screen
	_return_focus = get_viewport().gui_get_focus_owner()
	set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	z_index = 101
	mouse_filter = MOUSE_FILTER_STOP
	if GameSession.custom_date or not _can_change_date() or screen._bookmarks.is_empty():
		_bookmarks.append(-1)
	if _can_change_date():
		for index in screen._bookmarks.size():
			_bookmarks.append(index)
	_initial = maxi(0, _bookmarks.find(-1 if GameSession.custom_date else GameSession.bookmark_index))
	_date = _initial
	_network = not GameSession.lobby_state.is_empty()
	_initial_limited = bool(GameSession.lobby_state.get("limited_ledger", false))
	_limited = _initial_limited
	_screen._lock_lobby(true)
	GameSession.room_updated.connect(_room_updated)
	if not _open_stock():
		_open_local()


func _room_updated(_update: Dictionary) -> void:
	if _screen._loading:
		queue_free()


func _exit_tree() -> void:
	if is_instance_valid(_screen) and _screen.is_inside_tree() and not _screen._loading:
		_screen._lock_lobby(false)
		if is_instance_valid(_return_focus):
			_return_focus.grab_focus.call_deferred()


func _input(event: InputEvent) -> void:
	if _ui != null and event.is_action_pressed("ui_cancel") and not event.is_echo():
		get_viewport().set_input_as_handled()
		queue_free()


func _open_stock() -> bool:
	var directory := GameSession.game_directory
	if directory.is_empty() or GameSession.assets == null:
		return false
	var loaded := GameSession.assets.load_ui_document(directory, "interface/options.gui")
	if not loaded.ok:
		return false
	var document: Dictionary = loaded.document.duplicate()
	# 剧本窗口的 CENTER 以视口中心为原点，声明坐标指向窗口左上角。
	document.coordinate_space = "baseline_1080"
	GameSession.ui_font_cache.use_directory(directory)
	var runtime := UiRuntime.new()
	runtime.responsive = true
	add_child(runtime)
	if not runtime.open_spec(document, GameSession.ui_font_cache, WINDOW) or runtime.top_level_template(ROW) == null:
		runtime.free()
		return false
	runtime.show_window(WINDOW)
	var view := runtime.view
	var background := view.get_control("Background") as TextureRect
	if background == null or background.texture == null:
		runtime.free()
		return false
	_ui = runtime
	view.set_visible("custom_setup_tab", false)
	view.set_visible("custom_options_tab", false)
	view.set_visible("custom_options_label", false)
	view.set_visible(TABS[1], _network)
	view.set_visible("mp_options_label", _network)
	view.bind_button("close_button", _apply)
	view.bind_button("cancel_button", queue_free)
	for index in (2 if _network else 1):
		view.bind_button(TABS[index], _select_tab.bind(index))
		var page := UiView.new(view.get_control(PAGES[index]), null, _ui)
		page.bind_list("option_listbox", ROW, [index], _bind_row)
	_select_tab(0)
	_fit(background)
	resized.connect(_fit.bind(background))
	AppSettings.gui_scale_changed.connect(_fit.bind(background))
	(view.get_control("cancel_button") as BaseButton).grab_focus()
	return true


func _fit(background: TextureRect) -> void:
	var resolution := get_viewport_rect().size
	_ui.set_layout_resolution(resolution)
	var factor := minf(AppSettings.gui_scale, minf(size.x / background.size.x, size.y / background.size.y))
	_ui.fit_window(size, factor, resolution)


func _select_tab(index: int) -> void:
	for tab in PAGES.size():
		_ui.view.set_visible(PAGES[tab], index == tab)
		_ui.view.set_sprite_frame(TABS[tab], 2 if index == tab else 1)


func _bind_row(row: Control, index: int) -> void:
	var option := UiView.new(row)
	option.set_text("option_name", _text("FE_STARTING_DATE" if index == 0 else "FE_LIMITED_LEDGER"))
	option.set_text("option_value", _value(index))
	for key in ["option_prev_button", "option_next_button"]:
		option.set_disabled(key, _bookmarks.size() < 2 if index == 0 else not _can_edit())
		option.bind_button(key, _step.bind(option, index, -1 if key == "option_prev_button" else 1))


func _step(option: UiView, index: int, direction: int) -> void:
	if index == 0:
		_date = posmod(_date + direction, _bookmarks.size())
	else:
		_limited = not _limited
	option.set_text("option_value", _value(index))


func _value(index: int) -> String:
	if index == 1:
		return _text("YES" if _limited else "NO")
	var bookmark := _bookmarks[_date]
	return _screen._date if bookmark < 0 else str(_screen._bookmarks[bookmark].date)


func _can_edit() -> bool:
	var room := GameSession.lobby_state
	return room.is_empty() or room.peer == room.operator


func _can_change_date() -> bool:
	return _can_edit() and not _screen._browsing_saves and GameSession.lobby_state.get("source") != "CleanSave"


func _apply() -> void:
	if _network and _can_edit() and _limited != _initial_limited:
		GameSession.session.lobby_action("limited_ledger", str(_limited), "")
	if _can_change_date() and _date != _initial and _bookmarks[_date] >= 0:
		_screen._select_bookmark(_bookmarks[_date])
	queue_free()


func _text(key: String) -> String:
	return _screen._localise(key)


func _open_local() -> void:
	var popup := ConfirmationDialog.new()
	popup.title = _text("Options")
	popup.ok_button_text = _text("FE_OK")
	popup.cancel_button_text = _text("FE_CANCEL")
	popup.confirmed.connect(_apply)
	popup.canceled.connect(queue_free)
	add_child(popup)
	var fields := VBoxContainer.new()
	popup.add_child(fields)
	var date := Label.new()
	date.text = _text("FE_STARTING_DATE")
	fields.add_child(date)
	var dates := OptionButton.new()
	for bookmark in _bookmarks:
		dates.add_item(_screen._date if bookmark < 0 else str(_screen._bookmarks[bookmark].date))
	dates.selected = _date
	dates.disabled = _bookmarks.size() < 2
	dates.item_selected.connect(func(index: int) -> void: _date = index)
	fields.add_child(dates)
	if _network:
		var limited := CheckButton.new()
		limited.text = _text("FE_LIMITED_LEDGER")
		limited.button_pressed = _limited
		limited.disabled = not _can_edit()
		limited.toggled.connect(func(enabled: bool) -> void: _limited = enabled)
		fields.add_child(limited)
	popup.popup_centered()
