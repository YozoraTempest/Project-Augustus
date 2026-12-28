# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const Commerce := preload("res://scenes/game/binders/commerce_window.gd")

class ClaimDialog extends Commerce:
	var expected_x := 0.0

	func _covert_entry(source: Dictionary) -> Dictionary:
		var entry := super._covert_entry(source)
		for child: Dictionary in entry.children:
			if child.name == "sell_prov_button":
				expected_x = float(child.layout.mode.position.x) + 11.0
				child.layout.mode.position.x = expected_x
		return entry


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 3:
		printerr("Expected: <EU4 directory> <country with merchant> <trade node> [mod path]")
		quit(2)
		return
	var error: String
	if args.size() == 3:
		error = GameSession.load_game(args[0])
	else:
		error = GameSession.session.begin_opening_with_mods(args[0], PackedStringArray([args[3]]))
		if error.is_empty():
			var limit := Time.get_ticks_msec() + 90000
			while not GameSession.session.opening_is_prepared() and Time.get_ticks_msec() < limit:
				await process_frame
			error = GameSession.finish_opening(args[0]) if GameSession.session.opening_is_prepared() else "Game data load timed out"
	if error.is_empty():
		error = GameSession.start_game(args[1])
	if error.is_empty():
		error = await _check_layout(args[0], args[2])
	if GameSession.is_started():
		GameSession.clear_game()
	if not error.is_empty():
		printerr(error)
		quit(1)
		return
	print("AUGUSTUS_CI_COMMERCE_LAYOUT_CHECK_OK")
	quit()


func _check_layout(directory: String, node: String) -> String:
	var host := Control.new()
	root.add_child(host)
	for action in ["FabricateClaim", "ClaimState", "StartNetwork"]:
		var dialog := ClaimDialog.new()
		var dialog_error := await _check_covert(dialog, host, "" if action == "StartNetwork" else directory, action)
		if is_instance_valid(dialog):
			dialog.dismiss()
		await process_frame
		if not dialog_error.is_empty():
			host.queue_free()
			await process_frame
			return dialog_error
	var panel := Commerce.new()
	panel.open_for(host, directory, {"kind": "trading_policies", "node": node})
	var error := await _check_button(panel, directory)
	panel.dismiss()
	host.queue_free()
	await process_frame
	return error


func _check_covert(dialog: ClaimDialog, host: Control, directory: String, action: String) -> String:
	# 对本国的查询始终返回空包，用于首次加载和提交前失效两种场景。
	var actor := GameSession.get_player_country()
	dialog.open_for(host, directory, {"kind": "covert_targets", "target": actor, "action": action})
	await process_frame
	var view := dialog._ui.view
	var close := view.get_control("DeclineButton") as Button
	var agree := view.get_control("AgreeButton") as Button
	if close == null or not close.is_visible_in_tree() or agree == null or not agree.disabled:
		return "Empty covert dialog must have Close and no executable order"
	if not directory.is_empty():
		var frame := "FabricateClaimDialog" if action == "FabricateClaim" else "FabricateClaimOnStateDialog"
		if not dialog._native or not view.has_control(frame) or not view.has_control("provincelist"):
			return "Expected native claim dialog: " + frame
		var rows := []
		for id in [1, 2]:
			var selection := {"Province": {"province": id, "beneficiary": actor}} if action == "FabricateClaim" else {"Area": {"area": "test_%d" % id, "beneficiary": actor}}
			rows.append({"kind": "covert_order", "id": action, "selection": selection,
				"available": true, "order": {"frame": id}, "expected": {"balance_milli": 30000,
				"quote": {"network_milli": 20000, "treasury": 0, "count": 1, "expires_on": "1470.1.1"}}})
		var reply := {"summary": {"total": rows.size()}, "actions": rows}
		dialog._render(reply)
		await process_frame
		var list := view.get_control("provincelist")
		var button := view.get_control_in(list, "sell_prov_button") as Button
		if rows[0].has("key") or button == null or not is_equal_approx(button.position.x, dialog.expected_x):
			return "Covert rows must preserve query data and follow the changed button position"
		var hit := list.get_global_rect().intersection(button.get_global_rect())
		if not hit.has_area():
			return "Claim row is outside its list"
		_click(Vector2(hit.position.x - 5.0 * dialog.scale.x, hit.get_center().y))
		if not agree.disabled:
			return "Claim row retained the old hit area after the declaration moved"
		_click(hit.get_center())
		dialog._render(reply.duplicate(true))
		if agree.disabled or not button.button_pressed or dialog._chosen.get("selection") != rows[0].selection:
			return "Claim selection lost on identical refresh or click missed the moved button"
		if "1470.1.1" not in (dialog._detail as RichTextLabel).get_parsed_text():
			return "Claim expiry not shown in the dialog quote"
		var changed := reply.duplicate(true)
		changed.actions[0].order.frame = 3
		dialog._render(changed)
		if dialog._chosen.get("order") != changed.actions[0].order:
			return "Claim selection did not adopt the refreshed quote"
		dialog._render({"summary": {"total": 1}, "actions": [rows[1]]})
		if not agree.disabled or not dialog._chosen.is_empty():
			return "A removed target silently switched to another province"
		dialog._render(reply)
		dialog._choose(rows[0])
		await dialog._accept()
		if not agree.disabled or not dialog._chosen.is_empty() or not close.is_visible_in_tree():
			return "Stale quote survived the final empty query"
	if not root.get_visible_rect().encloses(close.get_global_rect()):
		return "Covert close button is outside the viewport"
	_click(close.get_global_rect().get_center())
	return "" if dialog._closing else "Covert close button did not receive the click"


