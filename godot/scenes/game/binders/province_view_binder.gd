# SPDX-License-Identifier: GPL-3.0-only
class_name ProvinceViewBinder
extends Control

signal close_requested
signal province_requested(id: int)
signal owner_requested(tag: String)
signal shipyard_requested(id: int)
signal recruitment_requested(id: int)
signal area_highlight_changed(members: PackedInt64Array)

const UiValue := preload("res://ui/runtime/ui_value.gd")
const HudChanges := preload("res://scenes/game/hud_changes.gd")
const Revolution := preload("res://scenes/game/binders/eu4_revolution.gd")
var _fallback_revolution: Revolution
var _capital_actions := preload("res://scenes/game/binders/capital_actions.gd").new()
const DOMAINS := AugustusSession.DIRTY_REVOLUTION | AugustusSession.DIRTY_TRADE_COMPANIES | HudChanges.ECONOMY | HudChanges.COUNTRY | HudChanges.POLITICS | HudChanges.ARMIES | AugustusSession.DIRTY_COLONIES \
	| AugustusSession.DIRTY_PARLIAMENT | AugustusSession.DIRTY_GOVERNMENT | AugustusSession.DIRTY_ESTATES
const ProvinceWindow := preload("res://scenes/game/binders/eu4_province_window.gd")
const Missionary := preload("res://scenes/game/binders/province_missionary.gd")
var _missionary_dialog: Window
var _missionary_quote := {}
const Commerce := preload("res://scenes/game/binders/commerce_window.gd")
var _claim_dialog: Commerce
const Chronicle := preload("res://scenes/game/binders/province_chronicle.gd")
const ColonialWindow := preload("res://scenes/game/binders/eu4_colonial_window.gd")
var _directory := ""
var _admin := preload("res://scenes/game/binders/administration_actions.gd").new()
var _original: ProvinceWindow
var _colonial: ColonialWindow
var _fallback_chronicle: Chronicle
var _showing_colony := false

var runtime: UiRuntime
var view: UiView
var _province_id := 0
var _province: Dictionary = {}
var _panel_open := false
var _clear_after_slide := false


func watch_selection(host: Control, matches: Callable, refresh: Callable) -> int:
	return runtime.watch_refresh(self, host, matches, refresh, 0, false)


func is_panel_open() -> bool:
	return _panel_open and is_visible_in_tree()


func setup(directory: String, document: Dictionary = {}) -> void:
	if view != null:
		return
	_directory = directory
	runtime = UiRuntime.new()
	add_child(runtime)
	_original = ProvinceWindow.new()
	if _original.open(directory, runtime, document):
		_original.connect_controls(close_requested.emit, _province_action)
		runtime.register_dynamic_overlay(runtime.find_named("province_window"), "province_window", _province_scope)
		var colonial := ColonialWindow.new()
		if colonial.open(directory, self, close_requested.emit, _province_action):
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
	view = runtime.view
	if not uses_eu4_window() and view.has_control("claim_province_button"):
		view.bind_button("claim_province_button", func() -> void: _claim_province(_province_id, str(_province.get("owner", ""))))
	view.note_read_source("get_province_info", ["province_title", "local_autonomy_value", "production_value", "start_coring", "add_core_button"])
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
	visibility_changed.connect(_admin.dismiss)
	var cancel_slots: Array[String] = ["mutually_cancel" if uses_eu4_window() else "cancel_coring"]
	view.bind_button_any(cancel_slots, _cancel_progress)
	if uses_eu4_window():
		view.bind_button("mutually_progress_icon", _recall)
	visibility_changed.connect(_dismiss_missionary)
	view.bind_button_any(["raise_autonomy", "inc_autonomy_button"], _province_action.bind("change_autonomy", {"action": "raise"}))
	view.bind_button_any(["lower_autonomy", "dec_autonomy_button"], _province_action.bind("change_autonomy", {"action": "lower"}))
	view.bind_button_any(["toggle_fort_mothball", "fort_maintenance_checkbox"], _toggle_fort)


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
	for name in _original.background_names() + PackedStringArray(["states_view_bg", "great_projects_window_bg"]):
		panels.append(runtime.view.get_control(name))
	panels.append(runtime.view.get_control_in(runtime.view.get_control("general_buildings_window"), "provinceview_building_bg"))
	if _original.institutions != null: panels.append(_original.institutions.background)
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
	if not opened: _dismiss_missionary()
	if not opened and is_instance_valid(_claim_dialog):
		_claim_dialog.dismiss()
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


