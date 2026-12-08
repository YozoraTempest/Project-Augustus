# SPDX-License-Identifier: GPL-3.0-only
class_name UiRuntime
extends Control

signal action_requested(eu4_name: String, properties: Dictionary)

const BUILDER_SCRIPT := preload("res://ui/runtime/ui_builder.gd")
const ASSETS_SCRIPT := preload("res://ui/runtime/ui_font_cache.gd")
const DIAGNOSTICS_SCRIPT := preload("res://ui/runtime/ui_diagnostics.gd")
const VIEW_SCRIPT := preload("res://ui/runtime/ui_view.gd")

var positions: Dictionary = {}
var source_file := ""
var responsive := false
var focus: Control
var view: UiView
var font_cache := ASSETS_SCRIPT.new()
var diagnostics: UiDiagnostics
var _conditional: Array[Control] = []
var _dynamic_overlays: Dictionary = {}

func _init() -> void:
	diagnostics = DIAGNOSTICS_SCRIPT.new()

func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE and view != null:
		view.release_templates()

func open(directory: String, relative: String, backend: AugustusAssetBridge, shared_cache: UiFontCache = null) -> bool:
	source_file = relative
	focus = self
	set_anchors_preset(Control.PRESET_FULL_RECT)
	offset_left = 0.0
	offset_top = 0.0
	offset_right = 0.0
	offset_bottom = 0.0
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	if directory.is_empty() or backend == null:
		return false
	var loaded: Dictionary = backend.load_eu4_ui_document(directory, relative)
	if loaded.get("ok", false) != true:
		return false
	var parsed: Variant = JSON.parse_string(str(loaded.get("json", "")))
	if typeof(parsed) != TYPE_DICTIONARY:
		return false
	if shared_cache == null:
		var scene_tree := Engine.get_main_loop() as SceneTree
		var game_session := scene_tree.root.get_node_or_null("GameSession") if scene_tree != null else null
		if game_session != null:
			shared_cache = game_session.ui_font_cache
	font_cache = shared_cache if shared_cache != null and shared_cache.backend == backend else ASSETS_SCRIPT.new(backend)
	font_cache.use_directory(directory)
	if view != null:
		view.release_templates()
	var builder := BUILDER_SCRIPT.new()
	builder.assets = font_cache
	builder.plain_windows = true
	builder.baseline_layout = relative in ["interface/frontend.gui", "interface/topbar.gui", "interface/load_screen.gui", "interface/startgamedialog.gui"]
	builder.responsive_layout = responsive
	builder.action_requested.connect(_relay_action)
	builder.build_document(parsed, self)
	positions = builder.positions
	for entry in builder.diagnostics:
		diagnostics.skipped_binding(str(entry))
	if responsive:
		set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT)
		_collect_conditional(self)
	view = VIEW_SCRIPT.new(self, diagnostics, self)
	_pass_clicks(self)
	return true

func show_window(window_name: String) -> void:
	var target := _search(self, window_name)
	if target == null:
		focus = self
		if view != null:
			view.root = self
		return
	focus = target
	var on_path: Dictionary = {}
	var node: Node = target
	while node != null and node != self:
		on_path[node] = true
		node = node.get_parent()
	_keep_path(self, on_path, target)
	if view != null:
		view.root = focus

func set_named_visible(eu4_name: String, shown: bool) -> void:
	var target := view.get_control(eu4_name) if view != null else _search(self, eu4_name)
	if target != null:
		target.visible = shown

func find_named(eu4_name: String, within: Control = null) -> Control:
	return _search(within if within != null else (focus if focus != null else self), eu4_name)

func fit_window(view_size: Vector2, factor: float) -> void:
	if view_size.x <= 0.0 or view_size.y <= 0.0 or factor <= 0.0:
		return
	scale = Vector2.ONE * factor
	size = view_size / factor
	for control in _conditional:
		if not is_instance_valid(control):
			continue
		var pos: Vector2 = control.get_meta("eu4_base_position")
		var box: Vector2 = control.get_meta("eu4_base_size")
		for rule: Dictionary in control.get_meta("eu4_resolution_rules"):
			if view_size.x < float(rule.get("min_width", 0)) or view_size.x > float(rule.get("max_width", INF)):
				continue
			if view_size.y < float(rule.get("min_height", 0)) or view_size.y > float(rule.get("max_height", INF)):
				continue
			var position_rule: Dictionary = rule.get("position", {})
			var size_rule: Dictionary = rule.get("size", {})
			pos = Vector2(float(position_rule.get("x", pos.x)), float(position_rule.get("y", pos.y)))
			box = Vector2(float(size_rule.get("x", box.x)), float(size_rule.get("y", box.y)))
		control.offset_left = pos.x
		control.offset_top = pos.y
		control.offset_right = pos.x + box.x
		control.offset_bottom = pos.y + box.y

func _collect_conditional(node: Control) -> void:
	if node.has_meta("eu4_resolution_rules"):
		_conditional.append(node)
	for child in node.get_children():
		if child is Control:
			_collect_conditional(child)

func top_level_template(template_name: String) -> Control:
	for child in get_children():
		if child is Control and child.get_meta("eu4_name", "") == template_name:
			return child
	return null

func instance_template(template_name: String, parent: Node) -> Control:
	var template := top_level_template(template_name)
	if template == null:
		return null
	var instance := template.duplicate(0) as Control
	parent.add_child(instance)
	instance.show()
	return instance

func register_dynamic_overlay(host_window: String, overlay_id: String, scope_provider: Callable) -> void:
	_dynamic_overlays[overlay_id] = {"host_window": host_window, "scope_provider": scope_provider}

func unregister_dynamic_overlay(overlay_id: String) -> void:
	_dynamic_overlays.erase(overlay_id)

func dynamic_overlays() -> Dictionary:
	return _dynamic_overlays.duplicate(true)

func missing_controls() -> PackedStringArray:
	return diagnostics.missing_controls()

func skipped_bindings() -> PackedStringArray:
	return diagnostics.skipped_bindings()

func diagnostic_snapshot() -> Dictionary:
	return diagnostics.snapshot()

func _relay_action(eu4_name: String, properties: Dictionary) -> void:
	action_requested.emit(eu4_name, properties)

func _search(node: Node, name: String) -> Control:
	if node != self and str(node.get_meta("eu4_name", "")) == name and node is Control:
		return node as Control
	for child in node.get_children():
		var found := _search(child, name)
		if found != null:
			return found
	return null

func _keep_path(node: Node, on_path: Dictionary, target: Node) -> void:
	for child in node.get_children():
		if not child is CanvasItem:
			continue
		var item := child as CanvasItem
		if child == target:
			item.visible = true
			continue
		if on_path.has(child):
			item.visible = true
			_keep_path(child, on_path, target)
		else:
			item.visible = false

func _pass_clicks(node: Node) -> void:
	if node != self and node is Control:
		var control := node as Control
		if control is BaseButton or control is LineEdit or control.get_meta("eu4_has_surface", false):
			control.mouse_filter = Control.MOUSE_FILTER_STOP
		else:
			control.mouse_filter = Control.MOUSE_FILTER_IGNORE
	for child in node.get_children():
		_pass_clicks(child)
