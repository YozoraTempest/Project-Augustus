# SPDX-License-Identifier: GPL-3.0-only
extends Node

const NOT_STARTED_KEY := "AUG_SESSION_NOT_STARTED"
const POLITICAL_PALETTE_STRIDE := 3 * 4

signal clock_changed
signal territory_changed
signal world_changed
signal world_committed(change: Dictionary)
signal army_move_finished(token: RefCounted, moved_armies: PackedInt64Array)
signal army_move_failed(message: String)
signal _runtime_replied(request_id: int, result: Dictionary)
signal scenario_finished(error: String)
var ui_refresh := UiRefreshController.new()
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
var _bookmark_view_id := 0
var bookmarks: Array = []
var _opening_shields := {}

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
var _restore_opening_names := false
var cartographic_font: Font
var map_font_atlas: Texture2D
var _map_fallback := SystemFont.new()
var map_frame: Array[MultiMesh] = []
var forest: RefCounted
var settlement_library: RefCounted
var renderer: AugustusMapRenderer
var assets: AugustusAssetBridge
var ui_font_cache: UiFontCache
var ui_tooltip_manager: UiTooltipManager
var backend: AugustusSession
var requested_mods: PackedStringArray = PackedStringArray()
var active_mods: PackedStringArray = PackedStringArray()
var ui_cursors := preload("res://ui/runtime/ui_cursors.gd").new()
var game_directory := "":
	set(value):
		if game_directory == value:
			return
		game_directory = value
		if assets != null:
			ui_cursors.use_directory(value, assets)
		if not value.is_empty() and DisplayServer.get_name() == "Windows":
			var icon := value.path_join("assets/icon.ico")
			if FileAccess.file_exists(icon):
				DisplayServer.set_native_icon.call_deferred(icon)
var ui_feedback := preload("res://ui/runtime/ui_feedback.gd").new()
signal room_updated(batch: Dictionary)
signal multiplayer_notice(event: Dictionary)
var pending_notices: Array[Dictionary] = []
var room_phase := ""
var startup_room := {}
var room_error := ""
var lobby_state := {}
var lobby_chat: Array = []
var lobby_addresses := ""
var lobby_code := ""
var startup_country := ""
var startup_bookmark := ""
var startup_date := ""
var _startup_requested := false
var _loaded := false
var _scene_suspended := false
# 与 augustus mcp 的 screenshot.rs 使用同一组文件：heartbeat、request.json、result.json、shot.png。
var debug_directory := ""
var _debug_heartbeat_usec := 0
var _debug_shot_id := ""
var _debug_capture_queued := false
var _debug_console: CanvasLayer
var _debug_ipc_active := false


func _ready() -> void:
	process_mode = Node.PROCESS_MODE_ALWAYS
	add_child(ui_refresh)
	session = AugustusSession.new()
	renderer = AugustusMapRenderer.new()
	assets = AugustusAssetBridge.new()
	renderer.bind_session(session)
	assets.bind_session(session)
	AppSettings.gui_scale_changed.connect(ui_cursors.rescale)
	ui_font_cache = UiFontCache.new(assets)
	ui_tooltip_manager = UiTooltipManager.new(session, ui_font_cache)
	add_child(ui_tooltip_manager)
	backend = session
	add_child(ui_feedback)
	preview_changed.connect(_refresh_forest_ownership)
	var arguments := OS.get_cmdline_user_args()
	session.set_pure_files("--pure-files" in arguments)
	var index := arguments.find("--game-dir")
	if index >= 0 and index + 1 < arguments.size():
		game_directory = arguments[index + 1]
		_startup_requested = true
	elif game_directory.is_empty():
		# 命令行优先。没有 --game-dir 时，开局页沿用启动器保存的安装目录。
		game_directory = AppSettings.eu4_directory
	else:
		ui_cursors.use_directory(game_directory, assets)
	index = arguments.find("--start-date")
	if index >= 0 and index + 1 < arguments.size():
		startup_date = arguments[index + 1]
	index = arguments.find("--bookmark")
	if index >= 0 and index + 1 < arguments.size():
		startup_bookmark = arguments[index + 1]
	session.set_requested_opening(startup_date, startup_bookmark)
	if "--host" in arguments or "--join" in arguments:
		for key: String in ["host", "join", "nick", "country", "seats", "password", "admin_password", "save", "bookmark", "start-date", "tls-ca"]:
			index = arguments.find("--" + key)
			if index >= 0 and index + 1 < arguments.size():
				startup_room[key] = arguments[index + 1]
		startup_room.spectator = "--spectator" in arguments
		_startup_requested = true
		return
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


