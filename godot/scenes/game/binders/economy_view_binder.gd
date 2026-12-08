# SPDX-License-Identifier: GPL-3.0-only
class_name EconomyViewBinder
extends PanelContainer

const TOOLTIPS := {
	"balance": {"id": "finance.balance", "scope": "player"},
	"loan": {"id": "finance.loan", "scope": "player"},
	"bankruptcy": {"id": "finance.bankruptcy", "scope": "player"},
}
const BINDINGS := {
	"treasury": {"text": "economy.treasury", "tooltip_ref": TOOLTIPS.balance},
	"total_income": {"aliases": ["incomes_total"], "text": "economy.total_income"},
	"total_expense": {"aliases": ["expenses_total"], "text": "economy.total_expense"},
	"monthly_balance": {"aliases": ["balance"], "text": "economy.monthly_balance", "tooltip_ref": TOOLTIPS.balance},
	"balance_icon": {"sprite_frame": {"frame_if": "economy.balance_negative", "true": 2, "false": 1}},
	"loan_size": {"aliases": ["take_loan_sum"], "text": "economy.loan_size"},
	"maintenance_slider": {"aliases": ["slider"], "range_value": "economy.army_maintenance_permille"},
	"take_loan": {"tooltip_ref": TOOLTIPS.loan},
	"declare_bankruptcy": {"aliases": ["go_bankrupt"], "tooltip_ref": TOOLTIPS.bankruptcy},
	"income_rows": {"aliases": ["incomes_listbox"], "list_items": {"path": "budget.income", "template": "budget_entry"}},
	"expense_rows": {"aliases": ["expenses_listbox"], "list_items": {"path": "budget.expenses", "template": "budget_entry"}},
	"loans_list": {"aliases": ["loans_listbox"], "list_items": {"path": "economy.loans", "template": "loan_entry", "key": "loan_id"}},
	"repay_loan": {"disabled": {"not": "economy.loans_count"}, "tooltip_ref": TOOLTIPS.loan},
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
	"BINDINGS": {
		"loan_lender": {"text": {"loc": "贷款 #{0}", "args": ["loan.loan_id"]}},
		"principal": {"aliases": ["loan_amount_interest"], "text": {"loc": "{0} 金币", "args": ["loan.principal"]}},
		"due_date": {"aliases": ["loan_expire"], "text": {"loc": "到期 {0}", "args": ["loan.due_on"]}},
	},
	"ACTIONS": {"repay": {"aliases": ["pay_button"], "trigger": "click", "command": "repay_loan",
		"args": {"loan_id": "@loan.loan_id"}, "disabled": {"not": "loan.can_repay"}, "feedback_channel": "economy"}},
}
const INCOME := {"monthly_tax": "税收", "monthly_production": "生产"}
const EXPENSES := {"base_army_maintenance": "基础陆军维护", "excess_army_maintenance": "超额陆军维护",
	"fort_maintenance": "要塞维护", "loan_interest": "贷款利息"}
const LOAN_PANEL := "countryeconomyview_repayloan"

var runtime: UiRuntime
var view: UiView
var _context: UiDataContext
var _feedback_id: int


func setup(directory: String) -> void:
	if view != null:
		return
	runtime = UiRuntime.new()
	add_child(runtime)
	var original := _open_original(directory)
	if not original:
		_open_fallback()
	view = runtime.view
	_context = GameSession.ui_root_context.create_child("economy")
	runtime.attach_context(_context)
	_context.subscribe("economy", "player")
	_context.watch("economy", _sync_budget)
	_sync_budget({})
	var bindings := BINDINGS.duplicate(true)
	var actions := ACTIONS.duplicate()
	if original:
		bindings.erase("treasury")
		_mount_original_slider()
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


func _open_original(directory: String) -> bool:
	if not runtime.open(directory, "interface/countryeconomyview.gui", GameSession.assets):
		return false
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
	if not _has_slots(candidate, budget, ["name", "value"]):
		complete = false
	if not _has_slots(candidate, loan, ["loan_amount_interest", "loan_expire", "pay_button"]):
		complete = false
	if not candidate.get_control_in(slider, "slider") is HSlider:
		candidate.diagnostics.missing_control("slider")
		complete = false
	if not complete:
		return false
	candidate.alias_template("budget_entry", budget)
	candidate.alias_template("loan_entry", loan)
	candidate.root.set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT, Control.PRESET_MODE_KEEP_SIZE)
	candidate.set_visible(LOAN_PANEL, false)
	for name in ["repay_all_loans", "debase_currency", "raise_wartaxes", "combat_inflation", "inflation_linechart"]:
		if candidate.has_control(name):
			candidate.set_visible(name, false)
	for name in ["inflation_info", "war_exhaustion", "development_base"]:
		if candidate.has_control(name):
			candidate.set_text(name, "—")
			candidate.set_tooltip(name, "M2 待接入")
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
	_context.apply_patch("budget", {"income": _budget_rows(INCOME, economy), "expenses": _budget_rows(EXPENSES, economy)})


