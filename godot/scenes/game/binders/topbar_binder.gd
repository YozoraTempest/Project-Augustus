# SPDX-License-Identifier: GPL-3.0-only
class_name TopbarBinder
extends Control

const STOCK_DIALOG := preload("res://scenes/save/stock_dialog.gd")
const STOCK_GLOW := preload("res://ui/runtime/ui_stock_glow.gd")
const TOOLTIPS := {
	"treasury": {"id": "finance.treasury", "scope": "player"},
	"manpower": {"id": "country.manpower", "scope": "player"},
	"adm": {"id": "country.power.adm", "scope": "player"},
	"dip": {"id": "country.power.dip", "scope": "player"},
	"mil": {"id": "country.power.mil", "scope": "player"},
	"stability": {"id": "country.stability", "scope": "player"},
}
const BINDINGS := {
	"treasury": {"aliases": ["text_gold"], "text": {"path": "finances.treasury", "fmt": "compact_thousands"},
		"tooltip_ref": TOOLTIPS.treasury},
	"monthly_balance": {"aliases": ["text_monthly_balance"], "text": "finances.monthly_balance",
		"tooltip_ref": {"id": "finance.balance", "scope": "player"},
		"color": {"if_true": "finances.balance_negative", "true": "debt", "false": "positive"}},
	"monthly_tax": {"text": "finances.monthly_tax"},
	"army_maintenance": {"text": "finances.army_maintenance"},
	"treasury_icon": {"aliases": ["icon_gold"], "tooltip_ref": TOOLTIPS.treasury,
		"sprite_frame": {"frame_if": "finances.balance_negative", "true": 2, "false": 1}},
	"monthly_balance_icon": {"sprite_frame": {"frame_if": "finances.balance_negative", "true": 2, "false": 1}},
	"manpower": {"aliases": ["text_manpower"], "text": {"path": "manpower.available", "fmt": "compact_thousands"},
		"tooltip_ref": TOOLTIPS.manpower},
	"merchants": {"aliases": ["text_merchants"], "text": "finances.merchants"},
	"missionaries": {"aliases": ["text_missionaries"]},
	"sailors": {"aliases": ["text_sailors"], "text": {"path": "manpower.sailors", "fmt": "compact_thousands"}},
	"admin_power": {"aliases": ["text_ADM"], "text": "politics.adm", "tooltip_ref": TOOLTIPS.adm},
	"diplomatic_power": {"aliases": ["text_DIP"], "text": "politics.dip", "tooltip_ref": TOOLTIPS.dip},
	"military_power": {"aliases": ["text_MIL"], "text": "politics.mil", "tooltip_ref": TOOLTIPS.mil},
	"stability": {"aliases": ["text_stability"], "text": "politics.stability", "tooltip_ref": TOOLTIPS.stability},
	"boost_stability": {"tooltip_ref": {"id": "country.boost_stability", "scope": "player"}},
	"open_economy": {"disabled": {"path": "finances.treasury", "predicate": "eq", "operand": null}},
}
const ACTIONS := {
	"boost_stability": {"trigger": "click", "command": "boost_stability",
		"disabled": {"not": "politics.can_boost_stability"}, "feedback_channel": "topbar"},
	"open_economy": {"trigger": "click", "command": "open_economy", "feedback_channel": "topbar"},
}
const CAPTIONS := {"merchants": "MERCHANTS", "missionaries": "MISSIONARIES", "treasury": "HINT_DUCATS_TITLE", "monthly_balance": "BALANCE", "manpower": "manpower", "sailors": "sailors",
	"admin_power": "ADM_POWER", "diplomatic_power": "DIP_POWER", "military_power": "MIL_POWER", "stability": "stability"}
const BUTTON_CAPTIONS := {"boost_stability": "BOOST", "open_economy": "HEADER_ECONOMY"}
const ICON_TOOLTIPS := {"icon_manpower": "manpower", "icon_ADM": "adm", "icon_DIP": "dip",
	"icon_MIL": "mil", "icon_stability": "stability"}
const AGES := {1400: "age_of_discovery", 1530: "age_of_reformation",
	1620: "age_of_absolutism", 1710: "age_of_revolutions"}
