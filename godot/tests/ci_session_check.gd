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
	var high := AugustusSession.DIRTY_GREAT_POWERS | AugustusSession.DIRTY_RIVALRY | AugustusSession.DIRTY_IDENTITY
	var merged: Dictionary = load("res://ui/runtime/ui_refresh_controller.gd")._merge(
		{"epoch": 1, "domains": high}, {"epoch": 1, "domains": 1 << 62})
	if high != (7 << 30) or merged.domains != (high | (1 << 62)) or (AugustusSession.DIRTY_ALL & high) != high:
		return "Dirty domains lost high bits"
	if not load("res://scenes/game/hud_changes.gd").has_domain(merged, 1 << 62):
		return "HUD lost bit 62"
	game.session.set_pure_files(true)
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
	var administration: Dictionary = game.session.get_administration(2, "")
	if administration.get("country") != "FRA" or administration.provinces.size() != 1 or administration.provinces[0].id != 2:
		return "Expected one administrative row for the selected French province"
	if not game.session.get_administration(4, "").is_empty() or not game.session.get_company_province(4).is_empty():
		return "Foreign province exposed private orders"
	if not game.session.get_company_regions(0).get("regions", []).is_empty():
		return "Unexpected company membership at opening"
	var stale_admin: Dictionary = await game.dispatch_command("expand_administration", {})
	if stale_admin.ok:
		return "An administrative command without a current quote succeeded"
	var parliament: Dictionary = game.session.get_parliament_overview()
	if parliament.get("country") != "FRA" or parliament.get("read_only", true) \
			or parliament.get("eligible", true) or parliament.has("seats"):
		return "Expected only the ineligible player identity from the parliament query"
	if not game.session.get_parliament_seat_quote(2).is_empty():
		return "Ineligible parliament returned a provincial seat offer"
	var reform: Dictionary = await game.dispatch_command("enact_celestial_reform", {"id": "charter"})
	if reform.ok or reform.code != "celestial.stale_quote":
		return "Reform without a current imperial offer should be rejected, got " + str(reform)
	for kind: String in ["declare_mandate_war", "demand_mandate"]:
		var unquoted: Dictionary = await game.dispatch_command(kind, {"target": "ENG"})
		if unquoted.ok or unquoted.code != "mandate.stale_quote":
			return "%s without an order should fail as stale, got %s" % [kind, str(unquoted)]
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
	var court: Dictionary = game.session.get_court_view()
	var offers: Array = court.get("advisors", {}).get("rows", [])
	if not court.has("advisors"):
		return "The controlled court has no private roster"
	if offers.size() != 1 or not offers[0].has("order") or offers[0].employed or offers[0].power != "adm":
		return "Expected one affordable ADM candidate, got %d rows" % offers.size()
	var public_court: Dictionary = game.session.get_country_court("FRA")
	if public_court.get("country") != "FRA":
		return "The public court query did not return the requested country"
	if public_court.has("advisors"):
		return "The public court projection exposed the private roster"
	var original: Dictionary = offers[0].order
	var wrong_action: Dictionary = await game.dispatch_command("dismiss_advisor", original)
	if wrong_action.ok or wrong_action.code != "advisor.stale_quote":
		return "Candidate dismissal should fail as stale, got " + str(wrong_action)
	var hired: Dictionary = await game.dispatch_command("hire_advisor", original)
	if not hired.ok:
		return "Valid hire failed: " + str(hired)
	court = game.session.get_court_view()
	offers = court.get("advisors", {}).get("rows", [])
	if (offers.size() != 1 or not offers[0].employed or not offers[0].has("order")
			or offers[0].order.id != original.id or offers[0].power != original.power):
		return "The same day court did not replace the hire offer with a dismissal"
	var fired: Dictionary = await game.dispatch_command("dismiss_advisor", offers[0].order)
	if not fired.ok:
		return "A valid dismissal was rejected: " + str(fired)
	var stale: Dictionary = await game.dispatch_command("hire_advisor", original)
	if stale.ok or stale.code != "advisor.stale_quote":
		return "Retired hire should fail as stale, got " + str(stale)
	offers = game.session.get_court_view().get("advisors", {}).get("rows", [])
	if (offers.size() != 1 or offers[0].employed or not offers[0].has("order")
			or offers[0].order.id == original.id or offers[0].power != original.power):
		return "The vacant office has no replacement offer"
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
