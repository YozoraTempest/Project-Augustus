# SPDX-License-Identifier: GPL-3.0-only
class_name UiListController
extends RefCounted

enum Mode { POOLED, GRID, VIRTUAL, OVERLAPPING }

var mode: Mode
var template: Control
var _host: Container
var _scroll: ScrollContainer
var _cache: UiFontCache
var _diagnostics: UiDiagnostics
var _slot_name: String
var _runtime: WeakRef
var _rows: Dictionary = {}
var _pool := UiNodePool.new()
var _binding := 0
var _top: Control
var _bottom: Control
var _total_count := 0
var _row_height := 1.0
var _row_stride := 1.0
var _overscan := 3
var _fetch: Callable
var _bind_row: Callable
var _window := Vector2i(-1, -1)
var _first_visible := 0
var _overlap_spacing := 0
var _list_spacing := 0
var _preserve_list_layout := false
var _virtual_gap := 0.0

## Keep generated rows directly under the authored layout container, without
## replacing its original children or introducing a second layout pass.
static func replace_contents(host: BoxContainer, defer_release := false) -> BoxContainer:
	if not host.has_meta("ui_authored_list_children"):
		var authored := {}
		for child: Node in host.get_children():
			authored[child.get_instance_id()] = true
		host.set_meta("ui_authored_list_children", authored)
	retire_rows(generated_rows(host), defer_release)
	return host

static func generated_rows(host: BoxContainer) -> Array[Node]:
	var rows: Array[Node] = []
	if host.has_meta("ui_authored_list_children"):
		var authored: Dictionary = host.get_meta("ui_authored_list_children")
		for child: Node in host.get_children():
			if not authored.has(child.get_instance_id()):
				rows.append(child)
	return rows

## For keyed surfaces with custom placement wrappers and non-recyclable
## callbacks, release the removed rows together. The caller retains live keys.
## Defer destruction when a row signal triggers its own replacement.
static func retire_rows(rows: Array[Node], defer_release := false) -> void:
	if rows.is_empty():
		return
	var retired := Node.new()
	for row: Node in rows:
		row.get_parent().remove_child(row)
		retired.add_child(row)
	if defer_release:
		retired.queue_free()
	else:
		retired.free()

func _init(host: Container, list_mode: Mode = Mode.POOLED, row_template: Control = null,
		cache: UiFontCache = null, diagnostics: UiDiagnostics = null, slot_name := "", runtime: UiRuntime = null,
		preserve_list_layout := false) -> void:
	_host = host
	mode = list_mode
	template = row_template
	_cache = cache
	_diagnostics = diagnostics
	_slot_name = slot_name
	_runtime = weakref(runtime) if runtime != null else null
	if mode == Mode.OVERLAPPING:
		_overlap_spacing = int(host.get_meta("spacing", host.get_theme_constant("separation")))
		_host.resized.connect(_layout_overlap)
	elif mode == Mode.VIRTUAL:
		_scroll = host.get_parent() as ScrollContainer
		_list_spacing = host.get_theme_constant("separation")
		_preserve_list_layout = preserve_list_layout
		if _preserve_list_layout:
			_virtual_gap = float(host.get_meta("ui_list_spacing", _list_spacing))
		else:
			host.add_theme_constant_override("separation", 0)
		_top = _spacer("TopSpacer")
		_bottom = _spacer("BottomSpacer")
		_scroll.get_v_scroll_bar().value_changed.connect(_on_scroll)
		_scroll.resized.connect(_update_window)
	if _host.get_parent() is ScrollContainer:
		_apply_scroll_cross_overhang()

