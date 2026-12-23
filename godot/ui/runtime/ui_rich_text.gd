# SPDX-License-Identifier: GPL-3.0-only
class_name UiRichText
extends RefCounted

static func escape_bbcode(text: String) -> String:
	return text.replace("[", "[lb]")

static func set_source(label: RichTextLabel, text: String, cache: UiFontCache, localise := false) -> void:
	if cache == null or cache.backend == null:
		label.remove_meta("ui_rich_segments")
		_keep_tooltip_hover(label)
		label.bbcode_enabled = true
		label.text = escape_bbcode(text)
		return
	var segments: Array[Dictionary] = []
	if localise:
		segments = cache.backend.localise_rich_text(text)
	if segments.is_empty():
		segments = cache.backend.compile_rich_text(text)
	render(label, segments, cache)

static func render(label: RichTextLabel, segments: Array, cache: UiFontCache = null) -> void:
	label.text = ""
	label.clear()
	var face := UiType.face_of(label)
	var palette: Dictionary = face.get_meta("eu4_text_colors", {}) if face != null else {}
	var colors := 0
	for segment: Dictionary in segments:
		match segment.kind:
			"plain":
				# add_text bypasses the BBCode parser, including inside a pushed tag.
				label.add_text(segment.text)
			"push_color":
				var fallback := Color8(segment.r, segment.g, segment.b)
				label.push_color(Color.from_string(palette.get(segment.get("code", ""), ""), fallback))
				colors += 1
			"pop_color":
				if colors > 0:
					label.pop()
					colors -= 1
			"icon":
				var frame := cache.inline_icon(segment.sprite, segment.frame) if cache != null else null
				if frame != null:
					if segment.height_px == null and label.get_meta("ui_inline_icons_native_top", false):
						label.add_image(frame, 0, 0, Color.WHITE, INLINE_ALIGNMENT_TOP)
					else:
						var height: int = segment.height_px if segment.height_px != null else label.get_theme_font_size("normal_font_size")
						label.add_image(frame, 0, height, Color.WHITE, INLINE_ALIGNMENT_CENTER)
				else:
					label.add_text(segment.get("source", ""))
			"concept":
				label.add_text(segment.label)
	for index in colors:
		label.pop()
	_keep_tooltip_hover(label)
	label.set_meta("ui_rich_segments", segments.duplicate(true))

static func _keep_tooltip_hover(label: RichTextLabel) -> void:
	if not (label.has_meta("ui_tooltip_ref") or label.has_meta("ui_text_tooltip") or label.has_meta("ui_stock_text_scroll")):
		label.mouse_filter = Control.MOUSE_FILTER_IGNORE

static func restore_subtree(node: Node, cache: UiFontCache) -> void:
	# Godot's duplicate() copies exported properties, not a RichTextLabel's tag stack.
	if node is RichTextLabel and node.has_meta("ui_rich_segments"):
		render(node, node.get_meta("ui_rich_segments"), cache)
	for child in node.get_children():
		restore_subtree(child, cache)
