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


static func watch_text_viewport(label: RichTextLabel) -> void:
	var declared_clip := label.clip_contents
	var queue_fit := func() -> void:
		if not label.has_meta("ui_scroll_fit_pending"):
			label.set_meta("ui_scroll_fit_pending", true)
			_fit_text_viewport.call_deferred(label.get_instance_id(), declared_clip)
	label.resized.connect(queue_fit)
	label.finished.connect(queue_fit)
	queue_fit.call()


static func _fit_text_viewport(label_id: int, declared_clip: bool) -> void:
	var label := instance_from_id(label_id) as RichTextLabel
	if label == null:
		return
	var bar := label.get_v_scroll_bar()
	var offset := bar.value
	if label.scroll_active:
		label.scroll_active = false
		label.invalidate_paragraph(0)
	# 先用全宽排版；原版的最大高度向上取整到完整的字体行，保留末行降部。
	var content_height := label.get_content_height()
	var font := label.get_theme_font("normal_font")
	var line_height := font.get_height(label.get_theme_font_size("normal_font_size"))
	var viewport_height := label.size.y - label.get_theme_stylebox("normal").get_minimum_size().y
	var overflow := content_height > ceilf(viewport_height / line_height) * line_height
	label.clip_contents = declared_clip or overflow
	if overflow:
		label.scroll_active = true
		label.invalidate_paragraph(0)
		label.get_content_height()
		bar.value = offset
	label.remove_meta("ui_scroll_fit_pending")
