# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal vote_chosen(candidate: String)

const SOURCE := "interface/hre_vote.gui"
const ROOT := "hre_vote_box"
const ENTRY := "hre_vote_entry"
const LIST := "domestictext_relationlist"
const REUSE_SHIELD := "GFX_shield_small"

var _runtime: UiRuntime
var _view: UiView
var _window: Control
var _original := false
var _directory := ""
var _flags: UiFlagCache
var _window_shown := false
var _sort_relation := false
var _data: Dictionary = {}
var _candidates: Array = []


func setup(directory: String) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_directory = directory
	_runtime = UiRuntime.new()
	_runtime.responsive = true
	add_child(_runtime)
	var loaded := GameSession.assets.load_ui_document(directory, SOURCE) if not directory.is_empty() else {}
	if loaded.get("ok", false) and not loaded.document.is_empty():
		_original = _mount_original(loaded.document)
	if not _original:
		_mount_fallback()
	_view = _runtime.view
	_window = _runtime.focus if _original else _view.get_control("hre_vote_fallback")
	_flags = UiFlagCache.new(GameSession.assets)
	var relation_list := _view.get_control(LIST)
	var cancel := _view.get_control("cancel")
	if relation_list is UiBuilder.STOCK_LIST and cancel != null:
		relation_list.clip_above(cancel)
	if _view.has_control("cancel"):
		_view.bind_button("cancel", close)
	if _view.has_control("sortby_nation_button"):
		_view.bind_button("sortby_nation_button", _sort_by.bind(false))
	if _view.has_control("sortby_relation_button"):
		_view.bind_button("sortby_relation_button", _sort_by.bind(true))
	if _window != null:
		UiRuntime.set_window_shown(_window, false)
		_window.mouse_filter = Control.MOUSE_FILTER_STOP


func _mount_original(source: Dictionary) -> bool:
	if not source.get("templates", {}).has_all([ROOT, ENTRY]):
		return false
	var window: Dictionary = source.templates[ROOT].duplicate(true)
	var document: Dictionary = source.duplicate()
	document.roots = UiBuilder.direct_markers(source.roots).values() + [window]
	document.coordinate_space = "baseline_1080"
	GameSession.ui_font_cache.use_directory(_directory)
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_runtime.show_window(ROOT)
	_view = _runtime.view if _view == null else _view
	_runtime.focus.mouse_filter = Control.MOUSE_FILTER_STOP
	return true


func _mount_fallback() -> void:
	var item := UiSpec.button("vote_row", {"text": ""})
	_runtime.open_spec(UiSpec.document("hre_vote_fallback", [
		UiSpec.panel("hre_vote_fallback", {"gap": 6, "padding": [14, 14, 14, 14], "theme_token": "panel.card"}, [
			UiSpec.text("vote_title", {"text": GameText.label("CAST_ELECTORAL_VOTE")}),
			UiSpec.row("vote_sort_row", {"gap": 6}, [
				UiSpec.button("sortby_nation_button", {"text": GameText.label("DOMESTIC_NATION")}),
				UiSpec.button("sortby_relation_button", {"text": GameText.label("DOMESTIC_RELATION")}),
			]),
			UiSpec.list("domestictext_relationlist", {"min_size": Vector2(300, 220), "item_template": item}),
			UiSpec.button("cancel", {"text": GameText.label("GOTO_CANCEL")}),
		]),
	], {"vote_row": item}), GameSession.ui_font_cache)
	_view = _runtime.view
	var panel := _view.get_control("hre_vote_fallback")
	if panel != null:
		panel.set_anchors_and_offsets_preset(Control.PRESET_CENTER, Control.PRESET_MODE_MINSIZE)
		panel.grow_horizontal = Control.GROW_DIRECTION_BOTH
		panel.grow_vertical = Control.GROW_DIRECTION_BOTH
		panel.mouse_filter = Control.MOUSE_FILTER_STOP


func open(data: Dictionary) -> void:
	if _window == null:
		return
	_data = data
	_candidates = []
	for candidate: Variant in data.get("vote_candidates", []):
		if candidate is Dictionary:
			_candidates.append(candidate)
	_sort_relation = false
	_window_shown = true
	UiRuntime.set_window_shown(_window, true)
	_layout_window()
	_present()


func close() -> void:
	if _window == null or not _window_shown:
		return
	_window_shown = false
	UiRuntime.set_window_shown(_window, false)
	GameSession.ui_tooltip_manager.end_hover_within(self)


