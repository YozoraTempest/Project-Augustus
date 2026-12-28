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
var tooltip_manager: UiTooltipManager
var _tooltip_refs: Dictionary[int, Dictionary] = {}
var _resources: UiFontCache
var _index: Dictionary[String, Array] = {}
var _indexed_nodes: Dictionary[Node, String] = {}
var _aliases: Dictionary[String, String] = {}
var _templates: Dictionary[String, Control] = {}
var _index_dirty := true
var _detached_templates: Dictionary = {}
var _list_controllers: Dictionary[Container, UiListController] = {}

func _init(view_root: Control = null, view_diagnostics: UiDiagnostics = null, host_runtime: UiRuntime = null, manager: UiTooltipManager = null) -> void:
	root = view_root
	tooltip_manager = manager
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
	for id: int in _tooltip_refs.keys():
		_clear_tooltip_ref(id)
	for controller in _list_controllers.values():
		controller.dispose()
	_list_controllers.clear()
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

## Diagnostic metadata only. Presenters still own all reads and writes.
func note_read_source(query: String, slots: Array[String]) -> void:
	for slot: String in slots:
		var control := get_control(slot)
		if control != null:
			control.set_meta("ui_read_sources", {"query": query})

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
	set_control_text(get_control_in_any(within, names), text, Color.TRANSPARENT)

func set_text(name: String, text: String, color: Color = Color.TRANSPARENT) -> void:
	set_control_text(_require(name), text, color)

func set_control_text(control: Control, text: String, color := Color.TRANSPARENT) -> void:
	if control == null:
		return
	if runtime != null and ("[" in text or control.has_meta("ui_bound_source")):
		if control.has_meta("ui_bound_source") and control.get_meta("ui_bound_source") == text:
			return
		if runtime.bind_text_source(control, text):
			text = "…"
	apply_control_text(control, text, color)

func apply_control_text(control: Control, text: String, color := Color.TRANSPARENT) -> void:
	var value := [text, color]
	if control.get_meta("_ui_view_text", []) == value:
		return
	if control is Label:
		(control as Label).text = text
	elif control is RichTextLabel:
		UiRichText.set_source(control, text, _resources)
	elif control is LineEdit:
		(control as LineEdit).text = text
	else:
		diagnostics.skipped_binding(str(control.get_meta("eu4_name", "")))
		return
	if color != Color.TRANSPARENT:
		control.add_theme_color_override("default_color" if control is RichTextLabel else "font_color", color)
	else:
		UiType.apply_font_color(control, UiType.face_of(control))
	control.set_meta("_ui_view_text", value)
	if _tooltip_refs.has(control.get_instance_id()) and control.mouse_filter == Control.MOUSE_FILTER_IGNORE:
		control.mouse_filter = Control.MOUSE_FILTER_PASS

func set_tooltip_any(names: Array[String], text: String) -> void:
	set_tooltip(_resolve_alias(names), text)

func set_tooltip(name: String, text: String) -> void:
	var control := _require(name)
	if control != null:
		control.tooltip_text = text

func set_tooltip_ref(name: String, tooltip_id: String, scope_args: Dictionary = {}) -> void:
	set_control_tooltip_ref(_require(name), tooltip_id, scope_args)

func set_control_tooltip_ref(control: Control, tooltip_id: String, scope_args: Dictionary = {}) -> void:
	if control == null:
		return
	var id := control.get_instance_id()
	var reference := {"tooltip_id": tooltip_id, "scope_args": scope_args.duplicate(true)}
	if _tooltip_refs.has(id) and control.get_meta("ui_tooltip_ref", {}) == reference:
		return
	_clear_tooltip_ref(id)
	if tooltip_id.is_empty():
		control.remove_meta("ui_tooltip_ref")
		return
	control.set_meta("ui_tooltip_ref", reference)
	var manager := tooltip_manager
	if not is_instance_valid(manager):
		var tree := Engine.get_main_loop() as SceneTree
		var game := tree.root.get_node_or_null("GameSession") if tree != null else null
		if game != null:
			manager = game.ui_tooltip_manager
	if not is_instance_valid(manager):
		return
	var entered := manager.begin_hover.bind(control, tooltip_id, scope_args.duplicate(true))
	var original_filter := control.mouse_filter
	if original_filter == Control.MOUSE_FILTER_IGNORE:
		control.mouse_filter = Control.MOUSE_FILTER_PASS
	var legacy_text := control.tooltip_text
	control.tooltip_text = ""
	control.mouse_entered.connect(entered)
	_tooltip_refs[id] = {"control": weakref(control), "manager": manager, "mouse_filter": original_filter,
		"legacy_text": legacy_text, "entered": entered}
	if control.is_inside_tree() and control.get_viewport().gui_get_hovered_control() == control:
		entered.call()

