# SPDX-License-Identifier: GPL-3.0-only
class_name UiBindingEngine
extends RefCounted

const TARGETS := ["text", "rich_text", "visible", "disabled", "sprite_frame", "color_token",
	"range_value", "button_text", "tooltip_ref", "list_items", "grid_items"]
const FORMATS := ["money", "signed_money", "percent_1", "ratio", "int", "compact_thousands", "raw"]
const PREDICATES := ["not", "eq", "ne", "gt", "lt", "in"]

var _view: UiView
var _context: UiDataContext
var _dispatch: Callable
var _feedback: UiFeedbackBus
var _watchers: Array[int] = []
var _binding_paths: Dictionary[String, Dictionary] = {}
var _connections: Array[Dictionary] = []
var _tooltip_controls: Array[String] = []

# Each table is keyed by control name, then by property or event. Entries may list aliases.
# A binding is a path string or a dictionary with path/value and optional transforms.
# Actions take literal arguments, @paths, or {"path": "..."}. arg_key names the signal payload.
# Set arg_type to "int" for commands expecting an integer payload from a Range.
func bind_sheet(view: UiView, sheet: Dictionary, context: UiDataContext,
		dispatch: Callable = Callable(), feedback: UiFeedbackBus = null) -> void:
	unbind()
	_view = view
	_context = context
	_dispatch = dispatch
	_feedback = feedback
	var tree := Engine.get_main_loop() as SceneTree
	var game := tree.root.get_node_or_null("GameSession") if tree != null else null
	if game != null:
		if not _dispatch.is_valid():
			_dispatch = game.dispatch_command
		if _feedback == null:
			_feedback = game.ui_feedback_bus
	var bindings: Dictionary = sheet.get("BINDINGS", sheet.get("bindings", {}))
	for name: String in bindings:
		var properties: Dictionary = bindings[name]
		var actual_name := _control_name(name, properties)
		if actual_name.is_empty():
			continue
		for target: String in properties:
			if target != "aliases":
				_bind_property(actual_name, "color_token" if target == "color" else target, properties[target])
	var actions: Dictionary = sheet.get("ACTIONS", sheet.get("actions", {}))
	for name: String in actions:
		var events: Dictionary = actions[name]
		var actual_name := _control_name(name, events)
		if actual_name.is_empty():
			continue
		var control := _view.get_control(actual_name)
		if events.has("trigger"):
			_bind_action(control, actual_name, "on_" + events.trigger, events)
			if events.has("disabled"):
				_bind_property(actual_name, "disabled", events.disabled)
		else:
			for event: String in events:
				if event != "aliases":
					_bind_action(control, actual_name, event, events[event])

func unbind() -> void:
	for id in _watchers:
		_context.unwatch(id)
	_watchers.clear()
	_binding_paths.clear()
	for entry in _connections:
		var connection: Signal = entry.signal
		var callback: Callable = entry.callback
		if not connection.is_null() and connection.is_connected(callback):
			connection.disconnect(callback)
	_connections.clear()
	for name in _tooltip_controls:
		_view.set_tooltip_ref(name, "")
	_tooltip_controls.clear()
	_context = null
	_view = null
	_dispatch = Callable()
	_feedback = null

func debug_binding_paths(name: String) -> Dictionary:
	return _binding_paths.get(name, {})

func _control_name(name: String, entry: Dictionary) -> String:
	for alias: String in entry.get("aliases", []):
		if _view.has_control(alias):
			return alias
	if _view.has_control(name):
		return name
	_view.diagnostics.missing_control(name)
	return ""

