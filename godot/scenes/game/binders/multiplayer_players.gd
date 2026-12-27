# SPDX-License-Identifier: GPL-3.0-only
extends "res://scenes/game/binders/multiplayer_chat.gd"

var _hud: Control
var _start: Button
var _rows: VBoxContainer
var _host := false
var _progress := ""
var _free: Button


func setup(hud: Control) -> void:
	_hud = hud
	_host = GameSession.session.can_manage_time()
	var runtime: UiRuntime = hud.window("ingamelobby.gui", "ingame_lobby_window")
	if runtime:
		panel = runtime.focus
		view = runtime.view
		setup_log("lobby_chat_edit", "chatlog", "ingame_lobby_chat_text", "messagelogtext")
		_start = view.get_control("start_button")
		_start.pressed.connect(_primary)
		_free = view.get_control("mic_button")
		_free.text = text("AUG_MP_FREE")
		_free.pressed.connect(_secondary)
		view.set_button_text("back_button", text("AUG_MP_BACK"))
		view.bind_button("back_button", close)
	else:
		var box := fallback(hud)
		panel = box.get_parent()
		var scroll := UiBuilder.stock_scroll(GameSession.ui_font_cache)
		scroll.custom_minimum_size = Vector2(340, 130)
		box.add_child(scroll)
		_rows = VBoxContainer.new()
		scroll.add_child(_rows)
		fallback_log(box)
		_start = button(box, "AUG_MP_RESUME", _primary)
		_free = button(box, "AUG_MP_FREE", _secondary)
		button(box, "AUG_MP_BACK", close)
	close()



func refresh(room: Dictionary, progress: String) -> void:
	_host = room.peer == room.operator
	_progress = progress
	_free.visible = GameSession.is_observer() or (_host and room.host_kind == "Dedicated")
	if _host and room.host_kind == "Dedicated":
		_free.text = text("AUG_MP_RESYNC")
	var members: Array = room.members.values()
	_start.text = text("AUG_MP_RESUME" if _host else "AUG_MP_RESYNC")
	if not _host and not _progress.is_empty():
		_start.text = _progress
	_start.disabled = not _progress.is_empty()
	if view:
		view.bind_keyed_list("multiplayer_list", prefix + "ingame_multiplayer_entry", members, "peer", _member)
	else:
		UiListController.retire_rows(_rows.get_children())
		for m: Dictionary in members:
			var kick := button(_rows, "AUG_MP_PLAYERS", _kick.bind(m.peer))
			kick.text = m.nick + " • " + _status(m)
			kick.disabled = not _host or m.peer == room.peer
			if _can_transfer(m):
				button(_rows, "AUG_MP_RETURN" if m.status == "Ai" else "AUG_MP_AI", _transfer.bind(m))


func _can_transfer(m: Dictionary) -> bool:
	return _host and m.role == "Human" and m.peer != GameSession.lobby_state.peer and m.status in ["Connected", "Ai"]


func _transfer(member: Dictionary) -> void:
	var handover: bool = member.status == "Ai"
	var name := _country(member)
	var message: String = text("AUG_MP_HANDOVER") % [name, member.nick] if handover else text("ACTIVE_AI").replace("$NAME$", name)
	_hud.confirm(message, GameSession.multiplayer_action.bind("return" if handover else "ai", str(member.peer)))


func _control(event: InputEvent, member: Dictionary) -> void:
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
		_transfer(member)


func _country(member: Dictionary) -> String:
	var country := text(member.country)
	return member.country if country.is_empty() else country


func _status(member: Dictionary) -> String:
	var key: String = {"Connected":"ONLINE", "Ai":"AI", "Syncing":"SYNC", "Locked":"LOCKED", "Lost":"OFFLINE"}[member.status]
	return text("AUG_MP_" + key) + (" " + _progress if key == "SYNC" else "")


func _member(node: Control, member: Dictionary) -> void:
	var row := UiView.new(node)
	var label := row.get_control("name")
	plain(label, member.nick)
	label.tooltip_text = _status(member)
	if label.has_meta("control_callback"):
		label.gui_input.disconnect(label.get_meta("control_callback"))
		label.remove_meta("control_callback")
	if _can_transfer(member):
		label.tooltip_text += "
" + text("AUG_MP_CONTROL")
		var callback := _control.bind(member)
		label.gui_input.connect(callback)
		label.set_meta("control_callback", callback)
	label.mouse_filter = Control.MOUSE_FILTER_PASS
	CountrySelectPresentation.set_flag(row, member.country if member.country != null else "", GameSession.game_directory, flags)
	var syncing: bool = member.status == "Syncing"
	row.set_visible("savegame_progress", syncing)
	var progress := row.get_control("savegame_progress")
	if syncing:
		progress.tooltip_text = _status(member)
		progress.mouse_filter = Control.MOUSE_FILTER_PASS
		if progress.has_meta("eu4_sprite_sheet") and not _progress.is_empty():
			var frames := int(progress.get_meta("eu4_sprite_frames", 1))
			row.set_sprite_frame("savegame_progress", 1 + roundi((frames - 1) * _progress.to_float() / 100.0))
	var kick := row.get_control("button_kick") as Button
	kick.disabled = not _host or member.peer == GameSession.lobby_state.peer
	row.bind_button("button_kick", _kick.bind(member.peer))


func _kick(peer: int) -> void:
	var m: Dictionary = GameSession.lobby_state.members.get(str(peer), {})
	if not m.is_empty():
		_hud.confirm(text("AUG_MP_KICK") % m.nick, GameSession.multiplayer_action.bind("kick", str(peer)))


func _secondary() -> void:
	if GameSession.is_observer():
		GameSession.observe_country("")
	else:
		GameSession.multiplayer_action("resync")


func _primary() -> void:
	if _host:
		GameSession.session.set_game_paused(false)
	else:
		GameSession.multiplayer_action("resync")
