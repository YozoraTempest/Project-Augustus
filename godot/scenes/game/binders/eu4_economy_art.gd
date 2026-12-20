# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const INCOME := [
	["INCOMETAX", "monthly_tax"], ["INCOMEPROD", "monthly_production"],
	["INCOMETRADE", "monthly_trade"], ["INCOMEGOLD"], ["INCOMETARRIFFS"], ["INCOMEVASSAL", "vassal_income"],
	["INCOMEHARBORFEES"], ["WARSUBSIDIES_ECOVIEW"], ["SPOILS_OF_WAR_ECOVIEW"],
	["INCOME_WAR_REPARATION"], ["CONDOTTIERI"], ["KNOWLEDGE_SHARING_ECOVIEW"],
]
const EXPENSES := [
	["EXPENSECOURT", "advisor_salaries"], ["EXPENSE_STATE_MAINTENANCE"], ["EXPENSEINTEREST", "loan_interest"],
	["EXPENSEDIPLOMATIC", "vassal_fee"], ["EXPENSEFORTM", "fort_maintenance"], ["COLONIESMAINTENANCE", "colony_maintenance", true],
	["MISSIONARIESMAINTENANCE", "", true], ["EXPENSE_CORRUPTION", "", true],
	["EXPENSEAM", "army_maintenance", true], ["EXPENSEFM", "naval_maintenance", true],
]
const RATE_FIELDS := {
	"INCOMETAX": "tax_modifier_percent", "INCOMEPROD": "production_modifier_percent",
	"INCOMEVASSAL": "vassal_tribute_percent", "INCOMETRADE": "trade_modifier_percent",
	"INCOMETARRIFFS": "tariff_modifier_percent",
}
const SLIDER_TEMPLATE := "countryeconomyview_listitem_slider"
const SCROLLBAR := preload("res://ui/runtime/ui_horizontal_scrollbar.gd")
const LINECHART := preload("res://scenes/game/binders/eu4_linechart.gd")
const UNSUPPORTED := {
	"repay_all_loans": "CV_ECONOMY_LOAN_REPAY_ALL_TITLE", "debase_currency": "CV_DEBASE_CURRENCY",
	"raise_wartaxes": "CV_RAISE_WARTAX_DIALOG_TITLE", "combat_inflation": "CV_COMBAT_INFLATION",
}


static func finish_window(view: UiView) -> void:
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
	for name in ["inflation_info", "war_exhaustion", "development_base"]:
		if view.has_control(name):
			view.set_text(name, "—")
	var income := view.get_control("incomes_listbox") as ScrollContainer
	var expenses := view.get_control("expenses_listbox") as ScrollContainer
	for list: ScrollContainer in [income, expenses]:
		list.mouse_filter = Control.MOUSE_FILTER_PASS
		# ScrollContainer 每次绘制都会恢复自己的裁剪矩形，金额栏要在绘制时扩展。
		list.draw.connect(_fit_budget_clip.bind(list))
		list.get_node("Items").resized.connect(list.queue_redraw)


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
	view.set_text_in_any(row, ["name"], _text(item.id))
	_paint_money(view, amount, item.value, "negative" if expenses else "positive")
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
		# 位图字体行盒高于 maxHeight 时，居中超出的上下留白。
		var font := label.get_theme_font("normal_font")
		var face := label.get_theme_font_size("normal_font_size")
		label.position.y += minf(0.0, (label.size.y - font.get_height(face)) * 0.5)
	var box: Vector2 = row.get_meta("eu4_box")
	var items := row.get_parent() as BoxContainer
	var spacing: float = items.get_meta("ui_list_spacing", items.get_theme_constant("separation"))
	# 财政行模板的高度是相邻行的间距，列表容器已单独计入声明的留缝。
	row.custom_minimum_size.y = maxf(0.0, box.y - spacing)
	if item.slider:
		_mount_slider(view, row, item)


static func _fit_budget_clip(list: ScrollContainer) -> void:
	# 行的金额栏允许绘制到名义列表宽度之外，滚动与输入仍使用原列表大小。
	RenderingServer.canvas_item_set_custom_rect(list.get_canvas_item(), true, _budget_clip_rect(list))