const DIPLOMACY_SLICE := "diplomacy.country"
const DIPLOMATS_TIP := {"id": "diplomacy.diplomats", "scope": "player"}
const ALERTS := [
	{"id": "low_stability", "path": "politics.stability", "threshold": 0, "below": true,
		"frame": 59, "banner": "GFX_alerticon_banner", "tip": "alert_low_stability_instant"},
	{"id": "high_overextension", "path": "politics.overextension_permille", "threshold": 1000,
		"sprite": "GFX_alerticons", "frame": 57, "banner": "GFX_alerticon_banner", "tip": "alert_high_overextension_instant"},
	{"id": "loans", "path": "finances.loans_count", "threshold": 0,
		"sprite": "GFX_icon_gold", "banner": "GFX_alerticon_banner_low", "tip": "alert_loan_due_instant"},
]

var runtime: UiRuntime
var view: UiView
var _toggle_economy: Callable
var _feedback_id: int
var _directory: String
var _flags: UiFlagCache
var _age_year := -1
var _alert_items: Dictionary = {}
var _alert_origin: Vector2
var _alert_step: Vector2
var _stock := false


func setup(directory: String, toggle_economy: Callable = Callable(), toggle_court: Callable = Callable(),
		toggle_diplomacy: Callable = Callable()) -> void:
	if view != null:
		return
	_toggle_economy = toggle_economy
	_directory = directory
	runtime = UiRuntime.new()
	add_child(runtime)
	var mounted := _open_original(directory)
	if mounted and runtime.view.root.get_meta("eu4_name", "") == "topbar":
		var background := runtime.view.get_control("topbar_upper_left_bg") as TextureRect
		_stock = background != null and background.texture != null
		if not _stock:
			mounted = false
			runtime.responsive = false
	var speed_controls := get_node_or_null("SpeedControlsBinder") as SpeedControlsBinder
	if speed_controls != null:
		speed_controls.setup(runtime, runtime.view if mounted else null)
	var bindings := BINDINGS.duplicate(true)
	var actions := ACTIONS.duplicate()
	if _stock:
		view = runtime.view
		_setup_original_art(toggle_court)
		actions.erase("open_economy")
		bindings.erase("open_economy")
		for slot: String in bindings.keys():
			if view.get_control_any(_names(slot)) == null:
				bindings.erase(slot)
		if view.has_control("text_stability"):
			bindings.stability.erase("text")
		for icon: String in ICON_TOOLTIPS:
			if view.has_control(icon):
				bindings[icon] = {"tooltip_ref": TOOLTIPS[ICON_TOOLTIPS[icon]]}
		if view.has_control("text_diplomats"):
			bindings.text_diplomats = {"tooltip_ref": DIPLOMATS_TIP}
		if toggle_diplomacy.is_valid():
			view.alias_control("open_diplomacy", ["open_diplomacy", "icon_diplomat"])
			var diplomacy := view.get_control("open_diplomacy") as BaseButton
			if diplomacy != null:
				diplomacy.disabled = false
				diplomacy.focus_mode = Control.FOCUS_ALL
				diplomacy.mouse_filter = Control.MOUSE_FILTER_STOP
				diplomacy.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
				diplomacy.accessibility_name = GameSession.assets.localise_eu4("HEADER_DIPLOMACY")
				view.bind_button("open_diplomacy", toggle_diplomacy)
				bindings.open_diplomacy = {"tooltip_ref": DIPLOMATS_TIP}
	else:
		_setup_fallback(mounted, bindings)
		view = runtime.view
		for action: String in BUTTON_CAPTIONS:
			bindings[action].button_text = {"value": GameSession.assets.localise_eu4(BUTTON_CAPTIONS[action])}
		if not _toggle_economy.is_valid():
			bindings.open_economy.disabled = {"value": true}
	var context := GameSession.ui_root_context.create_child("topbar")
	for slice in ["finances", "manpower", "politics"]:
		context.subscribe(slice, "player")
	runtime.bind_sheet({"BINDINGS": bindings, "ACTIONS": actions}, context, _dispatch)
	context.watch("finances.merchants", _update_merchants)
	_update_merchants(context.resolve("finances.merchants", ""))
	context.watch("politics", _update_missionaries)
	_update_missionaries(context.resolve("politics", {}))
	context.watch("manpower", _update_sailor_tip)
	_update_sailor_tip(context.resolve("manpower", {}))
	if _stock:
		context.subscribe("clock", "root")
		if view.has_control("text_diplomats"):
			context.subscribe(DIPLOMACY_SLICE, "player", "immediate", {"summary_only": true})
			context.watch(DIPLOMACY_SLICE, _update_diplomats)
		context.watch("clock.player_tag", _update_country)
		context.watch("clock.date", _update_age)
		_update_country(GameSession.get_player_country())
		_update_age(GameSession.get_clock_state().get("date", ""))
		if view.has_control("text_stability"):
			context.watch("politics.stability", _update_stability)
			_update_stability(context.resolve("politics.stability"))
		_setup_alerts(context)
	_feedback_id = GameSession.ui_feedback_bus.register_consumer("topbar", _show_error)


