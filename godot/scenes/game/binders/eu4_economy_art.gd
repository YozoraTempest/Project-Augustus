# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const INCOME := [
	["INCOMETAX", "monthly_tax"], ["INCOMEPROD", "monthly_production"],
	["INCOMETRADE"], ["INCOMEGOLD"], ["INCOMETARRIFFS"], ["INCOMEVASSAL", "vassal_income"],
	["INCOMEHARBORFEES"], ["WARSUBSIDIES_ECOVIEW"], ["SPOILS_OF_WAR_ECOVIEW"],
	["INCOME_WAR_REPARATION"], ["CONDOTTIERI"], ["KNOWLEDGE_SHARING_ECOVIEW"],
]
const EXPENSES := [
	["EXPENSECOURT"], ["EXPENSE_STATE_MAINTENANCE"], ["EXPENSEINTEREST", "loan_interest"],
	["EXPENSEDIPLOMATIC", "vassal_fee"], ["EXPENSEFORTM", "fort_maintenance"], ["COLONIESMAINTENANCE", "", true],
	["MISSIONARIESMAINTENANCE", "", true], ["EXPENSE_CORRUPTION", "", true],
	["EXPENSEAM", "army_maintenance", true], ["EXPENSEFM", "", true],
]
const RATE_FIELDS := {
	"INCOMETAX": "tax_modifier_percent", "INCOMEPROD": "production_modifier_percent",
	"INCOMEVASSAL": "vassal_tribute_percent", "INCOMETRADE": "trade_modifier_percent",
	"INCOMETARRIFFS": "tariff_modifier_percent",
}
const SLIDER_TEMPLATE := "countryeconomyview_listitem_slider"
const UNSUPPORTED := {
	"repay_all_loans": "CV_ECONOMY_LOAN_REPAY_ALL_TITLE", "debase_currency": "CV_DEBASE_CURRENCY",
	"raise_wartaxes": "CV_RAISE_WARTAX_DIALOG_TITLE", "combat_inflation": "CV_COMBAT_INFLATION",
}


## 将原版窗口定位到自身底图左上角，供国家窗口统一缩放和滑动。
static func prepare_window(spec: Dictionary) -> void:
	for child: Dictionary in spec.children:
		if child.name == "background":
			var origin: Dictionary = child.layout.mode.position
			spec.layout.mode.show_position = {"x": -origin.x, "y": -origin.y}
			break
	prepare_text(spec)


static func prepare_text(spec: Dictionary) -> void:
	if spec.kind == "text":
		for property: Dictionary in spec.extensions:
			if str(property.key).to_lower() != "bordersize":
				continue
			var mode: Dictionary = spec.layout.mode
			for axis: Dictionary in property.value.value:
				if axis.key in ["x", "y"]:
					mode.position[axis.key] += int(axis.value.value)
					if axis.key == "x":
						mode.max_size.x -= 2 * int(axis.value.value)
			break
	for child: Dictionary in spec.children:
		prepare_text(child)


static func finish_window(view: UiView, page_size: Vector2) -> void:
	view.get_control("background").mouse_filter = Control.MOUSE_FILTER_STOP
	var close := view.get_control("close_button")
	close.get_parent().move_child(close, -1)
	view.set_tooltip("close_button", _text("CLOSE"))
	view.set_tooltip("go_bankrupt", _text("CV_GO_BANKRUPT_TITLE"))
	var overlay := view.get_control("domesticpanel_overlay")
	if overlay != null:
		overlay.mouse_filter = Control.MOUSE_FILTER_STOP
	for label: RichTextLabel in view.root.find_children("*", "RichTextLabel", true, false):
		label.autowrap_mode = TextServer.AUTOWRAP_OFF
	for button: BaseButton in view.root.find_children("*", "BaseButton", true, false):
		button.focus_mode = Control.FOCUS_NONE
	for name: String in UNSUPPORTED:
		var button := view.get_control(name) as BaseButton
		if button != null:
			button.disabled = true
			button.material = GameSession.ui_feedback.disabled_material()
			view.set_tooltip(name, _text(UNSUPPORTED[name]))
	if view.has_control("inflation_linechart"):
		view.set_visible("inflation_linechart", false)
	for name in ["inflation_info", "war_exhaustion", "development_base"]:
		if view.has_control(name):
			view.set_text(name, "—")
	var budget_item := view.runtime.top_level_template("countryeconomyview_listitem")
	var amount := view.get_control_in(budget_item, "value")
	var income := view.get_control("incomes_listbox") as ScrollContainer
	# 名称、修正和金额对齐底图的两道分隔线，不在底板上再画交替底色。
	income.size.x = maxf(income.size.x, amount.position.x + amount.size.x)
	var expenses := view.get_control("expenses_listbox") as ScrollContainer
	var strip := view.runtime.top_level_template(SLIDER_TEMPLATE)
	var slider := view.get_control_in(strip, "slider")
	expenses.size.x = minf(slider.position.x + slider.size.x, page_size.x - expenses.position.x)
	for list: ScrollContainer in [income, expenses]:
		list.mouse_filter = Control.MOUSE_FILTER_PASS
		(list.get_child(0) as VBoxContainer).add_theme_constant_override("separation", 0)


