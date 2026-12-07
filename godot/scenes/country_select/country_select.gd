# SPDX-License-Identifier: GPL-3.0-only
extends Control

const LAUNCHER := "res://scenes/launcher/launcher.tscn"
const MAIN_MENU := "res://scenes/main_menu/main_menu.tscn"
const GAME_SCENE := "res://scenes/game/game.tscn"
const UI_RUNTIME := preload("res://ui/runtime/ui_runtime.gd")

@onready var map_view: ProvinceMapView = %MapView

var _backend: AugustusSession
var _ui: UiRuntime
var _view: UiView
var _chosen_country := ""
var _bookmarks: Array = []

func _ready() -> void:
	if not GameSession.has_game() or GameSession.is_started():
		var target := GAME_SCENE if GameSession.is_started() else LAUNCHER
		get_tree().change_scene_to_file.call_deferred(target)
		return
	AppSettings.apply_game_window()
	_backend = GameSession.backend
	map_view.selection_changed.connect(_refresh_selection)
	_build_chrome()
	_clear_country()
	await get_tree().process_frame
	if not is_inside_tree() or _backend == null:
		return
	map_view.present_for_country_pick()
	map_view.show_map(_backend, GameSession.renderer)
	var pending := GameSession.startup_country
	GameSession.startup_country = ""
	if not pending.is_empty():
		map_view.select_country(pending)
		if not _chosen_country.is_empty():
			_enter_game()

func _build_chrome() -> void:
	_ui = UI_RUNTIME.new()
	add_child(_ui)
	if not _ui.open(str(_backend.get_game_directory()), "interface/frontend.gui", GameSession.assets):
		_ui.queue_free()
		_ui = null
		return
	_ui.show_window("lobby")
	_view = _ui.view
	_ui.action_requested.connect(_on_gui_action)
	_view.bind_button("back_button", _return_to_menu)
	for hidden in [
		"nation_designer_bottom_panel", "random_new_world_loading_window", "save_games", "multiplayer",
		"singleplayer", "open_music_player", "nation_designer_hint_bg", "nation_designer_hint",
		"country_tab", "players_tab", "country_tab_title", "players_tab_title", "mapmode_expansion",
		"mapmode_content", "mapmode_unit", "mapmode_music", "observe_mode_button", "observe_mode_title",
		"lobby_chat_edit", "largefonts_lobby_chat_edit", "speech_enabled_lobby_chat_edit",
		"speech_enabled_largefonts_lobby_chat_edit", "speech_enabled_lobby_chat_button", "mic_button",
		"lobby_chat_button", "chatlog", "enabled_dlc_list_0", "enabled_dlc_list_1"
	]:
		_view.set_visible(hidden, false)
	var parts := str(_backend.get_start_date()).split(".")
	if not parts.is_empty():
		_view.set_text("year", parts[0])
	if parts.size() >= 3:
		_view.set_text("daymonth", "%s.%s" % [parts[1], parts[2]])
	_view.set_disabled("play_button", true)
	_fill_bookmarks()
	_fill_dlcs()
	_ui.z_index = 20

func _fill_bookmarks() -> void:
	_bookmarks.clear()
	for raw in GameSession.assets.get_bookmarks():
		var entry: Dictionary = raw
		_bookmarks.append({
			"id": str(entry.get("id", "")),
			"name": _localise(str(entry.get("name", ""))),
			"desc": _localise(str(entry.get("desc", ""))),
			"date": str(entry.get("date", "")),
			"default": bool(entry.get("default", false)),
			"countries": entry.get("countries", [])
		})
	if _view == null:
		return
	_view.bind_list("bookmarks_list", "bookmark_entry", _bookmarks, Callable(self, "_bind_bookmark_row"))
	var selected := 0
	for index in _bookmarks.size():
		if bool(_bookmarks[index].get("default", false)):
			selected = index
	if not _bookmarks.is_empty():
		_select_bookmark(selected)

func _bind_bookmark_row(row: Control, entry: Dictionary) -> void:
	if row is BaseButton:
		(row as BaseButton).tooltip_text = str(entry.get("desc", ""))
		(row as BaseButton).pressed.connect(func() -> void:
			_select_bookmark(_bookmarks.find(entry)))
	if row is Button:
		(row as Button).text = "%s\n%s" % [str(entry.get("name", "")), str(entry.get("date", ""))]

func _select_bookmark(index: int) -> void:
	if index < 0 or index >= _bookmarks.size():
		return
	_view.set_text("scenario_description", str(_bookmarks[index].get("desc", "")))
	for index_row in _bookmarks.size():
		var row := _view.get_control("bookmark_entry")
		if row != null and index_row == index:
			row.modulate = Color.WHITE

