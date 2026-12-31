# SPDX-License-Identifier: GPL-3.0-only
class_name EconomyViewBinder
extends Control

signal close_requested

const ORIGINAL := "interface/countryeconomyview.gui"
const ART := preload("res://scenes/game/binders/eu4_economy_art.gd")
const STOCK_DIALOG := preload("res://scenes/save/stock_dialog.gd")
const INCOME := {"monthly_tax": "INCOMETAX", "monthly_production": "INCOMEPROD", "monthly_trade": "INCOMETRADE", "vassal_income": "INCOMEVASSAL"}
const EXPENSES := {"advisor_salaries": "EXPENSECOURT", "state_maintenance": "EXPENSE_STATE_MAINTENANCE", "base_army_maintenance": "BASE_MAINTENANCE", "excess_army_maintenance": "ARMY_MAINTENANCE_OVERFORCE",
	"missionary_maintenance": "MISSIONARIESMAINTENANCE",
	"army_reinforcement": "MODIFIER_REINFORCE_COST", "naval_maintenance": "EXPENSEFM", "fort_maintenance": "EXPENSEFORTM", "colony_maintenance": "COLONIESMAINTENANCE", "loan_interest": "EXPENSEINTEREST", "vassal_fee": "EXPENSEDIPLOMATIC"}
const MAINTENANCE_LABELS := {
	"base": ["BASE", "AUG_CELESTIAL_BASE"],
	"distance": ["AGGRESSIVE_EXPANSION_DISTANCE_MODIFIER", "AUG_STATE_DISTANCE"],
	"continent": ["CONTINENT", "AUG_STATE_CONTINENT"],
	"culture": ["CULTURE", "AUG_STATE_CULTURE"],
	"capital_state": ["in_capital_state", "AUG_STATE_CAPITAL"],
	"modifiers": ["STATE_MAINTENANCE_MODIFIER", "AUG_STATE_MODIFIERS"],
	"inflation": ["inflation", "AUG_STATE_INFLATION"],
}
const LOAN_PANEL := "countryeconomyview_repayloan"

var runtime: UiRuntime
var view: UiView
var _refresh_id := 0
var _original := false
var _bankruptcy_dialog: Window
var _bankruptcy_pending := false


func setup(directory: String, shell_origin: Variant = null) -> void:
	if view != null:
		return
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	runtime = UiRuntime.new()
	add_child(runtime)
	_original = _open_original(directory, shell_origin)
	if not _original:
		_open_fallback()
	view = runtime.view
	var balance := "balance" if _original else "monthly_balance"
	var income := "incomes_total" if _original else "total_income"
	var expense := "expenses_total" if _original else "total_expense"
	var bankruptcy := "go_bankrupt" if _original else "declare_bankruptcy"
	view.set_tooltip_ref(balance, "finance.balance")
	view.set_tooltip_ref(income, "finance.income")
	view.set_tooltip_ref(expense, "finance.expenses")
	if not _original:
		view.set_tooltip_ref("treasury", "finance.treasury")
	view.set_tooltip_ref("take_loan", "finance.loan")
	view.set_tooltip_ref(bankruptcy, "finance.bankruptcy")
	view.bind_button("take_loan", _submit.bind("take_loan", {}))
	view.bind_button(bankruptcy, _confirm_bankruptcy)
	view.bind_button("close_button", _close)
	if _original:
		view.set_tooltip_ref("repay_loan", "finance.repay_loan")
		if view.has_control("raise_wartaxes"):
			view.bind_button("raise_wartaxes", _toggle_war_taxes)
			view.note_read_source("get_country_economy_info", ["raise_wartaxes"])
		view.bind_button("repay_loan", view.set_visible.bind(LOAN_PANEL, true))
		view.bind_button("back_button", view.set_visible.bind(LOAN_PANEL, false))
		visibility_changed.connect(_close_loans_when_hidden)
	view.note_read_source("get_country_economy_info", ["incomes_total", "total_income", "balance", "monthly_balance", "take_loan", "loans_listbox", "loans_list"])
	_refresh_id = GameSession.ui_refresh.register(self, [self, view.root], _matches_commit, _refresh)


func _close() -> void:
	if close_requested.has_connections():
		close_requested.emit()
	else:
		hide()


func _matches_commit(change: Dictionary) -> bool:
	return change.get("date_changed", false) or (int(change.get("domains", 0)) & ~AugustusSession.DIRTY_CLOCK) != 0


