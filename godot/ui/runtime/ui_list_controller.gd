# SPDX-License-Identifier: GPL-3.0-only
class_name UiListController
extends RefCounted

enum Mode { POOLED, GRID, VIRTUAL, OVERLAPPING }

var mode: Mode
var template: Control
var after_bind := Callable()
var _host: Container
var _scroll: ScrollContainer
var _cache: UiFontCache
var _diagnostics: UiDiagnostics
var _slot_name: String
var _runtime: WeakRef
var _rows: Dictionary = {}
var _staged: Dictionary = {}
var _primed: Array[Control] = []
var _item_keys: Array = []
var _pool := UiNodePool.new()
var _reader: Callable
var _row_cost := 0
var _keyed := false
var _top: Control
var _bottom: Control
var _total_count := 0
var _row_height := 1.0
var _row_stride := 1.0
var _overscan := 3
var _fetch: Callable
var _bind_row: Callable
var _pending_entries: Dictionary = {}
var _window := Vector2i(-1, -1)
var _first_visible := 0
var _overlap_spacing := 0
var _list_spacing := 0
var _preserve_list_layout := false
var _virtual_gap := 0.0
var _cross_axis := -1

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
	if mode != Mode.OVERLAPPING:
		_host.visibility_changed.connect(_visibility_changed)
	if mode == Mode.OVERLAPPING:
		_overlap_spacing = int(host.get_meta("spacing", host.get_theme_constant("separation")))
		_host.resized.connect(_layout_overlap)
	elif mode == Mode.VIRTUAL:
		_enable_virtual(preserve_list_layout)
	if _host.get_parent() is ScrollContainer:
		_apply_scroll_cross_overhang()

func _enable_virtual(preserve: bool) -> void:
	mode = Mode.VIRTUAL
	_scroll = _host.get_parent() as ScrollContainer
	_list_spacing = _host.get_theme_constant("separation")
	_preserve_list_layout = preserve
	if preserve:
		_virtual_gap = float(_host.get_meta("ui_list_spacing", _list_spacing))
	else:
		_host.add_theme_constant_override("separation", 0)
	_top = _spacer("TopSpacer")
	_bottom = _spacer("BottomSpacer")
	_scroll.get_v_scroll_bar().value_changed.connect(_on_scroll)
	_scroll.resized.connect(_update_window)


func _apply_scroll_cross_overhang() -> void:
	var scroll := _host.get_parent() as ScrollContainer
	if scroll == null:
		return
	var horizontal := _host is HBoxContainer
	var vertical := _host is VBoxContainer
	var next := Vector2.ZERO
	if template != null and (horizontal or vertical):
		_cross_axis = Vector2.AXIS_Y if horizontal else Vector2.AXIS_X
		next[_cross_axis] = _min_cross_offset(template, Vector2.ZERO, horizontal)
	_resize_scroll_clip(scroll, next, Vector2.ZERO)


func _resize_scroll_clip(scroll: ScrollContainer, next: Vector2, trailing: Vector2) -> void:
	var prev: Vector2 = scroll.get_meta("ui_scroll_cross_overhang", Vector2.ZERO)
	var prev_end: Vector2 = scroll.get_meta("ui_scroll_cross_end", Vector2.ZERO)
	var delta := next - prev
	var growth := trailing - prev_end
	if delta.is_zero_approx() and growth.is_zero_approx():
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
	# 末端扩出的空间留在边距内，避免改变行宽和靠右锚点。
	if not is_zero_approx(growth.x):
		panel.set_content_margin(SIDE_RIGHT, maxf(0.0, panel.get_margin(SIDE_RIGHT) + growth.x))
	if not is_zero_approx(growth.y):
		panel.set_content_margin(SIDE_BOTTOM, maxf(0.0, panel.get_margin(SIDE_BOTTOM) + growth.y))
	scroll.position += delta
	scroll.size += growth - delta
	scroll.set_meta("ui_scroll_cross_overhang", next)
	scroll.set_meta("ui_scroll_cross_end", trailing)

func _min_cross_offset(node: Control, offset: Vector2, horizontal: bool) -> float:
	var minimum := offset.y if horizontal else offset.x
	for child in node.get_children():
		if child is Control and not child.top_level:
			var child_control := child as Control
			minimum = minf(minimum,
				_min_cross_offset(child_control, offset + child_control.position, horizontal))
	return minimum


