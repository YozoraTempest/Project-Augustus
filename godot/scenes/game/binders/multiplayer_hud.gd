# SPDX-License-Identifier: GPL-3.0-only
extends Control

const Chat := preload("res://scenes/game/binders/multiplayer_chat.gd")
const Players := preload("res://scenes/game/binders/multiplayer_players.gd")
const Dialog := preload("res://scenes/save/stock_dialog.gd")

var chat := Chat.new()
var players := Players.new()
var save: Callable
var _leave: Callable
var _progress := ""
var _documents := {}
var _dialogs: Array[Dictionary] = []
var _popup: Window


func setup(save_game: Callable, leave: Callable) -> void:
	save = save_game
	_leave = leave
	mouse_filter = MOUSE_FILTER_IGNORE
	set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	chat.setup(self)
	players.setup(self)
	players.panel.visibility_changed.connect(func():
		if not players.panel.visible and not chat.panel.visible:
			chat.inbox.show())
	resized.connect(_fit)
	AppSettings.gui_scale_changed.connect(_fit)
	_fit()
	GameSession.room_updated.connect(_updated)
	GameSession.multiplayer_notice.connect(_notice)
	_updated({"room": GameSession.lobby_state, "chat": GameSession.lobby_chat})
	for event: Dictionary in GameSession.pending_notices:
		_notice(event)
	GameSession.pending_notices.clear()


func window(file: String, template: String) -> UiRuntime:
	if not _documents.has(file):
		var loaded := GameSession.assets.load_ui_document(GameSession.game_directory, "interface/" + file)
		_documents[file] = loaded.document if loaded.ok else {}
	var spec: Dictionary = _documents[file].duplicate()
	if not spec.get("templates", {}).has(template):
		return null
	spec.coordinate_space = "baseline_1080"
	spec.roots = [spec.templates[template]]
	var runtime := UiRuntime.new()
	runtime.responsive = true
	add_child(runtime)
	runtime.open_spec(spec, GameSession.ui_font_cache)
	runtime.show_window(template)
	runtime.focus.mouse_filter = MOUSE_FILTER_STOP
	return runtime


func _fit() -> void:
	for child in get_children():
		if child is UiRuntime:
			child.fit_window(size, AppSettings.gui_scale)


func show_players() -> void:
	chat.close()
	chat.inbox.hide()
	chat.unread.hide()
	players.open()


func handle_key(event: InputEvent) -> bool:
	if not event is InputEventKey:
		return false
	var current := players if players.panel.visible else chat
	var editing := current.edit.has_focus()
	if event.pressed and not event.echo:
		if event.keycode == KEY_ESCAPE and (editing or current.panel.visible):
			if editing:
				current.edit.release_focus()
			else:
				current.close()
			get_viewport().set_input_as_handled()
			return true
		if event.keycode in [KEY_ENTER, KEY_KP_ENTER]:
			if editing:
				current.send(current.edit.text)
				get_viewport().set_input_as_handled()
				return true
			if get_viewport().gui_get_focus_owner() is LineEdit:
				return false
			current.open()
			get_viewport().set_input_as_handled()
			return true
	return editing


func _updated(batch: Dictionary) -> void:
	var room := GameSession.lobby_state
	if batch.has("checkpoint_total"):
		_progress = "%d%%" % (100.0 * batch.checkpoint_bytes / batch.checkpoint_total) if batch.checkpoint_total > 0 else ""
	if batch.has("room"):
		chat.roster(room.members.values())
	if batch.has("room") or batch.has("checkpoint_total"):
		players.refresh(room, _progress)
	if batch.has("chat"):
		chat.refresh_log()
		players.refresh_log()
		if not chat.panel.visible and not players.panel.visible:
			for line: Dictionary in batch.chat:
				if line.peer != room.peer and line.generation > 0:
					chat.unread.show()


func confirm(message: String, action: Callable) -> void:
	_dialogs.append({"message": message, "action": action})
	_next()


func confirm_exit(action := Callable()) -> void:
	confirm(Chat.text("AUG_MP_END" if GameSession.session.can_manage_time() else "AUG_MP_EXIT"),
		action if action.is_valid() else _leave)


func _notice(event: Dictionary) -> void:
	if event.has("detail"):
		var d: Dictionary = event.detail
		var player: Dictionary = GameSession.lobby_state.members.get(str(d.peer), {})
		var domains := PackedStringArray()
		for domain: String in d.domains:
			domains.append(Chat.text("AUG_MP_" + domain.to_upper()) + " (" + domain + ")")
		var summary := Chat.text("AUG_MP_DETAILS") % [player.get("nick", ""), d.peer, d.generation, d.frame,
			d.date, Chat.text("AUG_MP_" + str(d.kind).to_upper()),
			Chat.text("AUG_MP_EXECUTION") if domains.is_empty() else ", ".join(domains), d.last_verified]
		_dialogs.append({"message":summary + "\n" + Chat.text("AUG_MP_RECOVER"), "oos":true, "action":_acknowledge})
	else:
		_dialogs.append(event)
	_next()


func _acknowledge() -> void:
	if GameSession.room_phase == "Frozen":
		GameSession.multiplayer_action("resync")


func _next() -> void:
	if is_instance_valid(_popup) or _dialogs.is_empty():
		return
	var item: Dictionary = _dialogs.pop_front()
	var oos: bool = item.get("oos", false)
	var title := Chat.text("AUG_MP_OOS" if oos else "AUG_MP_PLAYERS")
	var action: Callable = item.get("action", Callable())
	var message: String = item.message
	_popup = Dialog.open(self, title, "", action)
	if _popup:
		var runtime := _popup.get_child(0) as UiRuntime
		Chat.plain(runtime.view.get_control("Description"), message)
		if oos:
			runtime.view.set_button_text("AgreeButton", Chat.text("OK"))
			runtime.view.set_button_text("DeclineButton", Chat.text("AUG_MP_LEAVE"))
			runtime.view.bind_button("DeclineButton", confirm_exit)
	else:
		var dialog := ConfirmationDialog.new() if action.is_valid() else AcceptDialog.new()
		add_child(dialog)
		dialog.title = title
		dialog.dialog_text = message
		if action.is_valid():
			dialog.confirmed.connect(action)
		if oos:
			dialog.get_cancel_button().text = Chat.text("AUG_MP_LEAVE")
			dialog.get_cancel_button().pressed.connect(confirm_exit)
		dialog.visibility_changed.connect(func():
			if not dialog.visible:
				dialog.queue_free())
		_popup = dialog
		dialog.popup_centered()
	_popup.tree_exited.connect(_closed.bind(item.get("terminal", false)), CONNECT_ONE_SHOT)


func _closed(terminal: bool) -> void:
	_popup = null
	if terminal:
		_leave.call_deferred()
	else:
		_next.call_deferred()
