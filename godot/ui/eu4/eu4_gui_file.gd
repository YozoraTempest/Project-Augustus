# SPDX-License-Identifier: GPL-3.0-only
extends Control

# 一个 .gui 文件对应一个组件。文件里的控件树挂在本组件下面，子控件按文件里的坐标相对父控件摆放，不随窗口缩放。
signal action_requested(eu4_name: String, properties: Dictionary)

const BUILDER_SCRIPT := preload("res://ui/eu4/eu4_ui_builder.gd")
const ASSETS_SCRIPT := preload("res://ui/eu4/eu4_ui_assets.gd")

var source_file := ""
var _conditional: Array[Control] = []
# 画面要看的那一棵窗口。查找名字时从这里往下，避免命中文件里另一个同名控件。
var focus: Node
var diagnostics: PackedStringArray = PackedStringArray()


func open(directory: String, relative: String, backend: AugustusAssetBridge, responsive := false) -> bool:
	source_file = relative
	focus = self
	set_anchors_preset(Control.PRESET_FULL_RECT)
	offset_left = 0.0
	offset_top = 0.0
	offset_right = 0.0
	offset_bottom = 0.0
	scale = Vector2.ONE
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	if directory.is_empty() or backend == null:
		return false
	var loaded: Dictionary = backend.load_eu4_ui_document(directory, relative)
	if loaded.get("ok", false) != true:
		return false
	var parsed: Variant = JSON.parse_string(str(loaded.get("json", "")))
	if typeof(parsed) != TYPE_DICTIONARY:
		return false
	var assets = ASSETS_SCRIPT.new()
	assets.backend = backend
	var builder = BUILDER_SCRIPT.new()
	builder.assets = assets
	builder.plain_windows = true
	builder.responsive_layout = responsive
	builder.baseline_layout = relative in ["interface/frontend.gui", "interface/topbar.gui", "interface/load_screen.gui"]
	builder.action_requested.connect(_relay_action)
	builder.build_document(parsed, self)
	if responsive:
		set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT)
		_collect_conditional(self)
	diagnostics = builder.diagnostics
	_pass_clicks(self)
	return true


# 只显示这条窗口和它的父链。其余窗口仍是本组件的子节点，但不画出来。
func show_window(window_name: String) -> void:
	var target: Node = _search(self, window_name)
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


func set_named_visible(eu4_name: String, shown: bool) -> void:
	var root: Node = focus if focus != null else self
	_set_named_visible(root, eu4_name, shown)


func _set_named_visible(node: Node, eu4_name: String, shown: bool) -> void:
	if node != self and str(node.get_meta("eu4_name", "")) == eu4_name and node is CanvasItem:
		(node as CanvasItem).visible = shown
	for child in node.get_children():
		_set_named_visible(child, eu4_name, shown)


func find_named(eu4_name: String, within: Node = null) -> Node:
	var root: Node = within if within != null else focus
	return _search(root if root != null else self, eu4_name)


func _relay_action(eu4_name: String, properties: Dictionary) -> void:
	action_requested.emit(eu4_name, properties)


func _search(node: Node, eu4_name: String) -> Node:
	if node != self and node.has_meta("eu4_name") and str(node.get_meta("eu4_name")) == eu4_name:
		return node
	for child in node.get_children():
		var found: Node = _search(child, eu4_name)
		if found != null:
			return found
	return null


func _keep_path(node: Node, on_path: Dictionary, target: Node) -> void:
	for child in node.get_children():
		if not child is CanvasItem:
			continue
		var item: CanvasItem = child as CanvasItem
		if child == target:
			item.visible = true
			continue
		if on_path.has(child):
			item.visible = true
			_keep_path(child, on_path, target)
		else:
			item.visible = false


## 让脚本锚点跟随当前窗口；if_resolution 按窗口像素选择偏移和尺寸。
func fit_window(view: Vector2, factor: float) -> void:
	scale = Vector2.ONE * factor
	size = view / factor
	for control in _conditional:
		var pos: Vector2 = control.get_meta("eu4_base_position")
		var box: Vector2 = control.get_meta("eu4_base_size")
		for rule: Dictionary in control.get_meta("eu4_resolution_rules"):
			if view.x < rule.get("min_width", 0) or view.x > rule.get("max_width", INF) or view.y < rule.get("min_height", 0) or view.y > rule.get("max_height", INF):
				continue
			if rule.has("position"):
				pos = Vector2(rule.position.get("x", pos.x), rule.position.get("y", pos.y))
			if rule.has("size"):
				box = Vector2(rule.size.get("x", box.x), rule.size.get("y", box.y))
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


## 克隆模板的布局与底图；实际条目各自绑定业务动作。
func instance_template(template_name: String, parent: Control) -> Control:
	for source in get_children():
		if source is Control and source.get_meta("eu4_name", "") == template_name:
			var item := source.duplicate(0) as Control
			parent.add_child(item)
			item.show()
			return item
	return null


func _pass_clicks(node: Node) -> void:
	if node != self and node is Control and not node is BaseButton and not node is LineEdit:
		(node as Control).mouse_filter = Control.MOUSE_FILTER_IGNORE
	for child in node.get_children():
		_pass_clicks(child)
