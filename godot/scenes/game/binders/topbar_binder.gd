# SPDX-License-Identifier: GPL-3.0-only
class_name TopbarBinder
extends Control

signal macrobuilder_requested
signal great_powers_requested
signal ages_requested
signal reforms_requested

const HudChanges := preload("res://scenes/game/hud_changes.gd")
const STOCK_DIALOG := preload("res://scenes/save/stock_dialog.gd")
const STOCK_GLOW := preload("res://ui/runtime/ui_stock_glow.gd")
const Progress := preload("res://ui/runtime/ui_progress.gd")
const TOOLTIPS := {
	"treasury": {"id": "finance.treasury", "scope": "player"},
	"manpower": {"id": "country.manpower", "scope": "player"},
	"adm": {"id": "country.power.adm", "scope": "player"},
	"dip": {"id": "country.power.dip", "scope": "player"},
	"mil": {"id": "country.power.mil", "scope": "player"},
	"prestige": {"id": "country.prestige", "scope": "player"},
	"legitimacy": {"id": "country.legitimacy", "scope": "player"},
	"stability": {"id": "country.stability", "scope": "player"},
}
const ALIASES := {
	"treasury": ["text_gold"], "monthly_balance": ["text_monthly_balance"],
	"treasury_icon": ["icon_gold"], "manpower": ["text_manpower"],
	"merchants": ["text_merchants"], "missionaries": ["text_missionaries"],
	"sailors": ["text_sailors"], "admin_power": ["text_ADM"],
	"diplomatic_power": ["text_DIP"], "military_power": ["text_MIL"],
	"stability": ["text_stability"], "prestige": ["text_prestige"], "legitimacy": ["text_leg"],
}
const CAPTIONS := {"merchants": "NUMBER_OF_MERCHANTS", "missionaries": "NUMBER_OF_MISSIONARIES", "treasury": "HINT_DUCATS_TITLE", "monthly_balance": "BALANCE", "manpower": "manpower", "sailors": "sailors",
	"admin_power": "ADM_POWER", "diplomatic_power": "DIP_POWER", "military_power": "MIL_POWER", "stability": "stability"}
const BUTTON_CAPTIONS := {"boost_stability": "BOOST", "open_economy": "HEADER_ECONOMY", "open_build_interface_button": "MACRO_ARMY_BUILDER"}
const ICON_TOOLTIPS := {"icon_manpower": "manpower", "icon_ADM": "adm", "icon_DIP": "dip",
	"icon_MIL": "mil", "icon_stability": "stability", "icon_prestige": "prestige", "icon_leg": "legitimacy"}
const ALERTS := [
	{"id": "low_stability", "path": "politics.stability", "threshold": 0, "below": true,
		"frame": 59, "banner": "GFX_alerticon_banner", "tip": "alert_low_stability_instant"},
	{"id": "high_overextension", "path": "politics.overextension_permille", "threshold": 1000,
		"sprite": "GFX_alerticons", "frame": 57, "banner": "GFX_alerticon_banner", "tip": "alert_high_overextension_instant"},
	{"id": "loans", "path": "finances.loans_count", "threshold": 0,
		"sprite": "GFX_icon_gold", "banner": "GFX_alerticon_banner_low", "tip": "alert_loan_due_instant"},
	{"id": "disaster", "path": "disaster_alert", "threshold": 0, "truthy": true,
		"sprite": "GFX_alerticons", "frame": 46, "banner": "GFX_alerticon_banner",
		"tip": "alert_incoming_disaster_instant"},
]

var runtime: UiRuntime
var view: UiView
var _toggle_economy: Callable
var _toggle_stability: Callable
var _country_key: Array = []
var _directory: String
var _flags: UiFlagCache
var _age_key: Array = []
var _envoy_counts: Dictionary = {}
var _missionary_key: Array = []
var _colonist_tip := ""
var _alert_items: Dictionary = {}
var _alert_banners: Dictionary = {}
var _alert_origin: Vector2
var _alert_step: Vector2
var _stock := false
var _power_button: BaseButton
var _power_base: Control
var _power_glow: Control
var _reforms_button: BaseButton
var _reforms_bar: TextureProgressBar
var _reforms_disabled_art: TextureRect


