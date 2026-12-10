# SPDX-License-Identifier: GPL-3.0-only
class_name UiBuilder
extends RefCounted

signal action_requested(eu4_name: String, properties: Dictionary)

var positions: Dictionary = {}
var assets: UiFontCache
var diagnostics: PackedStringArray = PackedStringArray()
# 主菜单的窗口本身没有底图，不能再铺一层占位色块。
var plain_windows := false
# 主菜单、选国家和对局顶栏按 1920×1080 归位。其它界面文件仍走原来的摆法。
var baseline_layout := false
var responsive_layout := false
var flow_layout := false
const BASELINE_SIZE := Vector2(1920, 1080)
const WINDOW_MOTION := preload("res://ui/runtime/ui_window_motion.gd")


func build_document(document: Dictionary, parent: Control) -> Array:
	var created: Array = []
	for root: Variant in document.get("roots", []):
		if root is Dictionary:
			var node := build_node(root, parent)
			if node:
				created.append(node)
	return created


func build_named(document: Dictionary, window_name: String, parent: Control) -> Array:
	var matches: Array = []
	for root: Variant in document.get("roots", []):
		if root is Dictionary:
			_collect_named(root, window_name, matches)
	var created: Array = []
	for node: Dictionary in matches:
		var control := build_node(node, parent)
		if control:
			created.append(control)
	return created


func _collect_named(node: Dictionary, window_name: String, matches: Array) -> void:
	if str(node.get("name", "")) == window_name:
		matches.append(node)
	for child: Variant in node.get("children", []):
		if child is Dictionary:
			_collect_named(child, window_name, matches)


func build_node(data: Dictionary, parent: Control) -> Control:
	var kind: String = data.kind
	var layout: Dictionary = data.layout
	var mode: Dictionary = layout.mode
	if _string(data.source_type).to_lower() == "positiontype":
		var point: Variant = mode.position
		positions[_string(data.name)] = Vector2(_axis(point, "x"), _axis(point, "y"))
		return null
	var items: Dictionary = {} if layout.items == null else layout.items
	var control: Control
	var child_parent: Control
	match kind:
		"window":
			if mode.kind == "flex" or mode.kind == "grid":
				control = PanelContainer.new()
				child_parent = _grid(mode, items) if mode.kind == "grid" else FlexContainer.new(mode)
				control.add_child(child_parent)
			else:
				control = _window()
		"container", "slot_anchor":
			match mode.kind:
				"flex": control = FlexContainer.new(mode)
				"grid": control = _grid(mode, items)
				_: control = Control.new()
		"overlapping_box": control = _overlapping(items)
		"icon": control = _icon(data)
		"text": control = _text(data)
		"button": control = _button(data)
		"grid": control = _grid(mode, items)
		"list":
			control = _list(mode, items)
			if _property_map(data.extensions).get("scrollbartype") == "standardlistbox_slider":
				_skin_list_bar((control as ScrollContainer).get_v_scroll_bar())
			child_parent = control.get_node("Items")
		"scrollbar": control = _scrollbar(data)
		"edit_box": control = _edit_box(data)
		"check_box":
			control = _button(data) if baseline_layout else _checkbox(data)
			if baseline_layout:
				(control as Button).toggle_mode = true
		"slider", "progress_bar":
			control = HSlider.new() if kind == "slider" else ProgressBar.new()
			_configure_range(control as Range, data.extensions)
		"unknown":
			if baseline_layout and _string(data.source_type).to_lower() == "checkboxtype":
				control = _button(data)
			else:
				diagnostics.append("已跳过未知控件：%s %s" % [_string(data.source_type), _string(data.name)])
				return null
		_:
			diagnostics.append("已跳过控件：" + kind)
			return null
	_apply_meta(control, data)
	if mode.kind == "absolute":
		_apply_geometry(control, data, parent)
		if not layout.responsive_rules.is_empty():
			control.set_meta("ui_responsive_rules", layout.responsive_rules)
			control.set_meta("ui_base_offsets", Vector4(control.offset_left, control.offset_top, control.offset_right, control.offset_bottom))
	else:
		_apply_flow_size(control, mode, parent)
	control.clip_contents = control is ScrollContainer or layout.clipping
	control.visible = layout.visible
	_apply_theme_token(control, _string(data.style.theme_token))
	if data.interaction.pass_through == true:
		control.mouse_filter = Control.MOUSE_FILTER_IGNORE
	elif not (control is BaseButton or control is Range or control is ScrollContainer or control is LineEdit or control is RichTextLabel):
		control.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(control)
	if child_parent == null:
		child_parent = control
	elif control.has_meta("eu4_box"):
		child_parent.set_meta("eu4_box", control.get_meta("eu4_box"))
	if not control is HSlider:
		var capacity := grid_capacity(child_parent)
		for child: Dictionary in data.children:
			if child_parent.get_child_count() >= capacity:
				break
			build_node(child, child_parent)
	return control

