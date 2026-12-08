# SPDX-License-Identifier: GPL-3.0-only
extends Control

# 选国家挂 frontend.gui 这一个组件。lobby 里的控件按父子坐标留在组件内，不再逐个摆。
const LAUNCHER := "res://scenes/launcher/launcher.tscn"
const MAIN_MENU := "res://scenes/main_menu/main_menu.tscn"
const GAME_SCENE := "res://scenes/game/game.tscn"
const ASSETS_SCRIPT := preload("res://ui/eu4/eu4_ui_assets.gd")
const GUI_FILE := preload("res://ui/eu4/eu4_gui_file.gd")
const Eu4Type := preload("res://ui/eu4/eu4_type.gd")

@onready var map_view: ProvinceMapView = %MapView

var _backend: AugustusSession
var _gui
var _chosen_country := ""
var _chrome: Control
var _flag: TextureRect
var _nation_labels: Array[Control] = []
var _detail_labels: Array[Control] = []
var _start: Button
var _bookmarks: Array = []
<<<<<<< Updated upstream
var _bookmark_rows: Array[Button] = []
=======
var _date := ""
var _loading := false
var _single: UiView
var _empty: UiView
var _tips := preload("res://scenes/country_select/lobby_tooltip.gd").new()
var _shield_countries := {}
>>>>>>> Stashed changes
var _shield_row: Control
var _displayed_shields := {}
var _chrome_nodes := {}
var _flag_cache := {}
var _shield_layers := {}
const DATE_BUTTONS := ["year_up1", "year_up2", "year_up3", "year_down1", "year_down2", "year_down3", "month_up", "month_down", "day_up", "day_down"]
const MONTH_LENGTHS := [31,28,31,30,31,30,31,31,30,31,30,31]
var _date := ""
var _center_province := 0
var _preview_cache := {}
<<<<<<< Updated upstream
var _dip_document := {}
var _idea_tip: Control
var _diplomacy_bar: DiplomacyBar

=======
var _tab_group := ButtonGroup.new()
var _mode_dialog: UiRuntime
var _load_banner: UiRuntime
>>>>>>> Stashed changes

func _ready() -> void:
	if not GameSession.has_game() or GameSession.is_started():
		var target := GAME_SCENE if GameSession.is_started() else LAUNCHER
		get_tree().change_scene_to_file.call_deferred(target)
		return
	AppSettings.apply_game_window()
	_backend = GameSession.backend
	$SaveDialog.file_selected.connect(_load_saved_game)
	_date = GameSession.requested_date if GameSession.scenario_pending() else _backend.get_start_date()
<<<<<<< Updated upstream
	GameSession.scenario_finished.connect(_scenario_finished)
=======
	save_dialog.file_selected.connect(_load_saved_game)
	GameSession.scenario_finished.connect(_on_scenario_finished)
	map_view.selection_changed.connect(_refresh_selection)
	map_view.country_picked.connect(func(_tag: String) -> void: GameSession.ui_feedback.play_cue("country_select"))
>>>>>>> Stashed changes
	_build_chrome()
	map_view.selection_changed.connect(_refresh_selection)
	_clear_country()
	await get_tree().process_frame
	if not is_inside_tree() or _backend == null:
		return
	map_view.present_for_country_pick()
	map_view.show_map(_backend, GameSession.renderer)
	_center_bookmark()
	var pending := GameSession.startup_country
	GameSession.startup_country = ""
	if pending.is_empty():
		return
	map_view.select_country(pending)
	if not _chosen_country.is_empty():
		_enter_game()


func _build_chrome() -> void:
	var directory := str(_backend.get_game_directory())
	var gui = GUI_FILE.new()
	add_child(gui)
	if not gui.open(directory, "interface/frontend.gui", GameSession.assets, true):
		return
<<<<<<< Updated upstream
	gui.show_window("lobby")
	_gui = gui
=======
	_ui.show_window("lobby")
	_view = _ui.view
	_single = UiView.new(_view.get_control("singleplayer"))
	_empty = UiView.new(_view.get_control("no_player"))
	add_child(_tips)
	_tips.setup(_ui, str(_backend.get_game_directory()), _flags)
	_ui.action_requested.connect(_on_gui_action)
	for hidden in ["ironman_icon", "ironman_label", "save_games", "nation_designer_bottom_panel", "random_new_world_loading_window", "multiplayer", "singleplayer", "open_music_player", "nation_designer_hint_bg", "nation_designer_hint", "country_tab", "players_tab", "country_tab_title", "players_tab_title", "mapmode_expansion", "mapmode_content", "mapmode_unit", "mapmode_music", "observe_mode_button", "observe_mode_title", "lobby_chat_edit", "largefonts_lobby_chat_edit", "speech_enabled_lobby_chat_edit", "speech_enabled_largefonts_lobby_chat_edit", "speech_enabled_lobby_chat_button", "mic_button", "lobby_chat_button", "chatlog", "enabled_dlc_list_0", "enabled_dlc_list_1"]:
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
	_ui.z_index = 20
	resized.connect(_fit_lobby)
>>>>>>> Stashed changes
	_fit_lobby()
	resized.connect(_fit_lobby)
	# 单人：说明板要留着。聊天、设计器提示、联机页签、观察模式和调试地图按钮不画。
	for hidden in ["nation_designer_bottom_panel", "random_new_world_loading_window", "save_games", "multiplayer", "singleplayer", "open_music_player", "nation_designer_hint_bg", "nation_designer_hint", "country_tab", "players_tab", "country_tab_title", "players_tab_title", "mapmode_expansion", "mapmode_content", "mapmode_unit", "mapmode_music", "observe_mode_button", "observe_mode_title", "lobby_chat_edit", "largefonts_lobby_chat_edit", "speech_enabled_lobby_chat_edit", "speech_enabled_largefonts_lobby_chat_edit", "speech_enabled_lobby_chat_button", "mic_button", "lobby_chat_button", "chatlog", "enabled_dlc_list_0", "enabled_dlc_list_1"]:
		gui.set_named_visible(hidden, false)
	gui.action_requested.connect(_on_gui_action)
	_chrome = gui.focus as Control
	if _chrome == null:
		return
	_start = _find_named(_chrome, "play_button") as Button
	if _start:
		_start.disabled = true
	_nation_labels = _collect_named(_chrome, "selected_nation_label")
	_detail_labels = _collect_named(_chrome, "selected_fog")
	var year_box := _find_named(_chrome, "year") as LineEdit
	if year_box:
		year_box.editable = true
		year_box.max_length = 4
		year_box.focus_mode = Control.FOCUS_CLICK
		year_box.text_submitted.connect(_submit_year)
		year_box.focus_exited.connect(func(): _submit_year(year_box.text))
		_seat_year(year_box)
	_show_date()
	_attach_flag()
	_paint_loaded_text(_chrome)
	_show_date()
	_fill_lobby()
	_raise_lobby_over_map()


# 大厅画在地图之上。整屏的空窗口仍把点击让给地图，面板、列表和图标自己接住。
func _raise_lobby_over_map() -> void:
	if _gui == null or not _gui is Control:
		return
	var chrome := _gui as Control
	chrome.z_index = 20
	_block_lobby_clicks(chrome)


func _fit_lobby() -> void:
<<<<<<< Updated upstream
	var fit := minf(1.0, minf(size.x / 1600.0, size.y / 960.0))
	if fit > 0.0:
		_gui.fit_window(size, fit)


func _block_lobby_clicks(node: Node) -> void:
	if node is Control:
		var key := str(node.get_meta("eu4_name", ""))
		if node is ScrollContainer or key in ["left_sidepanel", "right_sidepanel", "chatpanel", "frontend_banner2"]:
			node.mouse_filter = Control.MOUSE_FILTER_STOP
		if node is Button and node.has_meta("eu4_name") and key not in DATE_BUTTONS and key not in ["button", "bookmark", "play_button", "back_button", "mapmode_terrain", "mapmode_political", "option_button"]:
			node.disabled = true
			node.focus_mode = Control.FOCUS_NONE
			node.self_modulate = Color(0.55, 0.55, 0.55)
=======
	var factor := minf(1.0, minf(size.x / 1600.0, size.y / 960.0))
	_ui.fit_window(size, factor)
	for overlay: UiRuntime in [_mode_dialog, _load_banner]:
		if overlay != null:
			overlay.fit_window(size, factor)

func _block_panels(node: Node) -> void:
	var key := str(node.get_meta("eu4_name", ""))
	if node is ScrollContainer or key in ["left_sidepanel", "right_sidepanel", "chatpanel", "frontend_banner2"]:
		(node as Control).mouse_filter = Control.MOUSE_FILTER_STOP
	if key == "player_shield":
		(node as Control).mouse_filter = Control.MOUSE_FILTER_IGNORE
	elif node is Button and not key.is_empty() and key not in DATE_STEPS and key not in ["button", "bookmark", "play_button", "back_button", "mapmode_terrain", "mapmode_political", "option_button"]:
		node.disabled = true
		node.focus_mode = Control.FOCUS_NONE
>>>>>>> Stashed changes
	for child in node.get_children():
		_block_lobby_clicks(child)


