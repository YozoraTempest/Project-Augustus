# SPDX-License-Identifier: GPL-3.0-only
class_name UiRuntime
extends Control

signal action_requested(eu4_name: String, properties: Dictionary)
signal layout_resolution_changed(resolution: Vector2)

const BUILDER_SCRIPT := preload("res://ui/runtime/ui_builder.gd")
const ASSETS_SCRIPT := preload("res://ui/runtime/ui_font_cache.gd")
const DIAGNOSTICS_SCRIPT := preload("res://ui/runtime/ui_diagnostics.gd")
const VIEW_SCRIPT := preload("res://ui/runtime/ui_view.gd")
const WINDOW_MOTION := preload("res://ui/runtime/ui_window_motion.gd")
const DISPLAY_HOST := preload("res://ui/runtime/ui_display_host.gd")

var source_file := ""
var positions: Dictionary = {}
var responsive := false
## 首次复制时把这些只读行原型编成场景，缓存随文档释放。
var repeated_templates := PackedStringArray()
var focus: Control
var view: UiView
var font_cache := ASSETS_SCRIPT.new()
var diagnostics: UiDiagnostics
var _conditional: Dictionary[int, Control] = {}
var _mounted: Array = []
var _placements: Dictionary[int, Dictionary] = {}
var _template_specs: Dictionary = {}
var _document_markers: Dictionary = {}
var _template_nodes: Dictionary = {}
var _template_host: Control
var _builder: UiBuilder
var _layout_resolution := Vector2.ZERO
var layout_resolution: Vector2:
	get: return _layout_resolution
var _dynamic_overlays: Dictionary = {}
var _scope_providers: Dictionary[Control, Callable] = {}
var _scope_hosts: Dictionary[String, Control] = {}
var _refresh_ids: Array[int] = []

func _init() -> void:
	set_meta("ui_document_host", true)
	diagnostics = DIAGNOSTICS_SCRIPT.new()
	tree_exited.connect(_release_refresh)

func _ready() -> void:
	get_viewport().size_changed.connect(_on_viewport_resized)
	_on_viewport_resized()

func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE:
		if view != null:
			view.release_templates()
		for id: int in _placements.keys():
			_clear_placement(id, true)

func watch_refresh(owner: Node, visibility_anchor: Control, matches: Callable,
		refresh: Callable, throttle_ms := 0, require_owner_visible := true) -> int:
	var anchors: Array[Control] = [visibility_anchor]
	if require_owner_visible and owner is Control and owner != visibility_anchor:
		anchors.append(owner)
	var id := GameSession.ui_refresh.register(owner, anchors, matches, refresh, throttle_ms)
	_refresh_ids.append(id)
	return id

func describe_refresh() -> Array[Dictionary]:
	var result: Array[Dictionary] = []
	for id: int in _refresh_ids:
		var entry := GameSession.ui_refresh.describe(id)
		if not entry.is_empty():
			result.append(entry)
	return result

func _release_refresh() -> void:
	for overlay_id: String in _dynamic_overlays.keys():
		unregister_dynamic_overlay(overlay_id)
	_scope_providers.clear()
	_scope_hosts.clear()
	if is_instance_valid(GameSession.ui_refresh):
		for id: int in _refresh_ids:
			GameSession.ui_refresh.remove(id)
	_refresh_ids.clear()

func open(directory: String, relative: String, backend: AugustusAssetBridge, shared_cache: UiFontCache = null,
		branch_name := "") -> bool:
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
	if not open_spec(loaded.document, cache, branch_name):
		return false
	source_file = relative
	return true

## 只补登记伴生文档的模板，主文档与先登记的同名声明优先。
func register_templates_from(directory: String, relative: String, backend: AugustusAssetBridge) -> bool:
	if directory.is_empty() or backend == null:
		return false
	var loaded := backend.load_ui_document(directory, relative)
	if not loaded.ok:
		return false
	_template_specs = _template_specs.duplicate()
	_template_specs.merge(loaded.document.get("templates", {}), false)
	return true

