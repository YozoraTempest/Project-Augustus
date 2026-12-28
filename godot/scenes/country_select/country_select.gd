# SPDX-License-Identifier: GPL-3.0-only
extends "res://scenes/country_select/lobby_game_flow.gd"

const LAUNCHER := "res://scenes/launcher/launcher.tscn"
const MAIN_MENU := "res://scenes/main_menu/main_menu.tscn"
const SETTINGS_SCENE := preload("res://scenes/settings/settings_dialog.tscn")
const SCENARIO_OPTIONS := preload("res://scenes/country_select/lobby_scenario_options.gd")
const UI_FLAG_CACHE := preload("res://ui/runtime/ui_flag_cache.gd")
const SAVE_BROWSER := preload("res://scenes/save/save_browser.gd")

var _bookmarks: Array = []
var _flags: UiFlagCache
var _single: UiView
var _empty: UiView
var _shield_countries := {}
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
	_prepare_map()
	GameSession.scenario_finished.connect(_on_scenario_finished)
	map_view.selection_changed.connect(_refresh_selection)
	map_view.country_picked.connect(func(_tag: String) -> void: GameSession.ui_feedback.play_cue("country_select"))
	_build_chrome()
	_clear_country()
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
	if not _open_lobby():
		return
	save_error.title = _localise("MENU_BAR_LOAD_GAME")
	save_error.ok_button_text = _localise("OK")
	# 历史开局直接隐藏自建国家工具栏，避免原版收起动画把它画在剧本描述上。
	var designer_panel := _view.get_control("nation_designer_bottom_panel")
	if designer_panel != null:
		designer_panel.hide()
	_single = UiView.new(_view.get_control("singleplayer"), null, _ui)
	_empty = UiView.new(_view.get_control("no_player"), null, _ui)
	_ui.action_requested.connect(_on_gui_action)
	# 教程列表和历史剧本共用左侧栏；历史/存档页签不显示教程分支。
	_view.set_visible("lessons", false)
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
		var builder := UiBuilder.new()
		builder.assets = _ui.font_cache
		builder.enable_stock_text_scroll(description)
		if GameSession.lobby_state.is_empty():
			_fit_scenario_description(description)
			_ui.layout_resolution_changed.connect(_fit_scenario_description.bind(description).unbind(1))
	_fill_start_tabs()
	_fill_bookmarks()
	_attach_room()
	_block_panels(_ui.focus)
	_mount_save_browser()
	_ui.z_index = 20
	resized.connect(_fit_lobby)
	AppSettings.gui_scale_changed.connect(_fit_lobby)
	_fit_lobby()
	for name in LOBBY_PANELS:
		var panel := _view.get_control(name)
		if panel != null and panel.has_meta("ui_window_motion"):
			panel.hide()
			UiRuntime.set_window_shown(panel, true)
	_refresh_map_surface()
	_show_date()

func _fit_scenario_description(description: RichTextLabel) -> void:
	var bottom := description.get_parent_control()
	var panel := _view.get_control_in(bottom, "chatpanel")
	var edit := _view.get_control_in(bottom, "lobby_chat_edit")
	if panel == null or edit == null or edit.visible:
		return
	# 单机把空出的聊天输入行让给介绍，底图上下保留相同内距。
	var offsets: Vector4 = description.get_meta("ui_layout_offsets")
	var height := offsets.w - offsets.y
	var row: Vector2 = edit.get_meta("eu4_box", edit.size)
	var bounds := panel.get_rect().intersection(Rect2(Vector2.ZERO, bottom.size))
	var inset := maxf(description.position.y - bounds.position.y, 0.0)
	description.size.y = clampf(bounds.size.y - 2.0 * inset, height, height + row.y)

func _block_panels(node: Node) -> void:
	var key := str(node.get_meta("eu4_name", ""))
	if node is ScrollContainer or key in ["left_sidepanel", "right_sidepanel", "chatpanel", "frontend_banner2"]:
		(node as Control).mouse_filter = Control.MOUSE_FILTER_STOP
	if key == "player_shield":
		(node as Control).mouse_filter = Control.MOUSE_FILTER_IGNORE
		(node as Control).focus_mode = Control.FOCUS_NONE
	elif node is Button and (_online == null or not _online.allowed(node)) and not key.is_empty() and key not in DATE_STEPS and key not in ["button", "bookmark", "play_button", "back_button", "mapmode_terrain", "mapmode_political", "option_button", "gameoptions_button"]:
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
	GameSession.ui_tooltip_manager.set_text_tooltip(button, _localise(["START_OPTION_HISTORIC", "START_OPTION_SAVEGAME"][index]))
	button.pressed.connect(_show_saves.bind(index == 1))

func _fill_bookmarks() -> void:
	_bookmarks = GameSession.bookmarks
	_view.bind_list("bookmarks_list", "bookmark_entry", _bookmarks, _bind_bookmark_row)
	var list := _view.get_control("bookmarks_list") as ScrollContainer
	if list != null:
		var bar := list.get_v_scroll_bar()
		var items := list.get_node("Items")
		if items.get_child_count() > 0:
			bar.custom_step = (items.get_child(0) as Control).custom_minimum_size.y
	if GameSession.bookmark_index < 0:
		_set_initial_period()
	_show_bookmark()

func _period_for(value: String) -> int:
	var index := 0
	var stamp := GameSession.date_stamp(value)
	for i in _bookmarks.size():
		if GameSession.date_stamp(str(_bookmarks[i].date)) > stamp:
			break
		index = i
	return index

