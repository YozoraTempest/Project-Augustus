# SPDX-License-Identifier: GPL-3.0-only
class_name UiRichText
extends RefCounted

static func escape_bbcode(text: String) -> String:
	return text.replace("[", "[lb]")

static func set_source(label: RichTextLabel, text: String, cache: UiFontCache, localise := false) -> void:
	if cache == null or cache.backend == null:
		label.remove_meta("ui_rich_segments")
		label.remove_meta("ui_concepts")
		label.mouse_filter = Control.MOUSE_FILTER_IGNORE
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
	var colors := 0
	var concepts := PackedStringArray()
	for segment: Dictionary in segments:
		match segment.kind:
			"plain":
				# add_text bypasses the BBCode parser, including inside a pushed tag.
				label.add_text(segment.text)
			"push_color":
				label.push_color(Color8(segment.r, segment.g, segment.b))
				colors += 1
			"pop_color":
				if colors > 0:
					label.pop()
					colors -= 1
			"icon":
				var frame := cache.inline_icon(segment.sprite, segment.frame) if cache != null else null
				if frame != null:
					var height: int = segment.height_px if segment.height_px != null else label.get_theme_font_size("normal_font_size")
					label.add_image(frame, 0, height, Color.WHITE, INLINE_ALIGNMENT_CENTER)
			"concept":
				concepts.append(segment.target_id)
				label.push_meta({"tooltip_id": segment.target_id})
				label.add_text(segment.label)
				label.pop()
	for index in colors:
		label.pop()
	# Wave 3 can connect RichTextLabel.meta_hover_started / meta_hover_ended directly.
	label.set_meta("ui_concepts", concepts)
	label.mouse_filter = Control.MOUSE_FILTER_PASS if not concepts.is_empty() and not label.has_meta("ui_pass_through") else Control.MOUSE_FILTER_IGNORE
	label.set_meta("ui_rich_segments", segments.duplicate(true))

static func restore_subtree(node: Node, cache: UiFontCache) -> void:
	# Godot's duplicate() copies exported properties, not a RichTextLabel's tag stack.
	if node is RichTextLabel and node.has_meta("ui_rich_segments"):
		render(node, node.get_meta("ui_rich_segments"), cache)
	for child in node.get_children():
		restore_subtree(child, cache)