func open_spec(spec_doc: Dictionary, shared_cache: UiFontCache = null, branch_name := "") -> bool:
	if not spec_doc.has("roots") or not spec_doc.has("coordinate_space"):
		return false
	var mounted_doc := spec_doc
	if not branch_name.is_empty():
		var roots := BUILDER_SCRIPT.select_branch(spec_doc.roots, branch_name)
		if roots.size() != 1:
			diagnostics.skipped_binding("branch:" + branch_name)
			return false
		mounted_doc = spec_doc.duplicate()
		mounted_doc.roots = [spec_doc.templates.get(branch_name, roots[0])] if roots[0].name == branch_name else roots
	_mount_document(mounted_doc, shared_cache if shared_cache != null else ASSETS_SCRIPT.new(), spec_doc.roots)
	return true

func _mount_document(document: Dictionary, cache: UiFontCache, source_roots: Array = []) -> void:
	_release_refresh()
	if view != null:
		view.release_templates()
	for id: int in _placements.keys():
		_clear_placement(id, true)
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
	_builder.source_file = source_file
	_builder.plain_windows = true
	_builder.baseline_layout = document.coordinate_space == "baseline_1080"
	_builder.flow_layout = document.coordinate_space == "flow_layout"
	_builder.responsive_layout = responsive
	if _layout_resolution == Vector2.ZERO and is_inside_tree():
		_layout_resolution = get_viewport_rect().size
	_builder.layout_resolution = _layout_resolution
	_builder.action_requested.connect(_relay_action)
	_document_markers = BUILDER_SCRIPT.direct_markers(source_roots if not source_roots.is_empty() else document.roots)
	_mounted = _builder.build_document(document, self)
	positions = _builder.positions
	_update_document_markers()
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
	for window: Control in _mounted:
		if window.has_meta("ui_has_data"):
			_auto_bind.call_deferred(window)

## 查找当前声明分支中的标记，再查文档级标记；缺失时返回调用者指定的值。
func position_marker(marker_name: String, within: Control = null, if_missing := Vector2.INF) -> Vector2:
	var node := within if within != null else focus
	while is_instance_valid(node) and node != self:
		var markers: Dictionary = node.get_meta("ui_position_markers", {})
		if markers.has(marker_name):
			return BUILDER_SCRIPT.marker_position(markers[marker_name], _layout_resolution)
		node = node.get_meta("ui_logical_parent", node.get_parent()) as Control
	if _document_markers.has(marker_name):
		return BUILDER_SCRIPT.marker_position(_document_markers[marker_name], _layout_resolution)
	return if_missing

func _update_document_markers() -> void:
	for marker_name: String in _document_markers:
		positions[marker_name] = BUILDER_SCRIPT.marker_position(_document_markers[marker_name], _layout_resolution)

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
static func set_window_shown(target: Control, shown: bool, definition: Control = null, on_done: Callable = Callable(),
		keep_visible := false) -> void:
	WINDOW_MOTION.set_shown(target, shown, definition, on_done, keep_visible)

## 返回请求的显隐状态；收起动画期间仍会绘制窗口。
static func is_window_shown(target: Control) -> bool:
	return WINDOW_MOTION.is_shown(target)

func find_named(eu4_name: String, within: Control = null) -> Control:
	return _search(within if within != null else (focus if focus != null else self), eu4_name)

## containerWindowType 可用内嵌 background 声明底板，默认尺寸取自精灵。
func mount_declared_background(panel: Control) -> void:
	var spec: Dictionary = panel.get_meta("ui_declared_layout", {})
	for field: Dictionary in spec.get("extensions", []):
		if str(field.key).to_lower() != "background" or field.value.type != "object":
			continue
		var fields: Array = field.value.value
		var sprite := UiBuilder._extension_text(fields, "quadtexturesprite")
		if sprite.is_empty():
			return
		var background := _builder.build_node(UiSpec.icon(UiBuilder._extension_text(fields, "name"), {
			"sprite": sprite, "extensions": fields, "mode": {
				"kind": "absolute", "anchor": UiBuilder._extension_text(fields, "orientation"),
				"position": UiBuilder._extension_object(fields, "position"), "show_position": null,
				"hide_position": null, "size": UiBuilder._extension_object(fields, "size"),
				"max_size": {}, "fullscreen": false,
			},
		}), panel)
		panel.move_child(background, 0)
		return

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
	_update_document_markers()
	for id: int in _conditional.keys():
		var control: Variant = _conditional[id]
		if not is_instance_valid(control):
			_conditional.erase(id)
		elif control.is_inside_tree() and placement_owner(control) == null and not control.has_meta("ui_managed_template_child"):
			_builder.apply_responsive_rules(control)
	for id: int in _placements.keys():
		_refresh_placement(id)
	layout_resolution_changed.emit(resolution)