# 年份数字按 vic_22s 的基线落进编辑框上沿的字盒，不压住框下沿的箭头。
func _seat_year(edit: LineEdit) -> void:
	var info: Dictionary = GameSession.assets.resolve_eu4_sprite("vic_22s")
	var fnt_path := str(info.get("absolute_path", ""))
	var page_path := str(info.get("absolute_path_1", ""))
	if fnt_path.is_empty() or page_path.is_empty():
		return
	var assets = ASSETS_SCRIPT.new()
	var texture: Texture2D = assets.texture_from_file(page_path)
	if texture == null:
		return
	var page := texture.get_image()
	var font: Font = preload("res://ui/eu4/eu4_bitmap_font.gd").font_from_page(fnt_path, page)
	if font == null:
		return
	var face := int(font.get_meta("eu4_face", 22))
	var line_height := int(font.get_meta("eu4_line_height", face))
	edit.add_theme_font_override("font", font)
	edit.add_theme_font_size_override("font_size", face)
	edit.add_theme_color_override("font_color", Color(0.96, 0.91, 0.78))
	edit.alignment = HORIZONTAL_ALIGNMENT_LEFT
	edit.clip_contents = true
	var box_h := edit.size.y
	if box_h < 1.0:
		box_h = 30.0
	# 编辑框没有欧陆底图，不铺纯黑。边距只用来把字行留在框的上沿。
	var style := StyleBoxEmpty.new()
	style.content_margin_left = 0.0
	style.content_margin_top = 0.0
	style.content_margin_right = 0.0
	style.content_margin_bottom = maxf(box_h - float(line_height), 0.0)
	for state in ["normal", "focus", "read_only"]:
		edit.add_theme_stylebox_override(state, style)


func _fill_lobby() -> void:
	_fill_start_tabs()
	_fill_bookmarks()
	_fill_dlc_icons()


func _fill_start_tabs() -> void:
	var slot := _find_named(_chrome, "start_type_options") as Control
	if slot == null:
		return
	var tabs: Array[Control] = []
	var gap := float(slot.get_meta("spacing", 0.0))
	for i in 2:
		var item: Control = _gui.instance_template("start_type_option", slot)
		if item == null:
<<<<<<< Updated upstream
			return
		tabs.append(item)
		var button := _find_named(item, "button") as Button
		var icon := _find_named(item, "icon") as TextureRect
		if button:
			_set_tab_style(button, _sprite_frame(str(button.get_meta("eu4_sprite")), i + 1))
			if i == 1:
				button.tooltip_text = "读取存档"
				button.pressed.connect(_open_save_picker)
		if icon:
			icon.texture = _sprite_frame(str(icon.get_meta("eu4_sprite")), i + 1)
	var width := tabs[0].size.x + tabs[1].size.x + gap
	var x := (slot.size.x - width) * 0.5 if slot.get_meta("alignment") in ["center", "centre"] else 0.0
	for tab in tabs:
		tab.position = Vector2(x, (slot.size.y - tab.size.y) * 0.5)
		x += tab.size.x + gap


func _open_save_picker() -> void:
	var error := $SaveDialog.open_for_loading() as String
	if not error.is_empty():
		_show_save_error(error)


func _load_saved_game(path: String) -> void:
	var error := GameSession.load_saved_game(path)
	if error.is_empty():
		get_tree().change_scene_to_file(GAME_SCENE)
	else:
		_show_save_error(error)


func _show_save_error(message: String) -> void:
	$SaveError.dialog_text = message
	$SaveError.popup_centered()


func _set_tab_style(button: Button, texture: Texture2D) -> void:
	if texture == null:
		return
	var style := StyleBoxTexture.new()
	style.texture = texture
	for state in ["normal", "hover", "pressed", "focus"]:
		button.add_theme_stylebox_override(state, style)


func _fill_bookmarks() -> void:
	var list := _find_named(_chrome, "bookmarks_list")
	if list == null:
=======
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
	if index == 0:
		save_dialog.visibility_changed.connect(func() -> void:
			if not save_dialog.visible:
				button.button_pressed = true)
	if index == 1:
		button.pressed.connect(_open_save_picker)

func _fill_bookmarks() -> void:
	_bookmarks.assign(GameSession.assets.get_bookmarks())
	_bookmarks.sort_custom(func(a: Dictionary, b: Dictionary) -> bool: return _stamp(a.date) < _stamp(b.date))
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
>>>>>>> Stashed changes
		return
	var items := list.get_node_or_null("Items") as VBoxContainer
	if items == null:
		return
	if list is Control:
		list.clip_contents = true
	items.add_theme_constant_override("separation", 0)
	_bookmarks = _read_bookmarks()
	_bookmark_rows.clear()
	for index in _bookmarks.size():
		var entry: Dictionary = _bookmarks[index]
		var template: Control = _gui.instance_template("bookmark_entry", items)
		if template == null:
			return
		template.custom_minimum_size.y = template.size.y
		var row := _find_named(template, "bookmark") as Button
		(_find_named(template, "title") as RichTextLabel).text = str(entry.get("title", ""))
		(_find_named(template, "date") as RichTextLabel).text = str(entry.get("when", ""))
		var hit_title := _find_named(template,"title") as Control
		var hit_date := _find_named(template,"date") as Control
		hit_title.mouse_filter = Control.MOUSE_FILTER_IGNORE
		hit_date.mouse_filter = Control.MOUSE_FILTER_IGNORE
		row.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		row.focus_mode = Control.FOCUS_NONE
		var normal := row.get_theme_stylebox("normal") as StyleBoxTexture
		if normal:
			var pressed := normal.duplicate() as StyleBoxTexture
			pressed.modulate_color = Color(.74,.74,.74)
			row.add_theme_stylebox_override("pressed", pressed)
		var captured := index
		row.pressed.connect(func() -> void: _select_bookmark(captured))
		_bookmark_rows.append(row)
	if not _bookmarks.is_empty():
		if GameSession.bookmark_index < 0:
			GameSession.bookmark_index = _period_for(_date)
		_display_period()
	if list is ScrollContainer:
		_apply_bookmark_scrollbar(list)

<<<<<<< Updated upstream

# standardlistbox_slider：按钮和滑块用原图像素，轨道按九宫格拉高。
# 贴图像素：箭头和滑块 16×16，轨道 12×12、边 4。条自己的 borderSize 是 12。
class BookmarkScrollbar extends Control:
	const BUTTON := 16.0
	const TRACK_WIDTH := 12.0
	const END_INSET := 12.0
	const TRACK_BORDER := 4.0

	var host: ScrollContainer
	var up_texture: Texture2D
	var down_texture: Texture2D
	var knob_texture: Texture2D
	var track_texture: Texture2D
	var _dragging := false
	var _drag_offset := 0.0
	var _repeat_direction := 0.0
	var _repeat_wait := 0.0

	func _ready() -> void:
		mouse_filter = Control.MOUSE_FILTER_STOP
		focus_mode = Control.FOCUS_NONE
		set_process(false)

	func _limit() -> float:
		if host == null:
			return 0.0
		var bar := host.get_v_scroll_bar()
		return maxf(bar.max_value - bar.page, 0.0)

	func _line() -> float:
		var items := host.get_node_or_null("Items") as VBoxContainer
		if items != null and items.get_child_count() > 0:
			var row := items.get_child(0) as Control
			if row != null and row.size.y >= 1.0:
				return row.size.y
		return BUTTON

	func _knob_top() -> float:
		var span := maxf(size.y - BUTTON * 3.0, 0.0)
		var limit := _limit()
		var along := 0.0 if limit <= 0.0 else clampf(host.scroll_vertical / limit, 0.0, 1.0)
		return BUTTON + span * along

	func _set_scroll(pixels: float) -> void:
		host.scroll_vertical = clampf(pixels, 0.0, _limit())

	func _nudge(direction: float) -> void:
		_set_scroll(host.scroll_vertical + direction * _line())

	func _draw() -> void:
		var column_x := floorf((size.x - BUTTON) * 0.5)
		var track := Rect2(column_x + (BUTTON - TRACK_WIDTH) * 0.5, END_INSET, TRACK_WIDTH, maxf(size.y - END_INSET * 2.0, 0.0))
		_draw_sliced(track_texture, track, TRACK_BORDER)
		if up_texture:
			draw_texture(up_texture, Vector2(column_x, 0.0))
		if down_texture:
			draw_texture(down_texture, Vector2(column_x, size.y - BUTTON))
		if knob_texture:
			draw_texture(knob_texture, Vector2(column_x, _knob_top()))

	func _draw_sliced(texture: Texture2D, rect: Rect2, border: float) -> void:
		if texture == null or rect.size.x < 1.0 or rect.size.y <= border * 2.0:
			return
		var tex_w := float(texture.get_width())
		var tex_h := float(texture.get_height())
		var mid_src_w := tex_w - border * 2.0
		var mid_src_h := tex_h - border * 2.0
		var mid_dst_w := rect.size.x - border * 2.0
		var mid_dst_h := rect.size.y - border * 2.0
		var origin := rect.position
		_blit(texture, Rect2(origin, Vector2(border, border)), Rect2(0.0, 0.0, border, border))
		_blit(texture, Rect2(origin + Vector2(border, 0.0), Vector2(mid_dst_w, border)), Rect2(border, 0.0, mid_src_w, border))
		_blit(texture, Rect2(origin + Vector2(rect.size.x - border, 0.0), Vector2(border, border)), Rect2(tex_w - border, 0.0, border, border))
		_blit(texture, Rect2(origin + Vector2(0.0, border), Vector2(border, mid_dst_h)), Rect2(0.0, border, border, mid_src_h))
		_blit(texture, Rect2(origin + Vector2(border, border), Vector2(mid_dst_w, mid_dst_h)), Rect2(border, border, mid_src_w, mid_src_h))
		_blit(texture, Rect2(origin + Vector2(rect.size.x - border, border), Vector2(border, mid_dst_h)), Rect2(tex_w - border, border, border, mid_src_h))
		_blit(texture, Rect2(origin + Vector2(0.0, rect.size.y - border), Vector2(border, border)), Rect2(0.0, tex_h - border, border, border))
		_blit(texture, Rect2(origin + Vector2(border, rect.size.y - border), Vector2(mid_dst_w, border)), Rect2(border, tex_h - border, mid_src_w, border))
		_blit(texture, Rect2(origin + Vector2(rect.size.x - border, rect.size.y - border), Vector2(border, border)), Rect2(tex_w - border, tex_h - border, border, border))

	func _blit(texture: Texture2D, dest: Rect2, source: Rect2) -> void:
		if dest.size.x <= 0.0 or dest.size.y <= 0.0 or source.size.x <= 0.0 or source.size.y <= 0.0:
			return
		draw_texture_rect_region(texture, dest, source)

	func _gui_input(event: InputEvent) -> void:
		var button := event as InputEventMouseButton
		if button != null and button.button_index == MOUSE_BUTTON_LEFT:
			if button.pressed:
				var knob := Rect2((size.x - BUTTON) * 0.5, _knob_top(), BUTTON, BUTTON)
				if knob.has_point(button.position):
					_dragging = true
					_drag_offset = button.position.y - knob.position.y
					_stop_repeat()
				elif button.position.y < BUTTON:
					_begin_repeat(-1.0)
				elif button.position.y > size.y - BUTTON:
					_begin_repeat(1.0)
				elif button.position.y < knob.position.y:
					_nudge(-1.0)
				else:
					_nudge(1.0)
			else:
				_dragging = false
				_stop_repeat()
			accept_event()
			return
		if button != null and button.pressed and (button.button_index == MOUSE_BUTTON_WHEEL_UP or button.button_index == MOUSE_BUTTON_WHEEL_DOWN):
			var direction := -1.0 if button.button_index == MOUSE_BUTTON_WHEEL_UP else 1.0
			_nudge(direction * maxf(button.factor, 1.0))
			accept_event()

	func _input(event: InputEvent) -> void:
		var button := event as InputEventMouseButton
		if button != null and button.button_index == MOUSE_BUTTON_LEFT and not button.pressed:
			_dragging = false
			_stop_repeat()
			return
		if _dragging and event is InputEventMouseMotion:
			var span := maxf(size.y - BUTTON * 3.0, 1.0)
			var top := get_local_mouse_position().y - _drag_offset
			var along := clampf((top - BUTTON) / span, 0.0, 1.0)
			_set_scroll(along * _limit())
			get_viewport().set_input_as_handled()

	func _process(delta: float) -> void:
		if _repeat_direction == 0.0:
			set_process(false)
			return
		_repeat_wait -= delta
		if _repeat_wait > 0.0:
			return
		_nudge(_repeat_direction)
		_repeat_wait = 0.05

	func _begin_repeat(direction: float) -> void:
		_repeat_direction = direction
		_repeat_wait = 0.35
		_nudge(direction)
		set_process(true)

	func _stop_repeat() -> void:
		_repeat_direction = 0.0
		set_process(false)


