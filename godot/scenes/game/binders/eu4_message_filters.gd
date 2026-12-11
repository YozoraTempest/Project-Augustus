# SPDX-License-Identifier: GPL-3.0-only
extends UiRuntime

signal selection_changed

const SOURCE := "interface/msg_filters.gui"
const WINDOW := "message_filters"
const ENTRY := "message_filters_entry"
const LIST := "countries_listbox"
const GROUPS := {
	"bestguess": "interesting", "enemies": "enemy", "allies": "ally",
	"neighbours": "neighbor", "north_america": "north_america", "south_america": "south_america",
	"europe": "europe", "africa": "africa", "asia": "asia", "oceania": "oceania",
}

var _window: Control
var _list: ScrollContainer
var _close_button: Button
var _flags: UiFlagCache
var _directory: String
var _countries: Array = []
var _selected: Dictionary[String, bool] = {}
var _custom := false
var _sort_selected := false


func setup(directory: String, flags: UiFlagCache) -> bool:
	var loaded := GameSession.assets.load_ui_document(directory, SOURCE)
	if not loaded.ok or not loaded.document.templates.has_all([WINDOW, ENTRY]):
		return false
	var document: Dictionary = loaded.document.duplicate()
	document.coordinate_space = "baseline_1080"
	document.roots = [document.templates[WINDOW]]
	responsive = true
	open_spec(document, GameSession.ui_font_cache)
	_window = view.get_control(WINDOW)
	_list = view.get_control(LIST) as ScrollContainer
	_close_button = view.get_control("close_button") as Button
	var background := view.get_control("background") as TextureRect
	var entry := top_level_template(ENTRY)
	if background == null or background.texture == null or _list == null or _close_button == null \
			or not view.get_control_in(entry, "entry_bg") is Button \
			or not view.get_control_in(entry, "country_name") is RichTextLabel:
		return false
	background.mouse_filter = MOUSE_FILTER_STOP
	_flags = flags
	_directory = directory
	_window.hide()
	var key := OS.find_keycode_from_string(str(_close_button.get_meta("eu4_shortcut", "")))
	if key != KEY_NONE:
		var shortcut := InputEventKey.new()
		shortcut.keycode = key
		_close_button.shortcut = Shortcut.new()
		_close_button.shortcut.events = [shortcut]
	_close_button.pressed.connect(close)
	view.bind_button("filter_deselect", _deselect)
	view.set_tooltip("filter_deselect", _loc("MSG_FILTER_TOOLTIP_DESELECT"))
	for definition: Dictionary in document.roots[0].children:
		if definition.name in ["sort_name", "sort_selected"]:
			_setup_sort(definition)
	for group: String in GROUPS:
		var button := view.get_control("filter_" + group) as Button
		if button == null:
			continue
		var key_suffix := group.to_upper() if group in ["bestguess", "enemies", "allies", "neighbours"] else "CONTINENT"
		button.tooltip_text = "%s\n%s" % [_loc("MSG_FILTER_TOOLTIP_" + key_suffix), _loc("MSG_FILTER_TOOLTIP_DELAYED")]
		button.button_mask = MOUSE_BUTTON_MASK_LEFT | MOUSE_BUTTON_MASK_RIGHT
		button.gui_input.connect(_capture_gesture.bind(button))
		button.pressed.connect(_apply_group.bind(group, button))
	return true


func toggle() -> void:
	if close():
		return
	_countries = GameSession.session.get_diplomatic_opinions(GameSession.get_player_country(), true)
	if not _custom:
		_selected.clear()
		for country: Dictionary in _countries:
			if country.interesting:
				_selected[country.tag] = true
	UiRuntime.set_window_shown(_window, true)
	_relist()


func close() -> bool:
	if not UiRuntime.is_window_shown(_window):
		return false
	UiRuntime.set_window_shown(_window, false)
	return true