static func grid_capacity(host: Control) -> int:
	if host is GridContainer:
		var max_rows: int = host.get_meta("ui_grid_max_rows", 0)
		if max_rows > 0:
			return host.columns * max_rows
	return 2147483647

func _window() -> Control:
	if plain_windows:
		var box := Control.new()
		box.mouse_filter = Control.MOUSE_FILTER_IGNORE
		return box
	var panel := Panel.new()
	var style := StyleBoxFlat.new()
	style.bg_color = Color(0.16, 0.12, 0.09, 0.94)
	style.border_color = Color(0.72, 0.58, 0.32)
	style.set_border_width_all(2)
	style.set_content_margin_all(0)
	panel.add_theme_stylebox_override("panel", style)
	return panel


func _icon(data: Dictionary) -> TextureRect:
	var rect := TextureRect.new()
	rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	rect.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var sprite := _sprite_name(data)
	var full := _full_texture(sprite)
	var texture: Texture2D = _placed_texture(sprite, _frame_number(data)) if baseline_layout or flow_layout else full
	if texture:
		rect.texture = texture
		rect.set_meta("eu4_sprite_sheet", full)
		rect.set_meta("eu4_sprite_frames", _sprite_frames(sprite))
		if baseline_layout:
			rect.stretch_mode = TextureRect.STRETCH_SCALE
			if full != null and texture != full:
				rect.set_meta("eu4_gold_sheet", full)
	rect.set_meta("eu4_sprite", sprite)
	var scale_value := _number(data.style.scale)
	if not baseline_layout and scale_value > 0.0:
		rect.scale = Vector2.ONE * scale_value
	var rotation_value := _number(data.style.rotation_deg)
	if rotation_value != 0.0:
		rect.rotation = deg_to_rad(rotation_value)
	return rect


func _text(data: Dictionary) -> RichTextLabel:
	var label := RichTextLabel.new()
	label.bbcode_enabled = true
	label.scroll_active = false
	label.fit_content = flow_layout
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	label.autowrap_mode = TextServer.AUTOWRAP_OFF if flow_layout else TextServer.AUTOWRAP_WORD_SMART
	label.add_theme_font_size_override("normal_font_size", _font_size(_string(data.style.font)))
	_attach_bitmap_font(label, _string(data.style.font))
	label.add_theme_color_override("default_color", Color.WHITE)
	UiRichText.set_source(label, _string(data.style.text), assets, true)
	if baseline_layout:
		# 行顶对齐字盒顶，字形再按基线落下。写了居中才在字盒宽度里居中。
		label.vertical_alignment = VERTICAL_ALIGNMENT_TOP
	_apply_format(label, _string(data.style.text_align))
	return label


func _button(data: Dictionary) -> Button:
	var button := Button.new()
	button.text = _localise(_string(data.style.text))
	button.clip_text = not flow_layout
	if baseline_layout:
		# buttonText 留在按钮底图里。旁边的文本框仍是单独的控件，不挪到按钮上。
		button.alignment = HORIZONTAL_ALIGNMENT_CENTER
	button.tooltip_text = _localise(_string(data.interaction.tooltip_key))
	var button_font := _string(data.style.font)
	button.add_theme_font_size_override("font_size", _font_size(button_font))
	_attach_bitmap_font(button, button_font)
	var sprite := _sprite_name(data)
	var texture: Texture2D = _placed_texture(sprite, _frame_number(data)) if baseline_layout or flow_layout else _full_texture(sprite)
	if texture:
		var style := StyleBoxTexture.new()
		style.texture = texture
		for state in ["normal", "hover", "pressed", "disabled", "focus"]:
			button.add_theme_stylebox_override(state, style)
		# flat 会跳过样式盒，按钮自己的底图就画不出来。归位的三块要看见这张图。
		button.flat = not baseline_layout
		if data.layout.mode.get("size") == null:
			button.custom_minimum_size = texture.get_size()
	elif baseline_layout:
		button.flat = false
		var empty := StyleBoxEmpty.new()
		for state in ["normal", "hover", "pressed", "disabled", "focus"]:
			button.add_theme_stylebox_override(state, empty)
	var properties := _property_map(data.extensions)
	var eu4_name := _string(data.get("name"))
	button.set_meta("eu4_sprite", sprite)
	button.set_meta("eu4_sprite_sheet", _full_texture(sprite))
	button.set_meta("eu4_sprite_frames", _sprite_frames(sprite, button))
	button.set_meta("eu4_shortcut", _string(data.interaction.shortcut))
	button.set_meta("eu4_clicksound", _string(data.interaction.click_sound))
	button.pressed.connect(func() -> void: action_requested.emit(eu4_name, properties))
	return button


