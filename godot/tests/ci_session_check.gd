# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var game: Node


func _initialize() -> void:
	call_deferred("_run")


func _run() -> void:
	game = root.get_node("GameSession")
	if not _check_relief_samples():
		printerr("Unexpected ground height at map edge or cell centre")
		quit(1)
		return
	if not _check_settlement_batches():
		printerr("Unexpected settlement visibility or bounds")
		quit(1)
		return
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


func _check_relief_samples() -> bool:
	var pixels := PackedByteArray([0, 1, 2, 90, 0, 1, 2, 110, 0, 1, 2, 130, 0, 1, 2, 150])
	var size := Vector2i(2, 2)
	var heights := AugustusMapRenderer.sample_relief(pixels, size, size, 100.0, 0.5)
	return heights == PackedFloat32Array([0, 0, 5, 5, 10, 15, 15, 20, 25]) \
			and AugustusMapRenderer.sample_relief(pixels, size, Vector2i.ZERO, 100.0, 0.5).is_empty()


func _check_settlement_batches() -> bool:
	var batches := AugustusSettlementBatches.new()
	var rows := batches.tile_rows(game.session, Vector3i.ZERO, false)
	if not rows.is_empty() or not rows.is_read_only() \
			or not is_same(rows, batches.tile_rows(game.session, Vector3i.ZERO, false)):
		return false
	var mesh := MultiMesh.new()
	mesh.transform_format = MultiMesh.TRANSFORM_3D
	mesh.use_custom_data = true
	mesh.mesh = BoxMesh.new()
	var values := PackedFloat32Array()
	values.resize(16)
	var bounds := AABB(Vector3.ZERO, Vector3.ONE)
	var parts := {mesh: [[values, bounds, Rect2(0, 0, 1, 1)]]}
	var far := AABB(Vector3(10, 0, 0), Vector3.ONE)
	batches.set_parts(Vector3i.ZERO, parts, true)
	batches.set_parts(Vector3i.RIGHT, {mesh: [[values, far, Rect2(10, 0, 1, 1)]]}, true)
	var view := Rect2(0, 0, 10, 1)
	batches.flush(view, Rect2())
	if mesh.visible_instance_count != 1 or mesh.custom_aabb != bounds: return false
	var twin := Rect2(10, 0, 1, 1)
	batches.flush(view, twin)
	if mesh.visible_instance_count != 2 or mesh.custom_aabb != bounds.merge(far): return false
	batches.set_parts(Vector3i.ZERO, parts, false)
	batches.flush(view, twin)
	if mesh.visible_instance_count != 1 or mesh.custom_aabb != far: return false
	batches.flush(view, Rect2())
	return mesh.visible_instance_count == 0


func _check_infantry_quotes() -> String:
	var old: Dictionary = game.session.get_recruitment_info(1).offers[0]
	if old.cost != "5.000" or not old.has("expected"):
		return "Missing initial infantry offer"
	if not game.session.get_recruitment_info(4).offers.is_empty():
		return "Foreign recruitment prices are visible"
	var change: Dictionary = await game.dispatch_command("enact_decision", {"decision_id": "raise_prices"})
	if not change.ok:
		return "Inflation decision failed: " + str(change)
	var fresh: Dictionary = game.session.get_recruitment_info(1).offers[0]
	var catalog: Dictionary = game.session.get_macrobuilder_catalog()
	if fresh.cost != "5.125" or catalog.land_units[0].cost != fresh.cost:
		return "Infantry prices did not refresh together"
	var cavalry: Dictionary = game.session.get_recruitment_info(1).offers[1]
	if cavalry.cost != "10.510" or catalog.land_units[1].cost != "10.51":
		return "Cavalry prices did not refresh together"
	var args := {"province_id": 1, "kind": "infantry", "expected": old.expected}
	var stale: Dictionary = await game.dispatch_command("start_recruitment", args)
	if stale.ok or stale.code != "recruitment.stale_quote" or str(stale.message).is_empty():
		return "Old infantry price should fail as stale: " + str(stale)
	var strain: Dictionary = await game.dispatch_command("enact_decision", {"decision_id": "strain"})
	if not strain.ok or fresh.days != 24:
		return "Unexpected initial recruitment duration or failed exhaustion decision"
	args.expected = fresh.expected
	stale = await game.dispatch_command("start_recruitment", args)
	if stale.ok or stale.code != "recruitment.stale_quote":
		return "Changed completion date did not invalidate the offer"
	fresh = game.session.get_recruitment_info(1).offers[0]
	catalog = game.session.get_macrobuilder_catalog()
	if fresh.days != 27 or fresh.cost != "5.125" or catalog.land_units[0].days != fresh.days:
		return "Exhaustion did not update recruitment time independently of price"
	var rows: Dictionary = game.session.get_macrobuilder_rows("land", "infantry", "id", false, 0)
	for row: Dictionary in rows.rows:
		if row.id != 1: continue
		if row.cost != fresh.cost or row.time != fresh.days or row.expected != fresh.expected:
			return "Province and macrobuilder infantry quotes differ"
		args.expected = row.expected
		var hired: Dictionary = await game.dispatch_command("start_recruitment", args)
		return "" if hired.ok else "Fresh infantry quote rejected: " + str(hired)
	return "Missing macrobuilder infantry quote"


