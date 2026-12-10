# SPDX-License-Identifier: GPL-3.0-only
extends CanvasLayer

const CHANNEL := "debug_console"
const BINDINGS := {
	"console_panel": {"visible": "console.open"},
	"DebugBadge": {"visible": "console.tainted", "color_token": {"value": Color("ffad60")}},
	"pause": {"button_text": {"path": "console.paused", "if_true": "Resume", "if_false": "Pause"}},
}
const ACTIONS := {
	"command": {"aliases": ["console_edit"], "on_commit": {"command": "submit", "arg_key": "line", "feedback_channel": CHANNEL}},
	"step_day": {"on_click": {"command": "submit", "args": {"line": "advance 1"}, "feedback_channel": CHANNEL}},
	"step_month": {"on_click": {"command": "submit", "args": {"line": "advance 30"}, "feedback_channel": CHANNEL}},
	"step_year": {"on_click": {"command": "submit", "args": {"line": "advance 365"}, "feedback_channel": CHANNEL}},
	"pause": {"on_click": {"command": "pause"}},
	"dump_ui": {"on_click": {"command": "dump_ui"}},
}

var session_host: Node
var runtime: UiRuntime
var _context: UiDataContext
var _line_edit: LineEdit
var _log: RichTextLabel
var _stock: UiRuntime
var _history: Array[String] = []
var _cursor := 0
var _draft := ""
var _feedback_id: int

func _ready() -> void:
	layer = 90
	runtime = UiRuntime.new()
	runtime.name = "DebugConsolePanel"
	add_child(runtime)
	_mount_stock()
	runtime.open_spec(_document(_stock != null))
	var panel := runtime.view.get_control("console_panel")
	panel.set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT)
	panel.position = Vector2(20, 72)
	panel.size = Vector2(540, 300)
	panel.mouse_filter = Control.MOUSE_FILTER_STOP
	if _stock != null:
		var place_toolbar := func() -> void:
			var rect := _stock.focus.get_global_rect()
			panel.size = Vector2(rect.size.x, 0)
			panel.position = rect.position - Vector2(0, panel.size.y)
		place_toolbar.call()
		_stock.focus.item_rect_changed.connect(place_toolbar)
		AppSettings.gui_scale_changed.connect(place_toolbar)
		panel.visibility_changed.connect(func() -> void: _stock.visible = panel.visible)
	var badge := runtime.view.get_control("DebugBadge")
	badge.set_anchors_and_offsets_preset(Control.PRESET_TOP_RIGHT)
	badge.offset_left = -104
	badge.offset_right = -20
	badge.offset_top = 12
	if _stock == null:
		_line_edit = runtime.view.get_control("command") as LineEdit
		_log = runtime.view.get_control("output") as RichTextLabel
	_line_edit.placeholder_text = "help"
	_line_edit.gui_input.connect(_command_key)
	_log.fit_content = _stock != null
	_log.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_log.selection_enabled = true
	_log.scroll_following = true
	_log.mouse_filter = Control.MOUSE_FILTER_STOP
	_log.meta_clicked.connect(_expand_output)
	_context = session_host.ui_root_context.create_child(CHANNEL)
	_context.apply_patch("console", {"open": false})
	runtime.bind_sheet({"BINDINGS": BINDINGS, "ACTIONS": ACTIONS}, _context, _dispatch, session_host.ui_feedback_bus)
	_feedback_id = session_host.ui_feedback_bus.register_consumer(CHANNEL, _show_error)
	session_host.clock_changed.connect(_update_pause)
	_update_pause()
	update_badge()
	var hover := preload("res://scenes/debug/debug_hover.gd").new()
	hover.name = "DebugHover"
	hover.session_host = session_host
	add_child(hover)

func _exit_tree() -> void:
	session_host.ui_feedback_bus.unregister_consumer(CHANNEL, _feedback_id)

