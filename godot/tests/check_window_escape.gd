# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.is_empty():
		printerr("Expected: <EU4 directory>")
		quit(2)
		return
	var session := root.get_node("GameSession")
	var error: String = session.load_game(args[0])
	if error.is_empty():
		error = session.start_game("FRA")
	if error.is_empty():
		var game = load("res://scenes/game/game.tscn").instantiate()
		root.add_child(game)
		error = await _check_windows(game)
		game.queue_free()
		await process_frame
	if session.is_started():
		session.clear_game()
	if not error.is_empty():
		printerr(error)
		quit(1)
		return
	print("AUGUSTUS_CI_WINDOW_ESCAPE_CHECK_OK")
	quit()


func _check_windows(game: Node) -> String:
	var court := game.get_node("CourtView")
	var powers: Control = game._great_powers
	powers.setup()
	powers.show()
	game._ages.open()
	var ages: Control = game._ages.get_child(0).focus
	if not UiRuntime.is_window_shown(ages):
		return "Ages did not open"
	court.open_page("estates")
	var slot: BaseButton
	for _frame in 120:
		await process_frame
		for button: BaseButton in court.find_children("*", "BaseButton", true, false):
			if button.is_visible_in_tree() and not button.disabled and button.mouse_filter == Control.MOUSE_FILTER_STOP \
					and button.get_meta("eu4_name", "") == "privilege_frame_button":
				slot = button
				break
		if slot != null:
			break
	if slot == null:
		return "No available privilege slot in the French Estates page"
	slot.pressed.emit()
	var picker := root.find_child("EstatePrivilegesOverlay", true, false) as Control
	if picker == null or not picker.is_visible_in_tree():
		return "The privilege picker did not open"
	_escape()
	if picker.visible or not court.is_shown() or not UiRuntime.is_window_shown(ages) or not powers.visible:
		return "Escape must dismiss only the front privilege picker"
	_escape(true)
	if not court.is_shown():
		return "Held Escape closed the underlying Estates page"
	_escape()
	if court.is_shown() or not UiRuntime.is_window_shown(ages) or not powers.visible:
		return "Second Escape must close Estates alone"
	_escape()
	if UiRuntime.is_window_shown(ages) or not powers.visible:
		return "Escape must still dismiss Ages alone"
	_escape()
	if powers.visible or game.menu_layer.visible:
		return "Escape on Great Powers leaked to the menu"
	return _check_fleet(game)


func _check_fleet(game: Node) -> String:
	var map: ProvinceMapView = game.map_view
	var fleet: Control = game._fleet_view
	for row: Dictionary in map.fleet_markers.fleets.values():
		if row.get("stance", "own") != "own" or row.has("next") or row.ships.size() < 2:
			continue
		map.select_fleet(row.id)
		var mission: Control = fleet._mission_view
		var reorganization: Control = fleet._reorg
		if mission == null or map.selected_fleet != row.id:
			return "No naval mission panel for the selected fleet"
		mission.open(row)
		reorganization.begin(row)
		if not mission.is_open() or not reorganization.is_visible_in_tree():
			return "Fleet child windows did not open"
		_escape()
		if reorganization.visible or not mission.is_open() or map.selected_fleet != row.id:
			return "Escape must dismiss reorganization alone"
		_escape()
		if mission.is_open() or map.selected_fleet != row.id:
			return "Closing a naval mission must preserve fleet selection"
		_escape()
		if map.selected_fleet != 0 or game.menu_layer.visible:
			return "Escape must clear selection before opening the menu"
		return ""
	return "No stationary French fleet with two ships"


func _escape(echo := false) -> void:
	var event := InputEventKey.new()
	event.keycode = KEY_ESCAPE
	event.pressed = true
	event.echo = echo
	root.push_input(event)
