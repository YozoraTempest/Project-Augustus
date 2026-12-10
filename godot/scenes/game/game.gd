# SPDX-License-Identifier: GPL-3.0-only
extends Control

const MAIN_MENU := "res://scenes/main_menu/main_menu.tscn"
const LAUNCHER := "res://scenes/launcher/launcher.tscn"
const COUNTRY_SELECT := "res://scenes/country_select/country_select.tscn"
const SETTINGS_SCENE := preload("res://scenes/settings/settings_dialog.tscn")
const IN_GAME_MENU := "interface/menubar.gui"
const HudChanges := preload("res://scenes/game/hud_changes.gd")
const MENU_LABELS := {
	"menu_load_button": "MENU_BAR_LOAD_GAME", "menu_save_button": "MENU_BAR_SAVE_GAME", "menu_options_button": "MENU_BAR_GAME_OPTIONS",
	"menu_message_button": "MENU_BAR_MESSAGE_SETTINGS", "menu_ai_prefs_button": "PLAYER_AI_PREFS_HEADER", "menu_stats_button": "STATISTICS",
	"privacy_policy_button": "PRIVACY_POLICY", "menu_resign_button": "MENU_BAR_GAME_RESIGN", "menu_quit_button": "MENU_BAR_QUIT",
	"menu_close_button": "CLOSE",
}

@export var menu_map_filter: ShaderMaterial
@onready var map_view: ProvinceMapView = %MapView
@onready var province_view: ProvinceViewBinder = %ProvinceViewBinder
@onready var _siege = $SiegeView
@onready var _army = $ArmyView
@onready var _recruit = $RecruitmentView
@onready var menu_layer: Control = $InGameMenu
@onready var save_dialog: GameSaveDialog = $SaveDialog
@onready var save_error_dialog: AcceptDialog = $SaveError
@onready var disband_dialog: ConfirmationDialog = $DisbandArmyDialog
@onready var war_dialog: Control = $DeclareWarDialog
@onready var peace_dialog: Control = $PeaceDialog
@onready var _war_overview: Control = $WarOverview

var backend: AugustusSession
var opening_camera := Vector3.INF
@onready var _topbar_binder: TopbarBinder = %TopbarBinder
@onready var _speed_controls: SpeedControlsBinder = %SpeedControlsBinder
@onready var _outliner = $RightHud/Outliner
@onready var _messages = $RightHud/CountryMessages
@onready var _minimap = $RightHud/Minimap
@onready var _pause_banner: UiRuntime = $PauseBanner
var _diplomacy: Control
@onready var _court = $CourtView
var _menu_runtime: UiRuntime
var _menu_art: Control
var _menu_close: Button
var _settings_dialog: CanvasLayer
var _menu_was_paused := false
var _world_commits: Array[Dictionary] = []
var _selected_province_data := {}
var _show_province_during_siege := false
var _recruiting_province := 0
var _peace_from_overview := false
var _peace_pending: Dictionary[int, bool] = {}