func _clear_tooltip_ref(id: int) -> void:
	if not _tooltip_refs.has(id):
		return
	var binding := _tooltip_refs[id]
	_tooltip_refs.erase(id)
	var control := binding.control.get_ref() as Control
	if control == null:
		return
	if control.mouse_entered.is_connected(binding.entered):
		control.mouse_entered.disconnect(binding.entered)
	control.mouse_filter = binding.mouse_filter
	control.tooltip_text = binding.legacy_text
	var manager: UiTooltipManager = binding.manager
	if is_instance_valid(manager):
		manager.end_hover(control)

func set_rich_text(name: String, value: Variant) -> void:
	var control := _require(name)
	if control is RichTextLabel:
		if value is Array:
			UiRichText.render(control, value, _resources)
		else:
			UiRichText.set_source(control, "" if value == null else str(value), _resources)
		control.remove_meta("_ui_view_text")
		if _tooltip_refs.has(control.get_instance_id()) and control.mouse_filter == Control.MOUSE_FILTER_IGNORE:
			control.mouse_filter = Control.MOUSE_FILTER_PASS
	elif control != null:
		diagnostics.skipped_binding(name)

func set_color_token(name: String, token: Variant) -> void:
	var control := _require(name)
	if control == null:
		return
	if token is Color:
		control.self_modulate = token
	elif token == null or str(token).is_empty():
		control.self_modulate = Color.WHITE
	else:
		var name_token := str(token)
		if UiSpec.THEME_TOKENS.has(name_token) and UiSpec.THEME_TOKENS[name_token].has("color"):
			control.self_modulate = UiSpec.THEME_TOKENS[name_token].color
			return
		var rgb := _resources.backend.resolve_color(name_token) if _resources.backend != null else {}
		if rgb.is_empty() and not Color.html_is_valid(str(token)):
			diagnostics.skipped_binding(name + ".color_token")
			return
		control.self_modulate = Color.html(str(token)) if rgb.is_empty() else Color8(rgb.r, rgb.g, rgb.b)

func localise_binding(key: String, args: Array) -> String:
	var text := str(_resources.backend.localisation_source(key)) if _resources.backend != null else key
	if text.is_empty(): text = key
	# Indexed placeholders are literal substitutions, not a second format language.
	for index in args.size():
		var value: Variant = args[index]
		text = text.replace("{%d}" % index, "" if value == null else str(value))
	return text

func set_range_value(name: String, value: float) -> void:
	var control := _require(name)
	if control is Range:
		control.set_value_no_signal(value)
	elif control != null:
		diagnostics.skipped_binding(name)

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
		UiRuntime.set_window_shown(control, visible)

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
	set_control_frame(control, frame)

func set_control_frame(control: Control, frame: int) -> void:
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
			var callbacks: Array = control.get_meta("ui_bound_presses", [])
			callbacks.append(callback)
			control.set_meta("ui_bound_presses", callbacks)
	elif control != null:
		diagnostics.skipped_binding(str(control.get_meta("eu4_name", "")))

func bind_checkbox(name: String, callback: Callable) -> void:
	var control := _require(name)
	if control is BaseButton and callback.is_valid():
		(control as BaseButton).toggled.connect(callback)
	elif control != null:
		diagnostics.skipped_binding(name)

func bind_list(name: String, template_name: String, items: Array, row_binder: Callable) -> void:
	var controller := _list_controller(name, template_name, UiListController.Mode.POOLED)
	if controller != null:
		# Legacy bind_list starts each bind with fresh template defaults.
		controller.bind_items([])
		controller.bind_items(items, "", row_binder)

func bind_keyed_list(control_name: String, template_name: String, items: Array, key_field: String,
		row_binder: Callable, within: Control = null, after_bind := Callable()) -> void:
	var controller := _list_controller(control_name, template_name, UiListController.Mode.POOLED, key_field, within)
	if controller != null:
		controller.after_bind = after_bind
		controller.bind_items(items, key_field, row_binder)