func _interactive_end(node: Control, local: Transform2D) -> float:
	if not node.visible:
		return 0.0
	var edge := 0.0
	if (node is BaseButton or node is Slider or node is LineEdit) and node.mouse_filter != Control.MOUSE_FILTER_IGNORE:
		edge = (local * Rect2(Vector2.ZERO, node.size)).end[_cross_axis]
	if not node.clip_contents and node.get_child_count() > 0:
		for child in node.get_children():
			if child is Control and not child.top_level:
				edge = maxf(edge, _interactive_end(child, local * child.get_transform()))
	return edge


func _fit_scroll_end(edge: float) -> void:
	var scroll := _host.get_parent() as ScrollContainer
	var trailing: Vector2 = scroll.get_meta("ui_scroll_cross_end", Vector2.ZERO)
	if edge <= 0.0 and trailing.is_zero_approx():
		return
	var panel := scroll.get_theme_stylebox("panel")
	var leading: Vector2 = scroll.get_meta("ui_scroll_cross_overhang", Vector2.ZERO)
	var margin := panel.get_margin(SIDE_LEFT if _cross_axis == Vector2.AXIS_X else SIDE_TOP)
	var limit := scroll.size[_cross_axis] - trailing[_cross_axis] - margin
	if limit <= 0.0:
		return
	trailing[_cross_axis] = maxf(0.0, edge - limit)
	_resize_scroll_clip(scroll, leading, trailing)


func bind_items(items: Array, key_field: String = "id", row_binder: Callable = Callable(),
		reader := Callable()) -> void:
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
	_reader = reader
	_keyed = not key_field.is_empty()
	# 有独立版本的固定高长列表可以按窗口取行。整表回调和动态布局保持原有逐行语义。
	if mode == Mode.POOLED and _keyed and _rows.is_empty() and entries.size() > GameSession.ui_refresh.reads.INLINE \
			and not after_bind.is_valid() and row_binder.is_valid() and row_binder.get_argument_count() == 2 \
			and entries.values().all(func(item: Dictionary) -> bool: return item.has("_ver")):
		_use_declared_height()
	if mode == Mode.VIRTUAL:
		_item_keys = entries.keys()
		var fetch := func(start: int, count: int) -> Array:
			var values := []
			for index in range(start, start + count):
				values.append(entries[_item_keys[index]])
			return values
		bind_virtual(entries.size(), _row_height, fetch, row_binder, 0, reader)
		return
	_reconcile(entries, row_binder)
	if mode == Mode.OVERLAPPING:
		_layout_overlap()

## 只有声明能够决定实际步距时才使用可见区。动态尺寸、锚点、正向偏移由普通容器实测。
func _use_declared_height() -> void:
	if template == null or not _host is VBoxContainer or not _host.get_parent() is ScrollContainer \
			or template.position.y > 0.0 or template.has_meta("ui_layout_source") or not template.has_meta("eu4_box") \
			or float(_host.get_meta("ui_list_cell_extent", 0.0)) > 0.0:
		return
	var box: Vector2 = template.get_meta("eu4_box")
	var declared: Dictionary = template.get_meta("ui_declared_layout", {})
	var anchor := str(declared.get("layout", {}).get("mode", {}).get("anchor", "")).to_upper()
	if box.y <= 0.0 or declared.is_empty() or anchor not in ["", "UPPER_LEFT", "LEFT_UPPER"] \
			or not UiBuilder._extension_text(declared.get("extensions", []), "origo").is_empty() \
			or not str(_host.get_parent().get_meta("ui_list_row_origin_marker", "")).is_empty():
		return
	_row_height = box.y
	_enable_virtual(true)


## 只准备真实视口装得下的行，不读取隐藏页的游戏数据。
func reserve_first_screen(anchor: Control) -> int:
	if mode == Mode.POOLED and _rows.is_empty():
		_use_declared_height()
	if mode != Mode.VIRTUAL or _fetch.is_valid():
		return 0
	var height := _scroll.size.y - _scroll.get_theme_stylebox("panel").get_minimum_size().y
	var count := clampi(ceili(height / maxf(1.0, _row_height + _virtual_gap)), 1, UiNodePool.CAPACITY)
	GameSession.ui_refresh.reads.prepare(self, anchor, count - _primed.size(), _prime_row.bind(RowBatch.new()))
	return count


