# SPDX-License-Identifier: GPL-3.0-only
class_name UiType
extends RefCounted

static func paint_stock_effect(control: Control, face: Font) -> void:
	var material: Material = face.get_meta("eu4_text_material", null) if face != null and face.has_meta("eu4_text_material") else null
	if control.has_meta("eu4_text_material") and control.material == control.get_meta("eu4_text_material"):
		control.material = null
	if material != null:
		control.material = material
	control.set_meta("eu4_text_material", material)

static func face_of(control: Control) -> Font:
	if control != null and control.has_meta("eu4_bitmap_font"):
		var font: Variant = control.get_meta("eu4_bitmap_font")
		if font is Font:
			return font
	return null

static func paint_label(label: Label, size: int) -> void:
	var face := face_of(label)
	if face == null:
		return
	label.add_theme_font_override("font", face)
	paint_stock_effect(label, face)
	label.add_theme_font_size_override("font_size", size)

static func paint_rich_text(label: RichTextLabel, size: int) -> void:
	var face := face_of(label)
	if face == null:
		return
	label.add_theme_font_override("normal_font", face)
	paint_stock_effect(label, face)
	label.add_theme_font_size_override("normal_font_size", size)

static func paint_button(button: Button, size: int, minimum: Vector2, margins: Vector4 = Vector4(8, 0, 8, 0)) -> void:
	var face := face_of(button)
	if face != null:
		button.add_theme_font_override("font", face)
		paint_stock_effect(button, face)
	button.add_theme_font_size_override("font_size", size)
	button.custom_minimum_size = minimum
	button.alignment = HORIZONTAL_ALIGNMENT_CENTER
