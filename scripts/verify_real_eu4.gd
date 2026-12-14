# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const OPENING := "1444.11.11"
var game: Node
var failure := ""


func _initialize() -> void:
	call_deferred("_run")


func _wait_for(stage: String, ready: Callable, timeout_ms := 60000) -> bool:
	var deadline := Time.get_ticks_msec() + timeout_ms
	while not ready.call():
		if Time.get_ticks_msec() >= deadline:
			failure = "Timed out after %d ms waiting for %s" % [timeout_ms, stage]
			return false
		await process_frame
	return true


func _run() -> void:
	game = root.get_node("GameSession")
	var args := OS.get_cmdline_user_args()
	var directory := args[0]
	var mods := args.slice(2)
	failure = game.session.begin_opening_with_mods(directory, mods)
	if failure.is_empty() and await _wait_for("opening preparation", game.session.opening_is_prepared):
		failure = game.finish_opening(directory)
	if failure.is_empty() and game.active_mods != mods:
		failure = "Unexpected active mods: %s" % str(game.active_mods)
	if failure.is_empty() and game.session.get_start_date() != OPENING:
		failure = "Expected opening date " + OPENING
	if failure.is_empty():
		if args[1] == "hud":
			await _hud()
		else:
			await _sample()
	if not failure.is_empty():
		printerr(failure)
		quit(1)
		return
	print("AUGUSTUS_REAL_OK")
	quit()


func _hud() -> void:
	var was_paused := paused
	game.startup_country = "FRA"
	if change_scene_to_file("res://scenes/country_select/country_select.tscn") != OK:
		failure = "Cannot load country selection"
		return
	var in_game := func() -> bool:
		return current_scene != null and current_scene.scene_file_path == "res://scenes/game/game.tscn"
	if not await _wait_for("country selection to enter the game scene", in_game):
		return
	var scene := current_scene
	if not await _wait_for("opening HUD", func(): return is_instance_valid(scene) and scene.opening_hud_built):
		return
	if not await _wait_for("HUD pause restoration", func(): return paused == was_paused, 10000):
		return
	await process_frame
	if not scene.opening_hud_built or game.get_player_country() != "FRA":
		failure = "Expected FRA opening HUD"


func _sample() -> void:
	var entries: Array = game.bookmarks
	var opening := entries.find_custom(func(b: Dictionary) -> bool: return b.default)
	if opening < 0 or entries[opening].date != OPENING or entries.back().date == OPENING:
		failure = "Missing default or later bookmark"
		return
	print("Bookmark sample 2/", entries.size(), " (latest, default)")
	for index in [entries.size() - 1, opening]:
		var item: Dictionary = entries[index]
		var title: String = game.assets.localisation_source(item.name)
		var desc: String = game.assets.localisation_source(item.desc)
		for value in [title, desc]:
			if value.is_empty() or "�" in value or "Ã" in value or "Â§" in value or "???" in value:
				failure = "Invalid localisation for " + item.name
				return
		print(item.date, " ", title)
		game.bookmark_index = index
		game.custom_date = false
		game.choose_date(item.date)
		if not await _wait_for("bookmark " + item.name, func(): return not game.scenario_pending()):
			return
		if game.session.get_start_date() != item.date:
			failure = "Bookmark switch failed: " + item.name
			return
	var bus := AudioServer.get_bus_index(&"Master")
	var slot := AudioServer.get_bus_effect_count(bus)
	var capture := AudioEffectCapture.new()
	capture.buffer_length = 0.5
	AudioServer.add_bus_effect(bus, capture)
	await _listen(capture, true)
	if failure.is_empty():
		failure = game.start_game("FRA")
	if failure.is_empty():
		await _listen(capture, false)
	AudioServer.remove_bus_effect(bus, slot)


func _listen(capture: AudioEffectCapture, menu: bool) -> void:
	var feedback: Node = game.ui_feedback
	var deadline := Time.get_ticks_msec() + 10000
	var peak := 0.0
	while Time.get_ticks_msec() < deadline:
		await process_frame
		if game.is_started() == menu or not feedback.is_playing():
			continue
		var track: String = feedback.current_track()
		if track.is_empty() or (track == "maintheme") != menu:
			continue
		capture.clear_buffer()
		# Discard audio already queued during the transition between tracks.
		while not capture.can_get_buffer(4096) and Time.get_ticks_msec() < deadline:
			await process_frame
		if not capture.can_get_buffer(4096):
			failure = "Timed out waiting for audio buffer: " + track
			return
		capture.get_buffer(4096)
		while Time.get_ticks_msec() < deadline:
			await process_frame
			for frame in capture.get_buffer(capture.get_frames_available()):
				peak = maxf(peak, maxf(absf(frame.x), absf(frame.y)))
			if peak > 0.001:
				print(track, " peak=", peak)
				return
	failure = "Missing or silent music, menu=%s track=%s" % [menu, feedback.current_track()]
