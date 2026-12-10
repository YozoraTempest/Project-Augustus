# SPDX-License-Identifier: GPL-3.0-only
class_name UiRuntime
extends Control

signal action_requested(eu4_name: String, properties: Dictionary)

const BUILDER_SCRIPT := preload("res://ui/runtime/ui_builder.gd")
const ASSETS_SCRIPT := preload("res://ui/runtime/ui_font_cache.gd")
const DIAGNOSTICS_SCRIPT := preload("res://ui/runtime/ui_diagnostics.gd")
const VIEW_SCRIPT := preload("res://ui/runtime/ui_view.gd")
const WINDOW_MOTION := preload("res://ui/runtime/ui_window_motion.gd")

var source_file := ""
var positions: Dictionary = {}
var responsive := false
var focus: Control
var view: UiView
var font_cache := ASSETS_SCRIPT.new()
var diagnostics: UiDiagnostics
var _conditional: Array[Control] = []
var _mounted: Array = []
var _template_specs: Dictionary = {}
var _template_nodes: Dictionary = {}
var _template_host: Control
var _builder: UiBuilder
var _layout_resolution := Vector2.ZERO
var _dynamic_overlays: Dictionary = {}
var _context: UiDataContext
var _bindings: UiBindingEngine

func _init() -> void:
	diagnostics = DIAGNOSTICS_SCRIPT.new()
	visibility_changed.connect(_sync_context_visibility)
	tree_entered.connect(_sync_context_visibility)
	tree_exited.connect(_release_context)

func _ready() -> void:
	get_viewport().size_changed.connect(_on_viewport_resized)
	_on_viewport_resized()

func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE:
		_release_context()
		if view != null:
			view.release_templates()

func attach_context(ctx: UiDataContext) -> void:
	if _context != ctx:
		_release_context()
		_context = ctx
	_sync_context_visibility()

func bind_sheet(sheet: Dictionary, ctx: UiDataContext, dispatch: Callable = Callable(),
		feedback: UiFeedbackBus = null) -> UiBindingEngine:
	attach_context(ctx)
	_release_bindings()
	if view == null:
		view = VIEW_SCRIPT.new(self, diagnostics, self)
	_bindings = UiBindingEngine.new()
	_bindings.bind_sheet(view, sheet, ctx, dispatch, feedback)
	return _bindings

func _sync_context_visibility() -> void:
	if _context != null:
		_context.set_active(is_visible_in_tree())

func _release_bindings() -> void:
	if _bindings != null:
		_bindings.unbind()
		_bindings = null

func _release_context() -> void:
	_release_bindings()
	if _context != null:
		_context.dispose()
		_context = null

func open(directory: String, relative: String, backend: AugustusAssetBridge, shared_cache: UiFontCache = null) -> bool:
	if directory.is_empty() or backend == null:
		return false
	var loaded := backend.load_ui_document(directory, relative)
	if not loaded.ok:
		return false
	if shared_cache == null:
		var scene_tree := Engine.get_main_loop() as SceneTree
		var game_session := scene_tree.root.get_node_or_null("GameSession") if scene_tree != null else null
		if game_session != null:
			shared_cache = game_session.ui_font_cache
	var cache := shared_cache if shared_cache != null and shared_cache.backend == backend else ASSETS_SCRIPT.new(backend)
	cache.use_directory(directory)
	_mount_document(loaded.document, cache)
	source_file = relative
	return true

func open_spec(spec_doc: Dictionary, shared_cache: UiFontCache = null) -> bool:
	if not spec_doc.has("roots") or not spec_doc.has("coordinate_space"):
		return false
	_mount_document(spec_doc, shared_cache if shared_cache != null else ASSETS_SCRIPT.new())
	return true

func _mount_document(document: Dictionary, cache: UiFontCache) -> void:
	_release_bindings()
	if view != null:
		view.release_templates()
	for node in _mounted:
		if is_instance_valid(node):
			node.free()
	if is_instance_valid(_template_host):
		_template_host.free()
	_template_host = null
	_template_nodes.clear()
	_conditional.clear()
	font_cache = cache
	source_file = document.id
	focus = self
	set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT if responsive else Control.PRESET_FULL_RECT)
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_builder = BUILDER_SCRIPT.new()
	_builder.assets = font_cache
	_builder.plain_windows = true
	_builder.baseline_layout = document.coordinate_space == "baseline_1080"
	_builder.flow_layout = document.coordinate_space == "flow_layout"
	_builder.responsive_layout = responsive
	if _layout_resolution == Vector2.ZERO and is_inside_tree():
		_layout_resolution = get_viewport_rect().size
	_builder.layout_resolution = _layout_resolution
	_builder.action_requested.connect(_relay_action)
	_mounted = _builder.build_document(document, self)
	positions = _builder.positions
	_template_specs = document.templates
	# The EU4 adapter indexes copies of mounted roots. Native documents may provide
	# a distinct template under the name of a live control.
	if document.source_layer != "native":
		for child: Control in _mounted:
			var logical_name: String = child.get_meta("eu4_name")
			if _template_specs.has(logical_name) and not _template_nodes.has(logical_name):
				_template_nodes[logical_name] = child
	for entry in _builder.diagnostics:
		diagnostics.skipped_binding(entry)
	_collect_conditional(self)
	view = VIEW_SCRIPT.new(self, diagnostics, self)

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
		set_window_shown(target, shown)