func _apply_scroll_cross_overhang() -> void:
	var scroll := _host.get_parent() as ScrollContainer
	if scroll == null:
		return
	var horizontal := _host is HBoxContainer
	var vertical := _host is VBoxContainer
	var next := Vector2.ZERO
	if template != null and (horizontal or vertical):
		var minimum := _min_cross_offset(template, Vector2.ZERO, horizontal)
		if horizontal:
			next.y = minf(0.0, minimum)
		elif vertical:
			next.x = minf(0.0, minimum)
	var prev: Vector2 = scroll.get_meta("ui_scroll_cross_overhang", Vector2.ZERO)
	var delta := next - prev
	if delta.is_zero_approx():
		return
	if not scroll.has_meta("ui_scroll_cross_overhang"):
		var source := scroll.get_theme_stylebox("panel")
		var override_panel: StyleBox = source.duplicate() if source != null else StyleBoxEmpty.new()
		scroll.add_theme_stylebox_override("panel", override_panel)
	var panel := scroll.get_theme_stylebox("panel")
	if panel == null:
		panel = StyleBoxEmpty.new()
		scroll.add_theme_stylebox_override("panel", panel)
	if not is_zero_approx(delta.y):
		panel.set_content_margin(SIDE_TOP, maxf(0.0, panel.get_margin(SIDE_TOP) - delta.y))
	if not is_zero_approx(delta.x):
		panel.set_content_margin(SIDE_LEFT, maxf(0.0, panel.get_margin(SIDE_LEFT) - delta.x))
	scroll.position += delta
	scroll.size -= delta
	scroll.set_meta("ui_scroll_cross_overhang", next)

func _min_cross_offset(node: Control, offset: Vector2, horizontal: bool) -> float:
	var minimum := offset.y if horizontal else offset.x
	for child in node.get_children():
		if child is Control and not child.top_level:
			var child_control := child as Control
			minimum = minf(minimum,
				_min_cross_offset(child_control, offset + child_control.position, horizontal))
	return minimum

func bind_items(items: Array, key_field: String = "id", row_binder: Callable = Callable()) -> void:
	var entries := {}
	var capacity := UiBuilder.grid_capacity(_host) if mode == Mode.GRID else items.size()
	for index in items.size():
		if entries.size() >= capacity:
			break
		var item: Variant = items[index]
		var key: Variant = index if key_field.is_empty() else (item.get(key_field) if item is Dictionary else null)
		if key == null or entries.has(key):
			if _diagnostics != null:
				_diagnostics.skipped_binding(_slot_name)
			continue
		entries[key] = item
	_reconcile(entries, row_binder)
	if mode == Mode.OVERLAPPING:
		_layout_overlap()

func bind_virtual(total_count: int, row_height: float, range_fetcher: Callable, row_binder: Callable, overscan: int = 3) -> void:
	_total_count = maxi(0, total_count)
	_row_height = maxf(1.0, row_height)
	_row_stride = maxf(1.0, _row_height + _virtual_gap)
	_overscan = maxi(0, overscan)
	_fetch = range_fetcher
	_bind_row = row_binder
	_window = Vector2i(-1, -1)
	_update_window()

func first_visible_index() -> int:
	return _first_visible

func pool_stats() -> Dictionary:
	return {"active": _rows.size(), "pooled": _pool.available.size(), "total_created": _pool.total_created, "reused": _pool.reused}

func dispose() -> void:
	if is_instance_valid(_scroll) and is_instance_valid(_host):
		_scroll.get_v_scroll_bar().value_changed.disconnect(_on_scroll)
		_scroll.resized.disconnect(_update_window)
		if not _preserve_list_layout:
			_host.add_theme_constant_override("separation", _list_spacing)
	if is_instance_valid(_host) and mode == Mode.OVERLAPPING:
		_host.resized.disconnect(_layout_overlap)
	for entry: Dictionary in _rows.values():
		if is_instance_valid(entry.row):
			if is_instance_valid(_host):
				UiRuntime.detach_list_row(entry.row, _host)
			entry.row.free()
	for spacer in [_top, _bottom]:
		if is_instance_valid(spacer):
			spacer.free()
	_rows.clear()
	_pool.clear()
	_fetch = Callable()
	_bind_row = Callable()
	_host = null
	_scroll = null