func _bind_property(name: String, target: String, declaration: Variant) -> void:
	var spec: Dictionary = declaration if declaration is Dictionary else {"path": declaration}
	if target == "tooltip_ref" and spec.has("id"):
		spec = {"value": spec, "scope_path": spec.get("scope_path", "")}
	elif not spec.has("predicate") and not spec.has("path"):
		if spec.has("not"):
			spec = {"path": spec.not, "predicate": "not"}
		elif (spec.has("frame_if") or spec.has("if_true")) and (spec.has("true") or spec.has("false")):
			spec = {"path": spec.get("frame_if", spec.get("if_true", "")),
				"if_true": spec.get("true"), "if_false": spec.get("false")}
	if spec.has("true") or spec.has("false"):
		spec = spec.duplicate()
		if spec.has("true") and not spec.has("if_true"):
			spec["if_true"] = spec["true"]
		if spec.has("false") and not spec.has("if_false"):
			spec["if_false"] = spec["false"]
	var format: String = spec.get("fmt", "raw")
	var predicate: String = spec.get("predicate", "")
	if target not in TARGETS or format not in FORMATS or (not predicate.is_empty() and predicate not in PREDICATES):
		_view.diagnostics.skipped_binding("%s.%s (%s, %s)" % [name, target, format, predicate])
		return
	if target == "tooltip_ref":
		_tooltip_controls.append(name)
	var paths: Dictionary = {}
	for path: String in [spec.get("path", ""), spec.get("operand_path", ""), spec.get("scope_path", "")]:
		if not path.is_empty():
			paths[path] = true
	for path: String in spec.get("args", []):
		paths[path] = true
	if not paths.is_empty():
		if not _binding_paths.has(name):
			_binding_paths[name] = {}
		_binding_paths[name][target] = paths.keys()
	var state := {}
	var callback := _apply.bind(name, target, spec, state)
	for path: String in paths:
		_watchers.append(_context.watch(path, callback))
	callback.call(null)

func _apply(_changed: Variant, name: String, target: String, spec: Dictionary, state: Dictionary) -> void:
	var value: Variant = _context.resolve(spec.path, spec.get("default")) if spec.has("path") else spec.get("value")
	var predicate: String = spec.get("predicate", "")
	if not predicate.is_empty() or spec.has("if_true") or spec.has("if_false"):
		var passes: bool = not not value
		if not predicate.is_empty():
			var operand: Variant = _context.resolve(spec.operand_path) if spec.has("operand_path") else spec.get("operand")
			passes = _predicate(predicate, value, operand)
		value = spec.get("if_true", true) if passes else spec.get("if_false", false)
	var args: Array = []
	for path: String in spec.get("args", []):
		args.append(_context.resolve(path))
	if spec.has("loc"):
		value = _view.localise_binding(spec.loc, args)
	else:
		value = _format(spec.get("fmt", "raw"), value, args)
	if target == "tooltip_ref" and value is Dictionary and not spec.get("scope_path", "").is_empty():
		value = value.duplicate()
		value["scope"] = _context.resolve(spec.scope_path, value.get("scope", ""))
	if state.has("value") and _equal(state.value, value):
		return
	state.value = value
	match target:
		"text": _view.set_text(name, _text(value))
		"rich_text": _view.set_rich_text(name, value)
		"visible": _view.set_visible(name, not not value)
		"disabled": _view.set_disabled(name, not not value)
		"sprite_frame": _view.set_sprite_frame(name, int(_number(value)))
		"color_token": _view.set_color_token(name, value)
		"range_value": _view.set_range_value(name, _number(value))
		"button_text": _view.set_button_text(name, _text(value))
		"tooltip_ref":
			if value is Dictionary:
				var scope: Dictionary = value.get("scope_args", {}).duplicate()
				if value.has("scope"):
					scope["scope"] = value.scope
				_view.set_tooltip_ref(name, value.get("id", ""), scope)
			else:
				_view.set_tooltip_ref(name, _text(value))
		"list_items", "grid_items":
			var items: Array = value if value is Array else []
			var template: String = spec.get("template", "")
			var key: String = spec.get("key", "id")
			var bind_row: Callable = spec.get("bind_row", Callable())
			if target == "list_items":
				_view.bind_keyed_list(name, template, items, key, bind_row)
			else:
				_view.bind_grid(name, template, items, key, bind_row)