func _ready() -> void:
	# 从编辑器单独运行游戏场景时，回到启动器或选国家，不再打开旧载入页。
	if not GameSession.is_started():
		var target := COUNTRY_SELECT if GameSession.has_game() else LAUNCHER
		get_tree().change_scene_to_file.call_deferred(target)
		return
	AppSettings.apply_game_window()
	backend = GameSession.backend
	map_view.movement_requested.connect(GameSession.move_armies)
	map_view.diplomacy_requested.connect(_open_diplomacy)
	_army.focus_requested.connect(map_view.focus_army)
	_army.close_requested.connect(map_view.clear_selection)
	_army.unit_selected.connect(map_view.select_army)
	_army.unit_deselected.connect(_deselect_army)
	_army.command_failed.connect(func(message: String) -> void: _show_notice("ARMY", message))
	_army.merge_requested.connect(_merge_armies)
	_army.split_requested.connect(_split_army)
	_army.reorganize_requested.connect(_reorganize_army)
	_army.disband_requested.connect(_open_disband_dialog)
	_army.retreat_requested.connect(_retreat_army)
	disband_dialog.army_disband_requested.connect(_disband_army)
	peace_dialog.confirmed_peace.connect(_make_peace)
	peace_dialog.close_requested.connect(_return_from_peace)
	_war_overview.peace_requested.connect(_open_peace_dialog)
	GameSession.world_committed.connect(_queue_world_refresh)
	save_dialog.file_selected.connect(_save_or_load_game)
	save_dialog.visibility_changed.connect(_sync_menu_map_filter)
	save_error_dialog.visibility_changed.connect(_sync_menu_map_filter)
	# 复用开局页已生成的纹理，进入游戏无需再次读取游戏文件。
	map_view.show_map(backend, GameSession.renderer)
	map_view.set_mode(MapMode.Type.PROVINCE)
	if opening_camera.is_finite():
		map_view.begin_opening_camera(opening_camera)
	var directory := str(backend.get_game_directory())
	peace_dialog.setup(directory)
	_war_overview.setup(directory, backend, $RightHud/WarShields)
	_army.setup(directory)
	_diplomacy = preload("res://scenes/game/binders/eu4_diplomacy_page.gd").new()
	_court.setup(directory, _diplomacy, war_dialog)
	if _court.available:
		_diplomacy.war_requested.connect(_open_war_dialog)
		_diplomacy.peace_requested.connect(_open_peace_dialog)
		_diplomacy.capital_requested.connect(map_view.pan_to_province)
		_diplomacy.shield_hover_changed.connect(map_view.set_diplomacy_hover)
		_court.diplomacy_visibility_changed.connect(map_view.set_diplomacy_map_active)
		_court.minimum_size_changed.connect(_layout_hud)
	else:
		_diplomacy.free()
	_court.close_requested.connect(_court.set_shown.bind(false))
	_speed_controls.reparent(self, false)
	_speed_controls.set_anchors_preset(Control.PRESET_TOP_RIGHT)
	_speed_controls.setup_original(directory)
	var toggle_diplomacy := Callable()
	if _court.available and _diplomacy.available:
		toggle_diplomacy = _toggle_country_page.bind("diplomacy")
	_topbar_binder.setup(directory, _toggle_economy if _court.available else Callable(),
		_toggle_court if _court.available else Callable(), toggle_diplomacy)
	province_view.setup(directory)
	province_view.close_requested.connect(map_view.clear_selection)
	_siege.setup(directory)
	_siege.close_requested.connect(map_view.clear_selection)
	_siege.province_requested.connect(_show_sieged_province)
	_siege.armies_requested.connect(map_view.select_armies)
	_siege.merge_requested.connect(_merge_armies)
	_siege.country_requested.connect(_open_diplomacy)
	if province_view.uses_eu4_window() and _recruit.setup(directory):
		_recruit.reparent(province_view.runtime.focus, false)
		_recruit.position = _recruit.native_rect.position
		_recruit.close_requested.connect(_set_recruitment.bind(0))
		province_view.recruitment_requested.connect(_set_recruitment)
	province_view.province_requested.connect(map_view.select_province)
	province_view.owner_requested.connect(_open_diplomacy)
	province_view.area_highlight_changed.connect(map_view.set_area_highlight)
	var controls := %MapControls
	map_view.get_node("ModeToolbar").hide()
	map_view.selection_changed.connect(_refresh_selection)
	_outliner.setup(directory, map_view)
	var outliner_switch := _speed_controls.view.get_control("button_outliner") as Button
	if outliner_switch != null and _outliner.visible:
		outliner_switch.show()
		outliner_switch.tooltip_text = GameSession.assets.localise_eu4("BUTTON_OUTLINER_IRO")
		outliner_switch.pressed.connect(_outliner.toggle_panel)
	_messages.setup(directory, map_view)
	_minimap.setup(directory, map_view)
	_minimap.menu_requested.connect(_show_in_game_menu)
	if not _minimap.visible:
		ProvinceMapView.add_surface_modes(controls, directory, map_view)
	_mount_in_game_menu(directory)
	resized.connect(_layout_hud)
	AppSettings.gui_scale_changed.connect(_layout_hud)
	AppSettings.gui_scale_changed.connect(_layout_in_game_menu)
	_topbar_binder.minimum_size_changed.connect(_layout_hud)
	var fallback_bar := _topbar_binder.view.get_control("topbar_summary")
	if fallback_bar != null:
		fallback_bar.minimum_size_changed.connect(_layout_hud)
	_layout_hud()


