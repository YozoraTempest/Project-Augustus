# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const FRAMES := 4096
var capture := AudioEffectCapture.new()
var failed := false


func _initialize() -> void:
	call_deferred("_run")


func _run() -> void:
	var game := root.get_node("GameSession")
	var settings := root.get_node("AppSettings")
	var feedback: Node = game.ui_feedback
	var dirs := OS.get_cmdline_user_args()
	for name in [&"Music", &"Effects"]:
		var bus := AudioServer.get_bus_index(name)
		_check(bus >= 0 and AudioServer.get_bus_send(bus) == &"Master", "%s route" % name)

	var master := AudioServer.get_bus_index(&"Master")
	var slot := AudioServer.get_bus_effect_count(master)
	capture.buffer_length = 0.5
	AudioServer.add_bus_effect(master, capture)
	feedback.use_directory(dirs[0], game.assets)
	_check(feedback._last_track == "maintheme", "Menu theme without song rule")
	await _measure("theme", true)
	for level in [0, 100]:
		var error: Error = settings.save_and_apply(settings.window_mode, settings.vsync_enabled,
				settings.game_resolution, {"music": level})
		_check(error == OK, "Apply music level")
		await _measure("music %d" % level, level > 0)

	feedback.use_directory(dirs[1], game.assets)
	_check(feedback._last_track == "peace_track", "Fallback after corrupt theme")
	await _measure("fallback", true)
	feedback._next_track()
	_check(feedback._last_track == "peace_track", "Repeat positive-weight fallback")
	await _measure("repeat", true)

	feedback.use_directory("", null)
	await _measure("stopped", false)
	AudioServer.remove_bus_effect(master, slot)
	await process_frame
	if not failed:
		print("AUGUSTUS_CI_AUDIO_CHECK_OK")
	quit(1 if failed else 0)


func _measure(label: String, audible: bool) -> void:
	capture.clear_buffer()
	var deadline := Time.get_ticks_msec() + 5000
	while not capture.can_get_buffer(2 * FRAMES):
		if Time.get_ticks_msec() >= deadline:
			_check(false, label + " capture timed out")
			return
		await process_frame
	# Discard the transition after changing the player or bus volume.
	capture.get_buffer(FRAMES)
	var peak := 0.0
	for sample in capture.get_buffer(FRAMES):
		peak = maxf(peak, maxf(absf(sample.x), absf(sample.y)))
	print(label, " peak=", peak)
	_check(peak > 0.01 if audible else peak < 0.001, label + " unexpected peak")


func _check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		printerr(message)