static func _budget_clip_rect(list: ScrollContainer) -> Rect2:
	var width := list.size.x
	for row in list.get_node("Items").get_children():
		for cell: Control in row.get_children():
			width = maxf(width, cell.position.x + cell.size.x)
	return Rect2(Vector2.ZERO, Vector2(width, list.size.y))


static func present_totals(view: UiView, economy: Dictionary) -> void:
	_paint_money(view, view.get_control("incomes_total"), economy.get("total_income"), "positive")
	_paint_money(view, view.get_control("expenses_total"), economy.get("total_expense"), "negative")
	var balance: Variant = economy.get("monthly_balance")
	_paint_money(view, view.get_control("balance"), balance, "negative" if economy.get("balance_negative", false) else "positive", true)
	var loan: Variant = economy.get("loan_size")
	view.set_rich_text("take_loan_sum", "—" if loan == null else _template("TAKE_LOAN_SUM", "$SUM|Y$", GameSession.assets.colorize_text("%.0f" % float(loan), "highlight")))
	if view.has_control("title"):
		view.set_rich_text("title", _template("CV_REPAY_LOAN_TITLE", "$VAL$", str(economy.get("loans_count", 0))))
	present_inflation(view, economy)


static func present_inflation(view: UiView, economy: Dictionary) -> void:
	if view.has_control("inflation_info"):
		view.set_text("inflation_info", str(economy.get("inflation", "—")))
	var chart := view.get_control("inflation_linechart")
	if chart == null:
		return
	chart.visible = true
	var painter: Control = null
	if chart.has_meta("eu4_linechart_painter"):
		painter = chart.get_meta("eu4_linechart_painter") as Control
	if painter == null or not is_instance_valid(painter):
		painter = LINECHART.new()
		painter.name = "InflationPainter"
		chart.add_child(painter)
		painter.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		chart.set_meta("eu4_linechart_painter", painter)
	painter.call("present", economy.get("inflation_history", []), float(economy.get("inflation_value", 0.0)))


static func prepare_loan_list(view: UiView, template: Control) -> void:
	var list := view.get_control("loans_listbox") as ScrollContainer
	var art := view.get_control_in(template, "loan_background") as TextureRect
	if art != null:
		list.draw.connect(_fit_loan_clip.bind(list, art))


static func _fit_loan_clip(list: ScrollContainer, art: TextureRect) -> void:
	# 贷款行的底图伸出列表原点，只扩展绘制裁剪，滚动范围和按钮位置沿用原声明。
	RenderingServer.canvas_item_set_custom_rect(list.get_canvas_item(), true, _loan_clip_rect(list, art))


static func _loan_clip_rect(list: ScrollContainer, art: TextureRect) -> Rect2:
	var bounds := art.get_transform() * Rect2(Vector2.ZERO, art.size)
	bounds.position += list.get_theme_stylebox("panel").get_offset()
	var clip := Rect2(Vector2.ZERO, list.size).merge(bounds)
	clip.end.y = list.size.y
	return clip


static func prepare_loan_row(row: Control) -> void:
	for label: RichTextLabel in row.find_children("*", "RichTextLabel", true, false):
		label.autowrap_mode = TextServer.AUTOWRAP_OFF


static func present_loan(view: UiView, row: Control, loan: Dictionary) -> void:
	view.set_text_in_any(row, ["loan_lender"], _template("CV_ECONOMY_LOAN_LENDER", "$LENDER|Y$", GameSession.assets.colorize_text(_text("BANK"), "highlight")))
	var amount := _template("CV_ECONOMY_LOAN_AMOUNT_INTEREST", "$AMOUNT$", str(loan.principal))
	var interest := str(loan.interest_rate_text).trim_suffix("%")
	view.set_text_in_any(row, ["loan_amount_interest", "principal"], amount.replace("$INTEREST$", interest))
	view.set_text_in_any(row, ["loan_expire", "due_date"], _template("CV_ECONOMY_LOAN_EXPIRE", "$DATE$", loan.due_date))
	var pay := view.get_control_in_any(row, ["pay_button", "repay"])
	if pay != null:
		var tooltip := GameSession.assets.localisation_source("CV_ECONOMY_LOAN_REPAY_DESC") if loan.can_repay else \
			_template("CV_ECONOMY_LOAN_REPAY_CANT_AFFORD_DESC", "$VAL|2Y$", GameSession.assets.colorize_text("%.2f" % float(loan.principal), "highlight"))
		GameSession.ui_tooltip_manager.set_text_tooltip(pay, tooltip, "")