func setup(directory: String, toggle_economy: Callable = Callable(), toggle_court: Callable = Callable(),
		toggle_diplomacy: Callable = Callable(), toggle_stability: Callable = Callable(),
		toggle_trade: Callable = Callable(), toggle_religion: Callable = Callable()) -> void:
	if view != null:
		return
	_toggle_economy = toggle_economy
	_toggle_stability = toggle_stability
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
	if _stock:
		view = runtime.view
		_setup_original_art(toggle_court)
		_setup_alerts()
		_bind_envoy("icon_merchant", toggle_trade, "HEADER_TRADE")
		view.alias_control("open_diplomacy", ["open_diplomacy", "icon_diplomat"])
		_bind_envoy("open_diplomacy", toggle_diplomacy, "HEADER_DIPLOMACY")
		_bind_envoy("icon_missionary", toggle_religion, "HEADER_RELIGION")
		if view.has_control("open_diplomacy"):
			view.set_tooltip_ref("open_diplomacy", "diplomacy.diplomats")
		else:
			view.set_tooltip_ref("text_diplomats", "diplomacy.diplomats")
	else:
		_setup_fallback(mounted)
		view = runtime.view
		for slot: String in BUTTON_CAPTIONS:
			view.set_button_text(slot, GameSession.assets.localise_eu4(BUTTON_CAPTIONS[slot]))
		view.bind_button("open_economy", _open_economy)
	_bind_great_powers()
	_bind_age_button()
	_setup_reforms_controls()
	view.bind_button("open_build_interface_button", macrobuilder_requested.emit)
	view.set_tooltip("open_build_interface_button", GameText.label("MACRO_OPEN_INTERFACE_TOOLTIP"))
	view.bind_button("boost_stability", _boost_stability)
	_set_tip("treasury", "finance.treasury")
	_set_tip("treasury_icon", "finance.treasury")
	_set_tip("monthly_balance", "finance.balance")
	_set_tip("manpower", "country.manpower")
	_set_tip("admin_power", "country.power.adm")
	_set_tip("diplomatic_power", "country.power.dip")
	_set_tip("military_power", "country.power.mil")
	_set_tip("prestige", "country.prestige")
	_set_tip("legitimacy", "country.legitimacy")
	_set_tip("stability", "country.stability")
	_set_tip("boost_stability", "country.boost_stability")
	for icon: String in ICON_TOOLTIPS:
		if view.has_control(icon):
			view.set_tooltip_ref(icon, TOOLTIPS[ICON_TOOLTIPS[icon]].id)
	view.note_read_source("get_topbar_summary", ["treasury", "text_gold", "manpower", "text_manpower",
		"text_stability", "text_merchants", "icon_merchant", "text_diplomats", "text_settlers", "icon_settler",
		"text_missionaries", "icon_missionary"])
	GameSession.ui_refresh.register(self, [self, view.root], _matches_commit, _refresh)


func _set_tip(slot: String, id: String) -> void:
	if view.get_control_any(_names(slot)) != null:
		view.alias_control(slot, _names(slot))
		view.set_tooltip_ref(slot, id)


func _matches_commit(change: Dictionary) -> bool:
	const DOMAINS := AugustusSession.DIRTY_RIVALRY | AugustusSession.DIRTY_GREAT_POWERS | AugustusSession.DIRTY_CELESTIAL | HudChanges.ECONOMY | HudChanges.COUNTRY | HudChanges.POLITICS | HudChanges.ARMIES | AugustusSession.DIRTY_COLONIES | HudChanges.AGES | HudChanges.DISASTERS | AugustusSession.DIRTY_GOVERNMENT
	return change.get("reset", false) or change.get("date_changed", false) or HudChanges.has_domain(change, DOMAINS)