func _collect_conditional(node: Control) -> void:
	if node.has_meta("ui_layout_source"):
		_conditional[node.get_instance_id()] = node
	for child in node.get_children():
		if child is Control:
			_collect_conditional(child)

func top_level_template(template_name: String) -> Control:
	if _template_nodes.has(template_name) and is_instance_valid(_template_nodes[template_name]):
		return _template_nodes[template_name]
	if _template_specs.has(template_name):
		if _template_host == null:
			_template_host = Control.new()
			_template_host.set_meta("ui_template_host", true)
			_template_host.hide()
			add_child(_template_host, false, Node.INTERNAL_MODE_BACK)
		var template := _builder.build_node(_template_specs[template_name], _template_host)
		if template != null and template_name in repeated_templates:
			template.set_meta("ui_pack_on_clone", true)
		_template_nodes[template_name] = template
		return template
	# M1 also registers hand-built top-level templates for its fallback views.
	for child in get_children():
		if child is Control and child.get_meta("eu4_name", "") == template_name:
			return child
	return null

## 在加载阶段准备只读原型；返回值表示模板存在，脚本或场景归属仍保留原复制方式。
func prepare_repeated_template(template_name: String) -> Control:
	var template := top_level_template(template_name)
	if template == null or _template_nodes.get(template_name) != template or template.has_meta("ui_row_scene"):
		return template
	if template.get_parent() == self:
		# 已挂载的根仍会响应数据绑定和分辨率变化，不缓存这些实时状态。
		if template.has_meta("ui_has_data"):
			return template
		for control: Control in _conditional.values():
			if is_instance_valid(control) and (control == template or template.is_ancestor_of(control)):
				return template
	_pack_template(template)
	return template

func instance_template(template_name: String, parent: Node) -> Control:
	var template := top_level_template(template_name)
	if template == null:
		return null
	var instance := clone_template(template, font_cache)
	if parent is ScrollContainer and parent.has_node("Items") and instance.has_meta("ui_declared_layout"):
		if not place_template(instance, parent):
			instance.free()
			return null
	else:
		parent.add_child(instance)
		_register_template_rules(instance)
	instance.show()
	return instance

static func _pack_template(template: Control) -> void:
	template.remove_meta("ui_pack_on_clone")
	var scene := _compile_template(template)
	if scene != null:
		template.set_meta("ui_row_scene", scene)

## 首屏只快照文档的隐藏行原型。已挂载窗口、动态绑定和独立模板沿用实时复制。
func snapshot_list_template(template: Control) -> PackedScene:
	if _template_host == null or template.get_parent() != _template_host or template.has_meta("ui_has_data") \
			or template.has_meta("ui_row_scene") or template.has_meta("ui_pack_on_clone"):
		return null
	return _compile_template(template)

## 只打包声明生成的普通控件；自带脚本或场景归属的子树沿用原复制方式。
static func _compile_template(template: Control) -> PackedScene:
	if template.owner != null or template.get_script() != null:
		return null
	var nodes := template.get_children()
	var index := 0
	while index < nodes.size():
		var node := nodes[index]
		if node.owner != null or node.get_script() != null:
			return null
		nodes.append_array(node.get_children())
		index += 1
	# PackedScene 只收录归属于根节点的子控件。
	for node in nodes:
		node.owner = template
	var scene := PackedScene.new()
	var result := scene.pack(template)
	for node in nodes:
		node.owner = null
	return scene if result == OK else null