func bind_grid(control_name: String, template_name: String, items: Array, key_field: String, row_binder: Callable,
		reader := Callable(), after_bind := Callable()) -> void:
	var controller := _list_controller(control_name, template_name, UiListController.Mode.GRID, key_field)
	if controller != null:
		controller.after_bind = after_bind
		controller.bind_items(items, key_field, row_binder, reader)

## 按实际滚动区域和模板行高准备首屏，复用绑定时的列表池。
func reserve_keyed_list(anchor: Control, control_name: String, template_name: String,
		key_field: String, within: Control = null) -> int:
	var controller := _list_controller(control_name, template_name, UiListController.Mode.POOLED, key_field, within)
	return controller.reserve_first_screen(anchor) if controller != null else 0


func bind_window(control_name: String, template_name: String, total: int, fetch: Callable,
		binder: Callable, within: Control = null) -> void:
	var controller := _list_controller(control_name, template_name, UiListController.Mode.POOLED, "id", within)
	if controller != null:
		controller.bind_window(total, fetch, binder)


func bind_virtual_list(control_name: String, template_name: String, total_count: int, row_height: float,
		range_fetcher: Callable, row_binder: Callable, overscan: int = 3, within: Control = null,
		preserve_list_layout := false, reader := Callable()) -> void:
	var controller := _list_controller(control_name, template_name, UiListController.Mode.VIRTUAL, "", within, preserve_list_layout)
	if controller != null:
		controller.bind_virtual(total_count, row_height, range_fetcher, row_binder, overscan, reader)

func bind_overlapping(name: String, items: Array, item_binder: Callable) -> void:
	var controller := _list_controller(name, "", UiListController.Mode.OVERLAPPING)
	if controller != null:
		var key_field := "id"
		for item in items:
			if not item is Dictionary or item.get("id") == null:
				key_field = ""
				break
		controller.bind_items(items, key_field, item_binder)

func list_controller(name: String) -> UiListController:
	return _list_controllers.get(_list_host(get_control(name)))

func _list_controller(name: String, template_name: String, mode: UiListController.Mode,
		key_field := "", within: Control = null, preserve_list_layout := false) -> UiListController:
	var control := get_control_in(within, name) if within != null else _require(name)
	if control == null:
		return null
	var host := _list_host(control)
	if host == null or (mode == UiListController.Mode.VIRTUAL and not control is ScrollContainer) or (mode == UiListController.Mode.GRID and not host is GridContainer):
		diagnostics.skipped_binding(name)
		return null
	var current: UiListController = _list_controllers.get(host)
	var schema := [mode, template_name, key_field, preserve_list_layout]
	if current != null:
		if host.get_meta("ui_list_schema") == schema:
			return current
		current.dispose()
	var template := _list_template(host, template_name) if not template_name.is_empty() else null
	for child in host.get_children():
		child.free()
	current = UiListController.new(host, mode, template, _resources, diagnostics, name, runtime, preserve_list_layout)
	_list_controllers[host] = current
	host.set_meta("ui_list_schema", schema)
	return current

## 只为动态行创建网格，列表边距、裁剪和模板自身偏移仍由原声明负责。
func set_list_grid_step(slot: String, step: Vector2) -> void:
	var scroll := get_control(slot) as ScrollContainer
	if scroll == null or not step.is_finite() or step.x <= 0 or step.y <= 0:
		return
	var host := _list_host(scroll)
	if not host is VBoxContainer or host.get_child_count() != 0:
		return
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_SHOW_NEVER
	var grid := GridContainer.new()
	grid.name = "RowGrid"
	grid.mouse_filter = Control.MOUSE_FILTER_IGNORE
	host.add_child(grid)
	var arrange := func() -> void:
		if grid.get_child_count() == 0:
			return
		var first := grid.get_child(0) as Control
		var cell := first.get_combined_minimum_size()
		var available := scroll.size.x - scroll.get_theme_stylebox("panel").get_minimum_size().x
		var columns := maxi(1, 1 + floori((available - cell.x) / step.x))
		if grid.columns != columns:
			grid.columns = columns
		for axis in [Vector2.AXIS_X, Vector2.AXIS_Y]:
			var key := "h_separation" if axis == Vector2.AXIS_X else "v_separation"
			var gap := roundi(step[axis] - cell[axis])
			if grid.get_theme_constant(key) != gap:
				grid.add_theme_constant_override(key, gap)
	grid.pre_sort_children.connect(arrange)
	scroll.resized.connect(arrange)


