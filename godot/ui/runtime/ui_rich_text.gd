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

## 固定高度的摘要只画完整行。按已排版的字符范围截取，颜色标记不占字符和宽度。
static func fit_summary(label: RichTextLabel, cache: UiFontCache) -> void:
	if label.get_content_height() <= label.size.y or not label.has_meta("ui_rich_segments"):
		return
	var last := label.get_line_count() - 1
	while last >= 0 and label.get_line_offset(last) + label.get_line_height(last) > label.size.y:
		last -= 1
	if last < 0:
		label.clear()
		return
	var span := label.get_line_range(last)
	var line := label.get_parsed_text().substr(span.x, span.y - span.x).strip_edges(false, true)
	var font := label.get_theme_font("normal_font")
	var face := label.get_theme_font_size("normal_font_size")
	var dots := " ..."
	var width := float(label.get_line_width(last))
	var budget := label.size.x - font.get_string_size(dots, HORIZONTAL_ALIGNMENT_LEFT, -1, face).x
	while width > budget and not line.is_empty():
		var cut := line.rfind(" ")
		var keep := cut if cut > 0 else line.length() - 1
		width -= font.get_string_size(line.substr(keep), HORIZONTAL_ALIGNMENT_LEFT, -1, face).x
		line = line.left(keep)
	var left := span.x + line.length()
	var short := []
	var colors := 0
	for chunk: Dictionary in label.get_meta("ui_rich_segments"):
		if left <= 0:
			break
		if chunk.kind in ["plain", "concept"]:
			var text: String = chunk.text if chunk.kind == "plain" else chunk.label
			short.append({"kind": "plain", "text": text.left(left)})
			left -= text.length()
		else:
			short.append(chunk)
			if chunk.kind == "icon":
				left -= 1
			elif chunk.kind == "push_color":
				colors += 1
			elif chunk.kind == "pop_color" and colors > 0:
				colors -= 1
	for index in colors:
		short.append({"kind": "pop_color"})
	short.append({"kind": "plain", "text": dots})
	render(label, short, cache)

static func _keep_tooltip_hover(label: RichTextLabel) -> void:
	if not (label.has_meta("ui_tooltip_ref") or label.has_meta("ui_text_tooltip") or label.has_meta("ui_stock_text_scroll")):
		label.mouse_filter = Control.MOUSE_FILTER_IGNORE

static func restore_subtree(node: Node, cache: UiFontCache) -> void:
	# Godot's duplicate() copies exported properties, not a RichTextLabel's tag stack.
	if node is RichTextLabel and node.has_meta("ui_rich_segments"):
		render(node, node.get_meta("ui_rich_segments"), cache)
	for child in node.get_children():
		restore_subtree(child, cache)
