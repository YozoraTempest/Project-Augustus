# SPDX-License-Identifier: GPL-3.0-only
extends Node

const SCRIPT_DOMAINS := AugustusSession.DIRTY_ALL & ~AugustusSession.DIRTY_CLOCK
const DynamicFields := preload("res://ui/runtime/ui_dynamic_fields.gd")

var host: Control
var refresh_id: int
var scope_provider: Callable
var _runtime: UiRuntime
var _exit: Callable
var _widgets: Dictionary[Control, String] = {}
var _sources: Dictionary[Control, Array] = {}
var _domains: Dictionary[Control, int] = {}
var _mask := 0
var _scripted := false
var _pending: Dictionary[Control, bool] = {}
var _hidden_dirty: Dictionary[Control, bool] = {}
var _scope: Dictionary = {}
var _epoch := -1
var _batch: Array[Control] = []


func collect(window: Control, scoped: Dictionary) -> bool:
	host = window
	_collect(window, scoped)
	return not _widgets.is_empty()


func _collect(node: Node, scoped: Dictionary) -> void:
	if node is Control:
		if node != host and (node.has_meta("ui_cloned_template") or scoped.has(node) or node is UiRuntime):
			return
		if node.has_meta("ui_scripted_widget") or node.has_meta("ui_data_sources"):
			var widget: String = node.get_meta("ui_scripted_widget", "")
			var sources: Array = node.get_meta("ui_data_sources", ["", "", ""])
			var tokens := DynamicFields.tokens(sources)
			if not widget.is_empty() or not tokens.is_empty():
				var control := node as Control
				_widgets[control] = widget
				_scripted = _scripted or not widget.is_empty()
				_sources[control] = [sources, tokens]
				_domains[control] = SCRIPT_DOMAINS if not widget.is_empty() else DynamicFields.dependencies(tokens)
				_mask |= _domains[control]
	for child in node.get_children():
		_collect(child, scoped)


func mount(runtime: UiRuntime, id: String, provider: Callable) -> void:
	_runtime = runtime
	scope_provider = provider
	_exit = runtime.unregister_dynamic_overlay.bind(id)
	host.tree_exiting.connect(_exit)
	for control in _widgets:
		if control is BaseButton and not _widgets[control].is_empty():
			control.pressed.connect(_press.bind(control))
		var anchor := _anchor(control)
		if anchor != host and is_instance_valid(anchor) and not anchor.visibility_changed.is_connected(_wake):
			anchor.visibility_changed.connect(_wake)
	refresh_id = runtime.watch_refresh(self, host, _matches, refresh)


func unregister() -> void:
	GameSession.ui_refresh.reads.cancel(self)
	if is_instance_valid(host) and host.tree_exiting.is_connected(_exit):
		host.tree_exiting.disconnect(_exit)
	for control in _widgets:
		if not is_instance_valid(control):
			continue
		if control is BaseButton and control.pressed.is_connected(_press.bind(control)):
			control.pressed.disconnect(_press.bind(control))
		var anchor := _anchor(control)
		if is_instance_valid(anchor) and anchor.visibility_changed.is_connected(_wake):
			anchor.visibility_changed.disconnect(_wake)
	queue_free()


## 脚本决定自身显隐，父级可见时仍须检查能否重新显示。
func _anchor(control: Control) -> Control:
	return control if _widgets[control].is_empty() else control.get_parent_control()


func _wake() -> void:
	if refresh_id and not _hidden_dirty.is_empty() and UiRefreshController.is_displayed(host):
		GameSession.ui_refresh.request(refresh_id, false)


func _matches(change: Dictionary) -> bool:
	return change.get("reset", false) or (change.domains & _mask) != 0 or (_scripted and change.get("date_changed", false))


func _press(control: BaseButton) -> void:
	if control.disabled or not control.is_visible_in_tree() or not scope_provider.is_valid():
		return
	var scope: Dictionary = scope_provider.call()
	if scope != _scope:
		return
	var args := {"widget_name": _widgets[control]}
	if scope.get("country") is String and not scope.country.is_empty():
		args.scope_country = scope.country
	if scope.get("province", 0) > 0:
		args.scope_province = scope.province
	await GameSession.dispatch_command("trigger_custom_gui", args)