func _checkbox(data: Dictionary) -> CheckButton:
	var checkbox := CheckButton.new()
	checkbox.text = _localise(_string(data.style.text))
	checkbox.tooltip_text = _localise(_string(data.interaction.tooltip_key))
	var sprite := _sprite_name(data)
	var texture := _full_texture(sprite)
	if texture != null:
		checkbox.icon = _placed_texture(sprite, 1)
		checkbox.expand_icon = true
		checkbox.set_meta("eu4_sprite_sheet", texture)
		checkbox.set_meta("eu4_sprite_frames", _sprite_frames(sprite, checkbox))
	checkbox.toggled.connect(func(pressed: bool) -> void:
		if texture != null:
			checkbox.icon = _placed_texture(sprite, 2 if pressed else 1)
		var properties := _property_map(data.extensions)
		properties["checked"] = pressed
		action_requested.emit(_string(data.get("name")), properties)
	)
	return checkbox

func _grid(mode: Dictionary, items: Dictionary) -> GridContainer:
	var grid := GridContainer.new()
	var spacing := _number(items.get("spacing"))
	grid.columns = maxi(1, int(_number(mode.get("columns", items.get("max_columns")))))
	grid.add_theme_constant_override("h_separation", int(mode.get("h_gap", spacing)))
	grid.add_theme_constant_override("v_separation", int(mode.get("v_gap", spacing)))
	var slot: Variant = mode.get("slot_size", items.get("slot_size"))
	grid.set_meta("ui_grid_slot_size", slot if slot is Vector2 else Vector2(_axis(slot, "x"), _axis(slot, "y")))
	grid.set_meta("ui_grid_max_rows", int(_number(mode.get("max_rows", items.get("max_rows")))))
	return grid

func _overlapping(items: Dictionary) -> HBoxContainer:
	var box := HBoxContainer.new()
	var spacing := int(_number(items.get("spacing")))
	box.alignment = BoxContainer.ALIGNMENT_CENTER
	box.add_theme_constant_override("separation", spacing)
	box.set_meta("spacing", spacing)
	box.set_meta("alignment", _string(items.get("alignment")))
	return box

func _scrollbar(data: Dictionary) -> Range:
	var horizontal: String = _property_map(data.extensions).get("horizontal", "0")
	if horizontal in ["1", "1.0", "true", "yes"]:
		return HSlider.new()
	return preload("res://ui/runtime/ui_scrollbar.gd").new()

func _edit_box(data: Dictionary) -> LineEdit:
	var edit := LineEdit.new()
	edit.text = _localise(_string(data.style.text))
	edit.focus_mode = Control.FOCUS_ALL
	var edit_font := _string(data.style.font)
	edit.add_theme_font_size_override("font_size", _font_size(edit_font))
	_attach_bitmap_font(edit, edit_font)
	edit.add_theme_color_override("font_color", Color.WHITE)
	return edit


func _list(mode: Dictionary, items: Dictionary) -> ScrollContainer:
	var scroll := ScrollContainer.new()
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	var host := VBoxContainer.new()
	host.add_theme_constant_override("separation", int(mode.get("gap", _number(items.get("spacing")))))
	host.name = "Items"
	host.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll.add_child(host)
	return scroll

