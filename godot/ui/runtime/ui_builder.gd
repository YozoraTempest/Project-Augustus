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
var layout_resolution := Vector2.ZERO
var source_file := ""
const BASELINE_SIZE := Vector2(1920, 1080)
const STOCK_LIST := preload("res://ui/runtime/ui_stock_list.gd")
const WINDOW_MOTION := preload("res://ui/runtime/ui_window_motion.gd")
const WINDOW_DRAG := preload("res://ui/runtime/ui_window_drag.gd")


func build_document(document: Dictionary, parent: Control) -> Array:
	var created: Array = []
	for root: Variant in document.get("roots", []):
		if root is Dictionary:
			var node := build_node(root, parent)
			if node:
				created.append(node)
	return created


## 从原树选一个分支，保留它的声明祖先，不挂载旁支控件。
static func select_branch(nodes: Array, name: String) -> Array:
	var matches: Array = []
	for node: Dictionary in nodes:
		if node.name == name:
			matches.append(node)
			continue
		for branch: Dictionary in select_branch(node.children, name):
			var ancestor := node.duplicate()
			ancestor.children = direct_markers(node.children).values() + [branch]
			matches.append(ancestor)
	return matches


static func direct_markers(nodes: Array) -> Dictionary:
	var markers := {}
	for node: Dictionary in nodes:
		if str(node.source_type).to_lower() == "positiontype":
			markers[node.name] = node
	return markers


static func marker_position(spec: Dictionary, resolution: Vector2) -> Vector2:
	var point: Variant = resolve_node_for_resolution(spec, resolution).layout.mode.position
	return Vector2(_axis(point, "x"), _axis(point, "y"))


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
	var source := data
	data = resolve_node_for_resolution(source, layout_resolution)
	var kind: String = data.kind
	var layout: Dictionary = data.layout
	var mode: Dictionary = layout.mode
	if _string(data.source_type).to_lower() == "positiontype":
		var point: Variant = mode.position
		positions[_string(data.name)] = Vector2(_axis(point, "x"), _axis(point, "y"))
		return null
	var items: Dictionary = {} if layout.items == null else layout.items
	var inline_bar := _extended_horizontal_parts(data) if kind == "scrollbar" else {}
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
		"shield": control = _shield(data) if scripted_widget(data).is_empty() else _button(data)
		"text": control = _text(data)
		"button": control = _button(data)
		"grid": control = _grid(mode, items)
		"list":
			control = _list(data, mode, items)
			child_parent = control.get_node("Items")
		"scrollbar": control = _scrollbar(data, not inline_bar.is_empty())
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
	_record_data_sources(control, data)
	if not inline_bar.is_empty():
		# 保留父框的声明布局，把逻辑名称留给负责输入的 Range。
		control.set_meta("eu4_name", "")
	control.set_meta("ui_source_file", source_file)
	var markers := direct_markers(source.children)
	if not markers.is_empty():
		control.set_meta("ui_position_markers", markers)
	if mode.kind == "absolute":
		control.set_meta("ui_declared_layout", source)
		var follows_parent := baseline_layout and not responsive_layout and parent.has_meta("ui_layout_source") \
			and _baseline_reference(_string(mode.anchor).to_upper(), Vector2.ONE) != Vector2.ZERO
		if not source.layout.responsive_rules.is_empty() or follows_parent:
			control.set_meta("ui_layout_source", source)
		_apply_geometry(control, data, parent)
		_save_layout(control, data, parent)
	else:
		_apply_flow_size(control, mode, parent)
	control.clip_contents = control is ScrollContainer or control.has_meta("ui_stock_text_scroll") or layout.clipping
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
	if not inline_bar.is_empty():
		var parts := {}
		for role: String in inline_bar:
			parts[role] = build_node(inline_bar[role], control)
		var scrollbar: Variant = load("res://ui/runtime/ui_horizontal_scrollbar.gd")
		scrollbar.mount(control, true, 1.0, Callable(), parts)
	if control.has_meta("ui_has_data") or child_parent.has_meta("ui_has_data"):
		control.set_meta("ui_has_data", true)
		parent.set_meta("ui_has_data", true)
	return control

## 在装配时复用已翻译的结果。含动态字段时保留原文，供每次替换时还原颜色和图标。
func _record_data_sources(control: Control, data: Dictionary) -> void:
	if control.has_meta("ui_scripted_widget"):
		control.set_meta("ui_has_data", true)
	var key := _string(data.style.text)
	if key.is_empty() and control.tooltip_text.is_empty() and not control.has_meta("ui_text_tooltip"):
		return
	var text := ""
	if not key.is_empty():
		if control is RichTextLabel:
			text = control.get_parsed_text()
		elif control is Button or control is LineEdit:
			text = control.text
	var fields := preload("res://ui/runtime/ui_dynamic_fields.gd")
	var dynamic_text := not fields.tokens([text]).is_empty()
	var tip: Array = control.get_meta("ui_text_tooltip", [control.tooltip_text, ""])
	var dynamic_tip := not fields.tokens(tip).is_empty()
	if not (dynamic_text or dynamic_tip):
		return
	if dynamic_text and assets != null and assets.backend != null:
		var source := str(assets.backend.localisation_source(key))
		if not fields.tokens([source]).is_empty():
			text = source
	control.set_meta("ui_data_sources", [text if dynamic_text else "",
		tip[0] if dynamic_tip else "", tip[1] if dynamic_tip else ""])
	control.set_meta("ui_has_data", true)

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


func _shield(data: Dictionary) -> TextureRect:
	var rect := TextureRect.new()
	rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	rect.stretch_mode = TextureRect.STRETCH_SCALE
	var sprite := _sprite_name(data)
	rect.set_meta("eu4_sprite", sprite)
	var info := _sprite_info(sprite)
	var extent: Variant = info.get("size")
	if not extent is Vector2 and assets != null:
		for slot: String in ["absolute_path_1", "absolute_path_2"]:
			var art := assets.texture_from_path(str(info.get(slot, "")))
			if art != null:
				extent = art.get_size()
				break
	if extent is Vector2:
		rect.set_meta("eu4_art_size", extent)
	return rect


