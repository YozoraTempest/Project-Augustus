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
	_check(feedback.current_track() == "maintheme", "Menu theme without song rule")
	await _measure("theme", true)
	for level in [0, 100]:
		var error: Error = settings.save_and_apply(settings.window_mode, settings.vsync_enabled,
				settings.game_resolution, {"music": level})
		_check(error == OK, "Apply music level")
		await _measure("music %d" % level, level > 0)

	await _check_player(feedback, dirs[0])
	feedback.use_directory(dirs[1], game.assets)
	_check(feedback.current_track() == "peace_track", "Fallback after corrupt theme")
	await _measure("fallback", true)
	feedback.skip_track()
	_check(feedback.current_track() == "peace_track", "Repeat positive-weight fallback")
	await _measure("repeat", true)

	feedback.use_directory("", null)
	await _measure("stopped", false)
	AudioServer.remove_bus_effect(master, slot)
	await process_frame
	if not failed:
		print("AUGUSTUS_CI_AUDIO_CHECK_OK")
	quit(1 if failed else 0)


func _check_player(feedback: Node, directory: String) -> void:
	var host := Control.new()
	root.add_child(host)
	var player: Node = load("res://scenes/music_player.gd").new()
	host.add_child(player)
	player.setup(directory, true)
	player.layout(root.size, 1.0)
	var view: RefCounted = load("res://ui/runtime/ui_view.gd").new(host)
	_press(view, "musicplayer_button")
	_press(view, "music_pause_button")
	_check(not feedback.is_playing(), "Mini player pauses playback")
	await _measure("paused", false)
	_press(view, "music_next_button")
	_check(feedback.current_track() == "peace_track" and not feedback.is_playing(),
			"Skipping while paused keeps the new track paused")
	await _measure("paused after skip", false)
	_press(view, "play_button")
	_check(feedback.is_playing(), "Full player resumes playback")
	await _measure("resumed", true)

	_press(view, "shuffle_button")
	_check(not feedback.shuffle, "Shuffle button switches to playlist order")
	_press(view, "next_button")
	_check(feedback.current_track() == "maintheme", "Context skips zero-weight track")
	_press(view, "weights_button")
	_press(view, "prev_button")
	_check(feedback.current_track() == "zero_weight", "Previous wraps with weights off")
	_press(view, "close_button")
	_check(not player.close() and feedback.is_playing(), "Closing the player preserves playback")
	host.free()

	feedback.toggle_track("zero_weight")
	_check(feedback.current_track() == "maintheme", "Disabling current advances in order")
	feedback.select_track("zero_weight")
	_check(feedback.current_track() == "maintheme", "Disabled track cannot be selected")
	feedback.toggle_track("zero_weight")
	feedback.select_track("zero_weight")
	_check(feedback.current_track() == "zero_weight", "Enabled track can be selected")
	feedback.toggle_track("zero_weight")
	feedback.toggle_track("maintheme")
	feedback.toggle_track("peace_track")
	_check(feedback.current_track().is_empty() and not feedback.is_playing(), "All tracks disabled")
	await _measure("all disabled", false)
	feedback.toggle_track("zero_weight")
	_check(feedback.current_track() == "zero_weight" and feedback.is_playing(),
			"Re-enabling the only track resumes playback")
	await _measure("re-enabled", true)
	feedback.toggle_context()
	feedback.toggle_shuffle()


func _press(view: RefCounted, key: String) -> void:
	var button := view.get_control(key) as BaseButton
	if button != null and button.is_visible_in_tree() and not button.disabled:
		button.pressed.emit()
	else:
		_check(false, "Unavailable " + key)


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
