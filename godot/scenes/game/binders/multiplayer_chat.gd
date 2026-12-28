# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

var panel: Control
var inbox: Control
var edit: LineEdit
var view: UiView
var prefix := ""
var unread: Control
var flags := UiFlagCache.new(GameSession.assets)
var _fallback_log: RichTextLabel
var _fallback_users: Label
var _log_slot: String
var _line_template: String
var _text_slot: String


static func text(key: String) -> String:
	return GameSession.session.lobby_text(key)


static func plain(label: Control, value: String) -> void:
	if label is RichTextLabel:
		label.bbcode_enabled = false
	label.set("text", value)


static func button(parent: Node, key: String, action: Callable) -> Button:
	var control := Button.new()
	parent.add_child(control)
	control.text = text(key)
	control.pressed.connect(action)
	return control


static func fallback(parent: Control) -> VBoxContainer:
	var card := PanelContainer.new()
	parent.add_child(card)
	var box := VBoxContainer.new()
	card.add_child(box)
	card.set_anchors_and_offsets_preset(Control.PRESET_CENTER)
	card.grow_horizontal = Control.GROW_DIRECTION_BOTH
	card.grow_vertical = Control.GROW_DIRECTION_BOTH
	return box


func setup(hud: Control) -> void:
	var runtime: UiRuntime = hud.window("chat.gui", "chat_window")
	if runtime:
		panel = runtime.focus
		view = runtime.view
		setup_log("chat_input", "chat", "chat_item", "text")
		# EU4 starts typing at the top of the tall chat edit box. Leave its
		# declared hit area intact, including when it extends below the screen.
		var style := StyleBoxEmpty.new()
		var font := edit.get_theme_font("font")
		var height := font.get_height(edit.get_theme_font_size("font_size"))
		style.content_margin_bottom = maxf(0, edit.size.y - height)
		edit.add_theme_stylebox_override("normal", style)
		edit.add_theme_stylebox_override("focus", style)
		view.bind_button("close", close)
		var channel := view.mount_template("channel_window", "channels")
		if channel:
			var row := UiView.new(channel)
			row.set_visible("close", false)
			row.set_text("name", text("AUG_MP_ALL"))
			row.bind_button("select", focus_input)
	else:
		var box := fallback(hud)
		panel = box.get_parent()
		_fallback_users = Label.new()
		box.add_child(_fallback_users)
		fallback_log(box)
		button(box, "CLOSE", close)
	var mailbox: UiRuntime = hud.window("chat.gui", "chat_inbox_window")
	if mailbox:
		inbox = mailbox.focus
		mailbox.view.set_visible("own_chat_indicator", false)
		mailbox.view.bind_button("open", open)
		unread = mailbox.view.get_control("global_chat_indicator")
	else:
		var strip := HBoxContainer.new()
		hud.add_child(strip)
		strip.set_anchors_and_offsets_preset(Control.PRESET_BOTTOM_LEFT)
		strip.grow_vertical = Control.GROW_DIRECTION_BEGIN
		inbox = strip
		button(strip, "AUG_MP_CHAT", open)
		unread = button(strip, "AUG_MP_UNREAD", open)
	unread.hide()
	close()


func setup_log(input: String, slot: String, template: String, label: String) -> void:
	if ProjectSettings.get_setting("gui/theme/large_fonts", AppSettings.gui_scale > 1.0) and view.has_control("largefonts_" + input):
		prefix = "largefonts_"
	for key in [input, "largefonts_" + input, "speech_enabled_" + input, "speech_enabled_largefonts_" + input, "mic_button"]:
		if view.has_control(key):
			view.set_visible(key, key == prefix + input)
	edit = view.get_control(prefix + input)
	edit.text_submitted.connect(send)
	_log_slot = slot
	_line_template = prefix + template
	_text_slot = label


func fallback_log(box: VBoxContainer) -> void:
	_fallback_log = RichTextLabel.new()
	_fallback_log.custom_minimum_size = Vector2(340, 150)
	_fallback_log.scroll_following = true
	box.add_child(_fallback_log)
	edit = LineEdit.new()
	box.add_child(edit)
	edit.text_submitted.connect(send)


func send(message: String) -> void:
	if GameSession.multiplayer_action("chat", message):
		edit.clear()
	focus_input.call_deferred()


func open() -> void:
	if inbox:
		inbox.hide()
		unread.hide()
	UiRuntime.set_window_shown(panel, true)
	refresh_log()
	focus_input()


func focus_input() -> void:
	if panel.is_visible_in_tree():
		edit.grab_focus()
		edit.edit()


func close() -> void:
	edit.release_focus()
	UiRuntime.set_window_shown(panel, false)
	if inbox:
		inbox.show()


func refresh_log() -> void:
	if not panel.visible:
		return
	var lines := GameSession.lobby_chat
	if view:
		var scroll := view.get_control(_log_slot) as ScrollContainer
		var follow := func() -> void: _scroll_latest.call_deferred(scroll)
		view.bind_keyed_list(_log_slot, _line_template, lines, "chat_id", _line, null, follow)
	else:
		_fallback_log.clear()
		for line: Dictionary in lines:
			_fallback_log.add_text(line.nick + ": " + line.text + "\n")


func _scroll_latest(scroll: ScrollContainer) -> void:
	if is_instance_valid(scroll):
		scroll.scroll_vertical = ceili(scroll.get_v_scroll_bar().max_value)


func _line(node: Control, line: Dictionary) -> void:
	var row := UiView.new(node)
	var message: String = line.nick + ": " + line.text
	var label := row.get_control(_text_slot)
	plain(label, message)
	label.tooltip_text = message
	label.mouse_filter = Control.MOUSE_FILTER_PASS
	row.set_visible("highlight", false)
	row.set_visible("select", false)


func roster(members: Array) -> void:
	if view:
		view.bind_keyed_list("users", prefix + "user_item", members, "peer", _user)
		# Shields and names can start left of the declared users column.
		var users := view.get_control("users") as ScrollContainer
		var template := view.runtime.top_level_template(prefix + "user_item")
		var row := UiView.new(template)
		var left := minf(row.get_control("country_icon").position.x, row.get_control("name").position.x)
		if left < 0:
			RenderingServer.canvas_item_set_custom_rect(users.get_canvas_item(), true,
				Rect2(left, 0, users.size.x - left, users.size.y))
	else:
		_fallback_users.text = ", ".join(members.map(func(m: Dictionary): return m.nick))


func _user(node: Control, member: Dictionary) -> void:
	var row := UiView.new(node)
	plain(row.get_control("name"), member.nick)
	row.set_visible("whisper", false)
	row.set_visible("kick", false)
	var icon := row.get_control("country_icon") as BaseButton
	icon.visible = member.country != null
	if icon.visible:
		var flag := flags.bind_button(icon, GameSession.game_directory, member.country, icon.get_meta("eu4_sprite"))
		UiFlagCache.fit_host(icon, flag)
