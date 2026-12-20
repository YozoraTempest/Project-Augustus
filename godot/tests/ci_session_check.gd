# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var game: Node


func _initialize() -> void:
	call_deferred("_run")


func _run() -> void:
	game = root.get_node("GameSession")
	var args := OS.get_cmdline_user_args()
	var failure := await _exercise(args[0], args[1])
	if game.is_started():
		game.clear_game()
	await process_frame
	if not failure.is_empty() or game.is_started():
		printerr(failure if not failure.is_empty() else "Runtime still active after clear_game")
		quit(1)
		return
	print("AUGUSTUS_CI_SESSION_CHECK_OK")
	quit(0)


func _exercise(directory: String, path: String) -> String:
	var error: String = game.load_game(directory)
	if not error.is_empty():
		return "Opening failed: " + error
	if game.session.get_start_date() != "1444.11.11" or game.bookmarks.size() != 2 \
			or game.bookmarks[0].name != "MINI_OPENING" or not game.bookmarks[0].default:
		return "Unexpected opening date or bookmarks"
	game.bookmark_index = 0
	game.custom_date = false
	error = game.start_game("FRA")
	if not error.is_empty() or not game.is_started() or game.get_player_country() != "FRA":
		return "Starting FRA failed: " + error
	if game.session.get_opening_bookmark() != "MINI_OPENING" or game.get_clock_state().date != "1444.11.11":
		return "Runtime did not start at the default bookmark"
	var parliament: Dictionary = game.session.get_parliament_overview()
	if parliament.get("country") != "FRA" or parliament.get("read_only", true) \
			or parliament.get("eligible", true) or parliament.has("seats"):
		return "Expected only the ineligible player identity from the parliament query"
	if not game.session.get_parliament_seat_quote(2).is_empty():
		return "Ineligible parliament returned a provincial seat offer"
	var denied: Dictionary = await game.dispatch_command("assign_parliament_seat", {"province_id": 2})
	if denied.ok or denied.code != "parliament.stale_quote":
		return "Seat assignment without an offer was not rejected by the bridge"
	var start: Dictionary = await game.dispatch_command("start_parliament_debate", {"issue_id": "quay"})
	if start.ok or start.code != "parliament.stale_quote":
		return "Debate started without a current issue quote"
	var concession: Dictionary = await game.dispatch_command("concede_parliament_seat", {"province_id": 2, "bribe_id": "favor"})
	if concession.ok or concession.code != "parliament.stale_quote":
		return "Concession accepted without a current seat offer"
	if game.session.get_topbar_summary().mil != 0:
		return "Expected zero initial military power"
	var result: Dictionary = await game.dispatch_command("enact_decision", {"decision_id": "ratify_charter"})
	if not result.ok or game.session.get_topbar_summary().mil != 100:
		return "Charter did not grant 100 military power: " + str(result)
	if not await _advance(4):
		return "Clock did not advance before save"
	var saved: String = game.get_clock_state().date
	error = await game.save_game(path)
	if not error.is_empty():
		return "Save failed: " + error
	if not await _advance(5):
		return "Clock did not advance beyond save"
	var later: String = game.get_clock_state().date
	if game.date_stamp(later) <= game.date_stamp(saved):
		return "Expected a date later than " + saved
	error = game.load_saved_game(path)
	if not error.is_empty():
		return "Restore failed: " + error
	if game.get_clock_state().date != saved:
		return "Expected rollback from %s to %s, got %s" % [later, saved, game.get_clock_state().date]
	if not game.is_started() or game.get_player_country() != "FRA" or game.session.get_topbar_summary().mil != 100:
		return "Restored session lost player or charter reward"
	if not await _advance(1):
		return "Restored runtime did not advance"
	print("Saved %s, advanced to %s, restored and resumed to %s" % [saved, later, game.get_clock_state().date])
	game.clear_game()
	if not game.session.get_parliament_overview().is_empty():
		return "Parliament query retained a country after leaving the game"
	return ""


func _advance(days: int) -> bool:
	# Count distinct published dates and wait for the pause receipt before saving.
	var previous: String = game.get_clock_state().date
	game.set_game_speed(4)
	if game.get_clock_state().paused:
		game.toggle_pause()
	var deadline := Time.get_ticks_msec() + 15000
	while Time.get_ticks_msec() < deadline:
		await process_frame
		var clock: Dictionary = game.get_clock_state()
		if days == 0:
			if clock.paused:
				return true
		elif game.date_stamp(clock.date) > game.date_stamp(previous):
			previous = clock.date
			days -= 1
			if days == 0:
				game.toggle_pause()
	return false