func _reconcile(entries: Dictionary, binder: Callable, start_index := -1) -> void:
	_binding += 1
	var binding := _binding
	for key: Variant in _rows.keys():
		if not entries.has(key):
			var row: Control = _rows[key].row
			row.hide()
			UiRuntime.detach_list_row(row, _host)
			_pool.recycle(row)
			_rows.erase(key)
	var arity := binder.get_argument_count() if binder.is_valid() else 0
	var first_position := 1 if mode == Mode.VIRTUAL else 0
	var position := first_position
	var budget := 0
	if entries.size() > _rows.size() + _pool.available.size() and _host.is_visible_in_tree():
		if mode == Mode.VIRTUAL or mode == Mode.GRID:
			budget = int((_scroll if mode == Mode.VIRTUAL else _host).get_meta("ui_mount_budget_usec", 0))
	var deadline := Time.get_ticks_usec() + budget
	var columns := (_host as GridContainer).columns if mode == Mode.GRID else 1
	for key: Variant in entries:
		var item: Variant = entries[key]
		var version: Variant = item.get("_ver") if item is Dictionary else null
		var is_new := not _rows.has(key)
		var previous: Dictionary = _rows.get(key, {})
		var row: Control = _checkout() if is_new else previous.row
		var arranged: Node = row if row.get_parent() == _host else row.get_parent()
		if arranged.get_index() != position:
			_host.move_child(arranged, position)
		var row_index := start_index + position - 1 if mode == Mode.VIRTUAL else -1
		position += 1
		var index_changed: bool = previous.get("index", -1) != row_index and (arity == 3 or not _preserve_list_layout)
		if is_new or version == null or previous.version != version or index_changed:
			if arity == 3:
				binder.call(row, item, row_index if mode == Mode.VIRTUAL else is_new)
			elif arity == 2:
				binder.call(row, item)
		_rows[key] = {"row": row, "version": version, "index": row_index}
		# 已有行当帧更新。只拆分尚未创建的整行，空余高度留在底部，滚动条长度保持不变。
		if budget > 0 and _rows.size() == position - first_position and _rows.size() < entries.size() \
				and _rows.size() % columns == 0 and Time.get_ticks_usec() >= deadline:
			if mode == Mode.VIRTUAL:
				_set_spacer_extent(_bottom, _total_count - start_index - _rows.size())
			await _host.get_tree().process_frame
			if binding != _binding or not is_instance_valid(_host) or not _host.is_visible_in_tree():
				return
			deadline = Time.get_ticks_usec() + budget
	if budget > 0 and mode == Mode.VIRTUAL:
		_set_spacer_extent(_bottom, _total_count - start_index - entries.size())

func _checkout() -> Control:
	var row := _pool.take()
	if row == null:
		if template != null:
			row = UiRuntime.clone_template(template, _cache)
		elif mode == Mode.OVERLAPPING:
			var icon := TextureRect.new()
			icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
			icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
			row = icon
		else:
			row = Button.new()
		row.set_meta("_ui_list_row", true)
		UiView.capture_row_defaults(row)
		_pool.total_created += 1
	else:
		UiView.reset_pooled_row(row, _cache)
	if mode == Mode.GRID:
		row.custom_minimum_size = row.custom_minimum_size.max(_host.get_meta("ui_grid_slot_size", Vector2.ZERO))
	elif mode == Mode.VIRTUAL:
		row.custom_minimum_size.y = _row_height
		row.size_flags_vertical = Control.SIZE_FILL
	elif mode == Mode.OVERLAPPING:
		row.mouse_filter = Control.MOUSE_FILTER_PASS
		if not row.mouse_entered.is_connected(_raise_row.bind(row)):
			row.mouse_entered.connect(_raise_row.bind(row))
			row.mouse_exited.connect(_lower_row.bind(row))
	var runtime := _runtime.get_ref() as UiRuntime if _runtime != null else null
	if runtime != null:
		runtime.attach_list_row(row, _host, mode == Mode.POOLED or _preserve_list_layout)
	else:
		_host.add_child(row)
	row.show()
	return row

func _layout_overlap() -> void:
	var host := _host as BoxContainer
	if host == null:
		return
	var natural_width := 0.0
	for entry: Dictionary in _rows.values():
		natural_width += entry.row.get_combined_minimum_size().x
	_fit_overlap_spacing(host, host.size.x, _overlap_spacing, natural_width, _rows.size() - 1)

