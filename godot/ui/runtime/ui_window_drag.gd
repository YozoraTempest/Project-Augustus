# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const DECLARED := &"ui_window_moveable"


## 在声明为可移动的窗口上使用现有控件的矩形作为拖动区域。
static func attach(target: Control, surface: Control, activate: Callable = Callable()) -> void:
	if surface == null or not target.has_meta(DECLARED):
		return
	# 独立接收鼠标，文本刷新时仍可拖动。
	var handle := Control.new()
	surface.add_child(handle)
	handle.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	handle.mouse_filter = Control.MOUSE_FILTER_STOP
	handle.mouse_default_cursor_shape = Control.CURSOR_MOVE
	var drag := {"active": false}
	target.visibility_changed.connect(func() -> void: drag.active = false)
	handle.gui_input.connect(func(event: InputEvent) -> void:
		if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT:
			drag.active = event.pressed
			if drag.active and activate.is_valid():
				activate.call()
			handle.accept_event()
		elif event is InputEventMouseMotion and drag.active:
			if not (event.button_mask & MOUSE_BUTTON_MASK_LEFT):
				drag.active = false
				return
			# 将拖动区域的局部位移换成窗口父级坐标，让布局和动画保留这段位移。
			var to_parent := target.get_transform() * target.get_global_transform().affine_inverse() \
				* handle.get_global_transform()
			target.position += to_parent.basis_xform(event.relative)
			handle.accept_event()
	)
