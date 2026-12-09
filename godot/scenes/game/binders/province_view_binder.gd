# SPDX-License-Identifier: GPL-3.0-only
class_name ProvinceViewBinder
extends Control

const TOOLTIPS := {
	"production": {"id": "province.production", "scope_path": "display.scope"},
	"autonomy": {"id": "province.autonomy", "scope_path": "display.scope"},
	"coring": {"id": "province.coring", "scope_path": "display.scope"},
}
const BINDINGS := {
	"province_heading": {"text": {"value": "省份信息"}},
	"province_title": {"text": "province.core.name"},
	"province_id": {"text": {"loc": "编号：#{0}", "args": ["province.core.id"]}},
	"owner": {"text": {"loc": "归属国：{0}", "args": ["details.owner"]}},
	"controller": {"text": {"loc": "控制者：{0}", "args": ["details.controller"]}},
	"terrain": {"aliases": ["terrain_type"], "text": {"loc": "地形：{0}", "args": ["details.kind"]}},
	"culture": {"text": {"loc": "文化：{0}", "args": ["details.culture"]}},
	"religion": {"text": {"loc": "宗教：{0}", "args": ["details.religion"]}},
	"trade_good": {"text": {"loc": "商品：{0}", "args": ["details.trade_good"]}},
	"development": {"text": {"loc": "发展度：{0}", "args": ["province.core.development"]}},
	"base_tax": {"text": {"loc": "税收：{0}", "args": ["details.base_tax"]}},
	"base_production": {"text": {"loc": "生产：{0}", "args": ["details.base_production"]}},
	"base_manpower": {"text": {"loc": "人力：{0}", "args": ["details.base_manpower"]}},
	"province_monthly_tax": {"text": {"loc": "月税收：{0}", "args": ["province.core.monthly_tax"]}},
	"construction": {"text": "province.core.construction"},
	"fortification": {"text": {"loc": "要塞：{0} 级", "args": ["province.core.fort_level"]}},
	"occupation": {"text": "details.occupation"},
	"siege": {"text": "details.siege"},
	"province_monthly_production": {"visible": "display.land", "tooltip_ref": TOOLTIPS.production,
		"text": {"loc": "月生产收入：{0}", "args": ["province.core.monthly_production"]}},
	"local_autonomy": {"aliases": ["local_autonomy_value"], "visible": "display.land",
		"text": "display.autonomy", "tooltip_ref": TOOLTIPS.autonomy},
	"fort_monthly_maintenance": {"visible": "display.land",
		"text": {"loc": "要塞月费：{0}", "args": ["details.fort_monthly_maintenance"]}},
	"coring_status": {"visible": "display.land", "text": "display.coring_status", "tooltip_ref": TOOLTIPS.coring},
	"coring_progress": {"visible": "display.coring", "range_value": "province.politics.coring_progress_permille"},
	"start_coring": {"aliases": ["add_core_button"], "visible": "display.show_start", "tooltip_ref": TOOLTIPS.coring},
	"cancel_coring": {"visible": "display.show_cancel", "tooltip_ref": TOOLTIPS.coring},
	"raise_autonomy": {"aliases": ["inc_autonomy_button"], "visible": "display.owned", "tooltip_ref": TOOLTIPS.autonomy},
	"lower_autonomy": {"aliases": ["dec_autonomy_button"], "visible": "display.owned", "tooltip_ref": TOOLTIPS.autonomy},
	"toggle_fort_mothball": {"aliases": ["fort_maintenance_checkbox"], "visible": "display.show_fort",
		"button_text": {"if_true": "province.core.fort_mothballed", "true": "启用要塞", "false": "停用要塞"}},
}
const ACTIONS := {
	"start_coring": {"aliases": ["add_core_button"], "trigger": "click", "command": "start_coring",
		"args": {"province_id": "@province.core.id"}, "disabled": {"not": "province.politics.can_core"}, "feedback_channel": "province"},
	"cancel_coring": {"trigger": "click", "command": "cancel_coring", "args": {"province_id": "@province.core.id"},
		"disabled": {"not": "display.controlled"}, "feedback_channel": "province"},
	"raise_autonomy": {"aliases": ["inc_autonomy_button"], "trigger": "click", "command": "change_autonomy",
		"args": {"province_id": "@province.core.id", "action": "raise"},
		"disabled": {"not": "province.politics.can_raise_autonomy"}, "feedback_channel": "province"},
	"lower_autonomy": {"aliases": ["dec_autonomy_button"], "trigger": "click", "command": "change_autonomy",
		"args": {"province_id": "@province.core.id", "action": "lower"},
		"disabled": {"not": "province.politics.can_lower_autonomy"}, "feedback_channel": "province"},
	"toggle_fort_mothball": {"aliases": ["fort_maintenance_checkbox"], "trigger": "click", "command": "set_fort_mothballed",
		"args": {"province_id": "@province.core.id", "mothballed": "@display.mothball_target"},
		"disabled": {"not": "display.can_toggle_fort"}, "feedback_channel": "province"},
}

