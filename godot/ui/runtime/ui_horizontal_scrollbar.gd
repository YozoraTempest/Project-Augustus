# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted


static func skin_overflow(bar: HScrollBar, left: Texture2D, right: Texture2D, thumb: Texture2D,
		track: Texture2D, border: Vector2, transpose: bool, arrows_only: bool) -> void:
	if transpose:
		left = _transposed_texture(left)
		right = _transposed_texture(right)
		thumb = _transposed_texture(thumb)
		track = _transposed_texture(track)
		border = Vector2(border.y, border.x)
	if left == null or right == null or (not arrows_only and (thumb == null or track == null)):
		return
	if bar.custom_step < 0.0:
		# ScrollContainer 的内部条步长为零；箭头每次至少推进一个像素。
		bar.custom_step = 1.0
	for suffix in ["", "_highlight", "_pressed"]:
		bar.add_theme_icon_override("decrement" + suffix, left)
		bar.add_theme_icon_override("increment" + suffix, right)
	var rail: StyleBox = StyleBoxEmpty.new()
	var grabber := rail
	if not arrows_only:
		rail = _scroll_style(track, border)
		grabber = _scroll_style(thumb, (thumb.get_size() - Vector2.ONE) * 0.5)
	for role in ["scroll", "scroll_focus"]:
		bar.add_theme_stylebox_override(role, rail)
	for role in ["grabber", "grabber_highlight", "grabber_pressed"]:
		bar.add_theme_stylebox_override(role, grabber)


static func _transposed_texture(texture: Texture2D) -> Texture2D:
	if texture == null:
		return null
	if not texture.has_meta("ui_stock_scroll_horizontal"):
		# 纵向库存定义也供横列表使用；旋转实际加载的贴图，保留模组替换。
		var image := texture.get_image()
		if image == null or (image.is_compressed() and image.decompress() != OK):
			return null
		image.rotate_90(COUNTERCLOCKWISE)
		texture.set_meta("ui_stock_scroll_horizontal", ImageTexture.create_from_image(image))
	return texture.get_meta("ui_stock_scroll_horizontal")


static func _scroll_style(texture: Texture2D, border: Vector2) -> StyleBoxTexture:
	var style := StyleBoxTexture.new()
	style.texture = texture
	var patch := border.min(texture.get_size() * 0.5)
	for side in [SIDE_LEFT, SIDE_RIGHT]:
		style.set_texture_margin(side, patch.x)
	for side in [SIDE_TOP, SIDE_BOTTOM]:
		style.set_texture_margin(side, patch.y)
		style.set_content_margin(side, texture.get_height() * 0.5)
	style.axis_stretch_horizontal = StyleBoxTexture.AXIS_STRETCH_MODE_TILE
	return style


## 保留 scrollbarType 的部件和原声明，只给实际迁移的模板启用完整横滑条。
static func with_parts(source: Dictionary) -> Dictionary:
	var template := source.duplicate()
	template.children = source.children.duplicate()
	for index in template.children.size():
		var spec: Dictionary = template.children[index]
		if spec.kind != "scrollbar":
			continue
		spec = spec.duplicate()
		spec.use_stock_horizontal_parts = true
		template.children[index] = spec
	return template