func _update_merchants(value: Variant) -> void:
	var capacity := str(value) if value != null else ""
	for name in ["text_merchants", "merchants", "icon_merchant"]:
		var control := view.get_control(name)
		if control != null:
			control.visible = not capacity.is_empty()
			control.mouse_filter = Control.MOUSE_FILTER_STOP
			control.tooltip_text = GameSession.assets.localise_eu4("MERCHANTS") + " " + capacity


func _update_missionaries(value: Variant) -> void:
	if not value is Dictionary: return
	var capacity: Variant = value.get("missionary_capacity")
	var deployed := int(value.get("missionary_used", 0)) if capacity != null else 0
	var unity: Variant = value.get("religious_unity_permille")
	var tip := "" if capacity == null else tr("AUG_MISSIONARIES_AVAILABLE").format({
		"missionaries": GameText.label("NUMBER_OF_MISSIONARIES"), "free": int(capacity) - deployed,
		"total": int(capacity), "unity": GameText.label("religious_unity"), "percent": "%.1f%%" % (float(unity) / 10.0)})
	for name in ["text_missionaries", "missionaries", "icon_missionary"]:
		var control := view.get_control(name)
		if control == null: continue
		control.visible = capacity != null
		control.mouse_filter = Control.MOUSE_FILTER_STOP
		control.tooltip_text = tip
		if name != "icon_missionary" and capacity != null:
			view.set_text(name, "%d/%d" % [int(capacity) - deployed, int(capacity)])


func _update_sailor_tip(value: Variant) -> void:
	if not value is Dictionary: return
	var tip := "%s: %d / %d" % [GameText.label("sailors"), value.get("sailors", 0), value.get("sailor_capacity", 0)]
	for name in ["text_sailors", "icon_sailors", "sailors"]:
		var item := view.get_control(name)
		if item != null:
			item.mouse_filter = Control.MOUSE_FILTER_STOP
			item.tooltip_text = tip


func layout_hud(view_size: Vector2, factor: float) -> void:
	if _stock:
		runtime.fit_window(view_size, factor)
	else:
		scale = Vector2.ONE * factor


func hud_width(view_size: Vector2) -> float:
	if _stock:
		runtime.set_layout_resolution(view_size)
		var background := view.get_control("topbar_upper_left_bg")
		return view.root.offset_left + background.offset_right
	var summary := view.get_control("topbar_summary")
	return maxf(get_combined_minimum_size().x, summary.get_combined_minimum_size().x if summary != null else 0.0)


