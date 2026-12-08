# SPDX-License-Identifier: GPL-3.0-only
class_name EconomyViewBinder
extends PanelContainer

const SLOTS := {
	"total_income": ["incomes_total", "total_income"],
	"total_expense": ["expenses_total", "total_expense"],
	"monthly_balance": ["balance", "monthly_balance"],
	"loan_size": ["take_loan_sum", "loan_size"],
	"army_maintenance_permille": ["slider", "maintenance_slider"],
}
const UNBOUND_SLOTS := {
	"inflation_info": "M2", "war_exhaustion": "M2", "development_base": "M2",
}
const TAKE_LOAN: Array[String] = ["take_loan"]
const BANKRUPTCY: Array[String] = ["go_bankrupt", "declare_bankruptcy"]
const LOANS: Array[String] = ["loans_listbox", "loans_list"]
const LOAN_PANEL: Array[String] = ["countryeconomyview_repayloan"]
const INCOME_ROWS := {"monthly_tax": "税收", "monthly_production": "生产"}
const EXPENSE_ROWS := {
	"base_army_maintenance": "基础陆军维护", "excess_army_maintenance": "超额陆军维护",
	"fort_maintenance": "要塞维护", "loan_interest": "贷款利息",
}

var runtime: UiRuntime
var view: UiView
var _diagnostics: UiDiagnostics


func setup(directory: String) -> void:
	if view != null:
		return
	if not _open_original(directory):
		_build_fallback()
	view.alias_control("loans_list", LOANS)
	view.bind_button_any(TAKE_LOAN, _dispatch.bind("take_loan"))
	view.bind_button_any(BANKRUPTCY, _confirm_bankruptcy)
	view.bind_button_any(["close_button"], hide)
	if runtime != null:
		view.bind_button_any(["repay_loan"], _show_loans.bind(true))
		view.bind_button_any(["back_button"], _show_loans.bind(false))
	for name: String in UNBOUND_SLOTS:
		view.set_text_any([name], "—")
		view.set_tooltip_any([name], "%s 待接入" % UNBOUND_SLOTS[name])
	GameSession.clock_changed.connect(_refresh)
	GameSession.world_changed.connect(_refresh)
	visibility_changed.connect(_refresh)
	_refresh()


func toggle() -> void:
	visible = not visible


func _show_loans(shown: bool) -> void:
	view.set_visible_any(LOAN_PANEL, shown)


func _open_original(directory: String) -> bool:
	if directory.is_empty() or GameSession.assets == null:
		return false
	runtime = UiRuntime.new()
	_diagnostics = runtime.diagnostics
	add_child(runtime)
	if runtime.open(directory, "interface/countryeconomyview.gui", GameSession.assets):
		runtime.show_window("countryeconomyview")
		if _bind_original_slots(runtime.view):
			view = runtime.view
			view.root.set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT, Control.PRESET_MODE_KEEP_SIZE)
			return true
	remove_child(runtime)
	runtime.queue_free()
	runtime = null
	return false


func _bind_original_slots(candidate: UiView) -> bool:
	for names: Array in SLOTS.values():
		if names[0] != "slider" and candidate.get_control_any(Array(names, TYPE_STRING, "", null)) == null:
			return false
	if not candidate.has_control("countryeconomyview") or not candidate.has_control("countryeconomyview_repayloan"):
		return false
	for name in ["incomes_listbox", "expenses_listbox", "loans_listbox"]:
		if not candidate.get_control(name) is ScrollContainer:
			return false
	for names: Array in [TAKE_LOAN, BANKRUPTCY, ["repay_loan"], ["back_button"], ["close_button"]]:
		if not candidate.get_control_any(Array(names, TYPE_STRING, "", null)) is BaseButton:
			return false
	var item := runtime.top_level_template("countryeconomyview_listitem")
	var loan := runtime.top_level_template("countryeconomyview_loanrepayitem")
	var slider := runtime.top_level_template("countryeconomyview_listitem_slider")
	if not _has_slots(candidate, item, ["name", "value"]) or not _has_slots(candidate, loan, ["loan_amount_interest", "loan_expire", "pay_button"]) or not candidate.get_control_in(slider, "slider") is HSlider:
		return false
	candidate.alias_template("loan_entry", loan)
	candidate.set_visible_any(LOAN_PANEL, false)
	for name in ["repay_all_loans", "debase_currency", "raise_wartaxes", "combat_inflation", "inflation_linechart"]:
		candidate.set_visible_any([name], false)
	return true