func _layout_hud() -> void:
	var bar := _topbar_binder.get_combined_minimum_size()
	var fallback_bar := _topbar_binder.view.get_control("topbar_summary")
	if fallback_bar != null:
		bar = bar.max(fallback_bar.get_combined_minimum_size())
	var clock := _speed_controls.get_combined_minimum_size()
	var factor := minf(AppSettings.gui_scale, size.x / (bar.x + clock.x + 8.0))
	_topbar_binder.scale = Vector2.ONE * factor
	if _court.available:
		var court_top: float = _court.art_origin.y * factor
		var court_scale := minf(factor, minf(maxf(1.0, size.y - court_top) / _court.size.y,
			size.x / (_court.art_origin.x + _court.size.x)))
		_court.position = Vector2(_court.art_origin.x * court_scale, court_top)
		_court.scale = Vector2.ONE * court_scale
	_speed_controls.offset_left = -clock.x
	_speed_controls.offset_top = 0.0
	_speed_controls.offset_right = 0.0
	_speed_controls.offset_bottom = clock.y
	_speed_controls.scale = Vector2.ONE * factor
	_speed_controls.pivot_offset = Vector2(clock.x, 0)
	var right_panel_top := ceilf(clock.y * factor) + 8.0
	_layout_right_hud(factor, right_panel_top)
	_army.layout_hud(factor)
	_siege.fit_window(size, minf(factor, size.y / 620.0))
	_pause_banner.fit_window(size, factor)


func _layout_right_hud(top_scale: float, top: float) -> void:
	var mini: Vector2 = _minimap.custom_minimum_size
	var feed: Vector2 = _messages.custom_minimum_size
	var feed_dock: float = _messages.dock_from_bottom
	var scale_factor := minf(top_scale, maxf(1.0, size.y - top) / (maxf(mini.y, feed_dock) + 90.0))
	var mini_pos := size - mini * scale_factor
	var feed_pos := Vector2(size.x - feed.x * scale_factor, size.y - feed_dock * scale_factor)
	_outliner.set_available_height(maxf(0.0, feed_pos.y - top) / scale_factor)
	for panel: Control in [_outliner, _messages, _minimap]:
		panel.scale = Vector2.ONE * scale_factor
	_minimap.position = mini_pos
	_messages.position = feed_pos
	_outliner.position = Vector2(size.x - _outliner.custom_minimum_size.x * scale_factor, top).round()
	var rail_width := ceilf(maxf(mini.x, maxf(feed.x, _outliner.custom_minimum_size.x)) * scale_factor)
	var tools_bar: HBoxContainer = %MapControls
	var tools_size := tools_bar.get_combined_minimum_size()
	tools_bar.scale = Vector2.ONE * minf(top_scale, maxf(1.0, size.x - rail_width - 20.0) / maxf(1.0, tools_size.x))
	tools_bar.pivot_offset = tools_size
	tools_bar.offset_right = -rail_width - 8.0
	tools_bar.offset_left = tools_bar.offset_right - tools_size.x
	var war_dock_right := size.x - maxf(320.0, mini.x + 1.0) * scale_factor
	if not _minimap.visible:
		war_dock_right = size.x + tools_bar.offset_right - tools_size.x * tools_bar.scale.x - 8.0
	_war_overview.layout_hud(size, scale_factor, war_dock_right)


func _toggle_court() -> void:
	_toggle_country_page("court")


func _toggle_economy() -> void:
	_toggle_country_page("economy")