func _province_scope() -> Dictionary:
	var owner_tag: String = _province.get("owner") if _province.get("owner") is String else ""
	return {"country": GameSession.get_player_country() if owner_tag.is_empty() else owner_tag, "province": _province_id}

func show_info(province: Dictionary, military_level: Variant = null, reset := false) -> void:
	var id: int = province.get("id", 0)
	# 离场时保留正在滑出的页；地图选择已经由调用者即时清掉。
	_clear_after_slide = id == 0 and not _panel_open and visible and uses_eu4_window()
	if _clear_after_slide:
		_province_id = 0
		return
	if view == null:
		return
	if _province_id != id and view.has_control("province_command_error"):
		view.set_text("province_command_error", "")
	var changed := _province_id != id
	if changed or reset: _dismiss_missionary()
	if is_instance_valid(_claim_dialog) and (changed or reset or _province.get("owner") != province.get("owner")):
		_claim_dialog.dismiss()
	_province_id = id
	_province = province
	if changed:
		_admin.dismiss()
		runtime.refresh_dynamic_overlay("province_window")
	if _fallback_revolution != null:
		if changed or reset: _capital_actions.dismiss()
		_capital_actions.present(self, view, province, _refresh_administration, id <= 0, true)
		var level: int = int(province.get("center_level", 0))
		var markers: PackedStringArray = []
		if province.get("have_trade_port", false): markers.append(GameText.label("TRADEMAP_MAINPORT_TITLE"))
		if level > 0: markers.append("%s · %d" % [GameText.label("center_of_trade"), level])
		view.set_text("trade_sites", "  ".join(markers))
		view.set_visible("trade_sites", not markers.is_empty())
		_fallback_revolution.present_province(GameSession.session.get_province_revolution(id) if id > 0 else {})
	if view.has_control("fallback_shipyard"):
		view.set_visible("fallback_shipyard", province.get("port", false) and province.get("owner") == GameSession.get_player_country())
	if _fallback_chronicle != null:
		var show_history: bool = province.get("kind") == "land"
		view.set_visible("fallback_history", show_history)
		if show_history:
			_fallback_chronicle.present(id)
		else:
			_fallback_chronicle.close()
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
		else: _original.clear_selection()

	_update_display(province)

func refresh_related(commits: Array[Dictionary], date_stamp: int, player: String, reset: bool) -> void:
	if _panel_open and _province_id > 0 and uses_eu4_window() and not _showing_colony:
		_original.refresh_related(commits, date_stamp, player, reset)


func _claim_province(id: int, tag: String) -> void:
	if not _panel_open or id != _province_id or tag != _province.get("owner") or GameSession.is_observer():
		return
	if is_instance_valid(_claim_dialog):
		_claim_dialog.dismiss()
	_claim_dialog = Commerce.new()
	_claim_dialog.open_for(self, _directory, {"kind": "covert_quote", "target": tag, "action": "FabricateClaim",
		"selection": {"Province": {"province": id, "beneficiary": GameSession.get_player_country()}}})


