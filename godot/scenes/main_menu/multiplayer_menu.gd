# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal entered
signal closed

const StockDialog := preload("res://scenes/save/stock_dialog.gd")
const RelayDialog := preload("res://scenes/main_menu/lobby_relay_dialog.gd")

var _page: Control
var _fallback: VBoxContainer
var _nick := ""
var _hosting := false
var _connecting := false
var _options := {}
var _player: LineEdit
var _address: LineEdit
var _room_name: LineEdit
var _password: LineEdit
var _status: Control
var _attempt := 0
var _relay: Control


func _ready() -> void:
	set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	_relay = RelayDialog.new()
	add_child(_relay)
	_relay.z_index = 100
	_relay.connect("accepted", _apply_relay_uri)
	set_process_unhandled_key_input(true)
	GameSession.room_updated.connect(_updated)
	_choose()


func _unhandled_key_input(event: InputEvent) -> void:
	if event is InputEventKey and event.pressed and not event.echo and event.keycode == KEY_F2:
		_open_relay()
		get_viewport().set_input_as_handled()


func _open_relay() -> void:
	if _address == null:
		_open(false)
	if _address == null or _relay == null:
		return
	_relay.call("popup", _hosting, _address.text)


func _apply_relay_uri(uri: String) -> void:
	if _address == null:
		_open(false)
	if _address != null:
		_address.text = uri


func _text(key: String) -> String:
	return GameSession.session.lobby_text(key)


func _reset() -> void:
	if _page != null:
		_page.hide()
		_page.queue_free()
	_page = Control.new()
	add_child(_page)
	_page.set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	_fallback = null


func _window(key: String, source := "interface/frontend.gui", frame: UiView = null) -> UiView:
	var ui := UiRuntime.new()
	ui.responsive = true
	_page.add_child(ui)
	if not ui.open(GameSession.game_directory, source, GameSession.assets, null, key):
		ui.hide()
		return null
	ui.show_window(key)
	ui.focus.mouse_filter = MOUSE_FILTER_IGNORE
	# 原版窗口底图已经画了输入框，只有自带 textureFile 的编辑框另绘皮肤。
	for edit: LineEdit in ui.focus.find_children("*", "LineEdit", true, false):
		UiBuilder.use_embedded_edit_background(edit)
	# fullscreen 的前端覆盖层与浏览器共享缩放，不能用随视口变化的覆盖层尺寸计算缩放。
	var bounds := frame.root if frame != null else ui.focus
	var fit := func() -> void:
		ui.fit_window(size, minf(AppSettings.gui_scale, minf(size.x / bounds.size.x, size.y / bounds.size.y)))
	resized.connect(fit)
	ui.tree_exiting.connect(func() -> void: resized.disconnect(fit))
	fit.call()
	return ui.view


func _control(view: UiView, key: String, type: String, label: String) -> Control:
	var item := view.get_control(key) if view != null else null
	if item != null:
		return item
	if _fallback == null:
		var center := CenterContainer.new()
		center.mouse_filter = MOUSE_FILTER_IGNORE
		_page.add_child(center)
		center.set_anchors_and_offsets_preset(PRESET_FULL_RECT)
		_fallback = VBoxContainer.new()
		center.add_child(_fallback)
	item = ClassDB.instantiate(type) as Control
	item.set_meta("eu4_name", key)
	if item is LineEdit:
		item.placeholder_text = _text(label)
		item.expand_to_text_length = true
	elif item is Button:
		item.text = _text(label)
	_fallback.add_child(item)
	return item


func _button(view: UiView, key: String, label: String, action: Callable) -> void:
	var button := _control(view, key, "Button", label) as Button
	button.text = _text(label)
	button.pressed.connect(action)


func _choose() -> void:
	_reset()
	var match_view := _window("matchmaking_window", "interface/matchmaking.gui")
	var servers: UiView
	if match_view != null:
		var panel := match_view.get_control("matchmaking_servers_window")
		if panel != null:
			servers = UiView.new(panel)
			for child in panel.get_children():
				# 筛选输入框的边框画在原版背景上，保留提示及列标题，禁用在线搜索。
				var key := str(child.get_meta("eu4_name", ""))
				if child is LineEdit:
					child.editable = false
				elif key.begins_with("sort_by_") or key == "filter_tags_search":
					child.disabled = true
				elif key not in ["host", "background", "no_servers"]:
					child.hide()
			servers.set_text("no_servers", _text("AUG_MP_DIRECT_HINT"))
		if match_view.has_control("close"):
			match_view.bind_button("close", closed.emit)
	_button(match_view, "back", "FE_BACK", closed.emit)
	var menu := _window("multiplayer_menu", "interface/frontend.gui", match_view) if match_view != null else null
	_player = _control(menu, "playername", "LineEdit", "FE_PLAYER") as LineEdit
	_player.text = _nick if not _nick.is_empty() else _text("FE_PLAYER")
	if menu != null:
		menu.set_text("version_label", _text("AUG_MP_VERSION"))
	_button(menu, "join_direct", "AUG_MP_DIRECT", _open.bind(false))
	_button(servers, "host", "FE_HOST", _open.bind(true))


func _open(hosting: bool) -> void:
	_nick = _player.text.strip_edges()
	_hosting = hosting
	_options = {}
	_form()