func close_from_event(event: InputEvent) -> bool:
	return UiRuntime.is_window_shown(_window) and _close_button.shortcut != null \
		and _close_button.shortcut.matches_event(event) and close()


func bucket(message: Dictionary) -> int:
	if not _custom or message.bucket == 0:
		return int(message.bucket)
	return 1 if _selected.has(message.actor) or _selected.has(message.target) else 2


func _loc(key: String) -> String:
	return GameSession.assets.localise_eu4(key)


func _setup_sort(definition: Dictionary) -> void:
	var button := view.get_control(definition.name) as Button
	button.pressed.connect(_set_sort.bind(definition.name == "sort_selected"))
	var text := ""
	for segment: Dictionary in GameSession.assets.localise_rich_text(str(definition.style.text)):
		match segment.kind:
			"plain":
				text += segment.text
			"push_color":
				button.add_theme_color_override("font_color", Color8(segment.r, segment.g, segment.b))
	if not text.is_empty():
		button.text = text


func _set_sort(by_selection: bool) -> void:
	_sort_selected = by_selection
	_list.scroll_vertical = 0
	_relist()


func _relist() -> void:
	_countries.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		var a_selected := _selected.has(a.tag)
		var b_selected := _selected.has(b.tag)
		if _sort_selected and a_selected != b_selected:
			return a_selected
		var order := str(a.name).naturalnocasecmp_to(b.name)
		return a.tag < b.tag if order == 0 else order < 0
	)
	view.bind_keyed_list(LIST, ENTRY, _countries, "tag", _bind_country)


func _bind_country(row: Control, country: Dictionary) -> void:
	row.custom_minimum_size.y = (top_level_template(ENTRY).get_meta("eu4_box") as Vector2).y
	var button := view.get_control_in(row, "entry_bg") as Button
	var label := view.get_control_in(row, "country_name") as RichTextLabel
	var checked := _selected.has(country.tag)
	button.toggle_mode = true
	button.set_pressed_no_signal(checked)
	var texture: Texture2D = button.get_meta("eu4_sprite_sheet", null)
	if texture != null:
		var style := font_cache.frame_style(texture, int(button.get_meta("eu4_sprite_frames")), int(checked))
		for state: String in ["normal", "hover", "pressed", "hover_pressed", "focus"]:
			button.add_theme_stylebox_override(state, style)
	row.set_meta("message_country", country.tag)
	if not button.pressed.is_connected(_toggle_country.bind(row)):
		button.pressed.connect(_toggle_country.bind(row))
	label.clear()
	var flag := _flags.get_flag(_directory, country.tag, "GFX_flag_smallest")
	if flag != null:
		var height := mini(flag.get_height(), int(label.size.y))
		label.add_image(flag, roundi(float(height) * flag.get_width() / flag.get_height()), height)
		label.add_text(" ")
	label.add_text(country.name)


func _toggle_country(row: Control) -> void:
	var tag: String = row.get_meta("message_country")
	_toggle_selection(tag)
	_selection_updated()


func _deselect() -> void:
	_selected.clear()
	_selection_updated()


func _capture_gesture(event: InputEvent, button: Button) -> void:
	if event is InputEventMouseButton and event.pressed:
		var mode := "add" if event.button_index == MOUSE_BUTTON_RIGHT else ("toggle" if event.shift_pressed else "replace")
		button.set_meta("selection_mode", mode)


func _apply_group(group: String, button: Button) -> void:
	var mode := str(button.get_meta("selection_mode", "replace"))
	button.remove_meta("selection_mode")
	if mode == "replace":
		_selected.clear()
	var field: String = GROUPS[group]
	for country: Dictionary in _countries:
		if country.get(field, field in country.continents):
			if mode == "toggle":
				_toggle_selection(country.tag)
			else:
				_selected[country.tag] = true
	_selection_updated()


func _toggle_selection(tag: String) -> void:
	if not _selected.erase(tag):
		_selected[tag] = true


func _selection_updated() -> void:
	_custom = true
	_relist()
	selection_changed.emit()
