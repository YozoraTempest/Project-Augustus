# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const SOURCE := "interface/eu3dialog.gui"
const TEMPLATE := "DefaultPopup"
const DRAG := preload("res://ui/runtime/ui_window_drag.gd")
const CONFIRM := &"herald_confirm"
const CONFIRM_KEYS := &"herald_confirm_keys"


## 每条已提交事件使用独立的公告控件，与右侧列表共用游戏界面。
static func open(host: Control, directory: String, flags: UiFlagCache, message: Dictionary,
		content: Dictionary, settings_requested: Callable, stack_slot: int) -> Control:
	var runtime := _mount(host, directory)
	if runtime == null:
		return _fallback(host, message, content, settings_requested, stack_slot)
	var view := runtime.view
	var background := view.get_control("Background") as Button
	var ok := view.get_control("CenterOK") as Button
	var band := view.get_control("message_band") as TextureRect
	if not _has_art(background) or not _has_art(ok) or band == null or band.texture == null:
		runtime.free()
		return _fallback(host, message, content, settings_requested, stack_slot)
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
	elif settings != null:
		settings.hide()
		settings = null
	var body := _bind_lines(runtime, message, content)
	for entry in [["LeftShield", message.actor, message.actor_name],
			["RightShield", message.target, message.target_name]]:
		var shield := view.get_control(entry[0]) as TextureRect
		if shield != null:
			shield.texture = flags.get_flag(directory, entry[1], shield.get_meta("eu4_sprite")) if not entry[1].is_empty() else null
			shield.visible = shield.texture != null
			UiFlagCache.fit_host(shield, shield.texture)
			shield.tooltip_text = entry[2]
			shield.mouse_filter = Control.MOUSE_FILTER_PASS
	background.mouse_filter = Control.MOUSE_FILTER_IGNORE
	background.focus_mode = Control.FOCUS_NONE
	var extent := Rect2(Vector2.ZERO, runtime.focus.size)
	for child: Control in runtime.focus.get_children():
		if child.visible:
			extent = extent.merge(Rect2(child.position, child.size * child.scale))
	var fit := func() -> void:
		var screen := host.get_viewport_rect().size
		var factor := minf(AppSettings.gui_scale, minf(screen.x / extent.size.x, screen.y / extent.size.y))
		runtime.fit_window(screen, factor)
		var bounds := Rect2((runtime.focus.position + extent.position) * factor, extent.size * factor)
		runtime.position = _cascade_offset(bounds, screen, stack_slot, band.size.y * band.scale.y * factor)
	host.get_viewport().size_changed.connect(fit)
	AppSettings.gui_scale_changed.connect(fit)
	runtime.tree_exiting.connect(func() -> void:
		host.get_viewport().size_changed.disconnect(fit)
		AppSettings.gui_scale_changed.disconnect(fit))
	fit.call()
	_bind_input(runtime, runtime.focus, background, ok, settings, settings_requested, body)
	return runtime


static func _mount(host: Control, directory: String) -> UiRuntime:
	var loaded := GameSession.assets.load_ui_document(directory, SOURCE)
	if not loaded.ok or not loaded.document.templates.has(TEMPLATE):
		return null
	var document: Dictionary = loaded.document.duplicate()
	document.coordinate_space = "baseline_1080"
	var runtime := UiRuntime.new()
	runtime.name = TEMPLATE
	runtime.responsive = true
	host.add_child(runtime)
	var cache := GameSession.ui_font_cache
	cache.use_directory(directory)
	if not runtime.open_spec(document, cache, TEMPLATE):
		runtime.free()
		return null
	runtime.show_window(TEMPLATE)
	return runtime