## 计算重叠模板实际能使用的宽度，再由原生容器处理行定位和对齐。
static func fit_template_overlap(box: BoxContainer, scroll: ScrollContainer) -> void:
	var declared: Vector2 = box.get_meta("eu4_box", box.size)
	var width := declared.x
	if scroll != null:
		var from_scroll: Variant = UiRuntime.DISPLAY_HOST.relative_transform(scroll, box)
		if from_scroll != null:
			var right := scroll.size.x - scroll.get_theme_stylebox("panel").get_margin(SIDE_RIGHT)
			var clip_end: Vector2 = from_scroll * Vector2(right, 0.0)
			width = clampf(clip_end.x, 0.0, width)
	var natural_width := 0.0
	var gaps := -1
	for row in box.get_children():
		if row is Control and row.visible and not row.top_level:
			natural_width += row.get_combined_minimum_size().x
			gaps += 1
	_fit_overlap_spacing(box, width, int(box.get_meta("spacing", 0)), natural_width, gaps)
	if not is_equal_approx(box.size.x, width):
		box.size.x = width

static func _fit_overlap_spacing(host: BoxContainer, width: float, declared: int,
		natural_width: float, gaps: int) -> void:
	var spacing := declared
	if gaps > 0 and width > 0.0:
		spacing = mini(spacing, floori((width - natural_width) / gaps))
	if host.get_theme_constant("separation") != spacing:
		host.add_theme_constant_override("separation", spacing)

func _raise_row(row: Control) -> void:
	row.z_index = 1

func _lower_row(row: Control) -> void:
	row.z_index = 0

func _spacer(name: String) -> Control:
	var spacer := Control.new()
	spacer.name = name
	spacer.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_host.add_child(spacer)
	return spacer

func _on_scroll(_offset: float) -> void:
	_update_window()

func _update_window() -> void:
	if not _fetch.is_valid():
		return
	var viewport_height := maxf(_scroll.size.y - _scroll.get_theme_stylebox("panel").get_minimum_size().y, _row_height)
	var content_height := _total_count * _row_stride - _virtual_gap
	var offset := clampf(_scroll.get_v_scroll_bar().value, 0.0, maxf(0.0, content_height - viewport_height))
	_first_visible = floori(offset / _row_stride)
	var start := maxi(0, _first_visible - _overscan)
	var end := mini(_total_count, ceili((offset + viewport_height) / _row_stride) + _overscan)
	var next := Vector2i(start, end)
	if next == _window:
		return
	_window = next
	var items: Array = _fetch.call(start, end - start) if end > start else []
	var entries := {}
	for index in items.size():
		var item: Variant = items[index]
		var key: Variant = item.get("id", item.get("key")) if item is Dictionary else null
		# Positional providers remain usable. A tagged positional key cannot alias a scalar ID.
		if key == null or entries.has(key):
			key = ["index", start + index]
		entries[key] = item
	_set_spacer_extent(_top, start)
	_set_spacer_extent(_bottom, _total_count - start - items.size())
	_reconcile(entries, _bind_row, start)
	for entry: Dictionary in _rows.values():
		if entry.row.custom_minimum_size.y != _row_height:
			entry.row.custom_minimum_size.y = _row_height


func _set_spacer_extent(spacer: Control, count: int) -> void:
	# BoxContainer inserts the gap at the spacer boundary.
	if _preserve_list_layout:
		spacer.visible = count > 0
	spacer.custom_minimum_size.y = maxf(0.0, count * _row_stride - _virtual_gap)


class UiNodePool extends RefCounted:
	const CAPACITY := 64
	var available: Array[Control] = []
	var total_created := 0
	var reused := 0

	func _notification(what: int) -> void:
		if what == NOTIFICATION_PREDELETE:
			for row in available:
				row.free()

	func take() -> Control:
		if available.is_empty():
			return null
		reused += 1
		return available.pop_back()

	func recycle(row: Control) -> void:
		if available.size() < CAPACITY:
			available.append(row)
		else:
			row.free()

	func clear() -> void:
		for row in available:
			row.free()
		available.clear()
