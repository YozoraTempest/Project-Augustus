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
	if error.is_empty():
		error = game.start_game("TUR")
	if error.is_empty():
		var page: Control = load("res://scenes/game/binders/eu4_country_politics_page.gd").new("religion")
		root.add_child(page)
		error = await _check(game, page, args[0])
		page.free()
		game.clear_game()
	if not error.is_empty():
		printerr(error)
		quit(1)
		return
	print("AUGUSTUS_CI_RELIGION_CLAIM_OK")
	quit()


func _check(game: Node, page: Control, directory: String) -> String:
	var session: AugustusSession = game.session
	var data := session.get_country_religion_overview()
	if data.get("defender") != "" or not data.has("claim_cost"):
		return "Expected a vacant title and a script-defined price"
	var slot := "defender_of_the_faith_emperor_button" if data.tier > 0 else "defender_of_the_faith_button"
	var source: Dictionary = game.assets.load_ui_document(directory, "interface/countryreligionview.gui").document.duplicate(true)
	var shifted := -1.0
	for child: Dictionary in source.templates.countryreligionview.children:
		if child.name == slot:
			child.layout.mode.position.x += 8
			shifted = child.layout.mode.position.x
	page.setup(directory, Vector2.ZERO, source)
	await process_frame
	await process_frame
	var view: RefCounted = page.view
	var button := view.get_control(slot) as BaseButton
	if button == null or not button.is_visible_in_tree() or not is_equal_approx(button.get_rect().position.x, shifted):
		return "Claim hitbox did not follow the declaration"
	for side in ["low_piety_action", "high_piety_action"]:
		var action := view.get_control(side) as BaseButton
		if data.has(side) and (action == null or not action.is_visible_in_tree() or action.disabled == data[side].has("order")):
			return "Incorrect piety quote: " + side
	var budget := session.get_country_economy_info("TUR")
	while float(budget.treasury) < float(data.claim_cost):
		var balance := float(budget.treasury)
		var result: Dictionary = await game.dispatch_command("take_loan")
		if not result.ok:
			return result.message
		budget = session.get_country_economy_info("TUR")
		if float(budget.treasury) <= balance:
			return "Loan did not increase treasury: %s -> %s" % [balance, budget.treasury]
	var quote := session.get_commerce_view('{"kind":"trade_propagation"}')
	var order := {}
	for offer: Dictionary in quote.get("actions", []):
		if offer.kind == "claim_defender_of_faith" and offer.get("order") is Dictionary:
			order = offer.order
	if order.is_empty():
		return "No claim order at treasury %s, cost %s: %s" % [budget.treasury, data.claim_cost, quote]
	## 首屏省份分帧装配期间，页面订阅会合并贷款变更；以按钮可用为准。
	var refresh_deadline := Time.get_ticks_msec() + 3000
	while button.disabled and Time.get_ticks_msec() < refresh_deadline:
		await process_frame
	if button.disabled:
		return "Claim available at %s, page refresh state: %s" % [order, game.ui_refresh.describe_view(page, view.root)]
	for step in ["close", "stale", "accept"]:
		button.pressed.emit()
		var popup := view.root.get_node_or_null("DefaultConfirm") as Window
		if popup == null or not popup.visible:
			return "Missing declaration-based confirmation: " + step
		var ui := popup.get_child(0)
		var agree := ui.view.get_control("AgreeButton") as BaseButton
		var body := ui.view.get_control("Description") as RichTextLabel
		if not body.get_parsed_text().contains(data.claim_cost):
			return "Confirmation does not show the quoted cost"
		if step == "close":
			page.hide()
		elif step == "stale":
			var changed: Dictionary = await game.dispatch_command("take_loan")
			if not changed.ok:
				return changed.message
			refresh_deadline = Time.get_ticks_msec() + 3000
			while is_instance_valid(popup) and popup.visible and Time.get_ticks_msec() < refresh_deadline:
				await process_frame
		if step != "accept":
			if is_instance_valid(popup) and popup.visible:
				return "Claim dialog survived " + step
			if is_instance_valid(agree):
				agree.pressed.emit()
			page.show()
			await process_frame
			if session.get_country_religion_overview().defender != "":
				return "Obsolete confirmation claimed the title"
			continue
		var before := float(session.get_country_economy_info("TUR").treasury)
		agree.pressed.emit()
		var deadline := Time.get_ticks_msec() + 3000
		while button.is_visible_in_tree() and Time.get_ticks_msec() < deadline:
			await process_frame
		var paid := before - float(session.get_country_economy_info("TUR").treasury)
		if session.get_country_religion_overview().defender != "TUR" or not is_equal_approx(paid, float(data.claim_cost)):
			return "Title and treasury did not settle at the confirmed price"
	return ""
