# SPDX-License-Identifier: GPL-3.0-only
extends Node

const DIRTY := (AugustusSession.DIRTY_MONARCH_PWR | AugustusSession.DIRTY_MODIFIERS
	| AugustusSession.DIRTY_PROVINCE_ECO)
const TEMPLATE := "gov_view_cultureviewitem"
const FALLBACK_TEMPLATE := "culture_fallback_row"
const ACCEPTED := "accepted_cultures_listbox"
const NON_ACCEPTED := "non_accepted_cultures_listbox"
const SLOTS := "accepted_culture_slots"
const SORTS := {
	"accepted_sort_name_btn": [0, 0],
	"accepted_sort_union_btn": [1, 0],
	"accepted_sort_dev_btn": [2, 0],
	"non_accepted_sort_name_btn": [0, 1],
	"non_accepted_sort_brother_btn": [1, 1],
	"non_accepted_sort_union_btn": [1, 1],
	"non_accepted_sort_dev_btn": [2, 1],
}

var _view: UiView
var _fallback := false
var _data: Dictionary = {}
var _pending := false
var _sort := [2, 2]
var _ascending := [false, false]
var _subscription := 0
var _band_extension := -1.0
var _declared_layouts: Dictionary = {}


static func fallback_rows() -> Array:
	var row_template := UiSpec.button(FALLBACK_TEMPLATE, {"text": ""})
	return [
		UiSpec.text("culture_slots_title", {"theme_token": "text.muted"}),
		UiSpec.text(SLOTS),
		UiSpec.list(ACCEPTED, {"min_size": Vector2(440, 110), "item_template": row_template}),
		UiSpec.list(NON_ACCEPTED, {"min_size": Vector2(440, 110), "item_template": row_template}),
	]


static func fallback_templates() -> Dictionary:
	return {FALLBACK_TEMPLATE: UiSpec.button(FALLBACK_TEMPLATE, {"text": ""})}


func setup(view: UiView, _directory: String) -> void:
	_view = view
	_fallback = false
	_install()


func setup_fallback(view: UiView) -> void:
	_view = view
	_fallback = true
	_install()


func _install() -> void:
	for slot: String in SORTS:
		if not _view.has_control(slot):
			continue
		var target: Array = SORTS[slot]
		_view.bind_button(slot, _on_sort.bind(int(target[1]), int(target[0])))
		var button := _view.get_control(slot) as BaseButton
		if button != null:
			button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
			GameSession.ui_tooltip_manager.set_text_tooltip(button, _sort_label(int(target[0])))
	for list_name: String in [ACCEPTED, NON_ACCEPTED]:
		if not _view.has_control(list_name):
			continue
		var list := _view.get_control(list_name) as ScrollContainer
		if list != null:
			list.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	if _view.has_control("culture_slots_title"):
		_view.set_text("culture_slots_title", tr("AUG_CULTURE_SLOTS_TITLE"))
	_capture_declared_layouts()
	_subscription = GameSession.ui_refresh.register(self, [_view.root], _matches, _refresh)


func _capture_declared_layouts() -> void:
	_declared_layouts.clear()
	for list_name: String in [ACCEPTED, NON_ACCEPTED]:
		var list := _view.get_control(list_name) as ScrollContainer
		if list == null:
			continue
		var box: Vector2 = list.get_meta("eu4_box", Vector2.ZERO)
		_declared_layouts[list_name] = box if box.x > 0.0 and box.y > 0.0 else list.size
	var slots := _view.get_control(SLOTS)
	if slots != null:
		_declared_layouts[SLOTS] = slots.position


## 原版在高分辨率档按 gov_view_scaling_*_min_inc 的 y 值增高文化列表并下移槽位计数。
func apply_band(extension: float) -> void:
	if _fallback or _declared_layouts.is_empty() or is_equal_approx(extension, _band_extension):
		return
	_band_extension = extension
	for list_name: String in [ACCEPTED, NON_ACCEPTED]:
		var list := _view.get_control(list_name) as ScrollContainer
		if list == null:
			continue
		var base: Vector2 = _declared_layouts[list_name]
		var target := Vector2(base.x, base.y + extension)
		list.size = target
		list.custom_minimum_size = target
	var slots := _view.get_control(SLOTS)
	if slots != null:
		var base_pos: Vector2 = _declared_layouts[SLOTS]
		slots.position = Vector2(base_pos.x, base_pos.y + extension)


func _matches(change: Dictionary) -> bool:
	return change.get("reset", false) or (int(change.get("domains", 0)) & DIRTY) != 0