func _skin_list_bar(bar: VScrollBar) -> void:
	var knob := _full_texture("GFX_scroll_drager")
	var track := _full_texture("GFX_scroll_track")
	var up := _full_texture("GFX_scroll_up")
	var down := _full_texture("GFX_scroll_down")
	if knob == null or track == null or up == null or down == null:
		return
	for suffix in ["", "_highlight", "_pressed"]:
		bar.add_theme_icon_override("decrement" + suffix, up)
		bar.add_theme_icon_override("increment" + suffix, down)
	var empty := StyleBoxEmpty.new()
	for state in ["scroll", "scroll_focus", "grabber", "grabber_highlight", "grabber_pressed"]:
		bar.add_theme_stylebox_override(state, empty)
	# 滚动范围和两端箭头由列表管理；中段使用固定大小的原版滑块贴图。
	var slider := VSlider.new()
	slider.name = "ListThumb"
	slider.focus_mode = Control.FOCUS_NONE
	slider.mouse_filter = Control.MOUSE_FILTER_PASS
	slider.scrollable = false
	slider.step = 1
	var rail := StyleBoxTexture.new()
	rail.texture = track
	for side in [SIDE_LEFT, SIDE_RIGHT]:
		rail.set_texture_margin(side, track.get_width() / 2.0)
	for side in [SIDE_TOP, SIDE_BOTTOM]:
		rail.set_texture_margin(side, 4)
	slider.add_theme_stylebox_override("slider", rail)
	for state in ["grabber_area", "grabber_area_highlight"]:
		slider.add_theme_stylebox_override(state, empty)
	for state in ["grabber", "grabber_highlight", "grabber_disabled"]:
		slider.add_theme_icon_override(state, knob)
	bar.add_child(slider)
	slider.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	slider.offset_top = up.get_height()
	slider.offset_bottom = -down.get_height()
	var sync := func() -> void:
		slider.set_block_signals(true)
		slider.max_value = maxf(bar.max_value - bar.page - bar.min_value, 0)
		slider.value = slider.max_value - (bar.value - bar.min_value)
		slider.set_block_signals(false)
	bar.changed.connect(sync)
	bar.value_changed.connect(sync.unbind(1))
	slider.value_changed.connect(func(value: float) -> void: bar.value = bar.min_value + slider.max_value - value)
	sync.call()


func _apply_meta(control: Control, data: Dictionary) -> void:
	var mode: Dictionary = data.layout.mode
	if control is BaseButton:
		var cue := _string(data.interaction.click_sound)
		var silent: bool = _property_map(data.extensions).get("no_clicksound", "") in ["yes", "true", "1"]
		control.set_meta("eu4_clicksound", "" if silent else ("click" if cue.is_empty() else cue))
	control.set_meta("eu4_name", _string(data.name))
	control.set_meta("eu4_kind", data.kind)
	control.set_meta("eu4_type", _string(data.source_type))
	control.set_meta("ui_slots", data.slots)
	if data.interaction.tooltip_ref != null:
		control.set_meta("ui_tooltip_ref", {"tooltip_id": data.interaction.tooltip_ref, "scope_args": {}})
	var delayed_key := _string(data.interaction.get("delayed_tooltip_key"))
	var tooltip_key := _string(data.interaction.tooltip_key)
	if data.interaction.pass_through != true and not tooltip_key.is_empty() and not delayed_key.is_empty() and assets != null and assets.backend != null:
		var text := str(assets.backend.localisation_source(tooltip_key))
		var delayed := str(assets.backend.localisation_source(delayed_key))
		if not text.is_empty() and not delayed.strip_edges().is_empty():
			control.set_meta("ui_text_tooltip", [text, delayed])
			control.tooltip_text = ""
	if mode.kind == "absolute":
		control.set_meta("eu4_show_position", mode.show_position if mode.show_position != null else mode.position)
		control.set_meta("eu4_hide_position", mode.hide_position)
		if data.kind in ["window", "container"]:
			WINDOW_MOTION.read_definition(control, mode, data.extensions)
		var orientation := _string(mode.anchor)
		if not orientation.is_empty() and orientation.to_upper() not in ["UPPER_LEFT", "CENTER", "CENTER_UP", "CENTER_DOWN", "CENTER_LEFT", "CENTER_RIGHT", "LOWER_LEFT", "UPPER_RIGHT", "LOWER_RIGHT"]:
			control.set_meta("eu4_orientation_unsupported", orientation)
			diagnostics.append("%s 的方向 %s 尚未支持" % [_string(data.name), orientation])