func _mount_original_slider() -> void:
	# The imported maintenance template lives under the first, stable expense row.
	view.bind_keyed_list("expenses_listbox", "budget_entry", _context.resolve("budget.expenses"), "id", _bind_budget_row)
	var list := view.get_control("expenses_listbox")
	var row := list.get_node("Items").get_child(0) as Control
	var slider_row := view.instance_template("countryeconomyview_listitem_slider", row)
	slider_row.position.y += row.custom_minimum_size.y
	row.custom_minimum_size.y += slider_row.size.y
	var slider := view.get_control_in(slider_row, "slider") as HSlider
	slider.min_value = 0
	slider.max_value = 1000
	slider.step = 10


static func _budget_rows(labels: Dictionary, data: Dictionary) -> Array:
	var rows: Array = []
	for key: String in labels:
		var value: Variant = data.get(key)
		rows.append({"id": key, "label": labels[key], "value": "—" if value == null else str(value), "_ver": value})
	return rows


func _bind_budget_row(row: Control, item: Dictionary, is_new: bool) -> void:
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
		engine.bind_sheet(row_view, LOAN_SHEET, context, _dispatch)
		if row is not Container:
			row.custom_minimum_size.y = row.size.y
	(row.get_meta("loan_context") as UiDataContext).apply_patch("loan", loan)


func _dispatch(kind: String, args: Dictionary) -> Dictionary:
	if view.has_control("command_error"):
		view.set_text("command_error", "")
	match kind:
		"close": hide()
		"show_loans": view.set_visible(LOAN_PANEL, args.shown)
		"confirm_bankruptcy": _confirm_bankruptcy()
		_: return GameSession.dispatch_command(kind, args)
	return {"ok": true}


func _show_error(_code: String, message: String) -> void:
	if view.has_control("command_error"):
		view.set_text("command_error", message)
		return
	var dialog := AcceptDialog.new()
	dialog.dialog_text = message
	add_child(dialog)
	dialog.confirmed.connect(dialog.queue_free)
	dialog.canceled.connect(dialog.queue_free)
	dialog.popup_centered()


func _confirm_bankruptcy() -> void:
	var dialog := ConfirmationDialog.new()
	dialog.title = "宣布破产"
	dialog.dialog_text = "破产将清除贷款，也会降低稳定度和陆军士气。确定宣布破产？"
	add_child(dialog)
	dialog.confirmed.connect(func():
		GameSession.ui_feedback_bus.report_command_result("economy", _dispatch("declare_bankruptcy", {})))
	dialog.confirmed.connect(dialog.queue_free)
	dialog.canceled.connect(dialog.queue_free)
	dialog.popup_centered()


func _open_fallback() -> void:
	var budget_entry := UiSpec.row("budget_entry", {"gap": 6}, [UiSpec.text("name", {"grow": 1}), UiSpec.text("value")])
	var loan_entry := UiSpec.row("loan_entry", {"gap": 6}, [UiSpec.text("loan_lender"), UiSpec.text("principal", {"grow": 1}),
		UiSpec.text("due_date"), UiSpec.button("repay", {"text": "还款"})])
	var panel := UiSpec.column("economy", {"gap": 5, "padding": [8, 8, 8, 8]}, [
		UiSpec.row("title", {"gap": 8}, [UiSpec.text("", {"text": "财政", "grow": 1}), UiSpec.button("close_button", {"text": "关闭"})]),
		UiSpec.grid("totals", {"columns": 2, "h_gap": 12}, [
			UiSpec.text("", {"text": "国库"}), UiSpec.text("treasury"), UiSpec.text("", {"text": "收入合计"}), UiSpec.text("total_income"),
			UiSpec.text("", {"text": "支出合计"}), UiSpec.text("total_expense"), UiSpec.text("", {"text": "月度净收支"}), UiSpec.text("monthly_balance"),
			UiSpec.text("", {"text": "每笔贷款"}), UiSpec.text("loan_size"),
		]),
		UiSpec.text("", {"text": "收入明细"}), UiSpec.list("income_rows", {"min_size": Vector2(0, 52)}),
		UiSpec.text("", {"text": "支出明细"}), UiSpec.list("expense_rows", {"min_size": Vector2(0, 96)}),
		UiSpec.text("", {"text": "陆军维护（最低至全额）"}), UiSpec.slider("maintenance_slider", {"min": 0, "max": 1000, "step": 10}),
		UiSpec.row("actions", {"gap": 8}, [UiSpec.button("take_loan", {"text": "借款"}), UiSpec.button("declare_bankruptcy", {"text": "宣布破产"})]),
		UiSpec.text("", {"text": "未偿贷款"}), UiSpec.list("loans_list", {"min_size": Vector2(0, 100), "grow": 1}),
		UiSpec.text("command_error"),
	])
	runtime.open_spec(UiSpec.document("m1.economy", [panel], {"budget_entry": budget_entry, "loan_entry": loan_entry}))
	runtime.view.get_control("economy").set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