func _apply_bookmark_scrollbar(list: ScrollContainer) -> void:
	var bar := list.get_v_scroll_bar()
	var empty := StyleBoxEmpty.new()
	var styles := PackedStringArray(["scroll", "scroll_focus", "grabber", "grabber_highlight", "grabber_pressed"])
	for style_name in styles:
		bar.add_theme_stylebox_override(style_name, empty)
	bar.custom_minimum_size = Vector2(BookmarkScrollbar.BUTTON, 0.0)
	bar.modulate = Color(1, 1, 1, 0)
	bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	list.vertical_scroll_mode = ScrollContainer.SCROLL_MODE_SHOW_ALWAYS
	var parent := list.get_parent()
	if parent == null:
		return
	var previous := parent.get_node_or_null("bookmark_scrollbar")
	if previous:
		previous.queue_free()
	var overlay := BookmarkScrollbar.new()
	overlay.name = "bookmark_scrollbar"
	overlay.host = list
	overlay.up_texture = _sprite_frame("GFX_scroll_up", 1)
	overlay.down_texture = _sprite_frame("GFX_scroll_down", 1)
	overlay.knob_texture = _sprite_frame("GFX_scroll_drager", 1)
	overlay.track_texture = _sprite_frame("GFX_scroll_track", 1)
	overlay.z_index = 2
	parent.add_child(overlay)
	_sync_bookmark_scrollbar(list, overlay)
	list.resized.connect(func() -> void: _sync_bookmark_scrollbar(list, overlay))
	bar.resized.connect(func() -> void: _sync_bookmark_scrollbar(list, overlay))
	bar.value_changed.connect(func(_value: float) -> void: overlay.queue_redraw())
	bar.changed.connect(overlay.queue_redraw)
	_sync_bookmark_scrollbar.call_deferred(list, overlay)


func _sync_bookmark_scrollbar(list: ScrollContainer, overlay: Control) -> void:
	if list.size.x < 1.0 or list.size.y < 1.0:
		return
	# 欧陆这列右缘在金框内侧，比列表框右缘再往右 16 像素。尺寸不变。
	overlay.position = list.position + Vector2(list.size.x - BookmarkScrollbar.BUTTON + 16.0, 0.0)
	overlay.size = Vector2(BookmarkScrollbar.BUTTON, list.size.y)
	overlay.queue_redraw()


func _period_for(date: String) -> int:
	var parts := date.split(".")
	var stamp := int(parts[0])*10000 + int(parts[1])*100 + int(parts[2])
	var chosen := 0
	for i in _bookmarks.size():
		var entry: Dictionary = _bookmarks[i]
		if int(entry.stamp) > stamp:
			break
		if int(entry.stamp) > int(_bookmarks[chosen].stamp) or bool(entry.get("default",false)):
			chosen = i
	return chosen

=======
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
>>>>>>> Stashed changes

func _select_bookmark(index: int) -> void:
	if index < 0 or index >= _bookmarks.size():
		return
	GameSession.bookmark_index = index
	GameSession.custom_date = false
	if not map_view.selected_country.is_empty():
		map_view.clear_selection()
	_request_date(_bookmarks[index].date)
	_display_period()
	_center_bookmark()


func _display_period() -> void:
	var index := GameSession.bookmark_index
	if index < 0 or index >= _bookmarks.size():
		return
	var entry: Dictionary = _bookmarks[index]
<<<<<<< Updated upstream
	_center_province = 0 if GameSession.custom_date else int(entry.center)
	var description := _find_named(_chrome, "scenario_description") as RichTextLabel
	if description:
		var panel := description.get_parent_control()
		var inset := description.position
		description.size = panel.size - inset * 2.0
		description.scroll_active = true
		description.mouse_filter = Control.MOUSE_FILTER_STOP
		description.text = "" if GameSession.custom_date else str(entry.get("body", ""))
=======
	_view.set_text("scenario_description", "" if GameSession.custom_date else _localise(str(entry.desc)))
	var description := _view.get_control("scenario_description") as RichTextLabel
	if description != null:
>>>>>>> Stashed changes
		description.scroll_to_line(0)
	if not GameSession.scenario_pending():
		GameSession.applied_bookmark = index
		GameSession.applied_custom_date = GameSession.custom_date
	var countries: Dictionary = entry.countries
	if GameSession.custom_date:
		countries = {}
		var landed: Variant = GameSession.preview_landed if GameSession.preview_active else _backend.get_landed_country_tags()
<<<<<<< Updated upstream
		for tag: String in entry.countries:
			if tag in landed:
				countries[tag] = false
	if _shield_row == null or countries != _displayed_shields:
		_displayed_shields = countries
		_show_bookmark_shields(countries)

=======
		for tag in countries.keys():
			if tag not in landed:
				countries.erase(tag)
	if _shield_row != null:
		if countries == _shield_countries:
			return
		_shield_row.free()
	_shield_countries = countries
	_shield_row = CountrySelectPresentation.shields(_view.get_control("bottom"), countries, _flags, map_view, str(_backend.get_game_directory()), _tips.bind_tip, _ui.positions.get("shield_offset", Vector2(70, 0)), _ui.top_level_template("shield"))
>>>>>>> Stashed changes

func _center_bookmark() -> void:
	if map_view._backend == null or GameSession.custom_date:
		return
	var id := _center_province
	if id <= 0 and GameSession.bookmark_index >= 0:
		var tags: Array = _bookmarks[GameSession.bookmark_index].countries.keys()
		if not tags.is_empty():
			var info: Dictionary = _backend.get_country_preview(tags[0])
			id = int(info.get("capital", 0)) if info.get("capital") != null else 0
			if GameSession.preview_active and (id == 0 or _backend.get_province_owner(id) != str(tags[0])):
				id = int(GameSession.preview_landed.get(tags[0],0))
	if id > 0:
		var point := _backend.get_province_position(id)
		if point.x >= 0:
			map_view.camera.position = point
			map_view._update_camera()


func _show_date() -> void:
	var parts := _date.split(".")
	var title := _find_named(_chrome,"year_label") as RichTextLabel
	if title:
		title.text = str(GameSession.assets.localise_eu4("FE_THE_WORLD_1453")).replace("1453",parts[0])
	var year := _find_named(_chrome,"year") as LineEdit
	var label := _find_named(_chrome,"daymonth") as RichTextLabel
	if year:
		year.text = parts[0]
	if label:
		label.text = _english_date(_date).trim_suffix(" " + parts[0])
	var hint := _find_named(_chrome,"select_label") as RichTextLabel
	if hint:
		var text := str(GameSession.assets.localise_eu4("CREATING_THE_WORLD" if GameSession.scenario_pending() else "FE_SELECT_NATION"))
		hint.text = text
	if _start:
		_start.disabled = GameSession.scenario_pending() or _chosen_country.is_empty()
		_start.tooltip_text = "正在读取 %s 的历史…" % _date if GameSession.scenario_pending() else ""