static func _mount_slider(view: UiView, row: Control, item: Dictionary) -> void:
	var strip := view.instance_template(SLIDER_TEMPLATE, row)
	strip.position.y += row.custom_minimum_size.y
	row.custom_minimum_size.y += strip.size.y
	var frame := view.get_control_in(strip, "slider")
	frame.set_meta("eu4_name", "slider_frame")
	var list := row.get_parent().get_parent() as ScrollContainer
	var background := view.get_control("background") as TextureRect
	# 原脚本使用比率，财政命令使用千分比。
	var slider := SCROLLBAR.mount(frame, item.supported and item.id != "COLONIESMAINTENANCE", 1000.0, _background_rail_center.bind(list, background))
	row.item_rect_changed.connect(frame.item_rect_changed.emit)
	if item.id == "EXPENSEAM":
		slider.set_meta("eu4_name", "slider")
		view.invalidate_index()
	if not item.supported:
		if item.id == "EXPENSE_CORRUPTION":
			slider.set_value_no_signal(slider.min_value)
		frame.modulate.a = 0.75
		slider.tooltip_text = row.tooltip_text
static func _background_rail_center(frame: Control, rail: Rect2, list: ScrollContainer, background: TextureRect) -> float:
	# 原版 TrackButton 全透明，槽线画在经济底图上。用槽线的实绘中心对齐滑块与箭头。
	if not background.has_meta("economy_rail_image"):
		background.set_meta("economy_rail_image", background.texture.get_image())
	var image: Image = background.get_meta("economy_rail_image")
	var scale_to_pixels := Transform2D(0.0, Vector2(image.get_size()) / background.size, 0.0, Vector2.ZERO)
	var to_pixels := scale_to_pixels * background.get_global_transform().affine_inverse()
	var frame_to_pixels := to_pixels * frame.get_global_transform()
	frame_to_pixels.origin += (to_pixels * list.get_global_transform()).basis_xform(Vector2(list.scroll_horizontal, list.scroll_vertical))
	var bounds := frame_to_pixels * rail
	var inset := Vector2(0.0, bounds.size.y * 0.5)
	var area := Rect2i(Rect2(bounds.position - inset, bounds.size + inset)).intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	var x := area.get_center().x
	@warning_ignore("integer_division")
	var sample := area.size.x / 4
	var first := -1
	var closest := INF
	var center := bounds.get_center().y
	for y in range(maxi(area.position.y, 1), mini(area.end.y, image.get_height() - 1)):
		var color := image.get_pixel(x, y)
		var flat := color.a > 0.0 and color == image.get_pixel(x - sample, y) and color == image.get_pixel(x + sample, y)
		if flat:
			if first < 0:
				first = y
		elif first >= 0:
			if image.get_pixel(x, first - 1).get_luminance() > image.get_pixel(x, first).get_luminance() \
					and color.get_luminance() > image.get_pixel(x, y - 1).get_luminance():
				var band_center := (first + y) * 0.5
				var distance := absf(band_center - bounds.get_center().y)
				if distance < closest:
					closest = distance
					center = band_center
			first = -1
	return (frame_to_pixels.affine_inverse() * Vector2(bounds.get_center().x, center)).y


static func _paint_money(view: UiView, label: RichTextLabel, value: Variant, nonzero_role: String, signed := false) -> void:
	if value == null:
		label.remove_theme_color_override("default_color")
		UiRichText.set_source(label, "—", view.runtime.font_cache)
		return
	var amount := snappedf(float(value), 0.01)
	var zero := is_zero_approx(amount)
	var format := "%+.2f" if signed and not zero else "%.2f"
	var role := "highlight" if zero else nonzero_role
	UiRichText.set_source(label, GameSession.assets.colorize_text(format % amount, role), view.runtime.font_cache)


static func _text(key: String) -> String:
	return GameSession.assets.localise_eu4(key)


static func _template(key: String, placeholder: String, value: String) -> String:
	return GameSession.assets.localisation_source(key).replace(placeholder, value)
