# SPDX-License-Identifier: GPL-3.0-only
extends "res://scenes/game/binders/multiplayer_chat.gd"

var lost: Control
var _hud: Control
var _start: Button
var _rows: VBoxContainer
var _title: Control
var _description: Control
var _ai: BaseButton
var _label: Control
var _continue: Button
var _waiting := 0
var _returning := {}
var _host := false
var _progress := ""


func setup(hud: Control) -> void:
	_hud = hud
	_host = GameSession.session.can_manage_time()
	var runtime: UiRuntime = hud.window("ingamelobby.gui", "ingame_lobby_window")
	if runtime:
		panel = runtime.focus
		view = runtime.view
		setup_log("lobby_chat_edit", "chatlog", "ingame_lobby_chat_text", "messagelogtext")
		_start = view.get_control("start_button")
		_start.pressed.connect(_resume)
		view.set_button_text("back_button", text("AUG_MP_BACK"))
		view.bind_button("back_button", close)
	else:
		var box := fallback(hud)
		panel = box.get_parent()
		var scroll := ScrollContainer.new()
		scroll.custom_minimum_size = Vector2(340, 130)
		box.add_child(scroll)
		_rows = VBoxContainer.new()
		scroll.add_child(_rows)
		fallback_log(box)
		_start = button(box, "AUG_MP_RESUME", _resume)
		button(box, "AUG_MP_BACK", close)
	close()
	_setup_lost(hud.window("ingamelobby.gui", "player_lost_window"))


func _setup_lost(runtime: UiRuntime) -> void:
	var save: Button
	var end: Button
	if runtime:
		lost = runtime.focus
		var popup := runtime.view
		_title = popup.get_control("Title")
		_description = popup.get_control("Description")
		_ai = popup.get_control("ai_checkbox")
		_label = popup.get_control("ai_checkbox_label")
		_continue = popup.get_control("continue_button")
		save = popup.get_control("save_button")
		end = popup.get_control("quit_button")
		popup.get_control("Background").mouse_filter = Control.MOUSE_FILTER_IGNORE
		if _ai.has_meta("eu4_sprite_sheet"):
			_ai.toggled.connect(func(on: bool): popup.set_sprite_frame("ai_checkbox", 2 if on else 1))
	else:
		var box := fallback(_hud)
		lost = box.get_parent()
		_title = Label.new()
		_description = Label.new()
		box.add_child(_title)
		box.add_child(_description)
		var row := HBoxContainer.new()
		box.add_child(row)
		_ai = CheckBox.new()
		_label = Label.new()
		row.add_child(_ai)
		row.add_child(_label)
		_continue = button(box, "CONTINUE", _decide)
		save = button(box, "SAVE", _hud.save)
		end = button(box, "QUIT", _hud.confirm_exit)
	if runtime:
		_continue.pressed.connect(_decide)
		save.pressed.connect(_hud.save)
		end.pressed.connect(_hud.confirm_exit)
	save.disabled = not _host
	end.disabled = not _host
	_ai.toggle_mode = true
	plain(_title, text("AUG_MP_LOST"))
	lost.hide()


func refresh(room: Dictionary, progress: String) -> void:
	_progress = progress
	var members: Array = room.members.values()
	_returning = {}
	if _host:
		for m: Dictionary in members:
			if m.status == "Ai" and m.peer in room.synced:
				_returning = m
				break
	_start.text = text("AUG_MP_RESUME" if _returning.is_empty() else "AUG_MP_RETURN")
	_start.disabled = not _host or (not room.waiting.is_empty() and _returning.is_empty())
	if view:
		view.bind_keyed_list("multiplayer_list", prefix + "ingame_multiplayer_entry", members, "peer", _member)
	else:
		UiListController.retire_rows(_rows.get_children())
		for m: Dictionary in members:
			var kick := button(_rows, "AUG_MP_PLAYERS", _kick.bind(m.peer))
			kick.text = m.nick + " • " + _status(m)
			kick.disabled = not _host or m.peer == room.peer
	var next := 0 if room.waiting.is_empty() else int(room.waiting.front())
	if next != _waiting:
		_ai.button_pressed = false
		_waiting = next
		UiRuntime.set_window_shown(lost, next != 0)
	if not _waiting:
		return
	var member: Dictionary = room.members[str(_waiting)]
	var syncing: bool = member.status == "Syncing"
	_continue.disabled = not _host or syncing
	_ai.disabled = _continue.disabled or not room.ai
	_label.modulate.a = 0.5 if _ai.disabled else 1.0
	var country := _country(member)
	plain(_label, text("ACTIVE_AI").replace("$NAME$", country))
	var message := text("AUG_MP_WAITING") % [member.nick, country]
	if syncing:
		message += "\n" + _status(member)
	plain(_description, message)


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


func _decide() -> void:
	GameSession.multiplayer_action("ai" if _ai.button_pressed and not _ai.disabled else "continue", str(_waiting))


func _resume() -> void:
	if _returning.is_empty():
		GameSession.session.set_game_paused(false)
	else:
		_hud.confirm(text("AUG_MP_HANDOVER") % [_country(_returning), _returning.nick],
			GameSession.multiplayer_action.bind("return", str(_returning.peer)))
