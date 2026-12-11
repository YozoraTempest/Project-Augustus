# SPDX-License-Identifier: GPL-3.0-only
class_name ProvinceViewBinder
extends Control

signal close_requested
signal province_requested(id: int)
signal owner_requested(tag: String)
signal shipyard_requested(id: int)
signal recruitment_requested(id: int)
signal area_highlight_changed(members: PackedInt64Array)

const ProvinceWindow := preload("res://scenes/game/binders/eu4_province_window.gd")
const Chronicle := preload("res://scenes/game/binders/province_chronicle.gd")
const ColonialWindow := preload("res://scenes/game/binders/eu4_colonial_window.gd")
const STOCK_DIALOG := preload("res://scenes/save/stock_dialog.gd")
var _original: ProvinceWindow
var _colonial: ColonialWindow
var _fallback_chronicle: Chronicle
var _showing_colony := false

const TOOLTIPS := {
	"production": {"id": "province.production", "scope_path": "display.scope"},
	"autonomy": {"id": "province.autonomy", "scope_path": "display.scope"},
	"coring": {"id": "province.coring", "scope_path": "display.scope"},
}
const BINDINGS := {
	"province_heading": {"text": "display.province_heading"},
	"province_title": {"text": "province.core.name"},
	"province_id": {"text": "display.province_id"},
	"owner": {"text": "display.owner"},
	"controller": {"text": "display.controller"},
	"terrain": {"aliases": ["terrain_type"], "text": "display.terrain"},
	"culture": {"text": "display.culture"},
	"religion": {"text": "display.religion"},
	"trade_good": {"text": "display.trade_good"},
	"development": {"text": "display.development"},
	"base_tax": {"text": "display.base_tax"},
	"base_production": {"text": "display.base_production"},
	"base_manpower": {"text": "display.base_manpower"},
	"province_monthly_tax": {"text": "display.province_monthly_tax"},
	"construction": {"text": "province.core.construction"},
	"fortification": {"text": "display.fortification"},
	"occupation": {"text": "details.occupation"},
	"siege": {"text": "details.siege"},
	"province_monthly_production": {"visible": "display.land", "tooltip_ref": TOOLTIPS.production,
		"text": "display.province_monthly_production"},
	"local_autonomy": {"aliases": ["local_autonomy_value"], "visible": "display.land",
		"text": "display.autonomy", "tooltip_ref": TOOLTIPS.autonomy},
	"fort_monthly_maintenance": {"visible": "display.land",
		"text": "display.fort_monthly_maintenance"},
	"coring_status": {"visible": "display.land", "text": "display.coring_status", "tooltip_ref": TOOLTIPS.coring},
	"coring_progress": {"visible": "display.coring", "range_value": "province.politics.coring_progress_permille"},
	"start_coring": {"aliases": ["add_core_button"], "visible": "display.show_start", "tooltip_ref": TOOLTIPS.coring},
	"cancel_coring": {"visible": "display.show_cancel", "tooltip_ref": TOOLTIPS.coring},
	"raise_autonomy": {"aliases": ["inc_autonomy_button"], "visible": "display.owned", "tooltip_ref": TOOLTIPS.autonomy},
	"lower_autonomy": {"aliases": ["dec_autonomy_button"], "visible": "display.owned", "tooltip_ref": TOOLTIPS.autonomy},
	"toggle_fort_mothball": {"aliases": ["fort_maintenance_checkbox"], "visible": "display.show_fort",
		"button_text": "display.fort_action"},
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
var _panel_open := false
var _clear_after_slide := false


func setup(directory: String, document: Dictionary = {}) -> void:
	if view != null:
		return
	runtime = UiRuntime.new()
	add_child(runtime)
	var bindings := BINDINGS
	var actions := ACTIONS
	_original = ProvinceWindow.new()
	if _original.open(directory, runtime, document):
		_original.connect_controls(close_requested.emit)
		var colonial := ColonialWindow.new()
		if colonial.open(directory, self, close_requested.emit):
			_colonial = colonial
		_original.province_requested.connect(province_requested.emit)
		_original.owner_requested.connect(owner_requested.emit)
		_original.shipyard_requested.connect(shipyard_requested.emit)
		_original.recruitment_requested.connect(recruitment_requested.emit)
		_original.construction_failed.connect(func(message: String) -> void: _show_error("", message))
		_original.claim_requested.connect(_claim_province)
		_original.area_highlight_changed.connect(area_highlight_changed.emit)
		visibility_changed.connect(func() -> void:
			if not is_visible_in_tree(): _original.close_state())
		_original.chronicle.visibility_changed.connect(_fit_original)
		bindings = {}
		actions = {}
		for name in ["start_coring", "raise_autonomy", "lower_autonomy", "toggle_fort_mothball", "cancel_coring"]:
			actions[name] = ACTIONS[name].duplicate(true)
			bindings[name] = BINDINGS[name].duplicate(true)
			if name == "toggle_fort_mothball":
				bindings[name].erase("button_text")
			elif name == "cancel_coring":
				bindings[name]["aliases"] = ["mutually_cancel"]
				actions[name]["aliases"] = ["mutually_cancel"]
		bindings["local_autonomy_value"] = {"text": "display.autonomy_number", "tooltip_ref": TOOLTIPS.autonomy}
		bindings["production_value"] = {"tooltip_ref": TOOLTIPS.production}
		resized.connect(_fit_original)
		get_viewport().size_changed.connect(_fit_original)
		AppSettings.gui_scale_changed.connect(_fit_original)
		_fit_original()
	elif _open_original(directory):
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
	var conversion := view.get_control_any(["religion_button", "conversion_button"]) as BaseButton
	if conversion != null:
		conversion.pressed.connect(_convert)
	var culture := view.get_control_any(["change_culture_button", "culture_conversion_button"]) as BaseButton
	if culture != null:
		culture.pressed.connect(_convert_culture)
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
	runtime.bind_sheet({"BINDINGS": bindings, "ACTIONS": actions}, _context, _dispatch)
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


func uses_eu4_window() -> bool:
	return _original != null and _original.mounted


func _fit_original() -> void:
	runtime.set_layout_resolution(get_viewport_rect().size)
	var panels: Array[Control] = []
	for name in _original.background_names() + PackedStringArray(["states_view_bg", "provinceview_building_bg", "great_projects_window_bg"]):
		panels.append(runtime.view.get_control(name))
	_original._buildings.fit_resolution(get_viewport_rect().size.y)
	panels.append(_original._buildings.picker_background())
	panels.append(_original.chronicle.background())
	_fit_from_art(runtime, panels)
	if _colonial != null:
		_fit_from_art(_colonial.ui, [_colonial.view.get_control("background")])


func _fit_from_art(ui: UiRuntime, panels: Array[Control]) -> void:
	var resolution := get_viewport_rect().size
	ui.set_layout_resolution(resolution)
	var frame := ui.focus
	var unscaled := frame.get_global_transform().affine_inverse()
	var origin := Vector2(frame.offset_left, frame.offset_top) - UiRuntime.WINDOW_MOTION.current_offset(frame)
	var extent := Vector2.ONE
	# 这些页以视口左下为基点。让底图所占空间决定最小适配尺寸。
	for panel in panels:
		if panel == null:
			continue
		var rect: Rect2 = (unscaled * panel.get_global_transform()) * Rect2(Vector2.ZERO, panel.size)
		extent = extent.max(Vector2(origin.x + rect.end.x, -origin.y - rect.position.y))
	ui.fit_window(size, minf(AppSettings.gui_scale, minf(size.x / extent.x, size.y / extent.y)), resolution)


func close_building_picker() -> bool:
	return _panel_open and uses_eu4_window() and not _showing_colony and _original.close_building_picker()


func _active_window() -> Control:
	return _colonial.ui.focus if _showing_colony else runtime.focus


func set_panel_open(opened: bool) -> void:
	if _panel_open == opened: return
	_panel_open = opened
	if not uses_eu4_window():
		if not opened and _fallback_chronicle != null:
			_fallback_chronicle.close()
		visible = opened
		return
	var window := _active_window()
	mouse_behavior_recursive = Control.MOUSE_BEHAVIOR_INHERITED if opened else Control.MOUSE_BEHAVIOR_DISABLED
	if opened:
		_clear_after_slide = false
		_original.close_state()
		_original.close_building_picker()
		if not visible: window.hide()
		show()
	else:
		if _showing_colony: _colonial.dismiss_tooltip()
		else: _original.begin_slide_out()
	UiRuntime.set_window_shown(window, opened, window, _finish_slide)


func _finish_slide() -> void:
	if _panel_open: return
	hide()
	if _clear_after_slide: show_info({})


func _unhandled_key_input(event: InputEvent) -> void:
	if not _panel_open or not uses_eu4_window() or _showing_colony or not event is InputEventKey: return
	if not event.pressed or event.echo or event.is_command_or_control_pressed() or event.shift_pressed or event.alt_pressed or event.meta_pressed: return
	var focus := get_viewport().gui_get_focus_owner()
	if focus is LineEdit or focus is TextEdit: return
	if _original.press_shortcut(event.keycode):
		get_viewport().set_input_as_handled()


func show_info(province: Dictionary, military_level: Variant = null, reset := false) -> void:
	var id: int = province.get("id", 0)
	# 离场时保留正在滑出的页；地图选择已经由调用者即时清掉。
	_clear_after_slide = id == 0 and not _panel_open and visible and uses_eu4_window()
	if _clear_after_slide: return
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
	if view.has_control("fallback_shipyard"):
		view.set_visible("fallback_shipyard", province.get("port", false) and province.get("owner") == GameSession.get_player_country())
	if _fallback_chronicle != null:
		var show_history: bool = province.get("kind") == "land"
		view.set_visible("fallback_history", show_history)
		if show_history:
			_fallback_chronicle.present(id)
		else:
			_fallback_chronicle.close()
	# The transition panel supplies presentation fields absent from the bridge slices.
	_context.apply_patch("details", {
		"kind": province.get("kind"), "owner": province.get("owner_name", province.get("owner")),
		"controller": province.get("controller_name", province.get("controller")), "culture": province.get("culture"),
		"religion": province.get("religion"), "trade_good": province.get("trade_good"), "base_tax": province.get("base_tax"),
		"base_production": province.get("base_production"), "base_manpower": province.get("base_manpower"),
		"fort_monthly_maintenance": province.get("fort_monthly_maintenance"),
		"can_toggle_fort_mothball": province.get("can_toggle_fort_mothball", false),
		"occupation": _days_text(province, "occupation", "OCCUPATION_OF"), "siege": _days_text(province, "siege", "SIEGES"),
	})
	_update_display(null)
	if uses_eu4_window():
		var colony: Dictionary = province.get("colony", {})
		var show_colony: bool = _colonial != null and province.get("kind") == "land" and not colony.is_empty()
		if show_colony != _showing_colony:
			if show_colony: _original.clear_selection()
			else: _colonial.dismiss_tooltip()
			UiRuntime.WINDOW_MOTION.set_immediate(_active_window(), false)
			_showing_colony = show_colony
			_active_window().visible = _panel_open
		if show_colony: _colonial.present(province, colony)
		elif id > 0:
			_original.present(province, military_level, reset)
			_update_display(null)
		else: _original.clear_selection()


func refresh_related(commits: Array[Dictionary], date_stamp: int, player: String, reset: bool) -> void:
	if _panel_open and _province_id > 0 and uses_eu4_window() and not _showing_colony:
		_original.refresh_related(commits, date_stamp, player, reset)


func _claim_province(id: int, tag: String) -> void:
	var result := await _dispatch("fabricate_claim", {"province_id": id, "target": tag})
	if not result.ok: _show_error(str(result.code), str(result.message))


func _update_display(_value: Variant) -> void:
	var core: Dictionary = _context.resolve("province.core", {})
	var politics: Dictionary = _context.resolve("province.politics", {})
	var player: Variant = _context.resolve("clock.player_tag")
	var selected: bool = core.get("id") == _province_id and _province_id != 0
	var land: bool = selected and core.get("development") != null
	var owned: bool = land and player != null and core.get("owner_tag") == player
	var controlled: bool = owned and core.get("controller_tag") == player
	var completes: Variant = politics.get("coring_completes_on")
	if uses_eu4_window() and not _showing_colony and _original.province_id() == _province_id:
		_original.show_coring(completes, politics.get("coring_progress_permille"))
	_show_conversion(politics if selected else {}, owned, completes == null)
	_show_culture_conversion(politics if selected else {}, owned, completes == null)
	var coring: bool = land and completes != null
	var autonomy: Variant = core.get("local_autonomy_milli")
	_context.apply_patch("display", {
		"scope": "province:%d" % _province_id if selected else "",
		"province_heading": _loc("LEDGER_PROVINCE"),
		"province_id": "#%d" % _province_id,
		"owner": _caption("LEDGER_OWNER", _context.resolve("details.owner")),
		"controller": _loc("CONTROLLED_BY") + str(_context.resolve("details.controller")),
		"terrain": _caption("terrain", _context.resolve("details.kind")),
		"culture": _caption("CULTURE", _context.resolve("details.culture")),
		"religion": _caption("RELIGION", _context.resolve("details.religion")),
		"trade_good": _caption("LEDGER_TRADE_GOOD", _context.resolve("details.trade_good")),
		"development": _caption("DEVELOPMENT_TEXT", core.get("development")),
		"base_tax": _caption("BASE_TAX", _context.resolve("details.base_tax")),
		"base_production": _caption("BASE_PRODUCTION", _context.resolve("details.base_production")),
		"base_manpower": _caption("BASE_MANPOWER", _context.resolve("details.base_manpower")),
		"province_monthly_tax": _caption("LEDGER_TAX", core.get("monthly_tax")),
		"fortification": _caption("FORT_LEVEL", core.get("fort_level")),
		"province_monthly_production": _caption("LEDGER_PRODUCTION", core.get("monthly_production")),
		"fort_monthly_maintenance": _caption("FORT_MAINTENANCE_MODIFIER", _context.resolve("details.fort_monthly_maintenance")),
		"fort_action": _loc("FORT_MAINTENANCE_MODIFIER") + " " + ("+" if core.get("fort_mothballed", false) else "−"),
		"land": land, "owned": owned, "controlled": controlled,
		"show_start": owned and not core.get("is_core", false) and not coring,
		"show_cancel": owned and coring, "coring": coring,
		"show_fort": owned and core.get("fort_level", 0) > 0,
		"can_toggle_fort": controlled and bool(_context.resolve("details.can_toggle_fort_mothball", false)),
		"mothball_target": not core.get("fort_mothballed", false),
		"autonomy_number": "—" if autonomy == null else "§Y%.1f%%§!" % (float(autonomy) / 1000.0),
		"autonomy": _caption("local_autonomy", "—" if autonomy == null else "%s%%" % (float(autonomy) / 1000.0)),
		"coring_status": _loc("FINISHED_ON").replace("$DATE$", str(completes)) if coring else (_loc("NOMC_ALREADYCORE") if core.get("is_core", false) else _loc("non_core")),
	})


func _show_conversion(politics: Dictionary, owned: bool, free_progress: bool) -> void:
	var active: bool = politics.get("conversion_progress") != null
	var status := ""
	if politics.get("tolerance") != null:
		status = "%s: %+d" % [GameText.label("TOLERANCE"), int(politics.tolerance)]
	if politics.get("conversion_target") != null:
		var faith := _loc(str(politics.conversion_target))
		var progress := GameText.label("CONFIRMMISSIONTITLE")
		if active:
			progress = GameText.label("MISSIONARY_PROGRESS").replace("$VAL|Y1%$", "%.1f%%" % (float(politics.conversion_progress) / 10.0))
		if politics.get("conversion_paused", false):
			progress += " · " + tr("AUG_CONVERSION_PAUSED")
		var duration := GameText.label("DURATION_DAYS").replace("$NUM$", str(politics.conversion_days))
		var cost := "%s: %.3f" % [GameText.label("HEADER_COST"), float(politics.conversion_price)]
		status += "\n%s · %s · %s · %s" % [progress, faith, duration, cost]
		if politics.get("can_cancel_conversion", false):
			status += "\n" + tr("AUG_RECALL_REFUND")
	elif owned and politics.get("conversion_error") != null:
		status += "\n" + str(politics.conversion_error)
	var button := view.get_control_any(["religion_button", "conversion_button"]) as BaseButton
	if button != null:
		button.disabled = not (politics.get("can_start_conversion", false) or politics.get("can_cancel_conversion", false))
		button.mouse_filter = Control.MOUSE_FILTER_STOP
		button.tooltip_text = status
		if view.has_control("conversion_button"):
			button.visible = owned
			button.text = GameText.label("CANCEL_MISSIONARY" if active else "CONFIRMMISSIONTITLE")
	if view.has_control("conversion_status"):
		view.set_text("conversion_status", status.strip_edges())
	if uses_eu4_window() and free_progress and active and _original.province_id() == _province_id:
		_original.show_conversion_progress(float(politics.conversion_progress), status)


func _show_culture_conversion(politics: Dictionary, owned: bool, free_progress: bool) -> void:
	var button := view.get_control_any(["change_culture_button", "culture_conversion_button"]) as BaseButton
	if button == null:
		return
	var active: bool = politics.get("culture_conversion_progress") != null
	var cancel: bool = politics.get("can_cancel_culture_conversion", false)
	button.disabled = not (cancel or politics.get("can_start_culture_conversion", false))
	button.mouse_filter = Control.MOUSE_FILTER_STOP
	var lines: PackedStringArray = []
	if politics.get("culture_status") != null:
		lines.append("%s · %s: %+.0f%%" % [politics.culture_status, GameText.label("LOCAL_TAX_MODIFIER"), float(politics.culture_tax_permille) / 10.0])
	if politics.get("culture_conversion_target") != null:
		var duration := GameText.label("DURATION_DAYS").replace("$NUM$", str(politics.culture_conversion_days))
		lines.append("%s · %d %s · %s" % [_loc(str(politics.culture_conversion_target)), politics.culture_conversion_cost, GameText.label("DIP_POWER"), duration])
		if active:
			lines.append("%.1f%%" % (float(politics.culture_conversion_progress) / 10.0))
		if politics.get("culture_conversion_paused", false):
			lines.append(tr("AUG_CONVERSION_PAUSED"))
		if cancel:
			lines.append(tr("AUG_CULTURE_REFUND"))
	elif politics.get("culture_conversion_error") != null:
		lines.append(str(politics.culture_conversion_error))
	button.tooltip_text = "\n".join(lines)
	if view.has_control("culture_conversion_button"):
		button.visible = owned
		button.text = GameText.label("CANCEL_CULTURE_CONVERT" if active else "CHANGE_CULTURE")
	if uses_eu4_window() and free_progress and active and politics.get("conversion_progress") == null and _original.province_id() == _province_id:
		_original.show_conversion_progress(float(politics.culture_conversion_progress), button.tooltip_text)


func _convert_culture() -> void:
	var cancel: bool = _context.resolve("province.politics.can_cancel_culture_conversion", false)
	await _dispatch("cancel_culture_conversion" if cancel else "start_culture_conversion", {"province_id": _province_id})


func _convert() -> void:
	var cancel: bool = _context.resolve("province.politics.can_cancel_conversion", false)
	await _dispatch("cancel_conversion" if cancel else "start_conversion", {"province_id": _province_id})


func _dispatch(command: String, args: Dictionary) -> Dictionary:
	if view.has_control("province_command_error"):
		view.set_text("province_command_error", "")
	return await GameSession.dispatch_command(command, args)


func _show_error(_code: String, message: String) -> void:
	if view.has_control("province_command_error"):
		view.set_text("province_command_error", message)
		return
	if STOCK_DIALOG.open(self, _loc("LEDGER_PROVINCE"), message) != null:
		return
	var dialog := AcceptDialog.new()
	dialog.ok_button_text = _loc("OK")
	var content := RichTextLabel.new()
	content.custom_minimum_size.x = 320
	content.fit_content = true
	content.scroll_active = false
	dialog.add_child(content)
	UiRichText.set_source(content, message, GameSession.ui_font_cache)
	add_child(dialog)
	dialog.confirmed.connect(dialog.queue_free)
	dialog.canceled.connect(dialog.queue_free)
	dialog.popup_centered()


func _open_fallback() -> void:
	var panel := UiSpec.column("province_summary", {"gap": 4}, [
		UiSpec.text("province_monthly_production"), UiSpec.text("local_autonomy"),
		UiSpec.text("fort_monthly_maintenance"), UiSpec.text("coring_status"),
		UiSpec.progress_bar("coring_progress", {"max": 1000}),
		UiSpec.text("conversion_status"), UiSpec.button("conversion_button"), UiSpec.button("culture_conversion_button"),
		UiSpec.grid("province_actions", {"columns": 2, "h_gap": 6, "v_gap": 4}, [
			UiSpec.button("start_coring", {"text": _loc("CV_BUILD_CORE")}), UiSpec.button("cancel_coring", {"text": _loc("CANCEL_CORE_PROGRESS")}),
			UiSpec.button("raise_autonomy", {"text": _loc("can_increase_autonomy")}), UiSpec.button("lower_autonomy", {"text": _loc("can_decrease_autonomy")}),
			UiSpec.button("toggle_fort_mothball"),
		]), UiSpec.button("fallback_shipyard", {"text": GameText.label("PW_BUILDSHIPS")}),
		UiSpec.button("fallback_history", {"text": Chronicle.caption()}), UiSpec.text("province_command_error"),
	])
	runtime.open_spec(UiSpec.document("m1.province", [panel]))
	_fallback_chronicle = Chronicle.new()
	_fallback_chronicle.setup(runtime, false)
	runtime.view.bind_button("fallback_history", func() -> void: _fallback_chronicle.open(_province_id))
	runtime.view.set_visible("fallback_history", false)
	runtime.view.bind_button("fallback_shipyard", func() -> void: shipyard_requested.emit(_province_id))
	runtime.view.set_visible("fallback_shipyard", false)
	var body := runtime.view.get_control("province_summary")
	body.set_anchors_and_offsets_preset(Control.PRESET_TOP_WIDE)
	body.minimum_size_changed.connect(_fit_fallback.bind(body))
	_fit_fallback(body)


func _fit_fallback(body: Control) -> void:
	custom_minimum_size.y = body.get_combined_minimum_size().y


static func _days_text(province: Dictionary, key: String, caption: String) -> String:
	var days: Variant = province.get(key + "_days")
	return "" if days == null else "%s: %s" % [_loc(caption), _loc("DURATION_DAYS").replace("$NUM$", "%s / %s" % [days, province.get(key + "_total")])]


static func _caption(key: String, value: Variant) -> String:
	return "%s: %s" % [_loc(key), "—" if value == null else str(value)]


static func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)
