# SPDX-License-Identifier: GPL-3.0-only
extends Node

const DIRTY := (
	AugustusSession.DIRTY_SCRIPT | AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_TREASURY |
	AugustusSession.DIRTY_MONARCH_PWR | AugustusSession.DIRTY_PROVINCE_ECO |
	AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_MAP_CONTROL
)

var host: Control
var refresh_id: int
var _runtime: UiRuntime
var _scope: Callable
var _exit: Callable
var _widgets: Dictionary[Control, String] = {}
var _names := PackedStringArray()


func collect(window: Control) -> bool:
	host = window
	var controls := window.find_children("*", "Control", true, false)
	controls.push_front(window)
	for control: Control in controls:
		if control.has_meta("ui_scripted_widget"):
			var widget: String = control.get_meta("ui_scripted_widget")
			_widgets[control] = widget
			if not _names.has(widget):
				_names.append(widget)
	return not _widgets.is_empty()


func mount(runtime: UiRuntime, id: String, provider: Callable) -> void:
	_runtime = runtime
	_scope = provider
	_exit = runtime.unregister_dynamic_overlay.bind(id)
	host.tree_exiting.connect(_exit)
	for control: Control in _widgets:
		if control is BaseButton:
			control.pressed.connect(_press.bind(control))
	refresh_id = runtime.watch_refresh(self, host, _matches, refresh)


func unregister() -> void:
	if is_instance_valid(host) and host.tree_exiting.is_connected(_exit):
		host.tree_exiting.disconnect(_exit)
	for control in _widgets:
		if is_instance_valid(control) and control is BaseButton:
			control.pressed.disconnect(_press.bind(control))
	queue_free()


func _matches(change: Dictionary) -> bool:
	return change.reset or (change.domains & DIRTY) != 0


func _press(control: BaseButton) -> void:
	if control.disabled or not control.is_visible_in_tree() or not _scope.is_valid():
		return
	var scope: Dictionary = _scope.call()
	var args := {"widget_name": _widgets[control]}
	if scope.get("country") is String and not scope.country.is_empty():
		args.scope_country = scope.country
	if scope.get("province", 0) > 0:
		args.scope_province = scope.province
	await GameSession.dispatch_command("trigger_custom_gui", args)


func refresh(_change: Dictionary = {}) -> void:
	if not GameSession.is_started() or not _scope.is_valid():
		return
	var scope: Dictionary = _scope.call()
	var states: Dictionary = GameSession.session.evaluate_custom_gui(
		_names, scope.get("country", ""), scope.get("province", 0))
	for control in _widgets:
		if is_instance_valid(control) and states.has(_widgets[control]):
			_apply(control, states[_widgets[control]])


func _apply(control: Control, state: Dictionary) -> void:
	# Only update local visibility. CanvasItem inherits visibility from every ancestor.
	control.visible = state.visible
	if control is BaseButton:
		control.disabled = not state.enabled
	if not state.text.is_empty():
		if control is Button:
			control.text = state.text
		elif control is Label or control is RichTextLabel or control is LineEdit:
			_runtime.view.set_control_text(control, state.text)
	if not state.tooltip.is_empty():
		if control.mouse_filter == Control.MOUSE_FILTER_IGNORE:
			control.mouse_filter = Control.MOUSE_FILTER_PASS
		GameSession.ui_tooltip_manager.set_text_tooltip(control, state.tooltip)
	if control.has_meta("eu4_sprite_sheet") and (control is TextureRect or control is Button):
		_runtime.view.set_control_frame(control, state.frame)


func describe(id: String) -> Dictionary:
	var widgets: Array[Dictionary] = []
	for control in _widgets:
		if is_instance_valid(control):
			widgets.append({"widget_name": _widgets[control], "name": control.get_meta("eu4_name"),
				"visible": control.is_visible_in_tree(), "enabled": not (control is BaseButton and control.disabled)})
	return {"overlay_id": id, "host_window": host.get_meta("eu4_name", host.name), "widgets": widgets}
