# SPDX-License-Identifier: GPL-3.0-only
extends Control

const LAUNCHER := "res://scenes/launcher/launcher.tscn"
const MAIN_MENU := "res://scenes/main_menu/main_menu.tscn"
const GAME_SCENE := "res://scenes/game/game.tscn"
const UI_RUNTIME := preload("res://ui/runtime/ui_runtime.gd")
const SETTINGS_SCENE := preload("res://scenes/settings/settings_dialog.tscn")
const DATE_STEPS := {
	"year_up1": Vector3i(100, 0, 0), "year_up2": Vector3i(10, 0, 0), "year_up3": Vector3i(1, 0, 0),
	"year_down1": Vector3i(-100, 0, 0), "year_down2": Vector3i(-10, 0, 0), "year_down3": Vector3i(-1, 0, 0),
	"month_up": Vector3i(0, 1, 0), "month_down": Vector3i(0, -1, 0),
	"day_up": Vector3i(0, 0, 1), "day_down": Vector3i(0, 0, -1),
}
const MONTH_NAMES := ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"]
const MONTH_LENGTHS := [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
const UI_FLAG_CACHE := preload("res://ui/runtime/ui_flag_cache.gd")

@onready var map_view: ProvinceMapView = %MapView
@onready var save_dialog: GameSaveDialog = $SaveDialog
@onready var save_error: AcceptDialog = $SaveError

var _backend: AugustusSession
var _ui: UiRuntime
var _view: UiView
var _flags: UiFlagCache
const LOBBY_TOOLTIP := preload("res://scenes/country_select/lobby_tooltip.gd")
var _tooltip: Panel
var _chosen_country := ""
var _bookmarks: Array = []
var _date := ""
var _loading := false
var _rows: Array[BaseButton] = []
var _shield_row: Control
var _preview_cache := {}
var _tab_group := ButtonGroup.new()

func _ready() -> void:
	if not GameSession.has_game() or GameSession.is_started():
		get_tree().change_scene_to_file.call_deferred(GAME_SCENE if GameSession.is_started() else LAUNCHER)
		return
	AppSettings.apply_game_window()
	_backend = GameSession.backend
	_flags = UI_FLAG_CACHE.new(GameSession.assets)
	_date = GameSession.requested_date if GameSession.scenario_pending() else _backend.get_start_date()
	save_dialog.file_selected.connect(_load_saved_game)
	GameSession.scenario_finished.connect(_on_scenario_finished)
	map_view.selection_changed.connect(_refresh_selection)
	_build_chrome()
	_clear_country()
	await get_tree().process_frame
	if not is_inside_tree() or _backend == null:
		return
	map_view.present_for_country_pick()
	map_view.show_map(_backend, GameSession.renderer)
	_center_bookmark()
	var pending := GameSession.startup_country
	GameSession.startup_country = ""
	if not pending.is_empty():
		map_view.select_country(pending)
		if not _chosen_country.is_empty():
			_enter_game()

func _build_chrome() -> void:
	_ui = UI_RUNTIME.new()
	_ui.responsive = true
	add_child(_ui)
	if not _ui.open(str(_backend.get_game_directory()), "interface/frontend.gui", GameSession.assets):
		_ui.queue_free()
		_ui = null
		return
	_ui.show_window("lobby")
	_view = _ui.view
	_tooltip = LOBBY_TOOLTIP.new()
	add_child(_tooltip)
	_tooltip.setup(_ui.font_cache, str(_backend.get_game_directory()))
	_ui.action_requested.connect(_on_gui_action)
	for hidden in ["nation_designer_bottom_panel", "random_new_world_loading_window", "multiplayer", "singleplayer", "open_music_player", "nation_designer_hint_bg", "nation_designer_hint", "country_tab", "players_tab", "country_tab_title", "players_tab_title", "mapmode_expansion", "mapmode_content", "mapmode_unit", "mapmode_music", "observe_mode_button", "observe_mode_title", "lobby_chat_edit", "largefonts_lobby_chat_edit", "speech_enabled_lobby_chat_edit", "speech_enabled_largefonts_lobby_chat_edit", "speech_enabled_lobby_chat_button", "mic_button", "lobby_chat_button", "chatlog", "enabled_dlc_list_0", "enabled_dlc_list_1"]:
		_view.set_visible(hidden, false)
	var year := _view.get_control("year") as LineEdit
	if year != null:
		year.text_submitted.connect(_submit_year)
	_fill_start_tabs()
	_fill_bookmarks()
	CountrySelectPresentation.dlcs(_view, GameSession.assets.get_dlcs())
	_block_panels(_ui.focus)
	_ui.z_index = 20
	resized.connect(_fit_lobby)
	_fit_lobby()
	_show_date()

func _fit_lobby() -> void:
	_ui.fit_window(size, minf(1.0, minf(size.x / 1600.0, size.y / 960.0)))

func _block_panels(node: Node) -> void:
	var key := str(node.get_meta("eu4_name", ""))
	if node is ScrollContainer or key in ["left_sidepanel", "right_sidepanel", "chatpanel", "frontend_banner2"]:
		(node as Control).mouse_filter = Control.MOUSE_FILTER_STOP
	if node is Button and not key.is_empty() and key not in DATE_STEPS and key not in ["button", "bookmark", "play_button", "back_button", "mapmode_terrain", "mapmode_political", "option_button"]:
		node.disabled = true
		node.focus_mode = Control.FOCUS_NONE
		node.self_modulate = Color(0.55, 0.55, 0.55)
	for child in node.get_children():
		_block_panels(child)

func _fill_start_tabs() -> void:
	var slot := _view.get_control("start_type_options")
	if slot == null:
		return
	for i in 2:
		var item := _view.instance_template("start_type_option", slot)
		if item == null:
			var fallback := Button.new()
			fallback.text = ["Bookmarks", "Save Games"][i]
			slot.add_child(fallback)
			_bind_start_tab(fallback, i)
			continue
		item.custom_minimum_size = item.size
		var item_view := UiView.new(item)
		item_view.set_sprite_frame("button", i + 1)
		item_view.set_sprite_frame("icon", i + 1)
		var button := item_view.get_control("button") as Button
		if button != null:
			_bind_start_tab(button, i)

func _bind_start_tab(button: Button, index: int) -> void:
	button.toggle_mode = true
	button.button_group = _tab_group
	button.button_pressed = index == 0
	button.tooltip_text = ["Bookmarks", "Save Games"][index]
	if index == 1:
		button.pressed.connect(_open_save_picker)

func _fill_bookmarks() -> void:
	_bookmarks.assign(GameSession.assets.get_bookmarks())
	_bookmarks.sort_custom(func(a: Dictionary, b: Dictionary) -> bool: return _stamp(a.date) < _stamp(b.date))
	_view.bind_list("bookmarks_list", "bookmark_entry", _bookmarks, _bind_bookmark_row)
	if _bookmarks.is_empty():
		return
	if GameSession.bookmark_index < 0:
		var default_index := _period_for(_date)
		for index in _bookmarks.size():
			if _bookmarks[index].get("default", false):
				default_index = index
				break
		_select_bookmark(default_index)
	else:
		_show_bookmark()

func _bind_bookmark_row(row: Control, entry: Dictionary) -> void:
	row.custom_minimum_size = row.size
	var row_view := UiView.new(row)
	var button := row_view.get_control("bookmark") as BaseButton
	if button == null:
		button = row as BaseButton
	if button == null:
		return
	var title := _localise(str(entry.name))
	if row_view.has_control("title"):
		row_view.set_text("title", title)
		row_view.set_text("date", str(entry.date))
	elif button is Button:
		button.text = "%s\n%s" % [title, entry.date]
	_tooltip.bind_tip(button, _localise(str(entry.desc)))
	button.pressed.connect(_select_bookmark.bind(_bookmarks.find(entry)))
	_rows.append(button)

func _select_bookmark(index: int) -> void:
	if index < 0 or index >= _bookmarks.size():
		return
	GameSession.bookmark_index = index
	GameSession.custom_date = false
	if not map_view.selected_country.is_empty():
		map_view.clear_selection()
	_request_date(str(_bookmarks[index].date))
	_center_bookmark()

func _show_bookmark() -> void:
	var index := GameSession.bookmark_index
	if index < 0 or index >= _bookmarks.size():
		return
	var entry: Dictionary = _bookmarks[index]
	_view.set_text("scenario_description", "" if GameSession.custom_date else _localise(str(entry.desc)))
	for i in _rows.size():
		_rows[i].modulate = Color.WHITE if i == index else Color(0.78, 0.78, 0.78)
	if not GameSession.scenario_pending():
		GameSession.applied_bookmark = index
		GameSession.applied_custom_date = GameSession.custom_date
	var countries := {}
	for tag in entry.get("countries", []):
		countries[tag] = false
	for tag in entry.get("easy_countries", []):
		countries[tag] = not GameSession.custom_date
	if GameSession.custom_date:
		var landed: Variant = GameSession.preview_landed if GameSession.preview_active else _backend.get_landed_country_tags()
		for tag in countries.keys():
			if tag not in landed:
				countries.erase(tag)
	if _shield_row != null:
		_shield_row.free()
	_shield_row = CountrySelectPresentation.shields(_view.get_control("bottom"), countries, _flags, map_view, str(_backend.get_game_directory()), _tooltip.bind_tip)

func _center_bookmark() -> void:
	var index := GameSession.bookmark_index
	if index < 0 or index >= _bookmarks.size() or GameSession.custom_date:
		return
	var entry: Dictionary = _bookmarks[index]
	var center := int(entry.get("center", 0))
	var tags: Array = entry.get("countries", [])
	if center == 0 and not tags.is_empty():
		var info := _backend.get_country_preview(tags[0])
		center = int(info.get("capital", 0)) if info.get("capital") != null else 0
		if GameSession.preview_active and _backend.get_province_owner(center) != str(tags[0]):
			center = int(GameSession.preview_landed.get(tags[0], 0))
	if center > 0:
		map_view.center_on_province(center)

func _on_gui_action(eu4_name: String, _properties: Dictionary) -> void:
	if eu4_name in DATE_STEPS:
		_step_date(DATE_STEPS[eu4_name])
		return
	match eu4_name:
		"play_button": _enter_game()
		"back_button": _return_to_menu()
		"option_button":
			var dialog := SETTINGS_SCENE.instantiate()
			add_child(dialog)
			dialog.popup_centered()
		"mapmode_terrain": map_view.set_surface_terrain(true)
		"mapmode_political": map_view.set_surface_terrain(false)

func _submit_year(value: String) -> void:
	var current := _date_parts(_date)
	if value.is_valid_int() and current.x > 0:
		_custom_date(Vector3i(clampi(int(value), 1444, 1821), current.x, current.z))
	else:
		_show_date()

func _date_parts(value: String) -> Vector3i:
	var parts := value.split(".")
	return Vector3i(int(parts[1]), int(parts[0]), int(parts[2])) if parts.size() == 3 else Vector3i.ZERO

func _stamp(value: String) -> int:
	var parts := _date_parts(value)
	return parts.y * 10000 + parts.x * 100 + parts.z

func _period_for(value: String) -> int:
	var index := 0
	for i in _bookmarks.size():
		if _stamp(str(_bookmarks[i].date)) > _stamp(value):
			break
		index = i
	return index

func _step_date(step: Vector3i) -> void:
	var current := _date_parts(_date)
	if current.x == 0:
		return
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
	_custom_date(Vector3i(year, posmod(month - 1, 12) + 1, day))

func _custom_date(parts: Vector3i) -> void:
	var date := "%d.%d.%d" % [parts.x, parts.y, mini(parts.z, MONTH_LENGTHS[parts.y - 1])]
	if _stamp(date) < 14441111:
		date = "1444.11.11"
	elif _stamp(date) > 18210101:
		date = "1821.1.1"
	if date == _date:
		_show_date()
		return
	GameSession.bookmark_index = _period_for(date)
	GameSession.custom_date = true
	_request_date(date)

func _request_date(date: String) -> void:
	_date = date
	GameSession.choose_date(date)
	_show_bookmark()
	_refresh_selection()
	_show_date()

func _show_date() -> void:
	var parts := _date.split(".")
	if _view == null or parts.size() < 3:
		return
	_view.set_text("year", parts[0])
	_view.set_text("year_label", _localise("FE_THE_WORLD_1453").replace("1453", parts[0]))
	_view.set_text("daymonth", "%s %s" % [MONTH_NAMES[int(parts[1]) - 1], parts[2]])
	var pending := GameSession.scenario_pending()
	_view.set_text("select_label", _localise("CREATING_THE_WORLD" if pending else "FE_SELECT_NATION"))
	_view.set_disabled("play_button", pending or _chosen_country.is_empty())
	_view.set_tooltip("play_button", "正在读取 %s 的历史…" % _date if pending else "")

func _refresh_selection() -> void:
	if _backend == null or _view == null:
		return
	var tag := map_view.selected_country
	if tag.is_empty():
		_clear_country()
		return
	if GameSession.preview_active:
		_clear_country()
		if tag in GameSession.preview_landed:
			_view.set_visible("no_player", false)
			_view.set_visible("singleplayer", true)
			_set_first_text(["selected_nation_label", "selected_nation"], _localise(tag))
			_set_flag(tag)
		return
	if not _preview_cache.has(tag):
		_preview_cache[tag] = _backend.get_country_preview(tag)
	var info: Dictionary = _preview_cache[tag]
	if info.is_empty() or int(info.get("province_count", 0)) == 0:
		_clear_country()
		return
	_chosen_country = tag
	_view.set_visible("no_player", false)
	_view.set_visible("singleplayer", true)
	_view.set_disabled("play_button", GameSession.scenario_pending())
	_set_first_text(["selected_nation_label", "selected_nation"], str(info.get("name", tag)))
	_set_first_text(["selected_fog", "selected_nation_subtitle"], CountrySelectPresentation.summary(info, _localise))
	_set_first_text(["selected_country_stats", "country_stats"], CountrySelectPresentation.stats(info, _localise))
	_set_first_text(["selected_country_ideas", "national_ideas"], CountrySelectPresentation.ideas(info, _localise))
	_set_flag(tag)
	CountrySelectPresentation.diplomacy(_view, info.get("diplomacy", []), _flags, str(_backend.get_game_directory()), _tooltip.bind_tip)
	CountrySelectPresentation.figures(_view, info)
	CountrySelectPresentation.national_ideas(_view, info, str(_backend.get_game_directory()))

func _set_flag(tag: String) -> void:
	if _view == null or _backend == null:
		return
	var host := _view.get_control("player_shield")
	if host == null:
		return
	var shield := host.get_node_or_null("CountryFlag") as TextureRect
	if shield == null:
		shield = TextureRect.new()
		shield.name = "CountryFlag"
		shield.mouse_filter = Control.MOUSE_FILTER_IGNORE
		host.add_child(shield)
	shield.texture = null if tag.is_empty() else _flags.get_flag(str(_backend.get_game_directory()), tag)

func _clear_country() -> void:
	_chosen_country = ""
	if _view == null:
		return
	_view.set_visible("no_player", true)
	_view.set_visible("singleplayer", false)
	_view.set_disabled("play_button", true)
	_set_first_text(["selected_nation_label", "selected_nation"], _localise("FE_NO_COUNTRY_SELECTED"))
	_set_first_text(["selected_fog", "selected_nation_subtitle"], "")
	_set_first_text(["selected_country_stats", "country_stats"], "")
	_set_first_text(["selected_country_ideas", "national_ideas"], "")
	_set_flag("")
	CountrySelectPresentation.diplomacy(_view, [], _flags, str(_backend.get_game_directory()))
	CountrySelectPresentation.figures(_view, {})
	CountrySelectPresentation.national_ideas(_view, {}, str(_backend.get_game_directory()))

func _set_first_text(names: Array, text: String) -> void:
	for name in names:
		if _view.has_control(str(name)):
			_view.set_text(str(name), text)
			return

func _localise(key: String) -> String:
	if key.is_empty() or GameSession.assets == null:
		return key
	var value := str(GameSession.assets.localise_eu4(key))
	return key if value.is_empty() else value

func _on_scenario_finished(error: String) -> void:
	_date = _backend.get_start_date()
	_preview_cache.clear()
	if _view == null:
		return
	_show_bookmark()
	_refresh_selection()
	_show_date()
	if not error.is_empty():
		_center_bookmark()
		_show_save_error(error)

func _open_save_picker() -> void:
	var error := save_dialog.open_for_loading()
	if not error.is_empty():
		_show_save_error(error)

func _load_saved_game(path: String) -> void:
	if _loading:
		return
	_loading = true
	var error := GameSession.load_saved_game(path)
	_loading = false
	if not error.is_empty():
		_show_save_error(error)
		return
	get_tree().change_scene_to_file(GAME_SCENE)

func _show_save_error(message: String) -> void:
	save_error.dialog_text = message
	save_error.popup_centered()

func _enter_game() -> void:
	if _backend == null or _chosen_country.is_empty() or GameSession.scenario_pending():
		return
	var error := GameSession.start_game(_chosen_country)
	if not error.is_empty():
		_show_save_error(error)
		return
	GameSession.map_projection = MapMode.ViewType.FLAT
	get_tree().change_scene_to_file(GAME_SCENE)

func _return_to_menu() -> void:
	get_tree().change_scene_to_file(MAIN_MENU)