func _exercise(directory: String, path: String) -> String:
	var high := AugustusSession.DIRTY_GREAT_POWERS | AugustusSession.DIRTY_RIVALRY | AugustusSession.DIRTY_IDENTITY
	var merged: Dictionary = load("res://ui/runtime/ui_refresh_controller.gd")._merge(
		{"epoch": 1, "domains": high}, {"epoch": 1, "domains": 1 << 62})
	if high != (7 << 30) or merged.domains != (high | (1 << 62)) or (AugustusSession.DIRTY_ALL & high) != high:
		return "Dirty domains lost high bits"
	if not load("res://scenes/game/hud_changes.gd").has_domain(merged, 1 << 62):
		return "HUD lost bit 62"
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
	if not await check_ui_data(self, game.get_player_country()):
		return "Hidden or batched GUI field binding failed"
	if not await check_ui_sources(self, game.session):
		return "Scheduled and direct panel reads disagree at the opening date"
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
	# 开局预存十二个月的毛收入，再结算两个月的净收入。微型剧本没有军事点数支出。
	var opening_mil: int = game.session.get_topbar_summary().mil
	var monthly_mil: int = game.session.get_court_view().powers.mil.monthly
	if monthly_mil <= 0 or opening_mil != monthly_mil * (12 + 2):
		return "Unexpected military reserve: %d at %d per month" % [opening_mil, monthly_mil]
	var charter_mil := opening_mil + 100
	var result: Dictionary = await game.dispatch_command("enact_decision", {"decision_id": "ratify_charter"})
	if not result.ok or game.session.get_topbar_summary().mil != charter_mil:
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
	var current: Dictionary = game.session.inspect_save(path)
	if current.get("error") != "" or current.get("country") != "FRA" or current.get("date") != saved:
		return "Current save not listed with its player and date"
	for suffix in [".old", ".previous", ".future"]:
		var incompatible: String = path + suffix
		var info: Dictionary = game.session.inspect_save(incompatible)
		if info.get("error_key") != "SAVEITEM_UNSAFE_EXPLANTION":
			return "Incompatible save listed as playable: " + suffix
		error = game.load_saved_game(incompatible)
		if error.is_empty() or error != info.error or game.get_clock_state().date != later or game.get_player_country() != "FRA":
			return "Failed load did not preserve the current session: " + suffix
	error = game.load_saved_game(path)
	if not error.is_empty():
		return "Restore failed: " + error
	if game.get_clock_state().date != saved:
		return "Expected rollback from %s to %s, got %s" % [later, saved, game.get_clock_state().date]
	if not game.is_started() or game.get_player_country() != "FRA" or game.session.get_topbar_summary().mil != charter_mil:
		return "Restored session lost player or charter reward"
	if not await _advance(1):
		return "Restored runtime did not advance"
	var prices := await _check_infantry_quotes()
	if not prices.is_empty():
		return prices
	print("Saved %s, advanced to %s, restored and resumed to %s" % [saved, later, game.get_clock_state().date])
	var metrics: String = await load("res://tests/check_performance_metrics.gd").run(self, game, _advance, path)
	if not metrics.is_empty():
		return metrics
	game.clear_game()
	if not game.session.get_parliament_overview().is_empty():
		return "Parliament query retained a country after leaving the game"
	return ""


static func check_ui_sources(tree: SceneTree, session: AugustusSession) -> bool:
	for panel in ["topbar_summary", "trade_panel", "country_missions"]:
		var ticket: Variant = session.call("read_" + panel)
		var direct: Dictionary = session.call("get_" + panel)
		var result: Variant = ticket
		if ticket is Callable:
			var end := Time.get_ticks_msec() + 2000
			result = ticket.call()
			while result == null and Time.get_ticks_msec() < end:
				await tree.process_frame
				result = ticket.call()
		if result != direct:
			return false
	return true


static func check_ui_data(tree: SceneTree, tag: String) -> bool:
	var ui: Control = load("res://ui/runtime/ui_runtime.gd").new()
	tree.root.add_child(ui)
	var spec := load("res://ui/runtime/ui_spec.gd")
	var source := "[Root.GetTag]|[Root.ci_unset_counter.GetValue]"
	var rows := [spec.text("fixed", {"text": "Static"})]
	for i in 24:
		rows.append(spec.text("row%d" % i, {"text": source}))
	ui.open_spec(spec.document("fields", [spec.column("sheet", {}, rows)]))
	var sheet: Control = ui.find_named("sheet")
	var first: RichTextLabel = ui.find_named("row0")
	var last: RichTextLabel = ui.find_named("row23")
	sheet.hide()
	await tree.process_frame
	await tree.process_frame
	var asleep := first.get_parsed_text() == source and last.get_parsed_text() == source
	sheet.show()
	var end := Time.get_ticks_msec() + 2000
	while last.get_parsed_text() != tag + "|0" and Time.get_ticks_msec() < end:
		await tree.process_frame
	var ready: bool = first.get_parsed_text() == tag + "|0" and last.get_parsed_text() == tag + "|0" \
			and ui.find_named("fixed").get_parsed_text() == "Static" and ui.describe_refresh().size() == 1
	ui.free()
	return asleep and ready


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