func _has_slots(candidate: UiView, scope: Control, names: Array[String]) -> bool:
	for name in names:
		if candidate.get_control_in(scope, name) == null:
			candidate.diagnostics.missing_control(name)
			return false
	return true


func _refresh() -> void:
	if not is_visible_in_tree(): return
	if view == null or GameSession.backend == null:
		return
	var data := GameSession.backend.get_country_economy_info(GameSession.get_player_country())
	if data.is_empty():
		return
	_render(data)


func _render(data: Dictionary) -> void:
	for key: String in SLOTS:
		if key != "army_maintenance_permille":
			view.set_text_any(Array(SLOTS[key], TYPE_STRING, "", null), _value(data, key))
	view.set_sprite_frame_any(["balance_icon"], 2 if data.get("in_deficit", false) else 1)
	view.set_tooltip_any(["balance", "monthly_balance"], _format_economy_tooltip(data))
	view.set_tooltip_any(TAKE_LOAN, _format_loan_tooltip(data))
	view.set_tooltip_any(BANKRUPTCY, _format_bankruptcy_tooltip(data))
	view.set_disabled_any(TAKE_LOAN, not data.get("can_take_loan", false))
	view.set_disabled_any(BANKRUPTCY, not data.get("can_declare_bankruptcy", false))
	if runtime != null:
		view.bind_keyed_list("incomes_listbox", "countryeconomyview_listitem", _rows(INCOME_ROWS, data), "id", _bind_budget_row)
		view.bind_keyed_list("expenses_listbox", "countryeconomyview_listitem", _rows(EXPENSE_ROWS, data), "id", _bind_budget_row)
	else:
		for key: String in INCOME_ROWS.keys() + EXPENSE_ROWS.keys():
			view.set_text_any([key], _value(data, key))
	if data.has("army_maintenance_permille"):
		view.set_range_value_any(Array(SLOTS.army_maintenance_permille, TYPE_STRING, "", null), data.army_maintenance_permille)
	var loans: Array = data.get("loans", [])
	view.set_disabled_any(["repay_loan"], loans.is_empty())
	view.bind_keyed_list("loans_list", "loan_entry", loans, "id", _bind_loan_row)


func _rows(labels: Dictionary, data: Dictionary) -> Array:
	var rows := []
	for key: String in labels:
		rows.append({"id": key, "label": labels[key], "value": _value(data, key)})
	return rows


func _bind_budget_row(row: Control, item: Dictionary, is_new: bool) -> void:
	view.set_text_in_any(row, ["name"], item.label)
	view.set_text_in_any(row, ["value"], item.value)
	view.set_text_in_any(row, ["value2"], "")
	if is_new:
		row.custom_minimum_size.y = row.size.y
		if item.id == "base_army_maintenance":
			var controls := VBoxContainer.new()
			row.add_child(controls)
			controls.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
			var spacer := Control.new()
			spacer.custom_minimum_size.y = row.size.y
			controls.add_child(spacer)
			var slider_row := view.instance_template("countryeconomyview_listitem_slider", controls)
			slider_row.custom_minimum_size.y = slider_row.size.y
			row.custom_minimum_size.y += slider_row.size.y
			_configure_slider(view.get_control_in(slider_row, "slider") as Range)


func _bind_loan_row(row: Control, loan: Dictionary, is_new: bool) -> void:
	view.set_text_in_any(row, ["loan_lender"], "贷款 #%s" % loan.id)
	view.set_text_in_any(row, ["loan_amount_interest", "principal"], "%s 金币 · %s" % [loan.principal, loan.interest_rate_text])
	view.set_text_in_any(row, ["loan_expire", "due_date"], "到期 %s" % loan.due_date)
	view.set_disabled_in_any(row, ["pay_button", "repay"], not loan.can_repay)
	if is_new:
		view.bind_button_in_any(row, ["pay_button", "repay"], _dispatch.bind("repay_loan", {"loan_id": loan.id}))
	if is_new and runtime != null:
		row.custom_minimum_size.y = row.size.y


