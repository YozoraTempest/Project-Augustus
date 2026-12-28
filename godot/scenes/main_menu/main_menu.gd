# SPDX-License-Identifier: GPL-3.0-only
extends Control

# 局内欧陆菜单。安装目录和扫描留在启动器。画面从已配置的欧陆目录读取，贴图和声音仍由资产桥接提供。
const COUNTRY_SELECT := preload("res://scenes/country_select/country_select.tscn")
const LOAD_SCENE := preload("res://scenes/launcher/opening_load.tscn")
const SETTINGS_SCENE := preload("res://scenes/settings/settings_dialog.tscn")
const GUI_FILE := preload("res://ui/runtime/ui_runtime.gd")
const MAP_SCENE := preload("res://scenes/map/province_map_view.tscn")
const EUROPE := Vector2(2958.0, 529.0)
const START_SPAN := 677.0
const END_SPAN := 762.0
const ENTRY_HOLD := 0.55
const ENTRY_TRAVEL := 1.65
const ACTIVE_BUTTONS := ["single_player_button", "multi_player_button", "settings_button", "exit_button"]
# 菜单没有声明 effectFile 的按钮采用项目默认的原版通用按钮效果。
const DEFAULT_BUTTON_EFFECT := "gfx/FX/buttonstate.lua"

@onready var host: Control = %Host
@onready var status_label: Label = %Status

var _loading := false
var _gui: UiRuntime
var _layout: Control
var _map_view: ProvinceMapView
var _moving: Array[Control] = []
var _status_anchor: Control
var _social_panel: Control
var _social_background: Control
var _has_loading_tip := false
var _entering_after_load := false


func adopt_opening(loader: Control) -> void:
	_entering_after_load = true
	_has_loading_tip = loader.keep_tip(self, _show_bottom_panels)


func _ready() -> void:
	AppSettings.apply_game_window()
	if GameSession.has_game() and not GameSession.is_started():
		GameSession.reset_frontend_scenario()
	if not GameSession.startup_room.is_empty():
		_open_country_select.call_deferred()
		return
	_show_menu_map()
	_dress_from_eu4()
	if _has_loading_tip and _status_anchor in _moving:
		GameSession.ui_feedback.prepare_panel_pipelines(_status_anchor)
	resized.connect(_fit_menu)
	AppSettings.gui_scale_changed.connect(_fit_menu)
	if _status_anchor != null:
		_status_anchor.item_rect_changed.connect(_fit_status)
	_fit_menu()
	if not GameSession.room_error.is_empty():
		_show_error(GameSession.room_error)
		GameSession.room_error = ""
	_set_entry(0.0)
	if _entering_after_load:
		GameSession.ui_feedback.play_cue("click")
	var reveal := create_tween()
	reveal.tween_interval(ENTRY_HOLD)
	reveal.tween_method(_set_entry, 0.0, 1.0, ENTRY_TRAVEL)
	for panel: Control in _moving:
		if panel != _status_anchor and panel != _social_panel:
			UiRuntime.set_window_shown(panel, true)
	if not _has_loading_tip:
		_show_bottom_panels()


func _show_bottom_panels() -> void:
	for panel: Control in [_status_anchor, _social_panel]:
		if panel in _moving:
			UiRuntime.set_window_shown(panel, true)


func _start_game(online := false) -> void:
	if _loading:
		return
	if GameSession.has_game() and not GameSession.is_started():
		_loading = true
		_after_prepare.call_deferred(online)
		return
	var directory := GameSession.game_directory.strip_edges()
	if directory.is_empty():
		directory = AppSettings.eu4_directory.strip_edges()
	if directory.is_empty():
		_show_error(tr("AUG_SELECT_IN_LAUNCHER"))
		return
	_loading = true
	_set_menu_buttons_disabled(true)
	status_label.hide()
	var loader := LOAD_SCENE.instantiate()
	add_child(loader)
	var error: String = await loader.run(directory, AppSettings.enabled_mods)
	if not is_inside_tree():
		return
	loader.queue_free()
	_loading = false
	_set_menu_buttons_disabled(false)
	if not error.is_empty():
		_show_error(error)
		return
	_after_prepare(online)


func _after_prepare(online: bool) -> void:
	if not online:
		_open_country_select()
		return
	host.hide()
	var menu := preload("res://scenes/main_menu/multiplayer_menu.gd").new()
	menu.entered.connect(_open_country_select)
	menu.closed.connect(func() -> void:
		_loading = false
		host.show()
		menu.queue_free())
	add_child(menu)


func _open_country_select() -> void:
	var lobby := COUNTRY_SELECT.instantiate()
	if _map_view != null:
		lobby.adopt_menu_map(_map_view)
		_map_view = null
	get_tree().change_scene_to_node(lobby)