<<<<<<< Updated upstream
=======
func _on_gui_action(eu4_name: String, _properties: Dictionary) -> void:
	if _loading or (_mode_dialog != null and _mode_dialog.visible):
		return
	if eu4_name in DATE_STEPS:
		_step_date(DATE_STEPS[eu4_name])
		return
	match eu4_name:
		"play_button": _open_mode_dialog()
		"back_button": _return_to_menu()
		"option_button":
			var dialog := SETTINGS_SCENE.instantiate()
			add_child(dialog)
			dialog.popup_centered()
		"mapmode_terrain": map_view.set_surface_terrain(true)
		"mapmode_political": map_view.set_surface_terrain(false)
>>>>>>> Stashed changes

func _submit_year(value: String) -> void:
	var bits := _date.split(".")
	if value.is_valid_int() and int(value) != int(bits[0]):
		_custom_date(int(value), int(bits[1]), int(bits[2]))
	else:
		_show_date()


func _step_date(key: String) -> void:
	var parts := _date.split(".")
	var y := int(parts[0])
	var m := int(parts[1])
	var d := int(parts[2])
	var step := 1 if key.contains("up") else -1
	if key.begins_with("year"):
		y += step * int([100,10,1][int(key.right(1))-1])
	elif key.begins_with("month"):
		m += step
	else:
		d += step
		if d < 1:
			m -= 1
			d = MONTH_LENGTHS[posmod(m-1,12)]
		elif d > int(MONTH_LENGTHS[m-1]):
			m += 1
			d = 1
	if m < 1 or m > 12:
		y += -1 if m < 1 else 1
		m = posmod(m-1,12)+1
	_custom_date(y,m,d)


<<<<<<< Updated upstream
func _custom_date(y: int, m: int, d: int) -> void:
	d = mini(d,MONTH_LENGTHS[m-1])
	var stamp := y*10000+m*100+d
	var date := "%d.%d.%d" % [y,m,d]
	if stamp < 14441111:
=======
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
>>>>>>> Stashed changes
		date = "1444.11.11"
	elif stamp > 18210101:
		date = "1821.1.1"
	return date

func _apply_custom_date(date: String) -> void:
	if date == _date:
		_show_date()
		return
	GameSession.bookmark_index = _period_for(date)
	GameSession.custom_date = true
	_request_date(date)
	_display_period()


func _request_date(date: String) -> void:
	_date = date
	GameSession.choose_date(date)
	if GameSession.preview_active and not map_view.selected_country.is_empty():
		_refresh_selection()
	_show_date()


func _scenario_finished(error: String) -> void:
	_date = _backend.get_start_date()
	_preview_cache.clear()
	_chosen_country = ""
	_display_period()
	if not error.is_empty():
		_center_bookmark()
		_show_save_error(error)
	_refresh_selection()
	_show_date()


func _show_bookmark_shields(countries: Dictionary) -> void:
	var bottom := _find_named(_chrome, "bottom") as Control
	if bottom == null:
		return
<<<<<<< Updated upstream
	if _shield_row != null:
		_shield_row.free()
	_shield_row = Control.new()
	_shield_row.name = "BookmarkShields"
	_shield_row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	bottom.add_child(_shield_row)
	if countries.is_empty():
		return
	var glow: Texture2D = _sprite_frame("GFX_shield_thin_glow", 1)
	var glow_template := _gui.find_named("shield_thin_glow", _gui) as Control
	var glow_offset := glow_template.position if glow_template else Vector2(8, -5)
	var spacing := 74.0
	var magnification := 1.22
	var index := 0
	for tag: String in countries:
		var texture := _flag_texture(tag, "GFX_shield_thin")
		if texture == null:
			continue
		var x := index * spacing
		if countries[tag] and glow:
			var light := TextureRect.new()
			light.name = "Glow_" + tag
			light.texture = glow
			light.position = Vector2(x, 0) + glow_offset
			light.mouse_filter = Control.MOUSE_FILTER_IGNORE
			_shield_row.add_child(light)
			var pulse := light.create_tween().set_loops().set_trans(Tween.TRANS_SINE).set_ease(Tween.EASE_IN_OUT)
			pulse.tween_property(light, "self_modulate:a", 0.22, 1.1)
			pulse.tween_property(light, "self_modulate:a", 1.0, 1.1)
		var mark := TextureButton.new()
		mark.name = tag
		mark.texture_normal = texture
		mark.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		mark.focus_mode = Control.FOCUS_NONE
		var hit := BitMap.new()
		hit.create_from_image_alpha(texture.get_image())
		mark.texture_click_mask = hit
		mark.tooltip_text = str(GameSession.assets.localise_eu4(tag))
		mark.position = Vector2(x, 0)
		mark.pressed.connect(map_view.select_country.bind(tag))
		_shield_row.add_child(mark)
		index += 1
		_shield_row.size = Vector2(x + texture.get_width(), texture.get_height())
	_shield_row.scale = Vector2.ONE * magnification
	_shield_row.position = Vector2((bottom.size.x - _shield_row.size.x * magnification) * 0.5, -_shield_row.size.y * magnification - 5.0)


func _fill_dlc_icons() -> void:
	var first := _list_items("enabled_dlc_list_0")
	var second := _list_items("enabled_dlc_list_1")
	if first == null or second == null:
		return
	first.add_theme_constant_override("separation", 2)
	second.add_theme_constant_override("separation", 2)
	var first_list := _find_named(_chrome, "enabled_dlc_list_0") as Control
	var second_list := _find_named(_chrome, "enabled_dlc_list_1") as Control
	if first_list:
		first_list.clip_contents = true
	if second_list:
		second_list.clip_contents = true
	var packs := _read_dlcs()
	var columns: Array[VBoxContainer] = [first, second]
	for index in packs.size():
		var icon := TextureRect.new()
		icon.texture = _sprite_frame(str(packs[index]), 1)
		icon.custom_minimum_size = Vector2(36, 40)
		icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
		columns[index % 2].add_child(icon)


func _list_items(eu4_name: String) -> VBoxContainer:
	var list := _find_named(_chrome, eu4_name)
	if list == null:
		return null
	return list.get_node_or_null("Items") as VBoxContainer


func _read_bookmarks() -> Array:
	var folder := str(_backend.get_game_directory()).path_join("common/bookmarks")
	var names := DirAccess.get_files_at(folder)
	var found: Array = []
	for file_name in names:
		if not str(file_name).ends_with(".txt"):
			continue
		var text := FileAccess.get_file_as_string(folder.path_join(file_name))
		if text.is_empty():
			continue
		var date := _plain_field(text, "date")
		var parts := date.split(".")
		var stamp := 0
		if parts.size() >= 3:
			stamp = int(parts[0]) * 10000 + int(parts[1]) * 100 + int(parts[2])
		var title_key := _quoted_field(text, "name")
		var desc_key := _quoted_field(text, "desc")
		var title := str(GameSession.assets.localise_eu4(title_key))
		if title.is_empty():
			title = title_key
		var body := str(GameSession.assets.localise_eu4(desc_key))
		if body.is_empty():
			body = desc_key
		found.append({
			"title": title,
			"when": _english_date(date),
			"date": "%d.%d.%d" % [int(parts[0]), int(parts[1]), int(parts[2])],
			"center": int(_plain_field(text, "center")),
			"body": body,
			"default": text.contains("default = yes"),
			"countries": _bookmark_countries(text),
			"stamp": stamp,
		})
	found.sort_custom(func(a: Dictionary, b: Dictionary) -> bool: return int(a.get("stamp", 0)) < int(b.get("stamp", 0)))
	return found


func _english_date(date: String) -> String:
	var parts := date.split(".")
	if parts.size() < 3:
		return date
	var months: PackedStringArray = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"]
	var month := int(parts[1])
	var month_name := parts[1]
	if month >= 1 and month <= 12:
		month_name = months[month - 1]
	var localised := str(GameSession.assets.localise_eu4(month_name))
	if not localised.is_empty():
		month_name = localised
	return "%02d %s %s" % [int(parts[2]), month_name, parts[0]]


func _bookmark_countries(text: String) -> Dictionary:
	var countries := {}
	for raw_line in text.split("\n"):
		var fields := raw_line.get_slice("#", 0).split("=", true, 1)
		if fields.size() != 2:
			continue
		var key := fields[0].strip_edges()
		if key in ["country", "easy_country"]:
			var tag := fields[1].strip_edges().trim_prefix('"').trim_suffix('"')
			countries[tag] = key == "easy_country" or countries.get(tag, false)
	return countries


func _quoted_field(text: String, key: String) -> String:
	for raw_line in text.split("\n"):
		var line := raw_line.strip_edges()
		if not line.begins_with(key):
			continue
		var rest := line.substr(key.length()).strip_edges()
		if rest.begins_with("="):
			rest = rest.substr(1).strip_edges()
		var open := rest.find("\"")
		if open < 0:
			return ""
		var close := rest.find("\"", open + 1)
		if close < 0:
			return ""
		return rest.substr(open + 1, close - open - 1)
	return ""


func _plain_field(text: String, key: String) -> String:
	for raw_line in text.split("\n"):
		var line := raw_line.strip_edges()
		if not line.begins_with(key):
			continue
		var rest := line.substr(key.length()).strip_edges()
		if rest.begins_with("="):
			rest = rest.substr(1).strip_edges()
		return rest.get_slice(" ", 0).get_slice("#", 0).strip_edges()
	return ""


