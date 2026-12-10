# SPDX-License-Identifier: GPL-3.0-only
extends CanvasLayer

const PANEL_SIZE := Vector2(722, 528)
const STOCK_WINDOW := "menu_settings_ingame"
const PAGE_NAMES := ["GAME", "VIDEO", "AUDIO", "CONTROLS", "ACCESSIBILITY"]
const VOLUMES := {"mastervolume_slider": "master", "effectvolume_slider": "effects", "musicvolume_slider": "music"}
const WINDOW_MODES := [Window.MODE_WINDOWED, Window.MODE_FULLSCREEN]
const CURRENT_SCREEN := Vector2i(-1, -1)
const VIDEO_ROWS := ["SM_GUI_SCALE", "SM_TREES", "SM_SHADOWS", "SM_REFLECTIONS", "SM_PARTICLES"]

var _gui: UiRuntime
var _stock: Control
var _pages: Array[Control] = []
var _tabs: Array[Button] = []
var _sliders: Dictionary = {}
var _resolutions: Array[Vector2i] = [Vector2i.ZERO]
var _resolution_index := 0
var _mode_index := 0
var _draft_gui_scale := 1.0
var _vsync: BaseButton
var _mode_value: Control
var _resolution_value: Control
var _gui_scale_value: Control
var _error: Label
var _previous_focus: Control
var _initial_focus: Button
var _previous_paused := false
var _opened := false
var _panel_size := PANEL_SIZE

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
	var available := _modal.size - Vector2(20, 20)
	var factor := maxf(0.1, minf(1.25 * AppSettings.gui_scale, minf(available.x / _panel_size.x, available.y / _panel_size.y)))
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
	if not result.ok or not result.document.templates.has(STOCK_WINDOW):
		return false

	var document: Dictionary = result.document.duplicate()
	var stock: Dictionary = document.templates[STOCK_WINDOW].duplicate(true)
	# All five in-game backdrops start at (-247, -69) relative to this root.
	var layout: Dictionary = stock.layout.mode
	layout.position = {"x": 247, "y": 69}
	layout.show_position = null
	layout.anchor = "UPPER_LEFT"
	document.coordinate_space = "baseline_1080"
	document.roots = [stock]
	document.templates = {"settings_item": document.templates["settings_item"]}
	var cache := GameSession.ui_font_cache
	cache.use_directory(directory)
	_gui = UiRuntime.new()
	_panel.add_child(_gui)
	_gui.open_spec(document, cache)
	_stock = _gui.find_named(STOCK_WINDOW)
	for tail: String in PAGE_NAMES:
		var page := _gui.find_named("menu_settings_" + tail)
		var background := _gui.find_named("menu", page) as TextureRect
		if page == null or background == null or background.texture == null:
			_gui.free()
			_gui = null
			_pages.clear()
			return false
		_pages.append(page)
	for index in PAGE_NAMES.size():
		var tab := _gui.find_named("settings_tab_%d" % (index + 1)) as Button
		tab.pressed.connect(_select_tab.bind(index))
		_tabs.append(tab)
	_initial_focus = _tabs[0]

	_bind(_gui.find_named("BackButton") as Button, queue_free)
	_bind(_gui.find_named("ApplyButton") as Button, _apply)
	_error = _label(_panel, "", Rect2(115, 458, 492, 48))
	_error.modulate = Color(1, 0.7, 0.62)
	_error.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART

	for page in _pages:
		_disable_page(page)
	_gui.find_named("allow_coop_title", _pages[0]).size.y = 36
	_value(_gui.find_named("autosave_value", _pages[0]), _loc("NEVER", "Never"))
	for stem in ["visual_alerts", "large_fonts", "text_to_speech", "speech_to_text", "speech_to_text_shortcat_state"]:
		_value(_gui.find_named(stem + "_value", _pages[4]), _loc("NO", "NO"))
	_setup_stock_video()
	var grip: Texture2D = cache.texture_for("GFX_settings_scroll_drager_blue")
	if grip != null:
		var cropped := AtlasTexture.new()
		cropped.atlas = grip
		# The sprite includes 7 transparent pixels above the 16×16 knob.
		cropped.region = Rect2(0, 7, 16, 16)
		grip = cropped
	for page in [_pages[1], _pages[2], _pages[3]]:
		for slider in page.find_children("*", "HSlider", true, false):
			_skin_slider(slider, page == _pages[2], grip)
	for control: String in VOLUMES:
		var slider := _gui.find_named(control, _pages[2]) as Slider
		if slider != null:
			_setup_volume(slider, VOLUMES[control])
	_select_tab(0)
	return true


