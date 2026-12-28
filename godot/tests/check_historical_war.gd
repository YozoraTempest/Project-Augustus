# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var game: Node


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 1:
		printerr("Expected: <EU4 directory>")
		quit(2)
		return
	game = root.get_node("GameSession")
	for scenario: Array in [
		["1776.7.4", "USA", "GBR", "American War of Independence", "cb_independence_war", "defend_capital_independence", 0],
		["1756.5.15", "HAB", "PRU", "Seven Years War", "cb_hre_attacked", "take_province_hre", 264],
	]:
		var error := _check(args[0], scenario)
		game.session.return_to_opening()
		if not error.is_empty():
			printerr("%s: %s" % [scenario[0], error])
			quit(1)
			return
	print("AUGUSTUS_CI_HISTORICAL_WAR_CHECK_OK")
	quit()


func _check(directory: String, scenario: Array) -> String:
	var session: AugustusSession = game.session
	session.set_requested_opening(scenario[0], "")
	var error := session.load_map(directory)
	if not error.is_empty():
		return error
	game.assets.bind_session(session)
	if not game.assets.load_ui_document(directory, "interface/waroverview.gui").ok:
		return "War overview assets unavailable"
	error = session.start_game(scenario[1])
	if not error.is_empty():
		return error
	var province: int = scenario[6]
	if province == 0:
		province = session.get_country_preview(scenario[1]).get("capital", 0)
	var name: String = session.get_province_info(province, false).get("name", "")
	var cb: String = game.assets.localisation_source(scenario[4])
	var goal: String = game.assets.localisation_source(scenario[5])
	if province == 0 or name.is_empty() or cb.is_empty() or goal.is_empty():
		return "Missing province or source text"
	for row: Dictionary in session.get_player_wars():
		if row.target != scenario[2] or row.title != scenario[3]:
			continue
		var war := session.get_war_overview(row.id)
		if war.get("title") != row.title or war.get("cb_name") != cb or war.get("goal_province") != province:
			return "War overview disagrees with the scenario"
		if war.goal_name != goal.replace("$CAPITAL$", name) or str(war.goal_detail).count(name) != 1:
			return "Goal does not identify its province exactly once"
		var page := session.get_ledger_page("wars", "name", false, row.title, 0, 0, 0)
		for entry: Dictionary in page.rows:
			if entry.name == row.title and entry.province == province:
				return ""
		return "Ledger does not locate the same war goal"
	return "Expected active war not found"
