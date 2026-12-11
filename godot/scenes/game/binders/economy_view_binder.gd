# SPDX-License-Identifier: GPL-3.0-only
class_name EconomyViewBinder
extends Control

signal close_requested

const ORIGINAL := "interface/countryeconomyview.gui"
const ART := preload("res://scenes/game/binders/eu4_economy_art.gd")
const STOCK_DIALOG := preload("res://scenes/save/stock_dialog.gd")
const TOOLTIPS := {
	"balance": {"id": "finance.balance", "scope": "player"},
	"loan": {"id": "finance.loan", "scope": "player"},
	"bankruptcy": {"id": "finance.bankruptcy", "scope": "player"},
}
const BINDINGS := {
	"treasury": {"text": "economy.treasury", "tooltip_ref": {"id": "finance.treasury", "scope": "player"}},
	"total_income": {"aliases": ["incomes_total"], "text": "economy.total_income", "tooltip_ref": {"id": "finance.income", "scope": "player"}},
	"total_expense": {"aliases": ["expenses_total"], "text": "economy.total_expense", "tooltip_ref": {"id": "finance.expenses", "scope": "player"}},
	"monthly_balance": {"aliases": ["balance"], "text": "economy.monthly_balance", "tooltip_ref": TOOLTIPS.balance},
	"balance_icon": {"sprite_frame": {"frame_if": "economy.balance_negative", "true": 2, "false": 1}},
	"loan_size": {"aliases": ["take_loan_sum"], "text": "economy.loan_size"},
	"maintenance_slider": {"aliases": ["slider"], "range_value": "economy.army_maintenance_permille"},
	"take_loan": {"tooltip_ref": TOOLTIPS.loan},
	"declare_bankruptcy": {"aliases": ["go_bankrupt"], "tooltip_ref": TOOLTIPS.bankruptcy},
	"income_rows": {"aliases": ["incomes_listbox"], "list_items": {"path": "budget.income", "template": "budget_entry", "key": "id"}},
	"expense_rows": {"aliases": ["expenses_listbox"], "list_items": {"path": "budget.expenses", "template": "budget_entry", "key": "id"}},
	"loans_list": {"aliases": ["loans_listbox"], "list_items": {"path": "economy.loans", "template": "loan_entry", "key": "loan_id"}},
	"repay_loan": {"disabled": {"not": "economy.loans_count"}, "tooltip_ref": {"id": "finance.repay_loan", "scope": "player"}},
}
const ACTIONS := {
	"maintenance_slider": {"aliases": ["slider"], "trigger": "commit", "command": "set_army_maintenance",
		"arg_key": "ratio_permille", "arg_type": "int", "feedback_channel": "economy"},
	"take_loan": {"trigger": "click", "command": "take_loan", "disabled": {"not": "economy.can_take_loan"},
		"feedback_channel": "economy"},
	"declare_bankruptcy": {"aliases": ["go_bankrupt"], "trigger": "click", "command": "confirm_bankruptcy",
		"disabled": {"not": "economy.can_declare_bankruptcy"}, "feedback_channel": "economy"},
	"repay_loan": {"trigger": "click", "command": "show_loans", "args": {"shown": true}},
	"back_button": {"trigger": "click", "command": "show_loans", "args": {"shown": false}},
	"close_button": {"trigger": "click", "command": "close"},
}
const LOAN_SHEET := {
	"ACTIONS": {"repay": {"aliases": ["pay_button"], "trigger": "click", "command": "repay_loan",
		"args": {"loan_id": "@loan.loan_id"}, "disabled": {"not": "loan.can_repay"}, "feedback_channel": "economy"}},
}
const INCOME := {"monthly_tax": "INCOMETAX", "monthly_production": "INCOMEPROD", "monthly_trade": "INCOMETRADE", "vassal_income": "INCOMEVASSAL"}
const EXPENSES := {"base_army_maintenance": "BASE_MAINTENANCE", "excess_army_maintenance": "ARMY_MAINTENANCE_OVERFORCE",
	"army_reinforcement": "MODIFIER_REINFORCE_COST", "naval_maintenance": "EXPENSEFM", "fort_maintenance": "EXPENSEFORTM", "loan_interest": "EXPENSEINTEREST", "vassal_fee": "EXPENSEDIPLOMATIC"}
const LOAN_PANEL := "countryeconomyview_repayloan"