func _mount_stock() -> void:
	var directory := GameSession.game_directory
	if directory.is_empty() or GameSession.assets == null:
		return
	var loaded := GameSession.assets.load_ui_document(directory, "interface/core.gui")
	if not loaded.ok or not loaded.document.templates.has("console_wnd") or not loaded.document.templates.has("console_entry_wnd"):
		return
	var definition: Dictionary = loaded.document.templates.console_wnd
	var spec: Dictionary = loaded.document.duplicate()
	spec.coordinate_space = "baseline_1080"
	spec.roots = [definition]
	var stock := UiRuntime.new()
	stock.responsive = true
	runtime.add_child(stock)
	GameSession.ui_font_cache.use_directory(directory)
	stock.open_spec(spec, GameSession.ui_font_cache)
	stock.show_window("console_wnd")
	var list := stock.find_named("console_list") as ScrollContainer
	var edit := stock.find_named("console_edit") as LineEdit
	if list == null or edit == null:
		stock.free()
		return
	var entry := stock.instance_template("console_entry_wnd", list.get_node("Items"))
	var output := stock.find_named("console_text", entry) as RichTextLabel
	if output == null:
		stock.free()
		return
	# 同一个输出文档保留跨行选取；行盒从原版条目模板取得。
	entry.custom_minimum_size = entry.size
	var line_height := entry.size.y
	output.resized.connect(func() -> void:
		entry.custom_minimum_size.y = maxf(output.get_rect().end.y, line_height)
		list.set_deferred("scroll_vertical", int(list.get_v_scroll_bar().max_value)))
	for item: Dictionary in definition.children:
		for field: Dictionary in item.extensions:
			var name := str(field.key).to_lower()
			var value := str(field.value.get("value", ""))
			if item.name == "console_list" and name == "background" and not value.is_empty():
				var style := StyleBoxTexture.new()
				style.texture = stock.font_cache.texture_for(value)
				list.add_theme_stylebox_override("panel", style)
			elif item.name == "console_edit" and name == "texturefile" and not value.is_empty():
				var style := StyleBoxTexture.new()
				style.texture = stock.font_cache.texture_from_path(directory.path_join(value.replace("\\", "/").replace("//", "/")))
				edit.add_theme_stylebox_override("normal", style)
			elif item.name == "console_edit" and name == "bordersize" and field.value.has("value") and field.value.value is Array:
				var inset := {}
				for axis: Dictionary in field.value.value:
					inset[str(axis.key)] = float(axis.value.get("value", "0"))
				var normal := edit.get_theme_stylebox("normal").duplicate() as StyleBox
				for side in [SIDE_LEFT, SIDE_RIGHT, SIDE_TOP, SIDE_BOTTOM]:
					normal.set_content_margin(side, inset.get("x" if side in [SIDE_LEFT, SIDE_RIGHT] else "y", 0.0))
				edit.add_theme_stylebox_override("normal", normal)
	_stock = stock
	list.mouse_filter = Control.MOUSE_FILTER_STOP
	_line_edit = edit
	_line_edit.clear()
	_log = output
	_stock.focus.mouse_filter = Control.MOUSE_FILTER_STOP
	var fit := func() -> void: _stock.fit_window(get_viewport().get_visible_rect().size, AppSettings.gui_scale)
	fit.call()
	get_viewport().size_changed.connect(fit)
	AppSettings.gui_scale_changed.connect(fit)
	_stock.hide()

static func _document(stock := false) -> Dictionary:
	var controls := [UiSpec.row("shortcuts", {"gap": 6}, [
		UiSpec.button("step_day", {"text": "+1d", "min_size": Vector2(48, 0)}),
		UiSpec.button("step_month", {"text": "+30d", "min_size": Vector2(56, 0)}),
		UiSpec.button("step_year", {"text": "+1y", "min_size": Vector2(48, 0)}),
		UiSpec.button("pause", {"min_size": Vector2(80, 0)}),
		UiSpec.button("dump_ui", {"text": "Dump UI Diagnostics", "min_size": Vector2(172, 0)}),
	])]
	if not stock:
		controls.append(UiSpec.text("output", {"grow": 1, "min_size": Vector2(0, 200)}))
		controls.append(UiSpec.edit_box("command"))
	return UiSpec.document("native://debug_console", [
		UiSpec.panel("console_panel", {"theme_token": "panel.card", "gap": 6, "padding": [8, 8, 8, 8]}, controls),
		UiSpec.text("DebugBadge", {"text": "DEBUG", "text_align": "right"}),
	])