func _process(delta: float) -> void:
	ui_cursors.advance(delta)
	_poll_labels()
	_poll_scenario()
	_poll_simulation()
	if _debug_ipc_active:
		for request in session.poll_ipc_requests():
			preload("res://scenes/debug/debug_ipc_router.gd").run(self, request)
	_serve_debug_screenshot()


func _exit_tree() -> void:
	ui_cursors.clear()
	if _debug_ipc_active:
		stop_debug_ipc()


func _notification(what: int) -> void:
	if session != null and what in [NOTIFICATION_PAUSED, NOTIFICATION_UNPAUSED]:
		_sync_scene_pause()


static func _listen_addresses(ip: String, port: String, locals: PackedStringArray) -> String:
	var ipv6 := ":" in ip
	var wildcard := ip in ["0.0.0.0", "::"]
	var preferred := PackedStringArray()
	var other := PackedStringArray()
	var candidates := locals if wildcard else PackedStringArray([ip])
	for local: String in candidates:
		if (":" in local) != ipv6 or local in ["0.0.0.0", "::"] or local.begins_with("169.254.") or local.to_lower().begins_with("fe80:"):
			continue
		if wildcard and (local.begins_with("127.") or local == "::1"):
			continue
		var endpoint := ("[%s]" % local if ipv6 else local) + ":" + port
		if endpoint in preferred or endpoint in other:
			continue
		var second := local.get_slice(".", 1).to_int() if not ipv6 else 0
		if (local.begins_with("192.168.") or local.begins_with("10.")
				or (local.begins_with("172.") and second >= 16 and second <= 31)
				or (local.begins_with("100.") and second >= 64 and second <= 127)):
			preferred.append(endpoint)
		else:
			other.append(endpoint)
	preferred.append_array(other)
	if wildcard and preferred.is_empty():
		return ("[::1]:" if ipv6 else "127.0.0.1:") + port
	return ", ".join(preferred)


func open_room(options: Dictionary) -> String:
	room_error = ""
	pending_notices.clear()
	room_phase = ""
	lobby_state = {}
	lobby_chat = []
	lobby_addresses = ""
	lobby_code = ""
	if options.get("interactive", false) and options.has("host"):
		var endpoint := str(options.host)
		if "://" in endpoint:
			lobby_addresses = endpoint
		else:
			var port := endpoint.get_slice(":", endpoint.count(":"))
			var ip := endpoint.left(endpoint.rfind(":")).trim_prefix("[").trim_suffix("]")
			lobby_addresses = _listen_addresses(ip, port, IP.get_local_addresses())
	elif options.has("join") and "://" in str(options.join):
		lobby_addresses = str(options.join)
		lobby_code = relay_code(lobby_addresses)
	stop_debug_ipc()
	debug_directory = ""
	if _debug_console != null:
		_debug_console.queue_free()
		_debug_console = null
	if options.has("save"):
		options.save = ProjectSettings.globalize_path(options.save)
	return session.start_network_room(options)


## 中继分享串末尾的 6 位房间码；直连地址返回空串。
static func relay_code(uri: String) -> String:
	if not "://" in uri:
		return ""
	var code := uri.substr(uri.rfind("/") + 1)
	return code if code.length() == 6 else ""


func is_observer() -> bool:
	return not lobby_state.is_empty() and lobby_state.members.get(str(lobby_state.peer), {}).get("role") == "Observer"


func observe_country(tag: String) -> void:
	if is_observer() and tag != session.get_player_country():
		multiplayer_action("observe", tag)


func multiplayer_action(key: String, value := "") -> bool:
	return session.multiplayer_action(key, value)


