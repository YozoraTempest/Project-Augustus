# SPDX-License-Identifier: GPL-3.0-only
extends CanvasLayer

const PAGE_NAMES := ["GAME", "VIDEO", "AUDIO", "CONTROLS", "ACCESSIBILITY"]
const VOLUMES := {"mastervolume_slider": "master", "effectvolume_slider": "effects", "musicvolume_slider": "music"}
const WINDOW_MODES := [Window.MODE_WINDOWED, Window.MODE_FULLSCREEN]
const CURRENT_SCREEN := Vector2i(-1, -1)
const STOCK_DIALOG := preload("res://scenes/save/stock_dialog.gd")
const VIDEO_ROWS := [
	["SM_GUI_SCALE", "GUI Scale (TEST)"], ["VSYNC", "AUG_VSYNC"], ["SM_TREES", "Trees"],
	["SM_SHADOWS", "Shadows"], ["SM_REFLECTIONS", "Reflections"], ["SM_PARTICLES", "Particles"],
]

var frontend := false
var _gui: UiRuntime
var _pages: Array[Control] = []
var _backdrops: Array[TextureRect] = []
var _tabs: Array[Button] = []
var _sliders: Dictionary = {}
var _resolutions: Array[Vector2i] = [Vector2i.ZERO]
var _resolution_index := 0
var _mode_index := 0
var _draft_gui_scale := 1.0
var _draft_reflections := true
var _reflections_value: Control
var _vsync: BaseButton
var _mode_value: Control
var _resolution_value: Control
var _gui_scale_value: Control
var _error: Label
var _previous_focus: Control
var _initial_focus: Button
var _previous_paused := false
var _opened := false
var _panel_size := Vector2.ZERO

@onready var _modal: ColorRect = $Modal
@onready var _panel: Control = $Modal/Panel


func _ready() -> void:
	if AppSettings.current_screen_size() != Vector2i.ZERO:
		_resolutions.append(CURRENT_SCREEN)
	_resolutions.append_array([Vector2i(1280, 720), Vector2i(1366, 768), Vector2i(1600, 900),
		Vector2i(1920, 1080), Vector2i(2560, 1440), Vector2i(3840, 2160)])
	if AppSettings.has_custom_resolution:
		if AppSettings.game_resolution not in _resolutions:
			_resolutions.append(AppSettings.game_resolution)
		_resolution_index = _resolutions.find(AppSettings.game_resolution)
	_mode_index = maxi(0, WINDOW_MODES.find(AppSettings.window_mode))
	_draft_gui_scale = AppSettings.gui_scale
	_draft_reflections = AppSettings.draw_reflections
	if not _build_stock():
		_build_local()
	_refresh_video()
	_modal.resized.connect(_fit)


func popup_centered() -> void:
	if _opened:
		return
	_previous_focus = get_viewport().gui_get_focus_owner()
	_previous_paused = get_tree().paused
	_opened = true
	get_tree().paused = true
	_modal.show()
	_fit()
	# 原版标签打开时已用选中贴图标记，键盘移动焦点时再显示焦点框。
	_initial_focus.grab_focus(not _tabs.is_empty())


func _exit_tree() -> void:
	if _opened:
		get_tree().paused = _previous_paused
		if is_instance_valid(_previous_focus):
			_previous_focus.grab_focus.call_deferred()


func _input(event: InputEvent) -> void:
	if _opened and event.is_action_pressed("ui_cancel") and not event.is_echo():
		get_viewport().set_input_as_handled()
		queue_free()


func _fit() -> void:
	var available := _modal.size
	var factor := minf((1.25 if _gui == null else 1.0) * AppSettings.gui_scale,
		minf(available.x / _panel_size.x, available.y / _panel_size.y))
	if _gui != null:
		_gui.fit_window(_modal.size, factor)
		return
	_panel.scale = Vector2.ONE * factor
	_panel.position = ((_modal.size - _panel_size * factor) / 2.0).round()


