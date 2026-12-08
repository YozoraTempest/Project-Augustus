# SPDX-License-Identifier: GPL-3.0-only
class_name UiView
extends RefCounted

var root: Control:
	set(value):
		if root != value:
			root = value
			invalidate_index()
var diagnostics: UiDiagnostics
var runtime: UiRuntime
var _resources: UiFontCache
var _index: Dictionary[String, Array] = {}
var _indexed_nodes: Dictionary[Node, String] = {}
var _aliases: Dictionary[String, String] = {}
var _templates: Dictionary[String, Control] = {}
var _index_dirty := true
var _detached_templates: Dictionary = {}
var _keyed_lists: Dictionary = {}

func _init(view_root: Control = null, view_diagnostics: UiDiagnostics = null, host_runtime: UiRuntime = null) -> void:
	root = view_root
	runtime = host_runtime if host_runtime != null else view_root as UiRuntime
	diagnostics = view_diagnostics if view_diagnostics != null else UiDiagnostics.new()
	_resources = runtime.font_cache if runtime != null else UiFontCache.new()

func _notification(what: int) -> void:
	if what != NOTIFICATION_PREDELETE:
		return
	# A RefCounted cannot call its own methods once its reference count reaches zero.
	for templates: Dictionary in _detached_templates.values():
		for template: Control in templates.values():
			template.free()

func release_templates() -> void:
	for templates: Dictionary in _detached_templates.values():
		for template: Control in templates.values():
			template.free()
	_detached_templates.clear()

func invalidate_index() -> void:
	_index_dirty = true

func _rebuild_index() -> void:
	for node in _indexed_nodes:
		if is_instance_valid(node):
			node.child_entered_tree.disconnect(_index_subtree)
			node.child_exiting_tree.disconnect(_unindex_subtree)
	_indexed_nodes.clear()
	_index.clear()
	_index_subtree(root)
	_index_dirty = false

func _index_subtree(node: Node) -> void:
	if node.is_queued_for_deletion() or _indexed_nodes.has(node):
		return
	var logical_name := str(node.get_meta("eu4_name", "")) if node is Control else ""
	_indexed_nodes[node] = logical_name
	if not logical_name.is_empty():
		if not _index.has(logical_name):
			_index[logical_name] = []
		_index[logical_name].append(node)
	node.child_entered_tree.connect(_index_subtree)
	node.child_exiting_tree.connect(_unindex_subtree)
	for child in node.get_children():
		_index_subtree(child)

func _unindex_subtree(node: Node) -> void:
	if not _indexed_nodes.has(node):
		return
	for child in node.get_children():
		_unindex_subtree(child)
	var logical_name := _indexed_nodes[node]
	_indexed_nodes.erase(node)
	if not logical_name.is_empty():
		var candidates := _index[logical_name]
		candidates.erase(node)
		if candidates.is_empty():
			_index.erase(logical_name)
	node.child_entered_tree.disconnect(_index_subtree)
	node.child_exiting_tree.disconnect(_unindex_subtree)

func has_control(name: String) -> bool:
	return get_control(name) != null

func alias_control(name: String, names: Array[String]) -> void:
	_aliases[name] = _resolve_alias(names)

func alias_template(name: String, template: Control) -> void:
	_templates[name] = template

func get_control(name: String) -> Control:
	name = _aliases.get(name, name)
	if name.is_empty() or not is_instance_valid(root):
		return null
	if not root.is_inside_tree():
		return _find(root, name)
	if _index_dirty:
		_rebuild_index()
	var first: Control
	for candidate: Control in _index.get(name, []):
		if not candidate.is_queued_for_deletion() and (first == null or first.is_greater_than(candidate)):
			first = candidate
	return first

func get_control_any(names: Array[String]) -> Control:
	return get_control(_resolve_alias(names))

func get_control_in_any(within: Control, names: Array[String]) -> Control:
	for name in names:
		var control := get_control_in(within, name)
		if control != null:
			return control
	return null

func get_control_in(within: Control, name: String) -> Control:
	if not is_instance_valid(within) or name.is_empty():
		return null
	return get_control(name) if within == root else _find(within, name)

func set_text_any(names: Array[String], text: String, color: Color = Color.TRANSPARENT) -> void:
	set_text(_resolve_alias(names), text, color)

func set_text_in_any(within: Control, names: Array[String], text: String) -> void:
	_set_control_text(get_control_in_any(within, names), text, Color.TRANSPARENT)