static func clone_template(template: Control, cache: UiFontCache, scene: PackedScene = null) -> Control:
	if scene == null:
		if template.has_meta("ui_pack_on_clone"):
			_pack_template(template)
		if template.has_meta("ui_row_scene"):
			scene = template.get_meta("ui_row_scene") as PackedScene
	var instance := (scene.instantiate() if scene != null else template.duplicate(0)) as Control
	instance.set_meta("ui_cloned_template", true)
	UiRichText.restore_subtree(instance, cache)
	return instance

## 普通行沿用容器排布；行原点标记、偏移、非左上锚点和分辨率规则交给声明挂载。
func attach_list_row(row: Control, host: Container, authored := false) -> void:
	var logical := host.get_parent() as ScrollContainer if host.name == "Items" else null
	if authored and _builder != null and row.has_meta("ui_declared_layout") and host.is_inside_tree():
		var slot := logical if logical != null else host
		var marker: String = slot.get_meta("ui_list_row_origin_marker", "")
		var source: Dictionary = row.get_meta("ui_declared_layout")
		var mode: Dictionary = source.layout.mode
		var origin: Variant = mode.show_position if mode.show_position is Dictionary else mode.position
		var origo := UiBuilder._extension_text(source.extensions, "origo").to_upper()
		if float(host.get_meta("ui_list_cell_extent", 0.0)) > 0.0 \
				or not marker.is_empty() or row.has_meta("ui_layout_source") or source.get("parked_root", false) \
				or _builder._baseline_reference(str(mode.anchor).to_upper(), Vector2.ONE) != Vector2.ZERO \
				or _builder._baseline_reference(origo, Vector2.ONE) != Vector2.ZERO \
				or not is_zero_approx(UiBuilder._axis(origin, "x")) or not is_zero_approx(UiBuilder._axis(origin, "y")):
			var markers := PackedStringArray([marker]) if not marker.is_empty() else PackedStringArray()
			if place_template(row, slot, host, markers):
				return
	if authored:
		row.set_meta("ui_logical_parent", logical if logical != null else host)
		row.set_meta("ui_physical_host", host)
	host.add_child(row)
	_register_template_rules(row)

static func detach_list_row(row: Control, host: Container) -> void:
	var owner := placement_owner(row)
	if owner != null:
		var wrapper := row.get_parent()
		owner._clear_placement(row.get_instance_id(), false)
		host.remove_child(wrapper)
	else:
		host.remove_child(row)
	row.remove_meta("ui_logical_parent")
	row.remove_meta("ui_physical_host")
	row.remove_meta("ui_template_instance")

## 把等待列表或窗口装配的原型原点替换为槽位原点。
static func park_at_slot(spec: Dictionary) -> void:
	spec.parked_root = true

func _register_template_rules(node: Control) -> void:
	if node.has_meta("ui_cloned_template") and node.has_meta("ui_has_data"):
		_auto_bind.call_deferred(node)
	if node.has_meta("ui_layout_source"):
		_conditional[node.get_instance_id()] = node
		if _builder != null:
			_builder.apply_responsive_rules(node)
	for child in node.get_children():
		if child is Control:
			_register_template_rules(child)

## 返回负责已挂载实例布局的运行时。
static func placement_owner(instance: Control) -> UiRuntime:
	if not is_instance_valid(instance) or not instance.has_meta("_ui_placement_owner"):
		return null
	var reference: WeakRef = instance.get_meta("_ui_placement_owner")
	var owner := reference.get_ref() as UiRuntime
	return owner if owner != null and owner._placements.has(instance.get_instance_id()) else null

