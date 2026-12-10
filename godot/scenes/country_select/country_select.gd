# SPDX-License-Identifier: GPL-3.0-only
extends "res://scenes/country_select/lobby_game_flow.gd"

const LAUNCHER := "res://scenes/launcher/launcher.tscn"
const MAIN_MENU := "res://scenes/main_menu/main_menu.tscn"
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
const SAVE_BROWSER := preload("res://scenes/save/save_browser.gd")

var _flags: UiFlagCache
var _bookmarks: Array = []
var _date := ""
var _single: UiView
var _empty: UiView
var _shield_countries := {}
var _shield_row: Control
var _preview_cache := {}
var _tab_group := ButtonGroup.new()
var _save_browser: Node
var _browsing_saves := false
var _save_path := ""

func _ready() -> void:
	if not GameSession.has_game() or GameSession.is_started():
		get_tree().change_scene_to_file.call_deferred(GAME_SCENE if GameSession.is_started() else LAUNCHER)
		return
	AppSettings.apply_game_window()
	_backend = GameSession.backend
	_flags = UI_FLAG_CACHE.new(GameSession.assets)
	_date = GameSession.requested_date if GameSession.scenario_pending() else _backend.get_start_date()
	GameSession.scenario_finished.connect(_on_scenario_finished)
	map_view.selection_changed.connect(_refresh_selection)
	map_view.country_picked.connect(func(_tag: String) -> void: GameSession.ui_feedback.play_cue("country_select"))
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
	save_error.title = _localise("MENU_BAR_LOAD_GAME")
	save_error.ok_button_text = _localise("OK")
	# 历史开局直接隐藏自建国家工具栏，避免原版收起动画把它画在剧本描述上。
	var designer_panel := _view.get_control("nation_designer_bottom_panel")
	if designer_panel != null:
		designer_panel.hide()
	_single = UiView.new(_view.get_control("singleplayer"), null, _ui)
	_empty = UiView.new(_view.get_control("no_player"), null, _ui)
	_tips = LobbyTooltip.new()
	add_child(_tips)
	_tips.setup(_ui, str(_backend.get_game_directory()), _flags)
	_ui.action_requested.connect(_on_gui_action)
	for hidden in ["ironman_icon", "ironman_label", "save_games", "random_new_world_loading_window", "multiplayer", "singleplayer", "open_music_player", "nation_designer_hint_bg", "nation_designer_hint", "country_tab", "players_tab", "country_tab_title", "players_tab_title", "mapmode_expansion", "mapmode_content", "mapmode_unit", "mapmode_music", "observe_mode_button", "observe_mode_title", "lobby_chat_edit", "largefonts_lobby_chat_edit", "speech_enabled_lobby_chat_edit", "speech_enabled_largefonts_lobby_chat_edit", "speech_enabled_lobby_chat_button", "mic_button", "lobby_chat_button", "chatlog", "enabled_dlc_list_0", "enabled_dlc_list_1"]:
		_view.set_visible(hidden, false)
	var year := _view.get_control("year") as LineEdit
	if year != null:
		var style := StyleBoxEmpty.new()
		style.set_content_margin_all(0)
		var font := year.get_theme_font("font")
		style.content_margin_bottom = maxf(year.size.y - font.get_height(year.get_theme_font_size("font_size")), 0)
		for state in ["normal", "focus", "read_only"]:
			year.add_theme_stylebox_override(state, style)
		year.clip_contents = true
		year.text_submitted.connect(_submit_year)
	var description := _view.get_control("scenario_description") as RichTextLabel
	if description != null:
		description.size = _view.get_control("bottom").size - 2 * description.position
		description.scroll_active = true
		description.mouse_filter = Control.MOUSE_FILTER_PASS
	_fill_start_tabs()
	_fill_bookmarks()
	CountrySelectPresentation.dlcs(_view, GameSession.assets.get_dlcs())
	_block_panels(_ui.focus)
	_mount_save_browser()
	_ui.z_index = 20
	resized.connect(_fit_lobby)
	AppSettings.gui_scale_changed.connect(_fit_lobby)
	_fit_lobby()
	_show_date()