func _fill_dlcs() -> void:
	var entries: Array = []
	for raw in GameSession.assets.get_dlcs():
		var item: Dictionary = raw
		entries.append(str(item.get("name", item.get("id", ""))))
	_fill_dlc_column("enabled_dlc_list_0", entries, 0)
	_fill_dlc_column("enabled_dlc_list_1", entries, 1)

func _fill_dlc_column(name: String, entries: Array, column: int) -> void:
	if _view == null:
		return
	var control := _view.get_control(name)
	if control == null:
		return
	var host := control.get_node_or_null("Items") as Container
	if host == null:
		host = control as Container
	if host == null:
		return
	for child in host.get_children():
		child.queue_free()
	for index in entries.size():
		if index % 2 != column:
			continue
		var label := Label.new()
		label.text = entries[index]
		label.mouse_filter = Control.MOUSE_FILTER_IGNORE
		host.add_child(label)

func _on_gui_action(eu4_name: String, properties: Dictionary) -> void:
	match eu4_name:
		"play_button":
			_enter_game()
		"back_button":
			_return_to_menu()
		"mapmode_terrain":
			map_view.set_surface_terrain(true)
		"mapmode_political":
			map_view.set_surface_terrain(false)
		"year":
			_view.set_text("year", str(properties.get("text", "")))

func _refresh_selection() -> void:
	if _backend == null:
		return
	var tag := map_view.selected_country
	if tag.is_empty():
		_clear_country()
		return
	var info: Dictionary = _backend.get_country_info(tag)
	if info.is_empty():
		_clear_country()
		return
	_chosen_country = tag
	_view.set_visible("no_player", false)
	_view.set_visible("singleplayer", true)
	_view.set_disabled("play_button", false)
	_set_first_text(["selected_nation_label", "selected_nation"], str(info.get("name", tag)))
	_set_first_text(["selected_fog", "selected_nation_subtitle"], _country_summary(info))
	_set_first_text(["selected_country_stats", "country_stats"], _country_stats(info))
	_set_first_text(["selected_country_ideas", "national_ideas"], _ideas_summary(info))
	_set_flag(tag)

func _country_summary(info: Dictionary) -> String:
	var pieces := PackedStringArray()
	var provinces: Variant = info.get("provinces", info.get("province_count", null))
	if provinces != null:
		pieces.append("%s %s" % [str(provinces), _localise("PROVINCES")])
	var capital := str(info.get("capital", ""))
	if not capital.is_empty():
		pieces.append(capital)
	return " · ".join(pieces)

func _country_stats(info: Dictionary) -> String:
	var values := PackedStringArray()
	for key in ["religion", "government", "tech_group", "culture"]:
		var value := str(info.get(key, ""))
		if not value.is_empty():
			values.append(_localise(value))
	return " · ".join(values)

func _ideas_summary(info: Dictionary) -> String:
	var ideas: Variant = info.get("ideas", [])
	if ideas is Array:
		var names := PackedStringArray()
		for idea in ideas:
			if idea is Dictionary:
				names.append(_localise(str(idea.get("name", idea.get("id", "")))))
			else:
				names.append(_localise(str(idea)))
		return "\n".join(names)
	return ""

func _set_flag(tag: String) -> void:
	if _view == null or tag.is_empty() or _backend == null:
		return
	var shield := _view.get_control("player_shield")
	if not shield is TextureRect:
		return
	var directory := str(_backend.get_game_directory())
	var texture := GameSession.assets.load_texture(directory.path_join("gfx/flags").path_join(tag + ".tga"))
	if texture == null:
		texture = GameSession.assets.load_texture(directory.path_join("gfx/flags").path_join(tag + ".dds"))
	(shield as TextureRect).texture = texture

func _clear_country() -> void:
	_chosen_country = ""
	if _view == null:
		return
	_view.set_visible("no_player", true)
	_view.set_visible("singleplayer", false)
	_view.set_disabled("play_button", true)
	_view.set_text("selected_nation_label", _localise("FE_NO_COUNTRY_SELECTED"))
	_view.set_text("selected_fog", "")
	_view.set_text("selected_country_stats", "")
	_view.set_text("selected_country_ideas", "")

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

func _enter_game() -> void:
	if _backend == null or _backend != GameSession.backend or _chosen_country.is_empty():
		return
	var error: String = GameSession.start_game(_chosen_country)
	if not error.is_empty():
		return
	GameSession.map_projection = MapMode.ViewType.FLAT
	get_tree().change_scene_to_file(GAME_SCENE)

func _return_to_menu() -> void:
	get_tree().change_scene_to_file(MAIN_MENU)
