# SPDX-License-Identifier: GPL-3.0-only
class_name TopbarBinder
extends Control

const SLOTS := {
	"treasury": ["text_gold", "treasury"],
	"monthly_balance": ["text_monthly_balance", "monthly_balance"],
	"monthly_tax": ["monthly_tax"],
	"army_maintenance": ["army_maintenance"],
	"available": ["text_manpower", "manpower"],
	"adm": ["text_ADM", "admin_power"],
	"dip": ["text_DIP", "diplomatic_power"],
	"mil": ["text_MIL", "military_power"],
	"stability": ["text_stability", "stability"],
}
const UNBOUND_SLOTS := ["text_prestige", "text_merchants", "text_sailors", "text_diplomats", "text_missionaries"]
const ECONOMY_BUTTON: Array[String] = ["open_economy"]
const STABILITY_BUTTON: Array[String] = ["boost_stability"]

var runtime: UiRuntime
var view: UiView


func setup(directory: String, toggle_economy: Callable = Callable()) -> void:
	if view != null:
		return
	if not directory.is_empty() and GameSession.assets != null:
		runtime = UiRuntime.new()
		add_child(runtime)
		if runtime.open(directory, "interface/topbar.gui", GameSession.assets):
			for window_name in ["topbar", "augustus_topbar"]:
				if runtime.view.has_control(window_name):
					runtime.show_window(window_name)
					view = runtime.view
					break
		if view == null:
			remove_child(runtime)
			runtime.queue_free()
			runtime = null
	_build_missing_slots()
	view.bind_button_any(ECONOMY_BUTTON, toggle_economy)
	view.bind_button_any(STABILITY_BUTTON, _boost_stability)
	view.set_button_text_any(ECONOMY_BUTTON, "财政")
	view.set_button_text_any(STABILITY_BUTTON, "提升稳定度")
	for name in UNBOUND_SLOTS:
		view.set_text_any([name], "—")
		view.set_tooltip_any([name], "M2 待接入")
	var speed_controls := get_node_or_null("SpeedControlsBinder") as SpeedControlsBinder
	if speed_controls != null:
		speed_controls.setup(runtime, runtime.view if runtime != null else null)
	GameSession.clock_changed.connect(_refresh)
	GameSession.world_changed.connect(_refresh)
	visibility_changed.connect(_refresh)
	_refresh()


func _refresh() -> void:
	if not is_visible_in_tree(): return
	if view == null:
		return
	var country := GameSession.get_player_country()
	var finances := {}
	var manpower := {}
	if not country.is_empty() and GameSession.backend != null:
		finances = GameSession.backend.get_country_finances(country)
		manpower = GameSession.backend.get_country_manpower(country)
	for key: String in SLOTS:
		var names := _names(key)
		var data := manpower if key == "available" else finances
		var color := Color.TRANSPARENT
		if key == "treasury" or key == "monthly_balance":
			var negative: bool = data.get("treasury_negative" if key == "treasury" else "in_deficit", false)
			color = _color("R" if negative else "G")
		view.set_text_any(names, _value(data, key), color)
	view.set_sprite_frame_any(["icon_gold", "treasury_icon"], 2 if finances.get("treasury_negative", false) else 1)
	view.set_sprite_frame_any(["monthly_balance_icon"], 2 if finances.get("in_deficit", false) else 1)
	view.set_tooltip_any(_names("treasury"), _format_finance_tooltip(finances))
	view.set_tooltip_any(["icon_gold", "treasury_icon"], _format_finance_tooltip(finances))
	view.set_tooltip_any(_names("monthly_balance"), _format_finance_tooltip(finances))
	view.set_tooltip_any(_names("available"), _format_manpower_tooltip(manpower))
	for key in ["adm", "dip", "mil"]:
		view.set_tooltip_any(_names(key), _format_power_tooltip({"pool": finances, "kind": key}))
	var stability_tooltip := _format_stability_tooltip(finances)
	view.set_tooltip_any(_names("stability"), stability_tooltip)
	view.set_tooltip_any(STABILITY_BUTTON, stability_tooltip)
	view.set_disabled_any(STABILITY_BUTTON, not finances.get("can_boost_stability", false))
	view.set_disabled_any(ECONOMY_BUTTON, country.is_empty())