## 按 logical 的声明坐标定位现有实例；physical_host 只决定绘制和裁剪。
## 传列表时使用其内容层和行排布。成功换槽时保留实例、业务订阅及其子控件。
func place_template(instance: Control, logical: Control, physical_host: Control = null,
		markers := PackedStringArray(), cell := 0) -> bool:
	if not is_instance_valid(instance) or not is_instance_valid(logical) or _builder == null \
			or not instance.has_meta("ui_declared_layout"):
		return false
	var host := physical_host if physical_host != null else logical
	if host is ScrollContainer:
		host = host.get_node_or_null("Items") as Control
	var dynamic_template := instance.has_meta("ui_template_instance") or instance.has_meta("ui_cloned_template")
	var docking_root := instance.get_parent() == self and host == self
	if not dynamic_template and not docking_root:
		var control_name := str(instance.get_meta("eu4_name", ""))
		push_error("place_template 禁止搬移静态 .gui 子控件，仅允许动态模板或根窗口就地停靠：%s" % control_name)
		diagnostics.skipped_binding("static_place:%s" % control_name)
		return false
	if host == null or not host.is_inside_tree() or not logical.is_inside_tree() \
			or instance == host or instance.is_ancestor_of(host):
		diagnostics.skipped_binding("layout:%s" % instance.get_meta("eu4_name", ""))
		return false
	var cross_display := logical.get_viewport() != host.get_viewport() or logical.get_canvas() != host.get_canvas()
	var display_transform: Variant = DISPLAY_HOST.relative_transform(logical, host) if cross_display else null
	if cross_display and display_transform == null:
		diagnostics.skipped_binding("layout:%s" % instance.get_meta("eu4_name", ""))
		return false
	for marker: String in markers:
		if not position_marker(marker, logical).is_finite():
			diagnostics.skipped_binding("marker:" + marker)
			return false
	var id := instance.get_instance_id()
	var old: Dictionary = _placements.get(id, {})
	if not old.is_empty() and old.logical == logical and old.host == host and old.markers == markers and old.cell == cell:
		return true
	var previous_owner := placement_owner(instance)
	if previous_owner != null:
		previous_owner._clear_placement(id, false)
	var wrapper: CanvasItem
	if cross_display:
		# 跨画布时按 logical 的锚点定位；宿主容器不重新排列实例。
		var bridge := Node2D.new()
		bridge.transform = display_transform
		wrapper = bridge
	elif host is Container:
		var row := Control.new()
		row.mouse_filter = Control.MOUSE_FILTER_IGNORE
		row.size_flags_horizontal = instance.size_flags_horizontal
		wrapper = row
	elif host != logical:
		wrapper = Node2D.new()
	if wrapper != null:
		host.add_child(wrapper)
	var parent: Node = wrapper if wrapper != null else host
	if instance.get_parent() == null:
		parent.add_child(instance)
	elif instance.get_parent() != parent:
		instance.reparent(parent, false)
	instance.set_meta("ui_template_instance", true)
	instance.set_meta("ui_logical_parent", logical)
	instance.set_meta("ui_physical_host", host)
	if instance.has_meta("ui_cloned_template") and instance.has_meta("ui_has_data"):
		_auto_bind.call_deferred(instance)
	var owner_ref: WeakRef = weakref(self)
	instance.set_meta("_ui_placement_owner", owner_ref)
	var refresh := func() -> void:
		var owner := owner_ref.get_ref() as UiRuntime
		if is_instance_valid(owner):
			owner._refresh_placement(id)
	var resize := func() -> void:
		var owner := owner_ref.get_ref() as UiRuntime
		if is_instance_valid(owner):
			owner._fit_placement_wrapper(id)
	var trim := _trim_placement.bind(id)
	var watched: Array[CanvasItem] = []
	var reference := wrapper as Control if wrapper is Control else logical
	var display_tree: SceneTree
	var display_refresh := Callable()
	if cross_display:
		reference.resized.connect(refresh, CONNECT_DEFERRED)
		display_tree = logical.get_tree()
		display_refresh = _sync_display_placement.bind(id)
		# CanvasLayer 变换和嵌入窗口移动没有信号；这里只同步包装变换，不扫描子树。
		display_tree.process_frame.connect(display_refresh)
	elif wrapper is Node2D:
		_watch_transform(logical, refresh, watched)
		_watch_transform(host, refresh, watched)
	else:
		reference.resized.connect(refresh, CONNECT_DEFERRED)
	if wrapper is Control:
		instance.resized.connect(resize, CONNECT_DEFERRED)
	instance.tree_exited.connect(trim, CONNECT_DEFERRED | CONNECT_ONE_SHOT)
	_placements[id] = {"instance": instance, "logical": logical, "host": host, "wrapper": wrapper,
		"reference": reference, "refresh": refresh, "resize": resize, "trim": trim, "watched": watched,
		"display_tree": display_tree, "display_refresh": display_refresh,
		"markers": markers, "cell": cell}
	_refresh_placement(id)
	return true