static func mount(frame: Control, editable: bool, value_scale: float, baked_center: Callable,
		parts: Dictionary = {}) -> HSlider:
	var spec: Dictionary = frame.get_meta("ui_layout_data")
	var fields: Array = spec.extensions
	var extended := not parts.is_empty()
	if not extended:
		parts = {}
		for role in ["track", "slider", "leftbutton", "rightbutton"]:
			var name := UiBuilder._extension_text(fields, role)
			for child: Control in frame.get_children():
				if child.get_meta("eu4_name", "") == name:
					parts[role] = child
					break
	var track := parts.get("track") as Button
	var thumb := parts.get("slider") as Button
	var left := parts.get("leftbutton") as Button
	var right := parts.get("rightbutton") as Button
	var slider := HSlider.new()
	slider.name = "Range"
	slider.min_value = value_scale * float(UiBuilder._extension_text(fields, "minvalue"))
	slider.max_value = value_scale * float(_value(fields, "maxvalue", "1"))
	slider.step = value_scale * float(_value(fields, "stepsize", "0.01"))
	slider.set_value_no_signal(value_scale * float(_value(fields, "startvalue", "1")))
	slider.focus_mode = Control.FOCUS_NONE
	slider.scrollable = extended
	slider.editable = editable
	if extended:
		slider.set_meta("eu4_name", spec.name)
		slider.tooltip_text = thumb.tooltip_text if not thumb.tooltip_text.is_empty() else track.tooltip_text
	var transparent := StyleBoxEmpty.new()
	for state in ["slider", "grabber_area", "grabber_area_highlight"]:
		slider.add_theme_stylebox_override(state, transparent)
	frame.add_child(slider)
	for art: Button in [track, thumb]:
		if art != null:
			art.mouse_filter = Control.MOUSE_FILTER_IGNORE
			art.focus_mode = Control.FOCUS_NONE
	if track != null:
		frame.move_child(track, 0)
	if thumb != null:
		thumb.move_to_front()
	for direction in [-1, 1]:
		var arrow := left if direction < 0 else right
		if arrow == null:
			continue
		arrow.move_to_front()
		arrow.focus_mode = Control.FOCUS_NONE
		arrow.disabled = not editable
		arrow.set_meta("eu4_effect", "buttonstate")
		if editable:
			var advance := func() -> void: slider.value += direction * slider.step
			arrow.pressed.connect(advance)
			if extended:
				_repeat_on_hold(arrow, advance)
	var layout := _layout.bind(frame, slider, track, thumb, left, right, baked_center, extended)
	frame.item_rect_changed.connect(layout)
	if extended:
		left.item_rect_changed.connect(layout)
		right.item_rect_changed.connect(layout)
	for part: Button in [track, thumb, left, right]:
		if part != null:
			part.resized.connect(layout)
	if thumb != null:
		var update := _move_thumb.bind(slider, thumb)
		slider.draw.connect(update)
		slider.value_changed.connect(func(_next: float) -> void: update.call())
	layout.call()
	return slider


## 点按立即走一个声明步长；按住时持续调节，松开或隐藏时停止。
static func _repeat_on_hold(button: Button, advance: Callable) -> void:
	button.action_mode = BaseButton.ACTION_MODE_BUTTON_PRESS
	var repeat := Timer.new()
	button.add_child(repeat)
	button.button_down.connect(func() -> void: repeat.start(0.35))
	button.button_up.connect(repeat.stop)
	button.visibility_changed.connect(repeat.stop)
	repeat.timeout.connect(func() -> void:
		if not button.button_pressed or button.disabled:
			repeat.stop()
			return
		repeat.wait_time = 0.05
		advance.call())


static func _value(fields: Array, field: String, fallback: String) -> String:
	var value := UiBuilder._extension_text(fields, field)
	return fallback if value.is_empty() else value


static func _declared_position(part: Control) -> Vector2:
	var offsets: Vector4 = part.get_meta("ui_layout_offsets")
	return Vector2(offsets.x, offsets.y)


