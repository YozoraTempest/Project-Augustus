# SPDX-License-Identifier: GPL-3.0-only
extends CanvasLayer

var session_host: Node
var _panel := PanelContainer.new()
var _line_edit := LineEdit.new()
var _log := RichTextLabel.new()
var _badge := Label.new()
var _history: Array[String] = []
var _cursor := 0
var _draft := ""

func _ready() -> void:
	layer = 90
	add_child(_panel)
	_panel.position = Vector2(20, 72)
	_panel.custom_minimum_size = Vector2(540, 300)
	var column := VBoxContainer.new()
	_panel.add_child(column)
	_log.selection_enabled = true
	_log.scroll_following = true
	_log.size_flags_vertical = Control.SIZE_EXPAND_FILL
	column.add_child(_log)
	column.add_child(_line_edit)
	_line_edit.placeholder_text = "help"
	_line_edit.text_submitted.connect(_submit)
	_line_edit.gui_input.connect(_history_key)
	var buttons := HBoxContainer.new()
	column.add_child(buttons)
	for days: int in [1, 30, 365]:
		var button := Button.new()
		buttons.add_child(button)
		button.text = {1: "+1d", 30: "+30d", 365: "+1y"}[days]
		button.pressed.connect(_submit.bind("advance %d" % days))
	_panel.hide()
	add_child(_badge)
	_badge.name = "DebugBadge"
	_badge.text = "DEBUG"
	_badge.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_badge.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_badge.add_theme_color_override("font_color", Color("ffad60"))
	_badge.add_theme_color_override("font_shadow_color", Color.BLACK)
	_badge.add_theme_constant_override("shadow_offset_x", 2)
	_badge.add_theme_constant_override("shadow_offset_y", 2)
	_badge.set_anchors_and_offsets_preset(Control.PRESET_TOP_RIGHT)
	_badge.offset_left = -104
	_badge.offset_right = -20
	_badge.offset_top = 12
	update_badge()
	var hover := preload("res://scenes/debug/debug_hover.gd").new()
	hover.session_host = session_host
	add_child(hover)

func update_badge() -> void:
	_badge.visible = session_host.session.is_debug_tainted()

func _input(event: InputEvent) -> void:
	if not session_host.session.is_debug_enabled() or not event is InputEventKey or not event.pressed or event.echo:
		return
	if event.keycode == KEY_F10 or event.physical_keycode == KEY_QUOTELEFT:
		_panel.visible = not _panel.visible
		if _panel.visible:
			_line_edit.grab_focus()
		get_viewport().set_input_as_handled()

func _history_key(event: InputEvent) -> void:
	if not event is InputEventKey or not event.pressed or event.keycode not in [KEY_UP, KEY_DOWN] or _history.is_empty():
		return
	if _cursor == _history.size():
		_draft = _line_edit.text
	_cursor = clampi(_cursor + (-1 if event.keycode == KEY_UP else 1), 0, _history.size())
	_line_edit.text = _draft if _cursor == _history.size() else _history[_cursor]
	_line_edit.caret_column = _line_edit.text.length()
	_line_edit.accept_event()

func _submit(line: String) -> void:
	line = line.strip_edges()
	if line.is_empty():
		return
	_history.append(line)
	if _history.size() > 100:
		_history.pop_front()
	_cursor = _history.size()
	_draft = ""
	_line_edit.clear()
	if _log.get_paragraph_count() > 200:
		_log.clear()
	_log.add_text("> %s\n" % line)
	var reply: Dictionary = session_host.exec_debug_line(line)
	if reply.ok:
		_log.add_text(JSON.stringify(reply.data.outcome, "  ") + "\n")
	else:
		_log.push_color(Color("ff806f"))
		_log.add_text("%s · %s\n" % [reply.error_code, reply.message])
		_log.pop()
