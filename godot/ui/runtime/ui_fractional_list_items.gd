# SPDX-License-Identifier: GPL-3.0-only
extends BoxContainer


func _ready() -> void:
	sort_children.connect(_layout_fraction)


func _layout_fraction() -> void:
	var spacing: float = get_meta("ui_list_spacing")
	var integral := get_theme_constant("separation")
	var fraction := spacing - floorf(spacing) if integral == floori(spacing) else 0.0
	var axis := Vector2.AXIS_Y if vertical else Vector2.AXIS_X
	var index := 0
	# 保留原生 BoxContainer 对齐和行类型，补上整数主题间距丢失的小数部分。
	for child in get_children():
		if child is Control and child.visible and not child.top_level:
			child.position[axis] += index * fraction
			index += 1
	custom_minimum_size[axis] = get_minimum_size()[axis] + maxi(0, index - 1) * fraction