func _open_settings() -> void:
	var dialog := SETTINGS_SCENE.instantiate()
	dialog.frontend = true
	add_child(dialog)
	dialog.popup_centered()


func _show_error(message: String) -> void:
	status_label.text = message
	status_label.show()
	_fit_status()


func _fit_status() -> void:
	if not status_label.visible:
		return
	var font_size := status_label.get_theme_font_size("font_size")
	var top := size.y
	if _status_anchor != null:
		# 继续游戏等子项可伸出底栏，按动画和缩放后的可见范围留空。
		top = minf(top, _status_anchor.global_position.y - global_position.y)
		for child: Control in _status_anchor.find_children("*", "Control", true, false):
			if child.is_visible_in_tree() and child.size.y > 0.0:
				top = minf(top, child.global_position.y - global_position.y)
	var bottom := floorf(top - font_size)
	status_label.offset_top = bottom
	status_label.offset_bottom = bottom


func _dress_from_eu4() -> void:
	UiListController.retire_rows(host.get_children())
	_layout = null
	var directory := GameSession.game_directory.strip_edges()
	if directory.is_empty():
		directory = AppSettings.eu4_directory.strip_edges()
	if directory.is_empty() or not DirAccess.dir_exists_absolute(directory) or GameSession.assets == null:
		_build_local()
		return
	_gui = GUI_FILE.new()
	_gui.responsive = true
	host.add_child(_gui)
	if not _gui.open(directory, "interface/frontend.gui", GameSession.assets):
		_gui.queue_free()
		_gui = null
		_build_local()
		return
	_gui.show_window("mainmenu")
	_layout = _gui.focus
	if _layout == null or _layout == _gui or _gui.view == null:
		_gui.hide()
		_build_local()
		return
	for panel: Control in _layout.get_children():
		if panel.get_meta("eu4_name", "") == "new_content":
			panel.hide()
		elif panel.has_meta("ui_window_motion"):
			_moving.append(panel)
			panel.hide()
	_status_anchor = _gui.find_named("mainmenu_panel_bottom")
	_social_panel = _gui.find_named("PersistentSocialButtons")
	if _social_panel != null:
		_social_background = _gui.find_named("background", _social_panel)
	_fill_social(directory)
	_fill_version(directory)
	_fill_continue()
	GameSession.ui_feedback.use_directory(directory, GameSession.assets)
	_style_menu(_layout)
	_gui.view.bind_button("single_player_button", _start_game)
	_gui.view.bind_button("settings_button", _open_settings)
	_gui.view.bind_button("exit_button", _quit_game)


func _build_local() -> void:
	var center := CenterContainer.new()
	host.add_child(center)
	center.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	center.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var buttons := VBoxContainer.new()
	center.add_child(buttons)
	_status_anchor = buttons
	for item in [[GameText.label("FE_SINGLE_PLAYER"), _start_game], [GameText.label("FE_MULTI_PLAYER"), _start_game.bind(true)], [GameText.label("FE_OPTIONS"), _open_settings], [GameText.label("FE_EXIT"), _quit_game]]:
		var button := Button.new()
		button.text = item[0]
		button.set_meta("eu4_name", ACTIVE_BUTTONS[buttons.get_child_count()])
		button.pressed.connect(item[1])
		buttons.add_child(button)


func _fill_version(directory: String) -> void:
	var version := _gui.find_named("version_label") as RichTextLabel
	if version == null:
		return
	var content := GameSession.assets.read_content_text(directory, "launcher-settings.json")
	if content.is_empty():
		return
	var parsed: Variant = JSON.parse_string(content)
	if parsed is Dictionary and parsed.has("rawVersion"):
		version.text = "EU4 " + str(parsed.rawVersion)


func _fill_continue() -> void:
	var container := _gui.find_named("continue_container") as Control
	if container == null:
		return
	for child in container.get_children():
		if child.get_meta("eu4_name", "") == "text" and child is RichTextLabel:
			(child as RichTextLabel).text = GameSession.assets.localise_eu4("CONTINUE")
			(child as RichTextLabel).modulate = Color(0.63, 0.63, 0.63)


func _show_menu_map() -> void:
	if not GameSession.has_game():
		return
	_map_view = MAP_SCENE.instantiate()
	_map_view.set_anchors_preset(Control.PRESET_FULL_RECT)
	_map_view.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_map_view)
	move_child(_map_view, 0)
	_map_view.set_surface_terrain(true)
	_map_view.present_for_country_pick()
	_map_view.show_map(GameSession.session, GameSession.renderer)
	_map_view.frame_frontend_camera.call_deferred(EUROPE, START_SPAN)


