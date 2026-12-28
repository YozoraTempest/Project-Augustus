# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var game: Node
var session: AugustusSession


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.is_empty():
		printerr("Expected: <EU4 directory>")
		quit(2)
		return
	game = root.get_node("GameSession")
	var error: String = game.load_game(args[0])
	if error.is_empty():
		error = game.start_game("FRA")
	if error.is_empty():
		session = game.session
		error = await _check_envoys()
	if game.is_started():
		game.clear_game()
	await process_frame
	if not error.is_empty():
		printerr(error)
		quit(1)
		return
	print("AUGUSTUS_CI_ENVOY_OUTLINER_CHECK_OK")
	quit()


func _check_envoys() -> String:
	for key in ["diplomacy.diplomats", "trade.merchants"]:
		if session.get_tooltip(key, {}).get("text", "").is_empty():
			return "Missing player tooltip: " + key
		if not session.get_tooltip(key, {"scope": "country:ENG", "observer": "ENG"}).is_empty():
			return "Foreign envoy detail exposed: " + key
	var before := session.get_topbar_summary()
	for action in ["StartNetwork", "RecallNetwork"]:
		var request := {"kind": "covert_targets", "target": "ENG", "action": action}
		var rows: Array = session.get_commerce_view(JSON.stringify(request)).get("actions", [])
		if rows.is_empty() or not rows[0].available:
			return "Missing espionage quote: " + action
		var result: Dictionary = await game.dispatch_command(rows[0].kind, rows[0].order)
		if not result.ok:
			return "Order rejected: " + action
		var free := 0
		var assigned := false
		for row: Dictionary in session.get_player_outliner().diplomats:
			if row.status == "ENVOY_FREE":
				free += 1
			elif action == "StartNetwork" and row.status == "BUILDSPYNETWORKTITLE":
				assigned = row.province > 0 and not row.destination.is_empty() \
					and session.get_tooltip("diplomacy.diplomats", {}).text.contains(row.destination)
			elif action == "RecallNetwork" and row.status == "RETURNING":
				assigned = game.date_stamp(row.arrives_on) > game.date_stamp(before.date)
		if not assigned or free != before.diplomats_available - 1 or free != session.get_topbar_summary().diplomats_available:
			return "Diplomat missing or counted twice: " + action
	var panel := session.get_trade_panel()
	if panel.merchant_nodes.size() < 2:
		return "Expected two French merchant postings"
	var source: String = panel.merchant_nodes[0]
	var target := ""
	for node: Dictionary in panel.rows:
		if "collect" in node.actions and node.get("travel_days", {}).has(source):
			target = node.id
			break
	if target.is_empty():
		return "Expected a reachable new trading post"
	var move_order := {"source": source, "node": target, "mode": "collect"}
	var move_result: Dictionary = await game.dispatch_command("set_merchant", move_order)
	var recall_result: Dictionary = await game.dispatch_command("recall_merchant", {"node": panel.merchant_nodes[1]})
	if not move_result.ok or not recall_result.ok:
		return "Merchant reassignment or recall rejected"
	var traveling := []
	var idle := 0
	var tip: String = session.get_tooltip("trade.merchants", {}).text
	for row: Dictionary in session.get_player_outliner_merchants():
		if row.id < 0:
			idle += 1
		elif row.has("arrives_on"):
			if not row.amount.is_empty() or row.province <= 0 or row.destination.is_empty() \
					or not tip.contains(row.destination) or game.date_stamp(row.arrives_on) <= game.date_stamp(before.date):
				return "Incorrect merchant destination, income or arrival"
			traveling.append(row.status)
	if not ("ENVOY_TRAVELING" in traveling and "RETURNING" in traveling) \
			or idle != before.merchants_available or idle != session.get_topbar_summary().merchants_available:
		return "A traveling merchant was lost or counted free"
	return ""
