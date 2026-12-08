# SPDX-License-Identifier: GPL-3.0-only
extends Node

const NOT_STARTED_MESSAGE := "请先开始游戏"

signal clock_changed
signal world_changed
signal scenario_finished(error: String)
var requested_date := ""
var _loading_date := ""
signal preview_changed
var preview_palette: ImageTexture
var preview_landed := {}
var _preview_bytes := PackedByteArray()
var _lettering_palette := PackedByteArray()
var preview_active := false
var bookmark_index := -1
var applied_bookmark := -1
var custom_date := false
var applied_custom_date := false
var _default_opening_date := ""

# 会话由 Autoload 持有，页面切换不会重建 Rust 世界和地图纹理。
var session: AugustusSession
var sea_reflection: Cubemap
var relief: RefCounted
var country_ink: Array[MultiMesh] = []
var province_ink: Array[MultiMesh] = []
var ink_counts := [0,0]
var _glyphs := {}
signal map_names_changed(level: int)
var _ink_job := -1
var _label_dirty := false
var _ink_rows := []
var _ink_level := -1
var _ink_cursor := 0
var _ink_letters := {}
var _ink_batches: Array[MultiMesh] = []
var _territory_changed := false
var cartographic_font: Font
var map_frame: Array[MultiMesh] = []
var forest: RefCounted
var renderer: AugustusMapRenderer
var assets: AugustusAssetBridge
var ui_font_cache: UiFontCache
var ui_root_context: UiDataContext
var ui_feedback_bus: UiFeedbackBus
var ui_tooltip_manager: UiTooltipManager
var _ui_revision := -1
var backend: AugustusSession
var game_directory := ""
var startup_country := ""
var map_projection := MapMode.ViewType.FLAT
var _startup_requested := false
var _loaded := false
var _last_tick_usec := 0
# 与 augustus mcp 的 screenshot.rs 使用同一组文件：heartbeat、request.json、result.json、shot.png。
var debug_directory := ""
var _debug_heartbeat_usec := 0
var _debug_shot_id := ""
var _debug_capture_queued := false
var _debug_console: CanvasLayer
var _debug_ipc_active := false


func _ready() -> void:
	session = AugustusSession.new()
	renderer = AugustusMapRenderer.new()
	assets = AugustusAssetBridge.new()
	renderer.bind_session(session)
	assets.bind_session(session)
	ui_font_cache = UiFontCache.new(assets)
	ui_root_context = UiDataContext.new(session)
	ui_feedback_bus = UiFeedbackBus.new()
	ui_tooltip_manager = UiTooltipManager.new(session, ui_root_context, ui_font_cache)
	add_child(ui_tooltip_manager)
	backend = session
	var arguments := OS.get_cmdline_user_args()
	var index := arguments.find("--game-dir")
	if index >= 0 and index + 1 < arguments.size():
		game_directory = arguments[index + 1]
		_startup_requested = true
	elif game_directory.is_empty():
		# 命令行优先。没有 --game-dir 时，开局页沿用启动器保存的安装目录。
		game_directory = AppSettings.eu4_directory
	index = arguments.find("--country")
	if index >= 0 and index + 1 < arguments.size():
		startup_country = arguments[index + 1]
	index = arguments.find("--debug-dir")
	if index >= 0 and index + 1 < arguments.size():
		debug_directory = arguments[index + 1]
	if "--debug" in arguments or "--debug-ipc" in arguments:
		session.set_debug_enabled(true)
	if "--debug-ipc" in arguments and not debug_directory.is_empty():
		var error := start_debug_ipc(debug_directory)
		if not error.is_empty():
			push_error("Debug IPC: " + error)
	if session.is_debug_enabled() and DisplayServer.get_name() != "headless":
		mount_debug_console()


func _process(_delta: float) -> void:
	_poll_labels()
	_poll_scenario()
	_advance_clock()
	if _debug_ipc_active:
		for request in session.poll_ipc_requests():
			preload("res://scenes/debug/debug_ipc_router.gd").run(self, request)
	var batch := session.poll_ui_patches(_ui_revision, Time.get_ticks_msec())
	if not batch.is_empty():
		_ui_revision = batch.revision
		ui_root_context.route_patches(batch.patches, batch.revision)
	_serve_debug_screenshot()


