# SPDX-License-Identifier: GPL-3.0-only
class_name SpeedControlsBinder
extends Control

var _runtime: UiRuntime
var _view: UiView
var _fallback_date: Label
var _fallback_state: Label
var _fallback_pause: Button
var _fallback_speed_buttons: Dictionary = {}


func setup(runtime: UiRuntime, view: UiView) -> void:
	_runtime = runtime
	_view = view
	if _view == null:
		_build_fallback()
	else:
		_bind_ui_controls()
	if not GameSession.clock_changed.is_connected(_refresh):
		GameSession.clock_changed.connect(_refresh)
	_refresh()


func _bind_ui_controls() -> void:
	_bind_button(["pause", "PauseTime"], _toggle_pause)
	for multiplier in [1, 2, 4, 8]:
		_bind_button(["speed_%d" % multiplier, "Speed%d" % multiplier], func(): GameSession.set_game_speed(multiplier))
	_bind_button(["speed_down", "speed_decrease", "DecreaseSpeed"], _decrease_speed)
	_bind_button(["speed_up", "speed_increase", "IncreaseSpeed"], _increase_speed)
	for name in ["date", "CurrentDate", "speed_state", "TimeState"]:
		if _view.has_control(name):
			_view.set_tooltip(name, "当前日期与时钟状态")


func _bind_button(names: Array, callback: Callable) -> void:
	for name: String in names:
		if _view != null and _view.has_control(name):
			_view.bind_button(name, callback)
			return


func _toggle_pause() -> void:
	GameSession.toggle_pause()


func _decrease_speed() -> void:
	var state := GameSession.get_clock_state()
	var speed := int(state.get("speed", 1))
	GameSession.set_game_speed(4 if speed >= 8 else (2 if speed >= 4 else 1))


func _increase_speed() -> void:
	var state := GameSession.get_clock_state()
	var speed := int(state.get("speed", 1))
	GameSession.set_game_speed(8 if speed >= 4 else (4 if speed >= 2 else 2))


func _refresh() -> void:
	if not is_visible_in_tree(): return
	var state := GameSession.get_clock_state()
	var available := not state.is_empty()
	var date := "日期：—" if not available else "日期：" + str(state.get("date", "—"))
	var paused := available and bool(state.get("paused", false))
	var speed := 1 if not available else int(state.get("speed", 1))
	var state_text := "尚未开局" if not available else ("已暂停" if paused else "进行中")
	if _view != null:
		_set_text(["date", "CurrentDate"], date)
		_set_text(["speed_state", "TimeState"], state_text)
		_set_button_text(["pause", "PauseTime"], "继续（空格）" if paused else "暂停（空格）")
		for multiplier in [1, 2, 4, 8]:
			_set_button_text(["speed_%d" % multiplier, "Speed%d" % multiplier], "%d×%s" % [multiplier, "✓" if speed == multiplier else ""])
		for name in ["pause", "PauseTime", "speed_1", "speed_2", "speed_4", "speed_8", "Speed1", "Speed2", "Speed4", "Speed8"]:
			if _view.has_control(name):
				_view.set_disabled(name, not available)
				_view.set_tooltip(name, "时钟控制")
	else:
		if _fallback_date != null:
			_fallback_date.text = date
		if _fallback_state != null:
			_fallback_state.text = state_text
		if _fallback_pause != null:
			_fallback_pause.text = "继续（空格）" if paused else "暂停（空格）"
			_fallback_pause.disabled = not available
		for multiplier in _fallback_speed_buttons:
			_fallback_speed_buttons[multiplier].disabled = not available
			_fallback_speed_buttons[multiplier].text = "%d×%s" % [multiplier, "✓" if speed == multiplier else ""]


func _set_text(names: Array, text: String) -> void:
	for name: String in names:
		if _view.has_control(name):
			_view.set_text(name, text)
			return


func _set_button_text(names: Array, text: String) -> void:
	for name: String in names:
		if _view.has_control(name):
			_view.set_button_text(name, text)
			return


func _input(event: InputEvent) -> void:
	if not event is InputEventKey or not event.pressed or event.echo:
		return
	if event.keycode != KEY_SPACE or event.alt_pressed or event.ctrl_pressed or event.meta_pressed or event.shift_pressed:
		return
	var focus := get_viewport().gui_get_focus_owner()
	if focus is LineEdit or focus is TextEdit:
		return
	var node: Node = focus
	while node != null:
		if node is Window or node is Popup:
			return
		node = node.get_parent()
	GameSession.toggle_pause()
	get_viewport().set_input_as_handled()


func _build_fallback() -> void:
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 6)
	add_child(row)
	_fallback_date = Label.new()
	_fallback_date.custom_minimum_size = Vector2(160, 28)
	row.add_child(_fallback_date)
	_fallback_state = Label.new()
	_fallback_state.custom_minimum_size = Vector2(90, 28)
	row.add_child(_fallback_state)
	_fallback_pause = Button.new()
	_fallback_pause.custom_minimum_size = Vector2(112, 28)
	_fallback_pause.pressed.connect(_toggle_pause)
	row.add_child(_fallback_pause)
	for multiplier in [1, 2, 4, 8]:
		var button := Button.new()
		button.custom_minimum_size = Vector2(48, 28)
		button.pressed.connect(func(): GameSession.set_game_speed(multiplier))
		row.add_child(button)
		_fallback_speed_buttons[multiplier] = button
