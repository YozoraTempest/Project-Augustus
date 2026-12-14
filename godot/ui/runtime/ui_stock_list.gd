# SPDX-License-Identifier: GPL-3.0-only
extends ScrollContainer

@export_storage var horizontal := false
@export_storage var bar_left := false
@export_storage var bar_offset := Vector2.ZERO

var _bar: ScrollBar
var _clip_height := INF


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


## 保留声明尺寸，但让底部按钮占用的区域同时退出绘制、命中和滚动页高。
func clip_above(footer: Control) -> void:
	var panel := get_theme_stylebox("panel").duplicate() as StyleBox
	add_theme_stylebox_override("panel", panel)
	var update := _update_clip.bind(footer, panel, panel.get_margin(SIDE_BOTTOM))
	item_rect_changed.connect(update)
	footer.item_rect_changed.connect(update)
	draw.connect(_draw_clip)
	update.call()


func _update_clip(footer: Control, panel: StyleBox, margin: float) -> void:
	_clip_height = size.y
	if get_rect().intersects(footer.get_rect()) and footer.position.y > position.y:
		_clip_height = footer.position.y - position.y
	panel.set_content_margin(SIDE_BOTTOM, margin + size.y - _clip_height)
	queue_redraw()
	_place_bar()


func _draw_clip() -> void:
	RenderingServer.canvas_item_set_custom_rect(get_canvas_item(), true, Rect2(0, 0, size.x, _clip_height))


func _has_point(point: Vector2) -> bool:
	return point.y < _clip_height and Rect2(Vector2.ZERO, size).has_point(point)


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
	if not is_visible_in_tree():
		_bar.hide()
	_bar.set_anchors_preset(PRESET_TOP_LEFT)
	var minimum := _bar.get_combined_minimum_size()
	if horizontal:
		_bar.size = Vector2(size.x, minimum.y)
		_bar.position = position + Vector2(0, size.y) + bar_offset
	else:
		_bar.size = Vector2(minimum.x, minf(size.y, _clip_height))
		_bar.position = position + Vector2(-minimum.x if bar_left else size.x, 0) + bar_offset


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