func _icon(data: Dictionary) -> TextureRect:
	var rect := TextureRect.new()
	rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	rect.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if baseline_layout:
		rect.stretch_mode = TextureRect.STRETCH_SCALE
	_set_icon_art(rect, data)
	var scale_value := _number(data.style.scale)
	if not baseline_layout and scale_value > 0.0:
		rect.scale = Vector2.ONE * scale_value
	var rotation_value := _number(data.style.rotation_deg)
	if rotation_value != 0.0:
		rect.rotation = deg_to_rad(rotation_value)
	return rect


func _set_icon_art(rect: TextureRect, data: Dictionary) -> void:
	var sprite := _sprite_name(data)
	var info := _sprite_info(sprite)
	var full := _sprite_texture(info)
	var frames := _sprite_frames(info)
	var texture := _frame_texture(full, frames, _frame_number(data))
	var border: Variant = info.get("border_size")
	var tile := rect.get_node_or_null("_Eu4TileArt") as Panel
	if texture != null and border is Dictionary:
		if tile == null:
			tile = Panel.new()
			tile.name = "_Eu4TileArt"
			tile.mouse_filter = Control.MOUSE_FILTER_IGNORE
			rect.add_child(tile)
			tile.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		tile.add_theme_stylebox_override("panel", _texture_style(texture, border))
		rect.texture = null
		rect.set_meta("eu4_art_size", info.get("size", texture.get_size()))
	else:
		if tile != null:
			rect.remove_child(tile)
			tile.queue_free()
		rect.texture = texture
		rect.set_meta("eu4_art_size", info.get("size") if info.get("size") is Vector2 else null)
	rect.set_meta("eu4_sprite", sprite)
	rect.set_meta("eu4_sprite_sheet", full)
	rect.set_meta("eu4_sprite_frames", frames)
	if baseline_layout:
		rect.set_meta("eu4_gold_sheet", full if texture != full else null)


func _text(data: Dictionary) -> RichTextLabel:
	var label := RichTextLabel.new()
	label.bbcode_enabled = true
	label.scroll_active = false
	label.fit_content = flow_layout
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	label.autowrap_mode = TextServer.AUTOWRAP_OFF if flow_layout else TextServer.AUTOWRAP_WORD_SMART
	var bar_type := _extension_text(data.extensions, "scrollbartype").to_lower()
	label.add_theme_font_size_override("normal_font_size", _font_size(_string(data.style.font)))
	_attach_bitmap_font(label, _string(data.style.font))
	UiRichText.set_source(label, _string(data.style.text), assets, true)
	if baseline_layout:
		# 行顶对齐字盒顶，字形再按基线落下。写了居中才在字盒宽度里居中。
		label.vertical_alignment = VERTICAL_ALIGNMENT_TOP
	_apply_format(label, _string(data.style.text_align))
	if not bar_type.is_empty():
		label.set_meta("ui_stock_text_bar_type", bar_type)
		if data.interaction.pass_through != true:
			enable_stock_text_scroll(label)
	return label


func enable_stock_text_scroll(label: RichTextLabel) -> void:
	if label == null:
		return
	var bar := label.get_v_scroll_bar()
	if bar.has_meta("ui_stock_text_scroll"):
		return
	bar.set_meta("ui_stock_text_scroll", true)
	label.set_meta("ui_stock_text_scroll", true)
	# RichTextLabel 按实际排版自动显隐，不用重排或猜测末行高度。
	label.fit_content = false
	label.scroll_active = true
	label.clip_contents = true
	label.mouse_force_pass_scroll_events = false
	# 未溢出的文字仍可覆盖在按钮上，不占用下层的点击区。
	var update_input := func() -> void:
		if not label.has_meta("ui_tooltip_ref") and not label.has_meta("ui_text_tooltip"):
			label.mouse_filter = Control.MOUSE_FILTER_STOP if bar.visible else Control.MOUSE_FILTER_IGNORE
	bar.visibility_changed.connect(update_input)
	update_input.call()
	bar.mouse_filter = Control.MOUSE_FILTER_STOP
	bar.mouse_force_pass_scroll_events = false
	var bar_type: String = label.get_meta("ui_stock_text_bar_type", "standardtext_slider")
	if bar_type == "standardlistbox_invisible":
		bar.self_modulate.a = 0.0
		bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	else:
		_skin_stock_scrollbar(bar, bar_type, true)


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
	_set_button_art(button, data)
	var picture_scale := _number(data.style.scale)
	if picture_scale > 0.0:
		button.scale = Vector2.ONE * picture_scale
	button.set_meta("eu4_shortcut", _string(data.interaction.shortcut))
	button.set_meta("eu4_clicksound", _string(data.interaction.click_sound))
	if scripted_widget(data).is_empty():
		var properties := _property_map(data.extensions)
		var eu4_name := _string(data.get("name"))
		button.pressed.connect(func() -> void: action_requested.emit(eu4_name, properties))
	return button


func _set_button_art(button: Button, data: Dictionary) -> void:
	var sprite := _sprite_name(data)
	var info := _sprite_info(sprite)
	var full := _sprite_texture(info)
	var frames := _sprite_frames(info, button)
	var texture := _frame_texture(full, frames, _frame_number(data))
	button.set_meta("eu4_art_size", info.get("size") if info.get("size") is Vector2 else null)
	if texture:
		var border: Variant = info.get("border_size")
		var style := _texture_style(texture, border)
		for state in ["normal", "hover", "pressed", "disabled", "focus"]:
			button.add_theme_stylebox_override(state, style)
		button.flat = false
	elif baseline_layout:
		button.flat = false
		var empty := StyleBoxEmpty.new()
		for state in ["normal", "hover", "pressed", "disabled", "focus"]:
			button.add_theme_stylebox_override(state, empty)
	_set_button_texture_minimum(button, data.layout.mode.get("size"))
	button.set_meta("eu4_sprite", sprite)
	button.set_meta("eu4_sprite_sheet", full)
	button.set_meta("eu4_sprite_frames", frames)


func _texture_style(texture: Texture2D, border: Variant) -> StyleBoxTexture:
	var style := StyleBoxTexture.new()
	style.texture = texture
	if border is Dictionary:
		var patch := Vector2(_axis(border, "x"), _axis(border, "y")).min(texture.get_size() * 0.5)
		for side in [SIDE_LEFT, SIDE_RIGHT]:
			style.set_texture_margin(side, patch.x)
		for side in [SIDE_TOP, SIDE_BOTTOM]:
			style.set_texture_margin(side, patch.y)
		style.axis_stretch_horizontal = StyleBoxTexture.AXIS_STRETCH_MODE_TILE
		style.axis_stretch_vertical = StyleBoxTexture.AXIS_STRETCH_MODE_TILE
		# .gfx 的边宽只切分贴图，不为按钮文字留白。
		style.set_content_margin_all(0)
	return style


