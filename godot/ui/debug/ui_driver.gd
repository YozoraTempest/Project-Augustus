# SPDX-License-Identifier: GPL-3.0-only
class_name UiDriver
extends RefCounted

static func ui_action(root: Node, panel_id: String, control_name: String, op: String, value: Variant = null) -> Dictionary:
	var panel := UiInspector.find_panel(root, panel_id)
	if panel.is_empty():
		return UiInspector.failure("ui.panel_not_found", panel_id)
	var view: UiView = panel.view
	var control := view.get_control(control_name)
	if control == null:
		return UiInspector.failure("ui.control_not_found", control_name)
	var blocked := _interaction_error(control)
	if not blocked.is_empty():
		return blocked
	match op:
		"click" when control is BaseButton:
			_activate_button(control)
		"toggle" when control is BaseButton and control.toggle_mode and value is bool:
			control.button_pressed = value
		"set_range" when control is Range and (value is float or value is int):
			control.value = float(value)
		"set_text" when control is LineEdit and value is String:
			control.text = value
			control.text_changed.emit(control.text)
		"set_text" when control is TextEdit and value is String:
			control.text = value
		"select_list_item":
			var result := _select_list_item(view, control_name, control, value)
			if not result.is_empty():
				return result
		_:
			return UiInspector.failure("ui.unsupported_op", op)
	return {"ok": true, "panel_id": panel.panel_id, "control_name": control_name}

static func _interaction_error(control: Control) -> Dictionary:
	if not control.is_visible_in_tree():
		return UiInspector.failure("ui.control_hidden", str(control.name))
	if UiInspector.is_disabled(control):
		return UiInspector.failure("ui.control_disabled", str(control.name))
	return {}

static func _activate_button(button: BaseButton) -> void:
	if button.toggle_mode:
		button.button_pressed = true if button.button_group != null and not button.button_group.allow_unpress else not button.button_pressed
	button.pressed.emit()

static func _select_list_item(view: UiView, name: String, control: Control, key: Variant) -> Dictionary:
	if control is ItemList or control is OptionButton:
		for index in control.item_count:
			if control.get_item_metadata(index) != key and (key == null or not (key is int or key is float) or index != key):
				continue
			if control.is_item_disabled(index) or control is ItemList and not control.is_item_selectable(index):
				return UiInspector.failure("ui.control_disabled", str(key))
			control.select(index)
			if control is ItemList and control.select_mode == ItemList.SELECT_MULTI:
				control.multi_selected.emit(index, true)
			else:
				control.item_selected.emit(index)
			return {}
	var controller := view.list_controller(name)
	if controller != null:
		# UiListController already indexes the mounted rows by semantic key.
		for row_key: Variant in controller._rows:
			if row_key != key:
				continue
			var row: Control = controller._rows[row_key].row
			if row is BaseButton:
				var blocked := _interaction_error(row)
				if not blocked.is_empty():
					return blocked
				_activate_button(row)
				return {}
			return UiInspector.failure("ui.unsupported_op", "List row has no button action")
	return UiInspector.failure("ui.item_not_found", str(key))

static func map_view(root: Node) -> Control:
	if root == null or not root.has_method("_flush_world_refresh"):
		return null
	var map := root.get_node_or_null("%MapView") as Control
	return map if map != null and map.has_method("select_province") else null

static func map_action(root: Node, op: String, args: Dictionary) -> Dictionary:
	var map := map_view(root)
	if map == null or map._backend == null or not map._backend.has_started_game():
		return UiInspector.failure("map.not_in_game", "Open the game view first")
	var id := int(args.get("id", -1)) if args.get("id") is float or args.get("id") is int else -1
	match op:
		"select_province", "focus_province":
			if map._backend.get_province_info(id).is_empty():
				return UiInspector.failure("map.province_not_found", str(id))
			if op == "select_province":
				map.select_province(id)
			else:
				map.focus_province(id)
		"select_army":
			if map._backend.get_army_info(id).is_empty():
				return UiInspector.failure("map.army_not_found", str(id))
			map.select_army(id)
		"set_mode":
			match str(args.get("mode", "")).to_lower():
				"country", "0": map.set_mode(MapMode.Type.COUNTRY)
				"province", "1": map.set_mode(MapMode.Type.PROVINCE)
				_: return UiInspector.failure("map.invalid_mode", str(args.get("mode")))
		_:
			return UiInspector.failure("map.unsupported_op", op)
	return {"ok": true}
