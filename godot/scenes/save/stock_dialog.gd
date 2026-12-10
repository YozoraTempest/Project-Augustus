# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

## 用原版通用弹窗显示标题和正文。缺少原版布局时返回 null，由调用方保留原生弹窗。
static func open(host: Node, title: String, message: String, on_confirm: Callable = Callable(), on_close: Callable = Callable()) -> Window:
	var assets := GameSession.assets
	var directory := GameSession.game_directory if not GameSession.game_directory.is_empty() else AppSettings.eu4_directory
	if directory.is_empty() or assets == null:
		return null
	var loaded := assets.load_ui_document(directory, "interface/eu3dialog.gui")
	var template := "DefaultConfirm" if on_confirm.is_valid() else "DefaultInfoDialog"
	if not loaded.ok or not loaded.document.templates.has(template):
		return null
	var definition: Dictionary = loaded.document.templates[template]
	var spec: Dictionary = loaded.document.duplicate()
	spec.coordinate_space = "baseline_1080"
	spec.roots = [definition]
	var popup := Window.new()
	popup.name = template
	popup.hide()
	popup.process_mode = Node.PROCESS_MODE_ALWAYS
	popup.transient = true
	popup.exclusive = true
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
	runtime.open_spec(spec, cache)
	runtime.show_window(template)
	var view := runtime.view
	var agree := view.get_control("AgreeButton") as BaseButton
	var decline := runtime.find_named("DeclineButton") as BaseButton
	if agree == null or (on_confirm.is_valid() and decline == null):
		popup.free()
		return null
	view.set_text("Title", title)
	view.set_text("Description", message)
	var description := view.get_control("Description") as RichTextLabel
	description.scroll_active = true
	description.mouse_filter = Control.MOUSE_FILTER_PASS
	var background := runtime.find_named("Background") as Button
	if background != null:
		background.mouse_filter = Control.MOUSE_FILTER_IGNORE
		background.focus_mode = Control.FOCUS_NONE
	popup.visibility_changed.connect(func() -> void:
		if not popup.visible:
			if on_close.is_valid():
				on_close.call()
			popup.queue_free())
	popup.close_requested.connect(popup.hide)
	if decline != null:
		decline.pressed.connect(popup.hide)
	agree.pressed.connect(func() -> void:
		popup.hide()
		if on_confirm.is_valid():
			on_confirm.call())
	var keys := {}
	for child: Dictionary in definition.children:
		if child.name not in ["AgreeButton", "DeclineButton"]:
			continue
		var target := agree if child.name == "AgreeButton" else decline
		_shortcut(keys, str(child.interaction.shortcut), target)
		for field: Dictionary in child.extensions:
			if str(field.key).to_lower() == "extra_shortcut":
				_shortcut(keys, str(field.value.get("value", "")), target)
	popup.window_input.connect(func(event: InputEvent) -> void:
		if event is InputEventKey and event.pressed and not event.echo:
			var button: BaseButton = keys.get(event.keycode)
			if button != null:
				popup.set_input_as_handled()
				button.pressed.emit()
			elif event.is_action_pressed("ui_cancel"):
				popup.set_input_as_handled()
				popup.hide())
	var screen := host.get_viewport().get_visible_rect().size
	var bounds := runtime.focus.size
	var factor := minf(AppSettings.gui_scale, minf(screen.x / bounds.x, screen.y / bounds.y))
	runtime.fit_window(screen, factor)
	var origin := runtime.focus.position * factor
	runtime.position = -origin
	popup.popup(Rect2i(Vector2i(origin.round()), Vector2i((bounds * factor).ceil())))
	(decline if decline != null else agree).grab_focus()
	return popup


static func _shortcut(keys: Dictionary, text: String, button: BaseButton) -> void:
	var key := KEY_ENTER if text.to_upper() == "RETURN" else OS.find_keycode_from_string(text)
	if key != KEY_NONE:
		keys[key] = button
		if key == KEY_ENTER:
			keys[KEY_KP_ENTER] = button