func _exit_tree() -> void:
	if _debug_ipc_active:
		stop_debug_ipc()
	ui_root_context.dispose()


func _notification(what: int) -> void:
	if what == NOTIFICATION_PAUSED or what == NOTIFICATION_UNPAUSED:
		# 设置窗口暂停场景时丢弃现实时间间隔，关闭后不会补算停留时间。
		_last_tick_usec = 0


func _advance_clock() -> void:
	# 使用单调时钟，日期推进不受 Engine.time_scale 或渲染帧率影响。
	var now := Time.get_ticks_usec()
	if _last_tick_usec != 0 and is_started():
		var result: Dictionary = session.advance_time(now - _last_tick_usec)
		if result.get("advanced", false):
			clock_changed.emit()
		if result.get("control_changed", false):
			world_changed.emit()
	_last_tick_usec = now


func get_clock_state() -> Dictionary:
	return {} if backend == null else backend.get_clock_state()


func toggle_pause() -> void:
	if not is_started():
		return
	# 先按旧状态结算到本次操作时刻，切速、暂停不会多算或少算这一帧。
	_advance_clock()
	backend.set_game_paused(not backend.get_clock_state().paused)
	clock_changed.emit()


func set_game_speed(multiplier: int) -> void:
	if not is_started():
		return
	_advance_clock()
	var error := backend.set_game_speed(multiplier)
	if not error.is_empty():
		push_error(error)
		return
	clock_changed.emit()


func dispatch_command(kind: String, args: Dictionary = {}) -> Dictionary:
	if not is_started():
		return {"ok": false, "code": "session.not_started", "message": NOT_STARTED_MESSAGE, "outcome": {}}
	_advance_clock()
	var result := session.dispatch_command(kind, args)
	if result.ok:
		if kind == "make_peace" and not args.get("provinces", []).is_empty():
			_territory_changed = true
			refresh_country_labels()
		world_changed.emit()
	return result


func start_construction(province_id: int, building: String) -> String:
	if not is_started():
		return NOT_STARTED_MESSAGE
	_advance_clock()
	var error := backend.start_construction(province_id, building)
	if error.is_empty():
		# 建造即时改变国库与省份状态；日期没有变化时也需要刷新界面。
		world_changed.emit()
	return error


func consume_startup_request() -> bool:
	# 命令行自动进入只执行一次，返回主菜单后不能再次触发。
	var requested := _startup_requested
	_startup_requested = false
	return requested


func start_recruitment(province_id: int, kind: String) -> String:
	if not is_started():
		return NOT_STARTED_MESSAGE
	_advance_clock()
	var error := backend.start_recruitment(province_id, kind)
	if error.is_empty():
		world_changed.emit()
	return error


func cancel_recruitment(province_id: int, order_id: int) -> String:
	if not is_started():
		return NOT_STARTED_MESSAGE
	_advance_clock()
	var error := backend.cancel_recruitment(province_id, order_id)
	if error.is_empty():
		world_changed.emit()
	return error


func has_game() -> bool:
	return _loaded


func move_army(army_id: int, destination: int) -> String:
	if not is_started():
		return NOT_STARTED_MESSAGE
	_advance_clock()
	var error := backend.move_army(army_id, destination)
	if error.is_empty():
		world_changed.emit()
	return error


func stop_army(army_id: int) -> String:
	if not is_started():
		return NOT_STARTED_MESSAGE
	_advance_clock()
	var error := backend.stop_army(army_id)
	if error.is_empty():
		world_changed.emit()
	return error


func retreat_army(army_id: int) -> String:
	if not is_started():
		return NOT_STARTED_MESSAGE
	_advance_clock()
	var error := backend.retreat_army(army_id)
	if error.is_empty():
		world_changed.emit()
	return error


func merge_armies(target: int, sources: PackedInt64Array) -> String:
	if not is_started():
		return NOT_STARTED_MESSAGE
	_advance_clock()
	var error := backend.merge_armies(target, sources)
	if error.is_empty():
		world_changed.emit()
	return error


