# SPDX-License-Identifier: GPL-3.0-only
class_name LobbyMultiplayer
extends Node

signal launch_requested
signal started
signal aborted(return_to_lobby: bool)

const StockDialog := preload("res://scenes/save/stock_dialog.gd")

var _screen: Control
var _view: UiView
var _left: UiView
var _right: UiView
var _bottom: UiView
var _chat: LineEdit
var _actions := {}
var _players := true
var _host := false
var _prefix := ""
var _revision := 0
var _progress := ""
var _room: Dictionary
var _me: Dictionary
var _fallback: VBoxContainer
var _fallback_bookmarks: OptionButton
var _summary: Label
var _feed: Label
var _play: Button
var _limited: BaseButton
var _rules_button: Button
var _rules_dialog: AcceptDialog


func attach(screen: Control) -> void:
	_screen = screen
	_view = screen._view
	_room = GameSession.lobby_state
	_host = _room.operator == _room.peer
	if _view == null:
		_build_fallback()
		_listen()
		return
	_left = UiView.new(_view.get_control("left"), null, screen._ui)
	_right = UiView.new(_view.get_control("right"), null, screen._ui)
	_bottom = UiView.new(_view.get_control("bottom"), null, screen._ui)
	if ProjectSettings.get_setting("gui/theme/large_fonts", AppSettings.gui_scale > 1.0) and _bottom.has_control("largefonts_lobby_chat_edit"):
		_prefix = "largefonts_"
	for key in ["players_tab", "country_tab", "checksum_click_button"]:
		_enable(_right, key)
	# checksum_click_button 是覆盖在文字上的透明点击区。
	_right.get_control("checksum_click_button").self_modulate.a = 0.0
	# 直连不分队，使用原版玩家列表下的组队按钮切换总账规则。
	_right.set_visible("leave_team_button", false)
	_enable(_right, "create_team_button")
	_limited = _right.get_control("create_team_button")
	_limited.toggle_mode = true
	for key in ["players_tab_title", "country_tab_title"]:
		_right.set_visible(key, true)
	for key in ["observe_mode_button", "observe_mode_title"]:
		_right.set_visible(key, false)
		_left.set_visible(key, not _host)
	if not _host:
		_enable(_left, "observe_mode_button")
		for tab: BaseButton in screen._tab_group.get_buttons():
			tab.disabled = true
		_disable_inputs(_left.get_control("bookmarks"))
		_disable_inputs(_left.get_control("datewidget"))
	_bottom.set_visible("scenario_description", false)
	_bottom.set_visible("chatlog", true)
	_enable(_bottom, "lobby_chat_button")
	_chat = _bottom.get_control(_prefix + "lobby_chat_edit")
	_chat.show()
	_listen()


func _listen() -> void:
	_rules_button = Button.new()
	_rules_button.pressed.connect(_open_rules)
	if _fallback != null:
		_fallback.add_child(_rules_button)
	else:
		# Align to the stock lobby's hidden DLC list without changing its tree.
		var slot := _left.get_control("enabled_dlc_list_0")
		if slot != null:
			slot.get_parent().add_child(_rules_button)
			_rules_button.position = slot.position
		else:
			_screen._ui.add_child(_rules_button)
			_rules_button.set_anchors_and_offsets_preset(Control.PRESET_CENTER_TOP)
	_chat.text_submitted.connect(_send)
	_chat.focus_entered.connect(_focus.bind(true))
	_chat.focus_exited.connect(_focus.bind(false))
	_screen.map_view.country_picked.connect(_pick)
	GameSession.room_updated.connect(_updated)
	_updated({"room": _room, "chat": GameSession.lobby_chat})


func _chat_lines() -> Array:
	if _room.peer != _room.host:
		return GameSession.lobby_chat
	var address := GameSession.lobby_addresses
	if not GameSession.lobby_code.is_empty() and not GameSession.lobby_code in address:
		address = GameSession.lobby_code + "  " + address
	var lines := [{"chat_id": "local_room", "nick": _text("AUG_MP_SESSION"), "text": _room.name + "  " + address}]
	lines.append_array(GameSession.lobby_chat)
	return lines