func _refresh(change: Dictionary) -> void:
	if change.get("reset", false):
		_pending = false
	if not GameSession.is_started():
		return
	var data: Variant = GameSession.session.get_country_culture_info()
	if not data is Dictionary or data.is_empty():
		return
	_data = data
	var primary: Variant = _data.get("primary_culture")
	if _view.has_control("monarch_cultures"):
		var title := ""
		var tip := ""
		if primary is Dictionary:
			title = str(primary.get("name", ""))
			var group := str(primary.get("group_name", ""))
			if not group.is_empty():
				title += " (%s)" % group
			tip = str(primary.get("tooltip", ""))
		_view.set_text("monarch_cultures", title)
		for slot: String in ["monarch_cultures", "primary_culture"]:
			if _view.has_control(slot):
				GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control(slot), tip)
	if _view.has_control(SLOTS):
		_view.set_text(SLOTS, str(_data.get("slots_text", "")))
		var control := _view.get_control(SLOTS)
		if control != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, str(_data.get("slots_tooltip", "")))
	_bind_lists()


func _bind_lists() -> void:
	var accepted := _sorted(_array(_data.get("accepted_cultures")), 0)
	var primary: Variant = _data.get("primary_culture")
	if primary is Dictionary and not primary.is_empty():
		accepted.push_front(primary)
	var non_accepted := _sorted(_array(_data.get("non_accepted_cultures")), 1)
	var template := FALLBACK_TEMPLATE if _fallback else TEMPLATE
	if _view.has_control(ACCEPTED):
		_view.bind_keyed_list(ACCEPTED, template, accepted, "id", _bind_fallback_row if _fallback else _bind_original_row)
	if _view.has_control(NON_ACCEPTED):
		_view.bind_keyed_list(NON_ACCEPTED, template, non_accepted, "id", _bind_fallback_row if _fallback else _bind_original_row)


func _sorted(items: Array, family: int) -> Array:
	var result: Array = items.duplicate()
	var key := int(_sort[family])
	var ascending: bool = _ascending[family]
	result.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		var cmp := 0
		match key:
			1:
				cmp = _compare_group_sort(a, b)
			2:
				var left := int(a.get("dev", 0))
				var right := int(b.get("dev", 0))
				cmp = -1 if left < right else (1 if left > right else 0)
			_:
				var left := str(a.get("name", a.get("id", ""))).to_lower()
				var right := str(b.get("name", b.get("id", ""))).to_lower()
				cmp = -1 if left < right else (1 if left > right else 0)
		if cmp == 0:
			var left_id := str(a.get("id", ""))
			var right_id := str(b.get("id", ""))
			cmp = -1 if left_id < right_id else (1 if left_id > right_id else 0)
		if cmp == 0:
			return false
		return cmp > 0 if not ascending else cmp < 0)
	return result


func _compare_group_sort(a: Dictionary, b: Dictionary) -> int:
	var left_same := bool(a.get("same_group", false))
	if left_same != bool(b.get("same_group", false)):
		return -1 if left_same else 1
	var left_group := str(a.get("group_name", "")).to_lower()
	var right_group := str(b.get("group_name", "")).to_lower()
	if left_group != right_group:
		return -1 if left_group < right_group else 1
	var left_name := str(a.get("name", a.get("id", ""))).to_lower()
	var right_name := str(b.get("name", b.get("id", ""))).to_lower()
	if left_name != right_name:
		return -1 if left_name < right_name else 1
	return 0


