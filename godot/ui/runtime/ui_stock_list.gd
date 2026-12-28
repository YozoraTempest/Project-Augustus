# SPDX-License-Identifier: GPL-3.0-only
extends ScrollContainer

@export_storage var horizontal := false
@export_storage var bar_left := false
@export_storage var bar_offset := Vector2.ZERO

var _bar: ScrollBar
var _clip_height := INF
var _clip_width := INF
var _row_right := INF


func _init() -> void:
	item_rect_changed.connect(_place_bar)
	sort_children.connect(_queue_place_bar)
	visibility_changed.connect(_sync_bar_visibility)


func _enter_tree() -> void:
	_mount_bar.call_deferred()


func _exit_tree() -> void:
	if is_instance_valid(_bar):
		_bar.hide()


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE and is_instance_valid(_bar):
		_bar.queue_free()


## 把伸出声明步距的行内容纳入滚动范围，保留相邻行的位置。
static func fit_row_extent(items: VBoxContainer) -> void:
	var bottom := 0.0
	var right := 0.0
	var cells := 0
	var grid := items.has_meta("ui_list_cell_extent")
	for cell: Control in items.get_children():
		if not cell.visible:
			continue
		cells += 1
		var wrapped := not cell.has_meta("_ui_list_row")
		var row := cell.get_child(0) as Control if wrapped else cell
		var row_transform := row.get_transform()
		for child: Control in row.get_children():
			if not child.visible:
				continue
			var height := child.size.y
			if child is ScrollContainer:
				# 横向子列表的空白不计入行高，只计已放入的控件。
				var slots := child.get_node("Items") as BoxContainer
				var panel := child.get_theme_stylebox("panel")
				height = minf(height, panel.get_margin(SIDE_TOP) + slots.get_minimum_size().y)
			var bounds := (row_transform * child.get_transform()) * Rect2(Vector2.ZERO, Vector2(child.size.x, height))
			# 网格底图的透明外沿不增加格高；伸出的按钮和子列表仍须可达。
			if not (grid and child is TextureRect and child.mouse_filter == Control.MOUSE_FILTER_IGNORE):
				bottom = maxf(bottom, bounds.end.y + (cell.position.y if wrapped else 0.0))
			right = maxf(right, bounds.end.x)
	var list := items.get_parent()
	if list is UiBuilder.STOCK_LIST and right > 0.0:
		# 页脚留给按钮。行本身放得下时只收紧行间空隙，真正超高则恢复声明间距并滚动。
		if cells > 1 and is_finite(list._clip_height) and items.has_meta("ui_list_spacing"):
			var gap := items.get_theme_constant("separation")
			var declared := floori(float(items.get_meta("ui_list_spacing")))
			var remaining: float = list._clip_height - (bottom - gap * (cells - 1))
			var spacing := mini(declared, floori(remaining / (cells - 1))) if remaining >= 0 else declared
			if spacing != gap:
				items.add_theme_constant_override("separation", spacing)
		list._row_right = ceilf(right)
		list._place_bar()
	items.custom_minimum_size.y = ceilf(bottom)


## 仅在横向列表实际有条目的一行内绘制并接收鼠标，空白不遮挡下方列表。
func clip_to_row_height() -> void:
	var items := get_node("Items") as BoxContainer
	var update := _update_row_clip.bind(items)
	items.minimum_size_changed.connect(update)
	draw.connect(_draw_clip)
	update.call()


func _update_row_clip(items: BoxContainer) -> void:
	_clip_height = items.get_combined_minimum_size().y + get_theme_stylebox("panel").get_minimum_size().y
	queue_redraw()


## 保留声明尺寸，将绘制、命中和滚动范围限制在页脚之上和可选的底板内。
func clip_above(footer: Control, backdrop: Control = null) -> void:
	var panel := get_theme_stylebox("panel").duplicate() as StyleBox
	add_theme_stylebox_override("panel", panel)
	var margins := Vector2(panel.get_margin(SIDE_RIGHT), panel.get_margin(SIDE_BOTTOM))
	var update := _update_clip.bind(footer, backdrop, panel, margins)
	item_rect_changed.connect(update)
	footer.item_rect_changed.connect(update)
	if backdrop != null:
		backdrop.item_rect_changed.connect(update)
		get_v_scroll_bar().minimum_size_changed.connect(update)
	draw.connect(_draw_clip)
	update.call()


