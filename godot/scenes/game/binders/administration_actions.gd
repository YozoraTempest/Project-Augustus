# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const Confirmation := preload("res://scenes/game/binders/celestial_order.gd")
var _confirmation := Confirmation.new()
var _active := {}

func dismiss() -> void:
	_confirmation.dismiss()
	_active.clear()

func bind(host: Control, button: BaseButton, data: Dictionary, kinds: Array, refresh: Callable) -> void:
	if button == null:
		return
	var item := {}
	for quote: Dictionary in data.get("actions", []):
		if quote.kind in kinds:
			item = describe(quote)
			break
	if _active.get("slot") == button and item != _active.get("item"):
		dismiss()
	button.disabled = not item.has("order")
	button.mouse_default_cursor_shape = Control.CURSOR_ARROW if button.disabled else Control.CURSOR_POINTING_HAND
	button.set_meta("administration_item", item)
	GameSession.ui_tooltip_manager.set_text_tooltip(button, item.get("tip", ""))
	var pressed := _confirm.bind(host, button, refresh)
	if not button.pressed.is_connected(pressed):
		button.pressed.connect(pressed)

func _confirm(host: Control, button: BaseButton, refresh: Callable) -> void:
	var item: Dictionary = button.get_meta("administration_item", {})
	if item.has("order"):
		_active = {"slot": button, "item": item}
		_confirmation.confirm(host, item.kind, item, refresh)

func describe(quote: Dictionary) -> Dictionary:
	var title := tr("AUG_ADMIN_" + str(quote.kind).to_upper())
	var lines := PackedStringArray([title])
	if quote.expected is Dictionary:
		var expected: Dictionary = quote.expected
		if expected.has("cost_milli"):
			lines.append(tr("AUG_ADMIN_EXPENSE").format({"cost": float(expected.cost_milli) / 1000.0, "gain": expected.capacity_gain}))
		elif expected.has("targets"):
			lines.append("%d ADM" % expected.total_adm)
			for target: Dictionary in expected.targets:
				lines.append("#%d · %s · %d ADM · %s" % [target.province, grade(target.transition.to), target.paid_adm, target.completes_on])
		elif expected.has("state"):
			lines.append(GameSession.assets.localisation_source(expected.area))
			for row: Dictionary in expected.provinces:
				lines.append("#%d · %s → %s · %.1f%% → %.1f%%" % [row.id, grade(row.from), grade(row.to), float(row.autonomy_before_milli) / 1000.0, float(row.autonomy_after_milli) / 1000.0])
				if row.get("leaves_trade_company", false):
					lines.append(tr("AUG_ADMIN_REMOVE_TRADE_COMPANY_PROVINCE"))
		elif expected.has("capacity_before"):
			lines.append(tr("AUG_ADMIN_BALANCE").format({"income": expected.monthly_balance_delta, "before": expected.capacity_before, "after": expected.capacity_after}))
			for key in ["reentry_on", "penalty_until"]:
				if expected.get(key) != null:
					lines.append(tr("AUG_ADMIN_" + str(key).to_upper()) + " " + str(expected[key]))
			for merchant: Array in expected.recalled:
				lines.append(tr("AUG_ADMIN_RECALL") + " " + str(merchant[1]))
	if quote.get("reason") != null:
		lines.append(str(quote.reason))
	var item := {"kind": quote.kind, "title": title, "tip": "\n".join(lines)}
	if quote.get("order") is Dictionary:
		item.order = quote.order
	return item

func grade(value: Variant) -> String:
	return tr("AUG_ADMIN_" + str(value).to_upper()) if value != null else "—"

func company(host: Control, view: UiView, panel: Control, id: int, refresh: Callable) -> void:
	var button := view.get_control_in(panel, "trade_company_button") as BaseButton
	var icon := view.get_control_in(panel, "trade_company_icon")
	var data: Dictionary = GameSession.session.get_company_province(id) if id > 0 else {}
	if icon != null:
		icon.visible = data.get("member", false)
	if button != null:
		button.visible = data.get("region") != null
		bind(host, button, data, ["add_trade_company_province", "remove_trade_company_province"], refresh)
