# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const REVOLUTION := ["cb_spread_the_revolution", "cb_crush_the_revolution"]
var revolutionary: bool = false
const CAUSES := REVOLUTION + ["cb_trade_conflict", "cb_spy_discovered", "cb_support_rebels",
	"cb_force_tributary_mission", "cb_ottoman_subjugation_war", "cb_spread_the_true_faith"]

var selected: Array[Dictionary] = []
var rows: Array[Dictionary] = []
var quote: Dictionary = {}
var order: Dictionary = {}
var gold := false
var land := false

func clear() -> void:
	selected.clear()
	_reset_reply()

func _reset_reply() -> void:
	rows.clear()
	quote = {}
	order = {}
	gold = false
	land = false

func toggle(term: Dictionary) -> void:
	if term in selected:
		selected.erase(term)
	else:
		if revolutionary:
			selected.clear()
		selected.append(term)
	_reset_reply()

func read(backend: AugustusSession, target: String, war_id: int, offer: bool, terms: Dictionary) -> Dictionary:
	_reset_reply()
	var request: Dictionary = {"kind": "covert_peace", "target": target, "war_id": war_id,
		"offer": offer, "selected": selected, "provinces": Array(terms.provinces), "ducats_loans": int(terms.ducats_loans)}
	if revolutionary:
		request.kind = "revolution_peace"
		request.selected = null if selected.is_empty() else selected[0].id
	var data: Dictionary = backend.get_commerce_view(JSON.stringify(request))
	var summary: Dictionary = data.get("summary", {})
	if summary.is_empty() or str(summary.get("target", "")) != target:
		quote = {"ok": false, "can_send": false, "reason": tr("AUG_ORDER_UNAVAILABLE")}
		return quote
	gold = bool(summary.gold)
	land = bool(summary.land)
	quote = summary.quote
	quote.loan_cost_milli = int(summary.get("loan_cost_milli", 5000))
	for row: Dictionary in data.actions:
		if row.id == "submit":
			order = row.get("order", {})
			if revolutionary and not order.is_empty():
				order["revolution"] = true
			continue
		var term: Dictionary = row.term
		row.key = JSON.stringify(term)
		row.title = title(term)
		rows.append(row)
	if not selected.is_empty() and order.is_empty():
		quote.can_send = false
	return quote

func title(term: Dictionary) -> String:
	var label: String = tr("AUG_" + str(term.id).to_upper())
	if term.has("faction"):
		return "%s · #%d" % [label, int(term.faction)]
	if term.has("province"):
		return "%s · #%d" % [label, int(term.province)]
	if term.has("subject"):
		return "%s · %s" % [label, str(term.subject)]
	return label

func configure(button: Button, item: Dictionary, refresh: Callable) -> void:
	button.toggle_mode = true
	button.set_pressed_no_signal(bool(item.active))
	button.disabled = not bool(item.active) and not bool(item.get("selectable", false))
	GameSession.ui_tooltip_manager.set_text_tooltip(button, str(item.title) + "\n" + str(item.get("reason", "")), "")
	button.set_meta("covert_term", item.term)
	if not button.has_meta("covert_bound"):
		button.set_meta("covert_bound", true)
		button.pressed.connect(func() -> void:
			var choice: Dictionary = button.get_meta("covert_term")
			toggle(choice)
			refresh.call_deferred())

func fallback(runtime: UiRuntime, send: Callable, cancel: Callable, switch: Callable, cash: Callable, reset: Callable) -> void:
	runtime.open_spec(UiSpec.document("peace_terms", [UiSpec.panel("treaty", {"gap": 8}, [
		UiSpec.text("war_name"), UiSpec.text("warscore"),
		UiSpec.row("sides", {}, [UiSpec.button("demand", {"text": tr("AUG_TREATY_DEMAND")}),
			UiSpec.button("offer", {"text": tr("AUG_TREATY_OFFER")})]),
		UiSpec.list("options", {"min_size": Vector2(480, 300)}),
		UiSpec.text("summary"), UiSpec.row("terms", {}, [
			UiSpec.button("minus", {"text": "− ¤"}), UiSpec.button("plus", {"text": "+ ¤"}),
			UiSpec.button("clear", {"text": tr("AUG_TREATY_CLEAR")}),
			UiSpec.button("send", {"text": tr("AUG_TREATY_SEND")}),
			UiSpec.button("close", {"text": tr("AUG_SCRIPT_CLOSE")})])
	])], {"term": UiSpec.button("select")}))
	var view: UiView = runtime.view
	view.bind_button("send", send)
	view.bind_button("close", cancel)
	view.bind_button("clear", reset)
	view.bind_button("demand", switch.bind(false))
	view.bind_button("offer", switch.bind(true))
	view.bind_button("plus", cash.bind(1))
	view.bind_button("minus", cash.bind(-1))

func render_fallback(view: UiView, info: Dictionary, terms: Dictionary, refresh: Callable) -> void:
	view.set_text("war_name", str(info.target_name))
	view.set_text("warscore", "%.2f / %.2f" % [float(quote.get("cost_milli", 0)) / 1000.0, float(info.score_milli) / 1000.0])
	view.set_text("summary", "%s ¤   %s" % [str(quote.get("ducats", 0)), str(quote.get("reason", ""))])
	view.set_disabled("send", not bool(quote.get("can_send", false)))
	view.set_tooltip("send", str(quote.get("send_error", "")))
	view.set_disabled("minus", int(terms.ducats_loans) == 0)
	view.set_disabled("plus", not gold or int(terms.ducats_loans) == 5)
	view.bind_keyed_list("options", "term", rows, "key", func(row: Control, item: Dictionary, _fresh: bool) -> void:
		var button: Button = row as Button
		if button == null:
			button = view.get_control_in(row, "select") as Button
		button.text = "%s   %.2f" % [str(item.title), float(item.get("cost_milli", 0)) / 1000.0]
		configure(button, item, refresh))
