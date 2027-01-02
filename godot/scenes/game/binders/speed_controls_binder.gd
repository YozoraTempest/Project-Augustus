# SPDX-License-Identifier: GPL-3.0-only
class_name SpeedControlsBinder
extends Control

const MAX_SPEED := 5
const ORIGINAL := "interface/speed_controls.gui"
const ORIGINAL_BUTTONS := ["button_pause", "speed_indicator", "button_speeddown", "button_speedup"]
const MONTH_KEYS := ["January", "February", "March", "April", "May", "June",
	"July", "August", "September", "October", "November", "December"]

var runtime: UiRuntime
var view: UiView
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
	var kept := ["icon_date_bg", "DateText"] + ORIGINAL_BUTTONS
	for child: Control in view.root.get_children():
		child.visible = child.get_meta("eu4_name", "") in kept
	view.set_tooltip("button_speeddown", GameSession.assets.localisation_source("DECREASE_SPEED"))
	view.set_tooltip("button_speedup", GameSession.assets.localisation_source("INCREASE_SPEED"))
	_bind_clock()


func hud_width(view_size: Vector2) -> float:
	if not _original:
		return view.get_control("clock").get_combined_minimum_size().x
	runtime.set_layout_resolution(view_size)
	var left := 0.0
	for child: Control in view.root.get_children():
		if child.visible or child.get_meta("eu4_name", "") == "button_outliner":
			left = minf(left, view.root.offset_left + child.offset_left)
	return -left