func refresh(change: Dictionary = {}) -> void:
	if not GameSession.is_started() or not scope_provider.is_valid():
		return
	var scope: Dictionary = scope_provider.call()
	var epoch: int = GameSession.session.get_ui_read_version().epoch
	var reset: bool = change.get("reset", false) or scope != _scope or epoch != _epoch
	if reset:
		_scope = scope.duplicate()
		_epoch = epoch
		_pending.clear()
		_hidden_dirty.clear()
		GameSession.ui_refresh.reads.cancel(self)
		_batch.clear()
	var dirty := int(change.get("domains", 0))
	for control in _widgets:
		if not is_instance_valid(control):
			continue
		if not (reset or _hidden_dirty.has(control) or dirty & _domains[control] or
				(change.get("date_changed", false) and not _widgets[control].is_empty())):
			continue
		if UiRefreshController.is_displayed(_anchor(control)):
			if (reset or _hidden_dirty.has(control)) and _widgets.size() > GameSession.ui_refresh.reads.INLINE and _sources[control][0][0] != "":
				_set_text(control, "…")
			_hidden_dirty.erase(control)
			_pending[control] = true
		else:
			_hidden_dirty[control] = true
	_submit()


func _submit() -> void:
	var reads := GameSession.ui_refresh.reads
	if reads.pending(self):
		return
	# 之前的任务若在关窗时取消，重开时把未显示的字段合并进去。
	for control in _batch:
		if _available(control):
			_pending[control] = true
	_batch.clear()
	if _pending.is_empty():
		return
	_batch.assign(_pending.keys())
	_pending.clear()
	reads.submit(self, host, _batch, _resolve, _apply_batch, _snapshot)


func _snapshot(controls: Array) -> Array:
	var names := PackedStringArray()
	for control in controls:
		if not _available(control):
			continue
		var widget := _widgets[control as Control]
		if not widget.is_empty() and not names.has(widget):
			names.append(widget)
	var country: String = _scope.get("country", "")
	var province: int = _scope.get("province", 0)
	var states: Dictionary = {} if names.is_empty() else GameSession.session.evaluate_custom_gui(names, country, province)
	var jobs := []
	var fields := {}
	for item in controls:
		var control := item as Control
		if not _available(control):
			jobs.append([])
			continue
		var state: Dictionary = states.get(_widgets[control], {})
		if not state.get("visible", true):
			jobs.append([state, ["", "", ""], PackedStringArray()])
			continue
		var sources: Array = _sources[control][0]
		var tokens: PackedStringArray = _sources[control][1]
		if not state.is_empty() and (not state.text.is_empty() or not state.tooltip.is_empty()):
			sources = [sources[0] if state.text.is_empty() else state.text,
				sources[1] if state.tooltip.is_empty() else state.tooltip, sources[2]]
			tokens = DynamicFields.tokens(sources)
		for token in tokens:
			fields[token] = true
		jobs.append([state, sources, tokens])
	var values: Dictionary = {} if fields.is_empty() else GameSession.session.get_ui_text_values(
		PackedStringArray(fields.keys()), country, province)
	for job: Array in jobs:
		if not job.is_empty():
			job.append(values)
	return jobs


static func _resolve(job: Array) -> Array:
	if job.is_empty():
		return []
	var values: Dictionary = job[3]
	var strings: Array = job[1].duplicate()
	for part in strings.size():
		strings[part] = DynamicFields.render(strings[part], job[2], values)
	return [job[0], strings]


func _available(control: Control) -> bool:
	if not is_instance_valid(control):
		return false
	if UiRefreshController.is_displayed(_anchor(control)):
		return true
	_hidden_dirty[control] = true
	return false


func _set_text(control: Control, text: String) -> void:
	if control is Button:
		control.text = text
	elif control is Label or control is RichTextLabel or control is LineEdit:
		_runtime.view.apply_control_text(control, text)


func _apply_batch(results: Array) -> void:
	if not GameSession.is_started() or not scope_provider.is_valid():
		return
	if _scope != scope_provider.call() or _epoch != GameSession.session.get_ui_read_version().epoch:
		refresh({"reset": true})
		return
	var controls := _batch
	_batch = []
	for i in controls.size():
		var control := controls[i]
		if results[i].is_empty() or not _available(control):
			continue
		var state: Dictionary = results[i][0]
		var strings: Array = results[i][1]
		if not state.is_empty():
			control.visible = state.visible
			if not state.visible:
				continue
			if control is BaseButton:
				control.disabled = not state.enabled
			if control.has_meta("eu4_sprite_sheet") and (control is TextureRect or control is Button):
				_runtime.view.set_control_frame(control, state.frame)
		if not strings[0].is_empty():
			_set_text(control, strings[0])
		if not strings[1].is_empty():
			GameSession.ui_tooltip_manager.set_text_tooltip(control, strings[1], strings[2])
	if not _pending.is_empty():
		_submit()


func describe(id: String) -> Dictionary:
	var widgets: Array[Dictionary] = []
	for control in _widgets:
		if is_instance_valid(control):
			widgets.append({"widget_name": _widgets[control], "name": control.get_meta("eu4_name"),
				"visible": control.is_visible_in_tree(), "enabled": not (control is BaseButton and control.disabled)})
	return {"overlay_id": id, "host_window": host.get_meta("eu4_name", host.name), "widgets": widgets}
