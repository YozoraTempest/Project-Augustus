# SPDX-License-Identifier: GPL-3.0-only
class_name ProvinceViewBinder
extends Control

const UI_RUNTIME_SCRIPT := preload("res://ui/runtime/ui_runtime.gd")

var runtime: UiRuntime
var view: UiView
var _fallback_label: Label


func setup(directory: String) -> void:
	if directory.is_empty() or GameSession.backend == null or GameSession.assets == null:
		_build_fallback()
		return
	runtime = UI_RUNTIME_SCRIPT.new()
	runtime.mouse_filter = Control.MOUSE_FILTER_IGNORE
	runtime.size = Vector2(424, 520)
	runtime.scale = Vector2.ONE * 0.64
	add_child(runtime)
	if not runtime.open(directory, "interface/province.gui", GameSession.assets) or not _show_window():
		runtime.queue_free()
		runtime = null
		_build_fallback()
		return
	view = runtime.view
	for name in ["buildings", "recruitment", "armies", "build_tax"]:
		if view.has_control(name):
			view.set_visible(name, false)
	show_info({})


func _show_window() -> bool:
	if runtime == null or runtime.view == null:
		return false
	for window_name in ["provinceview", "province_window", "augustus_province"]:
		if runtime.view.has_control(window_name):
			runtime.show_window(window_name)
			return true
	return false


func show_info(province: Dictionary) -> void:
	if _fallback_label != null:
		_fallback_label.text = "省份：%s" % _value(province, "name")
	if view == null:
		return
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


func _bind(names: Array, text: String) -> void:
	for name: String in names:
		if view.has_control(name):
			view.set_text(name, text)
			return


func _value(values: Dictionary, key: String) -> String:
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
	if _fallback_label != null:
		return
	_fallback_label = Label.new()
	_fallback_label.text = "省份：—"
	_fallback_label.tooltip_text = "省份 EU4 界面资源不可用，详细操作仍在下方原生面板提供"
	_fallback_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_fallback_label.custom_minimum_size = Vector2(0, 32)
	add_child(_fallback_label)
