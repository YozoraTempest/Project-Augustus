# SPDX-License-Identifier: GPL-3.0-only
class_name UiScrollbar
extends VScrollBar

var step_size := 1.0
var page_size := 1.0

func configure(maximum: float, page: float, step: float = 1.0) -> void:
	max_value = maxf(maximum, 0.0)
	page_size = maxf(page, 1.0)
	step_size = maxf(step, 1.0)
	custom_step = step_size
	set_value_no_signal(clampf(value, 0.0, max_value))

func bind_scroll(target: ScrollContainer) -> void:
	if target == null:
		return
	value_changed.connect(func(next: float) -> void:
		if is_instance_valid(target):
			target.scroll_vertical = int(next)
	)
	target.get_v_scroll_bar().value_changed.connect(func(next: float) -> void:
		if is_inside_tree():
			set_value_no_signal(next)
)