func _exit_tree() -> void:
	if GameSession.room_updated.is_connected(_updated):
		GameSession.room_updated.disconnect(_updated)
	if not GameSession.is_started() and GameSession.session.is_network_game():
		GameSession.clear_game()


func _disable_inputs(panel: Control) -> void:
	for node in panel.find_children("*", "BaseButton", true, false):
		node.disabled = true
	for edit in panel.find_children("*", "LineEdit", true, false):
		edit.editable = false


func _enable(view: UiView, key: String) -> void:
	var button := view.get_control(key) as BaseButton
	button.show()
	button.disabled = false
	_actions[button] = key


func allowed(node: Node) -> bool:
	return _actions.has(node)


func _focus(editing: bool) -> void:
	_screen.map_view.process_mode = PROCESS_MODE_DISABLED if editing else PROCESS_MODE_INHERIT
	refresh()


func _pick(tag: String) -> void:
	if _me.loaded and not _chat.has_focus() and tag in _room.countries and tag != _me.country:
		_request("select", tag)


func _request(key: String, value := "") -> void:
	GameSession.session.lobby_action(key, value, "")


func _send(text: String) -> void:
	if not text.strip_edges().is_empty():
		_request("chat", text)
		_chat.clear()


func _text(key: String) -> String:
	return GameSession.session.lobby_text(key)


func action(key: String) -> bool:
	match key:
		"country_tab", "players_tab":
			_players = key == "players_tab"
			refresh()
		"create_team_button":
			if _host:
				_request("limited_ledger", str(not _room.limited_ledger))
		"observe_mode_button":
			if not _host:
				_request("observe")
		"checksum_click_button":
			_open_checksum()
		"lobby_chat_button":
			_send(_chat.text)
		"play_button":
			if _chat.has_focus():
				return true
			if _screen._browsing_saves and _host:
				_request("save", ProjectSettings.globalize_path(_screen._save_path))
				_screen._show_saves(false)
				_screen._tab_group.get_buttons()[0].button_pressed = true
			elif _host and _room.launchable:
				launch_requested.emit()
			elif not _host or _room.host_kind == "Dedicated":
				_request("ready", str(not _me.ready))
		_:
			return not _host and key in _screen.DATE_STEPS
	return true


func _open_checksum() -> void:
	var lines := PackedStringArray([_room.name, _room.version])
	lines.append_array(GameSession.lobby_addresses.split(", ", false))
	if not GameSession.lobby_code.is_empty():
		lines.append("CODE  " + GameSession.lobby_code)
	for domain: String in _room.domains:
		lines.append(domain + "  " + _room.domains[domain])
	if GameSession.lobby_code.is_empty():
		StockDialog.open_notice(_screen, _text("CHECKSUM") + _room.checksum, "\n".join(lines))
		return
	var dialog := AcceptDialog.new()
	dialog.title = _text("CHECKSUM") + _room.checksum
	dialog.dialog_text = "\n".join(lines)
	var copy := dialog.add_button("⧉", true, "copy_code")
	copy.tooltip_text = GameSession.lobby_code
	dialog.custom_action.connect(func(action: StringName) -> void:
		if str(action) == "copy_code":
			DisplayServer.clipboard_set(GameSession.lobby_code)
			dialog.hide()
			dialog.queue_free())
	dialog.confirmed.connect(dialog.queue_free)
	dialog.canceled.connect(dialog.queue_free)
	_screen.add_child(dialog)
	dialog.popup_centered()