func _build_stock() -> bool:
	var directory := GameSession.game_directory
	if directory.is_empty():
		directory = AppSettings.eu4_directory
	var assets := GameSession.assets
	if directory.is_empty() or assets == null:
		return false
	var result := assets.load_ui_document(directory, "interface/settings.gui")
	var window_name := "menu_settings" if frontend else "menu_settings_ingame"
	if not result.ok or not result.document.templates.has(window_name) or not result.document.templates.has("settings_item"):
		return false

	var document: Dictionary = result.document.duplicate()
	document.coordinate_space = "baseline_1080"
	document.roots = [document.templates[window_name]]
	document.templates = {"settings_item": document.templates["settings_item"]}
	var cache := GameSession.ui_font_cache
	cache.use_directory(directory)
	_gui = UiRuntime.new()
	_gui.responsive = true
	_panel.add_child(_gui)
	_gui.open_spec(document, cache)
	for tail: String in PAGE_NAMES:
		var page := _gui.find_named("menu_settings_" + tail)
		var background := _gui.find_named("menu", page) as TextureRect
		if page == null or background == null or background.texture == null:
			UiListController.retire_rows([_gui])
			_gui = null
			_pages.clear()
			_backdrops.clear()
			return false
		_pages.append(page)
		_backdrops.append(background)
	for index in PAGE_NAMES.size():
		var tab := _gui.find_named("settings_tab_%d" % (index + 1)) as Button
		tab.pressed.connect(_select_tab.bind(index))
		_tabs.append(tab)
	_initial_focus = _tabs[0]

	_bind(_gui.find_named("BackButton") as Button, queue_free)
	_bind(_gui.find_named("ApplyButton") as Button, _apply)
	for page in _pages:
		_disable_page(page)
	_value(_gui.find_named("autosave_value", _pages[0]), _loc("NEVER", "Never"))
	for stem in ["visual_alerts", "large_fonts", "text_to_speech", "speech_to_text", "speech_to_text_shortcat_state"]:
		_value(_gui.find_named(stem + "_value", _pages[4]), _loc("NO", "NO"))
	for page: Dictionary in document.roots[0].children:
		var host := _gui.find_named(str(page.name))
		if host not in _pages:
			continue
		for definition: Dictionary in page.children:
			match definition.kind:
				"scrollbar":
					var slider := _gui.find_named(str(definition.name), host) as HSlider
					if slider != null:
						_skin_slider(slider, definition)
				"edit_box":
					if definition.name == "speech_to_text_shortcut_edit":
						var edit := _gui.find_named(str(definition.name), host) as LineEdit
						_skin_shortcut_edit(edit, definition)
				"list":
					if host == _pages[1] and definition.name == "settings_listbox":
						_build_video_rows(host, definition, document.templates.settings_item)
	_setup_stock_video()
	for control: String in VOLUMES:
		var slider := _gui.find_named(control, _pages[2]) as Slider
		if slider != null:
			_setup_volume(slider, VOLUMES[control])
	_select_tab(0)
	return true


func _select_tab(index: int) -> void:
	var backdrop := _backdrops[index]
	_panel_size = backdrop.size
	for i in _pages.size():
		_pages[i].visible = i == index
		var tab := _tabs[i]
		var sheet: Texture2D = tab.get_meta("eu4_sprite_sheet")
		# Frame 1 is the active tab; frame 2 is the tab behind the lower border.
		var style := _gui.font_cache.frame_style(sheet, 2, 0 if i == index else 1)
		for state in ["normal", "hover", "pressed"]:
			tab.add_theme_stylebox_override(state, style)
		_focus_outline(tab)
	if _opened:
		_fit()


func _setup_stock_video() -> void:
	var page := _pages[1]
	_mode_value = _gui.find_named("display_mode_value", page)
	_resolution_value = _gui.find_named("resolution_value", page)
	_mode_value.modulate = Color.WHITE
	_resolution_value.modulate = Color.WHITE
	for stem in ["display_mode", "resolution"]:
		for step in [-1, 1]:
			var direction := "decrease_" if step == -1 else "increase_"
			var button := _gui.find_named(direction + stem + "_button", page) as Button
			_bind(button, _cycle.bind(stem == "display_mode", step))
		_gui.find_named(stem + "_label", page).modulate = Color.WHITE
	var rate := DisplayServer.screen_get_refresh_rate(get_window().current_screen)
	_value(_gui.find_named("refreshrate_value", page), "%.1f Hz" % rate if rate > 0 else "-")
	_value(_gui.find_named("multisample_value", page), "-")


