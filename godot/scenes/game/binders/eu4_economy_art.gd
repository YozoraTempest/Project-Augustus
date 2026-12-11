# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const INCOME := [
	["INCOMETAX", "monthly_tax"], ["INCOMEPROD", "monthly_production"],
	["INCOMETRADE", "monthly_trade"], ["INCOMEGOLD"], ["INCOMETARRIFFS"], ["INCOMEVASSAL", "vassal_income"],
	["INCOMEHARBORFEES"], ["WARSUBSIDIES_ECOVIEW"], ["SPOILS_OF_WAR_ECOVIEW"],
	["INCOME_WAR_REPARATION"], ["CONDOTTIERI"], ["KNOWLEDGE_SHARING_ECOVIEW"],
]
const EXPENSES := [
	["EXPENSECOURT"], ["EXPENSE_STATE_MAINTENANCE"], ["EXPENSEINTEREST", "loan_interest"],
	["EXPENSEDIPLOMATIC", "vassal_fee"], ["EXPENSEFORTM", "fort_maintenance"], ["COLONIESMAINTENANCE", "", true],
	["MISSIONARIESMAINTENANCE", "", true], ["EXPENSE_CORRUPTION", "", true],
	["EXPENSEAM", "army_maintenance", true], ["EXPENSEFM", "naval_maintenance", true],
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


static func slider_with_parts(source: Dictionary) -> Dictionary:
	var strip := source.duplicate()
	strip.children = source.children.duplicate()
	for index in strip.children.size():
		var spec: Dictionary = strip.children[index]
		if spec.name != "slider": continue
		var frame := spec.duplicate()
		frame.kind = "container"
		frame.name = "slider_frame"
		strip.children[index] = frame
		break
	return strip


static func finish_window(view: UiView, slider_template: Dictionary) -> void:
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
	var income := view.get_control("incomes_listbox") as ScrollContainer
	var expenses := view.get_control("expenses_listbox") as ScrollContainer
	for list: ScrollContainer in [income, expenses]:
		list.mouse_filter = Control.MOUSE_FILTER_PASS
		# ScrollContainer 每次绘制都会恢复自己的裁剪矩形，金额栏要在绘制时扩展。
		list.draw.connect(_fit_budget_clip.bind(list))
		list.get_node("Items").resized.connect(list.queue_redraw)
	var template := view.runtime.top_level_template(SLIDER_TEMPLATE)
	for spec: Dictionary in slider_template.children:
		if spec.name == "slider":
			template.set_meta("economy_slider", spec)
			var frame := view.get_control_in(template, "slider_frame")
			for part: Button in frame.find_children("*", "Button", false, false):
				part.set_meta("economy_art_bounds", _texture_bounds(part))
			break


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
	var line_height := 0.0
	for label: RichTextLabel in row.find_children("*", "RichTextLabel", true, false):
		label.autowrap_mode = TextServer.AUTOWRAP_OFF
		line_height = maxf(line_height, label.size.y)
		# 位图字体行盒高于 maxHeight 时，居中超出的上下留白。
		var font := label.get_theme_font("normal_font")
		var face := label.get_theme_font_size("normal_font_size")
		label.position.y += minf(0.0, (label.size.y - font.get_height(face)) * 0.5)
	# 预算表按文字行高加列表间距排版；行模板外壳不占第二份行间距。
	row.custom_minimum_size.y = line_height
	if item.slider:
		_mount_slider(view, row, item.supported, item.id == "EXPENSE_CORRUPTION")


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
	_paint_money(view, view.get_control("incomes_total"), economy.get("total_income"), "G")
	_paint_money(view, view.get_control("expenses_total"), economy.get("total_expense"), "R")
	var balance: Variant = economy.get("monthly_balance")
	_paint_money(view, view.get_control("balance"), balance, "R" if economy.get("balance_negative", false) else "G", true)
	var loan: Variant = economy.get("loan_size")
	view.set_rich_text("take_loan_sum", "—" if loan == null else _template("TAKE_LOAN_SUM", "$SUM|Y$", "§Y%.0f§!" % float(loan)))
	if view.has_control("title"):
		view.set_rich_text("title", _template("CV_REPAY_LOAN_TITLE", "$VAL$", str(economy.get("loans_count", 0))))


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
	strip.position.y += row.custom_minimum_size.y
	row.custom_minimum_size.y += strip.size.y
	var frame := view.get_control_in(strip, "slider_frame")
	var slider := HSlider.new()
	frame.add_child(slider)
	var spec: Dictionary = strip.get_meta("economy_slider")
	var fields := _slider_fields(spec)
	# 原脚本使用比率，财政命令使用千分比。
	slider.min_value = 1000.0 * float(fields.get("minvalue", 0.0))
	slider.max_value = 1000.0 * float(fields.get("maxvalue", 1.0))
	slider.step = 1000.0 * float(fields.get("stepsize", 0.01))
	slider.focus_mode = Control.FOCUS_NONE
	slider.scrollable = false
	slider.editable = editable
	slider.set_meta("eu4_name", "slider" if editable else "")
	view.invalidate_index()
	if not editable:
		var initial := 1000.0 * float(fields.get("startvalue", 1.0))
		slider.set_value_no_signal(slider.min_value if starts_at_zero else initial)
		frame.modulate.a = 0.75
		slider.tooltip_text = row.tooltip_text
	var track := view.get_control_in(frame, str(fields.get("track", ""))) as Button
	var thumb := view.get_control_in(frame, str(fields.get("slider", ""))) as Button
	var left := view.get_control_in(frame, str(fields.get("leftbutton", ""))) as Button
	var right := view.get_control_in(frame, str(fields.get("rightbutton", ""))) as Button
	slider.move_to_front()
	for art in [track, thumb]:
		if art != null:
			art.mouse_filter = Control.MOUSE_FILTER_IGNORE
			art.focus_mode = Control.FOCUS_NONE
	if thumb != null:
		thumb.move_to_front()
	var transparent := StyleBoxEmpty.new()
	for state in ["slider", "grabber_area", "grabber_area_highlight"]:
		slider.add_theme_stylebox_override(state, transparent)
	for direction in [-1, 1]:
		var arrow := left if direction < 0 else right
		if arrow == null:
			continue
		arrow.move_to_front()
		arrow.focus_mode = Control.FOCUS_NONE
		arrow.disabled = not editable
		if editable:
			arrow.set_meta("eu4_effect", "buttonstate")
			arrow.pressed.connect(func() -> void: slider.value += direction * slider.step)
		else:
			arrow.tooltip_text = row.tooltip_text
	var geometry := {"thumb": thumb.position if thumb != null else Vector2.ZERO,
		"left": left.position if left != null else Vector2.ZERO,
		"right": right.position if right != null else Vector2.ZERO}
	var list := row.get_parent().get_parent() as ScrollContainer
	var background := view.get_control("background") as TextureRect
	var layout := _layout_slider.bind(frame, slider, track, thumb, left, right, geometry, list, background)
	frame.item_rect_changed.connect(layout)
	row.item_rect_changed.connect(layout)
	for part in [track, thumb, left, right]:
		if part != null:
			part.resized.connect(layout)
	if thumb != null:
		var move := _move_thumb.bind(slider, thumb)
		slider.draw.connect(move)
		slider.value_changed.connect(func(_value: float) -> void: move.call())
	layout.call()


static func _layout_slider(frame: Control, slider: HSlider, track: Button, thumb: Button,
		left: Button, right: Button, geometry: Dictionary, list: ScrollContainer, background: TextureRect) -> void:
	var rail := Rect2(Vector2.ZERO, frame.size)
	var center_y := rail.get_center().y
	if track != null:
		var declared: Vector2 = track.get_meta("eu4_box")
		# 轨道贴图也用于年份滑条；未声明宽度时只铺满当前滑条。
		if declared.x <= 0.0:
			track.custom_minimum_size = Vector2.ZERO
			track.size.x = maxf(1.0, frame.size.x - track.position.x)
		rail = Rect2(track.position, track.size * track.scale)
		var art := _painted_rect(track)
		center_y = rail.position.y + art.get_center().y if art.has_area() else rail.get_center().y
		if not art.has_area() and declared == Vector2.ZERO and track.position == Vector2.ZERO:
			center_y = _background_rail_center(frame, list, background, rail)
	for arrow: Button in [left, right]:
		if arrow == null: continue
		var offset: Vector2 = geometry.left if arrow == left else geometry.right
		var extent := arrow.size * arrow.scale
		# 横条的右键靠末端排布；纵向模板的结束坐标不作为横条偏移。
		var y_offset := offset.y if offset.y < frame.size.y else 0.0
		arrow.position = Vector2(offset.x if arrow == left else frame.size.x - extent.x + offset.x,
			center_y - _painted_rect(arrow).get_center().y + y_offset)
	var start := maxf(rail.position.x, left.position.x + left.size.x * left.scale.x) if left != null else rail.position.x
	var end := minf(rail.end.x, right.position.x) if right != null else rail.end.x
	var painted := _painted_rect(thumb) if thumb != null else Rect2(Vector2.ZERO, Vector2.ONE)
	var offset: Vector2 = geometry.thumb
	var thumb_center := center_y + offset.y
	var top := minf(center_y - rail.size.y * 0.5, thumb_center - painted.size.y * 0.5)
	var bottom := maxf(center_y + rail.size.y * 0.5, thumb_center + painted.size.y * 0.5)
	slider.position = Vector2(start + offset.x, top)
	slider.size = Vector2(maxf(1.0, end - start), bottom - top)
	var hit_width := maxi(1, ceili(painted.size.x))
	if slider.get_theme_icon("grabber").get_width() != hit_width or not slider.has_theme_icon_override("grabber"):
		# 输入仍走 Godot 原生 HSlider，透明滑块只提供与可见滑块一致的拖动范围。
		var transparent := ImageTexture.create_from_image(Image.create_empty(hit_width, 1, false, Image.FORMAT_RGBA8))
		for state in ["grabber", "grabber_highlight", "grabber_disabled"]:
			slider.add_theme_icon_override(state, transparent)
	if thumb != null:
		thumb.position.y = thumb_center - painted.get_center().y
		_move_thumb(slider, thumb)


static func _move_thumb(slider: HSlider, thumb: Button) -> void:
	var hit_width := slider.get_theme_icon("grabber").get_width()
	thumb.position.x = slider.position.x + maxf(0.0, slider.size.x - hit_width) * slider.ratio \
		+ hit_width * 0.5 - _painted_rect(thumb).get_center().x


static func _texture_bounds(part: Button) -> Rect2:
	var style := part.get_theme_stylebox("normal") as StyleBoxTexture
	if style == null or style.texture == null:
		return Rect2(Vector2.ZERO, Vector2.ONE)
	var image := style.texture.get_image()
	var used := Rect2(image.get_used_rect())
	var extent := Vector2(image.get_size())
	return Rect2(used.position / extent, used.size / extent)


static func _painted_rect(part: Button) -> Rect2:
	var bounds: Rect2 = part.get_meta("economy_art_bounds")
	var extent := part.size * part.scale
	return Rect2(bounds.position * extent, bounds.size * extent)


static func _background_rail_center(frame: Control, list: ScrollContainer, background: TextureRect, rail: Rect2) -> float:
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


static func _slider_fields(spec: Dictionary) -> Dictionary:
	var fields := {}
	for field: Dictionary in spec.extensions:
		var key := str(field.key).to_lower()
		if key in ["minvalue", "maxvalue", "stepsize", "startvalue", "slider", "track", "leftbutton", "rightbutton"]:
			fields[key] = field.value.value
	return fields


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