func _apply_geometry(control: Control, data: Dictionary, parent: Node) -> void:
	if baseline_layout:
		_apply_baseline_geometry(control, data, parent)
		return
	# 已经显示的窗口用 show_position。没有这个字段的控件仍用 position。
	var position: Variant = data.layout.mode.show_position
	if not position is Dictionary:
		position = data.layout.mode.position
	var size: Variant = data.layout.mode.size
	var x := 0.0
	var y := 0.0
	if position is Dictionary:
		x = _number(position.get("x"))
		y = _number(position.get("y"))
	var width := _number(size.get("x")) if size is Dictionary else 0.0
	var height := _number(size.get("y")) if size is Dictionary else 0.0
	if data.layout.mode.fullscreen and parent.is_inside_tree():
		var screen: Vector2 = parent.get_viewport().get_visible_rect().size
		if screen.x > 1.0 and screen.y > 1.0:
			width = screen.x
			height = screen.y
	if width <= 0.0:
		width = _texture_width(control)
	if height <= 0.0:
		height = _texture_height(control)
	if width <= 0.0:
		width = _axis(data.layout.mode.max_size, "x")
	if height <= 0.0:
		height = _axis(data.layout.mode.max_size, "y")
	if width <= 0.0:
		width = _default_width(data.kind)
	if height <= 0.0:
		height = _default_height(data.kind)
	var orientation := _string(data.layout.mode.anchor).to_upper()
	if orientation.is_empty():
		orientation = "UPPER_LEFT"
	# 位置相对父控件的锚点。CENTER_DOWN 把底栏钉在屏幕底边中点。
	match orientation:
		"UPPER_RIGHT":
			control.anchor_left = 1.0
			control.anchor_right = 1.0
			control.anchor_top = 0.0
			control.anchor_bottom = 0.0
			x -= width
		"LOWER_LEFT":
			control.anchor_left = 0.0
			control.anchor_right = 0.0
			control.anchor_top = 1.0
			control.anchor_bottom = 1.0
			y -= height
		"LOWER_RIGHT":
			control.anchor_left = 1.0
			control.anchor_right = 1.0
			control.anchor_top = 1.0
			control.anchor_bottom = 1.0
			x -= width
			y -= height
		"CENTER":
			control.anchor_left = 0.5
			control.anchor_right = 0.5
			control.anchor_top = 0.5
			control.anchor_bottom = 0.5
			x -= width * 0.5
			y -= height * 0.5
		"CENTER_UP":
			control.anchor_left = 0.5
			control.anchor_right = 0.5
			control.anchor_top = 0.0
			control.anchor_bottom = 0.0
		"CENTER_DOWN":
			control.anchor_left = 0.5
			control.anchor_right = 0.5
			control.anchor_top = 1.0
			control.anchor_bottom = 1.0
		"CENTER_LEFT":
			control.anchor_left = 0.0
			control.anchor_right = 0.0
			control.anchor_top = 0.5
			control.anchor_bottom = 0.5
			y -= height * 0.5
		"CENTER_RIGHT":
			control.anchor_left = 1.0
			control.anchor_right = 1.0
			control.anchor_top = 0.5
			control.anchor_bottom = 0.5
			x -= width
			y -= height * 0.5
		_:
			control.set_anchors_preset(Control.PRESET_TOP_LEFT)
	control.offset_left = x
	control.offset_top = y
	control.offset_right = x + width
	control.offset_bottom = y + height