func _setup_fallback(mounted: bool, bindings: Dictionary) -> void:
	var rows: Array = []
	for name: String in CAPTIONS:
		if not mounted or runtime.view.get_control_any(_names(name)) == null:
			if mounted:
				runtime.diagnostics.missing_control(name)
			rows.append(UiSpec.row("", {"gap": 4}, [UiSpec.text("", {"text": GameSession.assets.localise_eu4(CAPTIONS[name])}), UiSpec.text(name)]))
	var buttons: Array = []
	for name: String in ACTIONS:
		if not mounted or not runtime.view.get_control(name) is BaseButton:
			if mounted:
				runtime.diagnostics.missing_control(name)
			buttons.append(UiSpec.button(name))
	if not mounted:
		for name in ["monthly_tax", "army_maintenance", "treasury_icon", "monthly_balance_icon"]:
			bindings.erase(name)
		_open_slots(runtime, rows, buttons)
	elif not rows.is_empty() or not buttons.is_empty():
		var supplement := UiRuntime.new()
		runtime.view.root.add_child(supplement)
		_open_slots(supplement, rows, buttons)
		supplement.set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT)
		var summary := supplement.find_named("topbar_summary")
		supplement.position.y = maxf(size.y, runtime.view.root.size.y)
		var fit_summary := func() -> void:
			custom_minimum_size.y = supplement.position.y + summary.get_combined_minimum_size().y
		summary.minimum_size_changed.connect(fit_summary)
		fit_summary.call()


func _setup_original_art(toggle_court: Callable) -> void:
	_flags = UiFlagCache.new(GameSession.assets)
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	for name in ["pause_window", "powerprojection_topbar", "liberty_desire_topbar", "government_reforms_progress"]:
		runtime.set_named_visible(name, false)
	# 政体指标共用一个槽位。模拟尚未提供对应数值，关闭这五组原版示例。
	for suffix in ["dev", "meritocracy", "leg", "rep", "unity"]:
		runtime.set_named_visible("icon_" + suffix, false)
		runtime.set_named_visible("text_" + suffix, false)
	for suffix in ["sailors", "corruption", "prestige", "merchants", "settlers", "diplomats", "missionaries"]:
		if view.has_control("text_" + suffix):
			view.set_text("text_" + suffix, "")
	for name in ["open_build_interface_button", "great_power_button",
			"government_reforms_button", "icon_merchant", "icon_settler", "icon_diplomat",
			"icon_missionary", "current_age_button", "age_icon"]:
		var button := view.get_control(name) as BaseButton
		if button != null:
			button.disabled = true
			button.focus_mode = Control.FOCUS_NONE
			button.mouse_filter = Control.MOUSE_FILTER_STOP if name in ["open_build_interface_button", "great_power_button", "government_reforms_button"] else Control.MOUSE_FILTER_IGNORE
	var shield := view.get_control("player_shield") as Button
	if shield != null:
		shield.disabled = not toggle_court.is_valid()
		if not shield.disabled:
			shield.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
			shield.tooltip_text = GameSession.assets.localise_eu4("OPEN_COUNTRY_VIEW")
			shield.pressed.connect(toggle_court)
			var key := OS.find_keycode_from_string(str(shield.get_meta("eu4_shortcut", "")))
			if key != KEY_NONE:
				var event := InputEventKey.new()
				event.keycode = key
				shield.shortcut = Shortcut.new()
				shield.shortcut.events = [event]
	var reforms := view.get_control("government_reforms_button") as Button
	var red_crown := runtime.font_cache.inline_icon("GFX_government_reforms_button_disabled")
	if reforms != null and red_crown != null:
		# 保留原版红皇冠底图；白圆覆盖层仍由 button_overlay 的禁用态绘制。
		var base := TextureRect.new()
		base.texture = red_crown
		base.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		base.mouse_filter = Control.MOUSE_FILTER_IGNORE
		base.show_behind_parent = true
		reforms.add_child(base)
		base.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_place_action("boost_stability", "icon_stability", "text_stability", GameSession.assets.localise_eu4("BOOST"))
	var glow := view.get_control("player_shield_glow")
	if glow != null:
		glow.hide()
		STOCK_GLOW.shield(glow, GameSession.assets.load_eu4_shield_glow_range(_directory))