func _refresh(change: Dictionary) -> void:
	if _stock and view.has_control("text_meritocracy"):
		var celestial: Dictionary = GameSession.session.get_celestial_overview(false)
		var merit := celestial.has("meritocracy")
		for prefix in ["icon_", "text_"]:
			runtime.set_named_visible(prefix + "leg", not merit)
			runtime.set_named_visible(prefix + "meritocracy", merit)
			GameSession.ui_tooltip_manager.set_text_tooltip(view.get_control(prefix + "meritocracy"), celestial.get("merit_tip", ""))
		view.set_text("text_meritocracy", celestial.get("meritocracy", ""))
	if view.has_control("text_powerprojection"):
		var rivalry: Dictionary = GameSession.session.get_rivalry("")
		var own: Dictionary = rivalry.get("own", {})
		view.set_text("text_powerprojection", str(own.get("power", "")))
		var lines: PackedStringArray = [GameText.label("power_projection")]
		var ledger: Dictionary = rivalry.get("ledger", {})
		for source: String in ledger:
			lines.append("%s  %+.2f" % [GameText.label(source), float(ledger[source]) / 12000.0])
		view.set_tooltip("text_powerprojection", "\n".join(lines))
	var data: Dictionary = GameSession.session.get_topbar_summary()
	var fields := {"prestige": "prestige", "legitimacy": "legitimacy", "monthly_balance": "monthly_balance", "monthly_tax": "monthly_tax",
		"army_maintenance": "army_maintenance", "admin_power": "adm", "diplomatic_power": "dip",
		"military_power": "mil"}
	for name: String in fields:
		if view.get_control_any(_names(name)) != null:
			view.set_text_any(_names(name), str(data.get(fields[name], "")))
	for name: String in ["treasury", "manpower", "sailors"]:
		if view.get_control_any(_names(name)) != null:
			view.set_text_any(_names(name), _compact(data.get("available" if name == "manpower" else name)))
	var negative: bool = data.get("balance_negative", false)
	if view.get_control_any(_names("monthly_balance")) != null:
		view.set_color_token("monthly_balance", "debt" if negative else "positive")
	for name: String in ["treasury_icon", "monthly_balance_icon"]:
		if view.get_control_any(_names(name)) != null:
			view.set_sprite_frame_any(_names(name), 2 if negative else 1)
	view.set_disabled("boost_stability", not data.get("can_boost_stability", false))
	if not _stock:
		view.set_disabled("open_economy", not _toggle_economy.is_valid() or data.is_empty())
		view.set_text_any(_names("stability"), str(data.get("stability", "")))
	_update_merchants(data.get("merchants_available"), data.get("merchants_total"))
	_update_missionaries(data)
	_update_sailor_tip(data)
	_update_age(data)
	_update_government(data.get("government", {}))
	if _stock:
		_update_colonists(data.get("colonists", {}))
		var epoch := int(change.epoch) if change.has("epoch") else int(GameSession.session.get_ui_read_version().epoch)
		var key := [epoch, data.get("tag", "")]
		if key != _country_key:
			_country_key = key
			_update_country(key[1])
		_update_diplomats(data)
		if view.has_control("text_stability"):
			_update_stability(data.get("stability"))
		_update_alerts(data)
	_update_great_powers()


static func _compact(value: Variant) -> String:
	if value == null:
		return ""
	var amount := float(value)
	var whole := roundi(amount)
	return "%dk" % roundi(amount / 1000.0) if absi(whole) >= 1000 else str(whole)


func _set_envoy_count(name: String, free: int, total: int) -> void:
	var count := Vector2i(free, total)
	if _envoy_counts.get(name) == count or not view.has_control(name):
		return
	_envoy_counts[name] = count
	if total < 0:
		view.set_text(name, "")
	else:
		var idle := str(free)
		if free > 0:
			idle = GameSession.assets.colorize_text(idle, "positive")
		view.set_text(name, "%s/%d" % [idle, total])


func _update_merchants(free: Variant, total: Variant) -> void:
	var available := 0 if free == null else int(free)
	var capacity := -1 if total == null else int(total)
	var name := "text_merchants" if view.has_control("text_merchants") else "merchants"
	if _envoy_counts.get(name) == Vector2i(available, capacity):
		return
	_set_envoy_count(name, available, capacity)
	var tip := ""
	if total != null:
		tip = GameSession.assets.localisation_source("MERCHANT_IRO").replace(
			"$CURRENT$", str(available)).replace("$TOTAL$", str(capacity))
	# 计数文本与肖像下缘重叠；提示由按钮承载，让整个肖像均可点击。
	var icon := view.get_control("icon_merchant")
	for slot in [name, "icon_merchant"]:
		var control := view.get_control(slot)
		if control != null:
			control.visible = total != null
			if control == icon or icon == null:
				GameSession.ui_tooltip_manager.set_text_tooltip(control, tip)


