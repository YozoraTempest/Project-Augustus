# SPDX-License-Identifier: GPL-3.0-only
extends Node

signal clock_changed
signal world_changed
signal scenario_finished(error: String)
var requested_date := ""
var _loading_date := ""
signal preview_changed
var preview_palette: ImageTexture
var preview_landed := {}
var _preview_bytes := PackedByteArray()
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
var ink_tiles := [{}, {}]
var ink_counts := [0,0]
var _bookmark_tiles := {}
var _ink_date := ""
var _glyphs := {}
signal map_names_changed(level: int)
var _ink_job := -1
var _label_dirty := false
var _discard_country_job := false
var _territory_changed := false
var cartographic_font: Font
var map_font_atlas: Texture2D
var _map_fallback := SystemFont.new()
var map_frame: Array[MultiMesh] = []
var forest: RefCounted
var settlement_library: RefCounted
var renderer: AugustusMapRenderer
var assets: AugustusAssetBridge
var backend: AugustusSession
var game_directory := "":
	set(value):
		if game_directory == value:
			return
		game_directory = value
		if not value.is_empty() and DisplayServer.get_name() == "Windows":
			var icon := value.path_join("assets/icon.ico")
			if FileAccess.file_exists(icon):
				DisplayServer.set_native_icon.call_deferred(icon)
var ui_feedback := preload("res://ui/runtime/ui_feedback.gd").new()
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


func _ready() -> void:
	session = AugustusSession.new()
	renderer = AugustusMapRenderer.new()
	assets = AugustusAssetBridge.new()
	renderer.bind_session(session)
	assets.bind_session(session)
	backend = session
	add_child(ui_feedback)
	preview_changed.connect(_refresh_forest_ownership)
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


func _process(delta: float) -> void:
	_poll_labels()
	_poll_scenario()
	_advance_clock()
	_serve_debug_screenshot()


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
			_refresh_forest_ownership()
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


<<<<<<< Updated upstream
=======
func dispatch_command(kind: String, args: Dictionary = {}) -> Dictionary:
	if not is_started():
		return {"ok": false, "code": "session.not_started", "message": "请先开始游戏", "outcome": {}}
	_advance_clock()
	var result := session.dispatch_command(kind, args)
	if result.ok:
		if kind == "make_peace" and not args.provinces.is_empty():
			_territory_changed = true
			_refresh_forest_ownership()
			refresh_country_labels()
		world_changed.emit()
	return result


>>>>>>> Stashed changes
func start_construction(province_id: int, building: String) -> String:
	if not is_started():
		return "请先开始游戏"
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
		return "请先开始游戏"
	_advance_clock()
	var error := backend.start_recruitment(province_id, kind)
	if error.is_empty():
		world_changed.emit()
	return error


func cancel_recruitment(province_id: int, order_id: int) -> String:
	if not is_started():
		return "请先开始游戏"
	_advance_clock()
	var error := backend.cancel_recruitment(province_id, order_id)
	if error.is_empty():
		world_changed.emit()
	return error


func has_game() -> bool:
	return _loaded


func move_army(army_id: int, destination: int) -> String:
	if not is_started():
		return "请先开始游戏"
	_advance_clock()
	var error := backend.move_army(army_id, destination)
	if error.is_empty():
		world_changed.emit()
	return error


func stop_army(army_id: int) -> String:
	if not is_started():
		return "请先开始游戏"
	_advance_clock()
	var error := backend.stop_army(army_id)
	if error.is_empty():
		world_changed.emit()
	return error


func retreat_army(army_id: int) -> String:
	if not is_started():
		return "请先开始游戏"
	_advance_clock()
	var error := backend.retreat_army(army_id)
	if error.is_empty():
		world_changed.emit()
	return error


func merge_armies(target: int, sources: PackedInt64Array) -> String:
	if not is_started():
		return "请先开始游戏"
	_advance_clock()
	var error := backend.merge_armies(target, sources)
	if error.is_empty():
		world_changed.emit()
	return error