func split_army(army_id: int, count: int) -> Dictionary:
	if not is_started():
		return {"army_id": 0, "error": NOT_STARTED_MESSAGE}
	_advance_clock()
	var result := backend.split_army(army_id, count)
	if result.error.is_empty():
		world_changed.emit()
	return result


func declare_war(tag: String) -> String:
	if not is_started():
		return NOT_STARTED_MESSAGE
	_advance_clock()
	var error := backend.declare_war(tag)
	if error.is_empty():
		world_changed.emit()
	return error


func make_peace(tag: String, provinces: PackedInt64Array, ducats_loans: int = 0) -> String:
	return dispatch_command("make_peace", {"target": tag, "provinces": provinces, "ducats_loans": ducats_loans}).message

func disband_army(army_id: int) -> String:
	if not is_started():
		return NOT_STARTED_MESSAGE
	_advance_clock()
	var error := backend.disband_army(army_id)
	if error.is_empty():
		world_changed.emit()
	return error


func get_player_country() -> String:
	# 玩家身份由原生会话持有，页面只查询，不维护第二份可写状态。
	return "" if backend == null else backend.get_player_country()


func is_started() -> bool:
	return backend != null and backend.has_started_game()


## 退出选国时丢弃这次访问的选择，同时让旧的后台结果失效；地图纹理继续复用。
func reset_frontend_scenario() -> void:
	bookmark_index = -1
	applied_bookmark = -1
	custom_date = false
	applied_custom_date = false
	choose_date(_default_opening_date)


func choose_date(date: String) -> void:
	requested_date = date
	if scenario_pending():
		var result := session.preview_scenario(date)
		if not result.has_all(["colors", "landed"]):
			_poll_scenario()
			return
		_preview_bytes = result.colors
		preview_landed = result.landed
		var image := Image.create_from_data(256,_preview_bytes.size()/1024,false,Image.FORMAT_RGBA8,_preview_bytes)
		if preview_palette == null:
			preview_palette = ImageTexture.create_from_image(image)
		else:
			preview_palette.update(image)
		preview_active = true
		preview_changed.emit()
		if _lettering_palette != _preview_bytes:
			_lettering_palette = _preview_bytes
			refresh_country_labels()
	else:
		if preview_active:
			_end_preview()
			_lettering_palette.clear()
			refresh_country_labels()
	_poll_scenario()


func _end_preview() -> void:
	if preview_active:
		session.end_scenario_preview()
		preview_active = false
		preview_landed.clear()
		preview_changed.emit()


func apply_preview(material: ShaderMaterial) -> void:
	material.set_shader_parameter("historical_preview",preview_active)
	if preview_active:
		material.set_shader_parameter("historical_palette",preview_palette)


func scenario_pending() -> bool:
	return not requested_date.is_empty() and requested_date != session.get_start_date()


func _poll_scenario() -> void:
	if not _loading_date.is_empty():
		if not session.scenario_ready():
			return
		var apply := _loading_date == requested_date and not is_started()
		var error := session.finish_scenario(apply)
		_loading_date = ""
		if apply:
			_end_preview()
			requested_date = ""
			if error.is_empty():
				applied_bookmark = bookmark_index
				applied_custom_date = custom_date
			else:
				bookmark_index = applied_bookmark
				custom_date = applied_custom_date
				_lettering_palette.clear()
				refresh_country_labels()
			scenario_finished.emit(error)
		return
	if requested_date.is_empty():
		return
	if not scenario_pending() or is_started():
		requested_date = ""
		return
	var error := session.begin_scenario(requested_date)
	if error.is_empty():
		_loading_date = requested_date
	else:
		_end_preview()
		requested_date = ""
		bookmark_index = applied_bookmark
		custom_date = applied_custom_date
		_lettering_palette.clear()
		refresh_country_labels()
		scenario_finished.emit(error)


func start_game(country: String) -> String:
	if scenario_pending():
		return "正在读取所选日期的历史"
	if backend == null:
		return "请先载入开局"
	var error := backend.start_game(country)
	if error.is_empty():
		_last_tick_usec = 0
		clock_changed.emit()
	return error


func load_game(directory: String) -> String:
	return _complete_opening(directory, session.load_map(directory))


func finish_opening(directory: String) -> String:
	return _complete_opening(directory, session.finish_opening())