func _watch_transform(item: CanvasItem, refresh: Callable, watched: Array[CanvasItem]) -> void:
	while is_instance_valid(item):
		if not watched.has(item):
			item.item_rect_changed.connect(refresh, CONNECT_DEFERRED)
			watched.append(item)
		item = item.get_parent() as CanvasItem

func _sync_display_placement(id: int) -> void:
	var placement: Dictionary = _placements.get(id, {})
	if placement.is_empty() or not is_instance_valid(placement.wrapper):
		return
	var wrapper: Node2D = placement.wrapper
	if not placement.logical.is_visible_in_tree():
		wrapper.hide()
		return
	var transform_in_host: Variant = DISPLAY_HOST.relative_transform(placement.logical, placement.host)
	wrapper.visible = transform_in_host != null
	if transform_in_host != null and wrapper.transform != transform_in_host:
		wrapper.transform = transform_in_host

func _trim_placement(id: int) -> void:
	var placement: Dictionary = _placements.get(id, {})
	if not placement.is_empty() and (not is_instance_valid(placement.instance) or not placement.instance.is_inside_tree()):
		_clear_placement(id, true)

func _clear_placement(id: int, dispose: bool) -> void:
	var placement: Dictionary = _placements.get(id, {})
	if placement.is_empty():
		return
	_placements.erase(id)
	var display_tree: SceneTree = placement.display_tree
	if is_instance_valid(display_tree):
		display_tree.process_frame.disconnect(placement.display_refresh)
	for item in placement.watched:
		if is_instance_valid(item):
			item.item_rect_changed.disconnect(placement.refresh)
	var reference: Variant = placement.reference
	if is_instance_valid(reference) and reference.resized.is_connected(placement.refresh):
		reference.resized.disconnect(placement.refresh)
	var instance: Variant = placement.instance
	if is_instance_valid(instance):
		instance.remove_meta("_ui_placement_owner")
		if instance.resized.is_connected(placement.resize):
			instance.resized.disconnect(placement.resize)
		var trim: Callable = placement.trim
		if instance.tree_exited.is_connected(trim):
			instance.tree_exited.disconnect(trim)
	var wrapper: Variant = placement.wrapper
	if is_instance_valid(wrapper):
		if not dispose and is_instance_valid(instance) and instance.get_parent() == wrapper:
			wrapper.remove_child(instance)
		wrapper.hide()
		wrapper.queue_free()
	elif dispose and is_instance_valid(instance):
		instance.queue_free()

func _refresh_placement(id: int) -> void:
	var placement: Dictionary = _placements.get(id, {})
	if placement.is_empty() or not is_instance_valid(placement.instance) or not is_instance_valid(placement.logical):
		return
	var instance: Control = placement.instance
	var logical: Control = placement.logical
	var wrapper: CanvasItem = placement.wrapper
	if wrapper is Node2D and placement.display_tree == null:
		var host: Control = placement.host
		wrapper.transform = host.get_global_transform().affine_inverse() * logical.get_global_transform()
	_builder.apply_responsive_rules(instance, placement.reference, true, wrapper != null)
	var markers: PackedStringArray = placement.markers
	if not markers.is_empty():
		var origin := position_marker(markers[0], logical)
		if markers.size() == 2:
			origin += position_marker(markers[1], logical) * placement.cell
		elif markers.size() == 3:
			var columns := maxi(1, int(position_marker(markers[2], logical).x))
			var step := position_marker(markers[1], logical)
			origin += Vector2(placement.cell % columns, floori(float(placement.cell) / columns)) * step
		instance.position += origin
	_fit_placement_wrapper(id)
	_relayout_template_children(instance)

