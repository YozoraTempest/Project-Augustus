# SPDX-License-Identifier: GPL-3.0-only
extends Control

const DATE_STEPS := {
	"year_up1": Vector3i(100, 0, 0), "year_up2": Vector3i(10, 0, 0), "year_up3": Vector3i(1, 0, 0),
	"year_down1": Vector3i(-100, 0, 0), "year_down2": Vector3i(-10, 0, 0), "year_down3": Vector3i(-1, 0, 0),
	"month_up": Vector3i(0, 1, 0), "month_down": Vector3i(0, -1, 0),
	"day_up": Vector3i(0, 0, 1), "day_down": Vector3i(0, 0, -1),
}
const MONTH_NAMES := ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"]
const MONTH_LENGTHS := [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
const LOBBY_PANELS := ["left", "right", "top", "bottom"]
const GAME_SCENE := "res://scenes/game/game.tscn"
const MAP_SCENE := preload("res://scenes/map/province_map_view.tscn")
const UI_RUNTIME := preload("res://ui/runtime/ui_runtime.gd")
const STOCK_DIALOG := preload("res://scenes/save/stock_dialog.gd")
@onready var save_error: AcceptDialog = $SaveError

var map_view: ProvinceMapView
var _backend: AugustusSession
var _date := ""
var _ui: UiRuntime
var _view: UiView
var _chosen_country := ""
var _loading := false
var _mode_dialog: UiRuntime
var _load_banner: UiRuntime
var _shield_row: Control

var _online: LobbyMultiplayer
var _launch_serial := 0
# 整个选国流程共享一个后台请求；离开选国页后也会取回已完成的资源。
static var _prepared: PackedScene
static var _scene_loading := false

func _open_lobby() -> bool:
	if _ui.open(str(_backend.get_game_directory()), "interface/frontend.gui", GameSession.assets) and _ui.find_named("lobby") != null:
		_ui.show_window("lobby")
		_view = _ui.view
		_hide_unused()
		return true
	_ui.hide()
	if not GameSession.lobby_state.is_empty():
		_ui = UI_RUNTIME.new()
		add_child(_ui)
		_ui.mouse_filter = Control.MOUSE_FILTER_IGNORE
		_ui.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		_attach_room()
	return false


func _hide_unused() -> void:
	for hidden in ["ironman_icon", "ironman_label", "save_games", "random_new_world_loading_window", "multiplayer", "singleplayer", "nation_designer_hint_bg", "nation_designer_hint", "country_tab", "players_tab", "country_tab_title", "players_tab_title", "mapmode_expansion", "mapmode_content", "mapmode_unit", "mapmode_music", "open_music_player", "observe_mode_button", "observe_mode_title", "lobby_chat_edit", "largefonts_lobby_chat_edit", "speech_enabled_lobby_chat_edit", "speech_enabled_largefonts_lobby_chat_edit", "speech_enabled_lobby_chat_button", "mic_button", "lobby_chat_button", "chatlog", "enabled_dlc_list_0", "enabled_dlc_list_1"]:
		_view.set_visible(hidden, false)

func _attach_room() -> void:
	if GameSession.lobby_state.is_empty():
		return
	_online = LobbyMultiplayer.new()
	add_child(_online)
	_online.attach(self)
	_online.launch_requested.connect(_preload_room)
	_online.aborted.connect(_abort_room)
	_online.started.connect(_load_game_scene.bind(true))

func _abort_room(return_to_lobby := true) -> void:
	_launch_serial += 1
	if return_to_lobby:
		_restore_lobby()
		_online.refresh()

func _preload_room() -> void:
	if _loading:
		return
	_loading = true
	_lock_lobby(true)
	var serial := _launch_serial
	_prepare_game_scene(get_tree())
	var scene := await _wait_scene()
	if serial != _launch_serial:
		return
	if scene == null:
		_abort_room()
		_show_save_error(_localise("LOAD_GAME_FAILED"))
		return
	GameSession.session.lobby_action("launch", "", "")


## 主菜单把已初始化的地图移入尚未挂载的选国场景。
func adopt_menu_map(menu_map: ProvinceMapView) -> void:
	map_view = menu_map
	map_view.reparent(self, false)

func _prepare_map() -> void:
	if not GameSession.startup_room.is_empty():
		_connect_room.call_deferred()
	var from_menu := map_view != null
	if not from_menu:
		map_view = MAP_SCENE.instantiate()
		add_child(map_view)
	move_child(map_view, 0)
	map_view.owner = self
	map_view.unique_name_in_owner = true
	if from_menu:
		map_view.leave_frontend_camera()
	else:
		map_view.present_for_country_pick()
		map_view.show_map(_backend, GameSession.renderer)
	_prime_game_scene.call_deferred()

func _prime_game_scene() -> void:
	var tree := get_tree()
	if DisplayServer.get_name() != "headless":
		await RenderingServer.frame_post_draw
	if is_inside_tree():
		_prepare_game_scene(tree)

func _fit_lobby() -> void:
	var factor := minf(AppSettings.gui_scale, minf(size.x / 1600.0, size.y / 960.0))
	_ui.fit_window(size, factor)
	for overlay: UiRuntime in [_mode_dialog, _load_banner]:
		if overlay != null:
			overlay.fit_window(size, factor)

func _localise(key: String) -> String:
	if key.is_empty() or GameSession.assets == null:
		return key
	var value := str(GameSession.assets.localisation_source(key))
	return key if value.is_empty() else value

func _load_saved_game(path: String) -> void:
	if _loading:
		return
	_loading = true
	var error := GameSession.load_saved_game(path)
	_loading = false
	if not error.is_empty():
		_show_save_error(error)
		return
	if _prepared != null:
		get_tree().change_scene_to_packed(_prepared)
	else:
		get_tree().change_scene_to_file(GAME_SCENE)

func _show_save_error(message: String) -> void:
	if STOCK_DIALOG.open(self, save_error.title, message) == null:
		save_error.dialog_text = message
		save_error.popup_centered()

func _overlay(source: String, window: String) -> UiRuntime:
	var overlay := UI_RUNTIME.new()
	overlay.responsive = true
	add_child(overlay)
	if not overlay.open(GameSession.game_directory, source, GameSession.assets):
		overlay.queue_free()
		push_error("无法读取选国界面：" + source)
		_show_save_error(tr("AUG_LOBBY_INTERFACE_LOAD_FAILED"))
		return null
	overlay.show_window(window)
	overlay.z_index = 101
	overlay.mouse_filter = Control.MOUSE_FILTER_STOP
	return overlay

func _open_mode_dialog() -> void:
	if _loading or _chosen_country.is_empty() or GameSession.scenario_pending():
		return
	if _mode_dialog == null:
		_mode_dialog = _overlay("interface/startgamedialog.gui", "start_game_dialog")
		if _mode_dialog == null:
			return
		var dialog := _mode_dialog.view
		dialog.set_visible("fix_settings_button", false)
		dialog.bind_button("normal_checkbox", _choose_mode.bind(false))
		dialog.bind_button("ironman_checkbox", _choose_mode.bind(true))
		dialog.bind_button("cancel_button", _close_mode_dialog)
		dialog.bind_button("start_button", _enter_game)
	_fit_lobby()
	_lock_lobby(true)
	_choose_mode(false)
	_mode_dialog.show()
	(_mode_dialog.view.get_control("normal_checkbox") as BaseButton).grab_focus()

func _choose_mode(ironman: bool) -> void:
	var dialog := _mode_dialog.view
	dialog.set_sprite_frame("normal_checkbox", 1 if ironman else 2)
	dialog.set_sprite_frame("ironman_checkbox", 2 if ironman else 1)
	var status := _localise("ACHIEVEMENTS_CANNOT_BE_EARNED")
	if ironman:
		status += "\n" + _localise("ACHIEVEMENTS_DISABLED_MODIFIED_GAME")
	dialog.set_rich_text("achievement_status_textbox", status)
	_view.set_visible("ironman_icon", ironman)
	_view.set_visible("ironman_label", ironman)

func _input(event: InputEvent) -> void:
	if _online != null and _loading and event.is_action_pressed("ui_cancel"):
		get_viewport().set_input_as_handled()
		if not GameSession.is_started():
			get_tree().change_scene_to_file("res://scenes/main_menu/main_menu.tscn")
		return
	if _loading and GameSession.session.is_network_game() and not GameSession.is_started() and event.is_action_pressed("ui_cancel"):
		get_viewport().set_input_as_handled()
		GameSession.room_error = tr("AUG_SESSION_ENDED")
		return
	if _loading or _mode_dialog == null or not _mode_dialog.visible:
		return
	if event is InputEventKey and event.pressed and not event.echo:
		var key: Key = event.keycode
		if key in [KEY_ESCAPE, KEY_ENTER, KEY_KP_ENTER]:
			get_viewport().set_input_as_handled()
			var button := _mode_dialog.view.get_control("cancel_button" if key == KEY_ESCAPE else "start_button") as BaseButton
			button.pressed.emit()

func _lock_lobby(locked: bool, animating := false) -> void:
	_ui.process_mode = PROCESS_MODE_DISABLED if locked and not animating else PROCESS_MODE_INHERIT
	_ui.mouse_behavior_recursive = Control.MOUSE_BEHAVIOR_DISABLED if locked else Control.MOUSE_BEHAVIOR_INHERITED
	_ui.focus_behavior_recursive = Control.FOCUS_BEHAVIOR_DISABLED if locked else Control.FOCUS_BEHAVIOR_INHERITED
	map_view.process_mode = PROCESS_MODE_DISABLED if locked else PROCESS_MODE_INHERIT
	if locked:
		GameSession.ui_tooltip_manager.end_hover_within(self)

func _close_mode_dialog() -> void:
	_mode_dialog.hide()
	_lock_lobby(false)
	(_view.get_control("play_button") as Button).grab_focus()

func _connect_room() -> void:
	var options := GameSession.startup_room
	GameSession.startup_room = {}
	_loading = true
	_lock_lobby(true)
	var error := GameSession.open_room(options)
	while error.is_empty() and not GameSession.is_started():
		await get_tree().process_frame
		error = GameSession.room_error
	if not error.is_empty() and not GameSession.is_started():
		GameSession.clear_game()
		_restore_lobby()
		_show_save_error(error)
		return
	_load_game_scene(true)


func _enter_game() -> void:
	if _loading or _backend == null or _chosen_country.is_empty() or GameSession.scenario_pending():
		return
	_load_game_scene(false)


func _load_game_scene(network: bool) -> void:
	if _load_banner != null:
		return
	_loading = true
	_load_banner = _overlay("interface/load_screen.gui", "status")
	if _load_banner == null:
		_loading = false
		if network:
			GameSession.clear_game()
			_lock_lobby(false)
		return
	var tree := get_tree()
	var serial := _launch_serial
	_load_banner.hide()
	_prepare_game_scene(tree)
	_load_banner.view.set_text("text", _localise("LOAD_INIT"))
	_fit_lobby()
	if _mode_dialog != null:
		_mode_dialog.hide()
	_lock_lobby(true, true)
	var retiring := _set_lobby_panels_shown(false)
	while not retiring.is_empty() and serial == _launch_serial:
		await tree.process_frame
	if serial != _launch_serial:
		return
	_ui.hide()
	_load_banner.show()
	# 先画完退场和加载横幅，再执行耗时的模拟启动。
	var headless := DisplayServer.get_name() == "headless"
	await tree.process_frame
	if not headless:
		await RenderingServer.frame_post_draw
	var scene := await _wait_scene()
	if serial != _launch_serial:
		return
	var error := ""
	if scene == null:
		if network:
			GameSession.clear_game()
		error = _localise("LOAD_GAME_FAILED")
	elif not network:
		error = GameSession.start_game(_chosen_country)
	if not error.is_empty():
		_restore_lobby()
		_show_save_error(error)
		return
	GameSession.reveal_game_after_draw(scene, map_view, _load_banner)


func _set_lobby_panels_shown(shown: bool) -> Array[Control]:
	var retiring: Array[Control] = []
	if _view == null:
		return retiring
	for name in LOBBY_PANELS:
		var panel := _view.get_control(name)
		if panel == null:
			continue
		if not shown:
			retiring.append(panel)
		UiRuntime.set_window_shown(panel, shown, null, func() -> void: retiring.erase(panel))
	# 书签徽章可能按文档级标记独立挂载，不会自动随底栏一起移动。
	if is_instance_valid(_shield_row) and _shield_row.get_parent() == _ui.focus:
		UiRuntime.set_window_shown(_shield_row, shown, _view.get_control("bottom"))
	return retiring


func _restore_lobby() -> void:
	_loading = false
	_lock_lobby(false)
	if _load_banner != null:
		_load_banner.hide()
		_load_banner.queue_free()
		_load_banner = null
		_ui.show()
		_set_lobby_panels_shown(true)


static func _prepare_game_scene(tree: SceneTree) -> void:
	if _prepared != null or _scene_loading:
		return
	if ResourceLoader.load_threaded_request(GAME_SCENE, "PackedScene") != OK:
		return
	_scene_loading = true
	while ResourceLoader.load_threaded_get_status(GAME_SCENE) == ResourceLoader.THREAD_LOAD_IN_PROGRESS:
		await tree.process_frame
	_prepared = ResourceLoader.load_threaded_get(GAME_SCENE) as PackedScene
	_scene_loading = false

func _wait_scene() -> PackedScene:
	while _scene_loading:
		await get_tree().process_frame
	return _prepared


func _date_parts(value: String) -> Vector3i:
	var parts := value.split(".")
	return Vector3i(int(parts[1]), int(parts[0]), int(parts[2])) if parts.size() == 3 else Vector3i.ZERO

func _date_after_step(step: Vector3i) -> String:
	var current := _date_parts(_date)
	if current.x == 0:
		return _date
	var year := current.y + step.x
	var month := current.x + step.y
	var day := current.z + step.z
	if day < 1:
		month -= 1
		day = MONTH_LENGTHS[posmod(month - 1, 12)]
	elif step.z > 0 and day > MONTH_LENGTHS[month - 1]:
		month += 1
		day = 1
	year += -1 if month < 1 else int(month > 12)
	return _bounded_date(Vector3i(year, posmod(month - 1, 12) + 1, day))

func _bounded_date(parts: Vector3i) -> String:
	var date := "%d.%d.%d" % [parts.x, parts.y, mini(parts.z, MONTH_LENGTHS[parts.y - 1])]
	var stamp := GameSession.date_stamp(date)
	var bounds := _backend.get_date_bounds()
	if stamp < GameSession.date_stamp(bounds.min):
		return bounds.min
	if stamp > GameSession.date_stamp(bounds.max):
		return bounds.max
	return date