func _place_action(action: String, icon: String, value: String, description: String) -> void:
	if view.get_control(action) is BaseButton:
		return
	var graphic := view.get_control(icon)
	var label := view.get_control(value)
	if graphic == null or label == null:
		return
	var button := Button.new()
	button.set_meta("eu4_name", action)
	button.set_meta("eu4_kind", "button")
	button.accessibility_name = description
	button.tooltip_text = description
	button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	var empty := StyleBoxEmpty.new()
	var highlight := StyleBoxFlat.new()
	highlight.bg_color = Color(1.0, 0.82, 0.46, 0.09)
	highlight.border_color = Color(1.0, 0.82, 0.46, 0.5)
	highlight.set_border_width_all(1)
	highlight.set_corner_radius_all(7)
	for state in ["normal", "disabled"]:
		button.add_theme_stylebox_override(state, empty)
	for state in ["hover", "pressed", "focus"]:
		button.add_theme_stylebox_override(state, highlight)
	view.root.add_child(button)
	var place_button := func() -> void:
		var left := graphic.get_global_rect().merge(label.get_global_rect())
		var inverse := button.get_parent_control().get_global_transform().affine_inverse()
		button.position = inverse * left.position
		button.size = inverse * left.end - button.position
	for widget in [graphic, label]:
		widget.item_rect_changed.connect(place_button)
	place_button.call()


func _update_country(value: Variant) -> void:
	var tag := "" if value == null else str(value)
	var title := "" if tag.is_empty() else str(GameSession.backend.get_country_preview(tag).get("name", tag))
	if view.has_control("PlayerNationText"):
		view.set_text("PlayerNationText", title)
	var shield := view.get_control("player_shield") as Button
	if shield == null:
		return
	var sprite := str(shield.get_meta("eu4_sprite", ""))
	var details := GameSession.assets.resolve_eu4_sprite(sprite)
	var texture: Texture2D
	if not tag.is_empty() and details.has_all(["absolute_path_1", "absolute_path_2"]):
		texture = _flags.bind_button(shield, _directory, tag, sprite)
	if texture != null:
		shield.flat = false
		if shield.size == Vector2.ZERO:
			shield.size = texture.get_size()
	shield.visible = texture != null
	runtime.set_named_visible("player_shield_glow", shield.visible and GameSession.is_recommended_opening_country(tag))


func _update_age(value: Variant) -> void:
	var year := ("" if value == null else str(value)).get_slice(".", 0).to_int()
	var index := 0
	for start: int in AGES:
		if year < start:
			break
		index += 1
	if index == _age_year:
		return
	_age_year = index
	var title := ""
	if index > 0:
		title = GameSession.assets.localise_eu4(AGES.values()[index - 1])
	for name in ["button_base", "current_age_button", "age_icon", "age_title"]:
		runtime.set_named_visible(name, not title.is_empty())
	if view.has_control("age_title"):
		view.set_text("age_title", title)
	var icon := view.get_control("age_icon")
	if icon != null and icon.get_meta("eu4_sprite_sheet", null) != null and index > 0:
		view.set_sprite_frame("age_icon", index)


func _update_stability(value: Variant) -> void:
	view.set_text("text_stability", "" if value == null else "%+d" % int(value))


func _update_diplomats(value: Variant) -> void:
	view.set_text("text_diplomats", "" if not value is Dictionary or not value.has("diplomats_available") else "%d/%d" % [
		value.diplomats_available, value.diplomats_total])