# 1920×1080 上：显示偏移加父参考点，不按控件自己的宽高回退，也不跟窗口缩放。
func _apply_baseline_geometry(control: Control, data: Dictionary, parent: Node) -> void:
	var position: Variant = data.layout.mode.show_position
	if not position is Dictionary:
		position = data.layout.mode.position
	var x := _axis(position, "x")
	var y := _axis(position, "y")
	var declared: Variant = data.layout.mode.size
	var declared_w := _axis(declared, "x")
	var declared_h := _axis(declared, "y")
	var parent_box := Vector2.ZERO
	if parent != null and parent.has_meta("eu4_box"):
		parent_box = parent.get_meta("eu4_box")
	var fullscreen: bool = data.layout.mode.fullscreen == true
	var box := BASELINE_SIZE if fullscreen else Vector2(declared_w, declared_h)
	var visual := box
	if not fullscreen and not (declared is Dictionary):
		visual = _frame_size(control)
		if visual.x <= 0.0:
			visual.x = _axis(data.layout.mode.max_size, "x")
		if visual.y <= 0.0:
			visual.y = _axis(data.layout.mode.max_size, "y")
	var picture_scale := _number(data.style.scale)
	if data.kind == "icon" and picture_scale > 0.0 and not is_equal_approx(picture_scale, 1.0):
		visual *= picture_scale
	var orientation := _string(data.layout.mode.anchor).to_upper()
	if orientation.is_empty():
		orientation = "UPPER_LEFT"
	if responsive_layout:
		var anchor := _baseline_reference(orientation, Vector2.ONE)
		control.anchor_left = anchor.x
		control.anchor_top = anchor.y
		control.anchor_right = anchor.x + (1.0 if fullscreen else 0.0)
		control.anchor_bottom = anchor.y + (1.0 if fullscreen else 0.0)
		control.offset_left = x
		control.offset_top = y
		control.offset_right = x + (0.0 if fullscreen else visual.x)
		control.offset_bottom = y + (0.0 if fullscreen else visual.y)
		control.set_meta("eu4_box", box)
		return
	var reference := _baseline_reference(orientation, parent_box)
	var left := reference.x + x
	var top := reference.y + y
	control.set_anchors_preset(Control.PRESET_TOP_LEFT)
	control.offset_left = left
	control.offset_top = top
	control.offset_right = left + visual.x
	control.offset_bottom = top + visual.y
	control.clip_contents = false
	control.set_meta("eu4_box", box)


func _baseline_reference(orientation: String, box: Vector2) -> Vector2:
	match orientation:
		"UPPER_RIGHT":
			return Vector2(box.x, 0.0)
		"LOWER_LEFT":
			return Vector2(0.0, box.y)
		"LOWER_RIGHT":
			return Vector2(box.x, box.y)
		"CENTER":
			return box * 0.5
		"CENTER_UP":
			return Vector2(box.x * 0.5, 0.0)
		"CENTER_DOWN":
			return Vector2(box.x * 0.5, box.y)
		"CENTER_LEFT":
			return Vector2(0.0, box.y * 0.5)
		"CENTER_RIGHT":
			return Vector2(box.x, box.y * 0.5)
		_:
			return Vector2.ZERO


static func _axis(value: Variant, axis: String) -> float:
	return _number(value.get(axis)) if value is Dictionary else 0.0


func _frame_number(data: Dictionary) -> int:
	var frame := int(_number(data.style.frame))
	return frame if frame >= 1 else 1


func _full_texture(sprite: String) -> Texture2D:
	if sprite.is_empty() or assets == null or not assets.has_method("texture_for"):
		return null
	return assets.texture_for(sprite)


func _placed_texture(sprite: String, frame_number: int) -> Texture2D:
	return assets.inline_icon(sprite, frame_number) if _sprite_frames(sprite) > 1 else _full_texture(sprite)

func _sprite_frames(sprite: String, button: BaseButton = null) -> int:
	if assets == null or assets.backend == null or not assets.backend.has_method("resolve_eu4_sprite"):
		return 1
	var info: Variant = assets.backend.resolve_eu4_sprite(sprite)
	if not info is Dictionary:
		return 1
	if button != null:
		button.set_meta("eu4_effect", str(info.get("effect_file", "")).get_file().get_basename().to_lower())
	# 没写 noOfFrames 时绑定给出的是空值，键仍在，不能当成缺省 1 以外的类型去转。
	var raw: Variant = (info as Dictionary).get("frames")
	if raw is int or raw is float:
		return maxi(int(raw), 1)
	return 1


func _frame_size(control: Control) -> Vector2:
	if control is TextureRect and control.texture:
		return control.texture.get_size()
	if control is Button:
		var style := control.get_theme_stylebox("normal")
		if style is StyleBoxTexture and style.texture:
			return style.texture.get_size()
	return Vector2.ZERO


func _localise(key: String) -> String:
	if key.is_empty() or assets == null or assets.backend == null:
		return key
	var resolved := str(assets.backend.localise_eu4(key))
	return key if resolved.is_empty() else resolved


func _sprite_name(data: Dictionary) -> String:
	return _string(data.style.sprite)

