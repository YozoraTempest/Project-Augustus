# SPDX-License-Identifier: GPL-3.0-only
class_name SpeedControlsBinder
extends Control

const BINDINGS := {
	"date": {"aliases": ["CurrentDate"], "text": {"loc": "日期：{0}", "args": ["clock.date"]}},
	"speed_state": {"aliases": ["TimeState"], "text": "display.state"},
	"pause": {"aliases": ["PauseTime"], "disabled": {"not": "clock.is_started"},
		"button_text": {"if_true": "clock.paused", "true": "继续（空格）", "false": "暂停（空格）"}},
	"speed_1": {"aliases": ["Speed1"], "disabled": {"not": "clock.is_started"},
		"button_text": {"path": "clock.speed", "predicate": "eq", "operand": 1, "true": "1×✓", "false": "1×"}},
	"speed_2": {"aliases": ["Speed2"], "disabled": {"not": "clock.is_started"},
		"button_text": {"path": "clock.speed", "predicate": "eq", "operand": 2, "true": "2×✓", "false": "2×"}},
	"speed_4": {"aliases": ["Speed4"], "disabled": {"not": "clock.is_started"},
		"button_text": {"path": "clock.speed", "predicate": "eq", "operand": 4, "true": "4×✓", "false": "4×"}},
	"speed_8": {"aliases": ["Speed8"], "disabled": {"not": "clock.is_started"},
		"button_text": {"path": "clock.speed", "predicate": "eq", "operand": 8, "true": "8×✓", "false": "8×"}},
	"speed_down": {"aliases": ["speed_decrease", "DecreaseSpeed"], "disabled": {"not": "clock.is_started"}},
	"speed_up": {"aliases": ["speed_increase", "IncreaseSpeed"], "disabled": {"not": "clock.is_started"}},
}
const ACTIONS := {
	"pause": {"aliases": ["PauseTime"], "trigger": "click", "command": "toggle_pause"},
	"speed_1": {"aliases": ["Speed1"], "trigger": "click", "command": "set_speed", "args": {"speed": 1}},
	"speed_2": {"aliases": ["Speed2"], "trigger": "click", "command": "set_speed", "args": {"speed": 2}},
	"speed_4": {"aliases": ["Speed4"], "trigger": "click", "command": "set_speed", "args": {"speed": 4}},
	"speed_8": {"aliases": ["Speed8"], "trigger": "click", "command": "set_speed", "args": {"speed": 8}},
	"speed_down": {"aliases": ["speed_decrease", "DecreaseSpeed"], "trigger": "click", "command": "shift_speed", "args": {"step": -1}},
	"speed_up": {"aliases": ["speed_increase", "IncreaseSpeed"], "trigger": "click", "command": "shift_speed", "args": {"step": 1}},
}
const SPEEDS := [1, 2, 4, 8]

var runtime: UiRuntime
var view: UiView
var _context: UiDataContext
var _bindings := UiBindingEngine.new()


func setup(_host: UiRuntime, original: UiView) -> void:
	if view != null:
		return
	view = original
	var bindings := BINDINGS.duplicate()
	var actions := ACTIONS.duplicate()
	if view == null or not _has_clock(view):
		var diagnostics: UiDiagnostics = view.diagnostics if view != null else null
		runtime = UiRuntime.new()
		add_child(runtime)
		if diagnostics != null:
			runtime.diagnostics = diagnostics
		var controls: Array = [UiSpec.text("date", {"min_size": Vector2(140, 28)}),
			UiSpec.text("speed_state", {"min_size": Vector2(80, 28)}), UiSpec.button("pause")]
		for speed in SPEEDS:
			controls.append(UiSpec.button("speed_%d" % speed, {"min_size": Vector2(48, 28)}))
		runtime.open_spec(UiSpec.document("m1.speed_controls", [UiSpec.row("clock", {"gap": 6}, controls)]))
		view = runtime.view
		for name in ["speed_up", "speed_down"]:
			bindings.erase(name)
			actions.erase(name)
	_context = GameSession.ui_root_context.create_child("speed_controls")
	visibility_changed.connect(_sync_visibility)
	_sync_visibility()
	_context.subscribe("clock", "root")
	for path in ["clock.is_started", "clock.paused"]:
		_context.watch(path, _update_state)
	_update_state(null)
	_bindings.bind_sheet(view, {"BINDINGS": bindings, "ACTIONS": actions}, _context, _dispatch)


func _has_clock(candidate: UiView) -> bool:
	var complete := true
	for name in ["date", "pause"]:
		var names := Array(BINDINGS[name].aliases + [name], TYPE_STRING, "", null)
		if candidate.get_control_any(names) == null:
			candidate.diagnostics.missing_control(name)
			complete = false
	return complete


func _sync_visibility() -> void:
	if _context != null:
		_context.set_active(is_visible_in_tree())


func _exit_tree() -> void:
	_bindings.unbind()
	if _context != null:
		_context.dispose()
		_context = null


func _update_state(_value: Variant) -> void:
	var state := "尚未开局"
	if _context.resolve("clock.is_started", false):
		state = "已暂停" if _context.resolve("clock.paused", false) else "进行中"
	_context.apply_patch("display", {"state": state})


func _dispatch(command: String, args: Dictionary) -> Dictionary:
	match command:
		"toggle_pause": GameSession.toggle_pause()
		"set_speed": GameSession.set_game_speed(args.speed)
		"shift_speed":
			var speed: int = GameSession.get_clock_state().get("speed", 1)
			var index := clampi(SPEEDS.find(speed) + int(args.step), 0, SPEEDS.size() - 1)
			GameSession.set_game_speed(SPEEDS[index])
	return {"ok": true}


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
