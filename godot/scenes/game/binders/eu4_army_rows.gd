# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const ROW_GUTTER := "army_row_clip_origin"

## 为模板凸出的图像预留裁剪空间；保留声明右边缘时只扩展左侧。
static func fit_clip(list: ScrollContainer, row: Control, staged := false, keep_declared_right := false) -> void:
	var transform := row.get_transform()
	if staged:
		var parked: Dictionary = row.get_meta("eu4_show_position", {})
		transform.origin -= Vector2(float(parked.get("x", 0)), float(parked.get("y", 0)))
	var rect := content_bounds(row, transform)
	var left := minf(0.0, rect.position.x)
	var right := list.size.x if keep_declared_right else maxf(list.size.x, rect.end.x)
	list.set_meta("army_row_inset", -left)
	list.set_meta("army_list_outset", Vector2(left, right - list.size.x - left))
	var markers: Dictionary = list.get_meta("ui_position_markers", {})
	markers[ROW_GUTTER] = {"layout": {"mode": {"position": {"x": -left, "y": 0}},
		"responsive_rules": []}}
	list.set_meta("ui_position_markers", markers)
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


## 只有停在屏幕外等待装配的原型才以槽位替代停放原点。
static func park_at_slot(spec: Dictionary) -> void:
	UiRuntime.park_at_slot(spec)


static func mount_template(runtime: UiRuntime, key: String, slot: Control) -> Control:
	var row := UiRuntime.clone_template(runtime.top_level_template(key), runtime.font_cache)
	var markers := PackedStringArray([ROW_GUTTER]) if slot is ScrollContainer else PackedStringArray()
	if not runtime.place_template(row, slot, null, markers):
		row.free()
		return null
	row.show()
	return row