func layout_hud(view_size: Vector2, factor: float) -> void:
	if _original:
		runtime.fit_window(view_size, factor)
		return
	var clock_size := view.get_control("clock").get_combined_minimum_size()
	position = Vector2(view_size.x - clock_size.x * factor, 0.0)
	size = clock_size
	scale = Vector2.ONE * factor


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
	runtime.responsive = true
	add_child(runtime)
	runtime.open_spec(document, GameSession.ui_font_cache)
	runtime.show_window("speed_controls")
	var background := runtime.view.get_control("icon_date_bg") as TextureRect
	var textured_buttons := ORIGINAL_BUTTONS.all(func(slot: String) -> bool:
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
	if view == null or not _has_clock(view):
		var diagnostics: UiDiagnostics = view.diagnostics if view != null else null
		runtime = UiRuntime.new()
		add_child(runtime)
		if diagnostics != null:
			runtime.diagnostics = diagnostics
		var controls: Array = [UiSpec.text("date", {"min_size": Vector2(140, 28)}),
			UiSpec.text("speed_state", {"min_size": Vector2(80, 28)}), UiSpec.button("pause")]
		for level in range(1, MAX_SPEED + 1):
			controls.append(UiSpec.button("speed_%d" % level, {"min_size": Vector2(48, 28)}))
		runtime.open_spec(UiSpec.document("m1.speed_controls", [UiSpec.row("clock", {"gap": 6}, controls)]))
		view = runtime.view
	_bind_clock()


func _bind_clock() -> void:
	if _original:
		view.bind_button("button_pause", GameSession.toggle_pause)
		view.bind_button("speed_indicator", GameSession.toggle_pause)
		view.bind_button("button_speeddown", GameSession.shift_game_speed.bind(-1))
		view.bind_button("button_speedup", GameSession.shift_game_speed.bind(1))
	else:
		view.bind_button_any(["pause", "PauseTime"], GameSession.toggle_pause)
		view.bind_button_any(["speed_down", "speed_decrease", "DecreaseSpeed"], GameSession.shift_game_speed.bind(-1))
		view.bind_button_any(["speed_up", "speed_increase", "IncreaseSpeed"], GameSession.shift_game_speed.bind(1))
		for level in range(1, MAX_SPEED + 1):
			view.bind_button_any(["speed_%d" % level, "Speed%d" % level], GameSession.set_game_speed.bind(level))
	view.note_read_source("get_clock_summary / world_committed", ["DateText", "date", "speed_state", "speed_indicator", "button_pause", "pause"])
	GameSession.ui_refresh.register(self, [self, view.root], _matches_clock, _present_clock)


func _has_clock(candidate: UiView) -> bool:
	return candidate.get_control_any(["date", "CurrentDate"]) != null and candidate.get_control_any(["pause", "PauseTime"]) != null


func _matches_clock(change: Dictionary) -> bool:
	return change.get("clock_changed", false) or change.get("date_changed", false)


func _display_date(date: String) -> String:
	var parts := date.split(".")
	if parts.size() != 3 or int(parts[1]) not in range(1, 13):
		return date
	var template := GameSession.assets.localisation_source("LONG_EU3_DATE_STRING")
	if template.is_empty():
		return date
	var month := GameSession.assets.localisation_source(MONTH_KEYS[int(parts[1]) - 1])
	if month.is_empty() and "$MONTH$" in template:
		return date
	return template.format({"YYYY": parts[0], "MM": parts[1], "MONTH": month, "DD": parts[2]}, "$_$")


## Only queried by the active local performance overlay. Text matching is not a draw timestamp.
func shows_date(date: String) -> bool:
	if view == null or date.is_empty():
		return false
	var label := view.get_control("DateText") if _original else view.get_control_any(["date", "CurrentDate"])
	if label == null or not label.is_visible_in_tree() or not get_viewport_rect().intersects(label.get_global_rect()):
		return false
	if label is RichTextLabel:
		return label.get_parsed_text() == _display_date(date)
	return (label is Label or label is LineEdit) and label.text == _display_date(date)


func _present_clock(change: Dictionary) -> void:
	var clock: Dictionary = GameSession.session.get_clock_summary() if not change.has("is_started") else change
	var date := _display_date(clock.date)
	var started: bool = clock.is_started
	var paused: bool = clock.paused
	var pause_disabled := not started or not GameSession.can_toggle_pause()
	var speed_disabled := not started or not GameSession.session.can_manage_time()
	var level := clampi(int(clock.speed), 1, MAX_SPEED)
	var pause_action := GameSession.assets.localise_eu4("CONTINUE" if paused else "TIMELINE_SPEED_0")
	if _original:
		view.set_text("DateText", date)
		view.set_tooltip("speed_indicator", pause_action)
		view.set_tooltip("button_pause", pause_action)
		view.set_disabled("button_pause", pause_disabled)
		view.set_disabled("speed_indicator", pause_disabled)
		view.set_sprite_frame("speed_indicator", level + (MAX_SPEED if paused else 0))
		view.set_disabled("button_speeddown", speed_disabled or level == 1)
		view.set_disabled("button_speedup", speed_disabled or level == MAX_SPEED)
	else:
		var state := GameSession.assets.localise_eu4("CORE_PAUSED" if paused else "SOCIAL_DSTATUS_PLAYING") if started else ""
		view.set_text_any(["date", "CurrentDate"], date)
		view.set_text_any(["speed_state", "TimeState"], state)
		view.set_button_text_any(["pause", "PauseTime"], pause_action)
		view.set_disabled_any(["pause", "PauseTime"], pause_disabled)
		view.set_disabled_any(["speed_down", "speed_decrease", "DecreaseSpeed"], speed_disabled)
		view.set_disabled_any(["speed_up", "speed_increase", "IncreaseSpeed"], speed_disabled)
		for speed in range(1, MAX_SPEED + 1):
			var names: Array[String] = ["speed_%d" % speed, "Speed%d" % speed]
			view.set_button_text_any(names, "%d ✓" % speed if speed == level else str(speed))
			view.set_disabled_any(names, speed_disabled)


func _input(event: InputEvent) -> void:
	if not event is InputEventKey:
		return
	if not is_visible_in_tree() or not GameSession.is_started() or event.alt_pressed or event.ctrl_pressed or event.meta_pressed:
		return
	var pause_key: bool = event.keycode == KEY_SPACE and not event.shift_pressed
	var speed_step := 0
	match event.keycode:
		KEY_PLUS, KEY_EQUAL, KEY_KP_ADD: speed_step = 1
		KEY_MINUS, KEY_KP_SUBTRACT: speed_step = -1
	if not pause_key and speed_step == 0:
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
		if pause_key and GameSession.can_toggle_pause():
			GameSession.toggle_pause()
		elif speed_step != 0 and GameSession.session.can_manage_time():
			GameSession.shift_game_speed(speed_step)