func _update_display(p: Dictionary) -> void:
	var selected := _province_id > 0
	var land: bool = selected and p.get("kind") == "land"
	var owned: bool = land and p.get("owner") == GameSession.get_player_country()
	if view.has_control("claim_province_button"):
		var foreign: bool = land and not owned and p.get("owner") is String and not str(p.owner).is_empty()
		var enabled: bool = p.get("can_claim", false) and not GameSession.is_observer()
		_button_state(["claim_province_button"], foreign, enabled)
		var hint := GameText.label("FABRICATECLAIMTITLE")
		if enabled and p.has("claim_cost_milli") and p.has("claim_balance_milli"):
			hint += "\n%.2f → %.2f" % [float(p.claim_balance_milli) / 1000.0, float(p.claim_balance_milli - p.claim_cost_milli) / 1000.0]
		elif foreign and not enabled:
			hint += "\n" + GameText.label(str(p.get("claim_reason", "AUG_ORDER_UNAVAILABLE")))
			if p.get("claim_reason") == "BUILDSPYNETWORKTITLE" and p.has("claim_balance_milli"):
				hint += " (%.2f)" % (float(p.claim_balance_milli) / 1000.0)
		view.set_tooltip("claim_province_button", hint)
	var controlled: bool = owned and p.get("controller") == p.get("owner")
	var completes: Variant = p.get("coring_completes_on")
	var coring := land and completes != null
	var autonomy: Variant = p.get("local_autonomy_milli")
	var autonomy_text := "—" if autonomy == null else "%.1f%%" % (float(autonomy) / 1000.0)
	var scope := {"province_id": _province_id}
	var start_slots: Array[String] = ["start_coring", "add_core_button"]
	var cancel_slots: Array[String] = ["mutually_cancel" if uses_eu4_window() else "cancel_coring"]
	var raise_slots: Array[String] = ["raise_autonomy", "inc_autonomy_button"]
	var lower_slots: Array[String] = ["lower_autonomy", "dec_autonomy_button"]
	var fort_slots: Array[String] = ["toggle_fort_mothball", "fort_maintenance_checkbox"]
	_present_administration(start_slots, owned, coring)
	_button_state(cancel_slots, owned and coring, controlled, "province.coring" if coring else "", scope)
	if not coring and uses_eu4_window():
		view.set_tooltip_ref("mutually_cancel", "")
	_show_conversion(p, owned, not coring)
	_show_culture_conversion(p, owned, not coring)
	_button_state(raise_slots, owned, p.get("can_raise_autonomy", false), "province.autonomy", scope)
	_button_state(lower_slots, owned, p.get("can_lower_autonomy", false), "province.autonomy", scope)
	_button_state(fort_slots, owned and int(p.get("fort_level", 0)) > 0, controlled and p.get("can_toggle_fort_mothball", false))
	if uses_eu4_window():
		view.set_text("local_autonomy_value", UiValue.highlight(autonomy_text))
		view.set_tooltip_ref("unrest_value", "province.unrest", scope)
		view.set_tooltip_ref("local_autonomy_value", "province.autonomy", scope)
		view.set_tooltip_ref("production_value", "province.production", scope)
		return
	view.set_button_text_any(fort_slots, _loc("FORT_MAINTENANCE_MODIFIER") + " " + ("+" if p.get("fort_mothballed", false) else "−"))
	var labels := {
		"province_heading": _loc("LEDGER_PROVINCE"), "province_title": str(p.get("name", "")),
		"province_id": "#%d" % _province_id, "owner": _caption("LEDGER_OWNER", p.get("owner_name")),
		"controller": _loc("CONTROLLED_BY") + str(p.get("controller_name")),
		"terrain": _caption("terrain", p.get("kind")), "culture": _caption("CULTURE", p.get("culture")),
		"religion": _caption("RELIGION", p.get("religion")), "trade_good": _caption("LEDGER_TRADE_GOOD", p.get("trade_good")),
		"development": _caption("DEVELOPMENT_TEXT", p.get("development")), "base_tax": _caption("BASE_TAX", p.get("base_tax")),
		"base_production": _caption("BASE_PRODUCTION", p.get("base_production")), "base_manpower": _caption("BASE_MANPOWER", p.get("base_manpower")),
		"province_monthly_tax": _caption("LEDGER_TAX", p.get("monthly_tax")), "fortification": _caption("FORT_LEVEL", p.get("fort_level")),
		"construction": str(p.get("construction", "")), "occupation": _days_text(p, "occupation", "OCCUPATION_OF"),
		"siege": _days_text(p, "siege", "SIEGES"), "province_monthly_production": _caption("LEDGER_PRODUCTION", p.get("monthly_production")),
		"fort_monthly_maintenance": _caption("FORT_MAINTENANCE_MODIFIER", p.get("fort_monthly_maintenance")),
		"local_autonomy": _caption("local_autonomy", autonomy_text),
		"coring_status": _loc("FINISHED_ON").replace("$DATE$", str(completes)) if coring else (_loc("NOMC_ALREADYCORE") if p.get("is_core", false) else _loc("non_core")),
	}
	for name: String in labels:
		var slots: Array[String] = [name]
		if name == "terrain": slots.append("terrain_type")
		if name == "local_autonomy": slots.append("local_autonomy_value")
		if view.get_control_any(slots) != null:
			view.set_text_any(slots, labels[name])
	for name: String in ["province_monthly_production", "local_autonomy", "fort_monthly_maintenance", "coring_status"]:
		if view.has_control(name):
			view.set_visible(name, land)
	for name: String in {"province_monthly_production": "province.production", "local_autonomy": "province.autonomy", "coring_status": "province.coring"}:
		if view.has_control(name):
			var tooltip_ids := {"province_monthly_production": "province.production", "local_autonomy": "province.autonomy", "coring_status": "province.coring"}
			view.set_tooltip_ref(name, tooltip_ids[name], scope)
	if view.has_control("coring_progress"):
		view.set_visible("coring_progress", coring)
		if coring:
			view.set_range_value("coring_progress", float(p.coring_progress_permille))