func _update_colonists(data: Dictionary) -> void:
	_set_envoy_count("text_settlers", int(data.get("free", 0)), int(data.get("capacity", -1)))
	var tip: String = data.get("tooltip", "")
	if tip == _colonist_tip:
		return
	_colonist_tip = tip
	for name in ["icon_settler", "text_settlers"]:
		var slot := view.get_control(name)
		if slot != null:
			slot.mouse_filter = Control.MOUSE_FILTER_STOP
			GameSession.ui_tooltip_manager.set_text_tooltip(slot, tip)


func _update_missionaries(value: Variant) -> void:
	if not value is Dictionary: return
	var capacity := int(value.get("missionary_capacity", -1))
	var deployed := int(value.get("missionary_used", 0))
	var unity: Variant = value.get("religious_unity_permille")
	var key := [capacity, deployed, unity]
	if key == _missionary_key:
		return
	_missionary_key = key
	var available := maxi(capacity - deployed, 0)
	var tip := "" if capacity < 0 else tr("AUG_MISSIONARIES_AVAILABLE").format({
		"missionaries": GameText.label("NUMBER_OF_MISSIONARIES"), "free": available,
		"total": capacity, "unity": GameText.label("religious_unity"), "percent": "%.1f%%" % (float(unity) / 10.0)})
	var icon := view.get_control("icon_missionary")
	for name in ["text_missionaries", "missionaries", "icon_missionary"]:
		var control := view.get_control(name)
		if control == null: continue
		control.visible = capacity >= 0
		if control == icon or icon == null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tip)
		if control != icon:
			_set_envoy_count(name, available, capacity)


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


func _setup_fallback(mounted: bool) -> void:
	var rows: Array = []
	if not mounted:
		rows.append(UiSpec.row("", {"gap": 4}, [UiSpec.text("", {"text": GameText.label("power_projection")}), UiSpec.text("text_powerprojection")]))
	for name: String in CAPTIONS:
		if not mounted or runtime.view.get_control_any(_names(name)) == null:
			if mounted:
				runtime.diagnostics.missing_control(name)
			rows.append(UiSpec.row("", {"gap": 4}, [UiSpec.text("", {"text": GameSession.assets.localise_eu4(CAPTIONS[name])}), UiSpec.text(name)]))
	var buttons: Array = []
	for name: String in BUTTON_CAPTIONS:
		if not mounted or not runtime.view.get_control(name) is BaseButton:
			if mounted:
				runtime.diagnostics.missing_control(name)
			buttons.append(UiSpec.button(name))
	if not mounted or not runtime.view.has_control("current_age_button"):
		buttons.append(UiSpec.button("open_ages_button", {"text": GameText.label("AGE")}))
	if not mounted or not runtime.view.has_control("government_reforms_button"):
		buttons.append(UiSpec.button("government_reforms_button", {"text": GameText.label("CATEGORY_GOVERNMENT")}))
	if not mounted:
		buttons.append(UiSpec.button("great_power_button", {"text": GameText.label("GREATPOWERWIN_TITLE")}))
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
	for name in ["pause_window", "liberty_desire_topbar"]:
		runtime.set_named_visible(name, false)
	runtime.set_named_visible("powerprojection_topbar", true)
	# 政体指标共用一个槽位。取得本国资源后再切换。
	for suffix in ["dev", "meritocracy", "rep", "unity"]:
		runtime.set_named_visible("icon_" + suffix, false)
		runtime.set_named_visible("text_" + suffix, false)
	for suffix in ["sailors", "corruption", "merchants", "diplomats", "missionaries"]:
		if view.has_control("text_" + suffix):
			view.set_text("text_" + suffix, "")
	for name in ["icon_merchant", "icon_settler", "icon_diplomat",
			"icon_missionary"]:
		var button := view.get_control(name) as BaseButton
		if button != null:
			button.disabled = true
			button.focus_mode = Control.FOCUS_NONE
			button.mouse_filter = Control.MOUSE_FILTER_IGNORE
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
	_place_action("boost_stability", "icon_stability", "text_stability", GameSession.assets.localise_eu4("BOOST"))