func _check_button(panel: Control, directory: String) -> String:
	var runtime := panel.get_child(0) as UiRuntime
	if runtime.view == null or not runtime.view.has_control("policy_list"):
		return "Trade node did not open with a native policy list"
	var list := runtime.view.get_control("policy_list") as ScrollContainer
	var loaded := GameSession.assets.load_ui_document(directory, "interface/tradeinterface.gui")
	var window: String = runtime.focus.get_meta("eu4_name")
	var declarations: Array = loaded.document.templates[window].children
	var slots := declarations.filter(func(spec: Dictionary) -> bool: return spec.name == "policy_list")
	if slots.size() != 1:
		return "Fixture must declare one direct policy list"
	var slot_position: Dictionary = slots[0].layout.mode.position
	if not list.position.is_equal_approx(Vector2(float(slot_position.x), float(slot_position.y))):
		return "Policy list did not follow its authored slot position"
	await process_frame
	var button: Button
	for candidate: Button in list.find_children("*", "Button", true, false):
		if candidate.get_meta("eu4_name", "") == "button" and not candidate.disabled:
			button = candidate
			break
	if button == null:
		return "Trade node has no selectable policy; choose a node with the player's merchant"
	var sources: Array = loaded.document.templates.policy_list_item.children
	var authored: Dictionary = sources.filter(func(spec: Dictionary) -> bool: return spec.name == "button")[0]
	var expected: Dictionary = authored.layout.mode.position
	if not button.position.is_equal_approx(Vector2(float(expected.x), float(expected.y))):
		return "Policy button did not follow its authored row position"
	var deadline := Time.get_ticks_msec() + 2000
	while Time.get_ticks_msec() < deadline:
		if root.get_visible_rect().intersection(list.get_global_rect()).has_point(button.get_global_rect().get_center()):
			break
		list.ensure_control_visible(button)
		await process_frame
	var area := root.get_visible_rect().intersection(list.get_global_rect()).intersection(button.get_global_rect())
	if not area.has_area():
		return "Declared policy button has no visible hit area"
	var seen := [false]
	button.pressed.connect(func() -> void: seen[0] = true)
	_click(area.get_center())
	return "" if seen[0] else "Mouse click did not reach the declared policy button"


func _click(point: Vector2) -> void:
	var move_event := InputEventMouseMotion.new()
	move_event.position = point
	root.push_input(move_event, true)
	for down: bool in [true, false]:
		var click := InputEventMouseButton.new()
		click.button_index = MOUSE_BUTTON_LEFT
		click.position = point
		click.pressed = down
		root.push_input(click, true)