func refresh() -> void:
	var active: Dictionary = _room.get("rules", {})
	_rules_button.text = "%s (%d)" % [tr("Room rules"), active.get("dlcs", []).size()]
	_rules_button.tooltip_text = _rule_summary(active)
	_limited.disabled = not _host
	_limited.set_pressed_no_signal(_room.limited_ledger)
	_limited.text = ("✓ " if _room.limited_ledger else "") + _text("AUG_MP_LIMITED")
	var launch: bool = _host and (_room.host_kind == "Listen" or _room.launchable)
	var selected: bool = not _screen._chosen_country.is_empty()
	if _fallback != null:
		_play.disabled = _chat.has_focus() or (not _room.launchable if launch else not _me.loaded or (_me.role == "Human" and _me.country == null))
		_play.text = _text("PLAY" if launch else ("AUG_MP_CANCEL" if _me.ready else "READY"))
		return
	_right.set_visible("singleplayer", not _players and selected)
	_right.set_visible("no_player", not _players and not selected)
	_right.set_visible("multiplayer", _players)
	_right.set_visible("right_sidepanel", not _players)
	for tab in ["country_tab", "players_tab"]:
		var button := _right.get_control(tab) as BaseButton
		var selected_tab: bool = _players == (tab == "players_tab")
		button.set_pressed_no_signal(selected_tab)
		_right.set_sprite_frame(tab, 2 if selected_tab else 1)
	var enabled: bool = _room.launchable
	var label := "PLAY"
	if not _host:
		for key: String in _screen.DATE_STEPS:
			_left.set_disabled(key, true)
	if not launch and not (_host and _screen._browsing_saves):
		enabled = _me.loaded and (_me.role == "Observer" or _me.country != null)
		label = "AUG_MP_CANCEL" if _me.ready else "READY"
		_left.set_sprite_frame("observe_mode_button", 2 if _me.role == "Observer" else 1)
	elif _screen._browsing_saves:
		enabled = not _screen._save_path.is_empty()
		label = "AUG_MP_LOAD"
	_right.set_button_text("play_button", _text(label))
	_right.set_disabled("play_button", not enabled or _chat.has_focus())


func _updated(batch: Dictionary) -> void:
	if batch.has("room"):
		if is_instance_valid(_rules_dialog) and (batch.room.scenario_rev != _room.scenario_rev or batch.room.operator != _room.operator):
			_rules_dialog.queue_free()
		_room = batch.room
		_me = _room.members[str(_room.peer)]
		var operator: bool = _room.operator == _room.peer
		if batch.get("bookmarks_changed", false):
			if _fallback == null:
				_screen._fill_bookmarks()
				if not operator:
					_disable_inputs(_left.get_control("bookmarks"))
			elif _fallback_bookmarks != null:
				_refresh_bookmarks()
		if operator != _host:
			_host = operator
			if _fallback == null:
				for tab: BaseButton in _screen._tab_group.get_buttons():
					tab.disabled = not _host
				for node in _left.get_control("bookmarks").find_children("*", "BaseButton", true, false):
					node.disabled = not _host
				_left.get_control("year").editable = _host
				_screen._show_date()
				_left.set_visible("observe_mode_button", not _host)
				_left.set_visible("observe_mode_title", not _host)
		if _fallback == null and (_room.scenario_rev > _revision or batch.has("room_world")):
			_revision = _room.scenario_rev
			_screen._date = _room.date
			_screen._preview_cache.clear()
			GameSession.bookmark_index = _screen._period_for(_room.date)
			for i in GameSession.bookmarks.size():
				if GameSession.bookmarks[i].name == _room.bookmark:
					GameSession.bookmark_index = i
					break
			GameSession.custom_date = _room.bookmark == null or _room.source == "CleanSave"
			_screen._show_bookmark()
			_screen._show_date()
			_screen._refresh_selection()
		refresh()
	if batch.has("checkpoint_total"):
		_progress = "%d%%" % (100.0 * batch.checkpoint_bytes / batch.checkpoint_total) if batch.checkpoint_total > 0 else ""
	if batch.has("room") or batch.has("checkpoint_total"):
		if _fallback == null:
			_rows()
	if _fallback != null:
		_refresh_fallback()
	elif batch.has("chat"):
		var log_box := _bottom.get_control("chatlog") as ScrollContainer
		var follow := func() -> void:
			log_box.scroll_vertical = int(log_box.get_v_scroll_bar().max_value)
		var after_bind := func() -> void: follow.call_deferred()
		_bottom.bind_keyed_list("chatlog", _prefix + "lobby_chat_text", _chat_lines(),
			"chat_id", _chat_row, null, after_bind)
	for event: Dictionary in batch.get("network_events", []):
		if event.get("terminal", false):
			aborted.emit(false)
			_screen._return_to_menu.call_deferred()
			return
		match event.get("phase"):
			"Playing":
				started.emit()
			"Lobby":
				aborted.emit(true)
		if event.has("message"):
			StockDialog.open_notice(_screen, _text("AUG_MP_SESSION"), event.message)


