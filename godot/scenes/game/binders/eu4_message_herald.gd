# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const SOURCE := "interface/eu3dialog.gui"
const TEMPLATE := "DefaultPopup"


## 按原版消息模板绘制某一条已提交事件；素材不齐时交给通用公告。
static func open(host: Node, directory: String, flags: UiFlagCache, message: Dictionary,
		content: Dictionary, settings_requested: Callable) -> Window:
	var loaded := GameSession.assets.load_ui_document(directory, SOURCE)
	if not loaded.ok or not loaded.document.templates.has(TEMPLATE):
		return null
	var document: Dictionary = loaded.document.duplicate()
	document.coordinate_space = "baseline_1080"
	var popup := Window.new()
	popup.name = TEMPLATE
	popup.hide()
	popup.process_mode = Node.PROCESS_MODE_ALWAYS
	popup.transient = true
	popup.borderless = true
	popup.unresizable = true
	popup.transparent_bg = true
	popup.transparent = true
	var runtime := UiRuntime.new()
	runtime.responsive = true
	popup.add_child(runtime)
	host.add_child(popup)
	var cache := GameSession.ui_font_cache
	cache.use_directory(directory)
	runtime.open_spec(document, cache, TEMPLATE)
	runtime.show_window(TEMPLATE)
	var view := runtime.view
	var background := view.get_control("Background") as Button
	var ok := view.get_control("CenterOK") as Button
	var band := view.get_control("message_band") as TextureRect
	if not _has_art(background) or not _has_art(ok) or band == null or band.texture == null:
		popup.free()
		return null
	for name in ["DeclineButton", "AgreeButton", "header_decoration", "footer_decoration"]:
		view.set_visible(name, false)
	var settings := view.get_control("Settings") as Button
	if _has_art(settings):
		# DefaultPopup 的 Settings 坐标是从右下角量入的边距。
		var inset := settings.get_begin()
		var art_size := settings.size
		settings.set_anchors_preset(Control.PRESET_BOTTOM_RIGHT)
		settings.set_begin(-inset)
		settings.set_end(-inset + art_size)
		settings.tooltip_text = _loc("MENU_BAR_MESSAGE_SETTINGS")
		view.bind_button("Settings", func() -> void:
			popup.hide()
			settings_requested.call())
	elif settings != null:
		settings.hide()
	_bind_lines(runtime, message, content)
	for entry in [["LeftShield", message.actor, message.actor_name],
			["RightShield", message.target, message.target_name]]:
		var shield := view.get_control(entry[0]) as TextureRect
		if shield != null:
			shield.texture = flags.get_flag(directory, entry[1], shield.get_meta("eu4_sprite")) if not entry[1].is_empty() else null
			shield.visible = shield.texture != null
			UiFlagCache.fit_host(shield, shield.texture)
			shield.tooltip_text = entry[2]
			shield.mouse_filter = Control.MOUSE_FILTER_PASS
	view.bind_button("CenterOK", popup.hide)
	popup.close_requested.connect(popup.hide)
	popup.visibility_changed.connect(func() -> void:
		if not popup.visible:
			popup.queue_free())
	var shortcut := OS.find_keycode_from_string(ok.get_meta("eu4_shortcut", ""))
	popup.window_input.connect(func(event: InputEvent) -> void:
		if not event.is_pressed() or event.is_echo():
			return
		if event.is_action_pressed("ui_cancel"):
			popup.set_input_as_handled()
			popup.hide()
		elif event is InputEventKey and (event.is_action_pressed("ui_accept") or event.keycode == shortcut):
			popup.set_input_as_handled()
			ok.pressed.emit())
	var screen := host.get_viewport().get_visible_rect().size
	var extent := Rect2(Vector2.ZERO, runtime.focus.size)
	for child: Control in runtime.focus.get_children():
		if child.visible:
			extent = extent.merge(Rect2(child.position, child.size * child.scale))
	var factor := minf(AppSettings.gui_scale, minf(screen.x / extent.size.x, screen.y / extent.size.y))
	runtime.fit_window(screen, factor)
	var origin := ((runtime.focus.position + extent.position) * factor).round()
	runtime.position = -origin
	popup.popup(Rect2i(Vector2i(origin), Vector2i((extent.size * factor).ceil())))
	ok.grab_focus()
	return popup


static func _bind_lines(runtime: UiRuntime, message: Dictionary, content: Dictionary) -> void:
	var view := runtime.view
	var event: Dictionary = message.event
	var actor: String = content.get("actor_name", message.actor_name)
	var target: String = content.get("target_name", message.target_name)
	var title: String = content.title
	var prefix := ""
	var monarch_title: String = message.get("monarch_title", "")
	var possessive := _loc("MY")
	if not monarch_title.is_empty() and not possessive.is_empty():
		monarch_title = "%s %s" % [possessive, monarch_title]
	var substitutions := {"ACTOR": actor, "RECIPIENT": target,
		"AGRESSOR": actor, "DEFENDER": target, "MONARCHTITLE": monarch_title}
	match event.type:
		"war_joined":
			if event.get("role") == "ally" and not target.is_empty():
				prefix = "ENEMYMILALLHONOUR"
				substitutions.ACTOR = target
				substitutions.RECIPIENT = actor
				substitutions.TARGETLIST = content.get("opposing_leader_name", message.opposing_leader_name)
		"war_declared":
			prefix = "DECLWAROTHER"
			substitutions.CASUS = ""
		"alliance_formed":
			prefix = "MILLALLINVACCEPTOTHER"
		"military_access_granted":
			prefix = "ACCMILOTHER"
	var header := _format(_loc(prefix + "_HEADER"), substitutions) if not prefix.is_empty() else ""
	view.set_text("Header", header if not header.is_empty() else title)
	var line_gap := runtime.position_marker("popup_textline_dist_two", null, Vector2.ZERO).y \
			+ runtime.position_marker("popup_textline_dist", null, Vector2.ZERO).y
	for index in range(1, 7):
		var slot := "Line%d" % index
		var control := view.get_control(slot)
		if control == null:
			continue
		if index > 1:
			control.position.y += line_gap
		var line := _loc("%s_%d" % [prefix, index]) if not prefix.is_empty() else ""
		view.set_text(slot, _format(line, substitutions))
	var button_text := _loc(prefix + "_BTN1")
	if not button_text.is_empty():
		view.set_button_text("CenterOK", button_text)
	if header.is_empty():
		view.set_text("Line1", actor)
		var body := view.get_control("Line3") as RichTextLabel
		var last := view.get_control("Line6")
		if body != null and last != null:
			body.size = Vector2(body.size.x, last.get_end().y - body.position.y)
			body.scroll_active = true
			body.mouse_filter = Control.MOUSE_FILTER_PASS
			view.set_text("Line3", content.detail)


static func _format(source: String, arguments: Dictionary) -> String:
	if arguments.get("MONARCHTITLE", "").is_empty():
		source = source.replace("$MONARCHTITLE$,", "").replace("$MONARCHTITLE$", "")
	for key: String in arguments:
		source = source.replace("$%s$" % key, arguments[key])
	return source.strip_edges()


static func _has_art(button: Button) -> bool:
	return button != null and button.get_theme_stylebox("normal") is StyleBoxTexture


static func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)