func _complete_opening(directory: String, error: String) -> String:
	if error.is_empty():
		_loaded = true
		game_directory = directory
		map_projection = MapMode.ViewType.FLAT
		_last_tick_usec = 0
		renderer.bind_session(session)
		assets.bind_session(session)
		_prepare_landscape()
	return error


func save_game(path: String) -> String:
	if not is_started():
		return NOT_STARTED_MESSAGE
	_advance_clock()
	var error := backend.save_game(ProjectSettings.globalize_path(path))
	# 文件读写耗时不作为下一帧的模拟时间。
	_last_tick_usec = 0
	return error


func load_saved_game(path: String) -> String:
	var error := session.load_saved_game(ProjectSettings.globalize_path(path))
	if error.is_empty():
		_end_preview()
		requested_date = ""
		bookmark_index = -1
		applied_bookmark = -1
		custom_date = false
		applied_custom_date = false
		_territory_changed = true
		_loaded = true
		game_directory = session.get_game_directory()
		map_projection = MapMode.ViewType.FLAT
		_last_tick_usec = 0
		renderer.bind_session(session)
		assets.bind_session(session)
		_prepare_landscape()
		if session.is_debug_tainted() and DisplayServer.get_name() != "headless":
			mount_debug_console()
		if _debug_console != null:
			_debug_console.update_badge()
		clock_changed.emit()
		world_changed.emit()
	return error


func _prepare_landscape() -> void:
	_default_opening_date = session.get_start_date()
	for item: Dictionary in assets.get_bookmarks():
		if item.get("default",false):
			_default_opening_date = str(item.date)
			break
	sea_reflection = _load_reflection(game_directory, "map/terrain/reflection.dds")
	relief = null
	forest = null
	var details := renderer.get_surface_details()
	if not details.has("height_coast"):
		return
	relief = preload("res://scenes/map/relief_field.gd").new()
	var dimensions := Vector2(session.get_map_size())
	relief.build(details.height_coast.get_image(), dimensions)
	session.set_ink_ground(relief.cells,dimensions,relief.heights)
	map_frame = preload("res://scenes/map/forest.gd").build_frames(game_directory,dimensions)
	_glyphs.clear()
	_lettering_palette.clear()
	preview_palette = null
	province_ink.clear()
	country_ink.clear()
	_ink_rows.clear()
	_ink_batches.clear()
	_ink_letters.clear()
	ink_counts = [0,0]
	_ink_level = -1
	_ink_job = 1
	_label_dirty = true
	session.begin_lettering(false)
	var book := SystemFont.new()
	book.font_names = PackedStringArray(["Palatino Linotype", "Georgia", "Microsoft YaHei"])
	cartographic_font = book
	if details.has("forest"):
		forest = preload("res://scenes/map/forest.gd").new()
		forest.build(game_directory, details.forest.get_image(), dimensions, relief)


func refresh_country_labels() -> void:
	_label_dirty = true
	# 旧国名仍按最新归属裁切；新布局整批替换，不因快速连点反复清屏。


func _poll_labels() -> void:
	if cartographic_font == null:
		return
	if _ink_level >= 0:
		if _ink_level == 0 and _label_dirty:
			_ink_level = -1
		else:
			var end := mini(_ink_rows.size(),_ink_cursor + 96)
			var writer := preload("res://scenes/map/map_names.gd")
			writer.typeset(_ink_rows.slice(_ink_cursor,end),cartographic_font,_glyphs,_ink_level == 0,_ink_letters)
			if end == _ink_rows.size() or end%576 == 0:
				_ink_batches.append_array(writer.batches_for(_ink_letters,_glyphs))
				_ink_letters.clear()
			_ink_cursor = end
			if end < _ink_rows.size():
				return
			ink_counts[_ink_level] = _ink_rows.size()
			if _ink_level == 1:
				province_ink = _ink_batches
			else:
				country_ink = _ink_batches
			map_names_changed.emit(_ink_level)
			_ink_level = -1
		_ink_batches = []
		_ink_letters.clear()
		_ink_rows = []
	if _ink_job >= 0:
		if not session.lettering_ready():
			return
		var rows := session.finish_lettering(_ink_job == 0)
		if _ink_job == 1 or not _label_dirty:
			_ink_level = _ink_job
			_ink_rows = rows
			_ink_cursor = 0
		_ink_job = -1
		return
	if _label_dirty:
		_ink_job = 0
		_label_dirty = false
		session.begin_lettering(true)