func update_badge() -> void:
	_context.apply_patch("console", {"tainted": session_host.session.is_debug_tainted()})

func _update_pause() -> void:
	_context.apply_patch("console", {"paused": session_host.get_clock_state().get("paused", true)})

func _input(event: InputEvent) -> void:
	if not session_host.session.is_debug_enabled() or not event is InputEventKey or not event.pressed or event.echo:
		return
	if event.keycode == KEY_F10 or event.physical_keycode == KEY_QUOTELEFT:
		var opening: bool = not _context.resolve("console.open")
		_context.apply_patch("console", {"open": opening})
		if opening:
			_line_edit.grab_focus()
		get_viewport().set_input_as_handled()

func _command_key(event: InputEvent) -> void:
	if not event is InputEventKey or not event.pressed:
		return
	match event.keycode:
		KEY_TAB:
			if not event.shift_pressed:
				_complete_command()
				_line_edit.accept_event()
		KEY_UP, KEY_DOWN:
			if _history.is_empty():
				return
			if _cursor == _history.size():
				_draft = _line_edit.text
			_cursor = clampi(_cursor + (-1 if event.keycode == KEY_UP else 1), 0, _history.size())
			_set_input(_draft if _cursor == _history.size() else _history[_cursor])
			_line_edit.accept_event()

func _complete_command() -> void:
	var prefix := _line_edit.text.strip_edges(true, false).to_lower()
	if prefix.contains(" ") or prefix.contains("\t"):
		return
	var matches: PackedStringArray = session_host.session.complete_debug_command(prefix)
	if matches.size() == 1:
		_set_input(matches[0] + " ")
	elif not matches.is_empty():
		_log.add_text("  ".join(matches) + "\n")

func _set_input(value: String) -> void:
	_line_edit.text = value
	_line_edit.caret_column = value.length()

func _dispatch(action: String, args: Dictionary) -> Dictionary:
	if not session_host.session.is_debug_enabled():
		return {"ok": false, "code": "debug.disabled"}
	match action:
		"pause": session_host.toggle_pause()
		"dump_ui":
			_append_result(UiInspector.ui_list_panels(get_tree().current_scene))
		"submit":
			var line: String = args.line.strip_edges()
			if not line.is_empty():
				return await _submit(line)
	return {"ok": true}

func _submit(line: String) -> Dictionary:
	_history.append(line)
	if _history.size() > 100:
		_history.pop_front()
	_cursor = _history.size()
	_draft = ""
	_line_edit.clear()
	if _log.get_paragraph_count() > 200:
		_log.clear()
	_log.add_text("> %s\n" % line)
	var reply: Dictionary = await session_host.exec_debug_line(line)
	if not reply.ok:
		return {"ok": false, "code": reply.error_code, "message": reply.message}
	_append_result(reply.data.outcome)
	return {"ok": true}

func _append_result(value: Variant) -> void:
	var compact := JSON.stringify(value)
	if compact.length() <= 120:
		_log.add_text(compact + "\n")
		return
	_log.push_meta(JSON.stringify(value, "  "))
	_log.add_text(compact.left(116) + " …")
	_log.pop()
	_log.add_text("\n")

func _expand_output(value: Variant) -> void:
	_log.add_text(str(value) + "\n")

func _show_error(code: String, message: String) -> void:
	_log.push_color(Color("ff806f"))
	_log.add_text("%s · %s\n" % [code, message])
	_log.pop()