func _configure_slider(slider: Range) -> void:
	slider.min_value = 0
	slider.max_value = 1000
	slider.step = 10
	slider.value_changed.connect(func(value: float):
		_dispatch("set_army_maintenance", {"ratio_permille": int(value)}))


func _dispatch(kind: String, args: Dictionary = {}) -> void:
	var result := GameSession.dispatch_command(kind, args)
	if not result.ok:
		view.set_text_any(["command_error"], result.message)
		if runtime != null:
			var dialog := AcceptDialog.new()
			dialog.dialog_text = result.message
			add_child(dialog)
			dialog.confirmed.connect(dialog.queue_free)
			dialog.canceled.connect(dialog.queue_free)
			dialog.popup_centered()
	else:
		view.set_text_any(["command_error"], "")


func _confirm_bankruptcy() -> void:
	var dialog := ConfirmationDialog.new()
	dialog.title = "宣布破产"
	dialog.dialog_text = "破产将清除贷款，也会降低稳定度和陆军士气。确定宣布破产？"
	add_child(dialog)
	dialog.confirmed.connect(_dispatch.bind("declare_bankruptcy"))
	dialog.confirmed.connect(dialog.queue_free)
	dialog.canceled.connect(dialog.queue_free)
	dialog.popup_centered()


func _build_fallback() -> void:
	var body := VBoxContainer.new()
	add_child(body)
	var title_row := HBoxContainer.new()
	body.add_child(title_row)
	var heading := _label(title_row, "", "财政")
	heading.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_button(title_row, "close_button", "关闭")
	var grid := GridContainer.new()
	grid.columns = 2
	body.add_child(grid)
	for group in [INCOME_ROWS, EXPENSE_ROWS, {"total_income": "收入合计", "total_expense": "支出合计", "monthly_balance": "月度净收支", "loan_size": "每笔贷款"}]:
		for key: String in group:
			_label(grid, "", group[key])
			_label(grid, key, "—")
	_label(body, "", "陆军维护（最低至全额）")
	var slider := HSlider.new()
	slider.set_meta("eu4_name", "maintenance_slider")
	body.add_child(slider)
	_configure_slider(slider)
	var actions := HBoxContainer.new()
	body.add_child(actions)
	_button(actions, "take_loan", "借款")
	_button(actions, "declare_bankruptcy", "宣布破产")
	_label(body, "", "未偿贷款")
	var scroll := ScrollContainer.new()
	scroll.set_meta("eu4_name", "loans_list")
	scroll.custom_minimum_size.y = 140
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	body.add_child(scroll)
	var items := VBoxContainer.new()
	items.name = "Items"
	items.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll.add_child(items)
	var template := HBoxContainer.new()
	template.set_meta("eu4_name", "loan_entry")
	items.add_child(template)
	template.hide()
	_label(template, "loan_lender", "—")
	_label(template, "principal", "—").size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_label(template, "due_date", "—")
	_button(template, "repay", "还款")
	_label(body, "command_error", "")
	view = UiView.new(body, _diagnostics)


func _label(parent: Control, name: String, text: String) -> Label:
	var label := Label.new()
	label.text = text
	label.set_meta("eu4_name", name)
	parent.add_child(label)
	return label


func _button(parent: Control, name: String, text: String) -> Button:
	var button := Button.new()
	button.text = text
	button.set_meta("eu4_name", name)
	parent.add_child(button)
	return button


static func _value(data: Dictionary, key: String) -> String:
	var value: Variant = data.get(key)
	return "—" if value == null else str(value)


static func _format_economy_tooltip(data: Dictionary) -> String:
	return "国库 %s 金币\n月收入 %s · 月支出 %s\n月净收支 %s" % [_value(data, "treasury"), _value(data, "total_income"), _value(data, "total_expense"), _value(data, "monthly_balance")]


static func _format_loan_tooltip(data: Dictionary) -> String:
	return "每笔 %s 金币\n贷款 %d / %s 笔" % [_value(data, "loan_size"), data.get("loans", []).size(), _value(data, "max_loans")]


static func _format_bankruptcy_tooltip(data: Dictionary) -> String:
	return "清除未偿贷款，并降低稳定度和陆军士气。" if data.get("can_declare_bankruptcy", false) else "当前无法宣布破产。"