func _toggle_country_page(page: String) -> void:
	if _court.is_shown() and _court.active_page == page:
		_court.set_shown(false)
	elif _court.available:
		map_view.clear_selection()
		_court.open_page(page)


func _open_diplomacy(tag: String) -> void:
	if not _court.available or not _diplomacy.available or tag.is_empty():
		return
	if not _court.is_shown() or _court.active_page != "diplomacy":
		map_view.clear_selection()
	_court.open_page("diplomacy", tag)


func _set_recruitment(province_id: int) -> void:
	_recruiting_province = province_id
	if province_id > 0:
		province_view.close_building_picker()
	_recruit.present(province_id)


func _input(event: InputEvent) -> void:
	if not event.is_action_pressed("ui_cancel") or event.is_echo():
		return
	if _menu_modal_active() or menu_layer.visible:
		return
	if peace_dialog.visible:
		return
	if _war_overview.visible:
		_war_overview.close()
	elif _outliner.is_visible_in_tree() and _outliner.close_options():
		pass
	elif _court.close_war_sheet():
		pass
	elif _army.close_reorganization():
		pass
	elif _recruiting_province > 0:
		_set_recruitment(0)
	elif province_view.close_building_picker():
		pass
	elif _court.is_shown():
		_court.set_shown(false)
	elif _siege.visible or map_view.selected_army > 0:
		map_view.clear_selection()
	else:
		return
	get_viewport().set_input_as_handled()


func _unhandled_key_input(event: InputEvent) -> void:
	if event is InputEventKey and event.pressed and not event.echo and event.get_keycode_with_modifiers() == KEY_S:
		var focus := get_viewport().gui_get_focus_owner()
		if not (focus is LineEdit or focus is TextEdit or _menu_modal_active() or menu_layer.visible or disband_dialog.visible or peace_dialog.visible or _war_overview.visible):
			if _army.try_split_selected():
				get_viewport().set_input_as_handled()
		return
	if event is InputEventKey and event.pressed and not event.echo and _siege.visible:
		var focus := get_viewport().gui_get_focus_owner()
		if not (focus is LineEdit or focus is TextEdit or _menu_modal_active() or menu_layer.visible or disband_dialog.visible or peace_dialog.visible or _war_overview.visible):
			if _siege.try_shortcut(event.get_keycode_with_modifiers()):
				get_viewport().set_input_as_handled()
				return
	if not event.is_action_pressed("ui_cancel") or event.is_echo():
		return
	if _menu_modal_active() or menu_layer.visible:
		return
	get_viewport().set_input_as_handled()
	if province_view.visible and map_view.selected_province > 0:
		map_view.clear_selection()
	else:
		_show_in_game_menu()