func _prime_row(batch: RowBatch) -> void:
	var row := _attach_row(_new_row(batch))
	var arranged: Control = row if row.get_parent() == _host else row.get_parent()
	arranged.hide()
	_primed.append(row)


## 数据源根据起始行和行数返回带 id 的记录。未声明行高的模板沿用容器测量。
func bind_window(total: int, fetch: Callable, binder: Callable) -> void:
	if mode == Mode.POOLED and _rows.is_empty():
		_use_declared_height()
	if mode == Mode.VIRTUAL:
		_item_keys = []
		bind_virtual(total, _row_height, fetch, binder, 0)
	else:
		bind_items(fetch.call(0, total), "id", binder)


func bind_virtual(total_count: int, row_height: float, range_fetcher: Callable, row_binder: Callable, overscan: int = 3,
		reader := Callable()) -> void:
	_reader = reader
	_total_count = maxi(0, total_count)
	_row_height = maxf(1.0, row_height)
	_row_stride = maxf(1.0, _row_height + _virtual_gap)
	_overscan = maxi(0, overscan)
	_fetch = range_fetcher
	_bind_row = row_binder
	_window = Vector2i(-1, -1)
	if _total_count == 0:
		_first_visible = 0
		_reconcile({}, row_binder, 0)
	else:
		_update_window()

func first_visible_index() -> int:
	return _first_visible

func pool_stats() -> Dictionary:
	return {"active": _rows.size(), "pooled": _pool.available.size(), "total_created": _pool.total_created, "reused": _pool.reused}

func dispose() -> void:
	GameSession.ui_refresh.reads.cancel(self)
	if is_instance_valid(_host) and mode != Mode.OVERLAPPING:
		_host.visibility_changed.disconnect(_visibility_changed)
	_pending_entries = {}
	if is_instance_valid(_scroll) and is_instance_valid(_host):
		_scroll.get_v_scroll_bar().value_changed.disconnect(_on_scroll)
		_scroll.resized.disconnect(_update_window)
		if not _preserve_list_layout:
			_host.add_theme_constant_override("separation", _list_spacing)
	if is_instance_valid(_host) and mode == Mode.OVERLAPPING:
		_host.resized.disconnect(_layout_overlap)
	for row: Control in _primed:
		if is_instance_valid(row):
			if is_instance_valid(_host):
				UiRuntime.detach_list_row(row, _host)
			row.free()
	_primed.clear()
	for entry: Dictionary in _rows.values() + _staged.values():
		if is_instance_valid(entry.row):
			if is_instance_valid(_host):
				UiRuntime.detach_list_row(entry.row, _host)
			entry.row.free()
	for spacer in [_top, _bottom]:
		if is_instance_valid(spacer):
			spacer.free()
	_rows.clear()
	_staged.clear()
	_pool.clear()
	_fetch = Callable()
	_bind_row = Callable()
	after_bind = Callable()
	_host = null
	_scroll = null

func _visibility_changed() -> void:
	if not _host.is_visible_in_tree():
		if GameSession.ui_refresh.reads.pending(self):
			GameSession.ui_refresh.reads.cancel(self)
			_window = Vector2i(-1, -1)
	elif mode == Mode.VIRTUAL:
		_update_window()
	elif not _pending_entries.is_empty():
		_reconcile(_pending_entries, _bind_row)