## 让列表声明决定横轴可视范围；模板仍按声明大小绘制，超出的部分由列表裁剪。
func clip_template_list_cross_axis(instance: Control) -> void:
	var id := instance.get_instance_id()
	var placement: Dictionary = _placements.get(id, {})
	var scroll := placement.get("logical") as ScrollContainer
	var items := placement.get("host") as BoxContainer
	if scroll == null or items == null: return
	var axis := Vector2.AXIS_X if items.vertical else Vector2.AXIS_Y
	var scroll_mode := scroll.horizontal_scroll_mode if items.vertical else scroll.vertical_scroll_mode
	var declared: Vector2 = scroll.get_meta("eu4_box", Vector2.ZERO)
	if scroll_mode == ScrollContainer.SCROLL_MODE_DISABLED and declared[axis] > 0.0:
		placement["clip_cross_axis"] = axis
		_fit_placement_wrapper(id)

func _fit_placement_wrapper(id: int) -> void:
	var placement: Dictionary = _placements.get(id, {})
	if placement.is_empty() or not is_instance_valid(placement.instance) or not is_instance_valid(placement.wrapper):
		return
	var wrapper := placement.wrapper as Control
	if wrapper != null:
		# 只量最终范围；再次应用声明会在同一行的中间尺寸触发 resized。
		var instance: Control = placement.instance
		var layout: Dictionary = instance.get_meta("ui_layout_data")
		var anchor := _builder._baseline_reference(str(layout.layout.mode.anchor).to_upper(), Vector2.ONE)
		var box: Vector2 = instance.get_meta("ui_layout_parent_box")
		# 行的最小尺寸不包括容器已经分配给锚点的空间，否则收窄时会被上一轮宽度卡住。
		var start := instance.position - anchor * box
		var extent := Vector2(_wrapper_extent(start.x, instance.size.x, anchor.x),
			_wrapper_extent(start.y, instance.size.y, anchor.y))
		extent = extent.max(instance.custom_minimum_size)
		var items := wrapper.get_parent() as BoxContainer
		if items != null and items.has_meta("ui_list_cell_extent"):
			# 列表单元格决定主轴步距；模板的声明尺寸与点击区域保留。
			extent[Vector2.AXIS_Y if items.vertical else Vector2.AXIS_X] = float(items.get_meta("ui_list_cell_extent"))
		if placement.has("clip_cross_axis"):
			extent[placement.clip_cross_axis] = 0.0
		wrapper.custom_minimum_size = extent

static func _wrapper_extent(start: float, length: float, anchor: float) -> float:
	if anchor == 0.0:
		return start + length
	if anchor == 1.0:
		return maxf(length, -start)
	return maxf(-start / anchor, (start + length) / (1.0 - anchor))

func _relayout_template_children(node: Control) -> void:
	for child in node.get_children():
		if child is Control and not child.has_meta("ui_template_instance"):
			child.set_meta("ui_managed_template_child", true)
			if child.has_meta("ui_layout_source"):
				_builder.apply_responsive_rules(child)
			_relayout_template_children(child)

func _player_scope() -> Dictionary:
	return {"country": GameSession.get_player_country()}

## 绑定器传来的本地化文字沿用模板的作用域。复用行时换掉上一个对象的原文。
func bind_text_source(control: Control, text: String) -> bool:
	var previous: String = control.get_meta("ui_bound_source", "")
	var dynamic := not preload("res://ui/runtime/ui_dynamic_fields.gd").tokens([text]).is_empty()
	if not dynamic and previous.is_empty():
		return false
	var sources: Array = control.get_meta("ui_data_sources", ["", "", ""]).duplicate()
	sources[0] = text if dynamic else ""
	control.set_meta("ui_data_sources", sources)
	if dynamic:
		control.set_meta("ui_bound_source", text)
	else:
		control.remove_meta("ui_bound_source")
	var host := control
	while not _scope_providers.has(host) and not host.has_meta("ui_cloned_template") and not _mounted.has(host):
		var parent := host.get_parent_control()
		if parent == null or parent == self:
			break
		host = parent
	host.set_meta("ui_has_data", true)
	if not host.has_meta("ui_rebind_pending"):
		host.set_meta("ui_rebind_pending", true)
		_rebind_text.call_deferred(host)
	return dynamic

func _rebind_text(host: Control) -> void:
	if not is_instance_valid(host):
		return
	host.remove_meta("ui_rebind_pending")
	if _scope_providers.has(host):
		register_dynamic_overlay(host, _scope_hosts.find_key(host), _scope_providers[host])
	else:
		unregister_dynamic_overlay("auto:%d" % host.get_instance_id())
		_auto_bind(host)