func _block_panels(node: Node) -> void:
	var key := str(node.get_meta("eu4_name", ""))
	if node is ScrollContainer or key in ["left_sidepanel", "right_sidepanel", "chatpanel", "frontend_banner2"]:
		(node as Control).mouse_filter = Control.MOUSE_FILTER_STOP
	if key == "player_shield":
		(node as Control).mouse_filter = Control.MOUSE_FILTER_IGNORE
	elif node is Button and not key.is_empty() and key not in DATE_STEPS and key not in ["button", "bookmark", "play_button", "back_button", "mapmode_terrain", "mapmode_political", "option_button"]:
		node.disabled = true
		node.focus_mode = Control.FOCUS_NONE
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
			fallback.text = _localise(["FE_HISTORICAL_START", "FE_SAVED_GAMES"][i])
			slot.add_child(fallback)
			_bind_start_tab(fallback, i)
			continue
		item.custom_minimum_size = item.size
		var item_view := UiView.new(item)
		item_view.set_sprite_frame("button", 2 if i == 0 else 1)
		item_view.set_sprite_frame("icon", i + 1)
		var button := item_view.get_control("button") as Button
		if button != null:
			_bind_start_tab(button, i)
			button.toggled.connect(func(on: bool) -> void: item_view.set_sprite_frame("button", 2 if on else 1))

func _bind_start_tab(button: Button, index: int) -> void:
	button.toggle_mode = true
	button.button_group = _tab_group
	button.button_pressed = index == 0
	_tips.bind_tip(button, _localise(["START_OPTION_HISTORIC", "START_OPTION_SAVEGAME"][index]))
	button.pressed.connect(_show_saves.bind(index == 1))

func _fill_bookmarks() -> void:
	_bookmarks = GameSession.bookmarks
	_view.bind_list("bookmarks_list", "bookmark_entry", _bookmarks, _bind_bookmark_row)
	var list := _view.get_control("bookmarks_list") as ScrollContainer
	if list != null:
		# GUI 的列表宽度是条目区；滚动条占用右侧预留的一列。
		var bar := list.get_v_scroll_bar()
		list.offset_right += bar.get_combined_minimum_size().x
		var items := list.get_node("Items")
		if items.get_child_count() > 0:
			bar.custom_step = (items.get_child(0) as Control).custom_minimum_size.y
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
	row.custom_minimum_size.y = row.size.y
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
	_tips.bind_tip(button, _localise(str(entry.desc)))
	button.pressed.connect(_select_bookmark.bind(_bookmarks.find(entry)))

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
	var description := _view.get_control("scenario_description") as RichTextLabel
	if description != null:
		description.scroll_to_line(0)
	if not GameSession.scenario_pending():
		GameSession.applied_bookmark = index
		GameSession.applied_custom_date = GameSession.custom_date
	var countries := GameSession.bookmark_shields(entry, GameSession.custom_date)
	if GameSession.custom_date:
		var landed: Variant = GameSession.preview_landed if GameSession.preview_active else _backend.get_landed_country_tags()
		for tag in countries.keys():
			if tag not in landed:
				countries.erase(tag)
	if _shield_row != null:
		if countries == _shield_countries:
			return
		_shield_row.free()
	_shield_countries = countries
	_shield_row = CountrySelectPresentation.shields(_view.get_control("bottom"), countries, _flags, map_view, str(_backend.get_game_directory()), _tips.bind_tip, _ui.positions.get("shield_offset", Vector2(70, 0)), _ui.top_level_template("shield"))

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
	if _loading or (_mode_dialog != null and _mode_dialog.visible):
		return
	if eu4_name in DATE_STEPS:
		_step_date(DATE_STEPS[eu4_name])
		return
	match eu4_name:
		"play_button":
			if _browsing_saves:
				if not _save_path.is_empty():
					_load_saved_game(_save_path)
			else:
				_open_mode_dialog()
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
	return GameSession.date_stamp(value)

func _period_for(value: String) -> int:
	var index := 0
	for i in _bookmarks.size():
		if _stamp(str(_bookmarks[i].date)) > _stamp(value):
			break
		index = i
	return index

func _step_date(step: Vector3i) -> void:
	_apply_custom_date(_date_after_step(step))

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

func _custom_date(parts: Vector3i) -> void:
	_apply_custom_date(_bounded_date(parts))

func _bounded_date(parts: Vector3i) -> String:
	var date := "%d.%d.%d" % [parts.x, parts.y, mini(parts.z, MONTH_LENGTHS[parts.y - 1])]
	if _stamp(date) < 14441111:
		date = "1444.11.11"
	elif _stamp(date) > 18210101:
		date = "1821.1.1"
	return date