func _refresh(_change: Dictionary) -> void:
	var economy: Dictionary = GameSession.session.get_country_economy_info(GameSession.get_player_country())
	economy.balance_negative = economy.get("in_deficit", false)
	if _original:
		if view.has_control("raise_wartaxes"):
			var enabled := bool(economy.get("war_taxes_enabled", false))
			view.set_disabled("raise_wartaxes", not economy.has("war_taxes_enabled"))
			view.set_sprite_frame("raise_wartaxes", 2 if enabled else 1)
			var action := _loc("CV_STOP_WARTAX_DIALOG_TITLE" if enabled else "CV_RAISE_WARTAX_DIALOG_TITLE")
			view.set_tooltip("raise_wartaxes", "%s
%s  %d" % [action, _loc("MILITARY_POWER"), economy.get("war_taxes_monthly_mil", 0)])
		ART.present_totals(view, economy)
		view.bind_keyed_list("incomes_listbox", "budget_entry", ART.budget_rows(ART.INCOME, economy), "id", _bind_budget_row)
		view.bind_keyed_list("expenses_listbox", "budget_entry", _expense_rows(economy), "id", _bind_budget_row)
		view.set_sprite_frame("balance_icon", 2 if economy.balance_negative else 1)
		view.set_disabled("repay_loan", int(economy.get("loans_count", 0)) == 0)
	else:
		for field: String in ["treasury", "total_income", "total_expense", "monthly_balance", "loan_size"]:
			view.set_text(field, str(economy.get(field, "—")))
		view.bind_keyed_list("income_rows", "budget_entry", _budget_rows(INCOME, economy), "id", _bind_budget_row)
		view.bind_keyed_list("expense_rows", "budget_entry", _expense_rows(economy), "id", _bind_budget_row)
	view.set_disabled("take_loan", not economy.get("can_take_loan", false))
	view.set_disabled("go_bankrupt" if _original else "declare_bankruptcy", not economy.get("can_declare_bankruptcy", false))
	view.bind_keyed_list("loans_listbox" if _original else "loans_list", "loan_entry", economy.get("loans", []), "id", _bind_loan_row)
	var slider := view.get_control("slider" if _original else "maintenance_slider") as Slider
	if slider != null:
		_present_slider(slider, int(economy.get("army_maintenance_permille", 0)))


func _present_slider(slider: Slider, value: int) -> void:
	slider.set_meta("ui_read_sources", {"query": "get_country_economy_info", "field": "army_maintenance_permille"})
	var drag: Dictionary = slider.get_meta("economy_drag", {})
	if drag.is_empty():
		drag.active = false
		slider.set_meta("economy_drag", drag)
		slider.drag_started.connect(func() -> void: drag.active = true)
		slider.drag_ended.connect(func(changed: bool) -> void:
			drag.active = false
			if changed:
				_maintenance_changed(slider.value))
		slider.value_changed.connect(func(amount: float) -> void:
			if not drag.active:
				_maintenance_changed(amount))
	if not drag.active:
		slider.set_value_no_signal(value)


func _toggle_war_taxes() -> void:
	var economy: Dictionary = GameSession.session.get_country_economy_info(GameSession.get_player_country())
	if economy.has("war_taxes_enabled"):
		await _submit("set_war_taxes", {"active": not economy.war_taxes_enabled, "monthly_mil": economy.war_taxes_monthly_mil})


func _maintenance_changed(value: float) -> void:
	await _submit("set_army_maintenance", {"ratio_permille": roundi(value)})


func toggle() -> void:
	visible = not visible


func motion_definition() -> Control:
	return runtime.focus if _original else null


func _open_original(directory: String, shell_origin: Variant) -> bool:
	if directory.is_empty():
		return false
	var loaded := GameSession.assets.load_ui_document(directory, ORIGINAL)
	if not loaded.ok or not loaded.document.templates.has("countryeconomyview"):
		return false
	var document: Dictionary = loaded.document.duplicate()
	document.roots = [document.templates.countryeconomyview]
	document.coordinate_space = "baseline_1080"
	var slider_spec: Dictionary = document.templates.get(ART.SLIDER_TEMPLATE, {})
	if slider_spec.is_empty():
		return false
	document.templates = document.templates.duplicate()
	document.templates[ART.SLIDER_TEMPLATE] = ART.SCROLLBAR.with_parts(slider_spec)
	GameSession.ui_font_cache.use_directory(directory)
	runtime.open_spec(document, GameSession.ui_font_cache)
	runtime.source_file = ORIGINAL
	runtime.show_window("countryeconomyview")
	var candidate := runtime.view
	var complete := _has_slots(candidate, candidate.root, ["countryeconomyview", LOAN_PANEL,
		"incomes_total", "expenses_total", "balance", "take_loan_sum", "take_loan",
		"go_bankrupt", "repay_loan", "back_button", "close_button"])
	for name in ["incomes_listbox", "expenses_listbox", "loans_listbox"]:
		if not candidate.get_control(name) is ScrollContainer:
			candidate.diagnostics.missing_control(name)
			complete = false
	var budget := runtime.top_level_template("countryeconomyview_listitem")
	var loan := runtime.top_level_template("countryeconomyview_loanrepayitem")
	var slider := runtime.top_level_template("countryeconomyview_listitem_slider")
	if not _has_slots(candidate, budget, ["name", "value2", "value"]):
		complete = false
	if not _has_slots(candidate, loan, ["loan_amount_interest", "loan_expire", "pay_button"]):
		complete = false
	if candidate.get_control_in(slider, "slider") == null:
		candidate.diagnostics.missing_control("slider")
		complete = false
	if not complete:
		return false
	var background := candidate.get_control("background") as TextureRect
	if background == null or background.texture == null:
		return false
	# 国家页宿主以底图左上角为原点；原窗口保留脚本声明的动效位移。
	var own_origin := runtime.focus.position + background.position
	runtime.focus.position -= shell_origin if shell_origin is Vector2 else own_origin
	size = (runtime.focus.position + background.position + background.size).max(background.size)
	ART.finish_window(candidate)
	ART.prepare_loan_list(candidate, loan)
	candidate.alias_template("budget_entry", budget)
	candidate.alias_template("loan_entry", loan)
	candidate.set_visible(LOAN_PANEL, false)
	return true


func _has_slots(candidate: UiView, scope: Control, names: Array[String]) -> bool:
	var complete := true
	for name in names:
		if candidate.get_control_in(scope, name) == null:
			candidate.diagnostics.missing_control(name)
			complete = false
	return complete


static func _budget_rows(labels: Dictionary, data: Dictionary) -> Array:
	var rows: Array = []
	for key: String in labels:
		var value: Variant = data.get(key)
		var label := _loc(labels[key]).get_slice(":", 0) if key == "excess_army_maintenance" else _loc(labels[key])
		rows.append({"id": key, "label": label, "value": "—" if value == null else str(value), "_ver": value})
	return rows


func _expense_rows(data: Dictionary) -> Array:
	var rows := ART.budget_rows(ART.EXPENSES, data) if _original else _budget_rows(EXPENSES, data)
	for item: Dictionary in rows:
		if item.id != ("EXPENSE_STATE_MAINTENANCE" if _original else "state_maintenance"):
			continue
		var last: Variant = data.get("last_state_maintenance")
		item.previous = "—" if last == null else str(last)
		item.value = data.get("state_maintenance")
		item.supported = true
		var lines := PackedStringArray()
		if last != null:
			lines.append("%s   %s" % [data.last_settlement_month, item.previous])
		if data.has("maintenance_month"):
			lines.append("%s   ≈ %s" % [data.maintenance_month, item.value])
		var parts: Dictionary = data.get("state_maintenance_parts", {})
		for key: String in MAINTENANCE_LABELS:
			if not parts.has(key):
				continue
			var labels: Array = MAINTENANCE_LABELS[key]
			var label := _loc(labels[0]).strip_edges()
			if label.is_empty() or label == labels[0]:
				label = GameSession.session.lobby_text(labels[1])
			lines.append("%s   %s" % [label, parts[key]])
		item.tip = "\n".join(lines)
		item._ver = [item.value, item.previous, item.tip]
		break
	return rows


func _bind_budget_row(row: Control, item: Dictionary, is_new: bool) -> void:
	if _original:
		ART.bind_budget_row(view, row, item, is_new)
		if item.has("previous"):
			view.set_text_in_any(row, ["value2"], "(%s)" % item.previous)
		return
	view.set_text_in_any(row, ["name"], item.label)
	if item.has("previous"):
		view.set_text_in_any(row, ["value"], "%s → %s" % [item.previous, item.value])
		row.tooltip_text = item.tip
		row.mouse_filter = Control.MOUSE_FILTER_PASS
	else:
		view.set_text_in_any(row, ["value"], item.value)
	if is_new and row is not Container:
		row.custom_minimum_size.y = row.size.y


func _bind_loan_row(row: Control, loan: Dictionary, is_new: bool) -> void:
	row.set_meta("loan_id", loan.id)
	if is_new:
		if _original:
			ART.prepare_loan_row(row)
		view.bind_button_in_any(row, ["pay_button", "repay"], _repay.bind(row))
		if row is not Container:
			row.custom_minimum_size.y = row.size.y
	view.set_disabled_in_any(row, ["pay_button", "repay"], not loan.can_repay)
	ART.present_loan(view, row, loan)


func _repay(row: Control) -> void:
	await _submit("repay_loan", {"loan_id": row.get_meta("loan_id")})


func _submit(kind: String, args: Dictionary) -> void:
	if view.has_control("command_error"):
		view.set_text("command_error", "")
	var epoch: int = GameSession.session.get_ui_read_version().epoch
	var result := await GameSession.dispatch_command(kind, args)
	if epoch != int(GameSession.session.get_ui_read_version().epoch):
		return
	if result.get("ok", false):
		GameSession.ui_refresh.request(_refresh_id)
	else:
		_show_error(str(result.get("error_code", "")), str(result.get("message", "")))


func _close_loans_when_hidden() -> void:
	if not is_visible_in_tree():
		view.set_visible(LOAN_PANEL, false)


func _show_error(_code: String, message: String) -> void:
	if view.has_control("command_error"):
		view.set_text("command_error", message)


func _confirm_bankruptcy() -> void:
	if is_instance_valid(_bankruptcy_dialog) or _bankruptcy_pending:
		return
	var title := _loc("CV_GO_BANKRUPT_TITLE")
	var message := _loc("VOLUNTEER_BANKRUPT")
	_bankruptcy_dialog = STOCK_DIALOG.open(self, title, message, _declare_bankruptcy,
		func() -> void: _bankruptcy_dialog = null)
	if _bankruptcy_dialog != null:
		return
	var dialog := ConfirmationDialog.new()
	_bankruptcy_dialog = dialog
	dialog.title = title
	dialog.dialog_text = message
	dialog.ok_button_text = _loc("OK")
	dialog.cancel_button_text = _loc("CANCEL")
	add_child(dialog)
	dialog.visibility_changed.connect(func() -> void:
		if not dialog.visible:
			_bankruptcy_dialog = null
			dialog.queue_free())
	dialog.confirmed.connect(_declare_bankruptcy)
	dialog.popup_centered()


func _declare_bankruptcy() -> void:
	if _bankruptcy_pending:
		return
	_bankruptcy_pending = true
	await _submit("declare_bankruptcy", {})
	_bankruptcy_pending = false


func _open_fallback() -> void:
	var budget_entry := UiSpec.row("budget_entry", {"gap": 6}, [UiSpec.text("name", {"grow": 1}), UiSpec.text("value")])
	var loan_entry := UiSpec.row("loan_entry", {"gap": 6}, [UiSpec.text("loan_lender"), UiSpec.text("principal", {"grow": 1}),
		UiSpec.text("due_date"), UiSpec.button("repay", {"text": _loc("CV_ECONOMY_LOAN_REPAY")})])
	var panel := UiSpec.panel("economy", {"gap": 5, "padding": [8, 8, 8, 8], "theme_token": "panel.card"}, [
		UiSpec.row("title", {"gap": 8}, [UiSpec.text("", {"text": _loc("HEADER_ECONOMY"), "grow": 1}), UiSpec.button("close_button", {"text": _loc("CLOSE")})]),
		UiSpec.grid("totals", {"columns": 2, "h_gap": 12}, [
			UiSpec.text("", {"text": _loc("HINT_DUCATS_TITLE")}), UiSpec.text("treasury"), UiSpec.text("", {"text": _loc("CV_INCOMES_TOTAL")}), UiSpec.text("total_income"),
			UiSpec.text("", {"text": _loc("CV_EXPENSES_TOTAL")}), UiSpec.text("total_expense"), UiSpec.text("", {"text": _loc("BALANCE")}), UiSpec.text("monthly_balance"),
			UiSpec.text("", {"text": _loc("INCOMELOAN")}), UiSpec.text("loan_size"),
		]),
		UiSpec.text("", {"text": _loc("CV_INCOMES")}), UiSpec.list("income_rows", {"min_size": Vector2(0, 52)}),
		UiSpec.text("", {"text": _loc("CV_EXPENSES")}), UiSpec.list("expense_rows", {"min_size": Vector2(0, 96)}),
		UiSpec.text("", {"text": _loc("EXPENSEAM")}), UiSpec.slider("maintenance_slider", {"min": 0, "max": 1000, "step": 10}),
		UiSpec.row("actions", {"gap": 8}, [UiSpec.button("take_loan", {"text": _loc("TAKE_LOAN")}), UiSpec.button("declare_bankruptcy", {"text": _loc("CV_GO_BANKRUPT_TITLE")})]),
		UiSpec.text("", {"text": _loc("CV_REPAY_LOAN")}), UiSpec.list("loans_list", {"min_size": Vector2(0, 100), "grow": 1}),
		UiSpec.text("command_error"),
	])
	runtime.open_spec(UiSpec.document("m1.economy", [panel], {"budget_entry": budget_entry, "loan_entry": loan_entry}), GameSession.ui_font_cache)
	var root := runtime.view.get_control("economy")
	root.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	root.mouse_filter = Control.MOUSE_FILTER_STOP
	size = Vector2(420, maxf(460.0, root.get_combined_minimum_size().y))


static func _loc(key: String) -> String:
	return GameSession.assets.localise_eu4(key)