func _rows() -> void:
	var members := (_room.members as Dictionary).values()
	members.sort_custom(func(a: Dictionary, b: Dictionary) -> bool: return a.peer < b.peer)
	var observers := members.filter(func(m: Dictionary) -> bool: return m.role == "Observer").size()
	_right.set_text("num_players", _text("AUG_MP_COUNTS") % [members.size() - observers, observers])
	_right.set_text("checksum", _room.checksum)
	var template := _prefix + "multiplayer_entry" + ("_server" if _host else "")
	_right.bind_keyed_list("multiplayer_list", template, members, "peer", _member_row)


func _plain(label: Control, value: String) -> void:
	if label is RichTextLabel:
		label.bbcode_enabled = false
	label.set("text", value)


func _chat_row(row: Control, line: Dictionary) -> void:
	var view := UiView.new(row)
	var label := view.get_control("messagelogtext")
	if label == null and row is Button:
		row.disabled = true
		label = row
	_plain(label, line.nick + ": " + line.text)
	for key in ["highlight", "select"]:
		view.set_visible(key, false)


func _member_row(row: Control, member: Dictionary) -> void:
	var view := UiView.new(row)
	var local: bool = member.peer == _room.peer
	if row is Button and not view.has_control("name"):
		row.text = member.nick
		_bind_kick(row, member)
		return
	var nick := view.get_control("name") as RichTextLabel
	nick.autowrap_mode = TextServer.AUTOWRAP_OFF
	_plain(nick, member.nick)
	CountrySelectPresentation.set_flag(view, member.country if member.country != null else "", GameSession.game_directory, _screen._flags)

	# 盾牌和失联图标共用槽位，合作国家标志只适用于多人共治。
	var lost: bool = member.status == "Lost"
	view.set_visible("player_shield", member.country != null and not lost)
	view.set_visible("is_primary_local", false)
	view.set_visible("out_of_sync_icon", lost)
	view.set_visible("status_indicator", member.country == null and not lost)
	var ready: bool = member.ready or (member.peer == _room.host and member.country != null)
	view.set_sprite_frame("status_indicator", 1 if ready else 2)
	var status := _text("READY" if ready else "AUG_MP_WAIT") if member.loaded else _text("LOADING_HISTORY")
	if not _progress.is_empty() and (_host != local):
		status = _progress
	view.set_text("save_progress", status)
	if _host:
		var kick := view.get_control("button_kick") as BaseButton
		if kick != null:
			_bind_kick(kick, member)
		view.set_visible("button_ban", false)
		view.set_visible("button_co_host", false)
		view.set_visible("button_kick", not local)
	_screen._block_panels(row)


func _bind_kick(kick: BaseButton, member: Dictionary) -> void:
	if kick.has_meta("kick_callback"):
		var old: Callable = kick.get_meta("kick_callback")
		if kick.pressed.is_connected(old):
			kick.pressed.disconnect(old)
	var callback := _request.bind("kick", str(member.peer))
	kick.set_meta("kick_callback", callback)
	kick.pressed.connect(callback)
	kick.disabled = not _host or member.peer == _room.peer
	_actions[kick] = "button_kick"


func _fallback_button(key: String, callback: Callable) -> Button:
	var button := Button.new()
	button.text = _text(key)
	button.pressed.connect(callback)
	_fallback.add_child(button)
	return button