func _read_dlcs() -> PackedStringArray:
	var expansions := PackedStringArray([
		"GFX_ConquestofParadise", "GFX_WealthofNations", "GFX_ResPublica", "GFX_ArtofWar",
		"GFX_ElDorado", "GFX_CommonSense", "GFX_TheCossacks", "GFX_MareNostrum", "GFX_RightsofMan",
		"GFX_MandateofHeaven", "GFX_ThirdRome", "GFX_CradleofCivilization", "GFX_RuleBritannia",
		"GFX_Dharma", "GFX_GoldenCentury", "GFX_Emperor", "GFX_Leviathan", "GFX_Origins",
		"GFX_Lions_of_the_north", "GFX_Domination", "GFX_Kingofkings", "GFX_WindsOfChange",
	])
	var known := {}
	for sprite in expansions:
		known[_sprite_key(sprite.trim_prefix("GFX_"))] = sprite
	var folder := str(_backend.get_game_directory()).path_join("dlc")
	var major: Array[String] = []
	var other: Array[String] = []
	for directory in DirAccess.get_directories_at(folder):
		var pack := folder.path_join(directory)
		for file_name in DirAccess.get_files_at(pack):
			if not str(file_name).ends_with(".dlc"):
				continue
			var text := FileAccess.get_file_as_string(pack.path_join(file_name))
			var display := _quoted_field(text, "name")
			var category := _plain_field(text, "category")
			var key := _sprite_key(display)
			if known.has(key):
				major.append(str(known[key]))
			elif category == "music":
				other.append("GFX_music_pack_icon")
			elif category.contains("unit"):
				other.append("GFX_unit_pack_icon")
			else:
				other.append("GFX_content_pack_icon")
	var ordered := PackedStringArray()
	for sprite in expansions:
		if major.has(sprite):
			ordered.append(sprite)
	for sprite in other:
		ordered.append(sprite)
	return ordered


func _sprite_key(text: String) -> String:
	return text.to_lower().replace(" ", "").replace("_", "").replace("-", "").replace("of", "of")


func _sprite_frame(sprite_name: String, frame_number: int) -> Texture2D:
	var assets = ASSETS_SCRIPT.new()
	assets.backend = GameSession.assets
	var full: Texture2D = assets.texture_for(sprite_name)
	if full == null:
		return null
	var info: Dictionary = GameSession.assets.resolve_eu4_sprite(sprite_name)
	var raw: Variant = info.get("frames")
	var frames := 1
	if raw is int or raw is float:
		frames = maxi(int(raw), 1)
	if frames <= 1:
		return full
	var index := clampi(frame_number, 1, frames) - 1
	var frame_width := full.get_width() / frames
	var region := AtlasTexture.new()
	region.atlas = full
	region.region = Rect2(index * frame_width, 0, frame_width, full.get_height())
	return region


func _ui_font(sprite_name: String) -> Font:
	var info: Dictionary = GameSession.assets.resolve_eu4_sprite(sprite_name)
	var fnt_path := str(info.get("absolute_path", ""))
	var page_path := str(info.get("absolute_path_1", ""))
	if fnt_path.is_empty() or page_path.is_empty():
		return null
	var script := preload("res://ui/eu4/eu4_bitmap_font.gd")
	if page_path.to_lower().ends_with(".tga"):
		return script.atlas_font(fnt_path, page_path)
	var assets = ASSETS_SCRIPT.new()
	var texture: Texture2D = assets.texture_from_file(page_path)
	if texture == null:
		return null
	return script.font_from_page(fnt_path, texture.get_image())


func _on_gui_action(eu4_name: String, _properties: Dictionary) -> void:
	if eu4_name in DATE_BUTTONS:
		_step_date(eu4_name)
		return
	match eu4_name:
		"play_button":
			_enter_game()
		"option_button":
			var settings := preload("res://scenes/settings/settings_dialog.tscn").instantiate()
			add_child(settings)
			settings.popup_centered()
		"back_button":
			_return_to_menu()
		"mapmode_terrain":
			map_view.set_surface_terrain(true)
		"mapmode_political":
			map_view.set_surface_terrain(false)


func _attach_flag() -> void:
	var panel := _find_named(_chrome, "singleplayer")
	var shield := _find_named(panel, "player_shield") as Control
	if shield == null:
		return
	_flag = TextureRect.new()
	_flag.set_anchors_preset(Control.PRESET_FULL_RECT)
	_flag.offset_left = 0.0
	_flag.offset_top = 0.0
	_flag.offset_right = 0.0
	_flag.offset_bottom = 0.0
	_flag.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_flag.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_flag.mouse_filter = Control.MOUSE_FILTER_IGNORE
	shield.add_child(_flag)


func _paint_loaded_text(node: Node) -> void:
	if node is RichTextLabel:
		var size: int = node.get_theme_font_size("normal_font_size")
		Eu4Type.paint_rich_text(node, size)
	elif node is LineEdit or node is Button:
		var face := Eu4Type.face_of(node)
		if face != null:
			node.add_theme_font_override("font", face)
	for child in node.get_children():
		_paint_loaded_text(child)


func _find_named(node: Node, eu4_name: String) -> Node:
	if node == _chrome and node != null:
		if not _chrome_nodes.has(eu4_name):
			_chrome_nodes[eu4_name] = _search_named(node, eu4_name)
		return _chrome_nodes[eu4_name]
	return _search_named(node, eu4_name)


func _search_named(node: Node, eu4_name: String) -> Node:
	if node != null and str(node.get_meta("eu4_name", "")) == eu4_name:
		return node
	if node == null:
		return null
	for child in node.get_children():
		var found := _search_named(child, eu4_name)
		if found:
			return found
	return null


func _collect_named(node: Node, eu4_name: String) -> Array[Control]:
	var found: Array[Control] = []
	_collect_into(node, eu4_name, found)
	return found


func _collect_into(node: Node, eu4_name: String, found: Array[Control]) -> void:
	if node is Control and str(node.get_meta("eu4_name", "")) == eu4_name:
		found.append(node)
	if node == null:
		return
	for child in node.get_children():
		_collect_into(child, eu4_name, found)


func _set_texts(labels: Array[Control], text: String) -> void:
	for label in labels:
		if label is RichTextLabel:
			label.text = text

=======
	_view.set_text("year", parts[0])
	_view.set_text("year_label", _localise("FE_THE_WORLD_1453").replace("1453", parts[0]))
	_view.set_text("daymonth", "%s %s" % [MONTH_NAMES[int(parts[1]) - 1], parts[2]])
	for key: String in DATE_STEPS:
		_view.set_disabled(key, _date_after_step(DATE_STEPS[key]) == _date)
	var pending := GameSession.scenario_pending()
	_view.set_text("select_label", _localise("CREATING_THE_WORLD" if pending else "FE_SELECT_NATION"))
	_view.set_disabled("play_button", pending or _chosen_country.is_empty())
	_view.set_tooltip("play_button", "正在读取 %s 的历史…" % _date if pending else "")
>>>>>>> Stashed changes

func _refresh_selection() -> void:
	if _backend == null:
		return
	var tag := map_view.selected_country
	if tag.is_empty():
		_clear_country()
		return
	if tag == _chosen_country and not GameSession.preview_active:
		return
	if GameSession.preview_active:
		_clear_country()
		if tag in GameSession.preview_landed:
<<<<<<< Updated upstream
			_show_panel_flag(tag)
			_set_texts(_nation_labels,str(GameSession.assets.localise_eu4(tag)))
=======
			_view.set_visible("no_player", false)
			_view.set_visible("singleplayer", true)
			_single.set_text("selected_nation_label", _localise(tag))
			_set_flag(tag)
>>>>>>> Stashed changes
		return
	if not _preview_cache.has(tag):
		_preview_cache[tag] = _backend.get_country_preview(tag)
	var info: Dictionary = _preview_cache[tag]
	if info.is_empty():
		_clear_country()
		return
	_show_panel_flag(tag)
	_set_texts(_nation_labels, str(info.name))
	var provinces := str(GameSession.assets.localise_eu4("PROVINCES"))
	if provinces.is_empty():
		provinces = "PROVINCES"
	_set_texts(_detail_labels, "%s %d" % [provinces, int(info.province_count)])
	if int(info.province_count) == 0:
		_clear_country_stats()
		_chosen_country = ""
		_show_country_panel(false)
		_hide_religion_icons()
		_clear_tech_government()
		_clear_diplomacy()
		_clear_opening_figures()
		_clear_national_ideas()
		if _start:
			_start.disabled = true
		var empty := str(GameSession.assets.localise_eu4("FE_NO_COUNTRY_SELECTED"))
		_set_texts(_nation_labels, empty if not empty.is_empty() else "FE_NO_COUNTRY_SELECTED")
		_set_texts(_detail_labels, "")
		return
	_chosen_country = tag
<<<<<<< Updated upstream
	_fill_country_stats(info)
	_apply_religion_icons(info)
	_apply_tech_government(info)
	_fill_diplomacy(info)
	_fill_opening_figures(info)
	_fill_national_ideas(info)
	_show_country_panel(true)
	if _start:
		_start.disabled = GameSession.scenario_pending()
=======
	_view.set_visible("no_player", false)
	_view.set_visible("singleplayer", true)
	_view.set_disabled("play_button", GameSession.scenario_pending())
	_single.set_text("selected_nation_label", str(info.get("name", tag)))
	_set_first_text(["selected_fog", "selected_nation_subtitle"], CountrySelectPresentation.summary(info, _localise))
	_set_first_text(["selected_country_stats", "country_stats"], CountrySelectPresentation.stats(info, _localise))
	_set_first_text(["selected_country_ideas", "national_ideas"], CountrySelectPresentation.ideas(info, _localise))
	_set_flag(tag)
	CountrySelectPresentation.diplomacy(_single, info.get("diplomacy", []), _flags, str(_backend.get_game_directory()), _tips.bind_tip)
	CountrySelectPresentation.figures(_single, info, _tips.bind_tip)
	CountrySelectPresentation.national_ideas(_single, info, str(_backend.get_game_directory()), _tips.bind_tip)
