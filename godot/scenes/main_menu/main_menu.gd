# SPDX-License-Identifier: GPL-3.0-only
extends Control

# 局内欧陆菜单。安装目录和扫描留在启动器。画面从已配置的欧陆目录读取，贴图和声音仍由资产桥接提供。
const COUNTRY_SELECT := "res://scenes/country_select/country_select.tscn"
const LOAD_SCENE := preload("res://scenes/launcher/opening_load.tscn")
const SETTINGS_SCENE := preload("res://scenes/settings/settings_dialog.tscn")
const GUI_FILE := preload("res://ui/runtime/ui_runtime.gd")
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
var _gui: UiRuntime
var _layout: Control
var _map_view: ProvinceMapView
var _moving: Array[Control] = []
var _offsets: Array[float] = []
var _entry := 0.0
var _click: AudioStreamPlayer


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
	if directory.is_empty() or not DirAccess.dir_exists_absolute(directory) or GameSession.assets == null:
		return
	_gui = GUI_FILE.new()
	_gui.responsive = true
	host.add_child(_gui)
	if not _gui.open(directory, "interface/frontend.gui", GameSession.assets):
		_gui.queue_free()
		_gui = null
		return
	_gui.show_window("mainmenu")
	_gui.set_named_visible("new_content", false)
	_layout = _gui.focus
	if _layout == null or _gui.view == null:
		return
	for panel_name in ["mainmenu_panel_bottom", "PersistentSocialButtons"]:
		var panel := _gui.find_named(panel_name) as Control
		if panel != null:
			_moving.append(panel)
			_offsets.append(panel.offset_top)
	_fill_social()
	_fill_version(directory)
	_fill_continue()
	_load_click_sound(directory)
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


func _load_click_sound(directory: String) -> void:
	var bytes := GameSession.assets.read_content_bytes(directory, "sound/general_button_click.wav") if GameSession.assets != null else PackedByteArray()
	if bytes.is_empty():
		return
	_click = AudioStreamPlayer.new()
	_click.stream = AudioStreamWAV.load_from_buffer(bytes)
	_click.volume_db = -12.0
	add_child(_click)


func _show_menu_map() -> void:
	if not GameSession.has_game():
		return
	_map_view = MAP_SCENE.instantiate()
	_map_view.set_anchors_preset(Control.PRESET_FULL_RECT)
	_map_view.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_map_view)
	move_child(_map_view, 0)
	_map_view.surface_terrain = true
	_map_view.show_map(GameSession.session, GameSession.renderer)
	_map_view.present_for_country_pick()
	_map_view.frame_frontend_camera.call_deferred(EUROPE, START_SPAN)


func _set_entry(progress: float) -> void:
	_entry = smoothstep(0.0, 1.0, progress)
	if _map_view != null:
		_map_view.frame_frontend_camera(EUROPE, lerpf(START_SPAN, END_SPAN, _entry))
	for i in _moving.size():
		if is_instance_valid(_moving[i]):
			var target := _offsets[i] + PANEL_TRAVEL * (1.0 - _entry)
			var delta := target - _moving[i].offset_top
			_moving[i].offset_top += delta
			_moving[i].offset_bottom += delta


func _fit_menu() -> void:
	if _gui != null and size.y > 0.0:
		_gui.fit_window(size, minf(size.x / 1600.0, size.y / 1278.0))


func _fill_social() -> void:
	var box := _gui.find_named("frontend_links") as Control
	if box == null or GameSession.assets == null:
		return
	for icon_name in ["homepage", "forum", "discord", "wiki", "youtube"]:
		var item := _gui.instance_template("frontend_link_item", box)
		if item == null:
			return
		var button := item.get_child(0) as Button
		var meta := GameSession.assets.resolve_eu4_sprite(icon_name)
		var path := str(meta.get("absolute_path", ""))
		if button != null and not path.is_empty():
			var texture := GameSession.assets.load_texture(path)
			var style := StyleBoxTexture.new()
			style.texture = texture
			button.add_theme_stylebox_override("disabled", style)
			button.tooltip_text = icon_name.capitalize()
	box.resized.connect(_layout_links.bind(box))
	_layout_links(box)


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


func _style_menu(node: Node) -> void:
	if node is Button:
		var button := node as Button
		var eu4_name := str(button.get_meta("eu4_name", ""))
		button.disabled = eu4_name not in ACTIVE_BUTTONS
		if button.disabled:
			button.focus_mode = Control.FOCUS_NONE
			button.self_modulate = _button_tint(button)
			for sibling in button.get_parent().get_children():
				if sibling is CanvasItem and sibling.get_meta("eu4_name", "") == eu4_name + "_text":
					sibling.modulate = Color(0.66, 0.66, 0.66)
		else:
			_style_button(button)
			if _click != null and _click.stream != null:
				button.pressed.connect(_click.play)
	for child in node.get_children():
		_style_menu(child)


func _quit_game() -> void:
	get_tree().quit()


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
		var button := node as Button
		if str(button.get_meta("eu4_name", "")) in ACTIVE_BUTTONS:
			button.disabled = disabled
			_refresh_button(button)
	for child in node.get_children():
		_set_named_disabled(child, disabled)