func _bind_great_powers() -> void:
	if _stock:
		for child in view.root.get_children():
			match child.get_meta("eu4_name", ""):
				"great_power_button":
					_power_button = child as BaseButton
				"great_power_button_base":
					_power_base = child as Control
				"player_shield_glow":
					_power_glow = child as Control
	else:
		_power_button = view.get_control("great_power_button") as BaseButton
	if _power_base != null:
		_power_base.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _power_glow != null:
		_power_glow.mouse_filter = Control.MOUSE_FILTER_IGNORE
		STOCK_GLOW.shield(_power_glow, GameSession.assets.load_eu4_shield_glow_range(_directory))
	if _power_button != null:
		_power_button.mouse_filter = Control.MOUSE_FILTER_STOP
		_power_button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		_power_button.pressed.connect(great_powers_requested.emit)
		_power_button.shortcut = _shortcut_from(str(_power_button.get_meta("eu4_shortcut", "Shift+G")))
	_update_great_powers()


func _update_great_powers() -> void:
	var status: Dictionary = GameSession.session.get_great_power_status()
	var enabled := bool(status.get("enabled", false))
	if _power_base != null:
		_power_base.visible = enabled
	if _power_glow != null:
		_power_glow.visible = bool(status.get("member", false))
	if _power_button != null:
		_power_button.visible = enabled
		_power_button.disabled = not enabled
		var tip := GameSession.assets.localise_eu4("GREATPOWERWIN_TITLE")
		if not str(status.get("rank", "")).is_empty():
			tip += "  #" + str(status.rank)
		if not str(status.get("expires", "")).is_empty():
			tip += "  → " + str(status.expires)
		GameSession.ui_tooltip_manager.set_text_tooltip(_power_button, tip)


func _bind_envoy(name: String, action: Callable, title: String) -> void:
	var button := view.get_control(name) as BaseButton
	if button == null or not action.is_valid():
		return
	button.disabled = false
	button.focus_mode = Control.FOCUS_ALL
	button.mouse_filter = Control.MOUSE_FILTER_STOP
	button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	button.accessibility_name = GameText.label(title)
	view.bind_button(name, action)


func _setup_reforms_controls() -> void:
	if view == null:
		return
	_reforms_button = view.get_control("government_reforms_button") as BaseButton
	if _reforms_button == null:
		return
	_reforms_button.disabled = false
	_reforms_button.focus_mode = Control.FOCUS_ALL
	_reforms_button.mouse_filter = Control.MOUSE_FILTER_STOP
	_reforms_button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_reforms_button.accessibility_name = GameText.label("GOTO_GOVERNMENT_REFORM_VIEW")
	if _stock:
		var red_crown := runtime.font_cache.inline_icon("GFX_government_reforms_button_disabled")
		if red_crown != null:
			_reforms_disabled_art = TextureRect.new()
			_reforms_disabled_art.texture = red_crown
			_reforms_disabled_art.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
			_reforms_disabled_art.mouse_filter = Control.MOUSE_FILTER_IGNORE
			_reforms_disabled_art.show_behind_parent = true
			_reforms_disabled_art.visible = false
			_reforms_button.add_child(_reforms_disabled_art)
			_reforms_disabled_art.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		var meter := view.get_control("government_reforms_progress") as TextureRect
		if meter != null:
			runtime.set_named_visible("government_reforms_progress", true)
			_reforms_bar = Progress.attach(meter, runtime.font_cache)
	view.bind_button("government_reforms_button", reforms_requested.emit)