func split_army(army_id: int, count: int) -> Dictionary:
	if not is_started():
		return {"army_id": 0, "error": "请先开始游戏"}
	_advance_clock()
	var result := backend.split_army(army_id, count)
	if result.error.is_empty():
		world_changed.emit()
	return result


func declare_war(tag: String) -> String:
	if not is_started():
		return "请先开始游戏"
	_advance_clock()
	var error := backend.declare_war(tag)
	if error.is_empty():
		world_changed.emit()
	return error


func make_peace(tag: String, provinces: PackedInt64Array) -> String:
	if not is_started():
		return "请先开始游戏"
	_advance_clock()
	var error := backend.make_peace(tag, provinces)
	if error.is_empty() and not provinces.is_empty():
		_territory_changed = true
		_refresh_forest_ownership()
		refresh_country_labels()
	if error.is_empty():
		world_changed.emit()
	return error


func disband_army(army_id: int) -> String:
	if not is_started():
		return "请先开始游戏"
	_advance_clock()
	var error := backend.disband_army(army_id)
	if error.is_empty():
		world_changed.emit()
	return error


func get_player_country() -> String:
	# 玩家身份由原生会话持有，页面只查询，不维护第二份可写状态。
	return "" if backend == null else backend.get_player_country()


func is_started() -> bool:
	return not get_player_country().is_empty()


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
		_preview_bytes = result.colors
		preview_landed = result.landed
		var image := Image.create_from_data(256,_preview_bytes.size()/1024,false,Image.FORMAT_RGBA8,_preview_bytes)
		if preview_palette == null:
			preview_palette = ImageTexture.create_from_image(image)
		else:
			preview_palette.update(image)
		preview_active = true
		preview_changed.emit()
		if _ink_date != date:
			if session.has_bookmark_labels(date):
				_show_bookmark_labels(date)
			else:
				refresh_country_labels()
				_ink_date = date
	else:
		if preview_active:
			_end_preview()
			_restore_date_labels()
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
				_restore_date_labels()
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
		_restore_date_labels()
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


<<<<<<< Updated upstream
=======
## scene 为已加载的游戏场景。交接期间保留最后一个选国画面，游戏首帧画好后恢复输入。
func reveal_game_after_draw(scene: PackedScene) -> void:
	var tree := get_tree()
	var cover := CanvasLayer.new()
	cover.layer = 100
	add_child(cover)
	var still := TextureRect.new()
	var headless := DisplayServer.get_name() == "headless"
	if not headless:
		still.texture = ImageTexture.create_from_image(get_viewport().get_texture().get_image())
	still.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	cover.add_child(still)
	still.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	var was_paused := tree.paused
	tree.paused = true
	tree.change_scene_to_packed(scene)
	await tree.scene_changed
	await tree.process_frame
	if not headless:
		await RenderingServer.frame_post_draw
	cover.queue_free()
	tree.paused = was_paused


func load_game(directory: String) -> String:
	return _complete_opening(directory, session.load_map(directory))


>>>>>>> Stashed changes
func finish_opening(directory: String) -> String:
	var error := session.finish_opening()
	if error.is_empty():
		_loaded = true
		game_directory = directory
		ui_feedback.use_directory(directory, assets)
		map_projection = MapMode.ViewType.FLAT
		_last_tick_usec = 0
		renderer.bind_session(session)
		assets.bind_session(session)
		_prepare_landscape()
	return error


func save_game(path: String) -> String:
	if not is_started():
		return "请先开始游戏"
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
		ui_feedback.use_directory(game_directory, assets)
		map_projection = MapMode.ViewType.FLAT
		_last_tick_usec = 0
		renderer.bind_session(session)
		assets.bind_session(session)
		_prepare_landscape()
		clock_changed.emit()
		world_changed.emit()
	return error