func _build_fallback() -> void:
	_fallback = VBoxContainer.new()
	_screen._ui.add_child(_fallback)
	_summary = Label.new()
	_fallback.add_child(_summary)
	_limited = CheckBox.new()
	_fallback.add_child(_limited)
	_limited.toggled.connect(func(on: bool): _request("limited_ledger", str(on)))
	_fallback_button("CHECKSUM", action.bind("checksum_click_button"))
	if _host:
		_fallback_bookmarks = OptionButton.new()
		_refresh_bookmarks()
		_fallback_bookmarks.item_selected.connect(func(idx: int) -> void:
			var bookmark: Dictionary = GameSession.bookmarks[idx]
			GameSession.session.lobby_action("history", bookmark.date, bookmark.name))
		_fallback.add_child(_fallback_bookmarks)
		var picker := FileDialog.new()
		picker.access = FileDialog.ACCESS_USERDATA
		picker.file_mode = FileDialog.FILE_MODE_OPEN_FILE
		picker.add_filter("*.augustus")
		picker.file_selected.connect(func(path: String) -> void: _request("save", ProjectSettings.globalize_path(path)))
		add_child(picker)
		_fallback_button("AUG_MP_LOAD", picker.popup_centered_ratio)
	else:
		_fallback_button("OBSERVE_MODE", action.bind("observe_mode_button"))
	_feed = Label.new()
	_fallback.add_child(_feed)
	_chat = LineEdit.new()
	_fallback.add_child(_chat)
	_fallback_button("SEND", action.bind("lobby_chat_button"))
	_play = _fallback_button("PLAY", action.bind("play_button"))
	_fallback_button("FE_BACK", _screen._return_to_menu)


func _refresh_bookmarks() -> void:
	_fallback_bookmarks.clear()
	for item: Dictionary in GameSession.bookmarks:
		_fallback_bookmarks.add_item(item.date)


func _refresh_fallback() -> void:
	var lines := PackedStringArray([str(_room.name), str(_room.date), _progress])
	for member: Dictionary in _room.members.values():
		lines.append("%s %s %s" % [member.nick, str(member.country) if member.country != null else member.role, _text("READY" if member.ready else "AUG_MP_WAIT")])
	_summary.text = "\n".join(lines)
	lines.clear()
	for line: Dictionary in _chat_lines().slice(-6):
		lines.append(line.nick + ": " + line.text)
	_feed.text = "\n".join(lines)


func _rule_summary(rules: Dictionary) -> String:
	var dlcs := ", ".join(rules.get("dlcs", []))
	var mods := " → ".join(rules.get("mods", []))
	return "DLC: %s\nMods: %s\n%s: %s" % [dlcs if not dlcs.is_empty() else "—", mods if not mods.is_empty() else "—", tr("Scripts"), tr("On") if rules.get("scripts", true) else tr("Off")]


func _rules_label(box: VBoxContainer, value: String) -> Label:
	var label := Label.new()
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	label.text = value
	box.add_child(label)
	return label


