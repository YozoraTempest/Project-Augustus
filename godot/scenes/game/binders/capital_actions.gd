# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const SITE_ACTIONS := {
	"move_capital": ["move_capital", "CONFIRMOVECAPITALTITLE", "ADM"],
	"move_trade_port": ["move_trade_port", "CONFIRMOVETRADEPORTTITLE", "DIP"],
	"center_of_trade_button": ["upgrade_trade_center", "COT_UPGRADE_CONFIRM_TITLE", "¤"],
}
var _site_confirmation := preload("res://scenes/game/binders/celestial_order.gd").new()

func dismiss() -> void:
	_site_confirmation.dismiss()

func present(host: Control, view: UiView, province: Dictionary, refresh: Callable, hidden: bool, fallback: bool) -> void:
	var capital: bool = province.get("is_country_capital", false)
	var port: bool = province.get("have_trade_port", false)
	var level: int = int(province.get("center_level", 0))
	var own: bool = province.get("owner") == GameSession.get_player_country()
	for key: String in SITE_ACTIONS:
		if not view.has_control(key): continue
		var quote: Dictionary = province.get(SITE_ACTIONS[key][0], {})
		var shown: bool = not hidden and own and not quote.is_empty()
		match key:
			"move_capital": shown = shown and not capital
			"move_trade_port": shown = shown and not port
			"center_of_trade_button": shown = shown and level > 0 and level < 3
		view.set_visible(key, shown)
		view.set_disabled(key, not quote.get("affordable", false))
		var control: BaseButton = view.get_control(key) as BaseButton
		if not shown or control == null: continue
		var item: Dictionary = {"id": int(province.id), "name": str(province.name), "quote": quote}
		control.set_meta("site_action", item)
		var callback: Callable = _confirm_site.bind(host, key, control, refresh)
		view.bind_button(key, callback)
		var caption: String = _site_caption(key, quote)
		if fallback: view.set_button_text(key, caption)
		GameSession.ui_tooltip_manager.set_text_tooltip(control, caption)

func _site_caption(key: String, quote: Dictionary) -> String:
	var spec: Array = SITE_ACTIONS[key]
	var title: String = GameText.label(str(spec[1]))
	if quote.has("cost"):
		title += " · %d %s" % [quote.cost, spec[2]]
	return title

func _confirm_site(host: Control, key: String, control: BaseButton, refresh: Callable) -> void:
	var spec: Array = SITE_ACTIONS[key]
	var kind: String = str(spec[0])
	var site: Dictionary = control.get_meta("site_action")
	var quote: Dictionary = site.quote
	if not quote.get("affordable", false): return
	var order: Dictionary = {"province_id": site.id, "quoted_cost": quote.cost, "epoch": GameSession.session.get_ui_read_version().epoch}
	var item: Dictionary = {"order": order, "title": GameText.label(str(spec[1])), "tip": "%s\n%s" % [site.name, _site_caption(key, quote)]}
	_site_confirmation.confirm(host, kind, item, refresh)