func _select_tab(index: int) -> void:
	for i in _pages.size():
		_pages[i].visible = i == index
		var tab := _tabs[i]
		var sheet: Texture2D = tab.get_meta("eu4_sprite_sheet")
		# Frame 1 is the active tab; frame 2 is the tab behind the lower border.
		var style := _gui.font_cache.frame_style(sheet, 2, 0 if i == index else 1)
		for state in ["normal", "hover", "pressed"]:
			tab.add_theme_stylebox_override(state, style)
		_focus_outline(tab)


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
	_build_video_rows(page)
	var rate := DisplayServer.screen_get_refresh_rate(get_window().current_screen)
	_value(_gui.find_named("refreshrate_value", page), "%.1f Hz" % rate if rate > 0 else "-")
	_value(_gui.find_named("multisample_value", page), "-")
	var gamma := _gui.find_named("gamma_slider", page) as Slider
	gamma.position = Vector2(80, 209)
	gamma.size.x = 163
	gamma.set_value_no_signal(50.0)
	for prefix in ["decrease_", "increase_"]:
		var button := _gui.find_named(prefix + "multisample_button", page).duplicate(0) as Button
		button.set_meta("eu4_name", prefix + "gamma_button")
		button.position.y = 205
		page.add_child(button)
	var toggle := Button.new()
	toggle.name = "VSync"
	toggle.toggle_mode = true
	toggle.position = Vector2(55, 251)
	toggle.size = Vector2(26, 26)
	page.add_child(toggle)
	_style_checkbox(toggle, "GFX_checkbox_gold_32")
	var label := _label(page, "Vertical sync", Rect2(87, 251, 122, 26))
	label.horizontal_alignment = HORIZONTAL_ALIGNMENT_LEFT
	label.add_theme_font_override("font", _gui.font_cache.font_for("vic_18"))
	_vsync = toggle
	_vsync.set_pressed_no_signal(AppSettings.vsync_enabled)


func _build_video_rows(page: Control) -> void:
	var slot := _gui.find_named("settings_listbox", page)
	slot.hide()
	for index in VIDEO_ROWS.size():
		var key: String = VIDEO_ROWS[index]
		var row := _gui.instance_template("settings_item", page)
		row.name = key
		row.position = slot.position + Vector2(0.0, index * row.size.y)
		var caption := _gui.find_named("settings_item_label", row) as RichTextLabel
		var value := _gui.find_named("settings_item_value", row) as RichTextLabel
		caption.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		value.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		value.position.x = 160
		value.size.x = 40
		_value(caption, _loc(key, ["GUI Scale (TEST)", "Trees", "Shadows", "Reflections", "Particles"][index]))
		_disable_page(row)
		if index == 0:
			_gui_scale_value = value
			caption.modulate = Color.WHITE
			value.modulate = Color.WHITE
			_bind(_gui.find_named("decrease_settings_item_button", row) as Button, _step_gui_scale.bind(-0.1))
			_bind(_gui.find_named("increase_settings_item_button", row) as Button, _step_gui_scale.bind(0.1))
		else:
			_value(value, "-")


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


func _skin_slider(slider: Slider, baked_track: bool, grip: Texture2D) -> void:
	if baked_track and grip != null:
		# audio_settings_bg.dds: all four tracks span x=338–529, starting 15 px below the authored slider top.
		slider.position = Vector2(120.0 - grip.get_width() / 2.0, slider.position.y + 15.0 - grip.get_height() / 2.0)
		slider.size = Vector2(191.0 + grip.get_width(), grip.get_height())
		var empty := StyleBoxEmpty.new()
		for state in ["slider", "grabber_area", "grabber_area_highlight"]:
			slider.add_theme_stylebox_override(state, empty)
	else:
		var track := _gui.font_cache.texture_for("yearslider_background")
		if track != null:
			var style := StyleBoxTexture.new()
			style.texture = track
			for state in ["slider", "grabber_area", "grabber_area_highlight"]:
				slider.add_theme_stylebox_override(state, style)
	if grip != null:
		for state in ["grabber", "grabber_highlight", "grabber_disabled"]:
			slider.add_theme_icon_override(state, grip)


func _setup_volume(slider: Slider, channel: String) -> void:
	slider.min_value = 0
	slider.max_value = 100
	slider.step = 1
	slider.editable = true
	slider.mouse_filter = Control.MOUSE_FILTER_STOP
	slider.focus_mode = Control.FOCUS_ALL
	slider.modulate = Color.WHITE
	slider.tooltip_text = ""
	slider.set_value_no_signal(AppSettings.audio_levels[channel])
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
			["Vertical sync", 156], [_loc("SM_GUI_SCALE", "GUI Scale (TEST)"), 199],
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
		CURRENT_SCREEN: _value(_resolution_value, "Current screen")
		_: _value(_resolution_value, "%d x %d" % [resolution.x, resolution.y])


func _step_gui_scale(step: float) -> void:
	_draft_gui_scale = snappedf(clampf(_draft_gui_scale + step, AppSettings.GUI_SCALE_MIN, AppSettings.GUI_SCALE_MAX), 0.1)
	_value(_gui_scale_value, "%.1f" % _draft_gui_scale)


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
	return fallback


func _apply() -> void:
	var levels := {}
	for channel: String in _sliders:
		levels[channel] = int(_sliders[channel].value)
	var resolution := _resolutions[_resolution_index]
	if resolution == CURRENT_SCREEN:
		resolution = AppSettings.current_screen_size()
	var error := AppSettings.save_and_apply(WINDOW_MODES[_mode_index], _vsync.button_pressed, resolution, levels, _draft_gui_scale)
	_error.text = ""
	if error == OK:
		_fit()
	elif _gui != null:
		_error.text = _loc("SM_WP", "Could not save settings.") + "\n" + error_string(error)
	else:
		_error.text = "Could not save settings: " + error_string(error)