func _button_state(slots: Array[String], shown: bool, enabled: bool, tooltip_id := "", scope := {}) -> void:
	if view.get_control_any(slots) == null:
		return
	view.set_visible_any(slots, shown)
	view.set_disabled_any(slots, not enabled)
	if not tooltip_id.is_empty():
		view.alias_control(slots[0], slots)
		view.set_tooltip_ref(slots[0], tooltip_id, scope)


func _toggle_fort() -> void:
	await _province_action("set_fort_mothballed", {"mothballed": not _province.get("fort_mothballed", false)})


func _province_action(command: String, args: Dictionary) -> void:
	if _province_id <= 0 or not _panel_open:
		return
	var id := _province_id
	var epoch: int = GameSession.session.get_ui_read_version().epoch
	args = args.duplicate()
	var province_arg := "province" if command in ["change_trade_center", "upgrade_great_project"] else "province_id"
	args[province_arg] = id
	var result := await _dispatch(command, args)
	if id == _province_id and epoch == int(GameSession.session.get_ui_read_version().epoch) and not result.get("ok", false):
		_show_error(str(result.get("code", "")), str(result.get("message", "")))


func _show_conversion(politics: Dictionary, owned: bool, free_progress: bool) -> void:
	var quote: Dictionary = GameSession.session.get_province_missionary(_province_id) if politics.get("kind") == "land" and not GameSession.is_observer() else {}
	if _missionary_quote != quote:
		_dismiss_missionary()
		_missionary_quote = quote
	var active: bool = quote.get("active", false)
	var enabled: bool = quote.get("enabled", false)
	var button := view.get_control_any(["religion_button", "conversion_button"]) as BaseButton
	if button == null: return
	var status := ""
	var details := ""
	if politics.get("tolerance") != null:
		status = "%s: %s" % [GameText.label("TOLERANCE"), politics.tolerance]
	if active:
		status = Missionary.active_tip(quote, str(button.get_meta("eu4_shortcut", "")))
		details = Missionary.details(quote)
	elif enabled:
		status = _loc("CV_SEND_MISSIONARY").replace("$PROVINCE$", str(politics.name))
		details = Missionary.description(quote, str(politics.name))
	elif owned or not quote.is_empty():
		status += "\n" + str(quote.get("error", politics.get("conversion_error", "")))
	button.disabled = not enabled
	button.mouse_filter = Control.MOUSE_FILTER_STOP
	GameSession.ui_tooltip_manager.set_text_tooltip(button, status.strip_edges(), details)
	if view.has_control("conversion_button"):
		button.visible = owned or not quote.is_empty()
		button.text = GameText.label("CANCEL_MISSIONARY" if active else "CONFIRMMISSIONTITLE")
	if view.has_control("conversion_status"):
		view.set_text("conversion_status", status.strip_edges())
	if uses_eu4_window() and free_progress and active and _original.province_id() == _province_id:
		_original.show_conversion_progress(float(quote.progress), status, details, true, enabled)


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
	var cancel: bool = _province.get("can_cancel_culture_conversion", false)
	await _province_action("cancel_culture_conversion" if cancel else "start_culture_conversion", {})


func _convert() -> void:
	if not _panel_open or not _missionary_quote.get("enabled", false): return
	if _missionary_quote.active:
		_recall()
		return
	if is_instance_valid(_missionary_dialog) and _missionary_dialog.visible: return
	var body := Missionary.description(_missionary_quote, str(_province.name))
	_missionary_dialog = Missionary.confirm(self, body, _send_missionary.bind(_province_id, _missionary_quote))