func can_toggle_pause() -> bool:
	return session.can_manage_time() or (not is_observer() and not get_player_country().is_empty() and not session.get_clock_summary().paused)


func _sync_scene_pause() -> void:
	if session.is_network_game():
		return
	var suspended := get_tree().paused
	if suspended != _scene_suspended:
		_scene_suspended = suspended
		session.set_simulation_suspended(suspended)


func _poll_simulation() -> void:
	_sync_scene_pause()
	var batch: Dictionary = session.poll_simulation()
	if batch.get("clock_changed", false):
		clock_changed.emit()
	var changed: PackedInt64Array = batch.fill_mask_changed
	if forest != null and not changed.is_empty():
		forest.refresh_provinces(changed)
	if batch.get("control_changed", false):
		world_changed.emit()
	var territory: bool = batch.get("territory_changed", false)
	if territory:
		territory_changed.emit()
	if territory or batch.get("country_names_changed", false):
		_restore_opening_names = true
		refresh_country_labels()
	if batch.has("change"):
		world_committed.emit(batch.change)
	for reply: Dictionary in batch.get("replies", []):
		_runtime_replied.emit(reply.request_id, reply)
	if batch.has("room_world"):
		if _sync_room_content():
			batch["bookmarks_changed"] = true
		_refresh_forest_ownership()
		_restore_date_labels()
		scenario_finished.emit("")
	if batch.has("relay"):
		var relay: Dictionary = batch.relay
		lobby_code = str(relay.get("code", lobby_code))
		var uri := str(relay.get("uri", ""))
		if not uri.is_empty():
			lobby_addresses = (lobby_code + "  " if not lobby_code.is_empty() else "") + uri
	if batch.has("room") or batch.has("network_events") or batch.has("chat") or batch.has("checkpoint_total"):
		if batch.has("room"):
			lobby_state = batch.room
		if batch.has("chat"):
			lobby_chat.append_array(batch.chat)
			lobby_chat = lobby_chat.slice(-100)
		room_updated.emit(batch)
	for event: Dictionary in batch.get("network_events", []):
		room_phase = event.get("phase", room_phase)
		if event.get("phase") == "Playing":
			_set_opening_shields()
		if event.has("message"):
			print(event.message)
			if event.get("terminal", false):
				room_error = event.message
				_clear_runtime_bindings()
			if is_started():
				if multiplayer_notice.has_connections():
					multiplayer_notice.emit(event)
				else:
					pending_notices.append(event)


func _publish_world_reset() -> void:
	_poll_simulation()


func _await_runtime(queued: Dictionary) -> Dictionary:
	if not queued.get("ok", false):
		return queued
	var request_id: int = queued.request_id
	while true:
		var pair: Array = await _runtime_replied
		if pair[0] == request_id or pair[0] == -1:
			return pair[1]
	return {}


func _clear_runtime_bindings() -> void:
	# A successful session load can replace the runtime without replacing the HUD.
	if _debug_console != null:
		_debug_console.stop_metrics()
	_runtime_replied.emit(-1, {
		"ok": false, "code": "session.closed", "error_code": "session.closed",
		"message": tr("AUG_SESSION_ENDED"), "outcome": {},
	})


func get_clock_state() -> Dictionary:
	return {} if backend == null else backend.get_clock_state()


func toggle_pause() -> void:
	if is_started() and can_toggle_pause():
		_sync_scene_pause()
		backend.toggle_runtime_pause()


func set_game_speed(level: int) -> void:
	if not is_started() or not session.can_manage_time():
		return
	_sync_scene_pause()
	var error: String = backend.queue_game_speed(level)
	if not error.is_empty():
		push_error(error)

func shift_game_speed(step: int) -> void:
	if is_started() and session.can_manage_time():
		_sync_scene_pause()
		backend.queue_shift_game_speed(step)


func dispatch_command(kind: String, args: Dictionary = {}) -> Dictionary:
	if not is_started():
		return {"ok": false, "code": "session.not_started", "message": tr(NOT_STARTED_KEY), "outcome": {}}
	_sync_scene_pause()
	var result := await _await_runtime(session.queue_player_command(kind, args))
	if result.ok:
		world_changed.emit()
	return result