>>>>>>> Stashed changes


func _fill_national_ideas(info: Dictionary) -> void:
	_set_box("national_ideagroup_name", _text_field(info, "idea_group"))
	var paths := _idea_paths(info)
	var tips: Variant = info.get("national_idea_tips", null)
	var tip_list: Array = tips if tips is Array else []
	_set_box("ideas_value", str(paths.size()) if paths.size() > 0 else "")
	var empty := _sprite_frame("GFX_idea_empty", 1)
	for index in 7:
		var slot := _find_named(_chrome, "national_idea%d" % [index + 1]) as TextureRect
		if slot == null:
			continue
		if index < paths.size():
			var texture := _idea_texture(paths[index])
			if texture != null:
				slot.texture = texture
			elif empty != null:
				slot.texture = empty
		elif empty != null:
			slot.texture = empty
		_set_idea_tip(slot, tip_list[index] if index < tip_list.size() else null)


func _set_idea_tip(slot: TextureRect, tip: Variant) -> void:
	var title := ""
	var body := ""
	var effects := ""
	if tip is Dictionary:
		title = str(tip.get("name", ""))
		body = str(tip.get("desc", ""))
		effects = str(tip.get("effects", ""))
		if body == "<null>":
			body = ""
		if effects == "<null>":
			effects = ""
	if title.is_empty():
		slot.set_meta("idea_tip_title", "")
		slot.set_meta("idea_tip_body", "")
		slot.set_meta("idea_tip_effects", "")
		slot.tooltip_text = ""
		slot.mouse_filter = Control.MOUSE_FILTER_IGNORE
		return
<<<<<<< Updated upstream
	slot.set_meta("idea_tip_title", title)
	slot.set_meta("idea_tip_body", body)
	slot.set_meta("idea_tip_effects", effects)
	slot.tooltip_text = ""
	slot.mouse_filter = Control.MOUSE_FILTER_STOP
	if not slot.has_meta("idea_tip_bound"):
		slot.mouse_entered.connect(_show_idea_tip.bind(slot))
		slot.mouse_exited.connect(_hide_idea_tip)
		slot.set_meta("idea_tip_bound", true)


func _show_idea_tip(slot: Control) -> void:
	var title := str(slot.get_meta("idea_tip_title", ""))
	var effects := str(slot.get_meta("idea_tip_effects", ""))
	var body := str(slot.get_meta("idea_tip_body", ""))
	if title.is_empty():
		_hide_idea_tip()
		return
	var text := title
	if not effects.is_empty():
		text += "\n" + effects
	if not body.is_empty():
		text += "\n" + body
	var tip := _idea_tip_panel()
	var label := tip.get_node("Text") as RichTextLabel
	label.text = text
	var face := _ui_font("vic_18")
	var font_size := 18
	if face:
		font_size = int(face.get_meta("eu4_face", 18))
		label.add_theme_font_override("normal_font", face)
		label.add_theme_font_size_override("normal_font_size", font_size)
	# core.gui 的 ToolTip：宽最多 400，边 18。frontend 的 tooltip_offset_small 是 (21, 24)。
	var text_width := 364.0
	var measured := Vector2(text_width, float(font_size))
	if face:
		measured = face.get_multiline_string_size(label.text, HORIZONTAL_ALIGNMENT_LEFT, text_width, font_size)
	var content_w := clampf(measured.x, 32.0, text_width)
	var content_h := maxf(measured.y, float(font_size))
	label.position = Vector2(18, 18)
	label.size = Vector2(content_w, content_h)
	tip.size = Vector2(content_w + 36.0, content_h + 36.0)
	var mouse := get_global_mouse_position()
	var pos := mouse + Vector2(21, 24)
	var view := get_viewport_rect().size
	if pos.x + tip.size.x > view.x:
		pos.x = maxf(0.0, mouse.x - tip.size.x - 21.0)
	if pos.y + tip.size.y > view.y:
		pos.y = maxf(0.0, mouse.y - tip.size.y - 24.0)
	tip.position = pos
	tip.show()


func _hide_idea_tip() -> void:
	if _idea_tip:
		_idea_tip.hide()


func _idea_tip_panel() -> Control:
	if _idea_tip:
		return _idea_tip
	var tip := Control.new()
	tip.name = "IdeaToolTip"
	tip.mouse_filter = Control.MOUSE_FILTER_IGNORE
	tip.z_index = 100
	tip.hide()
	var patch := NinePatchRect.new()
	patch.set_anchors_preset(Control.PRESET_FULL_RECT)
	patch.mouse_filter = Control.MOUSE_FILTER_IGNORE
	patch.patch_margin_left = 18
	patch.patch_margin_top = 18
	patch.patch_margin_right = 18
	patch.patch_margin_bottom = 18
	var path := str(_backend.get_game_directory()).path_join("gfx/interface/tiles_dialog.dds")
	var assets = ASSETS_SCRIPT.new()
	patch.texture = assets.texture_from_file(path)
	tip.add_child(patch)
	var label := RichTextLabel.new()
	label.name = "Text"
	label.bbcode_enabled = false
	label.scroll_active = false
	label.fit_content = false
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	tip.add_child(label)
	add_child(tip)
	_idea_tip = tip
	return tip


func _idea_paths(info: Dictionary) -> PackedStringArray:
	var paths := PackedStringArray()
	var icons: Variant = info.get("national_idea_icons", null)
	if icons is PackedStringArray:
		return icons
	if icons is Array:
		for item in icons:
			paths.append(str(item))
	return paths


func _clear_national_ideas() -> void:
	_set_box("national_ideagroup_name", "")
	_set_box("ideas_value", "")
	var empty := _sprite_frame("GFX_idea_empty", 1)
	if empty == null:
		return
	for index in 7:
		var slot := _find_named(_chrome, "national_idea%d" % [index + 1]) as TextureRect
		if slot:
			slot.texture = empty
			slot.tooltip_text = ""
			slot.set_meta("idea_tip_title", "")
			slot.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_hide_idea_tip()


func _idea_texture(relative: String) -> Texture2D:
	if _backend == null or relative.is_empty():
		return null
	var path := str(_backend.get_game_directory()).path_join(relative)
	var assets = ASSETS_SCRIPT.new()
	return assets.texture_from_file(path)


func _apply_tech_government(info: Dictionary) -> void:
	var frame := int(info.get("tech_group_icon", 0))
	if frame < 1:
		frame = 1
	_paint_icon_frame("techgroup_icon", "GFX_tech_group_strip", frame)
	_bind_named_tip("techgroup_icon", _text_field(info, "tech_group_name"))
	_set_box("selected_nation_status_label", _text_field(info, "government_name"))


func _clear_tech_government() -> void:
	_paint_icon_frame("techgroup_icon", "GFX_tech_group_strip", 1)
	_bind_named_tip("techgroup_icon", "")
	_set_box("selected_nation_status_label", "")
	_hide_idea_tip()


func _paint_icon_frame(eu4_name: String, sprite_name: String, frame: int) -> void:
	var icon := _find_named(_chrome, eu4_name) as TextureRect
	if icon == null:
		return
	var texture := _sprite_frame(sprite_name, frame)
	if texture == null:
		return
	icon.texture = texture
	icon.visible = true


func _bind_named_tip(eu4_name: String, title: String) -> void:
	var slot := _find_named(_chrome, eu4_name) as TextureRect
	if slot == null:
		return
	slot.tooltip_text = ""
	if title.is_empty():
		slot.set_meta("idea_tip_title", "")
		slot.set_meta("idea_tip_body", "")
		slot.set_meta("idea_tip_effects", "")
		return
	slot.set_meta("idea_tip_title", title)
	slot.set_meta("idea_tip_body", "")
	slot.set_meta("idea_tip_effects", "")
	slot.mouse_filter = Control.MOUSE_FILTER_STOP
	if not slot.has_meta("idea_tip_bound"):
		slot.mouse_entered.connect(_show_idea_tip.bind(slot))
		slot.mouse_exited.connect(_hide_idea_tip)
		slot.set_meta("idea_tip_bound", true)


func _fill_diplomacy(info: Dictionary) -> void:
	var items := _list_items("diplomatic_listbox")
	if items == null:
		return
	_clear_list(items)
	var lines: Variant = info.get("diplomacy", [])
	if not lines is Array:
		return
	items.add_theme_constant_override("separation", 1)
	var document := _diplomacy_item_document()
	var groups := {}
	for entry: Dictionary in lines:
		var key := str(entry.icon) + ":" + str(entry.relation)
		if not groups.has(key):
			groups[key] = []
		groups[key].append(entry)
	for group: Array in groups.values():
		var row := _diplomacy_row(document, group)
		if row:
			items.add_child(row)
	var list := _find_named(_chrome, "diplomatic_listbox") as ScrollContainer
	if list:
		list.clip_contents = true
		_apply_diplomacy_scrollbar(list)


class DiplomacyBar extends BookmarkScrollbar:
	var image: Image

	func _draw() -> void:
		if image == null:
			return
		for y in image.get_height():
			for x in image.get_width():
				var color := image.get_pixel(x, y)
				if color.a < 0.75:
					continue
				draw_rect(Rect2(x, y, 1, 1), Color(color.r, color.g, color.b, 1.0), true)


func _sprite_image(sprite_name: String) -> Image:
	var texture := _sprite_frame(sprite_name, 1)
	if texture == null:
		return null
	var image := texture.get_image()
	if image == null or image.is_empty():
		return null
	return image