func _mount_in_game_menu(directory: String) -> void:
	_menu_runtime = UiRuntime.new()
	menu_layer.add_child(_menu_runtime)
	var loaded := GameSession.assets.load_ui_document(directory, IN_GAME_MENU)
	if loaded.ok and loaded.document.templates.has("menu"):
		var document: Dictionary = loaded.document.duplicate()
		document.coordinate_space = "baseline_1080"
		document.roots = [document.templates.menu]
		_menu_runtime.open_spec(document, GameSession.ui_font_cache)
		_menu_runtime.show_window("menu")
		for child: Control in _menu_runtime.focus.get_children():
			if child is TextureRect and child.get_meta("eu4_name", "") == "menu":
				_menu_art = child
				break
		_menu_runtime.show_window("menu_panel")
		if _menu_art != null:
			_menu_art.show()
	if not _menu_art is TextureRect or _menu_art.texture == null:
		var controls: Array = []
		for slot: String in MENU_LABELS:
			controls.append(UiSpec.button(slot, {"text": GameSession.assets.localise_eu4(MENU_LABELS[slot]), "min_size": Vector2(192, 30)}))
		_menu_runtime.open_spec(UiSpec.document("m1.in_game_menu", [
			UiSpec.panel("menu_card", {"gap": 4, "padding": [16, 16, 16, 16], "theme_token": "panel.card"}, controls),
		]))
		_menu_art = _menu_runtime.view.get_control("menu_card")
		_menu_art.minimum_size_changed.connect(_layout_in_game_menu)
	var actions := {
		"menu_load_button": _open_load_dialog, "menu_save_button": _open_save_dialog,
		"menu_options_button": _open_settings, "menu_resign_button": _return_to_menu,
		"menu_quit_button": get_tree().quit, "menu_close_button": _hide_in_game_menu,
	}
	for slot: String in MENU_LABELS:
		var button := _menu_runtime.view.get_control(slot) as Button
		if button == null:
			continue
		if not actions.has(slot):
			button.disabled = true
			button.self_modulate = Color(0.58, 0.58, 0.58)
			continue
		var action: Callable = actions[slot]
		button.pressed.connect(func() -> void:
			_hide_in_game_menu()
			action.call()
		)
		if slot == "menu_close_button":
			_menu_close = button
			var esc := InputEventKey.new()
			esc.keycode = KEY_ESCAPE
			button.shortcut = Shortcut.new()
			button.shortcut.events = [esc]
	menu_layer.resized.connect(_layout_in_game_menu)
	menu_layer.visibility_changed.connect(_sync_menu_map_filter)
	_layout_in_game_menu()


func _sync_menu_map_filter() -> void:
	# 仅处理地图视口输出；兵牌、文字和菜单仍使用自己的颜色。
	var grade := menu_map_filter if menu_layer.visible or _menu_modal_active() else null
	map_view.flat_view.material = grade


func _menu_modal_active() -> bool:
	return _settings_dialog != null or save_dialog.visible or save_error_dialog.visible


func _layout_in_game_menu() -> void:
	var art_size := _menu_art.size.max(_menu_art.get_combined_minimum_size())
	var available := (menu_layer.size - Vector2(24, 24)).max(Vector2.ONE)
	var factor := minf(AppSettings.gui_scale, minf(available.x / art_size.x, available.y / art_size.y))
	var art_origin := _menu_art.position
	if _menu_art.get_parent_control() != _menu_runtime:
		art_origin += _menu_art.get_parent_control().position
	_menu_runtime.scale = Vector2.ONE * factor
	var origin := (menu_layer.size - art_size * factor) * 0.5 - art_origin * factor
	_menu_runtime.offset_left = roundf(origin.x)
	_menu_runtime.offset_top = roundf(origin.y)
	_menu_runtime.offset_right = _menu_runtime.offset_left
	_menu_runtime.offset_bottom = _menu_runtime.offset_top


func _show_in_game_menu() -> void:
	_menu_was_paused = get_tree().paused
	get_tree().paused = true
	menu_layer.show()
	if _menu_close != null:
		_menu_close.grab_focus()


func _hide_in_game_menu() -> void:
	if menu_layer.visible:
		menu_layer.hide()
		get_tree().paused = _menu_was_paused


func _return_to_menu() -> void:
	GameSession.clear_game()
	get_tree().change_scene_to_file(MAIN_MENU)


func _open_settings() -> void:
	_settings_dialog = SETTINGS_SCENE.instantiate()
	add_child(_settings_dialog)
	_settings_dialog.tree_exited.connect(_settings_closed, CONNECT_ONE_SHOT)
	_settings_dialog.call("popup_centered")
	_sync_menu_map_filter()


func _settings_closed() -> void:
	_settings_dialog = null
	_sync_menu_map_filter()


func _open_save_dialog() -> void:
	var filename := "%s_%s.augustus" % [GameSession.get_player_country(), GameSession.get_clock_state().date]
	var error := save_dialog.open_for_saving(filename)
	if not error.is_empty():
		_show_notice("SAVEGAME_ERROR_WRITING", error)


func _open_load_dialog() -> void:
	var error := save_dialog.open_for_loading()
	if not error.is_empty():
		_show_notice("SAVEGAME_ERROR_LOADING", error)


