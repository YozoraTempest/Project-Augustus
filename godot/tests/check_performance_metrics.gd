# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const Capture := preload("res://scenes/debug/performance_capture.gd")


static func run(tree: SceneTree, game: Node, advance: Callable, save_path: String) -> String:
	var panel := load("res://scenes/debug/performance_panel.gd") as GDScript
	if panel._duration(0.0377) != "0.038" or panel._duration(0.0001) != "<0.001":
		return "Short simulation days must not display as zero"
	if not _frames():
		return "Frame percentiles included the first tick or stale intervals"
	if game.performance_metrics(false).enabled or game.set_performance_metrics_enabled(true):
		return "Performance capture was available without debug mode"
	game.session.set_debug_enabled(true)
	var console: Node = game.mount_debug_console()
	await console._execute("perf on")
	if console._metrics != null:
		return "Performance overlay opened without a scene clock"
	var scene := Control.new()
	tree.root.add_child(scene)
	tree.current_scene = scene
	var clock := SpeedControlsBinder.new()
	clock.name = "SpeedControlsBinder"
	scene.add_child(clock)
	clock.owner = scene
	clock.unique_name_in_owner = true
	clock.setup(null, null)
	var error := await _exercise(tree, game, console, advance, save_path)
	scene.free()
	if error.is_empty() and (console._metrics != null or not await _wait(tree, game, false)):
		error = "Capture survived its clock"
	game.session.set_debug_enabled(false)
	return error


static func _exercise(tree: SceneTree, game: Node, console: Node, advance: Callable, save_path: String) -> String:
	_toggle(tree)
	if not console._line_edit.has_focus():
		return "F10 did not focus the console"
	console.runtime.view.get_control("perf").pressed.emit()
	_toggle(tree, KEY_QUOTELEFT)
	if console._line_edit.has_focus() or console._metrics == null or not await _wait(tree, game, true):
		return "Closing the console did not leave only the overlay"
	var panel: Control = console._metrics
	if panel.get_mouse_filter_with_override() != Control.MOUSE_FILTER_IGNORE or panel.get_focus_mode_with_override() != Control.FOCUS_NONE:
		return "Performance overlay captured input"
	if not await advance.call(2):
		return "No live days during performance capture"
	await tree.process_frame
	await tree.process_frame
	var summary: Dictionary = game.performance_metrics(false)
	var data: Dictionary = game.performance_metrics(true)
	if summary.has("samples") or not data.enabled or data.days < 2 or data.full_year or data.samples.size() != data.days:
		return "Expected a partial window and opt-in day records"
	if data.end_date != game.get_clock_state().date or data.samples.back().date != data.end_date or panel.capture.refreshed != data.end_date:
		return "Paused date did not reach the panel"
	var table: Array = panel.capture.table(data)
	if table.size() != data.days + 3 or table[0][6] != "total_ms" or table[1][0] != "window" or table.back()[0] != "frontend":
		return "CSV mixed frame and day samples"
	for i in data.days:
		var row: PackedStringArray = table[i + 2]
		if row.size() != table[0].size() or row[0] != "day" or row[2] != data.samples[i].date or not row[15].is_empty():
			return "Day CSV lost calendar order or contained frame measurements"
	await console._execute("perf export unexpected.csv")
	if console._log.get_parsed_text().contains("metrics.csv"):
		return "Performance export accepted a caller-supplied file name"
	# Only the CI session owns a temporary profile and an exclusive blocker file.
	var base := save_path.get_base_dir()
	var user := OS.get_user_data_dir().replace("\\", "/")
	if not user.begins_with(base + "/") or not base.get_file().begins_with("augustus-ci-"):
		return "Performance export test requires an isolated CI profile"
	var blocker := base.path_join("performance.blocker")
	var folder := user.path_join("performance")
	var directory := DirAccess.open(user)
	if directory == null or directory.file_exists("performance") or directory.dir_exists("performance") or directory.is_link("performance"):
		return "Expected a fresh performance directory"
	if DirAccess.rename_absolute(blocker, folder) != OK:
		return "Could not prepare failed export"
	console._log.clear()
	await console._execute("perf export")
	var output: String = console._log.get_parsed_text()
	var failure := console.tr("AUG_PERF_FAILED").get_slice("%s", 0)
	if DirAccess.rename_absolute(folder, blocker) != OK or output.contains("metrics.csv") or failure.is_empty() or not output.contains(failure):
		return "Blocked export lost the existing file or did not report failure"
	await console._execute("perf export")
	if not console._log.get_parsed_text().contains("metrics.csv") or game.session.is_debug_tainted():
		return "Local performance export failed or tainted the session"
	await console._execute("perf export")
	# session_load uses this same entry without replacing the scene or clock.
	if game.load_saved_game(save_path + ".old").is_empty() or console._metrics != panel:
		return "Rejected load discarded the active performance panel"
	if game.performance_metrics(false).get("days") != data.days:
		return "Rejected load lost the current performance samples"
	var load_error: String = game.load_saved_game(save_path)
	if not load_error.is_empty() or console._metrics != null or game.performance_metrics(true).enabled:
		return "Same-scene restore retained the previous performance window: " + load_error
	console._log.clear()
	await console._execute("perf export")
	if console._log.get_parsed_text().contains("metrics.csv"):
		return "A replaced session could still export stale samples"
	await console._execute("perf on")
	if console._metrics == null or not await _wait(tree, game, true):
		return "Performance capture could not restart after same-scene restore"
	panel = console._metrics
	if not await advance.call(1) or game.performance_metrics(false).get("days", 0) == 0:
		return "Restarted panel did not collect after restore"
	await console._execute("perf reset")
	if not await _wait(tree, game, true) or console._metrics == panel:
		return "Performance reset kept old samples"
	await console._execute("perf off")
	if console._metrics != null or not await _wait(tree, game, false):
		return "Performance capture did not stop"
	await console._execute("perf on")
	return "" if await _wait(tree, game, true) else "Capture could not restart"


static func _wait(tree: SceneTree, game: Node, enabled: bool) -> bool:
	var deadline := Time.get_ticks_msec() + 3000
	while Time.get_ticks_msec() < deadline:
		await tree.process_frame
		var data: Dictionary = game.performance_metrics(false)
		if data.enabled == enabled and data.get("days", 0) == 0:
			return true
	return false


static func _toggle(tree: SceneTree, key := KEY_F10) -> void:
	var event := InputEventKey.new()
	event.keycode = key
	event.physical_keycode = key
	event.pressed = true
	tree.root.push_input(event, true)
	event = event.duplicate()
	event.pressed = false
	tree.root.push_input(event, true)


static func _frames() -> bool:
	var capture := Capture.new()
	var now := 0
	capture.frame(now)
	if capture.frame_stats().count != 0:
		return false
	for i in range(1, 101):
		now += i * 1000
		capture.frame(now)
	if capture.frame_stats() != {"count": 100, "p95_ms": 95.0, "p99_ms": 99.0}:
		return false
	for i in Capture.FRAME_LIMIT:
		now += 3000
		capture.frame(now)
	return capture.frame_stats() == {"count": Capture.FRAME_LIMIT, "p95_ms": 3.0, "p99_ms": 3.0}