func _prepare_landscape() -> void:
	_default_opening_date = session.get_start_date()
	for item: Dictionary in assets.get_bookmarks():
		if item.get("default",false):
			_default_opening_date = str(item.date)
			break
	sea_reflection = _load_reflection(game_directory.path_join("map/terrain/reflection.dds"))
	relief = null
	forest = null
	settlement_library = null
	var details := session.take_landscape_images()
	if not details.has("height_coast"):
		return
	relief = preload("res://scenes/map/relief_field.gd").new()
	var dimensions := Vector2(session.get_map_size())
	relief.build(details.height_coast, dimensions)
	session.set_ink_ground(relief.cells,dimensions,relief.heights)
	map_frame = preload("res://scenes/map/forest.gd").build_frames(game_directory,dimensions)
	_glyphs.clear()
	preview_palette = null
	ink_tiles = [{}, {}]
	_bookmark_tiles.clear()
	ink_counts = [0,0]
	_ink_date = session.get_start_date() if not is_started() else ""
	_label_dirty = false
	_discard_country_job = false
	_ink_job = 1
	session.begin_lettering(false)
	_map_fallback.font_names = PackedStringArray(["Palatino Linotype", "Georgia", "Microsoft YaHei"])
	cartographic_font = ui_font_cache.font_for("tahoma_60")
	map_font_atlas = null
	if cartographic_font is FontFile:
		var face := (cartographic_font as FontFile).fixed_size
		var page := (cartographic_font as FontFile).get_texture_image(0, Vector2i(face, 0), 0)
		if page.is_compressed():
			page.decompress()
		page.generate_mipmaps()
		map_font_atlas = ImageTexture.create_from_image(page)
	else:
		cartographic_font = _map_fallback
	if details.has("forest"):
		forest = preload("res://scenes/map/forest.gd").new()
		forest.build(game_directory, details.forest, dimensions, relief)

	_publish_labels(session.opening_labels(), 0)
	if not _ink_date.is_empty():
		_bookmark_tiles[_ink_date] = [ink_tiles[0], ink_counts[0]]


func _refresh_forest_ownership() -> void:
	if forest != null:
		forest.refresh_ownership()


func _publish_labels(rows: Array, level: int) -> void:
	ink_tiles[level] = preload("res://scenes/map/map_names.gd").index_tiles(rows)
	ink_counts[level] = rows.size()
	map_names_changed.emit(level)


func _restore_date_labels() -> void:
	var date := session.get_start_date()
	if session.has_bookmark_labels(date):
		_show_bookmark_labels(date)
	else:
		refresh_country_labels()


func _show_bookmark_labels(date: String) -> void:
	var rows := session.bookmark_labels(date)
	_ink_date = date
	_label_dirty = false
	_discard_country_job = _ink_job == 0
	if _bookmark_tiles.has(date):
		ink_tiles[0] = _bookmark_tiles[date][0]
		ink_counts[0] = _bookmark_tiles[date][1]
		map_names_changed.emit(0)
	else:
		_publish_labels(rows, 0)
		_bookmark_tiles[date] = [ink_tiles[0], ink_counts[0]]


func refresh_country_labels() -> void:
	_ink_date = ""
	_label_dirty = true
	_discard_country_job = _ink_job == 0


func _poll_labels() -> void:
	if _ink_job >= 0:
		if not session.lettering_ready():
			return
		var countries := _ink_job == 0
		var discard := countries and _discard_country_job
		var rows := session.finish_lettering(countries, discard)
		if not discard:
			_publish_labels(rows, _ink_job)
		_ink_job = -1
	if _label_dirty:
		_label_dirty = false
		_discard_country_job = false
		_ink_job = 0
		session.begin_lettering(true)


## 拆分原版 DDS 的六个立方体面；海水反射按视线和动态波面法线采样。
func _load_reflection(path: String) -> Cubemap:
	if not FileAccess.file_exists(path):
		return null
	var bytes := FileAccess.get_file_as_bytes(path)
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
	_refresh_forest_ownership()
	if _territory_changed:
		_territory_changed = false
		_restore_date_labels()
	map_projection = MapMode.ViewType.FLAT
	_last_tick_usec = 0