func get_rival_picker(current: String) -> Dictionary:
	return backend.get_rival_picker(current) if is_started() else {}


func change_rival(current: String, next: String) -> Dictionary:
	return await dispatch_command("change_rival", {"current": current, "next": next})


func get_scripted_diplomacy(target: String) -> Dictionary:
	return session.get_scripted_diplomacy(target) if is_started() else {}


func send_scripted_action(target: String, id: String) -> Dictionary:
	return await dispatch_command("send_scripted_action", {"target": target, "id": id})


func upgrade_subject(subject: String, id: String, revoke: bool) -> Dictionary:
	return await dispatch_command("upgrade_subject", {"subject": subject, "id": id, "revoke": revoke})


func start_construction(province_id: int, building: String) -> String:
	var result := await dispatch_command("start_construction", {"province_id": province_id, "building": building})
	return result.message


func consume_startup_request() -> bool:
	# 命令行自动进入只执行一次，返回主菜单后不能再次触发。
	var requested := _startup_requested
	_startup_requested = false
	return requested


func start_recruitment(province_id: int, kind: String) -> String:
	var result := await dispatch_command("start_recruitment", {"province_id": province_id, "kind": kind})
	return result.message


func cancel_recruitment(province_id: int, order_id: int) -> String:
	var result := await dispatch_command("cancel_recruitment", {"province_id": province_id, "order_id": order_id})
	return result.message


func has_game() -> bool:
	return _loaded


# 地图的一次移动操作可能指挥多支军队；只有实际改动路线才播放一次命令音效。
func move_armies(army_ids: PackedInt64Array, destination: int, token: RefCounted = null, append := false) -> void:
	if not is_started():
		army_move_finished.emit(token,PackedInt64Array())
		return
	_sync_scene_pause()
	var queued := backend.queue_append_army_waypoints(army_ids, destination) if append else backend.queue_move_armies(army_ids, destination)
	var result := await _await_runtime(queued)
	army_move_finished.emit(token,result.get("outcome",{}).get("moved_armies",PackedInt64Array()))
	if result.ok:
		if result.outcome.get("moved", false):
			ui_feedback.play_cue("army_move")
		world_changed.emit()
		var failure: String = result.outcome.get("partial_failure_message", "")
		if not failure.is_empty():
			army_move_failed.emit(failure)
	else:
		army_move_failed.emit(result.message)


func stop_army(army_id: int) -> String:
	var result := await dispatch_command("stop_army", {"army_id": army_id})
	return result.message


func retreat_army(army_id: int) -> String:
	var result := await dispatch_command("retreat_army", {"army_id": army_id})
	if result.ok:
		ui_feedback.play_cue("army_retreat")
	return result.message


func merge_armies(target: int, sources: PackedInt64Array) -> String:
	var result := await dispatch_command("merge_armies", {"target": target, "sources": sources})
	return result.message


func split_units(orders: Array[Dictionary], naval: bool) -> PackedInt64Array:
	var children := PackedInt64Array()
	if not is_started():
		return children
	_sync_scene_pause()
	var kind := "split_fleet" if naval else "split_army"
	var outcome_key := "new_fleet_id" if naval else "new_army_id"
	var pending: Dictionary[int, int] = {}
	var results := PackedInt64Array()
	for order in orders:
		var queued: Dictionary = session.queue_player_command(kind, order)
		if queued.ok:
			pending[queued.request_id] = results.size()
			results.append(0)
	# 同轮先提交所有命令；不同编组的回执可以独立成功或失败。
	while not pending.is_empty():
		var pair: Array = await _runtime_replied
		var request_id: int = pair[0]
		if request_id == -1:
			return children
		if pending.has(request_id):
			var reply: Dictionary = pair[1]
			if reply.ok:
				results[pending[request_id]] = reply.outcome.get(outcome_key, 0)
			pending.erase(request_id)
	for id in results:
		if id > 0:
			children.append(id)
	if not children.is_empty():
		world_changed.emit()
		ui_feedback.play_cue("split_army_fleet")
	return children