func _bake_diplomacy_scrollbar(list: ScrollContainer, height: int) -> Image:
	var image := Image.create(int(BookmarkScrollbar.BUTTON), height, false, Image.FORMAT_RGBA8)
	image.fill(Color(0, 0, 0, 0))
	var track := _sprite_image("GFX_scroll_track")
	var border := int(BookmarkScrollbar.TRACK_BORDER)
	var track_left := int((BookmarkScrollbar.BUTTON - BookmarkScrollbar.TRACK_WIDTH) * 0.5)
	var track_top := int(BookmarkScrollbar.END_INSET)
	var track_height := height - int(BookmarkScrollbar.END_INSET * 2.0)
	if track != null and track_height > border * 2:
		var mid := track.get_region(Rect2i(0, border, track.get_width(), track.get_height() - border * 2))
		mid.resize(int(BookmarkScrollbar.TRACK_WIDTH), track_height - border * 2, Image.INTERPOLATE_NEAREST)
		image.blend_rect(track, Rect2i(0, 0, track.get_width(), border), Vector2i(track_left, track_top))
		image.blend_rect(mid, Rect2i(0, 0, mid.get_width(), mid.get_height()), Vector2i(track_left, track_top + border))
		image.blend_rect(track, Rect2i(0, track.get_height() - border, track.get_width(), border), Vector2i(track_left, track_top + track_height - border))
	var up := _sprite_image("GFX_scroll_up")
	if up != null:
		image.blend_rect(up, Rect2i(0, 0, up.get_width(), up.get_height()), Vector2i(0, 0))
	var down := _sprite_image("GFX_scroll_down")
	if down != null:
		image.blend_rect(down, Rect2i(0, 0, down.get_width(), down.get_height()), Vector2i(0, height - down.get_height()))
	var knob := _sprite_image("GFX_scroll_drager")
	if knob != null:
		var bar := list.get_v_scroll_bar()
		var limit := maxf(bar.max_value - bar.page, 0.0)
		var span := maxf(float(height) - BookmarkScrollbar.BUTTON * 3.0, 0.0)
		var along := 0.0 if limit <= 0.0 else clampf(list.scroll_vertical / limit, 0.0, 1.0)
		var knob_y := int(BookmarkScrollbar.BUTTON + span * along)
		image.blend_rect(knob, Rect2i(0, 0, knob.get_width(), knob.get_height()), Vector2i(0, knob_y))
	return image


func _apply_diplomacy_scrollbar(list: ScrollContainer) -> void:
	var bar := list.get_v_scroll_bar()
	var empty := StyleBoxEmpty.new()
	var styles := PackedStringArray(["scroll", "scroll_focus", "grabber", "grabber_highlight", "grabber_pressed"])
	for style_name in styles:
		bar.add_theme_stylebox_override(style_name, empty)
	bar.custom_minimum_size = Vector2(BookmarkScrollbar.BUTTON, 0.0)
	bar.modulate = Color(1, 1, 1, 0)
	bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	list.vertical_scroll_mode = ScrollContainer.SCROLL_MODE_AUTO
	list.clip_contents = true
	if _diplomacy_bar == null:
		_diplomacy_bar = DiplomacyBar.new()
		_diplomacy_bar.name = "diplomacy_scrollbar"
		_diplomacy_bar.host = list
		_diplomacy_bar.mouse_filter = Control.MOUSE_FILTER_STOP
		_diplomacy_bar.z_index = 50
		list.get_parent().add_child(_diplomacy_bar)
		list.item_rect_changed.connect(_sync_diplomacy_scrollbar.bind(list))
		bar.value_changed.connect(func(_value: float) -> void: _sync_diplomacy_scrollbar(list))
		bar.changed.connect(_sync_diplomacy_scrollbar.bind(list))
	_sync_diplomacy_scrollbar(list)


func _sync_diplomacy_scrollbar(list: ScrollContainer) -> void:
	_diplomacy_bar.position = list.position + Vector2(list.size.x - BookmarkScrollbar.BUTTON, 0)
	_diplomacy_bar.size = Vector2(BookmarkScrollbar.BUTTON, list.size.y)
	var bar := list.get_v_scroll_bar()
	_diplomacy_bar.visible = bar.max_value > bar.page + 0.5
	if _diplomacy_bar.visible and list.size.y > 0:
		_diplomacy_bar.image = _bake_diplomacy_scrollbar(list, int(list.size.y))
		_diplomacy_bar.queue_redraw()


func _diplomacy_item_document() -> Dictionary:
	if not _dip_document.is_empty():
		return _dip_document
	if _backend == null:
		return {}
	var loaded: Dictionary = GameSession.assets.load_eu4_ui_document(str(_backend.get_game_directory()), "interface/countrydiplomacyview.gui")
	if loaded.get("ok", false) != true:
		return {}
	var parsed: Variant = JSON.parse_string(str(loaded.get("json", "")))
	_dip_document = parsed if parsed is Dictionary else {}
	return _dip_document


func _diplomacy_row(document: Dictionary, group: Array) -> Control:
	var entry: Dictionary = group[0]
	if document.is_empty():
		return null
	var assets = ASSETS_SCRIPT.new()
	assets.backend = GameSession.assets
	var builder = preload("res://ui/eu4/eu4_ui_builder.gd").new()
	builder.assets = assets
	builder.plain_windows = true
	var host := Control.new()
	var created: Array = builder.build_named(document, "countrydiplomacyview_diplistitem", host)
	if created.is_empty() or not created[0] is Control:
		host.free()
		return null
	var row := created[0] as Control
	host.remove_child(row)
	host.free()
	row.custom_minimum_size = Vector2(200, 38)
	row.mouse_filter = Control.MOUSE_FILTER_STOP
	var icon := _find_in(row, "icon") as TextureRect
	if icon:
		var texture := _sprite_or_dds(str(entry.get("icon", "")))
		if texture:
			icon.texture = texture
		icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var box := _find_in(row, "box") as Control
	if box:
		box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var text := _find_in(row, "infotext") as Control
	if text:
		text.hide()
	if box:
		var step := minf(17.0, (row.custom_minimum_size.x - box.position.x - 36.0) / maxi(group.size() - 1, 1))
		for index in group.size():
			var member: Dictionary = group[index]
			var shield := TextureRect.new()
			shield.texture = _flag_texture(str(member.tag), "GFX_shield_small")
			shield.position = Vector2(index * step, 3.0)
			shield.mouse_filter = Control.MOUSE_FILTER_STOP
			shield.set_meta("idea_tip_title", str(member.name))
			shield.set_meta("idea_tip_body", str(member.relation))
			# 只改变绘制层级；相邻盾牌原有的窄命中区不移动。
			shield.mouse_entered.connect(func():
				shield.z_index = 1
				_show_idea_tip(shield))
			shield.mouse_exited.connect(func():
				shield.z_index = 0
				_hide_idea_tip())
			box.add_child(shield)
	if icon:
		icon.mouse_filter = Control.MOUSE_FILTER_STOP
		icon.set_meta("idea_tip_title", str(entry.relation))
		var members := PackedStringArray()
		for member: Dictionary in group:
			members.append(str(member.name))
		icon.set_meta("idea_tip_body", ", ".join(members))
		icon.mouse_entered.connect(_show_idea_tip.bind(icon))
		icon.mouse_exited.connect(_hide_idea_tip)
	return row


func _sprite_or_dds(sprite_name: String) -> Texture2D:
	if sprite_name.is_empty() or _backend == null:
		return null
	var assets = ASSETS_SCRIPT.new()
	assets.backend = GameSession.assets
	var texture := assets.texture_for(sprite_name)
	if texture:
		return texture
	var info: Dictionary = GameSession.assets.resolve_eu4_sprite(sprite_name)
	var path := str(info.get("absolute_path", ""))
	if path.to_lower().ends_with(".tga"):
		return assets.texture_from_file(path.substr(0, path.length() - 4) + ".dds")
	return null


func _find_in(node: Node, eu4_name: String) -> Node:
	if node != null and str(node.get_meta("eu4_name", "")) == eu4_name:
		return node
	if node == null:
		return null
	for child in node.get_children():
		var found := _find_in(child, eu4_name)
		if found:
			return found
	return null


func _clear_diplomacy() -> void:
	if _diplomacy_bar:
		_diplomacy_bar.hide()
	var items := _list_items("diplomatic_listbox")
	if items == null:
		return
	_clear_list(items)


func _clear_list(items: VBoxContainer) -> void:
	for child in items.get_children():
		items.remove_child(child)
		child.free()


func _fill_country_stats(info: Dictionary) -> void:
	_set_box("provinces_value", str(int(info.province_count)))
	_set_box("economy_value", _number_field(info, "development"))
	_set_box("fort_value", _number_field(info, "fort_level"))


func _clear_country_stats() -> void:
	for eu4_name in ["provinces_value", "economy_value", "fort_value"]:
		_set_box(eu4_name, "")


func _fill_opening_figures(info: Dictionary) -> void:
	_set_box("admtech_value", _number_field(info, "adm_tech"))
	_set_box("diptech_value", _number_field(info, "dip_tech"))
	_set_box("miltech_value", _number_field(info, "mil_tech"))
	_set_box("selected_ruler", _text_field(info, "ruler_name"))
	_set_box("ruler_adm_value", _number_field(info, "ruler_adm"))
	_set_box("ruler_dip_value", _number_field(info, "ruler_dip"))
	_set_box("ruler_mil_value", _number_field(info, "ruler_mil"))


func _clear_opening_figures() -> void:
	for eu4_name in ["admtech_value", "diptech_value", "miltech_value", "selected_ruler", "ruler_adm_value", "ruler_dip_value", "ruler_mil_value"]:
		_set_box(eu4_name, "")