var runtime: UiRuntime
var view: UiView
var _context: UiDataContext
var _feedback_id: int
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
	_context = GameSession.ui_root_context.create_child("economy")
	runtime.attach_context(_context)
	_context.subscribe("economy", "player")
	_context.watch("economy", _sync_budget)
	_sync_budget({})
	var bindings := BINDINGS.duplicate(true)
	var actions := ACTIONS.duplicate()
	if _original:
		bindings.erase("treasury")
		bindings.total_income.erase("text")
		bindings.total_expense.erase("text")
		bindings.erase("loan_size")
		bindings.monthly_balance.erase("text")
		# 固定行由财政切片更新，滑杆留在对应的陆军维护行里。
		bindings.erase("income_rows")
		bindings.erase("expense_rows")
		visibility_changed.connect(_close_loans_when_hidden)
	else:
		for name in ["balance_icon", "repay_loan"]:
			bindings.erase(name)
		for name in ["repay_loan", "back_button"]:
			actions.erase(name)
		bindings.income_rows.list_items.bind_row = _bind_budget_row
		bindings.expense_rows.list_items.bind_row = _bind_budget_row
	bindings.loans_list.list_items.bind_row = _bind_loan_row
	runtime.bind_sheet({"BINDINGS": bindings, "ACTIONS": actions}, _context, _dispatch)
	_feedback_id = GameSession.ui_feedback_bus.register_consumer("economy", _show_error)


func _exit_tree() -> void:
	GameSession.ui_feedback_bus.unregister_consumer("economy", _feedback_id)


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


func _sync_budget(data: Variant) -> void:
	var economy: Dictionary = data if data is Dictionary else {}
	if not _original:
		_context.apply_patch("budget", {"income": _budget_rows(INCOME, economy), "expenses": _budget_rows(EXPENSES, economy)})
		return
	ART.present_totals(view, economy)
	view.bind_keyed_list("incomes_listbox", "budget_entry", ART.budget_rows(ART.INCOME, economy), "id", _bind_budget_row)
	view.bind_keyed_list("expenses_listbox", "budget_entry", ART.budget_rows(ART.EXPENSES, economy), "id", _bind_budget_row)


static func _budget_rows(labels: Dictionary, data: Dictionary) -> Array:
	var rows: Array = []
	for key: String in labels:
		var value: Variant = data.get(key)
		var label := _loc(labels[key]).get_slice(":", 0) if key == "excess_army_maintenance" else _loc(labels[key])
		rows.append({"id": key, "label": label, "value": "—" if value == null else str(value), "_ver": value})
	return rows


func _bind_budget_row(row: Control, item: Dictionary, is_new: bool) -> void:
	if _original:
		ART.bind_budget_row(view, row, item, is_new)
		return
	view.set_text_in_any(row, ["name"], item.label)
	view.set_text_in_any(row, ["value"], item.value)
	if is_new and row is not Container:
		row.custom_minimum_size.y = row.size.y


func _bind_loan_row(row: Control, loan: Dictionary, is_new: bool) -> void:
	if is_new:
		var context := UiDataContext.new(GameSession.session, "loan_row")
		var engine := UiBindingEngine.new()
		var row_view := UiView.new(row, view.diagnostics)
		row.set_meta("loan_context", context)
		row.tree_exiting.connect(func():
			engine.unbind()
			context.dispose()
			row.remove_meta("loan_context"), CONNECT_ONE_SHOT)
		if _original:
			ART.prepare_loan_row(row)
		engine.bind_sheet(row_view, LOAN_SHEET, context, _dispatch)
		if row is not Container:
			row.custom_minimum_size.y = row.size.y
	(row.get_meta("loan_context") as UiDataContext).apply_patch("loan", loan)
	ART.present_loan(view, row, loan)


func _dispatch(kind: String, args: Dictionary) -> Dictionary:
	if view.has_control("command_error"):
		view.set_text("command_error", "")
	match kind:
		"close":
			if close_requested.has_connections():
				close_requested.emit()
			else:
				hide()
		"show_loans": view.set_visible(LOAN_PANEL, args.shown)
		"confirm_bankruptcy": _confirm_bankruptcy()
		_: return await GameSession.dispatch_command(kind, args)
	return {"ok": true}


func _close_loans_when_hidden() -> void:
	if not is_visible_in_tree():
		view.set_visible(LOAN_PANEL, false)


func _show_error(_code: String, message: String) -> void:
	if view.has_control("command_error"):
		view.set_text("command_error", message)
		return
	if STOCK_DIALOG.open(self, _loc("HEADER_ECONOMY"), message) != null:
		return
	var dialog := AcceptDialog.new()
	dialog.dialog_text = message
	add_child(dialog)
	dialog.confirmed.connect(dialog.queue_free)
	dialog.canceled.connect(dialog.queue_free)
	dialog.popup_centered()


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
	var result := await _dispatch("declare_bankruptcy", {})
	_bankruptcy_pending = false
	GameSession.ui_feedback_bus.report_command_result("economy", result)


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