func _build_video_rows(page: Control, list_definition: Dictionary, row_definition: Dictionary) -> void:
	var slot := _gui.find_named("settings_listbox", page) as ScrollContainer
	slot.follow_focus = true
	_skin_video_listbar(slot, list_definition)
	var items := slot.get_node("Items")
	var vertical := VERTICAL_ALIGNMENT_TOP
	for definition: Dictionary in row_definition.children:
		if definition.name == "settings_item_label":
			match UiBuilder._extension_text(definition.extensions, "vertical_alignment").to_lower():
				"centre", "center": vertical = VERTICAL_ALIGNMENT_CENTER
				"bottom": vertical = VERTICAL_ALIGNMENT_BOTTOM
	for entry: Array in VIDEO_ROWS:
		var key: String = entry[0]
		var row := _gui.instance_template("settings_item", items)
		row.name = key
		row.custom_minimum_size = row.size
		var caption := _gui.find_named("settings_item_label", row) as RichTextLabel
		var value := _gui.find_named("settings_item_value", row) as RichTextLabel
		caption.vertical_alignment = vertical
		_value(caption, _loc(key, entry[1]))
		_disable_page(row)
		if key == "SM_GUI_SCALE":
			_gui_scale_value = value
			caption.modulate = Color.WHITE
			value.modulate = Color.WHITE
			_bind(_gui.find_named("decrease_settings_item_button", row) as Button, _step_gui_scale.bind(-0.1))
			_bind(_gui.find_named("increase_settings_item_button", row) as Button, _step_gui_scale.bind(0.1))
		elif key == "SM_REFLECTIONS":
			_reflections_value = value
			caption.modulate = Color.WHITE
			value.modulate = Color.WHITE
			_bind(_gui.find_named("decrease_settings_item_button", row) as Button, _set_reflections.bind(false))
			_bind(_gui.find_named("increase_settings_item_button", row) as Button, _set_reflections.bind(true))
			_set_reflections(_draft_reflections)
		elif key == "VSYNC":
			caption.modulate = Color.WHITE
			value.modulate = Color.WHITE
			for name in ["decrease_settings_item_button", "increase_settings_item_button"]:
				_gui.find_named(name, row).hide()
			var toggle := Button.new()
			toggle.name = "VSync"
			toggle.toggle_mode = true
			value.add_child(toggle)
			_style_checkbox(toggle, "GFX_checkbox_gold_32")
			var sprite := _gui.font_cache.inline_icon("GFX_checkbox_gold_32", 1)
			toggle.size = sprite.get_size() if sprite != null else toggle.get_combined_minimum_size()
			toggle.set_anchors_and_offsets_preset(Control.PRESET_CENTER, Control.PRESET_MODE_KEEP_SIZE)
			_vsync = toggle
			_vsync.set_pressed_no_signal(AppSettings.vsync_enabled)
		else:
			_value(value, "-")


func _skin_video_listbar(slot: ScrollContainer, definition: Dictionary) -> void:
	var bar_name := UiBuilder._extension_text(definition.extensions, "scrollbartype").to_lower()
	var thumb := slot.get_v_scroll_bar().get_node_or_null("ListThumb") as VSlider
	if thumb == null:
		return
	var cache := _gui.font_cache
	var loaded := cache.backend.load_ui_document(cache._directory, "interface/core.gui")
	if not loaded.ok:
		return
	for bar: Dictionary in loaded.document.roots:
		if str(bar.name).to_lower() != bar_name:
			continue
		var position: Variant = bar.layout.mode.position
		var stock_list := slot as UiBuilder.STOCK_LIST
		stock_list.bar_offset += Vector2(UiBuilder._axis(position, "x"), UiBuilder._axis(position, "y"))
		var track_name := UiBuilder._extension_text(bar.extensions, "track")
		for part: Dictionary in bar.children:
			if part.name != track_name:
				continue
			var sprite := cache.backend.resolve_eu4_sprite(str(part.style.sprite))
			var rail := thumb.get_theme_stylebox("slider") as StyleBoxTexture
			var border: Variant = sprite.get("border_size")
			var extent := rail.texture.get_size()
			for side in [SIDE_LEFT, SIDE_RIGHT]:
				rail.set_content_margin(side, extent.x / 2.0)
				if border is Dictionary:
					rail.set_texture_margin(side, UiBuilder._axis(border, "x"))
			if border is Dictionary:
				for side in [SIDE_TOP, SIDE_BOTTOM]:
					rail.set_texture_margin(side, UiBuilder._axis(border, "y"))
			break
		break