## 按 definition 的原版端点差移动 target；没传定义时使用 target 自身的声明。
## on_done 在目标状态落定时调用，反向时丢弃上次的回调。
static func set_window_shown(target: Control, shown: bool, definition: Control = null, on_done: Callable = Callable()) -> void:
	WINDOW_MOTION.set_shown(target, shown, definition, on_done)

## 返回请求的显隐状态；收起动画期间仍会绘制窗口。
static func is_window_shown(target: Control) -> bool:
	return WINDOW_MOTION.is_shown(target)

func find_named(eu4_name: String, within: Control = null) -> Control:
	return _search(within if within != null else (focus if focus != null else self), eu4_name)

func fit_window(view_size: Vector2, factor: float, resolution := Vector2.ZERO) -> void:
	if view_size.x <= 0.0 or view_size.y <= 0.0 or factor <= 0.0:
		return
	set_anchors_preset(Control.PRESET_TOP_LEFT, true)
	scale = Vector2.ONE * factor
	size = view_size / factor
	set_layout_resolution(view_size if resolution == Vector2.ZERO else resolution)

func _on_viewport_resized() -> void:
	if is_inside_tree():
		set_layout_resolution(get_viewport_rect().size)

## 更新原版 if_resolution 的实际屏幕分辨率，不改变页面宿主的几何。
func set_layout_resolution(resolution: Vector2) -> void:
	if resolution == _layout_resolution:
		return
	_layout_resolution = resolution
	if _builder == null:
		return
	_builder.layout_resolution = resolution
	for control in _conditional:
		if is_instance_valid(control):
			_builder.apply_responsive_rules(control)

func _collect_conditional(node: Control) -> void:
	if node.has_meta("ui_layout_source"):
		_conditional.append(node)
	for child in node.get_children():
		if child is Control:
			_collect_conditional(child)

func top_level_template(template_name: String) -> Control:
	if _template_nodes.has(template_name) and is_instance_valid(_template_nodes[template_name]):
		return _template_nodes[template_name]
	if _template_specs.has(template_name):
		if _template_host == null:
			_template_host = Control.new()
			_template_host.hide()
			add_child(_template_host, false, Node.INTERNAL_MODE_BACK)
		var template := _builder.build_node(_template_specs[template_name], _template_host)
		_template_nodes[template_name] = template
		return template
	# M1 also registers hand-built top-level templates for its fallback views.
	for child in get_children():
		if child is Control and child.get_meta("eu4_name", "") == template_name:
			return child
	return null

func instance_template(template_name: String, parent: Node) -> Control:
	var template := top_level_template(template_name)
	if template == null:
		return null
	var instance := template.duplicate(0) as Control
	UiRichText.restore_subtree(instance, font_cache)
	parent.add_child(instance)
	instance.show()
	var start := _conditional.size()
	_collect_conditional(instance)
	for index in range(start, _conditional.size()):
		_builder.apply_responsive_rules(_conditional[index])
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
		var kept: bool = child == target or on_path.has(child)
		if item is Control:
			WINDOW_MOTION.set_immediate(item, kept)
		else:
			item.visible = kept
		if child != target and kept:
			_keep_path(child, on_path, target)

func inspect_tree_snapshot() -> Dictionary:
	return {"source_file": source_file, "focus": str(focus.get_meta("eu4_name", "")) if is_instance_valid(focus) else "",
		"tree": _describe(self), "slots": view.inspect_slots() if view != null else {}}

func _describe(node: Control) -> Dictionary:
	var children: Array[Dictionary] = []
	for child in node.get_children():
		if child is Control:
			children.append(_describe(child))
	return {"name": str(node.get_meta("eu4_name", "")), "kind": str(node.get_meta("eu4_kind", "")),
		"class": node.get_class(), "visible": node.visible, "rect": node.get_rect(), "children": children}
