# SPDX-License-Identifier: GPL-3.0-only
extends Control

# 局内欧陆菜单。安装目录和扫描留在启动器。画面从已配置的欧陆目录读取，不把贴图放进仓库。
const COUNTRY_SELECT := "res://scenes/country_select/country_select.tscn"
const LOAD_SCENE := preload("res://scenes/launcher/opening_load.tscn")
const SETTINGS_SCENE := preload("res://scenes/settings/settings_dialog.tscn")
const GUI_FILE := preload("res://ui/eu4/eu4_gui_file.gd")
const MAP_SCENE := preload("res://scenes/map/province_map_view.tscn")
const EUROPE := Vector2(2958.0, 529.0)
const START_SPAN := 677.0
const END_SPAN := 762.0
const ENTRY_HOLD := 0.55
const ENTRY_TRAVEL := 1.65
const PANEL_TRAVEL := 74.0
const ACTIVE_BUTTONS := ["single_player_button", "settings_button", "exit_button"]

@onready var host: Control = %Host
@onready var status_label: Label = %Status

var _loading := false
var _layout: Control
var _map_view: ProvinceMapView
var _gui
var _moving: Array[Control] = []
var _offsets: Array[float] = []
var _entry := 0.0
<<<<<<< Updated upstream
var _click := AudioStreamPlayer.new()
=======
>>>>>>> Stashed changes


func _ready() -> void:
	AppSettings.apply_game_window()
	if GameSession.has_game() and not GameSession.is_started():
		GameSession.reset_frontend_scenario()
	_show_menu_map()
	_dress_from_eu4()
	resized.connect(_fit_menu)
	_fit_menu()
	_set_entry(0.0)
	var reveal := create_tween()
	reveal.tween_interval(ENTRY_HOLD)
	reveal.tween_method(_set_entry, 0.0, 1.0, ENTRY_TRAVEL)


func _start_game() -> void:
	if _loading:
		return
	if GameSession.has_game() and not GameSession.is_started():
		get_tree().change_scene_to_file(COUNTRY_SELECT)
		return
	var directory := GameSession.game_directory.strip_edges()
	if directory.is_empty():
		directory = AppSettings.eu4_directory.strip_edges()
	if directory.is_empty():
		_show_error("请先在启动器选择安装目录。")
		return
	_loading = true
	_set_menu_buttons_disabled(true)
	status_label.hide()
	var loader := LOAD_SCENE.instantiate()
	add_child(loader)
	var error: String = await loader.run(directory)
	if not is_inside_tree():
		return
	loader.queue_free()
	_loading = false
	_set_menu_buttons_disabled(false)
	if not error.is_empty():
		_show_error(error)
		return
	get_tree().change_scene_to_file(COUNTRY_SELECT)


func _open_settings() -> void:
	var dialog := SETTINGS_SCENE.instantiate()
	add_child(dialog)
	dialog.popup_centered()


func _show_error(message: String) -> void:
	status_label.text = message
	status_label.modulate = Color(1.0, 0.55, 0.48)
	status_label.show()


func _dress_from_eu4() -> void:
	for child in host.get_children():
		child.queue_free()
	_layout = null
	var directory := GameSession.game_directory.strip_edges()
	if directory.is_empty():
		directory = AppSettings.eu4_directory.strip_edges()
	if directory.is_empty() or not DirAccess.dir_exists_absolute(directory):
		return
	var gui = GUI_FILE.new()
	host.add_child(gui)
	if not gui.open(directory, "interface/frontend.gui", GameSession.assets, true):
		return
	gui.show_window("mainmenu")
	# 没有新内容时整张卡片不画。主菜单该显示的底栏和社交按钮留在文件坐标上。
	gui.set_named_visible("new_content", false)
	_gui = gui
	_layout = gui.focus as Control
	if _layout == null:
		return
	for panel_name in ["mainmenu_panel_bottom", "PersistentSocialButtons"]:
		var panel := gui.find_named(panel_name) as Control
		if panel:
			_moving.append(panel)
			_offsets.append(panel.offset_top)
<<<<<<< Updated upstream
	_fill_social(gui)
	var version := gui.find_named("version_label") as RichTextLabel
	var settings := directory.path_join("launcher-settings.json")
	if version != null and FileAccess.file_exists(settings):
		var info: Variant = JSON.parse_string(FileAccess.get_file_as_string(settings))
		if info is Dictionary and info.has("rawVersion"):
			version.text = "EU4 " + str(info.rawVersion)
	var empty := gui.find_named("continue_container") as Control
	if empty:
		for child in empty.get_children():
			if child is RichTextLabel and child.get_meta("eu4_name", "") == "text":
				child.text = str(GameSession.assets.localise_eu4("FE_CONTINUE"))
				if child.text.is_empty() or child.text == "FE_CONTINUE":
					child.text = "Continue"
				child.modulate = Color(0.63, 0.63, 0.63)
	var click_path := directory.path_join("sound/general_button_click.wav")
	if FileAccess.file_exists(click_path):
		_click.stream = AudioStreamWAV.load_from_file(click_path)
	_click.volume_db = -12.0
	add_child(_click)
	_wire_menu(_layout)