func _skin_shortcut_edit(edit: LineEdit, definition: Dictionary) -> void:
	# 金框由旁边的原版图标绘制，输入控件只绘制文字。
	var empty := StyleBoxEmpty.new()
	for state in ["normal", "read_only", "focus"]:
		edit.add_theme_stylebox_override(state, empty)
	var extent: Variant = definition.layout.mode.size
	edit.size = Vector2(UiBuilder._axis(extent, "x"), UiBuilder._axis(extent, "y"))
	edit.mouse_filter = Control.MOUSE_FILTER_IGNORE


func _disable_page(page: Control) -> void:
	for child in page.get_children():
		if child is Button:
			if child.get_meta("eu4_sprite", "") == "GFX_checkbox_gold_32":
				_style_checkbox(child, "GFX_checkbox_gold_32")
			child.disabled = true
			child.tooltip_text = GameSession.assets.localise_eu4("SOCIAL_STATUS_UNAVAILABLE")
			child.self_modulate = Color(0.52, 0.55, 0.58)
		elif child is Slider:
			child.editable = false
			child.mouse_filter = Control.MOUSE_FILTER_IGNORE
			child.focus_mode = Control.FOCUS_NONE
			child.tooltip_text = GameSession.assets.localise_eu4("SOCIAL_STATUS_UNAVAILABLE")
			child.modulate = Color(0.52, 0.55, 0.58)
		elif child is LineEdit:
			child.editable = false
			child.focus_mode = Control.FOCUS_NONE
		elif child is RichTextLabel:
			child.modulate = Color(0.68, 0.70, 0.72)


func _style_checkbox(button: Button, sprite: String) -> void:
	var sheet := _gui.font_cache.texture_for(sprite)
	if sheet == null:
		return
	button.remove_theme_stylebox_override("focus")
	for state in ["normal", "hover", "disabled"]:
		button.add_theme_stylebox_override(state, _gui.font_cache.frame_style(sheet, 2, 0))
	for state in ["pressed", "hover_pressed"]:
		button.add_theme_stylebox_override(state, _gui.font_cache.frame_style(sheet, 2, 1))
	_focus_outline(button)


func _focus_outline(button: Button) -> void:
	var focus := StyleBoxFlat.new()
	focus.bg_color = Color.TRANSPARENT
	focus.border_color = Color(0.9, 0.75, 0.45)
	focus.set_border_width_all(1)
	button.add_theme_stylebox_override("focus", focus)


func _skin_slider(slider: HSlider, definition: Dictionary) -> void:
	var properties := {}
	for field: Dictionary in definition.extensions:
		properties[str(field.key).to_lower()] = str(field.value.get("value", ""))
	var parts := {}
	for part: Dictionary in definition.children:
		parts[part.name] = part
	for key in ["minvalue", "maxvalue", "stepsize", "startvalue"]:
		if not properties.get(key, "").is_valid_float():
			continue
		var value: float = float(properties[key])
		match key:
			"minvalue": slider.min_value = value
			"maxvalue": slider.max_value = value
			"stepsize": slider.step = value
			"startvalue": slider.set_value_no_signal(value)
	var grip_spec: Dictionary = parts.get(properties.get("slider", ""), {})
	var track_spec: Dictionary = parts.get(properties.get("track", ""), {})
	var grip := _slider_part_texture(grip_spec)
	var track := _slider_part_texture(track_spec)
	var track_style := StyleBoxTexture.new()
	track_style.texture = track
	slider.add_theme_stylebox_override("slider", track_style)
	for state in ["grabber_area", "grabber_area_highlight"]:
		slider.add_theme_stylebox_override(state, StyleBoxEmpty.new())
	if grip != null:
		# 把手图的透明边距是绘制原点的一部分；两端用声明的边框留出行程。
		var border := UiBuilder._extension_object(definition.extensions, "bordersize")
		var inset := UiBuilder._axis(border, "x")
		var art := grip.duplicate() as AtlasTexture
		art.margin = Rect2(inset, 0, inset * 2.0, 0)
		for state in ["grabber", "grabber_highlight", "grabber_disabled"]:
			slider.add_theme_icon_override(state, art)