func _property_map(properties: Variant) -> Dictionary:
	var mapped := {}
	if properties is Array:
		for field: Variant in properties:
			if field is Dictionary:
				mapped[_string(field.get("key"))] = _property_text(field.get("value"))
	return mapped


func _property_text(value: Variant) -> String:
	if value is Dictionary and value.has("value"):
		var inner: Variant = value.value
		return str(inner)
	return "" if value == null else str(value)


func _apply_format(label: RichTextLabel, format: String) -> void:
	match format:
		"right":
			label.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		"center":
			label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		"fill":
			label.horizontal_alignment = HORIZONTAL_ALIGNMENT_FILL
		_:
			label.horizontal_alignment = HORIZONTAL_ALIGNMENT_LEFT


func _font_size(font_name: String) -> int:
	if assets != null:
		var bitmap: Variant = assets.font_for(font_name)
		if bitmap != null:
			return int(bitmap.get_meta("eu4_face"))
	var digits := ""
	for character: String in font_name:
		if character.is_valid_int():
			digits += character
		elif not digits.is_empty():
			break
	return clampi(int(digits) if not digits.is_empty() else 17, 12, 28)

func _attach_bitmap_font(control: Control, font_name: String) -> void:
	if font_name.is_empty() or assets == null:
		return
	var bitmap: Variant = assets.font_for(font_name)
	if bitmap == null:
		return
	control.set_meta("eu4_bitmap_font", bitmap)
	if control is RichTextLabel:
		control.add_theme_font_override("normal_font", bitmap)
	elif control is Button or control is LineEdit or control is CheckButton:
		control.add_theme_font_override("font", bitmap)


func _default_width(kind: String) -> float:
	match kind:
		"button", "check_box":
			return 88.0
		"icon":
			return 32.0
		"list", "grid":
			return 180.0
		_:
			return 140.0


func _default_height(kind: String) -> float:
	match kind:
		"button", "check_box":
			return 28.0
		"icon":
			return 32.0
		"list", "grid":
			return 72.0
		"window", "container":
			return 64.0
		_:
			return 22.0


func _texture_width(control: Control) -> float:
	if control is TextureRect and control.texture:
		return control.texture.get_width()
	if control is Button:
		var style := control.get_theme_stylebox("normal")
		if style is StyleBoxTexture and style.texture:
			return style.texture.get_width()
	return 0.0


func _texture_height(control: Control) -> float:
	if control is TextureRect and control.texture:
		return control.texture.get_height()
	if control is Button:
		var style := control.get_theme_stylebox("normal")
		if style is StyleBoxTexture and style.texture:
			return style.texture.get_height()
	return 0.0


static func _number(value: Variant) -> float:
	if value == null:
		return 0.0
	if value is String and not str(value).is_valid_float() and not str(value).is_valid_int():
		return 0.0
	return float(value)


func _string(value: Variant) -> String:
	return "" if value == null else str(value)


static func apply_responsive_rules(control: Control, view_size: Vector2) -> void:
	var offsets: Vector4 = control.get_meta("ui_base_offsets")
	var start := Vector2(offsets.x, offsets.y)
	var extent := Vector2(offsets.z, offsets.w) - start
	for rule: Dictionary in control.get_meta("ui_responsive_rules"):
		if (rule.min_width != null and view_size.x < rule.min_width) or (rule.max_width != null and view_size.x > rule.max_width):
			continue
		if (rule.min_height != null and view_size.y < rule.min_height) or (rule.max_height != null and view_size.y > rule.max_height):
			continue
		if rule.offset_override != null:
			start.x = _axis(rule.offset_override, "x") if rule.offset_override.has("x") else start.x
			start.y = _axis(rule.offset_override, "y") if rule.offset_override.has("y") else start.y
		if rule.size_override != null:
			extent.x = _axis(rule.size_override, "x") if rule.size_override.has("x") else extent.x
			extent.y = _axis(rule.size_override, "y") if rule.size_override.has("y") else extent.y
	start += WINDOW_MOTION.current_offset(control)
	control.offset_left = start.x
	control.offset_top = start.y
	control.offset_right = start.x + extent.x
	control.offset_bottom = start.y + extent.y