func _bind_original_row(row: Control, item: Dictionary) -> void:
	if row == null:
		return
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	row.custom_minimum_size = Vector2(0.0, box.y if box.y > 0.0 else row.size.y)
	_view.runtime.clip_template_list_cross_axis(row)
	var culture_id := str(item.get("id", ""))
	_view.set_text_in_any(row, ["name"], str(item.get("name", culture_id)))
	_view.set_text_in_any(row, ["dev"], str(item.get("share_text", "")))
	var icon := _view.get_control_in(row, "acceptance_level_icon") as TextureRect
	var frame := int(item.get("acceptance_frame", 0))
	if icon != null:
		if frame > 0:
			_view.set_control_frame(icon, frame)
		icon.visible = frame > 0
	var promote := _view.get_control_in(row, "promote_button") as BaseButton
	var demote := _view.get_control_in(row, "demote_button") as BaseButton
	var accepted := bool(item.get("accepted", false))
	var primary := bool(item.get("is_primary", false))
	var select := _view.get_control_in(row, "select_button") as BaseButton
	if select != null:
		select.visible = item.has("select_text")
		select.disabled = true
		select.mouse_default_cursor_shape = Control.CURSOR_ARROW
		if select.visible:
			var unavailable := tr("AUG_UNIT_ACTION_UNAVAILABLE").format({"action": item.select_text})
			GameSession.ui_tooltip_manager.set_text_tooltip(select, unavailable)
	if promote != null:
		promote.visible = not accepted
		var available := (not accepted) and bool(item.get("can_promote", false)) and not _pending
		promote.disabled = not available
		promote.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if available else Control.CURSOR_ARROW
		_bind_press(promote, _promote.bind(culture_id))
	if demote != null:
		demote.visible = accepted and not primary
		var available := accepted and not primary and bool(item.get("can_demote", false)) and not _pending
		demote.disabled = not available
		demote.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if available else Control.CURSOR_ARROW
		_bind_press(demote, _demote.bind(culture_id))
	var tip := str(item.get("tooltip", ""))
	for control: Variant in [row, icon, _view.get_control_in(row, "name"), _view.get_control_in(row, "dev")]:
		if control != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tip)
	var action_button := demote if accepted else promote
	if action_button != null and action_button.visible:
		GameSession.ui_tooltip_manager.set_text_tooltip(action_button, str(item.get("action_tooltip", tip)))


func _bind_fallback_row(row: Control, item: Dictionary) -> void:
	if row == null or not row is BaseButton:
		return
	var button := row as Button
	var culture_id := str(item.get("id", ""))
	var accepted := bool(item.get("accepted", false))
	var primary := bool(item.get("is_primary", false))
	var action := ""
	if accepted and not primary:
		action = tr("AUG_CULTURE_DEMOTE")
	elif not accepted:
		action = tr("AUG_CULTURE_PROMOTE")
	var label := "%s   %s (%s)" % [str(item.get("name", culture_id)), str(item.get("dev_text", "")), str(item.get("share_text", ""))]
	if not action.is_empty():
		label += "   " + action
	button.text = label
	GameSession.ui_tooltip_manager.set_text_tooltip(button, str(item.get("action_tooltip", item.get("tooltip", ""))))
	var available := false
	if accepted and not primary:
		available = bool(item.get("can_demote", false)) and not _pending
		_bind_press(button, _demote.bind(culture_id))
	elif not accepted:
		available = bool(item.get("can_promote", false)) and not _pending
		_bind_press(button, _promote.bind(culture_id))
	button.disabled = not available
	button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if available else Control.CURSOR_ARROW


func _bind_press(button: BaseButton, handler: Callable) -> void:
	if button == null:
		return
	var key := "culture_press_handler"
	if button.has_meta(key):
		var previous: Callable = button.get_meta(key)
		if previous.is_valid() and button.pressed.is_connected(previous):
			button.pressed.disconnect(previous)
	if not button.pressed.is_connected(handler):
		button.pressed.connect(handler)
	button.set_meta(key, handler)


func _on_sort(family: int, key: int) -> void:
	if _pending:
		return
	if _sort[family] == key:
		_ascending[family] = not _ascending[family]
	else:
		_sort[family] = key
		_ascending[family] = key != 2
	_bind_lists()


func _promote(culture: String) -> void:
	if _pending or culture.is_empty():
		return
	await _dispatch("promote_culture", {"culture": culture})


func _demote(culture: String) -> void:
	if _pending or culture.is_empty():
		return
	await _dispatch("demote_culture", {"culture": culture})


func _dispatch(kind: String, args: Dictionary) -> void:
	if _pending:
		return
	_pending = true
	_bind_lists()
	var result := await GameSession.dispatch_command(kind, args)
	_pending = false
	if not result.get("ok", false):
		GameSession.ui_feedback.play_cue("cancel")
	GameSession.ui_refresh.request(_subscription)


func _sort_label(key: int) -> String:
	var label := _loc(["SORT_BY_CULTURE", "SORT_BY_PRIMARY_CULTURE_GROUP", "SORT_BY_DEVELOPMENT"][key])
	if not label.is_empty():
		return label
	match key:
		1:
			return tr("AUG_CULTURE_GROUP_SORT")
		2:
			return tr("AUG_CULTURES_DEV_SORT")
		_:
			return tr("AUG_CULTURE_NAME_SORT")


func _loc(key: String) -> String:
	return GameSession.assets.localise_eu4(key)


static func _array(value: Variant) -> Array:
	return value if value is Array else []