static func budget_rows(entries: Array, data: Dictionary) -> Array:
	var rows: Array = []
	for entry: Array in entries:
		var id: String = entry[0]
		var supported: bool = entry.size() > 1 and entry[1] != ""
		var value: Variant = data.get(entry[1]) if supported else 0.0
		var rate: Variant = data.get(RATE_FIELDS.get(id, ""))
		var tip := ""
		if id == "INCOMEVASSAL" and rate != null and data.has_all(["vassal_tribute_base_percent", "vassal_modifier_percent"]):
			tip = GameSession.assets.localisation_source("VASSAL_EFF_EXPL") + "%s %s\n%s: %s\n%s %s" % [
				_text("BASE"), data.vassal_tribute_base_percent, _text("INCOMEVASSALTAXEFF"),
				data.vassal_modifier_percent, _text("PROV_PROD_TOTAL"), rate]
		rows.append({"id": id, "value": value, "rate": rate, "supported": supported,
			"slider": entry.size() > 2, "tip": tip, "_ver": [value, rate, tip]})
	return rows


static func bind_budget_row(view: UiView, row: Control, item: Dictionary, is_new: bool) -> void:
	var expenses := row.get_parent().get_parent() == view.get_control("expenses_listbox")
	var amount := view.get_control_in(row, "value") as RichTextLabel
	var rate := view.get_control_in(row, "value2") as RichTextLabel
	view.set_text_in_any(row, ["name"], _text(item.id))
	_paint_money(view, amount, item.value, "R" if expenses else "G")
	var rate_text := ""
	if RATE_FIELDS.has(item.id):
		rate_text = "(%s)" % item.rate if item.rate != null else "–"
	view.set_text_in_any(row, ["value2"], rate_text)
	row.tooltip_text = item.tip
	if not item.tip.is_empty():
		row.mouse_filter = Control.MOUSE_FILTER_PASS
	if not is_new:
		return
	for label: RichTextLabel in row.find_children("*", "RichTextLabel", true, false):
		label.autowrap_mode = TextServer.AUTOWRAP_OFF
	row.custom_minimum_size.y = row.size.y
	var label := view.get_control_in(row, "name") as RichTextLabel
	if expenses:
		label.size.x = amount.position.x - label.position.x
	else:
		var list := row.get_parent().get_parent() as Control
		var background := view.get_control("background")
		# 分隔线在 country_economy_view_bg.dds 的 x=165 与 x=227。
		var art_offset := background.position.x - list.position.x
		rate.position.x = art_offset + 165
		rate.size.x = 62
		var right := amount.position.x + amount.size.x
		amount.position.x = art_offset + 227
		amount.size.x = right - amount.position.x
		label.size.x = (rate.position.x if RATE_FIELDS.has(item.id) else amount.position.x) - label.position.x
	if item.slider:
		_mount_slider(view, row, item.supported, item.id == "EXPENSE_CORRUPTION")


static func present_totals(view: UiView, economy: Dictionary) -> void:
	_paint_money(view, view.get_control("incomes_total"), economy.get("total_income"), "G")
	_paint_money(view, view.get_control("expenses_total"), economy.get("total_expense"), "R")
	var balance: Variant = economy.get("monthly_balance")
	_paint_money(view, view.get_control("balance"), balance, "R" if economy.get("balance_negative", false) else "G", true)
	var loan: Variant = economy.get("loan_size")
	view.set_rich_text("take_loan_sum", "—" if loan == null else _template("TAKE_LOAN_SUM", "$SUM|Y$", "§Y%.0f§!" % float(loan)))
	if view.has_control("title"):
		view.set_rich_text("title", _template("CV_REPAY_LOAN_TITLE", "$VAL$", str(economy.get("loans_count", 0))))


static func prepare_loan_row(row: Control) -> void:
	for label: RichTextLabel in row.find_children("*", "RichTextLabel", true, false):
		label.autowrap_mode = TextServer.AUTOWRAP_OFF