func reorganize_army(source_id: int, right_indices: PackedInt32Array, target_id: int = 0) -> Dictionary:
	var result := await dispatch_command("reorganize_army", {
		"source_id": source_id, "right_indices": right_indices, "target_id": target_id,
	})
	return {
		"army_id": result.outcome.get("army_id", 0),
		"left_army_id": result.outcome.get("left_army_id", 0),
		"error": result.message,
	}


func declare_war(quote: Dictionary, allies: PackedStringArray) -> String:
	var mandate: bool = quote.selected.kind == "take_mandate"
	var args: Dictionary = quote.get("order", {}) if mandate else {
		"defender": quote.defender, "cb": quote.selected.kind,
		"goal_province": quote.selected.province, "call_allies": allies,
		"stability_delta": quote.stability_delta, "war_exhaustion_milli": quote.war_exhaustion_milli,
		"ae_milli": quote.ae_milli, "breaks_truce": quote.breaks_truce}
	var result := await dispatch_command("declare_mandate_war" if mandate else "declare_war_quoted", args)
	if result.ok:
		ui_feedback.play_cue("declarewar")
	return result.message


func make_peace(tag: String, provinces: PackedInt64Array, ducats_loans: int = 0, war_id: int = 0,
		offer: bool = false, annul_alliances := PackedStringArray(), return_cores := {},
		special_terms := PackedStringArray()) -> String:
	var args := {"target": tag, "provinces": provinces, "ducats_loans": ducats_loans}
	if war_id != 0 or offer or not annul_alliances.is_empty() or not return_cores.is_empty():
		args.merge({"war_id": war_id, "offer": offer, "annul_alliances": annul_alliances, "return_cores": return_cores})
	if not special_terms.is_empty():
		args["special_terms"] = special_terms
	var result := await dispatch_command("make_peace", args)
	return result.message


func disband_army(army_id: int) -> String:
	var result := await dispatch_command("disband_army", {"army_id": army_id})
	return result.message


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
	if startup_date.is_empty() and startup_bookmark.is_empty():
		choose_date(_default_opening_date)


func choose_date(date: String) -> void:
	if session.is_network_game():
		if lobby_state.get("peer") == lobby_state.get("operator") and not lobby_state.is_empty():
			session.lobby_action("history", date, "" if custom_date else str(bookmarks[bookmark_index].name))
		return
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
	var palette: Texture2D = preview_palette if preview_active else renderer.get_political_palette()
	material.set_shader_parameter("historical_preview", palette != null)
	material.set_shader_parameter("historical_palette", palette)


## 用预览中一块已归属的省份读取该国编号；每省的第一格保存所有者。
func get_preview_country_render_id(tag: String) -> int:
	var province := int(preview_landed.get(tag, 0))
	return _preview_bytes.decode_u32(province * POLITICAL_PALETTE_STRIDE) if province > 0 else 0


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
				if _ink_date != session.get_start_date():
					_restore_date_labels()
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
		return GameText.label("LOADING_HISTORY")
	if backend == null:
		return tr("AUG_SESSION_NOT_LOADED")
	var bookmark := str(bookmarks[bookmark_index].name) if not custom_date and bookmark_index >= 0 and bookmark_index < bookmarks.size() else ""
	var error: String = backend.start_game_with_selection(country, custom_date, bookmark)
	if error.is_empty():
		_scene_suspended = get_tree().paused
		error = backend.start_simulation_runtime(_scene_suspended)
		if not error.is_empty():
			backend.return_to_opening()
			return error
		_set_opening_shields()
		_publish_world_reset()
	return error


## 返回选国页当前书签的徽章及绿光资格；地图和顶栏沿用同一份资格。
static func bookmark_shields(bookmark: Dictionary, manual_date: bool) -> Dictionary:
	var countries := {}
	for tag: String in bookmark.get("countries", []):
		countries[tag] = false
	for tag: String in bookmark.get("easy_countries", []):
		countries[tag] = not manual_date
	return countries


static func date_stamp(value: String) -> int:
	var parts := value.split(".")
	return int(parts[0]) * 10000 + int(parts[1]) * 100 + int(parts[2]) if parts.size() == 3 else 0