func _slider_part_texture(part: Dictionary) -> AtlasTexture:
	var style: Dictionary = part.get("style", {})
	return _gui.font_cache.inline_icon(str(style.get("sprite", "")), maxi(1, int(UiBuilder._number(style.get("frame")))))


func _setup_volume(slider: Slider, channel: String) -> void:
	if _gui == null:
		slider.max_value = 100
		slider.step = 1
	slider.editable = true
	slider.mouse_filter = Control.MOUSE_FILTER_STOP
	slider.focus_mode = Control.FOCUS_ALL
	slider.modulate = Color.WHITE
	slider.tooltip_text = ""
	slider.set_value_no_signal(lerpf(slider.min_value, slider.max_value, AppSettings.audio_levels[channel] / 100.0))
	_sliders[channel] = slider
	if _gui != null:
		var label_name := str(slider.get_meta("eu4_name", "")).replace("_slider", "_label")
		_gui.find_named(label_name, _pages[2]).modulate = Color.WHITE


func _build_local() -> void:
	_panel_size = Vector2(520, 418)
	var card := Panel.new()
	card.size = _panel_size
	_panel.add_child(card)
	var style := StyleBoxFlat.new()
	style.bg_color = Color("#202d3a")
	style.border_color = Color("#aa8650")
	style.set_border_width_all(2)
	card.add_theme_stylebox_override("panel", style)
	_label(card, _loc("SM_SETTINGS", "Settings"), Rect2(20, 14, 480, 30))
	for row in [[_loc("SM_DISPLAY_MODE", "Display Mode"), 62], [_loc("SM_RESOLUTION", "Resolution"), 109],
			[_loc("VSYNC", "AUG_VSYNC"), 156], [_loc("SM_GUI_SCALE", "GUI Scale (TEST)"), 199],
			[_loc("SM_MASTER_VOLUME", "Master Volume"), 243], [_loc("SM_EFFECT_VOLUME", "Effect Volume"), 284],
			[_loc("SM_MUSIC_VOLUME", "Music Volume"), 325]]:
		_label(card, row[0], Rect2(30, row[1], 168, 30)).horizontal_alignment = HORIZONTAL_ALIGNMENT_LEFT
	_mode_value = _label(card, "", Rect2(242, 62, 194, 30))
	_resolution_value = _label(card, "", Rect2(242, 109, 194, 30))
	_gui_scale_value = _label(card, "", Rect2(242, 199, 194, 30))
	for step in [-1, 1]:
		var x := 199 if step == -1 else 446
		var caption := "‹" if step == -1 else "›"
		_local_button(card, caption, Rect2(x, 62, 34, 30), _cycle.bind(true, step))
		_local_button(card, caption, Rect2(x, 109, 34, 30), _cycle.bind(false, step))
		_local_button(card, caption, Rect2(x, 199, 34, 30), _step_gui_scale.bind(step * 0.1))
	var check := CheckBox.new()
	check.name = "VSync"
	check.position = Vector2(198, 156)
	card.add_child(check)
	_vsync = check
	_vsync.set_pressed_no_signal(AppSettings.vsync_enabled)
	var y := 248
	for channel in ["master", "effects", "music"]:
		var slider := HSlider.new()
		slider.position = Vector2(200, y)
		slider.size = Vector2(280, 22)
		card.add_child(slider)
		_setup_volume(slider, channel)
		y += 41
	_initial_focus = _local_button(card, _loc("SM_BACK", "Back"), Rect2(297, 370, 88, 30), queue_free)
	_local_button(card, _loc("SM_APPLY", "Apply"), Rect2(393, 370, 88, 30), _apply)
	_error = _label(card, "", Rect2(22, 364, 266, 42))
	_error.modulate = Color(1, 0.7, 0.62)