func _update_government(value: Variant) -> void:
	var government: Dictionary = value if value is Dictionary else {}
	var enabled := bool(government.get("has_government_content", false)) and not government.is_empty()
	if _reforms_button != null:
		_reforms_button.disabled = not enabled
		_reforms_button.focus_mode = Control.FOCUS_ALL if enabled else Control.FOCUS_NONE
		_reforms_button.mouse_filter = Control.MOUSE_FILTER_STOP
		_reforms_button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if enabled else Control.CURSOR_ARROW
		var tip := str(government.get("tooltip", ""))
		if tip.is_empty() and not enabled:
			tip = GameSession.assets.localisation_source("GOTO_GOVERNMENT_REFORM_VIEW_DESC")
		GameSession.ui_tooltip_manager.set_text_tooltip(_reforms_button, tip)
	if _reforms_disabled_art != null:
		_reforms_disabled_art.visible = not enabled
	if _reforms_bar != null:
		var permille: Variant = government.get("progress_ratio_permille")
		var ratio := 0.0
		if permille != null:
			ratio = clampf(float(permille) / 1000.0, 0.0, 1.0)
		elif bool(government.get("can_afford_next_tier", false)) or bool(government.get("is_last_tier", false)):
			ratio = 1.0
		_reforms_bar.visible = enabled
		_reforms_bar.max_value = 1000.0
		_reforms_bar.value = ratio * 1000.0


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


func _update_age(data: Dictionary) -> void:
	var current_age := str(data.get("current_age", ""))
	var index := clampi(int(data.get("age_index", 0)), 0, 4)
	var remaining: Variant = data.get("age_remaining_months")
	var splendor := int(data.get("splendor", 0))
	var key := [current_age, index, remaining, splendor]
	if key == _age_key:
		return
	_age_key = key
	var title := ""
	if not current_age.is_empty():
		title = GameSession.assets.localise_eu4(current_age)
		if title.is_empty():
			title = current_age
	var tip := _age_tooltip(title, data)
	if _stock:
		for name in ["button_base", "current_age_button", "age_icon", "age_title"]:
			if view.has_control(name):
				runtime.set_named_visible(name, not title.is_empty())
		if view.has_control("age_title"):
			view.set_text("age_title", title)
		if view.has_control("age_icon") and index > 0:
			view.set_sprite_frame("age_icon", index)
		if view.has_control("current_age_button"):
			var button := view.get_control("current_age_button")
			button.accessibility_name = title
			GameSession.ui_tooltip_manager.set_text_tooltip(button, tip)
	if view.has_control("open_ages_button"):
		view.set_button_text("open_ages_button", title if not title.is_empty() else GameText.label("AGE"))
		GameSession.ui_tooltip_manager.set_text_tooltip(view.get_control("open_ages_button"), tip)


func _age_tooltip(title: String, data: Dictionary) -> String:
	if title.is_empty():
		return ""
	var source := GameSession.assets.localisation_source("AGE")
	if source.is_empty():
		source = GameText.label("AGE")
	var tip := source.replace("$AGE$", title)
	var remaining: Variant = data.get("age_remaining_months")
	if remaining != null:
		var ending := GameSession.assets.localisation_source("alert_age_ending_soon_instant")
		if not ending.is_empty():
			tip += "\n" + ending.replace("$AGENAME|Y$", title).replace("$MONTH|Y$", str(int(remaining)))
	var splendor := GameSession.assets.localisation_source("CURR_SPLENDOR_AGE_TT")
	if not splendor.is_empty():
		tip += "\n" + splendor.replace("$VAL|Y$", str(int(data.get("splendor", 0))))
	return tip


func _bind_age_button() -> void:
	if view.has_control("open_ages_button"):
		view.bind_button("open_ages_button", ages_requested.emit)
	if not view.has_control("current_age_button"):
		return
	var button := view.get_control("current_age_button") as BaseButton
	if button == null:
		return
	button.disabled = false
	button.focus_mode = Control.FOCUS_ALL
	button.mouse_filter = Control.MOUSE_FILTER_STOP
	button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	view.bind_button("current_age_button", ages_requested.emit)
	var shortcut := _shortcut_from(str(button.get_meta("eu4_shortcut", "")))
	if shortcut != null:
		button.shortcut = shortcut