func _apply_custom_date(date: String) -> void:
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
	_view.set_text("daymonth", "%s %s" % [_localise(MONTH_NAMES[int(parts[1]) - 1]), parts[2]])
	for key: String in DATE_STEPS:
		_view.set_disabled(key, _date_after_step(DATE_STEPS[key]) == _date)
	var pending := GameSession.scenario_pending()
	_view.set_text("select_label", _localise("CREATING_THE_WORLD" if pending else "FE_SELECT_NATION"))
	_update_play_button()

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
			_single.set_text("selected_nation_label", _localise(tag))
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
	_update_play_button()
	_single.set_text("selected_nation_label", str(info.get("name", tag)))
	_set_first_text(["selected_fog", "selected_nation_subtitle"], CountrySelectPresentation.summary(info, _localise))
	_set_first_text(["selected_country_stats", "country_stats"], CountrySelectPresentation.stats(info, _localise))
	_set_first_text(["selected_country_ideas", "national_ideas"], CountrySelectPresentation.ideas(info, _localise))
	_set_flag(tag)
	CountrySelectPresentation.diplomacy(_single, info.get("diplomacy", []), _flags, str(_backend.get_game_directory()), _tips.bind_tip)
	CountrySelectPresentation.figures(_single, info, _tips.bind_tip)
	CountrySelectPresentation.national_ideas(_single, info, str(_backend.get_game_directory()), _tips.bind_tip)

func _set_flag(tag: String) -> void:
	if _view == null or _backend == null:
		return
	var host := _single.get_control("player_shield")
	if host == null:
		return
	var shield := host.get_node_or_null("CountryFlag") as TextureRect
	if shield == null:
		shield = TextureRect.new()
		shield.name = "CountryFlag"
		shield.mouse_filter = Control.MOUSE_FILTER_IGNORE
		shield.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		shield.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		host.add_child(shield)
		shield.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	shield.texture = null if tag.is_empty() else _flags.get_flag(str(_backend.get_game_directory()), tag)

	if shield.texture != null:
		host.custom_minimum_size = shield.texture.get_size()

func _clear_country() -> void:
	_chosen_country = ""
	if _view == null:
		return
	_view.set_visible("no_player", true)
	_view.set_visible("singleplayer", false)
	_update_play_button()
	_empty.set_text("selected_nation_label", _localise("FE_NO_COUNTRY_SELECTED"))
	_set_first_text(["selected_fog", "selected_nation_subtitle"], "")
	_set_first_text(["selected_country_stats", "country_stats"], "")
	_set_first_text(["selected_country_ideas", "national_ideas"], "")
	_set_flag("")
	CountrySelectPresentation.diplomacy(_single, [], _flags, str(_backend.get_game_directory()), _tips.bind_tip)
	CountrySelectPresentation.figures(_single, {}, _tips.bind_tip)
	CountrySelectPresentation.national_ideas(_single, {}, str(_backend.get_game_directory()), _tips.bind_tip)

func _set_first_text(names: Array, text: String) -> void:
	for name in names:
		if _single.has_control(str(name)):
			_single.set_text(str(name), text)
			return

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

func _mount_save_browser() -> void:
	_save_browser = SAVE_BROWSER.new()
	add_child(_save_browser)
	_save_browser.attach(_view, _ui, "save_games_list", false)
	_save_browser.failed.connect(_show_save_error)
	_save_browser.selected.connect(func(path: String) -> void:
		_save_path = path
		_update_play_button())
	var checkbox := _view.get_control("show_unsafe_checkbox") as BaseButton
	checkbox.disabled = false
	checkbox.focus_mode = Control.FOCUS_ALL
	_view.set_tooltip("location_button", GameSession.assets.localise_eu4("SOCIAL_STATUS_UNAVAILABLE"))
	for name in ["location_button", "delete_all_button"]:
		_view.get_control(name).modulate = Color(0.62, 0.62, 0.62)

func _show_saves(shown: bool) -> void:
	if _browsing_saves == shown:
		return
	_browsing_saves = shown
	_view.set_visible("bookmarks", not shown)
	_view.set_visible("datewidget", not shown)
	_view.set_visible("save_games", shown)
	if shown:
		var error: String = _save_browser.open(true)
		if not error.is_empty():
			_show_save_error(error)
	_update_play_button()

func _update_play_button() -> void:
	var pending := GameSession.scenario_pending()
	_view.set_disabled("play_button", _save_path.is_empty() if _browsing_saves else pending or _chosen_country.is_empty())
	_view.set_tooltip("play_button", _localise("MENU_BAR_LOAD") if _browsing_saves else (_localise("LOADING_HISTORY") if pending else ""))

func _return_to_menu() -> void:
	get_tree().change_scene_to_file(MAIN_MENU)