func _list_host(control: Control) -> Container:
	if not control is ScrollContainer:
		return control as Container
	var items := control.get_node_or_null("Items") as Container
	if items != null and items.has_node("RowGrid"):
		return items.get_node("RowGrid") as GridContainer
	return items

func _list_template(host: Container, template_name: String) -> Control:
	if _templates.has(template_name):
		return _templates[template_name]
	var templates: Dictionary = _detached_templates.get(host.get_instance_id(), {})
	if templates.has(template_name):
		return templates[template_name]
	for child in host.get_children():
		if child is Control and child.get_meta("eu4_name", "") == template_name:
			host.remove_child(child)
			templates[template_name] = child
			_detached_templates[host.get_instance_id()] = templates
			return child
	return runtime.top_level_template(template_name) if is_instance_valid(runtime) else null

func inspect_slots() -> Dictionary:
	var slots := {}
	if is_instance_valid(root):
		_inspect_slots_in(root, slots)
	return slots

func _inspect_slots_in(node: Control, slots: Dictionary) -> void:
	var names: Array = Array(node.get_meta("ui_slots", [])).duplicate()
	var logical_name: String = node.get_meta("eu4_name", "")
	if not logical_name.is_empty() and logical_name not in names:
		names.append(logical_name)
	for slot: String in names:
		if not slots.has(slot):
			slots[slot] = {"name": logical_name, "class": node.get_class(), "path": str(root.get_path_to(node)),
				"visible": node.visible, "tooltip_ref": node.get_meta("ui_tooltip_ref", {}).duplicate(true)}
	for child in node.get_children():
		if child is Control and not child.is_queued_for_deletion():
			_inspect_slots_in(child, slots)

# Preserve authored children and remove bind-time widgets and connections before rebinding another key.
static func capture_row_defaults(row: Control) -> void:
	var defaults := {"min_size": row.custom_minimum_size, "tooltip": row.tooltip_text,
		"tooltip_ref": row.get_meta("ui_tooltip_ref", {}), "visible": row.visible}
	if row.has_meta("ui_text_tooltip"):
		defaults.text_tooltip = row.get_meta("ui_text_tooltip")
	if row is Button or row is Label or row is LineEdit or row is RichTextLabel:
		defaults["text"] = row.text
	if row is RichTextLabel:
		defaults["segments"] = row.get_meta("ui_rich_segments", [])
	if row is BaseButton:
		defaults["disabled"] = row.disabled
		defaults["pressed"] = row.button_pressed
	if row is TextureRect:
		defaults["texture"] = row.texture
	if row is Range:
		defaults["value"] = row.value
	row.set_meta("ui_row_defaults", defaults)
	for child in row.get_children():
		if child is Control:
			capture_row_defaults(child)

static func reset_pooled_row(row: Control, cache: UiFontCache = null) -> void:
	row.remove_meta("_ui_view_text")
	row.remove_meta("_ui_view_frame")
	row.z_index = 0
	var defaults: Dictionary = row.get_meta("ui_row_defaults", {})
	if defaults.is_empty():
		return
	row.custom_minimum_size = defaults.min_size
	row.tooltip_text = defaults.tooltip
	if row.has_meta("ui_text_tooltip") or defaults.has("text_tooltip"):
		row.set_meta("ui_text_tooltip", defaults.get("text_tooltip"))
	row.set_meta("ui_tooltip_ref", null if defaults.tooltip_ref.is_empty() else defaults.tooltip_ref)
	row.visible = defaults.visible
	if defaults.has("text"):
		row.text = defaults.text
	if row is RichTextLabel:
		if not defaults.segments.is_empty():
			UiRichText.render(row, defaults.segments, cache)
		else:
			row.remove_meta("ui_rich_segments")
	if row is BaseButton:
		for callback: Callable in row.get_meta("ui_bound_presses", []):
			if row.pressed.is_connected(callback):
				row.pressed.disconnect(callback)
		row.remove_meta("ui_bound_presses")
		row.disabled = defaults.disabled
		row.set_pressed_no_signal(defaults.pressed)
	if row is TextureRect:
		row.texture = defaults.texture
	if row is Range:
		row.set_value_no_signal(defaults.value)
	for child in row.get_children():
		if child is Control and child.has_meta("ui_row_defaults"):
			reset_pooled_row(child, cache)
		else:
			child.free()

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