func _bind_action(control: Control, name: String, event: String, action: Dictionary) -> void:
	if not action.has("command"):
		_view.diagnostics.skipped_binding("%s.%s" % [name, event])
		return
	var source := Signal()
	var callback := _dispatch_action.bind(action)
	match event:
		"on_click":
			if control is BaseButton:
				source = control.pressed
				callback = _dispatch_action.bind(null, action)
		"on_toggle":
			if control is BaseButton:
				source = control.toggled
		"on_commit":
			if control is LineEdit:
				source = control.text_submitted
			elif control is Slider:
				_bind_slider_commit(control, action)
				return
	if source.is_null():
		_view.diagnostics.skipped_binding("%s.%s" % [name, event])
		return
	_connect_action(source, callback)

func _bind_slider_commit(slider: Slider, action: Dictionary) -> void:
	var drag := {"active": false}
	_connect_action(slider.drag_started, func() -> void: drag.active = true)
	_connect_action(slider.drag_ended, func(changed: bool) -> void:
		drag.active = false
		if changed:
			_dispatch_action(slider.value, action, slider.rounded))
	_connect_action(slider.value_changed, func(value: float) -> void:
		if not drag.active:
			_dispatch_action(value, action, slider.rounded))

func _connect_action(source: Signal, callback: Callable) -> void:
	source.connect(callback)
	_connections.append({"signal": source, "callback": callback})

func _dispatch_action(value: Variant, action: Dictionary, rounded: bool = false) -> void:
	if not _dispatch.is_valid():
		return
	var args: Dictionary = action.get("args", {}).duplicate()
	for key: String in args:
		var arg: Variant = args[key]
		if arg is String and arg.begins_with("@"):
			args[key] = _context.resolve(arg.substr(1))
		elif arg is Dictionary and arg.has("path"):
			args[key] = _context.resolve(arg.path)
	if action.has("arg_key"):
		var as_int: bool = rounded or action.get("arg_type") == "int"
		args[action.arg_key] = int(round(_number(value))) if as_int else value
	_submit(_dispatch, action.command, args, _feedback, action.get("feedback_channel", ""))

# A row can leave the tree while the simulation processes its command.
static func _submit(dispatch: Callable, command: String, args: Dictionary, feedback: UiFeedbackBus, channel: String) -> void:
	var result: Dictionary = await dispatch.call(command, args)
	if feedback != null:
		feedback.report_command_result(channel, result)

static func _predicate(kind: String, value: Variant, operand: Variant) -> bool:
	match kind:
		"not": return not value
		"eq": return _equal(value, operand)
		"ne": return not _equal(value, operand)
		"gt": return _number(value) > _number(operand)
		"lt": return _number(value) < _number(operand)
		"in": return (operand is Array or operand is Dictionary) and operand.has(value)
	return false

static func _format(kind: String, value: Variant, args: Array) -> Variant:
	match kind:
		"money": return "%.2f" % _number(value)
		"signed_money": return "%+.2f" % _number(value)
		"percent_1": return "%.1f%%" % (_number(value) * 100.0)
		"ratio":
			if args.size() == 2:
				return "%s / %s" % [_text(args[0]), _text(args[1])]
			return _number(value)
		"int": return str(int(_number(value)))
		"compact_thousands":
			if value == null:
				return ""
			var amount := _number(value)
			var whole := roundi(amount)
			return "%dk" % roundi(amount / 1000.0) if absi(whole) >= 1000 else str(whole)
		_: return value

static func _number(value: Variant) -> float:
	if value is String:
		return value.to_float()
	return float(value) if value is int or value is float else 0.0

static func _text(value: Variant) -> String:
	return "" if value == null else str(value)

static func _equal(left: Variant, right: Variant) -> bool:
	return typeof(left) == typeof(right) and left == right
