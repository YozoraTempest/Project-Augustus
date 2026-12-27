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
		error = game.start_game("TUR")
	if error.is_empty():
		error = await _check(game)
	if game.is_started():
		game.clear_game()
	await process_frame
	if not error.is_empty():
		printerr(error)
		quit(1)
		return
	print("AUGUSTUS_CI_ADVISOR_INDICATORS_CHECK_OK")
	quit()


func _check(game: Node) -> String:
	var info: Dictionary = game.session.get_country_culture_info()
	if info.get("primary_culture") == null:
		return "Missing primary culture"
	var cultures: Array = [info.primary_culture]
	cultures.append_array(info.accepted_cultures)
	cultures.append_array(info.non_accepted_cultures)
	var frames := {"primary": 5, "accepted": 4, "same_group": 3, "other_group": 2}
	var accepted := false
	var candidate := {}
	for row: Dictionary in game.session.get_court_view().get("advisors", {}).get("rows", []):
		for culture: Dictionary in cultures:
			if not row.heritage.contains(culture.name):
				continue
			var level: String = culture.acceptance_level
			if row.culture_frame != frames[level]:
				return "Wrong %s indicator for %s: %d" % [level, row.key, row.culture_frame]
			if level == "accepted":
				accepted = true
			if level == "primary" and not row.employed and row.has("order"):
				candidate = row
			break
	if candidate.is_empty() or not accepted:
		return "Expected an affordable primary-culture candidate and an accepted minority"
	var hired: Dictionary = await game.dispatch_command("hire_advisor", candidate.order)
	if not hired.ok:
		return "Hire failed: " + str(hired)
	for row: Dictionary in game.session.get_court_view().get("advisors", {}).get("rows", []):
		if row.key == candidate.key and row.employed:
			return "" if row.culture_frame == 5 else "Hired advisor lost the gold star"
	return "Hired advisor missing from the court"
