# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const ENTRY := "advisor_selection_entry"
const LIST := "court_select_slider"
const POWERS := ["adm", "dip", "mil"]

var _view: UiView
var _host: Control
var _picker: Control
var _refresh: Callable
var _order := preload("res://scenes/game/binders/celestial_order.gd").new()
var _data := {}
var _selected := ""
var _staff := {}


func setup(ui: UiRuntime, host: Control, refresh: Callable) -> void:
	_view = ui.view
	_host = host
	_refresh = refresh
	_picker = _view.get_control_in(host, "court_select")
	if _picker != null:
		_picker.hide()
		var overlay := _view.get_control_in(_picker, "domesticpanel_overlay")
		if overlay != null:
			overlay.mouse_filter = Control.MOUSE_FILTER_STOP
		var back := _view.get_control_in(_picker, "back_button") as BaseButton
		var template := ui.top_level_template(ENTRY)
		if back != null and template != null and _view.get_control_in(_picker, LIST) != null:
			template.custom_minimum_size.y = template.size.y
			back.disabled = false
			_view.bind_button_in_any(_picker, ["back_button"], close_picker)
		else:
			_picker = null
	for power: String in POWERS:
		_view.bind_button("advisor_button_" + power, _open.bind(power))
		if _view.has_control("advisor_sack_" + power):
			_view.bind_button("advisor_sack_" + power, _dismiss.bind(power))
	clear()
	_host.visibility_changed.connect(_visibility_changed)


func _visibility_changed() -> void:
	if not _host.is_visible_in_tree():
		clear()


func clear() -> void:
	_order.dismiss()
	close_picker()
	_data = {}
	_staff.clear()
	for power: String in POWERS:
		_present_seat(power)


func close_picker() -> bool:
	if _selected.is_empty():
		return false
	_order.dismiss()
	GameSession.ui_tooltip_manager.end_hover_within(_picker)
	_selected = ""
	_picker.hide()
	_view.bind_keyed_list(LIST, ENTRY, [], "key", _bind_candidate, _picker)
	return true


func present(data: Dictionary) -> void:
	if data == _data:
		return
	_order.dismiss()
	if data.get("epoch") != _data.get("epoch") or data.get("country") != _data.get("country"):
		close_picker()
	var was_empty := not _staff.has(_selected)
	_data = data
	_staff.clear()
	for item: Dictionary in data.get("rows", []):
		if item.employed:
			_staff[item.power] = item
	for power: String in POWERS:
		_present_seat(power)
	if not _selected.is_empty():
		if was_empty and _staff.has(_selected):
			close_picker()
		else:
			_present_candidates()


func _present_seat(power: String) -> void:
	var item: Dictionary = _staff.get(power, {})
	var button := _view.get_control("advisor_button_" + power) as Button
	if button != null:
		button.disabled = _picker == null or _data.is_empty()
		_portrait(button, item.get("sprite", ""))
		GameSession.ui_tooltip_manager.set_text_tooltip(button, item.get("tip", _data.get("select", "")))
	_view.set_text("advisor_name_" + power, item.get("name", _data.get("empty", "—")))
	_view.set_text("advisor_ability_skill_" + power, str(item.get("skill", "")))
	_view.set_text("advisor_cost_" + power, item.get("salary", ""))
	var sack := _view.get_control("advisor_sack_" + power) as BaseButton
	if sack != null:
		sack.disabled = not item.has("order")
		sack.visible = not sack.disabled
		GameSession.ui_tooltip_manager.set_text_tooltip(sack, item.get("title", ""))


func _dismiss(power: String) -> void:
	if _selected.is_empty() and _staff.has(power):
		_order.confirm(_host, "dismiss_advisor", _staff[power], _refresh)


func _open(power: String) -> void:
	if _picker == null or _data.is_empty():
		return
	GameSession.ui_tooltip_manager.end_hover_within(_host)
	_selected = power
	_present_candidates()
	_picker.show()


func _present_candidates() -> void:
	var rows := []
	for item: Dictionary in _data.rows:
		if item.power == _selected and not item.employed:
			rows.append(item)
	var empty := _view.get_control_in(_picker, "no_advisors_label")
	if empty != null:
		_view.set_control_text(empty, _data.none)
		empty.visible = rows.is_empty()
	_view.set_text_in_any(_picker, ["description"], _data.select)
	_view.bind_keyed_list(LIST, ENTRY, rows, "key", _bind_candidate, _picker)


func _bind_candidate(row: Control, item: Dictionary, fresh: bool) -> void:
	_view.set_text_in_any(row, ["name"], item.name)
	_view.set_text_in_any(row, ["skill_value"], str(item.skill))
	_view.set_text_in_any(row, ["title"], item.salary)
	_view.set_text_in_any(row, ["purchase_cost"], item.price)
	GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control_in(row, "purchase_cost"), item.tip)
	_view.set_text_in_any(row, ["desc"], item.role if item.name != item.role else "")
	for power: String in POWERS:
		var icon := _view.get_control_in(row, "skill_icon_" + power.to_upper())
		if icon != null:
			icon.visible = item.power == power
	var button := _view.get_control_in(row, "advisor_button") as Button
	if button != null:
		button.disabled = not item.has("order")
		_portrait(button, item.sprite)
		GameSession.ui_tooltip_manager.set_text_tooltip(button, item.tip)
		if fresh:
			_view.bind_button_in_any(row, ["advisor_button"], _hire.bind(item.key))


func _hire(key: String) -> void:
	for item: Dictionary in _data.get("rows", []):
		if item.key == key and item.power == _selected and not item.employed:
			_order.confirm(_host, "hire_advisor", item, _refresh)
			return


func _portrait(button: Button, sprite: String) -> void:
	var cache := GameSession.ui_font_cache
	var icon := cache.inline_icon(sprite) if not sprite.is_empty() else null
	if icon == null:
		icon = cache.inline_icon(str(button.get_meta("eu4_sprite", "")))
	if icon == null:
		return
	var current := button.get_theme_stylebox("normal") as StyleBoxTexture
	if current != null and current.texture == icon:
		return
	var style := StyleBoxTexture.new()
	style.texture = icon
	for state in ["normal", "hover", "pressed", "disabled", "focus"]:
		button.add_theme_stylebox_override(state, style)