static func _layout(frame: Control, slider: HSlider, track: Button, thumb: Button, left: Button,
		right: Button, baked_center: Callable, extended: bool) -> void:
	var spec: Dictionary = frame.get_meta("ui_layout_data")
	var border := UiBuilder._extension_object(spec.extensions, "bordersize")
	var lead := UiBuilder._axis(border, "x")
	var end := frame.size.x - UiBuilder._axis(border, "y")
	if extended:
		# 内嵌式横条的扬声器各自按声明定位，轨道填入两按钮之间。
		var origin := Vector2(maxf(lead, left.position.x + left.size.x * left.scale.x), left.position.y)
		var start := origin + _declared_position(track)
		var tile := UiBuilder._extension_object(spec.extensions, "tilesize")
		var declared: Variant = track.get_meta("ui_layout_data").layout.mode.size
		var extent := track.size
		if not declared is Dictionary or not declared.has("x"):
			extent.x = maxf(0.0, minf(end, right.position.x) - start.x)
		if (not declared is Dictionary or not declared.has("y")) and tile.has("y"):
			extent.y = UiBuilder._axis(tile, "y")
		track.position = start + Vector2(0, extent.y * 0.5)
		track.size = extent
	var rail := Rect2(Vector2.ZERO, frame.size)
	var center := rail.get_center().y
	if track != null:
		var size_declared: Variant = track.get_meta("ui_layout_data").layout.mode.size
		if not extended and (not size_declared is Dictionary or not size_declared.has("x")):
			track.size.x = maxf(0.0, frame.size.x - track.position.x)
		rail = Rect2(track.position, track.size * track.scale)
		var ink := _painted_rect(track)
		center = rail.position.y + ink.get_center().y
		if not ink.has_area():
			center = baked_center.call(frame, rail) if baked_center.is_valid() else rail.get_center().y
	for arrow: Button in [left, right]:
		if extended or arrow == null:
			continue
		var extent := arrow.size * arrow.scale
		# 横条以端点排两个箭头；纵条素材中的 y 坐标不是横条的下移量。
		var offset := _declared_position(arrow)
		arrow.position = Vector2(offset.x if arrow == left else frame.size.x - extent.x + offset.x,
			center - _painted_rect(arrow).get_center().y)
	if left != null:
		lead = maxf(lead, left.position.x + left.size.x * left.scale.x)
	if right != null:
		end = minf(end, right.position.x)
	lead = maxf(lead, rail.position.x)
	end = minf(end, rail.end.x)
	var painted := _painted_rect(thumb) if thumb != null else Rect2(Vector2.ZERO, Vector2.ONE)
	var offset := _declared_position(thumb) if thumb != null else Vector2.ZERO
	var thumb_y := center + offset.y
	if extended:
		# 内嵌滑块的偏移以轨道左上角为原点，命中区与图像共用同一位置。
		thumb_y = rail.position.y + offset.y + painted.get_center().y
	var top := minf(center - rail.size.y * 0.5, thumb_y - painted.size.y * 0.5)
	var bottom := maxf(center + rail.size.y * 0.5, thumb_y + painted.size.y * 0.5)
	slider.position = Vector2(lead + offset.x, top)
	slider.size = Vector2(maxf(1.0, end - lead), bottom - top)
	var hit_width := maxi(1, ceili(painted.size.x))
	if not slider.has_theme_icon_override("grabber") or slider.get_theme_icon("grabber").get_width() != hit_width:
		# Godot 的拖动范围用滑块图标宽度计算；实际显示沿用原版按钮贴图。
		var transparent := ImageTexture.create_from_image(Image.create_empty(hit_width, 1, false, Image.FORMAT_RGBA8))
		for state in ["grabber", "grabber_highlight", "grabber_disabled"]:
			slider.add_theme_icon_override(state, transparent)
	if thumb != null:
		thumb.position.y = thumb_y - painted.get_center().y
		_move_thumb(slider, thumb)


static func _move_thumb(slider: HSlider, thumb: Button) -> void:
	var width := slider.get_theme_icon("grabber").get_width()
	thumb.position.x = slider.position.x + maxf(0.0, slider.size.x - width) * slider.ratio \
		+ width * 0.5 - _painted_rect(thumb).get_center().x


static func _painted_rect(part: Button) -> Rect2:
	var style := part.get_theme_stylebox("normal") as StyleBoxTexture
	if style == null or style.texture == null:
		return Rect2(Vector2.ZERO, part.size * part.scale)
	var texture := style.texture
	if part.get_meta("ui_scrollbar_bounds_texture", 0) != texture.get_instance_id():
		var image := texture.get_image()
		var used := Rect2(image.get_used_rect())
		var extent := Vector2(image.get_size())
		part.set_meta("ui_scrollbar_bounds", Rect2(used.position / extent, used.size / extent))
		part.set_meta("ui_scrollbar_bounds_texture", texture.get_instance_id())
	var bounds: Rect2 = part.get_meta("ui_scrollbar_bounds")
	var size := part.size * part.scale
	return Rect2(bounds.position * size, bounds.size * size)