func _update_clip(footer: Control, backdrop: Control, panel: StyleBox, margins: Vector2) -> void:
	_clip_height = size.y
	if get_rect().intersects(footer.get_rect()) and footer.position.y > position.y:
		_clip_height = footer.position.y - position.y
	if backdrop != null:
		var edge := backdrop.get_rect().end - position
		var bar_width := get_v_scroll_bar().get_combined_minimum_size().x
		_clip_width = clampf(edge.x - bar_width, 0.0, size.x)
		_clip_height = clampf(edge.y, 0.0, _clip_height)
	# 右侧只裁切显示区域；把溢出量写回横向边距会不断放大容器的最小宽度。
	var bottom := margins.y + size.y - _clip_height
	if not is_equal_approx(panel.get_margin(SIDE_BOTTOM), bottom):
		panel.set_content_margin(SIDE_BOTTOM, bottom)
	queue_redraw()
	_place_bar()


func _draw_clip() -> void:
	var extent := size.min(Vector2(_content_width(), _clip_height))
	RenderingServer.canvas_item_set_custom_rect(get_canvas_item(), true, Rect2(Vector2.ZERO, extent))


func _content_width() -> float:
	return minf(_row_right, _clip_width) if is_finite(_clip_width) else size.x


func _has_point(point: Vector2) -> bool:
	return point.x < _content_width() and point.y < _clip_height and Rect2(Vector2.ZERO, size).has_point(point)


func _mount_bar() -> void:
	if not is_inside_tree():
		return
	var parent := get_parent()
	if _bar == null:
		_bar = get_h_scroll_bar() as ScrollBar if horizontal else get_v_scroll_bar()
		_bar.minimum_size_changed.connect(_place_bar)
		_bar.mouse_filter = MOUSE_FILTER_STOP
		if _bar.custom_step < 0.0:
			_bar.custom_step = 1.0
	if _bar.get_parent() != parent:
		# 原版滚动条锚在列表外沿；与条目分开裁剪，沿用同一个原生滚动范围。
		_bar.get_parent().remove_child(_bar)
		parent.add_child(_bar, false, Node.INTERNAL_MODE_BACK)
	_place_bar()
	_sync_bar_visibility()


func _queue_place_bar() -> void:
	# ScrollContainer 在排序后延迟写入滚动条的默认锚点。
	_place_bar.call_deferred()


func _place_bar() -> void:
	if not is_instance_valid(_bar) or _bar.get_parent() != get_parent():
		return
	var scroll_mode := horizontal_scroll_mode if horizontal else vertical_scroll_mode
	if scroll_mode in [SCROLL_MODE_DISABLED, SCROLL_MODE_SHOW_NEVER]:
		_bar.hide()
		return
	if not is_visible_in_tree() or _bar.page <= 0.0 or _bar.max_value <= _bar.min_value + _bar.page:
		_bar.hide()
	_bar.set_anchors_preset(PRESET_TOP_LEFT)
	var minimum := _bar.get_combined_minimum_size()
	if horizontal:
		_bar.size = Vector2(size.x, minimum.y)
		_bar.position = position + Vector2(0, size.y) + bar_offset
	else:
		_bar.size = Vector2(minimum.x, minf(size.y, _clip_height))
		_bar.position = position + Vector2(-minimum.x if bar_left else _content_width(), 0) + bar_offset


func _sync_bar_visibility() -> void:
	if not is_instance_valid(_bar):
		return
	var scroll_mode := horizontal_scroll_mode if horizontal else vertical_scroll_mode
	if scroll_mode in [SCROLL_MODE_DISABLED, SCROLL_MODE_SHOW_NEVER]:
		_bar.hide()
		return
	if is_visible_in_tree():
		queue_sort()
	else:
		_bar.hide()
