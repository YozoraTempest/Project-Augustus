# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var viewport: SubViewport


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
		viewport = SubViewport.new()
		viewport.size = Vector2i(1920, 1080)
		root.add_child(viewport)
		error = await _check(game, args[0])
		viewport.free()
		game.clear_game()
	if not error.is_empty():
		printerr(error)
		quit(1)
		return
	print("AUGUSTUS_CI_AUTOMATIC_MISSIONARY_CHECK_OK")
	quit()


func _check(game: Node, directory: String) -> String:
	var session: AugustusSession = game.session
	var data := session.get_country_religion_overview()
	var capacity := int(data.get("missionary_capacity", 0))
	if capacity < 1 or data.get("automatic_missionaries") != 0:
		return "Expected unassigned missionaries at game start"
	for province: Dictionary in data.provinces:
		if province.enabled and not province.subject and not province.active:
			var order: Dictionary = await game.dispatch_command("start_conversion", {"province_id": province.id})
			if not order.ok:
				return order.message
			break
	var source: Dictionary = game.assets.load_ui_document(directory, "interface/countryreligionview.gui").document.duplicate(true)
	var window: Dictionary = source.templates.countryreligionview
	var shifted := -1.0
	for slot: Dictionary in window.children:
		if slot.name == "assign_automatic_missionary":
			var high: Dictionary = slot.layout.responsive_rules.back().offset_override
			high.x += 9
			shifted = high.x
	var page: Control = load("res://scenes/game/binders/eu4_country_politics_page.gd").new("religion")
	viewport.add_child(page)
	var origin: Dictionary = window.layout.mode.show_position
	page.setup(directory, Vector2(origin.x, origin.y), source)
	await process_frame
	await process_frame
	var view: RefCounted = page.view
	var plus := view.get_control("assign_automatic_missionary") as BaseButton
	var box := view.get_control("missionary_icon_list") as BoxContainer
	if plus == null or box == null or not is_equal_approx(plus.position.x, shifted):
		return "Assignment did not follow the changed resolution rule"
	var high_y := box.position.y
	view.runtime.set_layout_resolution(Vector2(1600, 900))
	if is_equal_approx(plus.position.x, shifted) or is_equal_approx(box.position.y, high_y):
		return "Assignment or list did not reflow at the lower resolution"
	view.runtime.set_layout_resolution(Vector2(viewport.size))
	for side in [MOUSE_BUTTON_RIGHT, MOUSE_BUTTON_LEFT]:
		for count in range(1, capacity + 1):
			if plus.disabled:
				return "Assignment was disabled below capacity"
			var hit := plus.get_global_rect()
			_click(Vector2(hit.end.x - 4, hit.get_center().y), MOUSE_BUTTON_LEFT)
			if not await _settled(session, box, count):
				return "The shifted plus did not assign a missionary"
		if not plus.disabled:
			return "Assignment remained enabled at capacity"
		for remaining in range(capacity - 1, -1, -1):
			var icon := view.get_control_in(box, "missionary_icon") as BaseButton
			if icon == null or icon.disabled:
				return "Missing removable missionary"
			_click(icon.get_global_rect().get_center(), side)
			if not await _settled(session, box, remaining):
				return "Missionary removal failed for mouse button %d" % side
	return ""


func _settled(session: AugustusSession, box: Control, count: int) -> bool:
	var deadline := Time.get_ticks_msec() + 3000
	while box.get_child_count() != count and Time.get_ticks_msec() < deadline:
		await process_frame
	await process_frame
	return box.get_child_count() == count and session.get_country_religion_overview().automatic_missionaries == count


func _click(point: Vector2, side: MouseButton) -> void:
	var motion := InputEventMouseMotion.new()
	motion.position = point
	motion.global_position = point
	viewport.push_input(motion, true)
	for down in [true, false]:
		var click := InputEventMouseButton.new()
		click.position = point
		click.global_position = point
		click.button_index = side
		click.pressed = down
		viewport.push_input(click, true)
