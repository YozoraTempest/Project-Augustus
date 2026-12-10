# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

# Use the launcher's release feature and --headless --script res://tests/runtime_speed_headless.gd
# -- --game-dir "<EU4>" --country BYZ, with or without --near.
const MENU := "res://scenes/main_menu/main_menu.tscn"
const GAME := "res://scenes/game/game.tscn"
const START := "1444.11.11"
const CONSTANTINOPLE := 151
const DAYS := 128
const MAP_CONTROL := 1 << 9

var _game_session: Node
var _commit: Dictionary


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if DisplayServer.get_name() != "headless" or not OS.has_feature("augustus_optimized") or not "--game-dir" in args or not "--country" in args:
		_fail("需要 --headless、正式 release feature、--game-dir 和 --country BYZ")
		return
	Engine.max_fps = 60
	_game_session = root.get_node("GameSession")
	var launcher: String = ProjectSettings.get_setting("application/run/main_scene")
	if change_scene_to_file(launcher) != OK or not await _wait_scene(MENU):
		_fail("正式启动器未进入主菜单")
		return
	current_scene.call("_start_game")
	if not await _wait_scene(GAME):
		_fail("选国页未进入游戏")
		return
	var map := current_scene.get_node("%MapView")
	var clock: Dictionary = _game_session.get_clock_state()
	if clock.get("date") != START or not clock.get("paused", false) or _game_session.get_player_country() != "BYZ":
		_fail("开局不是暂停的拜占庭 %s：%s" % [START, clock])
		return

	var near := "--near" in args
	if near:
		map.focus_province(CONSTANTINOPLE)
	var expected_selection := CONSTANTINOPLE if near else 0
	if map.selected_province != expected_selection or (near and map.zoom_level < 8.0):
		_fail("未设置目标镜头和选中省份")
		return
	var speed := current_scene.find_child("SpeedControlsBinder", true, false)
	if speed == null or not speed.get("_original"):
		_fail("未加载原版速度控件")
		return
	var speed_view: Object = speed.get("view")
	_game_session.set_game_speed(2)
	if not await _wait_speed(2):
		return
	(speed_view.get_control("button_speedup") as BaseButton).pressed.emit()
	if not await _wait_speed(3):
		return
	await create_timer(0.0).timeout
	var indicator: Control = speed_view.get_control("speed_indicator")
	if int(indicator.get_meta("_ui_view_frame", [0, 0, -1])[2]) != 7:
		_fail("暂停时的第 3 档未使用原版第 8 帧")
		return
	_press_key(KEY_KP_ADD)
	_press_key(KEY_KP_ADD)
	if not await _wait_speed(5):
		return
	_press_key(KEY_KP_SUBTRACT)
	if not await _wait_speed(4):
		return
	_game_session.world_committed.connect(func(change: Dictionary) -> void: _commit = change)
	_game_session.set_game_speed(5)
	for frame in 90:
		await process_frame
	clock = _game_session.get_clock_state()
	if clock.date != START or not clock.paused or clock.speed != 5:
		_fail("预热后时钟应仍暂停在开局，速度应为 5 档：%s" % clock)
		return
	print("RUNTIME_SPEED setup ", JSON.stringify({
		"scenario": "near_selected" if near else "default_unselected",
		"date": START, "country": "BYZ", "camera": str(map.camera.position),
		"zoom": map.zoom_level, "viewport": str(map.map_viewport.size),
		"selected": map.selected_province, "speed_level": clock.speed, "pid": OS.get_process_id(),
	}))

	await process_frame
	var elapsed := 0.0
	var days := 0
	var next_checkpoint := 32
	var wartime := false
	var date: String = START
	var start_day := _day_number(START)
	var all_usec: Array[int] = []
	var day_usec: Array[int] = []
	var month_usec: Array[int] = []
	var control: Array[Dictionary] = []
	var observed_date_batches := 0
	var start := Time.get_ticks_usec()
	_game_session.toggle_pause()
	while days < DAYS and elapsed < 90.0:
		_commit = {}
		var frame_start := Time.get_ticks_usec()
		# process_frame 开始计时，零秒计时器在场景处理和延迟 HUD 刷新之后停止计时。
		await create_timer(0.0).timeout
		var end := Time.get_ticks_usec()
		var work := end - frame_start
		elapsed = (end - start) / 1_000_000.0
		all_usec.append(work)
		if _commit.get("date_changed", false):
			observed_date_batches += 1
			date = str(_game_session.get_clock_state().date)
			days = _day_number(date) - start_day
			day_usec.append(work)
		if _commit.get("month_ticked", false):
			month_usec.append(work)
		if int(_commit.get("domains", 0)) & MAP_CONTROL:
			control.append({"date": date, "frame_ms": work / 1000.0, "dirty_provinces": _commit.provinces.size()})
		if days >= next_checkpoint:
			var wars := {}
			for tag in ["BYZ", "TUR", "FRA", "ENG", "HUN"]:
				var opponents: PackedStringArray = _game_session.backend.get_country_diplomacy(tag).get("wars", PackedStringArray())
				if not opponents.is_empty():
					wars[tag] = Array(opponents)
			wartime = wartime or not wars.is_empty()
			print("RUNTIME_SPEED milestone ", JSON.stringify({
				"date": date, "days": days, "elapsed_seconds": elapsed,
				"wars": wars,
			}))
			next_checkpoint += 32
		if days < DAYS:
			await process_frame

	_game_session.toggle_pause()
	print("RUNTIME_SPEED result ", JSON.stringify({
		"end": date, "days": days, "elapsed_seconds": elapsed, "days_per_second": days / elapsed,
		"frame_work": _percentiles(all_usec), "date_frame_work": _percentiles(day_usec),
		"month_frame_work": _percentiles(month_usec), "date_batches": observed_date_batches,
		"control_frames": control,
	}))
	if days < DAYS or month_usec.size() < 2 or not wartime or map.selected_province != expected_selection:
		_fail("未完成跨月战时测量或测量期间丢失了选中省份")
		return
	quit(0)


func _wait_scene(path: String) -> bool:
	var deadline := Time.get_ticks_msec() + 180_000
	while Time.get_ticks_msec() < deadline:
		await process_frame
		if current_scene != null and current_scene.scene_file_path == path:
			return true
	return false


func _wait_speed(level: int) -> bool:
	var deadline := Time.get_ticks_msec() + 2000
	while Time.get_ticks_msec() < deadline:
		await process_frame
		if _game_session.get_clock_state().get("speed", 0) == level:
			return true
	_fail("速度控件未切换至第 %d 档" % level)
	return false


func _press_key(code: int) -> void:
	var key := InputEventKey.new()
	key.keycode = code
	key.pressed = true
	Input.parse_input_event(key)


func _day_number(value: String) -> int:
	var parts := value.split(".")
	var seconds := Time.get_unix_time_from_datetime_dict({"year": int(parts[0]), "month": int(parts[1]), "day": int(parts[2])})
	return int(seconds / 86400.0)


func _percentiles(usec: Array[int]) -> Dictionary:
	if usec.is_empty():
		return {"count": 0}
	usec.sort()
	return {
		"count": usec.size(), "max_ms": usec.back() / 1000.0,
		"p95_ms": usec[ceili(usec.size() * 0.95) - 1] / 1000.0,
		"p99_ms": usec[ceili(usec.size() * 0.99) - 1] / 1000.0,
	}


func _fail(message: String) -> void:
	printerr("RUNTIME_SPEED FAIL ", message)
	quit(1)