func _save_or_load_game(path: String) -> void:
	if save_dialog.file_mode == FileDialog.FILE_MODE_OPEN_FILE:
		var load_error := GameSession.load_saved_game(path)
		if load_error.is_empty():
			get_tree().reload_current_scene()
		else:
			_show_notice.call_deferred("SAVEGAME_ERROR_LOADING", load_error)
		return
	var error := await GameSession.save_game(path, save_dialog.compressed)
	if not error.is_empty():
		_show_notice.call_deferred("SAVEGAME_ERROR_WRITING", error)
		return
	_show_notice.call_deferred("MENU_BAR_SAVE_GAME", ProjectSettings.globalize_path(path))


func _show_notice(title_key: String, message: String) -> void:
	save_error_dialog.title = GameSession.assets.localise_eu4(title_key)
	save_error_dialog.dialog_text = message
	save_error_dialog.popup_centered()


func _queue_world_refresh(change: Dictionary) -> void:
	if _world_commits.is_empty():
		_flush_world_refresh.call_deferred()
	_world_commits.append(change)


func _flush_world_refresh() -> void:
	var commits := _world_commits
	_world_commits = []
	if commits.is_empty() or not is_inside_tree():
		return
	var reset := commits.any(func(change: Dictionary) -> bool: return change.get("reset", false))
	var date_changed := commits.any(func(change: Dictionary) -> bool: return change.date_changed)
	var armies_changed := commits.any(func(change: Dictionary) -> bool: return HudChanges.has_domain(change, HudChanges.ARMIES))
	if reset or date_changed or armies_changed:
		_war_overview.refresh(reset)
	var had_army := map_view.selected_army > 0
	var id := map_view.selected_province
	var previous_sight := map_view.province_visibility(id)
	map_view.refresh_armies(armies_changed)
	if had_army and (date_changed or armies_changed):
		_army.present(map_view.selected_army, map_view.selected_armies)
	if id == 0:
		return
	var sight := map_view.province_visibility(id)
	if sight == 0:
		map_view.clear_selection()
		return
	var date_stamp := GameSession.date_stamp(str(GameSession.get_clock_state().date)) if date_changed else 0
	var player := GameSession.get_player_country()
	var siege_changed := _selected_province_data.has("siege_panel") and (date_changed or armies_changed)
	if siege_changed or sight != previous_sight or HudChanges.autonomy_expires(_selected_province_data, date_stamp) or commits.any(
			func(change: Dictionary) -> bool: return HudChanges.affects_province(change, _selected_province_data, player)):
		_refresh_province(id, reset)
	province_view.refresh_related(commits, date_stamp, player, reset)


func _refresh_selection() -> void:
	var id := map_view.selected_province
	_show_province_during_siege = false
	if id > 0 or map_view.selected_army > 0:
		_court.set_shown(false)
	_army.present(map_view.selected_army, map_view.selected_armies)
	if _recruiting_province > 0 and _recruiting_province != id:
		_set_recruitment(0)
	_refresh_province(id)


func _show_sieged_province() -> void:
	_show_province_during_siege = true
	_refresh_province(map_view.selected_province)


func _refresh_province(id: int, reset := false) -> void:
	_selected_province_data = backend.get_province_info(id) if id > 0 else {}
	var province := _selected_province_data
	if not province.has("siege_panel"):
		_show_province_during_siege = false
	elif _siege.available and not _show_province_during_siege:
		_set_recruitment(0)
		province_view.set_panel_open(false)
		province_view.hide()
		_siege.present(province)
		return
	_siege.dismiss()
	if id == 0:
		province_view.set_panel_open(false)
	var owner: Variant = province.get("owner")
	if _recruiting_province > 0 and (owner != GameSession.get_player_country() or province.get("controller") != owner):
		_set_recruitment(0)
	province_view.show_info(province, backend.get_province_owner_military_level(id) if owner != null else null, reset)
	if id > 0:
		province_view.set_panel_open(true)