func is_recommended_opening_country(tag: String) -> bool:
	return _opening_shields.get(tag, false)


func _set_opening_shields() -> void:
	_opening_shields.clear()
	if not is_started() or session.has_manual_opening_date():
		return
	var stamp := date_stamp(session.get_start_date())
	var bookmark: String = session.get_opening_bookmark()
	var dated: Dictionary
	for item: Dictionary in bookmarks:
		if date_stamp(item.date) != stamp:
			continue
		if str(item.name) == bookmark or (bookmark.is_empty() and item.get("default", false)):
			_opening_shields = bookmark_shields(item, false)
			return
		if dated.is_empty():
			dated = item
	if bookmark.is_empty():
		_opening_shields = bookmark_shields(dated, false)


## 加载横幅盖住 HUD 的分帧组装；完整界面画出后恢复输入和镜头移动。
func reveal_game_after_draw(scene: PackedScene, opening_map: ProvinceMapView, banner: UiRuntime) -> void:
	banner.mouse_default_cursor_shape = Control.CURSOR_BUSY
	var tree := get_tree()
	var was_paused := tree.paused
	if not session.is_network_game():
		tree.paused = true
	await opening_map.prepare_opening_visibility()
	if not is_instance_valid(opening_map) or not opening_map.is_inside_tree() \
			or not is_instance_valid(banner) or banner.is_queued_for_deletion():
		tree.paused = was_paused
		return
	var game := scene.instantiate()
	game.adopt_opening_map(opening_map)
	banner.reparent(game, false)
	tree.change_scene_to_node(game)
	await tree.scene_changed
	if not game.opening_hud_built:
		await game.opening_hud_ready
	var has_display := DisplayServer.get_name() != "headless"
	if has_display:
		# 横幅退出后重新命中指针下的控件，不必等鼠标移动。
		banner.tree_exited.connect(tree.root.update_mouse_cursor_state, CONNECT_DEFERRED | CONNECT_ONE_SHOT)
	banner.queue_free()
	if has_display:
		await RenderingServer.frame_post_draw
	tree.paused = was_paused


func load_game(directory: String) -> String:
	var error := _complete_opening(directory, session.load_map(directory))
	if error.is_empty():
		requested_mods = PackedStringArray()
	return error


func finish_opening(directory: String) -> String:
	return _complete_opening(directory, session.finish_opening())


func _complete_opening(directory: String, error: String) -> String:
	if error.is_empty():
		_clear_runtime_bindings()
		_loaded = true
		game_directory = directory
		active_mods = session.get_active_mods()
		ui_feedback.use_directory(directory, assets)
		renderer.bind_session(session)
		assets.bind_session(session)
		ui_cursors.use_directory(directory, assets)
		_prepare_landscape()
	return error


func save_game(path: String, compressed := false) -> String:
	if not is_started():
		return tr(NOT_STARTED_KEY)
	_sync_scene_pause()
	var result := await _await_runtime(backend.queue_save_game(ProjectSettings.globalize_path(path), compressed))
	return result.message


func load_saved_game(path: String) -> String:
	var error := session.load_saved_game(ProjectSettings.globalize_path(path))
	if error.is_empty():
		_clear_runtime_bindings()
		_scene_suspended = get_tree().paused
		error = backend.start_simulation_runtime(_scene_suspended)
		if not error.is_empty():
			return error
		_end_preview()
		requested_date = ""
		bookmark_index = -1
		applied_bookmark = -1
		custom_date = false
		applied_custom_date = false
		_restore_opening_names = true
		_loaded = true
		game_directory = session.get_game_directory()
		active_mods = session.get_active_mods()
		ui_feedback.use_directory(game_directory, assets)
		renderer.bind_session(session)
		assets.bind_session(session)
		ui_cursors.use_directory(game_directory, assets)
		_prepare_landscape()
		if session.is_debug_tainted() and DisplayServer.get_name() != "headless":
			mount_debug_console()
		if _debug_console != null:
			_debug_console.update_badge()
		world_changed.emit()
		_publish_world_reset()
	return error


