# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

## 将 logical 的局部坐标换成 host 的局部坐标；没有共同显示面时返回 null。
static func relative_transform(logical: Control, host: Control) -> Variant:
	if not is_instance_valid(logical) or not logical.is_inside_tree() \
			or not is_instance_valid(host) or not host.is_inside_tree():
		return null
	var logical_viewport := _input_viewport(logical)
	var host_viewport := _input_viewport(host)
	var surface := _display_surface(logical_viewport)
	if surface == null or surface != _display_surface(host_viewport):
		return null
	var from := logical.get_global_transform_with_canvas()
	var to := host.get_global_transform_with_canvas()
	if logical_viewport != host_viewport:
		from = logical_viewport.get_screen_transform() * from
		to = host_viewport.get_screen_transform() * to
	if not from.is_finite() or not to.is_finite() or from.determinant() == 0.0 or to.determinant() == 0.0:
		return null
	return to.affine_inverse() * from

static func _display_surface(viewport: Viewport) -> Window:
	while viewport != null:
		if viewport is SubViewport:
			var container := viewport.get_parent() as SubViewportContainer
			if container == null or not container.is_visible_in_tree():
				return null
			viewport = _input_viewport(container)
		elif viewport is Window and viewport.visible:
			if not viewport.is_embedded():
				return viewport
			var window := viewport as Window
			var parent := window.get_parent()
			viewport = parent.get_viewport() if parent != null else null
			while viewport != null and window not in viewport.get_embedded_subwindows():
				parent = viewport.get_parent()
				viewport = parent.get_viewport() if parent != null else null
		else:
			return null
	return null

static func _input_viewport(item: CanvasItem) -> Viewport:
	var viewport := item.get_viewport()
	var layer := item.get_canvas_layer_node()
	# 自定义画布目标只改变绘制端，不改变控件所在的输入视口。
	if layer != null and layer.custom_viewport != null and layer.custom_viewport != viewport:
		return null
	return viewport