func _retreat_army(army_id: int) -> void:
	_army.show_error(await GameSession.retreat_army(army_id))


func _deselect_army(id: int) -> void:
	var remaining := map_view.selected_armies.duplicate()
	var index := remaining.find(id)
	if index != -1:
		remaining.remove_at(index)
		map_view.select_armies(remaining)


func _merge_armies(target: int, sources: PackedInt64Array) -> void:
	var error := await GameSession.merge_armies(target, sources)
	_army.show_error(error)
	if error.is_empty():
		map_view.select_army(target)


func _split_army(army_id: int, count: int) -> void:
	var result := await GameSession.split_army(army_id, count)
	if not result.error.is_empty():
		_army.show_error(result.error)
		return
	map_view.select_army(result.army_id)


func _reorganize_army(army_id: int, right_indices: PackedInt32Array, select_right: bool, target_id: int) -> void:
	var result := await GameSession.reorganize_army(army_id, right_indices, target_id)
	if not result.error.is_empty():
		_army.show_error(result.error)
		return
	_army.finish_reorganization()
	var left_id: int = result.left_army_id
	var right_id: int = result.army_id
	var selected_id := right_id if select_right else left_id
	if selected_id == 0:
		selected_id = left_id if select_right else right_id
	map_view.select_army(selected_id)


func _open_war_dialog(tag: String) -> void:
	var error: String = _court.open_war_sheet(backend, tag)
	if not error.is_empty():
		_diplomacy.show_action_error(error)


func _open_peace_dialog(tag: String, war_id := 0) -> void:
	if peace_dialog.visible:
		return
	var from_overview := war_id > 0 and _war_overview.visible
	# 外交入口不带战争编号；只在已有在途提案时解析，防止重开同一场。
	if war_id == 0 and not _peace_pending.is_empty():
		var negotiations: Dictionary = backend.get_peace_view(tag, 0, false)
		war_id = int(negotiations.get("war_id", 0))
	if _peace_pending.has(war_id):
		return
	var error: String = peace_dialog.open_for_country(backend, tag, war_id)
	if not error.is_empty():
		_show_peace_error(error, tag, from_overview)
		return
	_peace_from_overview = from_overview
	if from_overview:
		_war_overview.hide()


func _return_from_peace() -> void:
	if _peace_from_overview:
		_peace_from_overview = false
		_war_overview.resume_overview()


func _make_peace(tag: String, provinces: PackedInt64Array, ducats_loans: int, war_id: int,
		offer: bool, annul_alliances: PackedStringArray, return_cores: Dictionary) -> void:
	var from_overview := _peace_from_overview
	_peace_from_overview = false
	_peace_pending[war_id] = true
	var error := await GameSession.make_peace(tag, provinces, ducats_loans, war_id, offer, annul_alliances, return_cores)
	_peace_pending.erase(war_id)
	if from_overview and _war_overview.selected_id == war_id and not _war_overview.visible and not peace_dialog.visible:
		if error.is_empty():
			_war_overview.close()
		else:
			_war_overview.resume_overview()
	if not error.is_empty():
		_show_peace_error(error, tag, from_overview)


func _show_peace_error(error: String, tag: String, from_overview: bool) -> void:
	if not from_overview and not peace_dialog.visible and not _war_overview.visible \
			and _court.is_shown() and _court.active_page == "diplomacy" and is_instance_valid(_diplomacy) and _diplomacy.tag == tag:
		_diplomacy.show_action_error(error)
	else:
		_show_notice("PEACETITLE", error)


func _open_disband_dialog(army_id: int) -> void:
	var error: String = disband_dialog.open_for_army(backend, army_id)
	if not error.is_empty():
		_army.show_error(error)


func _disband_army(army_id: int) -> void:
	var army := backend.get_army_counter(army_id)
	var error := await GameSession.disband_army(army_id)
	if not error.is_empty():
		map_view.refresh_armies()
		_army.present(map_view.selected_army, map_view.selected_armies)
		_army.show_error(error)
		return
	map_view.select_province(army.province)
