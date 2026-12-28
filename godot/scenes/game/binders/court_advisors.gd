# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const ENTRY := "advisor_selection_entry"
const MODIFIER := "advisor_modifier_item"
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
var _directory := ""
var _has_modifier := false


func setup(ui: UiRuntime, host: Control, refresh: Callable, directory: String) -> void:
	_view = ui.view
	_host = host
	_refresh = refresh
	_directory = directory
	var modifier := ui.top_level_template(MODIFIER)
	_has_modifier = modifier != null
	if _has_modifier:
		modifier.custom_minimum_size.x = modifier.size.x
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
		var effects := _view.get_control_in(host, "advisor_modifier_listbox_" + power) as ScrollContainer
		if effects != null:
			# 原版的修正文案伸出列表，滚动区域还跨到了下一行。
			effects.clip_contents = false
			effects.mouse_filter = Control.MOUSE_FILTER_IGNORE
			effects.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
			effects.vertical_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
		_view.bind_button("advisor_button_" + power, _open.bind(power))
		if _view.has_control("advisor_sack_" + power):
			_view.bind_button("advisor_sack_" + power, _dismiss.bind(power))
		if _view.has_control("advisor_promote_" + power):
			_view.bind_button("advisor_promote_" + power, _promote.bind(power))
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
		_portrait(button, item)
		GameSession.ui_tooltip_manager.set_text_tooltip(button, item.get("tip", _data.get("select", "")))
	_view.set_text("advisor_name_" + power, item.get("name", _data.get("empty", "—")))
	_view.set_text("advisor_ability_skill_" + power, item.get("bonus", ""))
	_view.set_text("advisor_cost_" + power, item.get("salary", ""))
	GameSession.ui_tooltip_manager.set_text_tooltip(
		_view.get_control("advisor_name_" + power), item.get("tip", ""))
	_indicators(_view.get_control("advisor_" + power), "_" + power, item)
	var list := "advisor_modifier_listbox_" + power
	if _has_modifier and _view.has_control(list):
		var effects: Array = item.get("effects", [])
		_view.bind_keyed_list(list, MODIFIER, effects, "key", func(row: Control, effect: Dictionary) -> void:
			_bind_modifier(row, effect, effects.size() == 1))
	var sack := _view.get_control("advisor_sack_" + power) as BaseButton
	if sack != null:
		sack.disabled = not item.has("order")
		sack.visible = not sack.disabled
		GameSession.ui_tooltip_manager.set_text_tooltip(sack, item.get("title", ""))
	_action_button(_view.get_control("advisor_promote_" + power) as BaseButton, item.get("promote", {}))


func _action_button(button: BaseButton, action: Dictionary) -> void:
	if button == null:
		return
	button.visible = not action.is_empty()
	button.disabled = not action.has("order")
	button.material = GameSession.ui_feedback.disabled_material() if button.disabled else null
	GameSession.ui_tooltip_manager.set_text_tooltip(button, action.get("tip", ""))


func _promote(power: String) -> void:
	if _selected.is_empty() and _staff.has(power):
		_order.confirm(_host, "promote_advisor", _staff[power].get("promote", {}), _refresh)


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
	_view.set_text_in_any(row, ["skill_value"], item.bonus)
	_view.set_text_in_any(row, ["title"], item.salary)
	_view.set_text_in_any(row, ["purchase"], item.purchase)
	_view.set_text_in_any(row, ["purchase_cost"], item.price)
	_view.set_text_in_any(row, ["desc"], item.age)
	_view.set_text_in_any(row, ["home"], item.home)
	_indicators(row, "", item)
	var effect: Dictionary = {} if item.effects.is_empty() else item.effects[0]
	_view.set_text_in_any(row, ["effect"], effect.get("text", item.role))
	_effect_icon(_view.get_control_in(row, "effect_icon") as TextureRect, effect)
	for field: String in ["name", "skill_value", "title", "purchase_cost", "effect_icon", "effect", "desc", "home"]:
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control_in(row, field), item.tip)
	var retire := _view.get_control_in(row, "dismiss_button") as BaseButton
	_action_button(retire, item.get("retire", {}))
	if fresh and retire != null:
		_view.bind_button_in_any(row, ["dismiss_button"], _candidate_action.bind(item.key, true))
	for power: String in POWERS:
		var icon := _view.get_control_in(row, "skill_icon_" + power.to_upper())
		if icon != null:
			icon.visible = item.power == power
	var button := _view.get_control_in(row, "advisor_button") as Button
	if button != null:
		button.disabled = not item.has("order")
		_portrait(button, item)
		GameSession.ui_tooltip_manager.set_text_tooltip(button, item.tip)
		if fresh:
			_view.bind_button_in_any(row, ["advisor_button"], _candidate_action.bind(item.key, false))


func _candidate_action(key: String, retire: bool) -> void:
	for item: Dictionary in _data.get("rows", []):
		if item.key == key and item.power == _selected and not item.employed:
			if retire:
				_order.confirm(_host, "remove_advisor_candidate", item.get("retire", {}), _refresh)
			else:
				_order.confirm(_host, "hire_advisor", item, _refresh)
			return


func _indicators(row: Control, suffix: String, item: Dictionary) -> void:
	var frame := int(item.get("religion_frame", 0))
	var backing := _view.get_control_in(row, "advisor_indicator_religion" + suffix)
	if backing != null:
		backing.visible = frame > 0
		GameSession.ui_tooltip_manager.set_text_tooltip(backing, item.get("heritage", ""))
	var religion := _view.get_control_in(row, "advisor_indicator_religion_icon" + suffix)
	var culture := _view.get_control_in(row, "advisor_indicator_culture" + suffix)
	if religion != null:
		religion.visible = frame > 0
		if religion.visible and religion.has_meta("eu4_sprite_sheet"):
			_view.set_control_frame(religion, frame)
	if culture != null:
		culture.visible = not item.is_empty()
		if culture.visible and culture.has_meta("eu4_sprite_sheet"):
			_view.set_control_frame(culture, item.culture_frame)
		GameSession.ui_tooltip_manager.set_text_tooltip(culture, item.get("heritage", ""))


func _bind_modifier(row: Control, effect: Dictionary, single: bool) -> void:
	_view.set_text_in_any(row, ["advisor_desc"], effect.text if single else "")
	var icon := _view.get_control_in(row, "advisor_modifier_icon") as TextureRect
	_effect_icon(icon, effect)
	GameSession.ui_tooltip_manager.set_text_tooltip(icon, effect.text)
	var desc := _view.get_control_in(row, "advisor_desc")
	if desc != null:
		desc.visible = single
		GameSession.ui_tooltip_manager.set_text_tooltip(desc, effect.text)


func _effect_icon(icon: TextureRect, effect: Dictionary) -> void:
	if icon == null:
		return
	icon.visible = not effect.is_empty()
	if icon.visible:
		var texture := GameSession.ui_font_cache.texture_for("GFX_idea_" + str(effect.key))
		if texture == null:
			texture = GameSession.ui_font_cache.texture_from_path(
				_directory.path_join("gfx/interface/ideas_EU4/%s.dds" % effect.key))
		icon.texture = texture if texture != null else GameSession.ui_font_cache.texture_for(icon.get_meta("eu4_sprite"))


func _portrait(button: Button, item: Dictionary) -> void:
	var cache := GameSession.ui_font_cache
	var icon := cache.inline_icon(item.portrait) if not str(item.get("portrait", "")).is_empty() else null
	if icon == null and not item.is_empty():
		icon = cache.inline_icon(item.sprite)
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
