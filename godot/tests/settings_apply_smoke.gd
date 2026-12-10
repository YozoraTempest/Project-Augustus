# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const SETTINGS := "res://scenes/settings/settings_dialog.tscn"
const INITIAL_LEVELS := {"master": 80, "music": 65, "effects": 36}

var _settings: Node
var _failures: Array[String] = []


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	var scratch := OS.get_environment("AUGUSTUS_TEST_SETTINGS_SCRATCH")
	if directory.is_empty() or scratch.is_empty() or not DirAccess.dir_exists_absolute(scratch):
		printerr("Set AUGUSTUS_TEST_EU4_DIR and AUGUSTUS_TEST_SETTINGS_SCRATCH; run with isolated APPDATA.")
		quit(2)
		return
	_settings = root.get_node("AppSettings")
	var previous_config: String = _settings.config_path
	_settings.config_path = scratch.path_join("settings-apply-smoke.cfg")
	root.get_node("GameSession").game_directory = directory
	root.size = Vector2i(1280, 720)
	await process_frame
	for frontend in [true, false]:
		await _check_dialog(frontend)
	DirAccess.remove_absolute(_settings.config_path)
	_settings.config_path = previous_config
	for failure in _failures:
		printerr("[SETTINGS_APPLY] ", failure)
	if _failures.is_empty():
		print("[SETTINGS_APPLY] PASS")
	quit(int(not _failures.is_empty()))


func _check_dialog(frontend: bool) -> void:
	var kind := "frontend" if frontend else "in-game"
	paused = not frontend
	var original_pause := paused
	if not _expect(_settings.save_and_apply(Window.MODE_WINDOWED, true, Vector2i.ZERO, INITIAL_LEVELS, 1.0) == OK,
		"%s isolated starting settings are written" % kind):
		return
	var dialog := _open(frontend)
	if not _expect(dialog._gui != null and paused, "%s opens the stock settings and pauses" % kind):
		dialog.free()
		return
	await process_frame
	_click(dialog._tabs[1])
	await process_frame
	var video: Control = dialog._pages[1]
	_click(dialog._vsync)
	var increase: Button = dialog._gui.find_named("increase_settings_item_button", video)
	_click(increase)
	var draft_scale: float = dialog._draft_gui_scale
	_expect(not dialog._vsync.button_pressed, "%s VSync edit reaches the draft" % kind)
	_expect(is_equal_approx(draft_scale, 1.1), "%s GUI scale click at %s reaches the draft (got %s)" %
		[kind, increase.get_global_rect(), draft_scale])
	_click(dialog._tabs[2])
	var volume: Slider = dialog._sliders.master
	_click(volume, Vector2(0.25, 0.5))
	var draft_volume := roundi(volume.ratio * 100)
	_expect(draft_volume < INITIAL_LEVELS.master, "%s audio edit reaches the draft" % kind)
	_click(dialog._gui.find_named("ApplyButton"))
	await process_frame
	if not _expect(not is_instance_valid(dialog), "%s Apply closes the dialog after saving" % kind):
		dialog.free()
	_expect(paused == original_pause, "%s Apply restores the previous pause state" % kind)
	var config := ConfigFile.new()
	_expect(config.load(_settings.config_path) == OK and not config.get_value("display", "vsync", true)
		and is_equal_approx(config.get_value("display", "gui_scale", 0.0), draft_scale)
		and config.get_value("audio", "master", -1) == draft_volume, "%s Apply persists the draft" % kind)
	_expect(not _settings.vsync_enabled and is_equal_approx(_settings.gui_scale, draft_scale)
		and _settings.audio_levels.master == draft_volume, "%s Apply updates live settings" % kind)
	dialog = _open(frontend)
	_expect(not dialog._vsync.button_pressed and is_equal_approx(dialog._draft_gui_scale, draft_scale)
		and roundi((dialog._sliders.master as Slider).ratio * 100) == draft_volume,
		"%s reopened controls show the applied settings" % kind)
	await process_frame
	_click(dialog._tabs[1])
	_click(dialog._vsync)
	_expect(dialog._vsync.button_pressed, "%s has a new draft before canceling" % kind)
	_click(dialog._gui.find_named("BackButton"))
	await process_frame
	if not _expect(not is_instance_valid(dialog), "%s Back closes the dialog" % kind):
		dialog.free()
	_expect(paused == original_pause, "%s Back restores the previous pause state" % kind)
	_expect(config.load(_settings.config_path) == OK and not config.get_value("display", "vsync", true),
		"%s Back leaves the saved settings untouched" % kind)
	dialog = _open(frontend)
	_expect(not dialog._vsync.button_pressed, "%s reopening after Back discards the draft" % kind)
	dialog.free()


func _open(frontend: bool) -> Node:
	var dialog: Node = load(SETTINGS).instantiate()
	dialog.frontend = frontend
	root.add_child(dialog)
	dialog.popup_centered()
	return dialog


func _click(control: Control, relative := Vector2(0.5, 0.5)) -> void:
	var point := control.get_global_transform_with_canvas() * (control.size * relative)
	var motion := InputEventMouseMotion.new()
	motion.position = point
	root.push_input(motion, true)
	for pressed in [true, false]:
		var event := InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.position = point
		event.global_position = point
		event.pressed = pressed
		root.push_input(event, true)


func _expect(condition: bool, message: String) -> bool:
	if not condition:
		_failures.append(message)
	return condition