func _open_rules() -> void:
	var local: Dictionary = GameSession.session.lobby_rules(false)
	if local.has("error"):
		StockDialog.open_notice(_screen, tr("Room rules"), local.error)
		return
	var active: Dictionary = _room.rules
	var draft := active.duplicate(true)
	var revision := int(_room.scenario_rev)
	var dedicated: bool = _room.host_kind == "Dedicated"
	var editable: bool = _host and _room.source != "CleanSave"
	var dialog := ConfirmationDialog.new()
	_rules_dialog = dialog
	dialog.title = tr("Room rules")
	dialog.canceled.connect(dialog.queue_free)
	dialog.confirmed.connect(dialog.queue_free)
	_screen.add_child(dialog)
	var panel := VBoxContainer.new()
	dialog.add_child(panel)
	var scroll := UiBuilder.stock_scroll(GameSession.ui_font_cache, false)
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	panel.add_child(scroll)
	var list := VBoxContainer.new()
	list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll.add_child(list)
	_rules_label(list, tr("Active") + " · " + _rule_summary(active))
	if _room.source == "CleanSave":
		_rules_label(list, tr("Rules are locked to this save."))
	var installed := {}
	for pack: Dictionary in local.packs:
		installed[pack.id] = pack.name
	var missing := PackedStringArray()
	for id: String in active.dlcs:
		if not installed.has(id):
			missing.append(id)
	for id: String in active.mods:
		if not local.mods.has(id):
			missing.append(id)
	if not missing.is_empty():
		_rules_label(list, tr("Missing locally") + ": " + ", ".join(missing))
	var changes := _rules_label(list, "")
	_rules_label(list, tr("Installed DLC"))
	var checks := {}
	var update := func() -> void:
		var ids: Array = []
		for id: String in checks:
			if checks[id].button_pressed:
				ids.append(id)
		draft.dlcs = ids
		var changed: bool = draft.dlcs != active.dlcs or draft.mods != active.mods
		changes.text = tr("Draft") + " · " + _rule_summary(draft) if editable and changed else ""
		dialog.get_ok_button().disabled = editable and not changed
	for id: String in installed:
		var check := CheckBox.new()
		check.text = installed[id]
		check.tooltip_text = id
		check.button_pressed = active.dlcs.has(id)
		check.disabled = not editable or not active.scripts or (dedicated and not _room.admitted_dlcs.has(id))
		check.toggled.connect(func(_on: bool) -> void: update.call())
		list.add_child(check)
		checks[id] = check
	if editable:
		dialog.ok_button_text = tr("Apply")
		dialog.get_ok_button().disabled = true
		dialog.confirmed.connect(func() -> void:
			if not GameSession.session.lobby_action("rules", JSON.stringify(draft), str(revision)):
				StockDialog.open_notice(_screen, tr("Room rules"), tr("Room rules changed. Reopen and try again.")))
		if not dedicated:
			dialog.add_button(tr("Preview playset"), true, "preview")
			dialog.custom_action.connect(func(_action: StringName) -> void:
				_preview_rules(dialog, draft, checks, update))
	else:
		dialog.ok_button_text = tr("Close")
		dialog.get_cancel_button().hide()
	if _room.peer != _room.host and not _me.loaded:
		var retry := Button.new()
		retry.text = tr("Retry local loading")
		retry.pressed.connect(func() -> void:
			_request("retry_rules")
			dialog.queue_free())
		panel.add_child(retry)
	dialog.popup_centered_clamped(Vector2i(610, 540), 0.9)


func _preview_rules(parent: ConfirmationDialog, draft: Dictionary, checks: Dictionary, update: Callable) -> void:
	var imported: Dictionary = GameSession.session.lobby_rules(true)
	var preview := ConfirmationDialog.new()
	preview.title = tr("Playset preview")
	preview.canceled.connect(preview.queue_free)
	preview.confirmed.connect(preview.queue_free)
	parent.add_child(preview)
	var scroll := UiBuilder.stock_scroll(GameSession.ui_font_cache, false)
	preview.add_child(scroll)
	var box := VBoxContainer.new()
	box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll.add_child(box)
	if imported.has("error"):
		_rules_label(box, imported.error)
		preview.get_ok_button().disabled = true
	else:
		_rules_label(box, _rule_summary(imported))
		_rules_label(box, tr("Replaced directories") + "\n" + "\n".join(imported.replace))
		for id: String in imported.dlcs:
			if not checks.has(id):
				_rules_label(box, tr("Missing locally") + ": " + id)
				preview.get_ok_button().disabled = true
		preview.ok_button_text = tr("Adopt")
		preview.confirmed.connect(func() -> void:
			draft.mods = imported.mods
			for id: String in checks:
				checks[id].set_pressed_no_signal(imported.dlcs.has(id))
			update.call())
	preview.popup_centered_clamped(Vector2i(550, 410), 0.85)