func is_open() -> bool:
	return _window_shown and _window != null and UiRuntime.is_window_shown(_window)


func handle_key(event: InputEvent) -> bool:
	if not is_open():
		return false
	if event.is_action_pressed("ui_cancel") or (
			event is InputEventKey and event.pressed and not event.echo and event.keycode == KEY_ESCAPE):
		close()
		return true
	return false


func layout(extent: Vector2, factor: float) -> void:
	if _original and _window_shown:
		_runtime.fit_window(extent, factor)


func _layout_window() -> void:
	if _original:
		var extent := get_viewport_rect().size
		if extent.x > 1.0 and extent.y > 1.0:
			_runtime.fit_window(extent, AppSettings.gui_scale)


func _sort_by(relation: bool) -> void:
	_sort_relation = relation
	_present()


func _sorted_candidates() -> Array:
	var items := _candidates.duplicate()
	items.sort_custom(func(left: Dictionary, right: Dictionary) -> bool:
		if _sort_relation:
			var ls := int(left.get("score", 0))
			var rs := int(right.get("score", 0))
			if ls != rs:
				return ls > rs
		var ln := str(left.get("name", left.get("id", ""))).to_lower()
		var rn := str(right.get("name", right.get("id", ""))).to_lower()
		if ln != rn:
			return ln < rn
		return str(left.get("id", "")) < str(right.get("id", "")))
	return items


func _present() -> void:
	if _view == null or not _window_shown:
		return
	var items := _sorted_candidates()
	if _original:
		if _view.has_control(LIST):
			_view.bind_keyed_list(LIST, ENTRY, items, "id", _bind_candidate)
	else:
		if _view.has_control(LIST):
			_view.bind_keyed_list(LIST, "vote_row", items, "id", _bind_fallback_candidate)


func _bind_candidate(row: Control, item: Dictionary, _fresh: bool) -> void:
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	row.custom_minimum_size = Vector2(box.x if box.x > 0.0 else row.size.x,
		box.y if box.y > 0.0 else row.size.y)
	var tag := str(item.get("id", ""))
	row.set_meta("candidate_tag", tag)
	var shield := _view.get_control_in(row, "hre_vote_shield") as BaseButton
	if shield != null:
		var texture := _flags.bind_button(shield, _directory, tag,
			str(shield.get_meta("eu4_sprite", REUSE_SHIELD)))
		if texture != null:
			var declared: Vector2 = shield.get_meta("eu4_box", Vector2.ZERO)
			shield.size = Vector2(
				declared.x if declared.x > 0.0 else float(texture.get_width()),
				declared.y if declared.y > 0.0 else float(texture.get_height()))
		if texture == null:
			shield.icon = null
		_bind_press(shield, _choose_from_row.bind(row))
	var chosen := bool(item.get("voted", false))
	var name_text := str(item.get("name", tag))
	if chosen:
		name_text = "★ " + name_text
	_view.set_text_in_any(row, ["name"], name_text)
	_view.set_text_in_any(row, ["value"], str(item.get("score_text", "")))
	var tip := str(item.get("tooltip", ""))
	for control: Variant in [row, shield, _view.get_control_in(row, "name"), _view.get_control_in(row, "value")]:
		if control != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tip)


func _bind_fallback_candidate(row: Control, item: Dictionary, _fresh: bool) -> void:
	var button := row as Button
	if button == null:
		return
	var tag := str(item.get("id", ""))
	var label := str(item.get("name", tag))
	if bool(item.get("voted", false)):
		label = "★ " + label
	var score := str(item.get("score_text", ""))
	button.text = label if score.is_empty() else "%s  %s" % [label, score]
	GameSession.ui_tooltip_manager.set_text_tooltip(button, str(item.get("tooltip", "")))
	_bind_press(button, _choose.bind(tag))


func _choose_from_row(row: Control) -> void:
	_choose(str(row.get_meta("candidate_tag", "")))


func _choose(tag: String) -> void:
	if tag.is_empty():
		return
	vote_chosen.emit(tag)


func _bind_press(button: BaseButton, handler: Callable) -> void:
	var key := "hre_vote_press_handler"
	if button.has_meta(key):
		var previous: Callable = button.get_meta(key)
		if previous.is_valid() and button.pressed.is_connected(previous):
			button.pressed.disconnect(previous)
	if not button.pressed.is_connected(handler):
		button.pressed.connect(handler)
	button.set_meta(key, handler)
