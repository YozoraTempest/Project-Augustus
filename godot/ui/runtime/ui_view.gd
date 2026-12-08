# SPDX-License-Identifier: GPL-3.0-only
class_name UiView
extends RefCounted

var root: Control
var diagnostics: UiDiagnostics
var runtime: UiRuntime

func _init(view_root: Control = null, view_diagnostics: UiDiagnostics = null, host_runtime: UiRuntime = null) -> void:
	root = view_root
	runtime = host_runtime if host_runtime != null else view_root as UiRuntime
	diagnostics = view_diagnostics if view_diagnostics != null else UiDiagnostics.new()

func has_control(name: String) -> bool:
	return get_control(name) != null

func get_control(name: String) -> Control:
	return get_control_in(root, name)

func get_control_in(within: Control, name: String) -> Control:
	if within == null or name.is_empty():
		return null
	return _find(within, name)

func set_text(name: String, text: String, color: Color = Color.TRANSPARENT) -> void:
	var control := _require(name)
	if control == null:
		return
	if control is Label:
		(control as Label).text = text
	elif control is RichTextLabel:
		(control as RichTextLabel).text = text
	elif control is LineEdit:
		(control as LineEdit).text = text
	else:
		diagnostics.skipped_binding(name)
		return
	if color != Color.TRANSPARENT:
		control.add_theme_color_override("font_color", color)
		control.add_theme_color_override("default_color", color)

func set_tooltip(name: String, text: String) -> void:
	var control := _require(name)
	if control != null:
		control.tooltip_text = text

func set_visible(name: String, visible: bool) -> void:
	var control := _require(name)
	if control != null:
		control.visible = visible

func set_disabled(name: String, disabled: bool) -> void:
	var control := _require(name)
	if control is BaseButton:
		(control as BaseButton).disabled = disabled
	elif control is LineEdit:
		(control as LineEdit).editable = not disabled
	elif control != null:
		diagnostics.skipped_binding(name)

func set_sprite_frame(name: String, frame: int) -> void:
	var control := _require(name)
	if control == null:
		return
	var sheet: Texture2D = control.get_meta("eu4_sprite_sheet", null)
	var frames := maxi(int(control.get_meta("eu4_sprite_frames", 1)), 1)
	if sheet == null or not (control is TextureRect or control is Button):
		diagnostics.skipped_binding(name)
		return
	var index := clampi(frame, 1, frames) - 1
	var width := float(sheet.get_width()) / float(frames)
	var region := AtlasTexture.new()
	region.atlas = sheet
	region.region = Rect2(index * width, 0, width, sheet.get_height())
	if control is TextureRect:
		(control as TextureRect).texture = region
	else:
		var style := StyleBoxTexture.new()
		style.texture = region
		for state in ["normal", "hover", "pressed", "disabled", "focus"]:
			(control as Button).add_theme_stylebox_override(state, style)

func bind_button(name: String, callback: Callable) -> void:
	var control := _require(name)
	if control is BaseButton and callback.is_valid():
		(control as BaseButton).pressed.connect(callback)
	elif control != null:
		diagnostics.skipped_binding(name)

func bind_checkbox(name: String, callback: Callable) -> void:
	var control := _require(name)
	if control is BaseButton and callback.is_valid():
		(control as BaseButton).toggled.connect(callback)
	elif control != null:
		diagnostics.skipped_binding(name)

func bind_list(name: String, template_name: String, items: Array, row_binder: Callable) -> void:
	var control := _require(name)
	if control == null:
		return
	var list := control as ScrollContainer
	if list == null:
		diagnostics.skipped_binding(name)
		return
	var item_host := list.get_node_or_null("Items") as Container
	if item_host == null:
		diagnostics.skipped_binding(name)
		return
	var template: Control = null
	for child in item_host.get_children():
		if str(child.get_meta("eu4_name", "")) == template_name:
			template = child as Control
			break
	if template == null and runtime != null:
		template = runtime.top_level_template(template_name)
	for child in item_host.get_children():
		item_host.remove_child(child)
		child.queue_free()
	for item in items:
		var row := template.duplicate(0) as Control if template != null else null
		if row == null:
			row = Button.new()
		item_host.add_child(row)
		row.show()
		if row_binder.is_valid():
			row_binder.call(row, item)

func bind_overlapping(name: String, items: Array, item_binder: Callable) -> void:
	var control := _require(name)
	if control == null:
		return
	var host := control as Container
	if host == null:
		diagnostics.skipped_binding(name)
		return
	for child in host.get_children():
		child.queue_free()
	for item in items:
		var icon := TextureRect.new()
		icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		host.add_child(icon)
		if item_binder.is_valid():
			item_binder.call(icon, item)

func _require(name: String) -> Control:
	var control := get_control(name)
	if control == null:
		diagnostics.missing_control(name)
	return control

func _find(node: Node, name: String) -> Control:
	if str(node.get_meta("eu4_name", "")) == name and node is Control:
		return node as Control
	for child in node.get_children():
		var found := _find(child, name)
		if found != null:
			return found
	return null

func instance_template(template_name: String, parent: Node) -> Control:
	return runtime.instance_template(template_name, parent) if runtime != null else null

func set_button_text(name: String, text: String) -> void:
	var control := _require(name)
	if control == null:
		return
	if control is BaseButton:
		(control as BaseButton).text = text
	else:
		diagnostics.skipped_binding(name)