func _refresh_bookmarks() -> void:
	_bookmark_view_id = assets.content_identity(game_directory)
	_bookmark_tiles.clear()
	var bounds := session.get_date_bounds()
	_default_opening_date = bounds.default
	bookmarks.assign(assets.get_bookmarks().filter(func(item: Dictionary) -> bool:
		return date_stamp(item.date) >= date_stamp(bounds.min) and date_stamp(item.date) <= date_stamp(bounds.max)
	))
	bookmarks.sort_custom(func(a: Dictionary, b: Dictionary) -> bool: return date_stamp(a.date) < date_stamp(b.date))
	_set_opening_shields()


func _sync_room_content() -> bool:
	if assets.content_identity(game_directory) == _bookmark_view_id:
		return false
	active_mods = session.get_active_mods()
	assets.bind_session(session)
	renderer.bind_session(session)
	ui_font_cache.use_directory(game_directory)
	ui_feedback.use_directory(game_directory, assets)
	ui_cursors.use_directory(game_directory, assets)
	preload("res://ui/runtime/fx_shader.gd").clear_programs()
	_refresh_bookmarks()
	return true


func _prepare_landscape() -> void:
	preload("res://ui/runtime/fx_shader.gd").clear_programs()
	_refresh_bookmarks()
	sea_reflection = _load_reflection(game_directory, "map/terrain/reflection.dds")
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
	ink_counts = [0,0]
	_ink_date = session.get_start_date() if not is_started() else ""
	_label_dirty = false
	_discard_country_job = false
	_ink_job = 1
	session.begin_lettering(false)
	_map_fallback.font_names = PackedStringArray(["Palatino Linotype", "Georgia", "Microsoft YaHei"])
	ui_font_cache.use_directory(game_directory)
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
	if not is_started() and session.has_bookmark_labels(date):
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
	pending_notices.clear()
	room_phase = ""
	lobby_state = {}
	lobby_chat = []
	lobby_addresses = ""
	lobby_code = ""
	# 退房会换回入房前的世界，切换剧本本身不会触发领土变化。
	var leaving_room := session.is_network_game()
	var restore_names := _restore_opening_names or leaving_room
	session.return_to_opening()
	if leaving_room:
		_sync_room_content()
		bookmark_index = -1
		applied_bookmark = -1
		requested_date = ""
	_clear_runtime_bindings()
	if _debug_console != null:
		_debug_console.update_badge()
	_refresh_forest_ownership()
	if restore_names:
		_restore_opening_names = false
		_restore_date_labels()
	_publish_world_reset()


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


func set_performance_metrics_enabled(enabled: bool) -> bool:
	if not is_started() or not session.is_debug_enabled() or session.is_network_game():
		return false
	return session.set_performance_metrics_enabled(enabled)


func performance_metrics(include_samples: bool) -> Dictionary:
	if not is_started() or not session.is_debug_enabled() or session.is_network_game():
		return {"enabled": false}
	return session.performance_metrics(include_samples)


func exec_debug_line(line: String) -> Dictionary:
	var result: Dictionary
	if is_started():
		result = await _dispatch_debug_mutation("debug_exec", JSON.stringify({"line": line}))
	else:
		result = session.exec_console_line(line)
	publish_debug_change("debug_exec", result)
	return result


func dispatch_debug_ipc(method: String, params_json: String) -> String:
	if method not in ["debug_exec", "advance", "execute_command"] or not is_started():
		return session.dispatch_ipc_core(method, params_json)
	return JSON.stringify(await _dispatch_debug_mutation(method, params_json))


func _dispatch_debug_mutation(method: String, params_json: String) -> Dictionary:
	_sync_scene_pause()
	var result := await _await_runtime(session.queue_debug_ipc(method, params_json))
	var response := result.duplicate()
	response.erase("request_id")
	if response.has("code"):
		response.error_code = response.code
		response.erase("code")
		response.erase("outcome")
	return response


func publish_debug_change(_method: String, result: Dictionary) -> void:
	if not result.ok:
		return
	if _debug_console != null:
		_debug_console.update_badge()
	world_changed.emit()