func set_text(name: String, text: String, color: Color = Color.TRANSPARENT) -> void:
	_set_control_text(_require(name), text, color)

func _set_control_text(control: Control, text: String, color: Color) -> void:
	if control == null:
		return
	var value := [text, color]
	if control.get_meta("_ui_view_text", []) == value:
		return
	if control is Label:
		(control as Label).text = text
	elif control is RichTextLabel:
		(control as RichTextLabel).text = text
	elif control is LineEdit:
		(control as LineEdit).text = text
	else:
		diagnostics.skipped_binding(str(control.get_meta("eu4_name", "")))
		return
	if color != Color.TRANSPARENT:
		control.add_theme_color_override("font_color", color)
		control.add_theme_color_override("default_color", color)
	else:
		control.remove_theme_color_override("font_color")
		control.remove_theme_color_override("default_color")
	control.set_meta("_ui_view_text", value)

func set_tooltip_any(names: Array[String], text: String) -> void:
	set_tooltip(_resolve_alias(names), text)

func set_tooltip(name: String, text: String) -> void:
	var control := _require(name)
	if control != null:
		control.tooltip_text = text

func set_visible_any(names: Array[String], visible: bool) -> void:
	set_visible(_resolve_alias(names), visible)

func set_disabled_any(names: Array[String], disabled: bool) -> void:
	set_disabled(_resolve_alias(names), disabled)

func set_disabled_in_any(within: Control, names: Array[String], disabled: bool) -> void:
	var control := get_control_in_any(within, names) as BaseButton
	if control != null:
		control.disabled = disabled

func bind_button_in_any(within: Control, names: Array[String], callback: Callable) -> void:
	_bind_press(get_control_in_any(within, names), callback)

func set_range_value_any(names: Array[String], value: float) -> void:
	var control := get_control_any(names) as Range
	if control != null:
		control.set_value_no_signal(value)

func set_visible(name: String, visible: bool) -> void:
	var control := _require(name)
	if control != null:
		control.visible = visible

func set_disabled(name: String, disabled: bool) -> void:
	var control := _require(name)
	if control is BaseButton:
		(control as BaseButton).disabled = disabled
	elif control is LineEdit:
		(control as LineEdit).editable = not disabled
	elif control != null:
		diagnostics.skipped_binding(name)

func set_sprite_frame_any(names: Array[String], frame: int) -> void:
	set_sprite_frame(_resolve_alias(names), frame)

func set_sprite_frame(name: String, frame: int) -> void:
	var control := _require(name)
	if control == null:
		return
	if not (control is TextureRect or control is Button) or not control.has_meta("eu4_sprite_sheet"):
		diagnostics.skipped_binding(name)
		return
	var sheet: Texture2D = control.get_meta("eu4_sprite_sheet")
	var frames := maxi(int(control.get_meta("eu4_sprite_frames", 1)), 1)
	var index := clampi(frame, 1, frames) - 1
	var key := [sheet.get_instance_id(), frames, index]
	if control.get_meta("_ui_view_frame", []) == key:
		return
	if control is TextureRect:
		(control as TextureRect).texture = _resources.atlas_frame(sheet, frames, index)
	else:
		var style := _resources.frame_style(sheet, frames, index)
		for state in ["normal", "hover", "pressed", "disabled", "focus"]:
			(control as Button).add_theme_stylebox_override(state, style)
	control.set_meta("_ui_view_frame", key)

func bind_button_any(names: Array[String], callback: Callable) -> void:
	bind_button(_resolve_alias(names), callback)

func bind_button(name: String, callback: Callable) -> void:
	_bind_press(_require(name), callback)

func _bind_press(control: Control, callback: Callable) -> void:
	if control is BaseButton and callback.is_valid():
		if not control.pressed.is_connected(callback):
			control.pressed.connect(callback)
	elif control != null:
		diagnostics.skipped_binding(str(control.get_meta("eu4_name", "")))

func bind_checkbox(name: String, callback: Callable) -> void:
	var control := _require(name)
	if control is BaseButton and callback.is_valid():
		(control as BaseButton).toggled.connect(callback)
	elif control != null:
		diagnostics.skipped_binding(name)

func bind_list(name: String, template_name: String, items: Array, row_binder: Callable) -> void:
	var host := _item_host(name)
	if host == null:
		return
	var template := _list_template(host, template_name)
	_keyed_lists.erase(host.get_instance_id())
	_clear_rows(host)
	for item in items:
		var row := _add_row(host, template)
		if row_binder.is_valid():
			row_binder.call(row, item)

