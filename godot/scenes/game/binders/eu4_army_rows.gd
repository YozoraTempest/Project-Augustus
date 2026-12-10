# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

## 按模板的可见内容扩展裁剪区；列表声明仍决定行原点和间距。
static func fit_clip(list: ScrollContainer, row: Control, staged := false) -> void:
	var transform := row.get_transform()
	if staged:
		transform.origin = Vector2.ZERO
	var rect := content_bounds(row, transform)
	var left := minf(0.0, rect.position.x)
	var right := maxf(list.size.x, rect.end.x)
	list.set_meta("army_row_inset", -left)
	list.set_meta("army_list_outset", Vector2(left, right - list.size.x - left))
	place_list(list, true)


static func content_bounds(row: Control, transform := Transform2D.IDENTITY) -> Rect2:
	var bounds := Rect2()
	for child in row.get_children():
		if not (child is Control and child.visible):
			continue
		var local: Transform2D = transform * child.get_transform()
		match str(child.get_meta("eu4_kind", "")):
			"icon", "button", "text", "edit_box":
				var rect := local * Rect2(Vector2.ZERO, child.size)
				bounds = rect if not bounds.has_area() else bounds.merge(rect)
		var inner := content_bounds(child, local)
		if inner.has_area():
			bounds = inner if not bounds.has_area() else bounds.merge(inner)
	return bounds


static func row_origin(list: ScrollContainer) -> Vector2:
	return list.position + Vector2(float(list.get_meta("army_row_inset", 0.0)), 0.0)


static func place_list(list: ScrollContainer, expanded: bool) -> void:
	var outset: Vector2 = list.get_meta("army_list_outset", Vector2.ZERO)
	var direction: float = 1.0 if expanded else -1.0
	list.position.x += outset.x * direction
	list.size.x += outset.y * direction


## 接管未挂载模板的待机坐标；模板里的子控件和显隐位移保持原声明。
static func mount_template(runtime: UiRuntime, key: String, slot: Control) -> Control:
	var row := runtime.instance_template(key, slot)
	var start := Vector2(row.offset_left, row.offset_top)
	row.position -= start
	return row


static func instance(runtime: UiRuntime, key: String, list: ScrollContainer, staged := false) -> Control:
	var slot := Control.new()
	slot.mouse_filter = Control.MOUSE_FILTER_IGNORE
	list.get_node("Items").add_child(slot)
	var row := mount_template(runtime, key, slot) if staged else runtime.instance_template(key, slot)
	slot.custom_minimum_size.y = row.size.y
	row.position.x += float(list.get_meta("army_row_inset", 0.0))
	return row
