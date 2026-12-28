# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const UiValue := preload("res://ui/runtime/ui_value.gd")
const StockDialog := preload("res://scenes/save/stock_dialog.gd")


static func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)


static func _monthly(quote: Dictionary) -> String:
	var rate := UiValue.highlight("%.1f%%" % (float(quote.strength_permille) / 10.0))
	return _loc("MISSIONARY_MONTHLY_PROGRESS").replace("$PROGRESS|Y1%$", rate) + "\n" + str(quote.sources)


static func description(quote: Dictionary, province: String) -> String:
	var cost := _loc("CONFIRMMISSION_MAINTENANCE_COST").replace("$COST|R$", UiValue.negative(str(quote.cost)))
	var estimate := _loc("MISSIONARY_NO_END_DATE").replace("$NAME$", province)
	if quote.months > 0:
		estimate = _loc("MISSIONARY_TIME").replace("$MONTHS|Y0$", UiValue.highlight(str(quote.months))) \
			.replace("$PROVINCE$", province).replace("$RELIGION|Y$", UiValue.highlight(str(quote.target)))
	return "\n".join([cost, estimate, _monthly(quote)])


static func active_tip(quote: Dictionary, shortcut: String) -> String:
	var cancel := _loc("CAN_RECALL_MISSIONARY").replace("$COST|Y$", UiValue.highlight(str(quote.cost)))
	var progress := UiValue.highlight("%.1f%%" % (float(quote.progress) / 10.0))
	var lines := PackedStringArray([cancel, _loc("MISSIONARY_PROGRESS").replace("$VAL|Y1%$", progress)])
	if quote.paused:
		lines.append(TranslationServer.translate("AUG_CONVERSION_PAUSED"))
	if not shortcut.is_empty():
		lines.append(_loc("SHORTCUT").replace("$KEY|Y$", UiValue.highlight(shortcut)))
	return "\n".join(lines)


static func details(quote: Dictionary) -> String:
	var paid := _loc("PROVINCEMISSION_MAINTENANCE_COST").replace("$COST|R$", UiValue.negative(str(quote.paid)))
	var total := _loc("MISSIONARY_FULL_STRENGTH").replace("$VALUE$", "%.1f%%" % (float(quote.strength_permille) / 10.0))
	return "\n".join([paid, _monthly(quote), total])


static func confirm(host: Control, body: String, accept: Callable) -> Window:
	var title := _loc("CONFIRMMISSIONTITLE")
	var popup := StockDialog.open(host, title, body, accept)
	if popup != null:
		return popup
	var dialog := ConfirmationDialog.new()
	dialog.title = title
	var label := RichTextLabel.new()
	label.fit_content = true
	label.autowrap_mode = TextServer.AUTOWRAP_OFF
	UiRichText.set_source(label, body, GameSession.ui_font_cache)
	dialog.add_child(label)
	host.add_child(dialog)
	dialog.confirmed.connect(accept)
	dialog.visibility_changed.connect(func() -> void:
		if not dialog.visible: dialog.queue_free())
	dialog.popup_centered()
	return dialog
