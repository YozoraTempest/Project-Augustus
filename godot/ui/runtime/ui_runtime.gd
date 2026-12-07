# SPDX-License-Identifier: GPL-3.0-only
class_name UiRuntime
extends Control

signal action_requested(eu4_name: String, properties: Dictionary)

const BUILDER_SCRIPT := preload("res://ui/runtime/ui_builder.gd")
const ASSETS_SCRIPT := preload("res://ui/runtime/ui_font_cache.gd")
const DIAGNOSTICS_SCRIPT := preload("res://ui/runtime/ui_diagnostics.gd")
const VIEW_SCRIPT := preload("res://ui/runtime/ui_view.gd")

var source_file := ""
var focus: Control
var view: UiView
var diagnostics: UiDiagnostics
var _dynamic_overlays: Dictionary = {}

func _init() -> void:
	diagnostics = DIAGNOSTICS_SCRIPT.new()

func open(directory: String, relative: String, backend: AugustusAssetBridge) -> bool:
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
	var assets := ASSETS_SCRIPT.new(backend)
	var builder := BUILDER_SCRIPT.new()
	builder.assets = assets
	builder.plain_windows = true
	builder.baseline_layout = relative == "interface/frontend.gui" or relative == "interface/topbar.gui"
	builder.action_requested.connect(_relay_action)
	builder.build_document(parsed, self)
	for entry in builder.diagnostics:
		diagnostics.skipped_binding(str(entry))
	view = VIEW_SCRIPT.new(self, diagnostics)
	_pass_clicks(self)
	return true

func show_window(window_name: String) -> void:
	var target := view.get_control(window_name) if view != null else _search(self, window_name)
	if target == null:
		focus = self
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

func find_named(eu4_name: String) -> Control:
	return view.get_control(eu4_name) if view != null else _search(self, eu4_name)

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