func _set_box(eu4_name: String, text: String) -> void:
	var node := _find_named(_chrome, eu4_name)
	if node is RichTextLabel:
		node.text = text


func _number_field(info: Dictionary, key: String) -> String:
	var value: Variant = info.get(key, null)
	if value == null:
		return ""
	return str(int(value))


func _text_field(info: Dictionary, key: String) -> String:
	var value: Variant = info.get(key, null)
	if value == null:
		return ""
	return str(value)


func _apply_religion_icons(info: Dictionary) -> void:
	_paint_religion_icon("religion_icon", int(info.get("religion_icon", 0)))
	var secondary_name := str(info.get("secondary_religion", ""))
	var secondary_frame := int(info.get("secondary_religion_icon", 0))
	if secondary_name.is_empty() or secondary_frame < 1:
		var secondary := _find_named(_chrome, "secondary_religion_icon") as TextureRect
		if secondary:
			secondary.visible = false
		return
	_paint_religion_icon("secondary_religion_icon", secondary_frame)


func _paint_religion_icon(eu4_name: String, frame: int) -> void:
	var icon := _find_named(_chrome, eu4_name) as TextureRect
	if icon == null:
		return
	if frame < 1:
		icon.visible = false
		return
	var texture := _sprite_frame("GFX_icon_religion", frame)
	if texture == null:
		icon.visible = false
		return
	icon.texture = texture
	icon.visible = true


func _hide_religion_icons() -> void:
	if _chrome == null:
		return
	for eu4_name in ["religion_icon", "secondary_religion_icon"]:
		var icon := _find_named(_chrome, eu4_name) as TextureRect
		if icon:
			icon.visible = false


func _show_country_panel(selected: bool) -> void:
	if _gui == null:
		return
	_gui.set_named_visible("no_player", not selected)
	_gui.set_named_visible("singleplayer", selected)


func _show_panel_flag(tag: String) -> void:
	if _flag == null:
		return
	# 右栏这面旗用 gfx/flags/<标签>.tga，再按 player_shield 的薄盾框裁。底部书签盾徽不走这里。
	var texture := _flag_texture(tag)
	_flag.texture = texture
	_flag.visible = texture != null
	var shield := _flag.get_parent() as Control
	if shield == null or texture == null:
		return
	if shield.size.x < texture.get_width() or shield.size.y < texture.get_height():
		shield.offset_right = shield.offset_left + texture.get_width()
		shield.offset_bottom = shield.offset_top + texture.get_height()


func _flag_texture(tag: String, shield_sprite: String = "GFX_shield_thin") -> Texture2D:
	var key := tag + ":" + shield_sprite
	if _flag_cache.has(key):
		return _flag_cache[key]
	var directory := str(_backend.get_game_directory())
	var path := directory.path_join("gfx/flags").path_join(tag + ".tga")
	if not FileAccess.file_exists(path):
		return null
	var image := Image.new()
	if image.load(path) != OK:
		return null
	# 旗面是不透明布纹；16 位 RLE TGA 的属性位不是旗面的透明遮罩。
	image.convert(Image.FORMAT_RGB8)
	_flag_cache[key] = _compose_shield(image, shield_sprite)
	return _flag_cache[key]


func _compose_shield(flag: Image, shield_sprite: String = "GFX_shield_thin") -> Texture2D:
	var mask: Image
	var overlay: Image
	if not _shield_layers.has(shield_sprite):
		var info: Dictionary = GameSession.assets.resolve_eu4_sprite(shield_sprite)
		var assets = ASSETS_SCRIPT.new()
		for key in ["absolute_path", "absolute_path_1", "absolute_path_2", "absolute_path_3"]:
			var texture_path := str(info.get(key, ""))
			if texture_path.is_empty():
				continue
			var loaded := _load_interface_image(assets, texture_path)
			if loaded == null:
				continue
			var file_name := texture_path.get_file().to_lower()
			if file_name.contains("mask"):
				mask = loaded
			elif file_name.contains("overlay") or file_name.contains("frame"):
				overlay = loaded
		_shield_layers[shield_sprite] = [mask,overlay]
	else:
		mask = _shield_layers[shield_sprite][0]
		overlay = _shield_layers[shield_sprite][1]
	if mask == null:
		return ImageTexture.create_from_image(flag)
	# 旗帜只铺在遮罩上，用遮罩 alpha 裁成盾形。框保持自己的像素尺寸，居中盖住旗帜，不放大去包住溢出。
	var canvas_w := mask.get_width()
	var canvas_h := mask.get_height()
	var origin := Vector2i.ZERO
	if overlay != null:
		canvas_w = overlay.get_width()
		canvas_h = overlay.get_height()
		origin = Vector2i((canvas_w - mask.get_width()) / 2, (canvas_h - mask.get_height()) / 2)
	var source := flag.duplicate()
	source.resize(mask.get_width(), mask.get_height(), Image.INTERPOLATE_NEAREST)
	var image := Image.create(canvas_w, canvas_h, false, Image.FORMAT_RGBA8)
	image.fill(Color(0, 0, 0, 0))
	source.convert(Image.FORMAT_RGBA8)
	image.blit_rect_mask(source, mask, Rect2i(Vector2i.ZERO,mask.get_size()),origin)
	if overlay != null:
		image.blend_rect(overlay, Rect2i(0, 0, overlay.get_width(), overlay.get_height()), Vector2i.ZERO)
	return ImageTexture.create_from_image(image)


func _load_interface_image(assets, path: String) -> Image:
	var texture: Texture2D = assets.texture_from_file(path)
	if texture == null:
		return null
	return texture.get_image()

=======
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
>>>>>>> Stashed changes

	if shield.texture != null:
		host.custom_minimum_size = shield.texture.get_size()

func _clear_country() -> void:
	_chosen_country = ""
<<<<<<< Updated upstream
	_show_country_panel(false)
	_hide_religion_icons()
	_clear_tech_government()
	_clear_diplomacy()
	_clear_opening_figures()
	_clear_national_ideas()
	_clear_country_stats()
	if _start:
		_start.disabled = true
	if _flag:
		_flag.texture = null
	var empty := str(GameSession.assets.localise_eu4("FE_NO_COUNTRY_SELECTED")) if _backend else ""
	_set_texts(_nation_labels, empty)
	_set_texts(_detail_labels, "")


func _enter_game() -> void:
	if _backend == null or _backend != GameSession.backend or _chosen_country.is_empty():
		return
	var error: String = GameSession.start_game(_chosen_country)
	if not error.is_empty():
=======
	if _view == null:
		return
	_view.set_visible("no_player", true)
	_view.set_visible("singleplayer", false)
	_view.set_disabled("play_button", true)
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
		_tab_group.get_buttons()[0].button_pressed = true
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

func _overlay(source: String, window: String) -> UiRuntime:
	var overlay := UI_RUNTIME.new()
	overlay.responsive = true
	add_child(overlay)
	if not overlay.open(GameSession.game_directory, source, GameSession.assets):
		overlay.queue_free()
		_show_save_error("无法读取 " + source)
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
	dialog.set_text("achievement_status_textbox", status.replace("§R", "[color=#b53d3d]").replace("§Y", "[color=#dbcb47]").replace("§!", "[/color]"))
	_view.set_visible("ironman_icon", ironman)
	_view.set_visible("ironman_label", ironman)

func _input(event: InputEvent) -> void:
	if _loading or _mode_dialog == null or not _mode_dialog.visible:
		return
	if event is InputEventKey and event.pressed and not event.echo:
		var key: Key = event.keycode
		if key in [KEY_ESCAPE, KEY_ENTER, KEY_KP_ENTER]:
			get_viewport().set_input_as_handled()
			var button := _mode_dialog.view.get_control("cancel_button" if key == KEY_ESCAPE else "start_button") as BaseButton
			button.pressed.emit()

func _lock_lobby(locked: bool) -> void:
	_ui.process_mode = PROCESS_MODE_DISABLED if locked else PROCESS_MODE_INHERIT
	_ui.focus_behavior_recursive = Control.FOCUS_BEHAVIOR_DISABLED if locked else Control.FOCUS_BEHAVIOR_INHERITED
	map_view.process_mode = _ui.process_mode
	if locked:
		_tips.hide()

func _close_mode_dialog() -> void:
	_mode_dialog.hide()
	_lock_lobby(false)
	(_view.get_control("play_button") as Button).grab_focus()

func _enter_game() -> void:
	if _loading or _backend == null or _chosen_country.is_empty() or GameSession.scenario_pending():
		return
	_load_banner = _overlay("interface/load_screen.gui", "status")
	if _load_banner == null:
		return
	_loading = true
	_load_banner.view.set_text("text", _localise("LOAD_INIT"))
	_fit_lobby()
	if _mode_dialog != null:
		_mode_dialog.hide()
	_lock_lobby(true)
	_ui.hide()
	# 先显示地图和横幅，再做开局初始化。保留这一帧直到新场景完成首次绘制。
	var headless := DisplayServer.get_name() == "headless"
	await get_tree().process_frame
	if not headless:
		await RenderingServer.frame_post_draw
	var scene := load(GAME_SCENE) as PackedScene
	var error := GameSession.start_game(_chosen_country) if scene != null else "无法读取 " + GAME_SCENE
	if not error.is_empty():
		_load_banner.queue_free()
		_load_banner = null
		_loading = false
		_ui.show()
		_lock_lobby(false)
		_show_save_error(error)
>>>>>>> Stashed changes
		return
	GameSession.map_projection = MapMode.ViewType.FLAT
	GameSession.reveal_game_after_draw(scene)


func _return_to_menu() -> void:
	get_tree().change_scene_to_file(MAIN_MENU)