var runtime: UiRuntime
var view: UiView
var _province_id := 0
var _context: UiDataContext
var _feedback_id: int


func setup(directory: String) -> void:
	if view != null:
		return
	runtime = UiRuntime.new()
	add_child(runtime)
	var bindings := BINDINGS
	if _open_original(directory):
		for name in ["buildings", "recruitment", "armies", "build_tax"]:
			if runtime.view.has_control(name):
				runtime.view.set_visible(name, false)
	else:
		_open_fallback()
		bindings = {}
		for name: String in BINDINGS:
			if runtime.view.has_control(name):
				bindings[name] = BINDINGS[name]
	view = runtime.view
	var progress := view.get_control("coring_progress") as Range
	if progress != null:
		progress.max_value = 1000
		progress.mouse_filter = Control.MOUSE_FILTER_IGNORE
		progress.focus_mode = Control.FOCUS_NONE
		if progress is Slider:
			progress.editable = false
	_context = GameSession.ui_root_context.create_child("province_view")
	runtime.attach_context(_context)
	for slice in ["province.core", "province.politics"]:
		_context.subscribe(slice, "province:%d" % _province_id)
		_context.watch(slice, _update_display)
	_context.subscribe("clock", "root")
	_context.watch("clock.player_tag", _update_display)
	_update_display(null)
	runtime.bind_sheet({"BINDINGS": bindings, "ACTIONS": ACTIONS}, _context, _dispatch)
	_feedback_id = GameSession.ui_feedback_bus.register_consumer("province", _show_error)


func _exit_tree() -> void:
	GameSession.ui_feedback_bus.unregister_consumer("province", _feedback_id)


func _open_original(directory: String) -> bool:
	if runtime.open(directory, "interface/province.gui", GameSession.assets):
		for name in ["provinceview", "province_window", "augustus_province"]:
			if runtime.view.has_control(name):
				runtime.show_window(name)
				return true
		runtime.diagnostics.missing_control("provinceview")
	return false


func show_info(province: Dictionary) -> void:
	var id: int = province.get("id", 0)
	if _context == null:
		_province_id = id
		return
	if _province_id != id:
		_province_id = id
		var scope := "province:%d" % id
		_context.rebind_entity("province.core", scope)
		_context.rebind_entity("province.politics", scope)
		if view.has_control("province_command_error"):
			view.set_text("province_command_error", "")
	# The transition panel supplies presentation fields absent from the bridge slices.
	_context.apply_patch("details", {
		"kind": province.get("kind"), "owner": province.get("owner_name", province.get("owner")),
		"controller": province.get("controller_name", province.get("controller")), "culture": province.get("culture"),
		"religion": province.get("religion"), "trade_good": province.get("trade_good"), "base_tax": province.get("base_tax"),
		"base_production": province.get("base_production"), "base_manpower": province.get("base_manpower"),
		"fort_monthly_maintenance": province.get("fort_monthly_maintenance"),
		"can_toggle_fort_mothball": province.get("can_toggle_fort_mothball", false),
		"occupation": _days_text(province, "occupation", "占领进度"), "siege": _days_text(province, "siege", "围城进度"),
	})
	_update_display(null)


