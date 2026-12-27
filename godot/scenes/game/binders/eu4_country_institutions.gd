# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const UiValue := preload("res://ui/runtime/ui_value.gd")
const Progress := preload("res://ui/runtime/ui_progress.gd")
const PENALTY_FRAME := 5

var _view: UiView
var _drawer: Control
var _bar: TextureProgressBar
var _rows: Array
var _selected := ""
var _map_id := ""
var _current: Dictionary
var _goto: Callable
var _map: Callable


func _init(view: UiView, jump: Callable, map_requested: Callable) -> void:
	_view = view
	_goto = jump
	_map = map_requested
	_drawer = view.get_control("institutions_window")
	_drawer.hide()
	_bar = Progress.attach(view.get_control("country_progress"), GameSession.ui_font_cache)
	if _bar != null:
		_bar.step = 0.001
	var bonus := view.get_control("when_embraced") as RichTextLabel
	if bonus != null:
		bonus.fit_content = true
	view.bind_button("show_institutions", _toggle)
	view.bind_button("back_button", close)
	view.bind_button("goto_origin", _jump)
	view.bind_button("embrace_button", _embrace)
	view.set_disabled("show_institutions", true)
	view.set_tooltip("show_institutions", GameText.label("SHOW_INSTITUTIONS"))


func _toggle() -> void:
	if UiRuntime.is_window_shown(_drawer):
		close()
	elif not _current.is_empty():
		_view.set_visible("tables", false)
		UiRuntime.set_window_shown(_drawer, true)
		_request_map(_selected)


func close() -> void:
	if not UiRuntime.is_window_shown(_drawer):
		return
	UiRuntime.set_window_shown(_drawer, false)
	_view.set_visible("tables", true)
	_request_map("")


func _request_map(id: String) -> void:
	if id != _map_id:
		_map_id = id
		_map.call(id)


func _jump() -> void:
	_goto.call(_current.origin_province)


func _embrace() -> void:
	if not _current.get("can_embrace", false):
		return
	await GameSession.dispatch_command("embrace_institution", {"institution": _selected})


func present(data: Dictionary) -> void:
	_rows = data.get("institutions", [])
	_view.set_disabled("show_institutions", _rows.is_empty())
	if _rows.is_empty():
		_current.clear()
		close()
		return
	_view.set_text("country_progress_label", data.presence_label)
	for key: String in ["global_institution_spread", "embracement_cost"]:
		var slot := "mod_institution_spread" if key == "global_institution_spread" else "mod_embracement_cost"
		_view.set_text(slot, data[key])
		for control: String in [slot, slot + "_icon"]:
			GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control(control), data[key + "_tooltip"])
	if not _rows.any(func(item: Dictionary) -> bool: return item.id == _selected):
		_selected = _rows.front().id
		for item: Dictionary in _rows:
			if item.spawned and not item.embraced:
				_selected = item.id
				break
	_select(_selected)


func _select(id: String) -> void:
	var index := _rows.find_custom(func(row: Dictionary) -> bool: return row.id == id)
	if index < 0:
		return
	_selected = id
	_current = _rows[index]
	_view.bind_keyed_list("institutions", "countrytechnologyview_institution", _rows, "id", _tab)
	UiListController.fit_template_overlap(_view.get_control("institutions"), null)
	var item := _current
	_view.set_text_in_any(_drawer, ["name"], item.name)
	var bonus := "\n".join(item.bonus)
	_view.set_text("when_embraced", bonus)
	GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control("when_embraced"), bonus)
	var state_key := "EMBRACED" if item.embraced else "WHEN_EMBRACED"
	var state := GameSession.assets.localisation_source(state_key)
	if state.is_empty():
		state = tr(state_key)
	_view.set_text("when_embraced_label", (UiValue.highlight(state) if item.embraced else state) + ":")
	if _bar != null:
		_bar.value = item.coverage
	var has_origin: bool = item.origin_province > 0
	_view.set_visible("goto_origin", has_origin)
	_view.set_visible("spread_info_icon", item.spawned)
	var origin := item.display_year as String
	if has_origin:
		origin = GameSession.assets.localisation_source("ORIGIN_PROVINCE").replace("$NAME$", item.origin_name)
	_view.set_text("origin", origin)
	_view.set_tooltip("origin", item.origin_date if has_origin else GameText.label("DATE_EARLIERST_FOR_INSTI"))
	_view.set_tooltip("goto_origin", item.origin_name)
	_view.set_visible("embrace_button", not item.embraced)
	_view.set_disabled("embrace_button", not item.can_embrace)
	_view.set_text("embrace_cost", str(item.embrace_cost) + " ¤" if item.embrace_cost != null else "")
	for slot in ["embrace_button", "country_progress", "country_progress_frame", "spread_info_icon"]:
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control(slot), item.tooltip)
	if UiRuntime.is_window_shown(_drawer):
		_request_map(id)


func _tab(row: Control, item: Dictionary) -> void:
	var active: bool = item.id == _selected
	var button := _view.get_control_in(row, "item_button") as Button
	var cache := GameSession.ui_font_cache
	var sprite := "GFX_institution_tab_" + str(item.id)
	var icon := cache.inline_icon(sprite, 2 if active else 1)
	if icon == null:
		icon = cache.inline_icon("GFX_institution_tab_unknown", 2 if active else 1)
	if icon != null:
		button.set_meta("eu4_sprite_sheet", icon.atlas)
		button.set_meta("eu4_sprite_frames", int(icon.atlas.get_width() / icon.get_width()))
		_view.set_control_frame(button, 2 if active else 1)
		var declared: Vector2 = button.get_meta("eu4_box")
		button.custom_minimum_size = Vector2(declared.x if declared.x > 0 else icon.get_width(),
			declared.y if declared.y > 0 else icon.get_height())
		button.size = button.custom_minimum_size
		# 贴图左右伸出行槽；用模板声明的按钮偏移留出重叠边。
		row.custom_minimum_size = Vector2(maxf(1.0, button.size.x + 2.0 * minf(button.position.x, 0.0)), button.size.y)
		row.z_index = 1 if active else 0
	_view.bind_button_in_any(row, ["item_button"], _select.bind(item.id))
	GameSession.ui_tooltip_manager.set_text_tooltip(button, item.tooltip)


func required(row: Control, items: Array) -> void:
	_view.bind_keyed_list("required_institutions_box", "countrytechnologyview_requiredinstitution", items, "id", _required_icon, row)
	UiListController.fit_template_overlap(_view.get_control_in(row, "required_institutions_box"), null)


func _required_icon(row: Control, item: Dictionary) -> void:
	var icon := _view.get_control_in(row, "item_icon") as TextureRect
	icon.texture = GameSession.ui_font_cache.inline_icon("GFX_tech_institution_" + str(item.id), PENALTY_FRAME)
	row.custom_minimum_size = row.size
	GameSession.ui_tooltip_manager.set_text_tooltip(icon, item.tooltip)