func _label(parent: Control, caption: String, rect: Rect2) -> Label:
	var label := Label.new()
	label.text = caption
	label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(label)
	label.position = rect.position
	label.size = rect.size
	return label


func _local_button(parent: Control, caption: String, rect: Rect2, action: Callable) -> Button:
	var button := Button.new()
	button.text = caption
	parent.add_child(button)
	button.position = rect.position
	button.size = rect.size
	_bind(button, action)
	return button


func _bind(button: Button, action: Callable) -> void:
	button.disabled = false
	button.self_modulate = Color.WHITE
	button.tooltip_text = ""
	button.pressed.connect(action)
	_focus_outline(button)


func _cycle(mode: bool, step: int) -> void:
	if mode:
		_mode_index = posmod(_mode_index + step, WINDOW_MODES.size())
	else:
		_resolution_index = posmod(_resolution_index + step, _resolutions.size())
	_refresh_video()


func _refresh_video() -> void:
	_value(_gui_scale_value, "%.1f" % _draft_gui_scale)
	_value(_mode_value, _loc("DISPLAY_MODE_WINDOWED", "Windowed") if _mode_index == 0 else _loc("DISPLAY_MODE_WINDOWED_BORDERLESS", "Windowed (Fullscreen)"))
	var resolution := _resolutions[_resolution_index]
	match resolution:
		Vector2i.ZERO: _value(_resolution_value, "%s (%d x %d)" % [_loc("DEFAULT", "Default"), AppSettings.GAME_SIZE.x, AppSettings.GAME_SIZE.y])
		CURRENT_SCREEN: _value(_resolution_value, tr("AUG_CURRENT_SCREEN"))
		_: _value(_resolution_value, "%d x %d" % [resolution.x, resolution.y])


func _step_gui_scale(step: float) -> void:
	_draft_gui_scale = snappedf(clampf(_draft_gui_scale + step, AppSettings.GUI_SCALE_MIN, AppSettings.GUI_SCALE_MAX), 0.1)
	_value(_gui_scale_value, "%.1f" % _draft_gui_scale)


func _set_reflections(enabled: bool) -> void:
	_draft_reflections = enabled
	_value(_reflections_value, _loc("YES", "Yes") if enabled else _loc("NO", "No"))


func _value(control: Control, caption: String) -> void:
	if control is RichTextLabel:
		control.clear()
		control.add_text(caption)
	elif control is Label:
		control.text = caption


func _loc(key: String, fallback: String) -> String:
	if GameSession.assets != null:
		var value := str(GameSession.assets.localise_eu4(key))
		if not value.is_empty() and value != key:
			return value
	return tr(fallback)


func _apply() -> void:
	var levels := {}
	for channel: String in _sliders:
		var slider: Slider = _sliders[channel]
		levels[channel] = roundi(slider.ratio * 100.0)
	var resolution := _resolutions[_resolution_index]
	if resolution == CURRENT_SCREEN:
		resolution = AppSettings.current_screen_size()
	var error := AppSettings.save_and_apply(WINDOW_MODES[_mode_index], _vsync.button_pressed, resolution, levels,
		_draft_gui_scale, _draft_reflections if _reflections_value != null else null)
	if error == OK:
		queue_free()
		return
	var message := _loc("SM_WP", "AUG_SETTINGS_WRITE_FAILURE") + "\n" + error_string(error)
	if _gui != null:
		var title := _loc("SM_SETTINGS", "Settings")
		if STOCK_DIALOG.open(self, title, message) == null:
			var dialog := AcceptDialog.new()
			dialog.process_mode = Node.PROCESS_MODE_ALWAYS
			dialog.title = title
			dialog.dialog_text = message
			add_child(dialog)
			dialog.confirmed.connect(dialog.queue_free)
			dialog.canceled.connect(dialog.queue_free)
			dialog.popup_centered()
	else:
		_error.text = message
