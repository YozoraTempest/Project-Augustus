# SPDX-License-Identifier: GPL-3.0-only
class_name ProvinceViewBinder
extends Control

const UI_RUNTIME_SCRIPT := preload("res://ui/runtime/ui_runtime.gd")

const SLOTS := {
	"monthly_production": ["province_monthly_production"],
	"local_autonomy_text": ["local_autonomy_value", "local_autonomy"],
	"fort_monthly_maintenance": ["fort_monthly_maintenance"],
	"coring_status": ["coring_status"],
}
const UNBOUND_SLOTS := []
const START_CORE: Array[String] = ["add_core_button", "start_coring"]
const CANCEL_CORE: Array[String] = ["cancel_coring"]
const RAISE: Array[String] = ["inc_autonomy_button", "raise_autonomy"]
const LOWER: Array[String] = ["dec_autonomy_button", "lower_autonomy"]
const FORT: Array[String] = ["fort_maintenance_checkbox", "toggle_fort_mothball"]
const PROGRESS: Array[String] = ["coring_progress"]

var runtime: UiRuntime
var view: UiView
var _province_id := 0


func setup(directory: String) -> void:
	if view != null:
		return
	if not directory.is_empty() and GameSession.assets != null:
		runtime = UI_RUNTIME_SCRIPT.new()
		add_child(runtime)
		if runtime.open(directory, "interface/province.gui", GameSession.assets) and _show_window():
			view = runtime.view
		else:
			remove_child(runtime)
			runtime.queue_free()
			runtime = null
	if view == null:
		_build_fallback()
	for name in ["buildings", "recruitment", "armies", "build_tax"]:
		view.set_visible_any([name], false)
	view.bind_button_any(START_CORE, _dispatch.bind("start_coring"))
	view.bind_button_any(CANCEL_CORE, _dispatch.bind("cancel_coring"))
	view.bind_button_any(RAISE, _dispatch.bind("change_autonomy", {"action": "raise"}))
	view.bind_button_any(LOWER, _dispatch.bind("change_autonomy", {"action": "lower"}))
	view.bind_button_any(FORT, _toggle_fort)
	var progress := view.get_control_any(PROGRESS) as Range
	if progress != null:
		progress.max_value = 1000
		progress.mouse_filter = Control.MOUSE_FILTER_IGNORE
		progress.focus_mode = Control.FOCUS_NONE
		if progress is Slider:
			progress.editable = false
	visibility_changed.connect(_refresh)
	_refresh()


func _show_window() -> bool:
	if runtime == null or runtime.view == null:
		return false
	for window_name in ["provinceview", "province_window", "augustus_province"]:
		if runtime.view.has_control(window_name):
			runtime.show_window(window_name)
			return true
	return false


func show_info(province: Dictionary) -> void:
	var id: int = province.get("id", 0)
	if id != _province_id and view != null:
		view.set_text_any(["province_command_error"], "")
	_province_id = id
	if is_visible_in_tree():
		_render(province)


func _refresh() -> void:
	if not is_visible_in_tree(): return
	var province := GameSession.backend.get_province_info(_province_id) if GameSession.backend != null and _province_id != 0 else {}
	_render(province)


func _render(province: Dictionary) -> void:
	if view == null:
		return
	_render_politics(province)
	if province.is_empty():
		_bind(["province_heading"], "省份信息")
		_bind(["province_title"], "未选择省份")
		_bind(["province_id", "owner", "controller", "terrain", "terrain_type", "culture", "religion", "trade_good", "development", "base_tax", "base_production", "base_manpower", "province_monthly_tax", "construction", "fortification", "occupation", "siege"], "—")
		return
	_bind(["province_heading"], "省份信息")
	_bind(["province_title"], _value(province, "name"))
	_bind(["province_id"], "编号：#%s" % _value(province, "id"))
	_bind(["owner"], "归属国：%s" % _country_name(province, "owner"))
	_bind(["controller"], "控制者：%s" % _country_name(province, "controller"))
	_bind(["terrain", "terrain_type"], "地形：%s" % _value(province, "kind"))
	_bind(["culture"], "文化：%s" % _value(province, "culture"))
	_bind(["religion"], "宗教：%s" % _value(province, "religion"))
	_bind(["trade_good"], "商品：%s" % _value(province, "trade_good"))
	_bind(["development"], "发展度：%s" % _value(province, "development"))
	_bind(["base_tax"], "税收：%s" % _value(province, "base_tax"))
	_bind(["base_production"], "生产：%s" % _value(province, "base_production"))
	_bind(["base_manpower"], "人力：%s" % _value(province, "base_manpower"))
	_bind(["province_monthly_tax"], "月税收：%s" % _value(province, "monthly_tax"))
	var fortification := _fortification_text(province)
	_bind(["construction", "fortification", "occupation", "siege"], fortification)