static func _bind_input(popup: Control, target: Control, surface: Control, ok: Button,
		settings: Button, settings_requested: Callable, body: RichTextLabel) -> void:
	var activate := func() -> void:
		popup.move_to_front()
		ok.grab_focus()
	target.mouse_filter = Control.MOUSE_FILTER_STOP
	var activate_on_click := func(event: InputEvent) -> void:
		if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT and event.pressed:
			activate.call()
	target.gui_input.connect(activate_on_click)
	if body != null:
		body.gui_input.connect(activate_on_click)
	DRAG.attach(target, surface, activate)
	ok.pressed.connect(popup.hide)
	ok.focus_entered.connect(popup.move_to_front)
	if settings != null:
		settings.focus_entered.connect(popup.move_to_front)
		settings.pressed.connect(func() -> void:
			popup.hide()
			settings_requested.call())
	popup.set_meta(CONFIRM, ok)
	popup.set_meta(CONFIRM_KEYS, _confirm_keys(ok))
	ok.grab_focus()


static func _confirm_keys(button: Button) -> PackedInt32Array:
	var definition: Dictionary = button.get_meta("ui_declared_layout", {})
	if definition.is_empty():
		return PackedInt32Array([KEY_ENTER, KEY_KP_ENTER])
	var shortcuts := [str(button.get_meta("eu4_shortcut", ""))]
	for field: Dictionary in definition.get("extensions", []):
		if str(field.key).to_lower() == "extra_shortcut":
			shortcuts.append(str(field.value.get("value", "")))
	var keys := PackedInt32Array()
	for text: String in shortcuts:
		var key := KEY_ENTER if text.nocasecmp_to("RETURN") == 0 else OS.find_keycode_from_string(text)
		if key != KEY_NONE:
			keys.append(key)
		if key == KEY_ENTER:
			keys.append(KEY_KP_ENTER)
	return keys


static func _cascade_offset(bounds: Rect2, screen: Vector2, slot: int, band_height: float) -> Vector2:
	if slot == 0:
		return Vector2.ZERO
	var room := (screen - bounds.end).max(Vector2.ZERO)
	var travel := maxf(band_height, 1.0) * slot
	# 压缩剩余空间里的错位量，让后续窗口不会在屏幕边缘叠成同一位置。
	return room * travel / (room + Vector2.ONE * travel)


static func _fallback(host: Control, message: Dictionary, content: Dictionary,
		settings_requested: Callable, stack_slot: int) -> Control:
	var panel := PanelContainer.new()
	var column := VBoxContainer.new()
	var heading := Label.new()
	heading.text = content.title
	var detail := RichTextLabel.new()
	detail.custom_minimum_size = Vector2(360, 96)
	UiRichText.set_source(detail, "%s\n%s" % [message.date, content.detail], GameSession.ui_font_cache)
	var builder := UiBuilder.new()
	builder.assets = GameSession.ui_font_cache
	builder.enable_stock_text_scroll(detail)
	var buttons := HBoxContainer.new()
	buttons.alignment = BoxContainer.ALIGNMENT_END
	var settings := Button.new()
	settings.text = GameText.label("MENU_BAR_MESSAGE_SETTINGS")
	var ok := Button.new()
	ok.text = GameText.label("OK")
	host.add_child(panel)
	panel.add_child(column)
	column.add_child(heading)
	column.add_child(detail)
	column.add_child(buttons)
	buttons.add_child(settings)
	buttons.add_child(ok)
	panel.reset_size()
	var screen := host.get_viewport_rect().size
	panel.position = (screen - panel.size) * 0.5
	panel.position += _cascade_offset(panel.get_rect(), screen, stack_slot, heading.get_combined_minimum_size().y)
	panel.set_meta(DRAG.DECLARED, true)
	_bind_input(panel, panel, heading, ok, settings, settings_requested, detail)
	return panel


static func _bind_lines(runtime: UiRuntime, message: Dictionary, content: Dictionary) -> RichTextLabel:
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
			var builder := UiBuilder.new()
			builder.assets = runtime.font_cache
			builder.enable_stock_text_scroll(body)
			view.set_text("Line3", content.detail)
			return body
	return null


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