# Keys are drawn from item dictionaries. The optional third callback argument is true on creation.
func bind_keyed_list(control_name: String, template_name: String, items: Array, key_field: String, row_binder: Callable) -> void:
	var host := _item_host(control_name)
	if host == null:
		return
	var template := _list_template(host, template_name)
	var host_id := host.get_instance_id()
	var schema := [template_name, key_field]
	var previous: Dictionary = _keyed_lists.get(host_id, {})
	var rows: Dictionary = previous.get("rows", {})
	if previous.get("schema", []) != schema:
		_clear_rows(host)
		rows = {}
	var updated := {}
	var callback_arity := row_binder.get_argument_count() if row_binder.is_valid() else 0
	for item in items:
		if not item is Dictionary or item.get(key_field) == null or updated.has(item[key_field]):
			diagnostics.skipped_binding(control_name)
			continue
		var key: Variant = item[key_field]
		var row: Variant = rows.get(key)
		var is_new: bool = not is_instance_valid(row) or row.is_queued_for_deletion() or row.get_parent() != host
		if is_new:
			row = _add_row(host, template)
		if row.get_index() != updated.size():
			host.move_child(row, updated.size())
		updated[key] = row
		if callback_arity == 3:
			row_binder.call(row, item, is_new)
		elif callback_arity == 2:
			row_binder.call(row, item)
	for key in rows:
		if not updated.has(key):
			var row: Variant = rows[key]
			if is_instance_valid(row) and row.get_parent() == host:
				host.remove_child(row)
				row.queue_free()
	_keyed_lists[host_id] = {"schema": schema, "rows": updated}

func _item_host(name: String) -> Container:
	var control := _require(name)
	if control == null:
		return null
	var host := control.get_node_or_null("Items") as Container if control is ScrollContainer else null
	if host == null:
		diagnostics.skipped_binding(name)
	return host

func _list_template(host: Container, template_name: String) -> Control:
	if _templates.has(template_name):
		return _templates[template_name]
	var templates: Dictionary = _detached_templates.get(host.get_instance_id(), {})
	if templates.has(template_name):
		return templates[template_name]
	for child in host.get_children():
		if child is Control and not child.has_meta("_ui_list_row") and child.get_meta("eu4_name", "") == template_name:
			host.remove_child(child)
			templates[template_name] = child
			_detached_templates[host.get_instance_id()] = templates
			return child
	return runtime.top_level_template(template_name) if is_instance_valid(runtime) else null

func _clear_rows(host: Container) -> void:
	for child in host.get_children():
		host.remove_child(child)
		child.queue_free()

func _add_row(host: Container, template: Control) -> Control:
	var row := template.duplicate(0) as Control if template != null else Button.new()
	row.set_meta("_ui_list_row", true)
	host.add_child(row)
	row.show()
	return row

func bind_overlapping(name: String, items: Array, item_binder: Callable) -> void:
	var control := _require(name)
	if control == null:
		return
	var host := control as Container
	if host == null:
		diagnostics.skipped_binding(name)
		return
	for child in host.get_children():
		child.queue_free()
	for item in items:
		var icon := TextureRect.new()
		icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		host.add_child(icon)
		if item_binder.is_valid():
			item_binder.call(icon, item)

func _resolve_alias(names: Array[String]) -> String:
	for name in names:
		if has_control(name):
			return name
	return names[0] if not names.is_empty() else ""

func _require(name: String) -> Control:
	var control := get_control(name)
	if control == null and not name.is_empty():
		diagnostics.missing_control(name)
	return control

func _find(node: Node, name: String) -> Control:
	if node.is_queued_for_deletion():
		return null
	if str(node.get_meta("eu4_name", "")) == name and node is Control:
		return node as Control
	for child in node.get_children():
		var found := _find(child, name)
		if found != null:
			return found
	return null

func instance_template(template_name: String, parent: Node) -> Control:
	return runtime.instance_template(template_name, parent) if runtime != null else null

func set_button_text_any(names: Array[String], text: String) -> void:
	set_button_text(_resolve_alias(names), text)

func set_button_text(name: String, text: String) -> void:
	var control := _require(name)
	if control == null:
		return
	if control is BaseButton:
		(control as BaseButton).text = text
	else:
		diagnostics.skipped_binding(name)