## 拆分原版 DDS 的六个立方体面；海水反射按视线和动态波面法线采样。
func _load_reflection(root: String, relative: String) -> Cubemap:
	var bytes := assets.read_content_bytes(root, relative)
	if bytes.size() < 128 or bytes.slice(0, 4).get_string_from_ascii() != "DDS " or (bytes.decode_u32(112) & 0xfe00) != 0xfe00:
		return null
	var header := bytes.slice(0, 128)
	header.encode_u32(112, 0)
	var stride := (bytes.size() - 128) / 6
	var faces: Array[Image] = []
	for face in 6:
		var image := Image.new()
		if image.load_dds_from_buffer(header + bytes.slice(128 + face * stride, 128 + (face + 1) * stride)) != OK:
			return null
		faces.append(image)
	var cube := Cubemap.new()
	return cube if cube.create_from_images(faces) == OK else null


func _serve_debug_screenshot() -> void:
	if debug_directory.is_empty():
		return
	var now := Time.get_ticks_usec()
	if now - _debug_heartbeat_usec >= 200_000:
		_debug_heartbeat_usec = now
		_write_debug_file("heartbeat", str(int(Time.get_unix_time_from_system())))
	if _debug_capture_queued:
		return
	var request_path := debug_directory.path_join("request.json")
	if not FileAccess.file_exists(request_path):
		return
	var parsed: Variant = JSON.parse_string(FileAccess.get_file_as_string(request_path))
	if typeof(parsed) != TYPE_DICTIONARY:
		return
	var id := str(parsed.get("id", ""))
	if id.is_empty() or id == _debug_shot_id:
		return
	_debug_shot_id = id
	_debug_capture_queued = true
	RenderingServer.frame_post_draw.connect(_capture_debug_viewport, CONNECT_ONE_SHOT)


func _capture_debug_viewport() -> void:
	_debug_capture_queued = false
	var image := get_viewport().get_texture().get_image()
	var error := ""
	if image == null or image.is_empty():
		error = "当前窗口没有可保存的画面"
	elif image.save_png(debug_directory.path_join("shot.png")) != OK:
		error = "无法保存截图"
	_write_debug_file("result.json", JSON.stringify({"id": _debug_shot_id, "error": error}))


func _write_debug_file(file_name: String, text: String) -> void:
	var path := debug_directory.path_join(file_name)
	var file := FileAccess.open(path, FileAccess.WRITE)
	if file:
		file.store_string(text)


func clear_game() -> void:
	session.return_to_opening()
	if _debug_console != null:
		_debug_console.update_badge()
	if _territory_changed:
		_territory_changed = false
		refresh_country_labels()
	map_projection = MapMode.ViewType.FLAT
	_last_tick_usec = 0


func start_debug_ipc(directory: String) -> String:
	var error := session.start_debug_ipc(ProjectSettings.globalize_path(directory))
	_debug_ipc_active = error.is_empty() or _debug_ipc_active
	return error


func stop_debug_ipc() -> void:
	_debug_ipc_active = false
	session.stop_debug_ipc()


func mount_debug_console() -> CanvasLayer:
	if not session.is_debug_enabled():
		return null
	if _debug_console == null:
		_debug_console = preload("res://scenes/debug/debug_console.gd").new()
		_debug_console.name = "DebugConsole"
		_debug_console.session_host = self
		add_child(_debug_console)
	return _debug_console


func exec_debug_line(line: String) -> Dictionary:
	var result := session.exec_console_line(line)
	publish_debug_change("debug_exec", result)
	return result


func publish_debug_change(method: String, result: Dictionary) -> void:
	if not result.ok:
		return
	if result.data.get("control_changed", false):
		_territory_changed = true
		refresh_country_labels()
	if _debug_console != null:
		_debug_console.update_badge()
	if method in ["debug_exec", "advance"]:
		_last_tick_usec = Time.get_ticks_usec()
		clock_changed.emit()
	world_changed.emit()
