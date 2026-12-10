# SPDX-License-Identifier: GPL-3.0-only
class_name SpeedControlsBinder
extends Control

const BINDINGS := {
	"date": {"aliases": ["CurrentDate"], "text": "clock.date"},
	"speed_state": {"aliases": ["TimeState"], "text": "display.state"},
	"pause": {"aliases": ["PauseTime"], "disabled": {"not": "clock.is_started"},
		"button_text": "display.pause_action"},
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
const ORIGINAL := "interface/speed_controls.gui"
const ORIGINAL_BINDINGS := {
	"DateText": {"text": "clock.date"},
	"button_pause": {"disabled": {"not": "clock.is_started"}},
	"speed_indicator": {"disabled": {"not": "clock.is_started"}, "sprite_frame": "display.indicator"},
	"button_speeddown": {"disabled": "display.slowest"},
	"button_speedup": {"disabled": "display.fastest"},
}
const ORIGINAL_ACTIONS := {
	"button_pause": ACTIONS.pause,
	"speed_indicator": ACTIONS.pause,
	"button_speeddown": ACTIONS.speed_down,
	"button_speedup": ACTIONS.speed_up,
}

var runtime: UiRuntime
var view: UiView
var _context: UiDataContext
var _bindings := UiBindingEngine.new()
var _original := false


func setup_original(directory: String) -> void:
	if view != null:
		return
	if not _open_original(directory):
		setup(null, null)
		custom_minimum_size = view.get_control("clock").get_combined_minimum_size()
		return
	_original = true
	view = runtime.view
	custom_minimum_size = Vector2(254, 107)
	var kept := ["icon_date_bg", "DateText"] + ORIGINAL_ACTIONS.keys()
	for child: Control in view.root.get_children():
		child.visible = child.get_meta("eu4_name", "") in kept
	view.set_tooltip("button_speeddown", GameSession.assets.localisation_source("DECREASE_SPEED"))
	view.set_tooltip("button_speedup", GameSession.assets.localisation_source("INCREASE_SPEED"))
	runtime.position.x = custom_minimum_size.x
	_bind_clock(ORIGINAL_BINDINGS, ORIGINAL_ACTIONS)


func _open_original(directory: String) -> bool:
	var loaded := GameSession.assets.load_ui_document(directory, ORIGINAL)
	if not loaded.ok or not loaded.document.templates.has("speed_controls"):
		return false
	var document: Dictionary = loaded.document.duplicate()
	# 子控件的负坐标是距离屏幕右边缘的原版偏移，不再扣一次贴图宽度。
	document.coordinate_space = "baseline_1080"
	document.roots = [document.templates.speed_controls]
	GameSession.ui_font_cache.use_directory(directory)
	runtime = UiRuntime.new()
	add_child(runtime)
	runtime.open_spec(document, GameSession.ui_font_cache)
	runtime.show_window("speed_controls")
	var background := runtime.view.get_control("icon_date_bg") as TextureRect
	var textured_buttons := ORIGINAL_ACTIONS.keys().all(func(slot: String) -> bool:
		var button := runtime.view.get_control(slot) as Button
		return button != null and button.get_meta("eu4_sprite_sheet", null) != null
	)
	if background != null and background.texture != null and runtime.view.has_control("DateText") and textured_buttons:
		return true
	runtime.free()
	runtime = null
	return false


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
	_bind_clock(bindings, actions)


func _bind_clock(bindings: Dictionary, actions: Dictionary) -> void:
	_context = GameSession.ui_root_context.create_child("speed_controls")
	visibility_changed.connect(_sync_visibility)
	_sync_visibility()
	_context.subscribe("clock", "root")
	for path in ["clock.is_started", "clock.paused", "clock.speed"]:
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
	var started: bool = _context.resolve("clock.is_started", false)
	var paused: bool = _context.resolve("clock.paused", true)
	var pause_action := GameSession.assets.localise_eu4("CONTINUE" if paused else "TIMELINE_SPEED_0")
	if _original:
		view.set_tooltip("speed_indicator", pause_action)
		view.set_tooltip("button_pause", pause_action)
		var index := maxi(SPEEDS.find(int(_context.resolve("clock.speed", 1))), 0)
		var frame: int = [1, 2, 4, 5][index]
		_context.apply_patch("display", {"indicator": frame + (5 if paused else 0),
			"slowest": not started or index == 0, "fastest": not started or index == SPEEDS.size() - 1})
	else:
		var state := GameSession.assets.localise_eu4("CORE_PAUSED" if paused else "SOCIAL_DSTATUS_PLAYING") if started else ""
		_context.apply_patch("display", {"state": state, "pause_action": pause_action})


func _dispatch(command: String, args: Dictionary) -> Dictionary:
	match command:
		"toggle_pause": await GameSession.toggle_pause()
		"set_speed": await GameSession.set_game_speed(args.speed)
		"shift_speed":
			var speed: int = GameSession.get_clock_state().get("speed", 1)
			var index := clampi(SPEEDS.find(speed) + int(args.step), 0, SPEEDS.size() - 1)
			await GameSession.set_game_speed(SPEEDS[index])
	return {"ok": true}


func _input(event: InputEvent) -> void:
	if not event is InputEventKey:
		return
	if event.keycode != KEY_SPACE or event.alt_pressed or event.ctrl_pressed or event.meta_pressed or event.shift_pressed:
		return
	var viewport := get_viewport()
	var focus := viewport.gui_get_focus_owner()
	if focus is LineEdit or focus is TextEdit:
		return
	var node: Node = focus
	# 主视口本身也是 Window；只有它里面的弹窗需要保留自己的按键。
	while node != null and node != viewport:
		if node is Window or node is Popup:
			return
		node = node.get_parent()
	viewport.set_input_as_handled()
	if event.pressed and not event.echo:
		GameSession.toggle_pause()
