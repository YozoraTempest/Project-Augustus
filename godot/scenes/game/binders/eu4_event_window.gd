# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal province_requested(province_id: int)

const Drag := preload("res://ui/runtime/ui_window_drag.gd")
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const WINDOW := "EventWindow"
const ENTRY := "event_option_entry"
const BUTTON := "event_option_button"
const LIST := "event_option_listbox"
const GOTO := "event_goto_province"

var _runtime := UiRuntime.new()
var _original := false
var _instance := 0
var _epoch := -1
var _province := 0


func setup(directory: String, hud: Control) -> void:
	hide()
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	add_child(_runtime)
	if not directory.is_empty():
		var loaded := GameSession.assets.load_ui_document(directory, "interface/eventwindow.gui")
		if loaded.ok and loaded.document.templates.has_all([WINDOW, ENTRY]):
			_mount(loaded.document, directory)
	if not _original:
		_mount_fallback()
	_runtime.view.bind_button(GOTO, _go_to)
	_epoch = GameSession.session.get_ui_read_version().epoch
	_runtime.watch_refresh(self, hud, _matches, _refresh, 0, false)


func _mount(source: Dictionary, directory: String) -> void:
	var document := source.duplicate()
	document.roots = UiBuilder.direct_markers(source.roots).values() + [source.templates[WINDOW]]
	document.coordinate_space = "baseline_1080"
	GameSession.ui_font_cache.use_directory(directory)
	_runtime.responsive = true
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_runtime.show_window(WINDOW)
	var view := _runtime.view
	var middle := view.get_control("event_bg_middle") as TextureRect
	if middle == null or middle.texture == null:
		return
	_original = true
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_runtime.focus.mouse_filter = Control.MOUSE_FILTER_STOP
	view.get_control("Background").mouse_filter = Control.MOUSE_FILTER_IGNORE
	Drag.attach(_runtime.focus, view.get_control("Title"))
	var description := view.get_control("Description") as RichTextLabel
	var builder := UiBuilder.new()
	builder.assets = _runtime.font_cache
	builder.enable_stock_text_scroll(description)
	# The stock bottom and option list are relative to the end of the text area.
	var bottom := view.get_control("event_bg_bottom")
	var text_end := description.get_rect().end.y
	middle.stretch_mode = TextureRect.STRETCH_TILE
	middle.size.y = text_end - middle.position.y
	bottom.position.y += text_end
	view.get_control(LIST).position += Vector2(0, text_end) + _runtime.position_marker("event_option_start", null, Vector2.ZERO)
	resized.connect(_fit)
	AppSettings.gui_scale_changed.connect(_fit)
	_fit()


func _fit() -> void:
	var extent := _runtime.focus.size
	var factor := minf(AppSettings.gui_scale, minf(size.x / extent.x, size.y / extent.y))
	_runtime.fit_window(size, factor)


func _mount_fallback() -> void:
	_runtime.responsive = false
	mouse_filter = Control.MOUSE_FILTER_STOP
	_runtime.open_spec(UiSpec.document("event", [UiSpec.panel(WINDOW, {"gap": 10, "padding": [16, 16, 16, 16]}, [
		UiSpec.text("Title", {"theme_token": "text.heading"}),
		UiSpec.text("Description", {"min_size": Vector2(440, 120)}),
		UiSpec.button(GOTO, {"text": tr("AUG_EVENT_GOTO")}),
		UiSpec.list(LIST, {"min_size": Vector2(440, 160)}),
	])], {ENTRY: UiSpec.button(BUTTON)}))
	_runtime.show_window(WINDOW)
	_runtime.focus.set_anchors_and_offsets_preset(Control.PRESET_CENTER)
	_runtime.focus.grow_horizontal = Control.GROW_DIRECTION_BOTH
	_runtime.focus.grow_vertical = Control.GROW_DIRECTION_BOTH
	var description := _runtime.view.get_control("Description") as RichTextLabel
	description.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART


func _matches(change: Dictionary) -> bool:
	return change.reset or (change.domains & AugustusSession.DIRTY_SCRIPT) != 0


func _refresh(change: Dictionary) -> void:
	var queue := GameSession.session.get_pending_events()
	if change.get("reset", false) and _epoch != change.epoch:
		_instance = 0
		_epoch = change.epoch
	if queue.is_empty():
		UiRuntime.set_window_shown(self, false, _runtime.focus)
		return
	var ev: Dictionary = queue.front()
	if ev.instance_id != _instance:
		_instance = ev.instance_id
		if not GameSession.session.is_network_game() and not GameSession.get_player_country().is_empty():
			GameSession.session.set_game_paused(true)
		_runtime.view.get_control(LIST).scroll_vertical = 0
		_runtime.view.get_control("Description").scroll_to_line(0)
	_province = ev.province
	var view := _runtime.view
	view.set_text("Title", ev.title + (" (1/%d)" % queue.size() if queue.size() > 1 else ""))
	view.set_text("Description", ev.desc)
	view.set_visible(GOTO, _province > 0)
	if _original:
		var icon := view.get_control("event_picture") as TextureRect
		var picture := _runtime.font_cache.texture_for(ev.picture)
		if picture == null:
			picture = _runtime.font_cache.texture_for("GFX_event_event_test")
		icon.texture = picture
		Layout.fit_intrinsic_art(icon, picture)
	view.bind_keyed_list(LIST, ENTRY, ev.options, "index", _bind_option)
	UiRuntime.set_window_shown(self, true, _runtime.focus)


func _bind_option(row: Control, option: Dictionary) -> void:
	row.set_meta("option_index", int(option.index))
	if not row.has_meta("event_bound"):
		var binding := UiView.new(row, null, _runtime)
		if _original:
			row.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
			row.custom_minimum_size = row.size
			binding.set_visible("event_option_goto_button", false)
			UiView.capture_row_defaults(row)
		# bind_button connections are cleared on checkout. This one belongs to the row.
		var button := binding.get_control(BUTTON) as BaseButton
		button.pressed.connect(func() -> void: _resolve(row.get_meta("option_index")))
		row.set_meta("event_bound", binding)
	var view: UiView = row.get_meta("event_bound")
	view.set_button_text(BUTTON, option.label)
	view.set_disabled(BUTTON, not option.enabled or GameSession.get_player_country().is_empty())
	view.set_tooltip_ref(BUTTON, "event_option", {"instance_id": _instance, "option_index": option.index})


func _go_to() -> void:
	province_requested.emit(_province)


func _resolve(index: int) -> void:
	GameSession.dispatch_command("resolve_event_option", {"instance_id": _instance, "option_index": index})