func _set_button_texture_minimum(button: Button, declared: Variant) -> void:
	var style := button.get_theme_stylebox("normal") as StyleBoxTexture
	var tiled := style != null and style.axis_stretch_horizontal == StyleBoxTexture.AXIS_STRETCH_MODE_TILE
	var minimum := Vector2.ZERO if tiled else _frame_size(button)
	if declared is Dictionary:
		if declared.has("x"):
			minimum.x = 0
		if declared.has("y"):
			minimum.y = 0
	button.custom_minimum_size = minimum


func _checkbox(data: Dictionary) -> CheckButton:
	var checkbox := CheckButton.new()
	_attach_bitmap_font(checkbox, _string(data.style.font))
	checkbox.text = _localise(_string(data.style.text))
	checkbox.tooltip_text = _localise(_string(data.interaction.tooltip_key))
	var sprite := _sprite_name(data)
	var texture := _full_texture(sprite)
	if texture != null:
		checkbox.icon = _placed_texture(sprite, 1)
		checkbox.expand_icon = true
		checkbox.set_meta("eu4_sprite", sprite)
		checkbox.set_meta("eu4_sprite_sheet", texture)
		checkbox.set_meta("eu4_sprite_frames", _sprite_frames(_sprite_info(sprite), checkbox))
	checkbox.toggled.connect(func(pressed: bool) -> void:
		if texture != null:
			checkbox.icon = _placed_texture(sprite, 2 if pressed else 1)
		if not scripted_widget(data).is_empty():
			return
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
	match _string(items.get("alignment")):
		"left": box.alignment = BoxContainer.ALIGNMENT_BEGIN
		"right": box.alignment = BoxContainer.ALIGNMENT_END
	box.add_theme_constant_override("separation", spacing)
	box.set_meta("spacing", spacing)
	box.set_meta("alignment", _string(items.get("alignment")))
	return box

func _scrollbar(data: Dictionary, has_inline_parts: bool) -> Control:
	var horizontal: String = _property_map(data.extensions).get("horizontal", "0")
	if has_inline_parts or horizontal in ["1", "1.0", "true", "yes"]:
		if has_inline_parts or data.get("use_stock_horizontal_parts", false):
			return Control.new()
		return HSlider.new()
	return preload("res://ui/runtime/ui_scrollbar.gd").new()


func _extended_horizontal_parts(data: Dictionary) -> Dictionary:
	if _string(data.source_type).to_lower() != "extendedscrollbartype" \
			or _extension_text(data.extensions, "horizontal").to_lower() not in ["1", "1.0", "true", "yes"]:
		return {}
	var parts := {}
	var roles := {"track": "track", "slider": "slider", "decreasebutton": "leftbutton", "increasebutton": "rightbutton"}
	for field: Dictionary in data.extensions:
		var key := str(field.key).to_lower()
		if not roles.has(key) or field.value.type != "object":
			continue
		var fields: Array = field.value.value
		var sprite := _extension_text(fields, "quadtexturesprite")
		if sprite.is_empty():
			sprite = _extension_text(fields, "spritetype")
		if sprite.is_empty() or _sprite_texture(_sprite_info(sprite)) == null:
			return {}
		var anchor := _extension_text(fields, "orientation")
		if anchor.is_empty() and key == "increasebutton":
			anchor = "UPPER_RIGHT"
		parts[roles[key]] = UiSpec.button(_extension_text(fields, "name"), {
			"sprite": sprite, "extensions": fields,
			"scale": _extension_text(fields, "scale"),
			"tooltip_key": _extension_text(fields, "pdx_tooltip"),
			"click_sound": _extension_text(fields, "clicksound"),
			"mode": {
				"kind": "absolute", "anchor": anchor,
				"position": _extension_object(fields, "position"),
				"show_position": null, "hide_position": null,
				"size": _extension_object(fields, "size"),
				"max_size": {}, "fullscreen": false,
			},
		})
	return parts if parts.size() == roles.size() else {}

## 背景中自带边框时，编辑框只绘制文字，保留声明的水平内边距。
static func use_embedded_edit_background(edit: LineEdit) -> void:
	if edit.has_theme_stylebox_override("normal"):
		return
	var style := StyleBoxEmpty.new()
	var spec: Dictionary = edit.get_meta("ui_declared_layout")
	var border := _extension_object(spec.extensions, "bordersize")
	for side in [SIDE_LEFT, SIDE_RIGHT]:
		style.set_content_margin(side, _axis(border, "x"))
	for state in ["normal", "focus", "read_only"]:
		edit.add_theme_stylebox_override(state, style)


func _edit_box(data: Dictionary) -> LineEdit:
	var edit := LineEdit.new()
	edit.text = _localise(_string(data.style.text))
	edit.focus_mode = Control.FOCUS_ALL
	var edit_font := _string(data.style.font)
	edit.add_theme_font_size_override("font_size", _font_size(edit_font))
	_attach_bitmap_font(edit, edit_font)
	var file := _extension_text(data.extensions, "texturefile").replace("\\", "/")
	if assets != null and not file.is_empty() and not assets._directory.is_empty():
		var texture := assets.texture_from_path(assets._directory.path_join(file).simplify_path())
		if texture != null:
			var border := _extension_object(data.extensions, "bordersize")
			var padding := Vector2(_axis(border, "x"), _axis(border, "y"))
			# 原版编辑框的文字区尺寸为 size - 2 × borderSize；Godot 在这一区域绘制并接收输入。
			edit.set_meta("ui_edit_box_inset", padding * 2.0)
			var style := _texture_style(texture, border)
			for side in [SIDE_LEFT, SIDE_RIGHT]:
				style.set_content_margin(side, padding.x)
			# LineEdit 自己把字形垂直居中；再加上下边距会让其最小高度撑开原版框。
			style.set_content_margin(SIDE_TOP, 0.0)
			style.set_content_margin(SIDE_BOTTOM, 0.0)
			for state in ["normal", "focus", "read_only"]:
				edit.add_theme_stylebox_override(state, style)
	return edit


## 原生面板保留容器的自动显隐与滚动范围，横向可滚时也使用同一套声明。
static func stock_scroll(cache: UiFontCache, allow_horizontal := true, bar_type := "standardlistbox_slider") -> ScrollContainer:
	var scroll := ScrollContainer.new()
	if not allow_horizontal:
		scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	if bar_type == "standardlistbox_invisible":
		scroll.vertical_scroll_mode = ScrollContainer.SCROLL_MODE_SHOW_NEVER
		if allow_horizontal:
			scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_SHOW_NEVER
		return scroll
	var builder := UiBuilder.new()
	builder.assets = cache
	if cache == null or cache.backend == null:
		var tree := Engine.get_main_loop() as SceneTree
		var game := tree.root.get_node_or_null("GameSession") if tree != null else null
		if game != null:
			builder.assets = game.ui_font_cache
	builder._skin_stock_scrollbar(scroll.get_v_scroll_bar(), bar_type)
	if allow_horizontal:
		builder.skin_stock_horizontal_scrollbar(scroll.get_h_scroll_bar(), bar_type)
	return scroll


func _list(data: Dictionary, mode: Dictionary, items: Dictionary) -> ScrollContainer:
	var source_type := _string(data.source_type).to_lower()
	var stock := source_type in ["listboxtype", "smoothlistboxtype"]
	var extensions: Array = data.extensions
	var horizontal := stock and _extension_text(extensions, "horizontal").to_lower() in ["1", "1.0", "true", "yes"]
	var bar_type := _extension_text(extensions, "scrollbartype").to_lower()
	var external_bar := stock and bar_type not in ["", "standardlistbox_invisible"]
	var scroll: ScrollContainer
	if stock:
		scroll = STOCK_LIST.new() if external_bar else ScrollContainer.new()
	else:
		scroll = stock_scroll(assets, false, "standardlistbox_slider" if bar_type.is_empty() else bar_type)
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	if horizontal:
		scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_AUTO
		scroll.vertical_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	if stock:
		var border := _extension_object(extensions, "bordersize")
		var panel := StyleBoxEmpty.new()
		for side in [SIDE_LEFT, SIDE_RIGHT]:
			panel.set_content_margin(side, _axis(border, "x"))
		for side in [SIDE_TOP, SIDE_BOTTOM]:
			panel.set_content_margin(side, _axis(border, "y"))
		scroll.add_theme_stylebox_override("panel", panel)
		if not external_bar:
			if horizontal:
				scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_SHOW_NEVER
			else:
				scroll.vertical_scroll_mode = ScrollContainer.SCROLL_MODE_SHOW_NEVER
		else:
			var stock_list := scroll as STOCK_LIST
			var offset := _extension_object(extensions, "offset")
			stock_list.bar_offset = Vector2(_axis(offset, "x"), _axis(offset, "y"))
			stock_list.bar_left = _extension_text(extensions, "scrollbar_side").to_lower() == "left"
			stock_list.horizontal = horizontal
			if horizontal:
				skin_stock_horizontal_scrollbar(scroll.get_h_scroll_bar(), bar_type)
			else:
				_skin_stock_scrollbar(scroll.get_v_scroll_bar(), bar_type)
	var host: BoxContainer = HBoxContainer.new() if horizontal else VBoxContainer.new()
	var spacing := _number(mode.get("gap", items.get("spacing")))
	# 原版普通纵向列表的负间距不压缩模板行高，避免后行盖住前行的内容与热区。
	if source_type == "listboxtype" and not horizontal:
		spacing = maxf(0.0, spacing)
	var integral := floori(spacing) if stock else int(spacing)
	host.add_theme_constant_override("separation", integral)
	if stock:
		host.set_meta("ui_list_spacing", spacing)
		if not is_equal_approx(spacing, float(integral)):
			host.set_script(preload("res://ui/runtime/ui_fractional_list_items.gd"))
	host.name = "Items"
	if horizontal:
		host.size_flags_vertical = Control.SIZE_EXPAND_FILL
	else:
		host.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll.add_child(host)
	return scroll

func _stock_bar_definition(bar_type: String) -> Dictionary:
	if assets == null or assets.backend == null or assets._directory.is_empty() \
			or bar_type == "standardlistbox_invisible":
		return {}
	var loaded := assets.backend.load_ui_document(assets._directory, "interface/core.gui")
	if not loaded.ok:
		return {}
	var definitions: Array = []
	for node: Dictionary in loaded.document.roots:
		_collect_named(node, bar_type, definitions)
	return definitions[0] if not definitions.is_empty() else {}


func _track_border(children: Array, track_name: String) -> Variant:
	for child: Dictionary in children:
		if child.name == track_name:
			return _sprite_info(_sprite_name(child)).get("border_size")
	return null


## 横向溢出保留 Godot 的范围、拖动与显隐，使用当前内容声明的滚动条贴图。
func skin_stock_horizontal_scrollbar(bar: HScrollBar, bar_type: String) -> void:
	var definition := _stock_bar_definition(bar_type)
	if definition.is_empty():
		return
	var fields: Array = definition.extensions
	var horizontal := _extension_text(fields, "horizontal").to_lower() in ["1", "1.0", "true", "yes"]
	var arrows_only := bar_type == "standardlistbox_noslider"
	var left_key := "leftbutton" if horizontal or arrows_only else "rightbutton"
	var right_key := "rightbutton" if horizontal or arrows_only else "leftbutton"
	var left := _list_bar_texture(definition.children, _extension_text(fields, left_key))
	var right := _list_bar_texture(definition.children, _extension_text(fields, right_key))
	var thumb := _list_bar_texture(definition.children, _extension_text(fields, "slider"))
	var track_name := _extension_text(fields, "track")
	var track := _list_bar_texture(definition.children, track_name)
	var declared: Variant = _track_border(definition.children, track_name)
	var border := Vector2(_axis(declared, "x"), _axis(declared, "y"))
	var scrollbar: Variant = load("res://ui/runtime/ui_horizontal_scrollbar.gd")
	scrollbar.skin_overflow(bar, left, right, thumb, track, border, not horizontal, arrows_only)

func _skin_stock_scrollbar(bar: VScrollBar, bar_type: String, text_scroll := false) -> void:
	var definition := _stock_bar_definition(bar_type)
	if definition.is_empty():
		return
	var fields: Array = definition.extensions
	var knob := _list_bar_texture(definition.children, _extension_text(fields, "slider"))
	var track_name := _extension_text(fields, "track")
	var track := _list_bar_texture(definition.children, track_name)
	var decrement := _extension_text(fields, "rightbutton" if bar_type != "standardlistbox_noslider" else "leftbutton")
	var increment := _extension_text(fields, "leftbutton" if bar_type != "standardlistbox_noslider" else "rightbutton")
	var up := _list_bar_texture(definition.children, decrement)
	var down := _list_bar_texture(definition.children, increment)
	if up == null or down == null:
		return
	if bar.custom_step < 0.0:
		bar.custom_step = 1.0
	if text_scroll:
		if bar_type != "standardlistbox_noslider" and (knob == null or track == null):
			return
		var step := _number(_extension_text(fields, "stepsize"))
		if step > 0.0:
			bar.custom_step = step
	for suffix in ["", "_highlight", "_pressed"]:
		bar.add_theme_icon_override("decrement" + suffix, up)
		bar.add_theme_icon_override("increment" + suffix, down)
	var empty := StyleBoxEmpty.new()
	for state in ["scroll", "scroll_focus", "grabber", "grabber_highlight", "grabber_pressed"]:
		bar.add_theme_stylebox_override(state, empty)
	if knob == null or track == null or bar_type == "standardlistbox_noslider":
		return
	# 原生滚动条管理范围和两端箭头；中段使用固定大小的原版滑块贴图。
	var slider := VSlider.new()
	slider.name = "ListThumb"
	slider.focus_mode = Control.FOCUS_NONE
	slider.mouse_filter = Control.MOUSE_FILTER_PASS
	slider.scrollable = false
	slider.step = 1
	var rail := _texture_style(track, _track_border(definition.children, track_name))
	for side in [SIDE_LEFT, SIDE_RIGHT]:
		rail.set_content_margin(side, track.get_width() / 2.0)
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


func _list_bar_texture(nodes: Array, key: String) -> Texture2D:
	for node: Dictionary in nodes:
		if node.name == key:
			return _placed_texture(_sprite_name(node), _frame_number(node))
	return null


static func scripted_widget(data: Dictionary) -> String:
	for action: Dictionary in data.get("actions", []):
		var kind: Dictionary = action.kind
		if kind.get("id") in ["trigger_custom_gui", "scripted_gui"]:
			return kind.args_map.widget_name
	var widget := _extension_text(data.extensions, "scripted_gui")
	if widget.is_empty() and _extension_text(data.extensions, "scripted").to_lower() in ["yes", "1", "true"]:
		return str(data.name) if data.name != null else ""
	return widget

static func contains_scripted(data: Dictionary) -> bool:
	return not scripted_widget(data).is_empty() or data.children.any(contains_scripted)

func _apply_meta(control: Control, data: Dictionary) -> void:
	var mode: Dictionary = data.layout.mode
	if control is BaseButton:
		var cue := _string(data.interaction.click_sound)
		var silent: bool = _property_map(data.extensions).get("no_clicksound", "") in ["yes", "true", "1"]
		control.set_meta("eu4_clicksound", "" if silent else ("click" if cue.is_empty() else cue))
	control.set_meta("eu4_name", _string(data.name))
	control.set_meta("eu4_kind", data.kind)
	var widget := scripted_widget(data)
	if not widget.is_empty():
		control.set_meta("ui_scripted_widget", widget)
	control.set_meta("eu4_type", _string(data.source_type))
	if data.kind in ["window", "container"]:
		if data.interaction.get("moveable", false) == true:
			control.set_meta(WINDOW_DRAG.DECLARED, true)
		for field: Dictionary in data.extensions:
			if str(field.key).to_lower() == "margin" and field.value.type == "object":
				var sides: Array = field.value.value
				control.set_meta("ui_content_margin", Vector4(
					_extension_text(sides, "left").to_float(), _extension_text(sides, "top").to_float(),
					_extension_text(sides, "right").to_float(), _extension_text(sides, "bottom").to_float()))
	control.set_meta("eu4_style_scale", _style_scale(data))
	control.set_meta("ui_slots", data.slots)
	if _string(data.source_type).to_lower() == "eu3dialogtype":
		var background := _extension_text(data.extensions, "background")
		if not background.is_empty():
			control.set_meta("eu4_dialog_background", background)
	if data.interaction.tooltip_ref != null:
		control.set_meta("ui_tooltip_ref", {"tooltip_id": data.interaction.tooltip_ref, "scope_args": {}})
	var delayed_key := _string(data.interaction.get("delayed_tooltip_key"))
	var tooltip_key := _string(data.interaction.tooltip_key)
	if data.interaction.pass_through != true and not delayed_key.is_empty() and assets != null and assets.backend != null:
		var text := str(assets.backend.localisation_source(tooltip_key)) if not tooltip_key.is_empty() else ""
		var delayed := str(assets.backend.localisation_source(delayed_key))
		if not delayed.strip_edges().is_empty():
			control.set_meta("ui_declared_tooltip_detail", delayed)
		if not text.is_empty() and not delayed.strip_edges().is_empty():
			control.set_meta("ui_text_tooltip", [text, delayed])
			control.tooltip_text = ""
	if mode.kind == "absolute":
		_apply_window_layout(control, data)
		var orientation := _string(mode.anchor)
		if not orientation.is_empty() and orientation.to_upper() not in ["UPPER_LEFT", "CENTER", "CENTER_UP", "CENTER_DOWN", "CENTER_LEFT", "CENTER_RIGHT", "LOWER_LEFT", "UPPER_RIGHT", "LOWER_RIGHT"]:
			control.set_meta("eu4_orientation_unsupported", orientation)
			diagnostics.append("%s 的方向 %s 尚未支持" % [_string(data.name), orientation])

func _apply_window_layout(control: Control, data: Dictionary) -> void:
	var mode: Dictionary = data.layout.mode
	control.set_meta("eu4_show_position", mode.show_position if mode.show_position != null else mode.position)
	control.set_meta("eu4_hide_position", mode.hide_position)
	if data.kind in ["window", "container"]:
		WINDOW_MOTION.read_definition(control, mode, data.extensions)

func _apply_geometry(control: Control, data: Dictionary, parent: Control, fixed_reference := false) -> void:
	if baseline_layout:
		_apply_baseline_geometry(control, data, parent, fixed_reference)
		_fit_dialog_background(control, data, parent)
		return
	var size: Variant = data.layout.mode.size
	var width := _number(size.get("x")) if size is Dictionary else 0.0
	var height := _number(size.get("y")) if size is Dictionary else 0.0
	if data.layout.mode.fullscreen and parent.is_inside_tree():
		var screen: Vector2 = parent.get_viewport().get_visible_rect().size
		if screen.x > 1.0 and screen.y > 1.0:
			width = screen.x
			height = screen.y
	var frame := _frame_size(control)
	if width <= 0.0:
		width = frame.x
	if height <= 0.0:
		height = frame.y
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
	var origo := _extension_text(data.extensions, "origo").to_upper()
	# 文档根与模板根按中心对齐父原点；窗口内的 CENTER 子控件与 baseline 一致，
	# 以父中心为参考点放置左上角，不能再减去自身半宽高。
	var root_layout := parent == null or parent.has_meta("ui_document_host") \
		or parent.has_meta("ui_template_host")
	if not root_layout and orientation == "CENTER":
		control.set_anchors_preset(Control.PRESET_TOP_LEFT)
		var parent_center := parent.size * 0.5
		_place_geometry(control, data, parent_center + _shown_offset(control, data),
			Vector2(width, height), origo)
		_fit_dialog_background(control, data, parent)
		return
	var anchor := _baseline_reference(orientation, Vector2.ONE)
	control.anchor_left = anchor.x
	control.anchor_right = anchor.x
	control.anchor_top = anchor.y
	control.anchor_bottom = anchor.y
	var start := _shown_offset(control, data)
	var extent := Vector2(width, height)
	if origo.is_empty() and orientation not in ["CENTER_UP", "CENTER_DOWN"]:
		start -= anchor * extent
	_place_geometry(control, data, start, extent, origo)
	_fit_dialog_background(control, data, parent)


func _fit_dialog_background(control: Control, data: Dictionary, parent: Node) -> void:
	var background: String = parent.get_meta("eu4_dialog_background", "")
	if background.is_empty() or data.name != background or not control is Button:
		return
	var style := control.get_theme_stylebox("normal") as StyleBoxTexture
	if style == null or style.axis_stretch_horizontal != StyleBoxTexture.AXIS_STRETCH_MODE_TILE:
		return
	# 弹窗指定的九宫格背景由父窗口定尺寸；子控件明写的尺寸仍优先。
	var declared: Variant = data.layout.mode.size
	if not declared is Dictionary or not declared.has("x"):
		control.anchor_right = control.anchor_left + 1.0
		control.offset_right = control.offset_left
	if not declared is Dictionary or not declared.has("y"):
		control.anchor_bottom = control.anchor_top + 1.0
		control.offset_bottom = control.offset_top
	control.mouse_filter = Control.MOUSE_FILTER_IGNORE
	control.focus_mode = Control.FOCUS_NONE


func _shown_offset(control: Control, data: Dictionary) -> Vector2:
	# 槽位只替代停放偏移；动画仍从完整声明读出开闭端点。
	if data.get("parked_root", false) and control.has_meta("ui_template_instance"):
		return Vector2.ZERO
	var position: Variant = data.layout.mode.show_position
	if not position is Dictionary:
		position = data.layout.mode.position
	return Vector2(_axis(position, "x"), _axis(position, "y"))


# 1920×1080 上：显示偏移加父参考点，不按控件自己的宽高回退，也不跟窗口缩放。
func _apply_baseline_geometry(control: Control, data: Dictionary, parent: Control, fixed_reference: bool) -> void:
	var position := _shown_offset(control, data)
	var declared: Variant = data.layout.mode.size
	var declared_w := _axis(declared, "x")
	var declared_h := _axis(declared, "y")
	var parent_box := Vector2.ZERO
	if parent != null:
		parent_box = _reference_size(parent, fixed_reference)
	var fullscreen: bool = data.layout.mode.fullscreen == true
	var box := BASELINE_SIZE if fullscreen else Vector2(declared_w, declared_h)
	var visual := box
	if not fullscreen:
		var frame := _frame_size(control)
		if not declared is Dictionary or not declared.has("x"):
			visual.x = frame.x if frame.x > 0.0 else _axis(data.layout.mode.max_size, "x")
		if not declared is Dictionary or not declared.has("y"):
			visual.y = frame.y if frame.y > 0.0 else _axis(data.layout.mode.max_size, "y")
	var picture_scale := _number(data.style.scale)
	if data.kind == "icon" and picture_scale > 0.0 and not is_equal_approx(picture_scale, 1.0):
		visual *= picture_scale
	var orientation := _string(data.layout.mode.anchor).to_upper()
	var origo := _extension_text(data.extensions, "origo").to_upper()
	if orientation.is_empty():
		orientation = "UPPER_LEFT"
	if parent != null and parent.has_meta("ui_content_margin"):
		var margin: Vector4 = parent.get_meta("ui_content_margin")
		position += Vector2(margin.x, margin.y) - _baseline_reference(orientation,
			Vector2(margin.x + margin.z, margin.y + margin.w))
	if responsive_layout:
		var anchor := _baseline_reference(orientation, Vector2.ONE)
		control.anchor_left = anchor.x
		control.anchor_top = anchor.y
		control.anchor_right = anchor.x + (1.0 if fullscreen else 0.0)
		control.anchor_bottom = anchor.y + (1.0 if fullscreen else 0.0)
		_place_geometry(control, data, position, Vector2.ZERO if fullscreen else visual, origo)
		control.set_meta("eu4_box", box)
		return
	var reference := _baseline_reference(orientation, parent_box)
	control.set_anchors_preset(Control.PRESET_TOP_LEFT)
	_place_geometry(control, data, reference + position, visual, origo)
	control.set_meta("eu4_box", box)


func _place_geometry(control: Control, data: Dictionary, start: Vector2, extent: Vector2, origo: String) -> void:
	if control.has_meta("ui_edit_box_inset"):
		extent = (extent - (control.get_meta("ui_edit_box_inset") as Vector2)).max(Vector2.ZERO)
	start -= _baseline_reference(origo, extent * control.scale)
	if data.kind == "text" and not data.layout.mode.get("ignore_text_border", false):
		var border := _extension_object(data.extensions, "bordersize")
		var inset := Vector2(_axis(border, "x"), _axis(border, "y"))
		start += inset
		if extent.x > 0.0:
			extent.x = maxf(extent.x - 2.0 * inset.x, 1.0)
	control.offset_left = start.x
	control.offset_top = start.y
	control.offset_right = start.x + extent.x
	control.offset_bottom = start.y + extent.y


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


## 居中数字的 borderSize 只移动排版起点，文字仍占用声明的整段 maxWidth。
static func fit_centered_number(label: RichTextLabel) -> void:
	if label == null or label.horizontal_alignment != HORIZONTAL_ALIGNMENT_CENTER:
		return
	var data: Dictionary = label.get_meta("ui_layout_data", {})
	if data.is_empty():
		return
	var width := _axis(data.layout.mode.max_size, "x")
	if width > 0.0:
		label.size.x = width
		label.autowrap_mode = TextServer.AUTOWRAP_OFF


func _frame_number(data: Dictionary) -> int:
	var frame := int(_number(data.style.frame))
	return frame if frame >= 1 else 1


func _full_texture(sprite: String) -> Texture2D:
	if sprite.is_empty() or assets == null or not assets.has_method("texture_for"):
		return null
	return assets.texture_for(sprite)


func _placed_texture(sprite: String, frame_number: int) -> Texture2D:
	return assets.inline_icon(sprite, frame_number) if _sprite_frames(_sprite_info(sprite)) > 1 else _full_texture(sprite)

func _frame_texture(full: Texture2D, frames: int, frame: int) -> Texture2D:
	if full != null and frames > 1:
		return assets.atlas_frame(full, frames, clampi(frame, 1, frames) - 1)
	return full

func _sprite_texture(info: Dictionary) -> Texture2D:
	return assets.texture_from_path(str(info.get("absolute_path", ""))) if assets != null else null

func _sprite_info(sprite: String) -> Dictionary:
	return assets.sprite_info(sprite) if assets != null else {}

func _sprite_frames(info: Dictionary, button: BaseButton = null) -> int:
	if button != null:
		button.set_meta("eu4_effect", str(info.get("effect_file", "")).get_file().get_basename().to_lower())
		button.set_meta("eu4_effect_file", str(info.get("effect_file", "")))
	# 没写 noOfFrames 时绑定给出的是空值，键仍在，不能当成缺省 1 以外的类型去转。
	var raw: Variant = info.get("frames")
	if raw is int or raw is float:
		return maxi(int(raw), 1)
	return 1


func _frame_size(control: Control) -> Vector2:
	if control.has_meta("eu4_art_size"):
		return control.get_meta("eu4_art_size")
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
		var bitmap: Variant = assets.font_for(font_name, true)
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
	var bitmap: Font = assets.font_for(font_name, true) if assets != null and not font_name.is_empty() else null
	UiType.apply_font_color(control, bitmap)
	if bitmap == null:
		return
	control.set_meta("eu4_bitmap_font", bitmap)
	UiType.paint_stock_effect(control, bitmap)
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


static func _style_scale(data: Dictionary) -> float:
	return 1.0 if data.style.scale == null else _number(data.style.scale)


static func _number(value: Variant) -> float:
	if value == null:
		return 0.0
	if value is String:
		var decimal: String = value.trim_suffix("f").trim_suffix("F")
		return float(decimal) if decimal.is_valid_float() else 0.0
	return float(value)


func _string(value: Variant) -> String:
	return "" if value == null else str(value)


## 解析单个节点在实际分辨率下的声明；返回的副本不再包含该节点的规则，子节点保持原样。
static func resolve_node_for_resolution(spec: Dictionary, resolution: Vector2) -> Dictionary:
	var rules: Array = spec.layout.responsive_rules
	if rules.is_empty() or resolution.x <= 0.0 or resolution.y <= 0.0:
		return spec
	var node := spec.duplicate()
	node.layout = spec.layout.duplicate()
	node.layout.responsive_rules = []
	node.layout.mode = spec.layout.mode.duplicate()
	node.style = spec.style.duplicate()
	var mode: Dictionary = node.layout.mode
	var style: Dictionary = node.style
	var variants: Array = spec.extensions.filter(func(field: Dictionary) -> bool:
		return str(field.key).to_lower() == "if_resolution" and field.value.type == "object")
	for index in rules.size():
		var rule: Dictionary = rules[index]
		if (rule.min_width != null and resolution.x < rule.min_width) or (rule.max_width != null and resolution.x > rule.max_width):
			continue
		if (rule.min_height != null and resolution.y < rule.min_height) or (rule.max_height != null and resolution.y > rule.max_height):
			continue
		if rule.offset_override != null:
			var before: Variant = mode.position
			_merge_axes(mode, "position", rule.offset_override)
			# containerWindowType 的 position 同时为未另行声明的端点提供默认值。
			if str(spec.source_type).to_lower() == "containerwindowtype":
				for key in ["show_position", "hide_position"]:
					if mode[key] == before:
						_merge_axes(mode, key, rule.offset_override)
		if rule.size_override != null:
			_merge_axes(mode, "size", rule.size_override)
		if index >= variants.size():
			continue
		for field: Dictionary in variants[index].value.value:
			var key := str(field.key).to_lower()
			var value: Variant = field.value.get("value")
			match key:
				"show_position", "hide_position":
					if field.value.type == "object":
						_merge_axes(mode, key, _field_axes(value))
				"maxwidth", "maxheight":
					_merge_axes(mode, "max_size", {"x" if key == "maxwidth" else "y": value})
				"spritetype", "quadtexturesprite":
					style.sprite = value
				"buttontext":
					style.text = value
				"font", "scale":
					style[key] = value
	return node

static func _merge_axes(mode: Dictionary, key: String, patch: Dictionary) -> void:
	var base: Variant = mode.get(key)
	if not base is Dictionary and key in ["show_position", "hide_position"]:
		base = mode.position
	mode[key] = base.merged(patch, true) if base is Dictionary else patch

static func _field_axes(fields: Array) -> Dictionary:
	var axes := {}
	for field: Dictionary in fields:
		match str(field.key).to_lower():
			"x", "width": axes.x = field.value.get("value")
			"y", "height": axes.y = field.value.get("value")
	return axes

static func _extension_object(fields: Array, key: String) -> Dictionary:
	for field: Dictionary in fields:
		if str(field.key).to_lower() == key and field.value.type == "object":
			return _field_axes(field.value.value)
	return {}

static func _extension_text(fields: Array, key: String) -> String:
	for field: Dictionary in fields:
		if str(field.key).to_lower() == key:
			return str(field.value.get("value", ""))
	return ""

func apply_responsive_rules(control: Control, logical: Control = null, reattach := false, fixed_reference := false) -> void:
	var source: Dictionary = control.get_meta("ui_declared_layout", {})
	if source.is_empty():
		return
	var data := resolve_node_for_resolution(source, layout_resolution)
	var previous: Dictionary = control.get_meta("ui_layout_data", data)
	var parent := logical if logical != null else control.get_parent() as Control
	var parent_box := _reference_size(parent, fixed_reference)
	var natural_size := _frame_size(control)
	if not reattach and previous.layout.mode == data.layout.mode and previous.style == data.style \
			and parent_box == control.get_meta("ui_layout_parent_box", Vector2.ZERO) \
			and natural_size == control.get_meta("ui_layout_natural_size", Vector2.ZERO):
		return
	# 页面宿主和动画可在声明坐标上叠加位移；更新规则只提交声明坐标的变化量。
	var motion := WINDOW_MOTION.current_offset(control)
	var animated_offsets := Vector4(motion.x, motion.y, motion.x, motion.y)
	var before: Vector4 = control.get_meta("ui_layout_offsets", _offsets(control))
	var adjustment := Vector4.ZERO if reattach else _offsets(control) - before - animated_offsets
	if previous.style.sprite != data.style.sprite:
		if control is TextureRect:
			_set_icon_art(control, data)
		elif control is Button:
			_set_button_art(control, data)
	elif control is Button and previous.layout.mode.size != data.layout.mode.size:
		_set_button_texture_minimum(control, data.layout.mode.size)
	if previous.style.scale != data.style.scale:
		var picture_scale := _style_scale(data)
		control.set_meta("eu4_style_scale", picture_scale)
		if control is Button or (control is TextureRect and not baseline_layout):
			control.scale = Vector2.ONE * (picture_scale if picture_scale > 0.0 else 1.0)
	if previous.style.font != data.style.font and (control is RichTextLabel or control is Button or control is LineEdit):
		var font_name := _string(data.style.font)
		var text_control := control is RichTextLabel
		control.remove_meta("eu4_bitmap_font")
		UiType.paint_stock_effect(control, null)
		control.remove_theme_font_override("normal_font" if text_control else "font")
		control.add_theme_font_size_override("normal_font_size" if text_control else "font_size", _font_size(font_name))
		_attach_bitmap_font(control, font_name)
		if text_control and control.has_meta("ui_rich_segments"):
			UiRichText.render(control, control.get_meta("ui_rich_segments"), assets)
	if control is Button and previous.style.text != data.style.text and control.text == _localise(_string(previous.style.text)):
		control.text = _localise(_string(data.style.text))
	_apply_window_layout(control, data)
	_apply_geometry(control, data, parent, fixed_reference)
	if fixed_reference:
		var reference := parent.size if parent != null else Vector2.ZERO
		var offsets := _offsets(control) + Vector4(control.anchor_left * reference.x,
				control.anchor_top * reference.y, control.anchor_right * reference.x, control.anchor_bottom * reference.y)
		control.set_anchors_preset(Control.PRESET_TOP_LEFT)
		_set_offsets(control, offsets)
	_save_layout(control, data, parent, fixed_reference)
	_set_offsets(control, _offsets(control) + adjustment)
	WINDOW_MOTION.rebase(control)

func _set_offsets(control: Control, offsets: Vector4) -> void:
	control.offset_left = offsets.x
	control.offset_top = offsets.y
	control.offset_right = offsets.z
	control.offset_bottom = offsets.w

func _save_layout(control: Control, data: Dictionary, parent: Control, fixed_reference := false) -> void:
	control.set_meta("ui_layout_data", data)
	control.set_meta("ui_layout_offsets", _offsets(control))
	control.set_meta("ui_layout_parent_box", _reference_size(parent, fixed_reference))
	control.set_meta("ui_layout_natural_size", _frame_size(control))

func _reference_size(parent: Control, fixed_reference: bool) -> Vector2:
	if parent == null:
		return Vector2.ZERO
	if fixed_reference and (not baseline_layout or responsive_layout):
		return parent.size
	return parent.get_meta("eu4_box", parent.size if fixed_reference else Vector2.ZERO)

static func _offsets(control: Control) -> Vector4:
	return Vector4(control.offset_left, control.offset_top, control.offset_right, control.offset_bottom)


## 同一父窗口内的一组控件按声明位置排布，展开浮层时整体让到其下沿。
## 空间不足时随正文一同被覆盖；关闭或切换分辨率后从当前布局基线重新计算。
static func fit_group_below_overlay(group: Array[Control], overlay: Control, background: Control) -> void:
	if group.is_empty() or overlay == null or background == null:
		return
	var parent := group[0].get_parent() as Control
	var to_local := parent.get_global_transform().affine_inverse()
	var cover := (to_local * overlay.get_global_transform()) * Rect2(Vector2.ZERO, overlay.size)
	var bounds := (to_local * background.get_global_transform()) * Rect2(Vector2.ZERO, background.size)
	var area := Rect2()
	for control in group:
		var base: Vector4 = control.get_meta("ui_layout_offsets")
		control.position.y += base.y - control.offset_top
		var rect := control.get_rect()
		if control is RichTextLabel:
			rect.size.y = minf(rect.size.y, control.get_content_height())
		area = area.merge(rect) if area.has_area() else rect
	var shift := cover.end.y - area.position.y if overlay.is_visible_in_tree() and cover.intersects(area) else 0.0
	for control in group:
		control.visible = shift <= 0.0 or area.end.y + shift <= bounds.end.y
		control.position.y += shift

func _configure_range(control: Range, extensions: Array) -> void:
	var values := _property_map(extensions)
	control.min_value = _number(values.get("min", control.min_value))
	control.max_value = _number(values.get("max", control.max_value))
	control.step = _number(values.get("step", control.step))
	control.set_value_no_signal(_number(values.get("value", control.min_value)))

func _apply_flow_size(control: Control, mode: Dictionary, parent: Control) -> void:
	var minimum: Vector2 = mode.get("min_size") if mode.get("min_size") != null else Vector2.ZERO
	if control is TextureRect:
		minimum = minimum.max(_frame_size(control))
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