static func present_loan(view: UiView, row: Control, loan: Dictionary) -> void:
	view.set_text_in_any(row, ["loan_lender"], _template("CV_ECONOMY_LOAN_LENDER", "$LENDER|Y$", "§Y%s§!" % _text("BANK")))
	var amount := _template("CV_ECONOMY_LOAN_AMOUNT_INTEREST", "$AMOUNT$", str(loan.principal))
	view.set_text_in_any(row, ["loan_amount_interest", "principal"], amount.replace("$INTEREST$", str(loan.interest_percent)))
	view.set_text_in_any(row, ["loan_expire", "due_date"], _template("CV_ECONOMY_LOAN_EXPIRE", "$DATE$", loan.due_on))
	var pay := view.get_control_in_any(row, ["pay_button", "repay"])
	if pay != null:
		pay.tooltip_text = GameSession.assets.localisation_source("CV_ECONOMY_LOAN_REPAY_DESC") if loan.can_repay else \
			_template("CV_ECONOMY_LOAN_REPAY_CANT_AFFORD_DESC", "$VAL|2Y$", "§Y%.2f§!" % float(loan.principal))


static func _mount_slider(view: UiView, row: Control, editable: bool, starts_at_zero: bool) -> void:
	var strip := view.instance_template(SLIDER_TEMPLATE, row)
	strip.position.y += row.custom_minimum_size.y - 1.0
	row.custom_minimum_size.y += strip.size.y
	var slider := view.get_control_in(strip, "slider") as HSlider
	slider.min_value = 0
	slider.max_value = 1000
	slider.step = 10
	slider.focus_mode = Control.FOCUS_NONE
	slider.scrollable = false
	slider.editable = editable
	if not editable:
		# 未投入反腐经费时滑块归零；其他未接入的滑块沿用模板默认值。
		slider.set_value_no_signal(slider.min_value if starts_at_zero else slider.max_value)
		slider.self_modulate.a = 0.75
		slider.tooltip_text = row.tooltip_text
		slider.set_meta("eu4_name", "")
		view.invalidate_index()
	var cache := view.runtime.font_cache
	var knob := cache.texture_for("GFX_scroll_drager_blue")
	# yearslider_background 是透明贴图；滑轨已经印在经济页底图上。
	var transparent_track := StyleBoxEmpty.new()
	for state in ["slider", "grabber_area", "grabber_area_highlight"]:
		slider.add_theme_stylebox_override(state, transparent_track)
	if knob != null:
		for state in ["grabber", "grabber_highlight", "grabber_disabled"]:
			slider.add_theme_icon_override(state, knob)
	var bounds := slider.get_rect()
	for direction: int in [-1, 1]:
		var icon := cache.texture_for("GFX_scroll_left" if direction < 0 else "GFX_scroll_right")
		if icon == null:
			continue
		var arrow := TextureButton.new()
		arrow.texture_normal = icon
		arrow.position = bounds.position + Vector2(0.0, (bounds.size.y - icon.get_height()) * 0.5)
		if direction == 1:
			arrow.position.x += bounds.size.x - icon.get_width()
		else:
			slider.position.x += icon.get_width()
		slider.size.x -= icon.get_width()
		arrow.focus_mode = Control.FOCUS_NONE
		arrow.disabled = not editable
		if editable:
			arrow.set_meta("eu4_effect", "buttonstate")
			arrow.pressed.connect(func() -> void: slider.value += direction * slider.step)
		else:
			arrow.self_modulate.a = 0.75
			arrow.tooltip_text = row.tooltip_text
		strip.add_child(arrow)


static func _paint_money(view: UiView, label: RichTextLabel, value: Variant, nonzero_color: String, signed := false) -> void:
	if value == null:
		label.remove_theme_color_override("default_color")
		UiRichText.set_source(label, "—", view.runtime.font_cache)
		return
	var amount := snappedf(float(value), 0.01)
	var zero := is_zero_approx(amount)
	var format := "%+.2f" if signed and not zero else "%.2f"
	var color_key := "Y" if zero else nonzero_color
	var font := label.get_theme_font("normal_font")
	var colors: Dictionary = font.get_meta("eu4_text_colors", {})
	var palette_color := str(colors.get(color_key, ""))
	var result := format % amount
	if palette_color.is_empty():
		UiRichText.set_source(label, "§%s%s§!" % [color_key, result], view.runtime.font_cache)
	else:
		UiRichText.set_source(label, result, view.runtime.font_cache)
		label.add_theme_color_override("default_color", Color(palette_color))


static func _text(key: String) -> String:
	return GameSession.assets.localise_eu4(key)


static func _template(key: String, placeholder: String, value: String) -> String:
	return GameSession.assets.localisation_source(key).replace(placeholder, value)
