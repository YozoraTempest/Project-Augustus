# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 2:
		printerr("Expected: <EU4 directory> <country with two posted merchants>")
		quit(2)
		return
	var game := root.get_node("GameSession")
	var error: String = game.load_game(args[0])
	if error.is_empty():
		error = game.start_game(args[1])
	if error.is_empty():
		error = await _check_travel(game)
	if game.is_started():
		game.clear_game()
	if not error.is_empty():
		printerr(error)
		quit(1)
		return
	print("AUGUSTUS_MERCHANT_TRAVEL_OK")
	quit()


func _check_travel(game: Node) -> String:
	var initial: Dictionary = game.session.get_trade_panel()
	var posts: Array = initial.rows.filter(func(row: Dictionary) -> bool: return "recall" in row.actions)
	if posts.size() < 2:
		return "Choose a country with two posted merchants"
	var merchants: Array = game.session.get_player_outliner_merchants()
	for row: Dictionary in initial.rows:
		for field in ["current_power", "total_power", "value"]:
			if not row[field].is_valid_float():
				return "Missing local trade %s at %s" % [field, row.id]
		if row.mission == "":
			continue
		var slot: int = initial.merchant_nodes.find(row.id)
		var amount: String = row.transferred if row.mission == "steer" else row.collection
		if slot < 0 or slot >= merchants.size() or not amount.is_valid_float() \
				or not merchants[slot].amount.is_valid_float() or not is_equal_approx(float(amount), float(merchants[slot].amount)):
			return "Trade panel and merchant outliner disagree at " + row.id
	var source: String = posts[0].id
	var recalled: String = posts[1].id
	var destination: Dictionary
	for row: Dictionary in initial.rows:
		if "collect" in row.actions and row.get("travel_days", {}).get(source, 0) > 0:
			destination = row
			break
	if destination.is_empty():
		return "Choose a country with another reachable trade node"
	var order: Dictionary = await game.dispatch_command("set_merchant",
		{"source": source, "node": destination.id, "mode": "collect"})
	if not order.ok:
		return order.message
	var recall: Dictionary = await game.dispatch_command("recall_merchant", {"node": recalled})
	if not recall.ok:
		return recall.message
	var panel: Dictionary = game.session.get_trade_panel()
	if source in panel.merchant_nodes or recalled in panel.merchant_nodes or destination.id in panel.merchant_nodes:
		return "Traveling merchants appeared as posted"
	if panel.free_merchants != initial.free_merchants:
		return "A merchant became available before arrival"
	var posting := false
	var returning := false
	for journey: Dictionary in panel.merchant_journeys:
		if journey.from == source and journey.node == destination.id:
			posting = journey.days == destination.travel_days[source]
		if journey.from == recalled and journey.node == "":
			returning = journey.days > 0 and journey.days == posts[1].travel_days[""]
	if not posting or not returning:
		return "Reassignment or recall did not match the quoted travel time"
	for row: Dictionary in panel.rows:
		if row.id == destination.id and row.actions.is_empty() and row.mission == "":
			return ""
	return "A second merchant could be assigned before arrival"
