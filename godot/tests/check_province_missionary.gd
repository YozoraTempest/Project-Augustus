# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 1:
		quit(2)
		return
	var game := root.get_node("GameSession")
	var error: String = game.load_game(args[0])
	if error.is_empty(): error = game.start_game("TUR")
	if error.is_empty():
		var page: Control = load("res://scenes/game/binders/province_view_binder.gd").new()
		root.add_child(page)
		page.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		error = await _check(game, page, args[0])
		page.free()
		game.clear_game()
	if not error.is_empty():
		printerr(error)
		quit(1)
		return
	print("AUGUSTUS_CI_PROVINCE_MISSIONARY_OK")
	quit()


func _check(game: Node, page: Control, directory: String) -> String:
	var session: AugustusSession = game.session
	var id := 0
	for candidate: Dictionary in session.get_country_religion_overview().provinces:
		if not candidate.subject and not candidate.active and session.get_province_missionary(candidate.id).get("enabled", false):
			id = candidate.id
			break
	if id == 0: return "No eligible province"
	var source: Dictionary = game.assets.load_ui_document(directory, "interface/provinceview.gui").document.duplicate(true)
	var shifted := -1.0
	for panel: Dictionary in source.roots:
		if panel.name != "provinceview": continue
		for branch: Dictionary in panel.children:
			if branch.name != "province_window": continue
			for slot: Dictionary in branch.children:
				if slot.name == "religion_button":
					slot.layout.mode.position.x += 8
					shifted = slot.layout.mode.position.x
	page.setup(directory, source)
	page.show_info(session.get_province_info(id))
	page.set_panel_open(true)
	await process_frame
	var view: RefCounted = page.view
	var button := view.get_control("religion_button") as BaseButton
	var cancel := view.get_control("mutually_cancel") as BaseButton
	var icon := view.get_control("mutually_progress_icon") as BaseButton
	if button == null or button.disabled or not is_equal_approx(button.get_rect().position.x, shifted):
		return "Missionary hitbox did not follow provinceview.gui"
	if icon.is_visible_in_tree() or cancel.is_visible_in_tree(): return "Idle progress is visible"
	for decision in ["DeclineButton", "AgreeButton"]:
		if decision == "DeclineButton":
			button.pressed.emit()
		else:
			var key := InputEventKey.new()
			key.keycode = KEY_F5
			key.pressed = true
			root.push_input(key, true)
		var popup := page.get_node_or_null("DefaultConfirm") as Window
		if popup == null or not popup.visible or session.get_province_missionary(id).active:
			return "Missionary bypassed confirmation"
		var dialog: RefCounted = popup.get_child(0).view
		var body := dialog.get_control("Description") as RichTextLabel
		var text := body.get_parsed_text()
		if not text.contains(session.get_province_missionary(id).cost) or "$" in text:
			return "Confirmation did not resolve the quote"
		(dialog.get_control(decision) as BaseButton).pressed.emit()
		await process_frame
	if not await _settled(session, id, true): return "Confirmation did not start conversion"
	page.show_info(session.get_province_info(id))
	if not icon.is_visible_in_tree() or not cancel.is_visible_in_tree() or cancel.disabled:
		return "Missing active missionary or cancel button"
	icon.mouse_entered.emit()
	var tip: Dictionary = game.ui_tooltip_manager.inspect()
	if not str(tip.get("text", "")).contains("F5") or str(tip.get("details", "")).is_empty():
		return "Missing recall shortcut or delayed strength details"
	cancel.pressed.emit()
	if not await _settled(session, id, false): return "Cancel did not recall the missionary"
	page.show_info(session.get_province_info(id))
	return "Progress survived recall" if icon.is_visible_in_tree() else ""


func _settled(session: AugustusSession, id: int, active: bool) -> bool:
	var deadline := Time.get_ticks_msec() + 3000
	while session.get_province_missionary(id).active != active and Time.get_ticks_msec() < deadline:
		await process_frame
	return session.get_province_missionary(id).active == active
