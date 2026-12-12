# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const Progress := preload("res://ui/runtime/ui_progress.gd")
const Dialog := preload("res://scenes/save/stock_dialog.gd")
const PENALTY_FRAME := 5

var _view: UiView
var _drawer: Control
var _bar: TextureProgressBar
var _rows: Array
var _selected := ""
var _current: Dictionary
var _goto: Callable


func _init(view: UiView, jump: Callable) -> void:
	_view = view
	_goto = jump
	_drawer = view.get_control("institutions_window")
	_drawer.hide()
	view.get_control_in(_drawer, "bg").mouse_filter = Control.MOUSE_FILTER_STOP
	_bar = Progress.attach(view.get_control("country_progress"), GameSession.ui_font_cache)
	_bar.step = 0.001
	view.bind_button("show_institutions", _toggle)
	view.bind_button("back_button", _toggle)
	view.bind_button("goto_origin", _jump)
	view.bind_button("embrace_button", _embrace)
	view.set_tooltip("show_institutions", GameText.label("INSTITUTIONS"))


func _toggle() -> void:
	UiRuntime.set_window_shown(_drawer, not UiRuntime.is_window_shown(_drawer))


func _jump() -> void:
	_goto.call(_current.origin_province)


func _embrace() -> void:
	if not _current.get("can_embrace", false):
		return
	var result := await GameSession.dispatch_command("embrace_institution", {"institution": _selected})
	if not result.ok and is_instance_valid(_drawer):
		Dialog.open_notice(_drawer, GameText.label("INSTITUTIONS"), result.message)


func present(data: Dictionary) -> void:
	_rows = data.get("institutions", [])
	_view.set_disabled("show_institutions", _rows.is_empty())
	if _rows.is_empty():
		return
	for key: String in ["global_institution_spread", "embracement_cost"]:
		var slot := "mod_institution_spread" if key == "global_institution_spread" else "mod_embracement_cost"
		_view.set_text(slot, data[key])
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control(slot), data[key + "_tooltip"])
	if not _rows.any(func(item: Dictionary) -> bool: return item.id == _selected):
		_selected = _rows.front().id
		for item: Dictionary in _rows:
			if item.spawned and not item.embraced:
				_selected = item.id
				break
	_select(_selected)


func _select(id: String) -> void:
	_selected = id
	_view.bind_keyed_list("institutions", "countrytechnologyview_institution", _rows, "id", _tab)
	UiListController.fit_template_overlap(_view.get_control("institutions"), null)
	var item := _current
	_view.set_text_in_any(_drawer, ["name"], item.name)
	var bonus := "\n".join(item.bonus)
	_view.set_text("when_embraced", bonus)
	GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control("when_embraced"), bonus)
	_view.set_visible("institution_red_banner", not item.embraced)
	_view.set_text("country_progress_label", "%.1f%%" % item.coverage)
	_bar.value = item.coverage
	_view.set_disabled("goto_origin", item.origin_province <= 0)
	var origin := GameSession.assets.localisation_source("ORIGIN_PROVINCE").replace("$NAME$", item.origin_name)
	_view.set_text("origin", origin if item.spawned else "")
	_view.set_tooltip("goto_origin", item.origin_name + " " + item.origin_date)
	_view.set_disabled("embrace_button", not item.can_embrace)
	_view.set_text("embrace_cost", str(item.embrace_cost) + " ¤" if item.embrace_cost != null else "")
	for slot in ["embrace_button", "country_progress", "spread_info_icon"]:
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control(slot), item.tooltip)


func _tab(row: Control, item: Dictionary) -> void:
	var active: bool = item.id == _selected
	if active:
		_current = item
	var button := _view.get_control_in(row, "item_button") as Button
	var sprite := "GFX_institution_tab_" + str(item.id)
	var icon := GameSession.ui_font_cache.inline_icon(sprite, 2 if active else 1)
	if icon != null and not is_same(button.get_meta("institution_art", false), icon):
		button.set_meta("institution_art", icon)
		var style := StyleBoxTexture.new()
		style.texture = icon
		for state in ["normal", "hover", "pressed", "focus"]:
			button.add_theme_stylebox_override(state, style)
		var declared: Vector2 = button.get_meta("eu4_box")
		button.custom_minimum_size = Vector2(declared.x if declared.x > 0 else icon.get_width(),
			declared.y if declared.y > 0 else icon.get_height())
		button.size = button.custom_minimum_size
		row.custom_minimum_size = button.size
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