func _setup_alerts(context: UiDataContext) -> void:
	var alerts_parent := runtime.find_named("alerts_parent", runtime)
	if alerts_parent == null:
		return
	alerts_parent.show()
	var alerts := UiRuntime.new()
	add_child(alerts)
	var loaded := GameSession.assets.load_ui_document(_directory, "interface/alerts.gui")
	if not loaded.ok:
		alerts.free()
		return
	var document: Dictionary = loaded.document.duplicate()
	document.coordinate_space = "baseline_1080"
	alerts.open_spec(document, GameSession.ui_font_cache)
	var template := alerts.top_level_template("alerticon_window")
	if template == null:
		alerts.free()
		return
	_alert_origin = alerts.positions.get("alerticon_startposition", Vector2.ZERO) + template.position
	_alert_step = alerts.positions.get("alerticon_offset", Vector2.ZERO)
	for item: Dictionary in ALERTS:
		var flag := alerts.instance_template("alerticon_window", alerts_parent)
		var banner := alerts.find_named("alerticon_banner", flag) as Button
		var icon := alerts.find_named("alerticon", flag) as TextureRect
		if banner == null or icon == null:
			flag.free()
			continue
		var banner_texture := alerts.font_cache.inline_icon(item.banner)
		var icon_texture := alerts.font_cache.inline_icon(item.get("sprite", icon.get_meta("eu4_sprite")), item.get("frame", 1))
		if banner_texture == null or icon_texture == null:
			flag.free()
			continue
		flag.name = item.id
		_button_picture(banner, banner_texture)
		banner.tooltip_text = GameSession.assets.localisation_source(item.tip)
		banner.accessibility_name = GameSession.assets.localise_eu4(item.tip)
		banner.disabled = item.id != "loans" or not _toggle_economy.is_valid()
		if not banner.disabled:
			banner.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
			banner.pressed.connect(func() -> void: _dispatch("open_economy", {}))
		if icon.texture == null or icon.size == icon.texture.get_size():
			icon.size = icon_texture.get_size()
		icon.texture = icon_texture
		_alert_items[item.id] = flag
		context.watch(item.path, _update_alerts.bind(context))
	alerts.hide()
	_update_alerts(null, context)


func _update_alerts(_value: Variant, context: UiDataContext) -> void:
	var position_in_row := _alert_origin
	for item: Dictionary in ALERTS:
		var flag := _alert_items.get(item.id) as Control
		if flag == null:
			continue
		var amount: Variant = context.resolve(item.path)
		flag.visible = amount != null and (amount < item.threshold if item.get("below", false) else amount > item.threshold)
		if flag.visible:
			flag.position = position_in_row
			position_in_row += _alert_step


func _button_picture(button: Button, texture: Texture2D) -> void:
	var style := StyleBoxTexture.new()
	style.texture = texture
	button.flat = false
	if button.size == Vector2.ZERO:
		button.size = texture.get_size()
	for state in ["normal", "hover", "pressed", "disabled", "focus"]:
		button.add_theme_stylebox_override(state, style)


func _exit_tree() -> void:
	GameSession.ui_feedback_bus.unregister_consumer("topbar", _feedback_id)


func _open_original(directory: String) -> bool:
	var loaded := GameSession.assets.load_ui_document(directory, "interface/topbar.gui") if not directory.is_empty() else {}
	if loaded.get("ok", false):
		var document: Dictionary = loaded.document
		GameSession.ui_font_cache.use_directory(directory)
		runtime.responsive = document.templates.has("topbar")
		runtime.open_spec(document, GameSession.ui_font_cache)
		for name in ["topbar", "augustus_topbar"]:
			if runtime.view.has_control(name):
				runtime.show_window(name)
				return true
		runtime.diagnostics.missing_control("topbar")
	runtime.responsive = false
	return false


func _open_slots(target: UiRuntime, rows: Array, buttons: Array) -> void:
	target.open_spec(UiSpec.document("m1.topbar", [UiSpec.panel("topbar_summary", {"gap": 4}, [
		UiSpec.row("resources", {"gap": 8}, rows), UiSpec.row("actions", {"gap": 6}, buttons),
		UiSpec.text("topbar_error"),
	])]), GameSession.ui_font_cache)


func _names(name: String) -> Array[String]:
	return Array(BINDINGS[name].get("aliases", []) + [name], TYPE_STRING, "", null)


func _dispatch(command: String, args: Dictionary) -> Dictionary:
	if view.has_control("topbar_error"):
		view.set_text("topbar_error", "")
	if command == "open_economy":
		if _toggle_economy.is_valid():
			_toggle_economy.call()
		return {"ok": true}
	return await GameSession.dispatch_command(command, args)


func _show_error(_code: String, message: String) -> void:
	if view.has_control("topbar_error"):
		view.set_text("topbar_error", message)
		return
	if STOCK_DIALOG.open(self, "", message) != null:
		return
	var dialog := AcceptDialog.new()
	dialog.dialog_text = message
	add_child(dialog)
	dialog.confirmed.connect(dialog.queue_free)
	dialog.canceled.connect(dialog.queue_free)
	dialog.popup_centered()