=======
	_fill_social(directory)
	_fill_version(directory)
	_fill_continue()
	GameSession.ui_feedback.use_directory(directory, GameSession.assets)
	_style_menu(_layout)
	_gui.view.bind_button("single_player_button", _start_game)
	_gui.view.bind_button("settings_button", _open_settings)
	_gui.view.bind_button("exit_button", _quit_game)


func _fill_version(directory: String) -> void:
	var version := _gui.find_named("version_label") as RichTextLabel
	if version == null:
		return
	var parsed: Variant = JSON.parse_string(GameSession.assets.read_content_text(directory, "launcher-settings.json")) if GameSession.assets != null else null
	if parsed is Dictionary and parsed.has("rawVersion"):
		version.text = "EU4 " + str(parsed.rawVersion)


func _fill_continue() -> void:
	var container := _gui.find_named("continue_container") as Control
	if container == null:
		return
	for child in container.get_children():
		if child.get_meta("eu4_name", "") == "text" and child is RichTextLabel:
			var text := str(GameSession.assets.localise_eu4("FE_CONTINUE"))
			(child as RichTextLabel).text = "Continue" if text.is_empty() or text == "FE_CONTINUE" else text
			(child as RichTextLabel).modulate = Color(0.63, 0.63, 0.63)
>>>>>>> Stashed changes


func _show_menu_map() -> void:
	if not GameSession.has_game():
		return
	_map_view = MAP_SCENE.instantiate()
	_map_view.set_anchors_preset(Control.PRESET_FULL_RECT)
	_map_view.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_map_view)
	move_child(_map_view, 0)
	_map_view.surface_terrain = true
	_map_view.present_for_country_pick()
<<<<<<< Updated upstream
=======
	_map_view.show_map(GameSession.session, GameSession.renderer)
	_map_view.frame_frontend_camera.call_deferred(EUROPE, START_SPAN)
>>>>>>> Stashed changes


func _set_entry(progress: float) -> void:
	_entry = smoothstep(0.0, 1.0, progress)
	if _map_view != null:
		_map_view.frame_frontend_camera(EUROPE, lerpf(START_SPAN, END_SPAN, _entry))
	for i in _moving.size():
		var dy := _offsets[i] + PANEL_TRAVEL * (1.0 - _entry) - _moving[i].offset_top
		_moving[i].offset_top += dy
		_moving[i].offset_bottom += dy


func _fit_menu() -> void:
	if _gui != null and size.y > 0:
		_gui.fit_window(size, minf(size.x / 1600.0, size.y / 1278.0))


<<<<<<< Updated upstream
func _fill_social(gui: Control) -> void:
	var box := gui.find_named("frontend_links") as Control
	if box == null:
		return
	for icon_name in ["homepage", "forum", "discord", "wiki", "youtube"]:
		var item: Control = gui.instance_template("frontend_link_item", box)
=======
func _fill_social(directory: String) -> void:
	var box := _gui.find_named("frontend_links") as Control
	if box == null or GameSession.assets == null:
		return
	var tips := preload("res://scenes/country_select/lobby_tooltip.gd").new()
	host.add_child(tips)
	tips.setup(_gui, directory)
	# 图标按原版模板的宽度排布；HBox 只提供区域，不重新排列这一行的图标。
	var row := Node2D.new()
	box.add_child(row)
	var width := 0.0
	var height := 0.0
	for icon_name in ["homepage", "forum", "wiki", "twitter", "discord"]:
		var item := _gui.instance_template("frontend_link_item", row)
>>>>>>> Stashed changes
		if item == null:
			return
		item.position.x = width
		width += item.size.x
		height = maxf(height, item.size.y)
		var button := item.get_child(0) as Button
<<<<<<< Updated upstream
		var meta := GameSession.assets.resolve_eu4_sprite(icon_name)
		var path := str(meta.get("absolute_path", ""))
		if button != null and not path.is_empty():
=======
		var texture := _gui.font_cache.texture_for(icon_name)
		if button != null and texture != null:
>>>>>>> Stashed changes
			var style := StyleBoxTexture.new()
			style.texture = GameSession.assets.load_texture(path)
			button.add_theme_stylebox_override("disabled", style)
			tips.bind_tip(button, GameSession.assets.localise_eu4(icon_name + "_button_tooltip"))
	var fit := func() -> void:
		var factor := minf(box.size.x / width, 1.0)
		row.scale = Vector2.ONE * factor
		row.position = Vector2((box.size.x - width * factor) * 0.5, height * (1.0 - factor) * 0.5)
	box.resized.connect(fit)
	fit.call()


<<<<<<< Updated upstream
func _layout_links(box: Control) -> void:
	var count := box.get_child_count()
	if count == 0:
		return
	var width := (box.get_child(0) as Control).size.x
	var step := minf(width + float(box.get_meta("spacing", 0)), (box.size.x - width) / maxi(1, count - 1))
	var x := (box.size.x - width - step * (count - 1)) * 0.5
	for item: Control in box.get_children():
		item.position.x = x
		x += step


func _wire_menu(node: Node) -> void:
	if node is Button:
		var eu4_name := str(node.get_meta("eu4_name", ""))
		node.disabled = eu4_name not in ACTIVE_BUTTONS
		if node.disabled:
			node.focus_mode = Control.FOCUS_NONE
			node.self_modulate = _button_tint(node)
			var caption := node.get_parent().get_children()
			for child in caption:
				if child.get_meta("eu4_name", "") == eu4_name + "_text":
					child.modulate = Color(0.66, 0.66, 0.66)
		else:
			_style_button(node)
		if eu4_name in ACTIVE_BUTTONS and _click.stream != null:
			node.pressed.connect(_click.play)
		match eu4_name:
			"single_player_button":
				node.pressed.connect(_start_game)
			"settings_button":
				node.pressed.connect(_open_settings)
			"exit_button":
				node.pressed.connect(func() -> void: get_tree().quit())
	for child in node.get_children():
		_wire_menu(child)
=======
func _style_menu(node: Node, social_strip := false) -> void:
	social_strip = social_strip or node.get_meta("eu4_name", "") == "PersistentSocialButtons"
	if social_strip and (node is Button or node.get_meta("eu4_name", "") == "frame"):
		(node as CanvasItem).material = GameSession.ui_feedback.disabled_material()
	if node is Button:
		var button := node as Button
		button.set_meta("menu_local_visual", true)
		var eu4_name := str(button.get_meta("eu4_name", ""))
		button.disabled = eu4_name not in ACTIVE_BUTTONS
		if button.disabled:
			button.focus_mode = Control.FOCUS_NONE
			button.self_modulate = Color.WHITE if social_strip else _button_tint(button)
			for sibling in button.get_parent().get_children():
				if sibling is CanvasItem and sibling.get_meta("eu4_name", "") == eu4_name + "_text":
					sibling.modulate = Color(0.66, 0.66, 0.66)
		else:
			_style_button(button)
	for child in node.get_children():
		_style_menu(child, social_strip)


func _quit_game() -> void:
	get_tree().quit()
>>>>>>> Stashed changes


func _style_button(button: Button) -> void:
	button.self_modulate = _button_tint(button)
	button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	var focus := StyleBoxFlat.new()
	focus.draw_center = false
	focus.border_color = Color(0.97, 0.79, 0.41, 0.92)
	focus.set_border_width_all(2)
	focus.set_corner_radius_all(4)
	button.add_theme_stylebox_override("focus", focus)
	button.mouse_entered.connect(_refresh_button.bind(button))
	button.mouse_exited.connect(_refresh_button.bind(button))
	button.focus_entered.connect(_refresh_button.bind(button))
	button.focus_exited.connect(_refresh_button.bind(button))
	button.button_down.connect(_refresh_button.bind(button))
	button.button_up.connect(_refresh_button.bind(button))


func _button_tint(button: Button) -> Color:
	if button.disabled:
		return Color(0.46, 0.46, 0.46)
	var shade := 0.78 if button.button_pressed else (1.0 if button.is_hovered() or button.has_focus() else 0.92)
	return Color(shade, shade, shade)


func _refresh_button(button: Button) -> void:
	var previous: Tween = button.get_meta("menu_tint", null) if button.has_meta("menu_tint") else null
	if previous != null:
		previous.kill()
	var fade := button.create_tween()
	button.set_meta("menu_tint", fade)
	fade.tween_property(button, "self_modulate", _button_tint(button), 0.09)


func _set_menu_buttons_disabled(disabled: bool) -> void:
	_set_named_disabled(host, disabled)


func _set_named_disabled(node: Node, disabled: bool) -> void:
	if node is Button:
		var eu4_name := str(node.get_meta("eu4_name", ""))
		if eu4_name in ACTIVE_BUTTONS:
			node.disabled = disabled
			_refresh_button(node)
	for child in node.get_children():
		_set_named_disabled(child, disabled)
