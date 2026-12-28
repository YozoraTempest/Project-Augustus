# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

## 用原版通用弹窗显示标题和正文。缺少原版布局时返回 null，由调用方保留原生弹窗。
static func open(host: Node, title: String, message: String, on_confirm: Callable = Callable(), on_close: Callable = Callable()) -> Window:
	return _open(host, title, message, on_confirm, on_close, true)


## 公告与右侧消息栏可以同时操作，不占用确认框的独占输入。
static func open_announcement(host: Node, title: String, message: String) -> Window:
	return _open(host, title, message, Callable(), Callable(), false)


static func _open(host: Node, title: String, message: String, on_confirm: Callable, on_close: Callable, exclusive: bool) -> Window:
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
	popup.exclusive = exclusive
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
	var agree := view.get_control("AgreeButton") as Button
	var decline := runtime.find_named("DeclineButton") as Button
	var description := view.get_control("Description") as RichTextLabel
	var background := runtime.find_named("Background") as Button
	if not _has_art(background) or not _has_art(agree) or (on_confirm.is_valid() and not _has_art(decline)) \
			or not view.has_control("Title") or description == null or runtime.focus.size.x <= 0 or runtime.focus.size.y <= 0:
		popup.free()
		return null
	view.set_text("Title", title)
	view.set_text("Description", message)
	var builder := UiBuilder.new()
	builder.assets = cache
	builder.enable_stock_text_scroll(description)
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
		if not popup.visible:
			return
		popup.hide()
		if on_confirm.is_valid():
			on_confirm.call())
	var keys := button_shortcuts(definition, agree, decline)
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


## 显示命令错误；缺少原版布局或图像时沿用原生提示。
static func open_notice(host: Node, title: String, message: String) -> void:
	if open(host, title, message) != null:
		return
	var dialog := AcceptDialog.new()
	dialog.dialog_text = message
	host.add_child(dialog)
	dialog.confirmed.connect(dialog.queue_free)
	dialog.canceled.connect(dialog.queue_free)
	dialog.popup_centered()


## 将原版确认和取消按钮的主键、副键映射到实际按钮。
static func button_shortcuts(definition: Dictionary, agree: BaseButton, decline: BaseButton) -> Dictionary:
	var keys := {}
	for child: Dictionary in definition.children:
		if child.name not in ["AgreeButton", "DeclineButton"]:
			continue
		var target := agree if child.name == "AgreeButton" else decline
		if target == null:
			continue
		_shortcut(keys, str(child.interaction.shortcut), target)
		for field: Dictionary in child.extensions:
			if str(field.key).to_lower() == "extra_shortcut":
				_shortcut(keys, str(field.value.get("value", "")), target)
	return keys


static func _has_art(button: Button) -> bool:
	return button != null and button.get_theme_stylebox("normal") is StyleBoxTexture


static func _shortcut(keys: Dictionary, text: String, button: BaseButton) -> void:
	var key := KEY_ENTER if text.to_upper() == "RETURN" else OS.find_keycode_from_string(text)
	if key != KEY_NONE:
		keys[key] = button
		if key == KEY_ENTER:
			keys[KEY_KP_ENTER] = button