func _set_initial_period() -> void:
	var query := GameSession.startup_bookmark
	var use_default := query.is_empty() and GameSession.startup_date.is_empty()
	var by_name := _bookmarks.any(func(item: Dictionary) -> bool: return item.name == query)
	GameSession.custom_date = true
	GameSession.bookmark_index = -1 if _bookmarks.is_empty() else _period_for(_date)
	for index in _bookmarks.size():
		var item: Dictionary = _bookmarks[index]
		if GameSession.date_stamp(item.date) != GameSession.date_stamp(_date):
			continue
		if (use_default and item.get("default", false)) or query == (item.name if by_name else item.id):
			GameSession.bookmark_index = index
			GameSession.custom_date = false
			break
	GameSession.startup_date = ""
	GameSession.startup_bookmark = ""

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
	GameSession.ui_tooltip_manager.set_text_tooltip(button, _localise(str(entry.desc)))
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
	var host := _ui.focus if _ui.positions.has("shield_position") else _view.get_control("bottom")
	_shield_row = CountrySelectPresentation.shields(host, countries, _flags, map_view, str(_backend.get_game_directory()), GameSession.ui_tooltip_manager.set_text_tooltip, _ui)
	if _shield_row != null and _load_banner != null:
		_shield_row.hide()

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
	if _online != null and _online.action(eu4_name):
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
			var scenario := SCENARIO_OPTIONS.new()
			add_child(scenario)
			scenario.open(self)
		"gameoptions_button":
			var dialog := SETTINGS_SCENE.instantiate()
			dialog.frontend = true
			add_child(dialog)
			dialog.popup_centered()
		"mapmode_terrain", "mapmode_political":
			map_view.set_surface_terrain(eu4_name == "mapmode_terrain")
			_refresh_map_surface()

func _refresh_map_surface() -> void:
	var active := "mapmode_terrain" if map_view.surface_terrain else "mapmode_political"
	for name in ["mapmode_terrain", "mapmode_political"]:
		var button := _view.get_control(name) as Button
		if button != null:
			button.toggle_mode = true
			button.set_pressed_no_signal(name == active)
			_view.set_sprite_frame(name, 2 if name == active else 1)
			button.add_theme_stylebox_override("hover_pressed", button.get_theme_stylebox("pressed"))

func _submit_year(value: String) -> void:
	var current := _date_parts(_date)
	if value.is_valid_int() and current.x > 0:
		var bounds := _backend.get_date_bounds()
		_custom_date(Vector3i(clampi(int(value), bounds.min_year, bounds.max_year), current.x, current.z))
	else:
		_show_date()

func _step_date(step: Vector3i) -> void:
	_apply_custom_date(_date_after_step(step))

func _custom_date(parts: Vector3i) -> void:
	_apply_custom_date(_bounded_date(parts))

func _apply_custom_date(date: String) -> void:
	if date == _date:
		_show_date()
		return
	GameSession.bookmark_index = _period_for(date)
	GameSession.custom_date = true
	_request_date(date)

func _request_date(date: String) -> void:
	_preview_cache.clear()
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
	if not _preview_cache.has(tag):
		_preview_cache[tag] = _backend.get_country_preview(tag)
	var info: Dictionary = _preview_cache[tag]
	if info.is_empty() or int(info.get("province_count", 0)) == 0:
		_clear_country()
		return
	_chosen_country = "" if GameSession.preview_active else tag
	_view.set_visible("no_player", false)
	_view.set_visible("singleplayer", true)
	_update_play_button()
	_single.set_text("selected_nation_label", str(info.get("name", tag)))
	_set_first_text(["selected_fog", "selected_nation_subtitle"], CountrySelectPresentation.summary(info, _localise))
	_set_first_text(["selected_country_stats", "country_stats"], CountrySelectPresentation.stats(info, _localise))
	_set_first_text(["selected_country_ideas", "national_ideas"], CountrySelectPresentation.ideas(info, _localise))
	_set_flag(tag)
	CountrySelectPresentation.diplomacy(_single, info.get("diplomacy", []), _flags, str(_backend.get_game_directory()), GameSession.ui_tooltip_manager.set_text_tooltip)
	CountrySelectPresentation.figures(_single, info, GameSession.ui_tooltip_manager.set_text_tooltip)
	CountrySelectPresentation.national_ideas(_single, info, str(_backend.get_game_directory()), GameSession.ui_tooltip_manager.set_text_tooltip)

func _set_flag(tag: String) -> void:
	if _view == null or _backend == null:
		return
	CountrySelectPresentation.set_flag(_single, tag, str(_backend.get_game_directory()), _flags)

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
	CountrySelectPresentation.diplomacy(_single, [], _flags, str(_backend.get_game_directory()), GameSession.ui_tooltip_manager.set_text_tooltip)
	CountrySelectPresentation.figures(_single, {}, GameSession.ui_tooltip_manager.set_text_tooltip)
	CountrySelectPresentation.national_ideas(_single, {}, str(_backend.get_game_directory()), GameSession.ui_tooltip_manager.set_text_tooltip)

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
	if shown and _online and GameSession.lobby_state.host_kind == "Dedicated":
		GameSession.session.lobby_action("save", "", "")
		_tab_group.get_buttons()[0].button_pressed = true
		return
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
	if _online != null:
		_online.refresh()
		return
	var pending := GameSession.scenario_pending()
	_view.set_disabled("play_button", _save_path.is_empty() if _browsing_saves else pending or _chosen_country.is_empty())
	_view.set_tooltip("play_button", _localise("MENU_BAR_LOAD") if _browsing_saves else (_localise("LOADING_HISTORY") if pending else ""))

func _return_to_menu() -> void:
	get_tree().change_scene_to_file(MAIN_MENU)