## 窗口先声明查询对象，普通窗口默认跟随玩家，列表行沿逻辑父级继承。
func _auto_bind(window: Control) -> void:
	if not is_instance_valid(window) or window.is_queued_for_deletion() or _scope_providers.has(window):
		return
	if not window.is_inside_tree():
		var entered := _auto_bind.bind(window)
		if not window.tree_entered.is_connected(entered):
			window.tree_entered.connect(entered, CONNECT_ONE_SHOT | CONNECT_DEFERRED)
		return
	if not is_inside_tree():
		return
	var id := "auto:%d" % window.get_instance_id()
	if _dynamic_overlays.has(id):
		return
	var parent: Node = window.get_meta("ui_logical_parent", window.get_parent())
	while parent != null and parent != self:
		if parent is Control and _scope_providers.has(parent):
			_bind_data(window, id, _scope_providers[parent as Control])
			return
		parent = parent.get_parent()
	_bind_data(window, id, _player_scope)

func register_dynamic_overlay(host_window: Control, overlay_id: String, scope_provider: Callable) -> void:
	unregister_dynamic_overlay(overlay_id)
	if host_window == null:
		return
	unregister_dynamic_overlay("auto:%d" % host_window.get_instance_id())
	_scope_hosts[overlay_id] = host_window
	_scope_providers[host_window] = scope_provider
	_bind_data(host_window, overlay_id, scope_provider)

func _bind_data(host_window: Control, overlay_id: String, scope_provider: Callable) -> void:
	var overlay := preload("res://ui/runtime/ui_scripted_overlay.gd").new()
	if not overlay.collect(host_window, _scope_providers):
		overlay.free()
		return
	_dynamic_overlays[overlay_id] = overlay
	add_child(overlay)
	overlay.mount(self, overlay_id, scope_provider)

func unregister_dynamic_overlay(overlay_id: String) -> void:
	if _scope_hosts.has(overlay_id):
		_scope_providers.erase(_scope_hosts[overlay_id])
		_scope_hosts.erase(overlay_id)
	if not _dynamic_overlays.has(overlay_id):
		return
	var overlay = _dynamic_overlays[overlay_id]
	_dynamic_overlays.erase(overlay_id)
	_refresh_ids.erase(overlay.refresh_id)
	if is_instance_valid(GameSession.ui_refresh):
		GameSession.ui_refresh.remove(overlay.refresh_id)
	overlay.unregister()

func refresh_dynamic_overlay(overlay_id: String) -> void:
	if not _scope_hosts.has(overlay_id):
		return
	var provider := _scope_providers[_scope_hosts[overlay_id]]
	for bound in _dynamic_overlays.values():
		if bound.scope_provider == provider:
			GameSession.ui_refresh.request(bound.refresh_id)

func dynamic_overlays() -> Dictionary:
	var result := {}
	for id: String in _dynamic_overlays:
		result[id] = _dynamic_overlays[id].describe(id)
	return result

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
		"dynamic_overlays": dynamic_overlays(), "tree": _describe(self), "slots": view.inspect_slots() if view != null else {}}

func _describe(node: CanvasItem) -> Dictionary:
	var children: Array[Dictionary] = []
	for child in node.get_children():
		if child is CanvasItem:
			children.append(_describe(child))
	var parent: Node = node.get_meta("ui_logical_parent", node.get_parent())
	var host: Node = node.get_meta("ui_physical_host", node.get_parent())
	return {"name": str(node.get_meta("eu4_name", "")), "kind": str(node.get_meta("eu4_kind", "")),
		"class": node.get_class(), "visible": node.visible,
		"rect": node.get_rect() if node is Control else Rect2(),
		"canvas_transform": node.get_global_transform_with_canvas(), "children": children,
		"source_file": node.get_meta("ui_source_file", source_file),
		"logical_parent": _layout_node_name(parent), "physical_host": _layout_node_name(host)}

func _layout_node_name(node: Node) -> String:
	return str(node.get_meta("eu4_name", node.name)) if is_instance_valid(node) else ""