func _boost_stability() -> void:
	var result := GameSession.dispatch_command("boost_stability")
	if not result.ok:
		view.set_tooltip_any(STABILITY_BUTTON, result.message)


func _build_missing_slots() -> void:
	var panel := PanelContainer.new()
	add_child(panel)
	var rows := VBoxContainer.new()
	panel.add_child(rows)
	var summary := HBoxContainer.new()
	var actions := HBoxContainer.new()
	rows.add_child(summary)
	rows.add_child(actions)
	if view == null:
		view = UiView.new(self)
	var labels := {"treasury": "国库", "monthly_balance": "月净收支", "available": "人力", "adm": "行政", "dip": "外交", "mil": "军事", "stability": "稳定度"}
	for key: String in labels:
		if view.get_control_any(_names(key)) != null:
			continue
		var group := HBoxContainer.new()
		summary.add_child(group)
		var caption := Label.new()
		caption.text = labels[key]
		group.add_child(caption)
		var label := Label.new()
		label.text = "—"
		label.set_meta("eu4_name", _names(key)[0])
		group.add_child(label)
	for names: Array[String] in [ECONOMY_BUTTON, STABILITY_BUTTON]:
		if view.get_control_any(names) == null:
			var button := Button.new()
			button.set_meta("eu4_name", names[0])
			actions.add_child(button)
	if runtime != null:
		panel.set_anchors_and_offsets_preset(Control.PRESET_BOTTOM_LEFT, Control.PRESET_MODE_MINSIZE)
		view = UiView.new(self, runtime.diagnostics, runtime)
	panel.visible = summary.get_child_count() > 0 or actions.get_child_count() > 0


static func _names(key: String) -> Array[String]:
	return Array(SLOTS[key], TYPE_STRING, "", null)


static func _value(data: Dictionary, key: String) -> String:
	var value: Variant = data.get(key)
	return "—" if value == null else str(value)


static func _format_finance_tooltip(data: Dictionary) -> String:
	return "国库 %s 金币\n月税收 +%s · 生产 +%s\n陆军 -%s · 要塞 -%s · 利息 -%s\n月净收支 %s\n最近月结 %s · 净收支 %s" % [
		_value(data, "treasury"), _value(data, "monthly_tax"), _value(data, "monthly_production"),
		_value(data, "army_maintenance"), _value(data, "fort_maintenance"), _value(data, "loan_interest"),
		_value(data, "monthly_balance"), _value(data, "last_settlement_month"), _value(data, "last_balance"),
	]


static func _format_manpower_tooltip(data: Dictionary) -> String:
	return "可用人力 %s / %s\n每月恢复 +%s" % [_value(data, "available"), _value(data, "capacity"), _value(data, "monthly_recovery")]


static func _format_power_tooltip(data: Dictionary) -> String:
	var pool: Dictionary = data.pool
	var kind: String = data.kind
	return "%s / %s · 每月 +%s\n君主 %s · 能力 %s" % [_value(pool, kind), _value(pool, "power_cap"), _value(pool, kind + "_gain"), _value(pool, "ruler_name"), _value(pool, "ruler_" + kind)]


static func _format_stability_tooltip(data: Dictionary) -> String:
	var description := "稳定度 %s · 过度扩张 %s\n提升所需行政点数 %s" % [_value(data, "stability"), _value(data, "overextension_text"), _value(data, "boost_stability_cost")]
	if data.get("bankrupt", false):
		description += "\n破产持续至 %s" % _value(data, "bankrupt_until")
	return description


func _color(name: String) -> Color:
	if GameSession.assets != null:
		var channels := GameSession.assets.resolve_color(name)
		if not channels.is_empty():
			return Color8(channels.r, channels.g, channels.b)
	return Color.TRANSPARENT