func _set_entry(progress: float) -> void:
	if _map_view != null:
		_map_view.frame_frontend_camera(EUROPE, lerpf(START_SPAN, END_SPAN, smoothstep(0.0, 1.0, progress)))


func _fit_menu() -> void:
	if _gui != null and size.y > 0.0:
		var factor := minf(1.0, size.y / UiBuilder.BASELINE_SIZE.y) * AppSettings.gui_scale
		_gui.fit_window(size, factor)
		if _social_background != null:
			# 使用分辨率规则选中的社交栏底图测量右端，保留窄屏缩放。
			var right := _social_panel.offset_left + _social_background.get_rect().end.x
			if right > 0.0:
				var limit := size.x * (1.0 - _social_panel.anchor_left) / right
				if limit < factor:
					_gui.fit_window(size, limit)
	_fit_status()


func _fill_social(directory: String) -> void:
	var box := _gui.find_named("frontend_links") as Control
	if box == null or GameSession.assets == null:
		return
	var row := Node2D.new()
	box.add_child(row)
	var entries: Array[Control] = []
	for icon_name in ["homepage", "forum", "wiki", "twitter", "discord"]:
		var item := _gui.instance_template("frontend_link_item", row)
		if item == null:
			return
		entries.append(item)
		var button := _gui.find_named("button", item) as Button
		var sprite := GameSession.assets.resolve_eu4_sprite(icon_name)
		var texture := _gui.font_cache.texture_from_path(str(sprite.get("absolute_path", "")))
		if button != null and texture != null:
			var style := StyleBoxTexture.new()
			style.texture = texture
			button.add_theme_stylebox_override("disabled", style)
			var effect := str(sprite.get("effect_file", ""))
			button.set_meta("eu4_effect_file", effect)
			button.set_meta("eu4_effect", effect.get_file().get_basename().to_lower())
			GameSession.ui_tooltip_manager.set_text_tooltip(button, GameSession.assets.localisation_source(icon_name + "_button_tooltip"))
	var actual := box as BoxContainer
	var gap := actual.get_theme_constant("separation")
	var first_on_top := _gui.find_named("frontend_links").get_meta("ui_layout_data", {}).get("extensions", []) as Array
	for field: Dictionary in first_on_top:
		if str(field.key).to_lower() == "first_on_top" and str(field.value.get("value", "")) in ["yes", "true", "1"]:
			for index in entries.size():
				entries[index].z_index = entries.size() - index
			break
	var fit := func() -> void:
		var width := 0.0
		for entry in entries:
			width += entry.size.x
		var spacing := minf(gap, (box.size.x - width) / (entries.size() - 1))
		var remaining := box.size.x - width - spacing * (entries.size() - 1)
		var x := remaining * (float(actual.alignment) / 2.0)
		for entry in entries:
			entry.position.x = x
			x += entry.size.x + spacing
	box.resized.connect(fit)
	fit.call()


func _style_menu(node: Node, social_strip := false) -> void:
	social_strip = social_strip or node.get_meta("eu4_name", "") == "PersistentSocialButtons"
	if social_strip and node.get_meta("eu4_name", "") == "frame":
		(node as CanvasItem).material = GameSession.ui_feedback.disabled_material()
	if node is Button:
		var button := node as Button
		var eu4_name := str(button.get_meta("eu4_name", ""))
		if eu4_name == "multi_player_button":
			button.pressed.connect(func() -> void:
				if button.is_visible_in_tree():
					_start_game(true))
		if eu4_name == "continue_game_shield":
			# 此控件是存档盾徽占位，不使用普通按钮的状态材质。
			button.set_meta("menu_local_visual", true)
		else:
			button.set_meta("eu4_default_button_effect", DEFAULT_BUTTON_EFFECT)
		button.disabled = eu4_name not in ACTIVE_BUTTONS
		if button.disabled:
			button.focus_mode = Control.FOCUS_NONE
			for sibling in button.get_parent().get_children():
				if sibling is CanvasItem and sibling.get_meta("eu4_name", "") == eu4_name + "_text":
					sibling.modulate = Color(0.66, 0.66, 0.66)
		else:
			button.set_meta("eu4_focus_uses_over", true)
			button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
			button.add_theme_stylebox_override("focus", StyleBoxEmpty.new())
	for child in node.get_children():
		_style_menu(child, social_strip)


func _quit_game() -> void:
	get_tree().quit()


func _set_menu_buttons_disabled(disabled: bool) -> void:
	_set_named_disabled(host, disabled)


func _set_named_disabled(node: Node, disabled: bool) -> void:
	if node is Button:
		var button := node as Button
		if str(button.get_meta("eu4_name", "")) in ACTIVE_BUTTONS:
			button.disabled = disabled
	for child in node.get_children():
		_set_named_disabled(child, disabled)