func _update_display(_value: Variant) -> void:
	var core: Dictionary = _context.resolve("province.core", {})
	var politics: Dictionary = _context.resolve("province.politics", {})
	var player: Variant = _context.resolve("clock.player_tag")
	var selected: bool = core.get("id") == _province_id and _province_id != 0
	var land: bool = selected and core.get("development") != null
	var owned: bool = land and player != null and core.get("owner_tag") == player
	var controlled: bool = owned and core.get("controller_tag") == player
	var completes: Variant = politics.get("coring_completes_on")
	var coring: bool = land and completes != null
	var autonomy: Variant = core.get("local_autonomy_milli")
	_context.apply_patch("display", {
		"scope": "province:%d" % _province_id if selected else "",
		"land": land, "owned": owned, "controlled": controlled,
		"show_start": owned and not core.get("is_core", false) and not coring,
		"show_cancel": owned and coring, "coring": coring,
		"show_fort": owned and core.get("fort_level", 0) > 0,
		"can_toggle_fort": controlled and bool(_context.resolve("details.can_toggle_fort_mothball", false)),
		"mothball_target": not core.get("fort_mothballed", false),
		"autonomy": "自治度：—" if autonomy == null else "自治度：%s%%" % (float(autonomy) / 1000.0),
		"coring_status": "造核完成于 %s" % completes if coring else ("本国核心" if core.get("is_core", false) else "非核心"),
	})


func _dispatch(command: String, args: Dictionary) -> Dictionary:
	if view.has_control("province_command_error"):
		view.set_text("province_command_error", "")
	return GameSession.dispatch_command(command, args)


func _show_error(_code: String, message: String) -> void:
	if view.has_control("province_command_error"):
		view.set_text("province_command_error", message)
		return
	var dialog := AcceptDialog.new()
	dialog.dialog_text = message
	add_child(dialog)
	dialog.confirmed.connect(dialog.queue_free)
	dialog.canceled.connect(dialog.queue_free)
	dialog.popup_centered()


func _open_fallback() -> void:
	var panel := UiSpec.column("province_summary", {"gap": 4}, [
		UiSpec.text("province_monthly_production"), UiSpec.text("local_autonomy"),
		UiSpec.text("fort_monthly_maintenance"), UiSpec.text("coring_status"),
		UiSpec.progress_bar("coring_progress", {"max": 1000}),
		UiSpec.grid("province_actions", {"columns": 2, "h_gap": 6, "v_gap": 4}, [
			UiSpec.button("start_coring", {"text": "开始造核"}), UiSpec.button("cancel_coring", {"text": "取消造核"}),
			UiSpec.button("raise_autonomy", {"text": "提高自治度"}), UiSpec.button("lower_autonomy", {"text": "降低自治度"}),
			UiSpec.button("toggle_fort_mothball"),
		]), UiSpec.text("province_command_error"),
	])
	runtime.open_spec(UiSpec.document("m1.province", [panel]))
	var body := runtime.view.get_control("province_summary")
	body.set_anchors_and_offsets_preset(Control.PRESET_TOP_WIDE)
	body.minimum_size_changed.connect(_fit_fallback.bind(body))
	_fit_fallback(body)


func _fit_fallback(body: Control) -> void:
	custom_minimum_size.y = body.get_combined_minimum_size().y


static func _days_text(province: Dictionary, key: String, caption: String) -> String:
	var days: Variant = province.get(key + "_days")
	return "" if days == null else "%s：%s / %s 天" % [caption, days, province.get(key + "_total")]