func _shortcut_from(raw: String) -> Shortcut:
	var parts := raw.strip_edges().split("+", true)
	if parts.is_empty():
		return null
	var key := OS.find_keycode_from_string(parts[parts.size() - 1].strip_edges())
	if key == KEY_NONE:
		return null
	var event := InputEventKey.new()
	event.keycode = key
	for modifier in parts.slice(0, parts.size() - 1):
		match modifier.strip_edges().to_lower():
			"shift":
				event.shift_pressed = true
			"ctrl", "control":
				event.ctrl_pressed = true
			"alt":
				event.alt_pressed = true
			"meta", "cmd", "command":
				event.meta_pressed = true
			_:
				return null
	var shortcut := Shortcut.new()
	shortcut.events = [event]
	return shortcut


func _update_stability(value: Variant) -> void:
	view.set_text("text_stability", "" if value == null else "%+d" % int(value))


func _update_diplomats(data: Dictionary) -> void:
	_set_envoy_count("text_diplomats", int(data.get("diplomats_available", 0)), int(data.get("diplomats_total", -1)))


func _setup_alerts() -> void:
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
		_mount_alert(alerts, alerts_parent, item)
	alerts.hide()


func _mount_alert(alerts: UiRuntime, alerts_parent: Control, item: Dictionary) -> void:
	var flag := alerts.instance_template("alerticon_window", alerts_parent)
	var banner := alerts.find_named("alerticon_banner", flag) as Button
	var icon := alerts.find_named("alerticon", flag) as TextureRect
	if banner == null or icon == null:
		flag.free()
		return
	var banner_texture := alerts.font_cache.inline_icon(item.banner)
	var icon_texture := alerts.font_cache.inline_icon(item.get("sprite", icon.get_meta("eu4_sprite")), item.get("frame", 1))
	if banner_texture == null or icon_texture == null:
		flag.free()
		return
	flag.name = item.id
	_button_picture(banner, banner_texture)
	if item.id == "disaster":
		GameSession.ui_tooltip_manager.set_text_tooltip(banner, GameSession.assets.localisation_source(item.tip))
	else:
		banner.tooltip_text = GameSession.assets.localisation_source(item.tip)
	banner.accessibility_name = GameSession.assets.localise_eu4(item.tip)
	match item.id:
		"loans":
			banner.disabled = not _toggle_economy.is_valid()
		"disaster":
			banner.disabled = not _toggle_stability.is_valid()
		_:
			banner.disabled = true
	if not banner.disabled:
		banner.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		if item.id == "loans":
			banner.pressed.connect(_open_economy)
		elif item.id == "disaster":
			banner.pressed.connect(_open_stability)
	if icon.texture == null or icon.size == icon.texture.get_size():
		icon.size = icon_texture.get_size()
	icon.texture = icon_texture
	_alert_items[item.id] = flag
	_alert_banners[item.id] = banner

func _update_alerts(data: Dictionary) -> void:
	var position_in_row := _alert_origin
	for item: Dictionary in ALERTS:
		var flag := _alert_items.get(item.id) as Control
		if flag == null:
			continue
		var path_key: String = item.path.get_slice(".", 1) if item.path.contains(".") else item.path
		var amount: Variant = data.get(path_key)
		var shown := false
		if item.get("truthy", false):
			shown = amount != null and bool(amount)
		else:
			shown = amount != null and (amount < item.threshold if item.get("below", false) else amount > item.threshold)
		flag.visible = shown
		if flag.visible:
			if item.id == "disaster":
				var tip := str(data.get("disaster_alert_tooltip", ""))
				if tip.is_empty():
					tip = GameSession.assets.localisation_source(item.tip)
				var banner := _alert_banners.get(item.id) as Control
				if banner != null:
					GameSession.ui_tooltip_manager.set_text_tooltip(banner, tip)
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
	return Array(ALIASES.get(name, []) + [name], TYPE_STRING, "", null)


func _open_economy() -> void:
	if _toggle_economy.is_valid():
		_toggle_economy.call()


func _open_stability() -> void:
	if _toggle_stability.is_valid():
		_toggle_stability.call()


func _boost_stability() -> void:
	if view.has_control("topbar_error"):
		view.set_text("topbar_error", "")
	var epoch: int = GameSession.session.get_ui_read_version().epoch
	var result := await GameSession.dispatch_command("boost_stability", {})
	if epoch != int(GameSession.session.get_ui_read_version().epoch):
		return
	if not result.get("ok", false):
		_show_error(str(result.get("error_code", "")), str(result.get("message", "")))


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