func _form() -> void:
	_reset()
	var view := _window("host_window" if _hosting else "connect_window")
	if _hosting:
		if view != null:
			for key in ["private_title", "private_checkbox"]:
				view.set_visible(key, false)
			view.set_text("desc_title", _text("AUG_MP_LISTEN"))
			# 直连不发布服务器标签，复用该输入槽确认玩家昵称。
			view.set_text("tags_title", _text("FE_PLAYER"))
			var player := view.get_control("tags") as LineEdit
			player.text = _nick
			player.text_changed.connect(func(value: String) -> void: _nick = value.strip_edges())
		_room_name = _control(view, "edit", "LineEdit", "AUG_MP_SERVER") as LineEdit
		_room_name.text = _options.get("name", _nick)
	elif view != null:
		view.set_text("edit_title", _text("AUG_MP_ADDRESS"))
		view.set_text("info_text", "%s: ip:port | relay://host:port[/CODE] | relays://host:port[/CODE]" % _text("AUG_MP_ADDRESS"))
	_address = _control(view, "desc" if _hosting else "edit", "LineEdit", "AUG_MP_ADDRESS") as LineEdit
	_address.text = _options.get("host", "0.0.0.0:47845") if _hosting else _options.get("join", "127.0.0.1:47845")
	_password = _control(view, "password", "LineEdit", "PASSWORD") as LineEdit
	_password.secret = true
	_password.text_submitted.connect(func(_value: String) -> void: _submit())
	_button(view, "ok_host_button" if _hosting else "ok_join_button", "HOST_BUTTON" if _hosting else "JOIN_BUTTON", _submit)
	_button(view, "back_button", "FE_CANCEL", _choose)


func _submit() -> void:
	if _connecting:
		return
	_options = {"nick": _nick, "interactive": true, "password": _password.text}
	_options["host" if _hosting else "join"] = _address.text.strip_edges()
	if _hosting:
		_options.name = _room_name.text.strip_edges()
	_reset()
	var view := _window("multiplayer_connect_menu")
	_status = _control(view, "info_desc", "Label", "")
	_button(view, "back", "FE_BACK", _cancel)
	_connecting = true
	_attempt += 1
	var ticket := _attempt
	_status.set("text", _text("LOADING_HISTORY"))
	while GameSession.scenario_pending():
		await get_tree().process_frame
		if ticket != _attempt:
			return
	_status.set("text", _text("CONNECTING"))
	var error := GameSession.open_room(_options)
	_options.erase("password")
	if not error.is_empty():
		_status.set("text", error)


func _cancel() -> void:
	_attempt += 1
	_connecting = false
	if GameSession.session.is_network_game():
		GameSession.clear_game()
	_form()


func _updated(batch: Dictionary) -> void:
	if not _connecting:
		return
	for event: Dictionary in batch.get("network_events", []):
		if event.get("code") == "rules_retry":
			_offer_rules_retry(event)
			return
		if event.get("terminal", false):
			_status.set("text", event.message)
			return
	if batch.has("room"):
		if not batch.room.members[str(batch.room.peer)].loaded:
			_status.set("text", _text("LOADING_HISTORY"))
			return
		_connecting = false
		GameSession.startup_country = ""
		entered.emit()


func _offer_rules_retry(event: Dictionary) -> void:
	var rules: Dictionary = event.rules
	var local: Dictionary = GameSession.session.lobby_rules(false)
	if not str(local.get("error", "")).is_empty():
		_status.set("text", local.error)
		return
	var missing := PackedStringArray()
	var installed := {}
	for pack: Dictionary in local.get("packs", []):
		installed[pack.id] = true
	for id: String in rules.dlcs:
		if not installed.has(id):
			missing.append(id)
	for id: String in rules.mods:
		if not local.get("mods", []).has(id):
			missing.append(id)
	var title := tr("Room rules")
	var lines := PackedStringArray([tr("Repair local files, then confirm to retry joining.")])
	if not missing.is_empty():
		lines.append(tr("Missing locally") + ": " + ", ".join(missing))
	lines.append(event.message)
	lines.append("DLC: " + ", ".join(rules.dlcs))
	lines.append("Mods: " + " → ".join(rules.mods))
	lines.append(tr("Scripts") + ": " + (tr("On") if rules.scripts else tr("Off")))
	var message := "\n".join(lines)
	_status.set("text", title)
	var ticket := _attempt
	var retry := func() -> void:
		if ticket != _attempt or not _connecting:
			return
		_attempt += 1
		_status.set("text", _text("CONNECTING"))
		if not GameSession.session.lobby_action("retry_rules", "", ""):
			_cancel()
	# StockDialog hides before invoking its confirmation callback.
	var close := func() -> void: _cancel_if_pending.call_deferred(ticket)
	if StockDialog.open(_page, title, message, retry, close) != null:
		return
	var dialog := ConfirmationDialog.new()
	dialog.title = title
	dialog.ok_button_text = tr("Retry")
	dialog.confirmed.connect(retry)
	dialog.confirmed.connect(dialog.queue_free)
	dialog.canceled.connect(_cancel)
	_page.add_child(dialog)
	var details := RichTextLabel.new()
	details.text = message
	dialog.add_child(details)
	dialog.popup_centered_clamped(Vector2i(550, 380), 0.9)


func _cancel_if_pending(ticket: int) -> void:
	if _connecting and ticket == _attempt:
		_cancel()
