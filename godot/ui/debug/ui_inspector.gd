# SPDX-License-Identifier: GPL-3.0-only
class_name UiInspector
extends RefCounted

static func ui_list_panels(root: Node) -> Array[Dictionary]:
	var panels: Array[Dictionary] = []
	for entry in _panels(root):
		panels.append({"panel_id": entry.panel_id, "name": str(entry.node.name),
			"source_file": entry.view.runtime.source_file if entry.view.runtime != null else "",
			"diagnostics": entry.view.diagnostics.snapshot()})
	return panels

static func ui_inspect(root: Node, panel_id: String, control_name: String = "") -> Dictionary:
	var panel := find_panel(root, panel_id)
	if panel.is_empty():
		return failure("ui.panel_not_found", panel_id)
	var view: UiView = panel.view
	var result := {"ok": true, "panel_id": panel.panel_id, "diagnostics": view.diagnostics.snapshot(),
		"tooltip_stack": describe_tooltips(root)}
	var runtime := view.runtime if view.runtime != null else panel.node as UiRuntime
	if runtime != null and runtime._context != null:
		result.data_context_snapshot = runtime._context.debug_snapshot()
	if not control_name.is_empty():
		var control := view.get_control(control_name)
		if control == null:
			return failure("ui.control_not_found", control_name)
		result.control = describe(control, control_name, runtime)
	else:
		var controls := {}
		for slot: String in view.inspect_slots():
			var control := view.get_control(slot)
			if control != null:
				controls[slot] = describe(control, slot, runtime)
		result.controls = controls
	return result

static func find_panel(root: Node, panel_id: String) -> Dictionary:
	var match_by_name := {}
	for panel in _panels(root):
		if panel.panel_id == panel_id:
			return panel
		if panel.node.name == panel_id:
			if not match_by_name.is_empty():
				return {}
			match_by_name = panel
	return match_by_name

static func describe(control: Control, fallback: String, runtime: UiRuntime = null) -> Dictionary:
	var rect := control.get_global_rect()
	var value: Variant = null
	if control is BaseButton and control.toggle_mode:
		value = control.button_pressed
	elif control is Range:
		value = control.value
	elif control is ItemList:
		value = Array(control.get_selected_items())
	var text := ""
	if control is RichTextLabel:
		text = control.get_parsed_text()
	elif "text" in control:
		text = str(control.get("text"))
	var bindings := {}
	if runtime != null and runtime._bindings != null:
		var paths := runtime._bindings.debug_binding_paths(str(control.get_meta("eu4_name", fallback)))
		for target: String in paths:
			var dependencies: Array[Dictionary] = []
			for path: String in paths[target]:
				dependencies.append(runtime._context.debug_binding(path))
			bindings[target] = dependencies
	return {"name": str(control.get_meta("eu4_name", fallback)),
		"bindings": bindings,
		"kind": str(control.get_meta("eu4_kind", control.get_class())),
		"visible": control.is_visible_in_tree(), "disabled": is_disabled(control),
		"text": text, "value": value,
		"tooltip_ref": control.get_meta("ui_tooltip_ref", {}),
		"rect": {"x": rect.position.x, "y": rect.position.y, "w": rect.size.x, "h": rect.size.y}}

static func describe_tooltips(root: Node) -> Dictionary:
	var game := root.get_tree().root.get_node_or_null("GameSession")
	var layers: Array[Dictionary] = []
	if game != null:
		for layer: Dictionary in game.ui_tooltip_manager.stack_snapshot():
			var rect: Rect2 = layer.rect
			layer.rect = {"x": rect.position.x, "y": rect.position.y, "w": rect.size.x, "h": rect.size.y}
			layers.append(layer)
	return {"depth": layers.size(), "layers": layers}

static func is_disabled(control: Control) -> bool:
	if control is BaseButton:
		return control.disabled
	if control is Slider or control is SpinBox or control is LineEdit or control is TextEdit:
		return not control.editable
	return false

static func failure(code: String, message: String) -> Dictionary:
	return {"ok": false, "error_code": code, "message": message}

static func _panels(root: Node) -> Array[Dictionary]:
	var panels: Array[Dictionary] = []
	if is_instance_valid(root) and root.is_inside_tree():
		_visit(root, root, panels)
		if root == root.get_tree().current_scene:
			var overlay := root.get_tree().root.get_node_or_null("GameSession/DebugConsole")
			if overlay != null:
				_visit(overlay, root.get_tree().root, panels)
	return panels

static func _contains_view(panels: Array[Dictionary], view: UiView) -> bool:
	for panel in panels:
		if panel.view == view:
			return true
	return false

static func _visit(node: Node, root: Node, panels: Array[Dictionary]) -> void:
	if node.is_queued_for_deletion() or node is CanvasItem and not node.is_visible_in_tree() or node is Window and not node.visible:
		return
	var view: UiView = node.get("view") as UiView if "view" in node else null
	if view != null and is_instance_valid(view.root) and view.root.is_visible_in_tree() and not _contains_view(panels, view):
		panels.append({"node": node, "view": view, "panel_id": str(root.get_path_to(node))})
	for child in node.get_children():
		_visit(child, root, panels)
