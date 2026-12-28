# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 1 or not DirAccess.dir_exists_absolute(args[0]):
		printerr("SKIPPED / NOT RUN (missing game dir)")
		quit(2)
		return
	var game := root.get_node("GameSession")
	var error: String = game.load_game(args[0])
	if error.is_empty():
		error = game.start_game("POR")
	if error.is_empty():
		error = _check(game.session, args[0])
	if game.is_started():
		game.clear_game()
	await process_frame
	if not error.is_empty():
		printerr(error)
		quit(1)
		return
	print("AUGUSTUS_CI_HISTORICAL_LEADERS_CHECK_OK")
	quit()


func _check(session: AugustusSession, directory: String) -> String:
	var fleet: Dictionary = {}
	for row: Dictionary in session.get_fleets():
		if row.explorer and not str(row.get("admiral_name", "")).is_empty():
			fleet = row
			break
	if not fleet.has("admiral_stats") or fleet.has("explorer_cost"):
		return "Portugal needs a named opening explorer with no second recruitment offer"
	var army: Dictionary = {}
	for row: Dictionary in session.get_player_outliner().armies:
		army = session.get_army_info(row.id)
		if army.has("general_name"):
			break
	if not army.has("general_stats"):
		return "Missing opening army commander"
	var found := false
	for entry: Dictionary in session.get_general_options(army.id).generals:
		if entry.name == fleet.admiral_name:
			return "A naval officer appeared in the army roster"
		if entry.name == army.general_name:
			if str(entry.name).ends_with(" %d" % entry.id):
				return "The opening commander still has a generated number instead of a historical name"
			for stat: String in ["fire", "shock", "maneuver", "siege"]:
				if entry[stat] != army.general_stats[stat]:
					return "Army and roster disagree on " + stat
			found = true
	if not found:
		return "The deployed general is absent from the army roster"
	var land: Control = load("res://scenes/game/binders/eu4_army_view.gd").new()
	root.add_child(land)
	land.setup(directory)
	land.present(army.id)
	var sea: Control = load("res://scenes/game/binders/eu4_fleet_view.gd").new()
	root.add_child(sea)
	sea.setup(directory)
	var fleets := {}
	fleets[fleet.id] = fleet
	sea.present(fleet.id, fleets)
	var shown := _shows(land, army.general_name) and _shows(sea, fleet.admiral_name)
	land.free()
	sea.free()
	return "" if shown else "A deployed commander's name was replaced on the unit card"


func _shows(panel: Control, leader: String) -> bool:
	for label: RichTextLabel in panel.find_children("*", "RichTextLabel", true, false):
		if label.is_visible_in_tree() and label.get_parsed_text() == leader:
			return true
	return false