func _reconcile(entries: Dictionary, binder: Callable, start_index := -1) -> void:
	var reads := GameSession.ui_refresh.reads
	var cold := _rows.is_empty() and entries.size() > _primed.size()
	if cold and _row_cost == 0:
		_row_cost = template.find_children("*", "Control", true, false).size() + 1 if template != null else 1
	var controls := entries.size() * _row_cost if cold else 0
	# 简单文本行和兼容的按下标绑定保留同步；复杂的已声明滚动行自动使用首屏预算。
	var pooled_batch := mode == Mode.POOLED and _keyed and _host.get_parent() is ScrollContainer \
		and cold and _row_cost > 2 and reads.should_batch(entries.size(), controls)
	if mode == Mode.GRID or pooled_batch:
		_pending_entries = entries
		_bind_row = binder
		if not entries.is_empty() and not UiRefreshController.is_displayed(_host):
			reads.cancel(self)
			return
	if pooled_batch or (mode in [Mode.VIRTUAL, Mode.GRID] and (cold or _reader.is_valid())):
		if reads.should_batch(entries.size(), controls):
			_recycle_unused(_staged, entries)
			var work := []
			var changes := 0
			var fixed_slot := _preserve_list_layout and binder.is_valid() and binder.get_argument_count() == 2
			for key: Variant in entries:
				var item: Variant = entries[key]
				var previous: Dictionary = _rows.get(key, {})
				var index := start_index + work.size() if mode == Mode.VIRTUAL else -1
				var same_slot: bool = previous.get("index") == index or fixed_slot
				var version: Variant = previous.get("version") if same_slot else null
				if version == null or version != _version(item, _reader):
					changes += 1
				work.append([key, item, version if _reader.is_valid() else _version(item, _reader), index])
			# 滚动一两行时直接复用已有控件，避免给每次滚轮输入再排两帧队。
			if cold or changes > reads.INLINE:
				if cold and mode == Mode.VIRTUAL:
					_set_spacer_extent(_top, start_index)
					_set_spacer_extent(_bottom, _total_count - start_index)
				var prepare := _prepare_entry.bind(_reader) if _reader.is_valid() else Callable()
				var stage := _stage_row.bind(binder, RowBatch.new()) if cold else Callable()
				reads.submit(self, _host, work, prepare, _publish.bind(entries, binder, start_index), Callable(), stage)
				return
	reads.cancel(self)
	if not _staged.is_empty():
		_recycle_unused(_staged, {})
	_apply(entries, binder, start_index)


static func _version(item: Variant, reader: Callable) -> Variant:
	if item is Dictionary:
		return item.get("_ver", item if reader.is_valid() else null)
	return null


## 只读已取得的行数据；比较版本、拼接文字时不访问节点或游戏会话。
static func _prepare_entry(input: Array, reader: Callable) -> Array:
	var item: Variant = input[1]
	var version: Variant = _version(item, reader)
	if reader.is_valid() and (version == null or version != input[2]):
		item = reader.call(item)
	return [input[0], item, version, input[3]]


## 首次装配时逐行绑定并隐藏，保留滚动条的完整范围。重复刷新可复用已经准备好的行。
func _stage_row(result: Array, binder: Callable, batch: RowBatch) -> void:
	var key: Variant = result[0]
	var previous: Dictionary = _staged.get(key, {})
	if not previous.is_empty() and previous.index == result[3] and result[2] != null and previous.version == result[2]:
		return
	var row: Control = _checkout(batch) if previous.is_empty() else previous.row
	var arranged: CanvasItem = row if row.get_parent() == _host else row.get_parent()
	if not previous.is_empty():
		arranged.visible = previous.shown
	_bind(binder, row, result[1], result[3], true)
	var shown := arranged.visible
	arranged.hide()
	_staged[key] = {"row": row, "version": result[2], "index": result[3], "shown": shown}


func _publish(results: Array, entries: Dictionary, binder: Callable, start_index: int) -> void:
	_apply(entries, binder, start_index, results)
	_staged.clear()


func _recycle_unused(rows: Dictionary, entries: Dictionary) -> void:
	for key: Variant in rows.keys():
		if not entries.has(key):
			var row: Control = rows[key].row
			row.hide()
			UiRuntime.detach_list_row(row, _host)
			_pool.recycle(row)
			rows.erase(key)


func _bind(binder: Callable, row: Control, item: Variant, index: int, is_new: bool) -> void:
	if not binder.is_valid():
		return
	match binder.get_argument_count():
		3: binder.call(row, item, index if mode == Mode.VIRTUAL else is_new)
		2: binder.call(row, item)