## 在当前窗口实例内查找唯一槽位，使用来源文档的模板创建一个实例。
## markers 可指定原点，或按「原点、步长、列数」指定网格中的 cell。
func mount_template(template_name: String, slot_name: String, within: Control = null,
		source: UiRuntime = null, physical_host: Control = null,
		markers := PackedStringArray(), cell := 0) -> Control:
	var logical := _unique_slot(slot_name, within)
	if logical == null:
		return null
	var owner := source if source != null else runtime
	var template := owner.top_level_template(template_name) if is_instance_valid(owner) else null
	if template == null:
		diagnostics.skipped_binding("template:" + template_name)
		return null
	var instance := UiRuntime.clone_template(template, owner.font_cache)
	if not owner.place_template(instance, logical, physical_host, markers, cell):
		instance.free()
		return null
	instance.show()
	return instance

## 挂载按列表宽度裁剪的原版行；行的声明高度仍参与正常排布。
func mount_clipped_list_template(template_name: String, slot_name: String, within: Control = null,
		source: UiRuntime = null, physical_host: Control = null) -> Control:
	var row := mount_template(template_name, slot_name, within, source, physical_host)
	if row != null:
		UiRuntime.placement_owner(row).clip_template_list_cross_axis(row)
	return row

## 以原版重叠盒的宽度、对齐与间距排列模板；在滚动列表内时限制到列表裁剪边。
func mount_overlapping_templates(template_name: String, slot_name: String, count: int,
		within: Control, source: UiRuntime = null) -> Array[Control]:
	var rows: Array[Control] = []
	var box := _unique_slot(slot_name, within) as BoxContainer
	if box == null:
		return rows
	for index in count:
		var row := mount_template(template_name, slot_name, within, source)
		if row == null: break
		rows.append(row)
	var parent := box.get_parent()
	while parent != null and not parent is ScrollContainer:
		parent = parent.get_parent()
	var scroll := parent as ScrollContainer
	box.sort_children.connect(UiListController.fit_template_overlap.bind(box, scroll))
	if scroll != null:
		scroll.resized.connect(box.queue_sort)
	UiListController.fit_template_overlap(box, scroll)
	return rows

## 现有实例沿用原先负责布局的运行时；传入 source 时由它接管。
func move_template(instance: Control, slot_name: String, within: Control = null,
		physical_host: Control = null, source: UiRuntime = null) -> bool:
	if not is_instance_valid(instance) or not instance.has_meta("ui_template_instance"):
		var reason := "static_move:%s" % str(instance.get_meta("eu4_name", "")) if is_instance_valid(instance) else "invalid"
		push_error("move_template 仅允许移动已挂载的动态模板，禁止搬移静态 .gui 控件：%s" % reason)
		diagnostics.skipped_binding(reason)
		return false
	var logical := _unique_slot(slot_name, within)
	var owner := source if source != null else UiRuntime.placement_owner(instance)
	if owner == null:
		owner = runtime
	return logical != null and is_instance_valid(owner) and owner.place_template(instance, logical, physical_host)

func _unique_slot(name: String, within: Control) -> Control:
	var scope := within if within != null else root
	var matches: Array[Control] = []
	if is_instance_valid(scope):
		_collect_slots(scope, name, matches)
	if matches.is_empty():
		diagnostics.missing_control(name)
	elif matches.size() != 1:
		diagnostics.skipped_binding("ambiguous slot:" + name)
	else:
		return matches[0]
	return null

func _collect_slots(node: Control, name: String, matches: Array[Control]) -> void:
	if node.is_queued_for_deletion():
		return
	if node.get_meta("eu4_name", "") == name or name in node.get_meta("ui_slots", []):
		matches.append(node)
	for child in node.get_children():
		if child is Control and not child.has_meta("ui_template_instance") and not child.has_meta("_ui_list_row"):
			_collect_slots(child, name, matches)

func set_button_text_any(names: Array[String], text: String) -> void:
	set_button_text(_resolve_alias(names), text)

func set_button_text(name: String, text: String) -> void:
	var control := _require(name)
	if control == null:
		return
	if control is Button:
		(control as Button).text = text
	else:
		diagnostics.skipped_binding(name)