func _configure_range(control: Range, extensions: Array) -> void:
	var values := _property_map(extensions)
	control.min_value = _number(values.get("min", control.min_value))
	control.max_value = _number(values.get("max", control.max_value))
	control.step = _number(values.get("step", control.step))
	control.set_value_no_signal(_number(values.get("value", control.min_value)))

func _apply_flow_size(control: Control, mode: Dictionary, parent: Control) -> void:
	var minimum: Vector2 = mode.get("min_size") if mode.get("min_size") != null else Vector2.ZERO
	if control is TextureRect and control.texture != null:
		minimum = minimum.max(control.texture.get_size())
	if control is ScrollContainer or control is Range:
		minimum = minimum.max(Vector2(0, 24))
	if parent is GridContainer:
		minimum = minimum.max(parent.get_meta("ui_grid_slot_size", Vector2.ZERO))
	control.custom_minimum_size = minimum
	control.set_meta("ui_grow", mode.get("grow", 0.0))
	if not parent is Container:
		control.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

func _apply_theme_token(control: Control, token: String) -> void:
	if token.is_empty():
		return
	control.set_meta("ui_theme_token", token)
	var style: Dictionary = UiSpec.THEME_TOKENS.get(token, {})
	if style.has("background") and (control is PanelContainer or control is Panel):
		var panel := StyleBoxFlat.new()
		panel.bg_color = style.background
		panel.border_color = style.border
		panel.set_border_width_all(1)
		panel.set_corner_radius_all(6)
		control.add_theme_stylebox_override("panel", panel)
	if style.has("color"):
		control.add_theme_color_override("default_color" if control is RichTextLabel else "font_color", style.color)
	if style.has("font_size"):
		control.add_theme_font_size_override("normal_font_size" if control is RichTextLabel else "font_size", style.font_size)


# BoxContainer's expand flags cannot express grow weights together with space-between.
class FlexContainer extends Container:
	@export_storage var layout: Dictionary:
		set(mode):
			layout = mode
			horizontal = mode.get("direction") == "row"
			var padding: Array = mode.get("padding", [0, 0, 0, 0])
			leading = Vector2(padding[3], padding[0])
			trailing = Vector2(padding[1], padding[2])
	var horizontal: bool
	var leading: Vector2
	var trailing: Vector2

	func _init(mode: Dictionary = {}) -> void:
		layout = mode
		mouse_filter = Control.MOUSE_FILTER_IGNORE

	func _get_minimum_size() -> Vector2:
		return _measure(_items())

	func _notification(what: int) -> void:
		if what != NOTIFICATION_SORT_CHILDREN:
			return
		var items := _items()
		var extra := _axes((size - _measure(items)).max(Vector2.ZERO)).x
		var origin := _axes(leading)
		var cross := _axes(size - leading - trailing).y
		var gap := float(layout.get("gap", 0.0))
		var total_grow := 0.0
		for item in items:
			total_grow += float(item.get_meta("ui_grow", 0.0))
		if total_grow == 0.0:
			match layout.get("justify"):
				"end": origin.x += extra
				"center": origin.x += extra / 2.0
				"space_between":
					if items.size() > 1:
						gap += extra / (items.size() - 1)
		for item in items:
			var extent := _axes(item.get_combined_minimum_size())
			if total_grow > 0.0:
				extent.x += extra * float(item.get_meta("ui_grow", 0.0)) / total_grow
			var cross_offset := 0.0
			match layout.get("align_items", "stretch"):
				"stretch": extent.y = maxf(cross, extent.y)
				"end": cross_offset = maxf(0.0, cross - extent.y)
				"center": cross_offset = maxf(0.0, cross - extent.y) / 2.0
			fit_child_in_rect(item, Rect2(_axes(origin + Vector2(0, cross_offset)), _axes(extent)))
			origin.x += extent.x + gap

	func _measure(items: Array[Control]) -> Vector2:
		var result := Vector2(maxi(0, items.size() - 1) * float(layout.get("gap", 0.0)), 0)
		for item in items:
			var extent := _axes(item.get_combined_minimum_size())
			result.x += extent.x
			result.y = maxf(result.y, extent.y)
		return _axes(result) + leading + trailing

	func _items() -> Array[Control]:
		var items: Array[Control] = []
		for child in get_children():
			if child is Control and child.visible:
				items.append(child)
		return items

	func _axes(value: Vector2) -> Vector2:
		return value if horizontal else Vector2(value.y, value.x)