func _apply(entries: Dictionary, binder: Callable, start_index: int, prepared: Array = []) -> void:
	_pending_entries = {}
	_recycle_unused(_rows, entries)
	var arity := binder.get_argument_count() if binder.is_valid() else 0
	var first := 1 if mode == Mode.VIRTUAL else 0
	var position := first
	var edge := 0.0
	for key: Variant in entries:
		var item: Variant = entries[key]
		var version: Variant = _version(item, _reader)
		var previous: Dictionary = _rows.get(key, {})
		var staged := _staged.has(key)
		var row: Control = _staged[key].row if staged else (_checkout() if previous.is_empty() else previous.row)
		var arranged: CanvasItem = row if row.get_parent() == _host else row.get_parent()
		if arranged.get_index() != position:
			_host.move_child(arranged, position)
		var row_index := start_index + position - 1 if mode == Mode.VIRTUAL else -1
		var index_changed: bool = previous.get("index", -1) != row_index and (arity == 3 or not _preserve_list_layout)
		var changed: bool = previous.is_empty() or version == null or previous.version != version or index_changed
		if staged:
			arranged.visible = _staged[key].shown
		elif changed:
			if _reader.is_valid():
				item = _reader.call(item) if prepared.is_empty() else prepared[position - first][1]
			_bind(binder, row, item, row_index, previous.is_empty())
		position += 1
		var entry := {"row": row, "version": version, "index": row_index}
		if _cross_axis >= 0:
			# 行绑定决定按钮显隐；列表自身此时可以尚未打开。
			entry.edge = _interactive_end(arranged as Control, Transform2D.IDENTITY) if staged or changed else previous.edge
			edge = maxf(edge, entry.edge)
		_rows[key] = entry
	if _cross_axis >= 0:
		_fit_scroll_end(edge)
	if mode == Mode.VIRTUAL:
		_set_spacer_extent(_top, start_index)
		_set_spacer_extent(_bottom, _total_count - start_index - entries.size())
		for entry: Dictionary in _rows.values():
			if entry.row.custom_minimum_size.y != _row_height:
				entry.row.custom_minimum_size.y = _row_height
	if after_bind.is_valid():
		after_bind.call()


func _new_row(batch: RowBatch) -> Control:
	var row: Control
	if template != null:
		# 首个调度切片内打包一次，避免逐行复制都等待渲染线程返回属性表。
		if batch != null and not batch.prepared and _runtime != null:
			batch.prepared = true
			var runtime := _runtime.get_ref() as UiRuntime
			if runtime != null:
				batch.scene = runtime.snapshot_list_template(template)
		row = UiRuntime.clone_template(template, _cache, batch.scene if batch != null else null)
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
	return row


func _checkout(batch: RowBatch = null) -> Control:
	if not _primed.is_empty():
		var primed: Control = _primed.pop_back()
		var arranged: Control = primed if primed.get_parent() == _host else primed.get_parent()
		arranged.show()
		return primed
	var row := _pool.take()
	if row != null:
		UiView.reset_pooled_row(row, _cache)
	else:
		row = _new_row(batch)
	return _attach_row(row)


func _attach_row(row: Control) -> Control:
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
	if not _fetch.is_valid() or not _host.is_visible_in_tree():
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
		if not _item_keys.is_empty():
			key = _item_keys[start + index]
		# Positional providers remain usable. A tagged positional key cannot alias a scalar ID.
		if key == null or entries.has(key):
			key = ["index", start + index]
		entries[key] = item
	_reconcile(entries, _bind_row, start)


func _set_spacer_extent(spacer: Control, count: int) -> void:
	# BoxContainer inserts the gap at the spacer boundary.
	if _preserve_list_layout:
		spacer.visible = count > 0
	spacer.custom_minimum_size.y = maxf(0.0, count * _row_stride - _virtual_gap)


## 由调度回调持有，取消或发布即释放，下批装配读取模板的最新状态。
class RowBatch extends RefCounted:
	var prepared := false
	var scene: PackedScene


class UiNodePool extends RefCounted:
	const CAPACITY := 64
	var available: Array[Control] = []
	var total_created := 0
	var reused := 0

	func _notification(what: int) -> void:
		if what == NOTIFICATION_PREDELETE:
			_release(available)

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
		_release(available)

	static func _release(rows: Array[Control]) -> void:
		for row in rows:
			row.free()
		rows.clear()