func _render_politics(province: Dictionary) -> void:
	var land: bool = province.get("kind") == "land"
	var coring: bool = province.get("coring_completes_on") != null
	var owned: bool = land and province.get("owner") == GameSession.get_player_country()
	var controlled: bool = owned and province.get("controller") == province.get("owner")
	var values := {
		"monthly_production": "月生产收入：%s" % _value(province, "monthly_production"),
		"local_autonomy_text": "自治度：%s" % _value(province, "local_autonomy_text"),
		"fort_monthly_maintenance": "要塞月费：%s" % _value(province, "fort_monthly_maintenance"),
		"coring_status": "造核完成于 %s" % province.coring_completes_on if coring else ("本国核心" if province.get("is_core", false) else "非核心"),
	}
	for key: String in SLOTS:
		var names := Array(SLOTS[key], TYPE_STRING, "", null)
		view.set_text_any(names, values[key])
		view.set_visible_any(names, land)
	view.set_tooltip_any(["province_monthly_production"], _format_production_tooltip(province))
	view.set_tooltip_any(Array(SLOTS.local_autonomy_text, TYPE_STRING, "", null), _format_autonomy_tooltip(province))
	view.set_tooltip_any(RAISE, _format_autonomy_tooltip(province))
	view.set_tooltip_any(LOWER, _format_autonomy_tooltip(province))
	view.set_tooltip_any(START_CORE, _format_coring_tooltip(province))
	view.set_visible_any(START_CORE, owned and not province.get("is_core", false) and not coring)
	view.set_disabled_any(START_CORE, not province.get("can_core", false))
	view.set_visible_any(CANCEL_CORE, owned and coring)
	view.set_disabled_any(CANCEL_CORE, not controlled)
	view.set_visible_any(PROGRESS, coring)
	if coring:
		view.set_range_value_any(PROGRESS, province.coring_progress_permille)
	for names: Array[String] in [RAISE, LOWER]:
		view.set_visible_any(names, owned)
	view.set_disabled_any(RAISE, not province.get("can_raise_autonomy", false))
	view.set_disabled_any(LOWER, not province.get("can_lower_autonomy", false))
	view.set_visible_any(FORT, owned and province.get("fortified", false))
	view.set_disabled_any(FORT, not province.get("can_toggle_fort_mothball", false))
	view.set_button_text_any(FORT, "启用要塞" if province.get("fort_mothballed", false) else "停用要塞")


func _toggle_fort() -> void:
	var province := GameSession.backend.get_province_info(_province_id)
	_dispatch("set_fort_mothballed", {"mothballed": not province.get("fort_mothballed", false)})


func _dispatch(kind: String, args: Dictionary = {}) -> void:
	var parameters := args.duplicate()
	parameters["province_id"] = _province_id
	var result := GameSession.dispatch_command(kind, parameters)
	view.set_text_any(["province_command_error"], result.message)
	if not result.ok and view.get_control_any(["province_command_error"]) == null:
		var dialog := AcceptDialog.new()
		dialog.dialog_text = result.message
		add_child(dialog)
		dialog.confirmed.connect(dialog.queue_free)
		dialog.canceled.connect(dialog.queue_free)
		dialog.popup_centered()


func _bind(names: Array[String], text: String) -> void:
	view.set_text_any(names, text)


static func _format_production_tooltip(data: Dictionary) -> String:
	return "贸易品价格：%s 金币" % _value(data, "trade_good_price")


static func _format_autonomy_tooltip(data: Dictionary) -> String:
	return "冷却至 %s" % data.autonomy_cooldown_until if data.get("autonomy_cooldown_until") != null else "自治度：%s" % _value(data, "local_autonomy_text")


static func _format_coring_tooltip(data: Dictionary) -> String:
	return "造核所需行政点数：%s" % _value(data, "coring_cost")


static func _value(values: Dictionary, key: String) -> String:
	var value: Variant = values.get(key, null)
	return "—" if value == null else str(value)


func _country_name(values: Dictionary, key: String) -> String:
	var name := _value(values, key + "_name")
	return name if name != "—" else _value(values, key)


func _fortification_text(province: Dictionary) -> String:
	if bool(province.get("fortified", false)):
		var fort := "要塞：%s 级" % _value(province, "fort_level")
		if province.get("siege_days", null) != null:
			fort += "\n围城进度：%s / %s 天" % [_value(province, "siege_days"), _value(province, "siege_total")]
		return fort
	if province.get("occupation_days", null) != null:
		return "占领进度：%s / %s 天" % [_value(province, "occupation_days"), _value(province, "occupation_total")]
	return "要塞/占领/围城：无"


func _build_fallback() -> void:
	var body := VBoxContainer.new()
	add_child(body)
	body.set_anchors_and_offsets_preset(Control.PRESET_TOP_WIDE)
	for name in ["coring_status", "local_autonomy", "province_monthly_production", "fort_monthly_maintenance"]:
		var label := Label.new()
		label.set_meta("eu4_name", name)
		body.add_child(label)
	var progress := ProgressBar.new()
	progress.set_meta("eu4_name", "coring_progress")
	progress.max_value = 1000
	body.add_child(progress)
	var actions := GridContainer.new()
	actions.columns = 2
	body.add_child(actions)
	for item in [[START_CORE[1], "开始造核"], [CANCEL_CORE[0], "取消造核"], [RAISE[1], "提高自治度"], [LOWER[1], "降低自治度"], [FORT[1], "停用要塞"]]:
		var button := Button.new()
		button.set_meta("eu4_name", item[0])
		button.text = item[1]
		actions.add_child(button)
	var error := Label.new()
	error.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	error.set_meta("eu4_name", "province_command_error")
	body.add_child(error)
	body.minimum_size_changed.connect(func(): custom_minimum_size.y = body.get_combined_minimum_size().y)
	custom_minimum_size.y = body.get_combined_minimum_size().y
	view = UiView.new(body)
