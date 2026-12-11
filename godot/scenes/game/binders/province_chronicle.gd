# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const SOURCE := "interface/provincehistory.gui"
const TEMPLATE := "province_history_entry"
const MONTHS := ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"]

signal visibility_changed

var _runtime: UiRuntime
var _window: Control
var _list: ScrollContainer
var _dialog: AcceptDialog
var _fallback_rows: RichTextLabel


static func template(directory: String) -> Dictionary:
	var loaded := GameSession.assets.load_ui_document(directory, SOURCE)
	if not loaded.ok:
		return {}
	return loaded.document.templates.get(TEMPLATE, {})


func setup(runtime: UiRuntime, stock_row: bool) -> void:
	_runtime = runtime
	_window = runtime.view.get_control("history_window")
	_list = runtime.view.get_control_in(_window, "history_list") as ScrollContainer
	if _window == null:
		return
	UiRuntime.WINDOW_MOTION.set_immediate(_window, false)
	var back := runtime.view.get_control_in(_window, "back_button") as BaseButton
	if not stock_row or _list == null or back == null:
		_window = null
		return
	var background := runtime.view.get_control_in(_window, "background")
	if background != null:
		background.mouse_filter = Control.MOUSE_FILTER_STOP
		UiBuilder.WINDOW_DRAG.attach(_window, background)


func connect_back() -> void:
	if _window == null:
		return
	var button := _runtime.view.get_control_in(_window, "back_button") as BaseButton
	button.disabled = false
	button.pressed.connect(close)


func is_open() -> bool:
	return (_window != null and UiRuntime.is_window_shown(_window)) or (is_instance_valid(_dialog) and _dialog.visible)


func background() -> Control:
	return _runtime.view.get_control_in(_window, "background") if _window != null and is_open() else null


func open(province: int) -> void:
	if province <= 0 or is_open():
		return
	if _window != null:
		UiRuntime.set_window_shown(_window, true)
		visibility_changed.emit()
	else:
		if not is_instance_valid(_dialog):
			_make_fallback()
		_dialog.popup_centered(Vector2i(480, 384))
	present(province)


func close() -> bool:
	if not is_open():
		return false
	if _window != null:
		UiRuntime.set_window_shown(_window, false)
		visibility_changed.emit()
	else:
		_dialog.hide()
	return true


func present(province: int) -> void:
	if not is_open():
		return
	var rows: Array = GameSession.backend.get_province_chronicle(province)
	if _window != null:
		_runtime.view.bind_list("history_list", TEMPLATE, rows, _bind_row)
		_list.set_deferred("scroll_vertical", 0)
	else:
		var lines := PackedStringArray()
		for row: Dictionary in rows:
			lines.append("%d · %s   %s" % [row.year, _date(row), row.description])
		UiRichText.set_source(_fallback_rows, "\n".join(lines), _runtime.font_cache)


func _bind_row(control: Control, record: Dictionary) -> void:
	var box: Vector2 = control.get_meta("eu4_box")
	control.custom_minimum_size.y = box.y
	_runtime.view.set_text_in_any(control, ["year"], str(record.year))
	_runtime.view.set_text_in_any(control, ["date"], _date(record))
	_runtime.view.set_text_in_any(control, ["description"], str(record.description))


func _make_fallback() -> void:
	_dialog = AcceptDialog.new()
	_dialog.title = caption()
	_dialog.ok_button_text = GameText.label("DOMESTIC_BACK")
	_dialog.dialog_hide_on_ok = true
	_runtime.add_child(_dialog)
	_fallback_rows = RichTextLabel.new()
	_dialog.add_child(_fallback_rows)


static func caption() -> String:
	return GameText.label("PROVINCE_HISTORY")


static func _date(row: Dictionary) -> String:
	var month: String = MONTHS[int(row.month) - 1]
	return "%d %s" % [row.day, _text(month, month).left(3)]


static func _text(key: String, fallback: String) -> String:
	var text := str(GameSession.assets.localisation_source(key))
	return text if not text.is_empty() else fallback