func _dismiss_missionary() -> void:
	if is_instance_valid(_missionary_dialog): _missionary_dialog.hide()


func _send_missionary(id: int, quote: Dictionary) -> void:
	if id == _province_id and is_panel_open() and GameSession.session.get_province_missionary(id) == quote:
		await _province_action("start_conversion", {})


func _cancel_progress() -> void:
	if _province.get("coring_completes_on") != null:
		await _province_action("cancel_coring", {})
	else:
		_recall()


func _recall() -> void:
	if _missionary_quote.get("active", false) and _missionary_quote.enabled:
		await _province_action("cancel_conversion", {})


func _dispatch(command: String, args: Dictionary) -> Dictionary:
	if view.has_control("province_command_error"):
		view.set_text("province_command_error", "")
	return await GameSession.dispatch_command(command, args)


func _show_error(_code: String, message: String) -> void:
	if view.has_control("province_command_error"):
		view.set_text("province_command_error", message)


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
			UiSpec.button("claim_province_button", {"text": GameText.label("FABRICATECLAIMTITLE")}),
			UiSpec.button("trade_company_button", {"text": tr("AUG_ADMIN_ADD_TRADE_COMPANY_PROVINCE")}),
			UiSpec.button("set_area_status", {"text": tr("AUG_ADMIN_SET_AREA_STATUS")}),
			UiSpec.button("core_all", {"text": tr("AUG_ADMIN_CORE_ALL")}),
		]), UiSpec.text("administration_summary"),
		UiSpec.text("trade_sites"), UiSpec.button("move_capital"), UiSpec.button("move_trade_port"), UiSpec.button("center_of_trade_button"),
		Revolution.province_fallback(),
		UiSpec.button("fallback_shipyard", {"text": GameText.label("PW_BUILDSHIPS")}),
		UiSpec.button("fallback_history", {"text": Chronicle.caption()}), UiSpec.text("province_command_error"),
	])
	runtime.open_spec(UiSpec.document("m1.province", [panel]))
	visibility_changed.connect(_capital_actions.dismiss)
	_fallback_revolution = Revolution.new()
	add_child(_fallback_revolution)
	_fallback_revolution.setup_province(runtime.view)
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


func _refresh_administration() -> void:
	_update_display(_province)

func _present_administration(slots: Array[String], owned: bool, coring: bool) -> void:
	var data: Dictionary = GameSession.session.get_administration(_province_id, "") if owned and GameSession.is_started() else {}
	var rows: Array = data.get("provinces", [])
	var row: Dictionary = rows.front() if not rows.is_empty() else {}
	var upgrade: bool = row.get("grade") == "territorial" and row.get("state", false)
	var start := view.get_control_any(slots) as BaseButton
	if start != null:
		start.visible = owned and not coring and (upgrade or not _province.get("is_core", false))
		_admin.bind(self, start, data, ["core_all", "upgrade_core"], _refresh_administration)
		if not uses_eu4_window():
			view.set_button_text_any(slots, tr("AUG_ADMIN_UPGRADE_CORE") if upgrade else _loc("CV_BUILD_CORE"))
	if not view.has_control("administration_summary"):
		return
	var area := ""
	var summary := ""
	if not row.is_empty():
		area = str(row.area) if row.area != null else ""
		summary = "%s · %s %s · %s %s" % [_admin.grade(row.grade), tr("AUG_ADMIN_CAPACITY"), row.used, tr("AUG_ADMIN_BILL"), row.maintenance]
	var state: Dictionary = GameSession.session.get_administration(0, area) if not area.is_empty() else {}
	view.set_text("administration_summary", summary)
	view.set_button_text("trade_company_button", tr("AUG_ADMIN_REMOVE_TRADE_COMPANY_PROVINCE") if row.get("member", false) else tr("AUG_ADMIN_ADD_TRADE_COMPANY_PROVINCE"))
	_admin.company(self, view, view.root, _province_id if not row.is_empty() else 0, _refresh_administration)
	for key: String in ["set_area_status", "core_all"]:
		view.set_visible(key, not area.is_empty())
		_admin.bind(self, view.get_control(key) as BaseButton, state, [key], _refresh_administration)
