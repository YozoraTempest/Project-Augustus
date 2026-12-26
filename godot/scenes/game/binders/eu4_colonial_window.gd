# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const SOURCE := "interface/colonisationpanel.gui"
const Progress := preload("res://ui/runtime/ui_progress.gd")
const Dialog := preload("res://scenes/save/stock_dialog.gd")
const UNSUPPORTED := [
	"select_minority_culture_window", "migrate_tribe_button", "settle_tribe_button",
	"add_tribal_land_button", "siberian_frontier",
]

var _administration := preload("res://scenes/game/binders/administration_actions.gd").new()
var _city: TextureProgressBar
var _journey: TextureProgressBar
var _action: Callable
var _recall := false
var _confirmation: Window
var _warning: String
var ui: UiRuntime
var view: UiView
var _directory: String
var _flags: UiFlagCache
var _province_id := 0
var _modifier_data: Array


func open(directory: String, parent: Control, close: Callable, action: Callable) -> bool:
	_directory = directory
	_action = action
	_flags = UiFlagCache.new(GameSession.assets)
	ui = UiRuntime.new()
	ui.responsive = true
	parent.add_child(ui)
	if not ui.open(directory, SOURCE, GameSession.assets, GameSession.ui_font_cache, "colonisationpanel"):
		ui.queue_free()
		return false
	ui.show_window("colonisationpanel")
	ui.focus.hide()
	view = ui.view
	view.get_control("background").mouse_filter = Control.MOUSE_FILTER_STOP
	for name: String in UNSUPPORTED:
		view.set_visible(name, false)
	view.get_control_in(view.get_control("no_colonist_window"), "tribal_owner").set_visible(false)
	# Both envoy windows declare buttons at the same positions. Keep the pair
	# that also permits abandoning a colony with a resident colonist.
	view.set_visible("cancel_colonist", false)
	view.set_visible("goto_home_province", false)
	_city = Progress.attach(_icon("city_progress"), ui.font_cache)
	_city.max_value = 1000
	_journey = Progress.attach(_icon("colonist_progress"), ui.font_cache)
	view.bind_button("close_button", close)
	view.set_tooltip("close_button", _loc("CLOSE"))
	view.bind_button("send_colonist", _send_or_recall)
	view.bind_button("abandon_colony", _confirm_abandon)
	return true


func _send_or_recall() -> void:
	_action.call("recall_colonist" if _recall else "send_colonist", {})


func _confirm_abandon() -> void:
	if is_instance_valid(_confirmation): return
	var id := _province_id
	var confirm := func() -> void:
		if id == _province_id and ui.focus.is_visible_in_tree():
			var epoch: int = GameSession.session.get_ui_read_version().epoch
			await _action.call("abandon_colony", {})
			if epoch == GameSession.session.get_ui_read_version().epoch and GameSession.session.get_committed_province_owner(id).is_empty():
				GameSession.ui_feedback.play_cue("burn_colony")
	var title := _loc("ABANDON_MERCHANT")
	_confirmation = Dialog.open(ui, title, _warning, confirm)
	if _confirmation == null:
		var dialog := ConfirmationDialog.new()
		_confirmation = dialog
		dialog.title = title
		dialog.dialog_text = _warning
		dialog.ok_button_text = _loc("OK")
		dialog.cancel_button_text = _loc("CANCEL")
		ui.add_child(dialog)
		dialog.confirmed.connect(confirm)
		dialog.visibility_changed.connect(func() -> void:
			if not dialog.visible: dialog.queue_free())
		dialog.popup_centered()


func _company() -> void:
	_administration.company(ui.focus, view, ui.focus, _province_id, _company)


func _present_envoy(colony: Dictionary) -> void:
	_recall = colony.can_recall
	_warning = colony.abandon_tooltip
	view.set_visible("present_envoy_window", _recall)
	for name in ["time_banner", "time_icon", "time_label", "time_value", "chance_banner", "chance_icon", "chance_label", "chance_value"]:
		view.set_visible(name, not _recall)
	var chance := "%.2f%%" % colony.placement_chance_percent
	view.set_text("time_value", colony.time_text)
	view.set_text("chance_value", chance if colony.in_progress else "—")
	view.set_text("growth_value", "+%d" % colony.annual_growth)
	view.set_text("growth_chance_value", chance)
	_city.value = colony.population
	if _recall:
		var traveling: bool = colony.colonist_state == "traveling"
		var status: String = colony.colonist_text
		view.set_text("colonist_name", status.get_slice("\n", 0))
		view.set_text("num_of_colonist", status.get_slice("\n", 1) if traveling else chance)
		_journey.max_value = colony.travel_days if traveling else _city.max_value
		_journey.value = colony.elapsed_days if traveling else _city.value
	view.set_button_text("send_colonist", _loc("RECALL" if _recall else "SEND"))
	view.set_disabled("send_colonist", not (_recall or colony.can_send))
	view.set_disabled("abandon_colony", not colony.can_abandon)
	var tooltip := GameSession.ui_tooltip_manager
	tooltip.set_text_tooltip(view.get_control("send_colonist"), colony.send_tooltip)
	tooltip.set_text_tooltip(view.get_control("abandon_colony"), _warning)
	for name in ["growth_label", "growth_value", "city_progress"]:
		tooltip.set_text_tooltip(view.get_control(name), colony.growth_tooltip)
	for name in ["growth_chance_label", "growth_chance_value", "chance_value"]:
		tooltip.set_text_tooltip(view.get_control(name), colony.chance_tooltip)


func present(province: Dictionary, colony: Dictionary) -> void:
	var resource := view.get_control("resource_icon")
	var tooltip := GameSession.ui_tooltip_manager
	if _province_id != province.id:
		dismiss_tooltip()
		_province_id = province.id
	_company()
	view.set_text("province_name", province.name)
	for pair in [["tax_base_value", "base_tax"], ["prod_base_value", "base_production"],
			["mp_base_value", "base_manpower"], ["development_value", "development"]]:
		view.set_text(pair[0], _number(province.get(pair[1])))
	var terrain := _icon("province_terrain")
	terrain.texture = ui.font_cache.texture_for("GFX_colony_terrain_" + str(province.get("terrain_key", "")))
	terrain.visible = terrain.texture != null
	var in_progress: bool = colony.in_progress
	view.set_visible("no_colonist_window", not in_progress)
	view.set_visible("colonist_window", in_progress)
	view.set_visible("controller_window", in_progress)
	var region: String = colony.get("region_name") if colony.get("region_name") != null else ""
	view.set_text_in_any(view.get_control("no_colonist_window"), ["region_text"], region)
	_present_envoy(colony)
	var devastation: Variant = colony.get("devastation_percent")
	view.set_text("devastation_value", "—" if devastation == null else "%g%%" % float(devastation))
	if in_progress:
		view.set_text("culture_type", _number(province.get("culture")))
		view.set_text("population_label", "%s: %d/%d" % [_loc("LEDGER_POPULATION"), colony.population, _city.max_value])
		var controller_window := view.get_control("controller_window")
		view.set_control_text(view.get_control_in(controller_window, "tribal_owner"), str(province.get("owner_name", "")))
		view.set_control_text(view.get_control_in(controller_window, "region_text"), region)
		view.set_text("unrest_value", _number(province.get("unrest")))
		var shield := view.get_control_in(controller_window, "controller_shield") as Button
		var tag: Variant = province.get("controller") if province.get("controller") != null else province.owner
		var flag := _flags.bind_button(shield, _directory, str(tag), shield.get_meta("eu4_sprite"))
		shield.visible = flag != null
		if flag != null:
			UiFlagCache.fit_host(shield, flag)
	var faith := int(province.get("religion_icon") if province.get("religion_icon") != null else 0)
	view.set_visible("religion_icon", faith > 0)
	if faith > 0:
		view.set_sprite_frame("religion_icon", faith)
		view.set_tooltip("religion_icon", str(province.get("religion", "")))
	var good: Variant = province.get("trade_good_frame")
	var unknown: bool = good == null or good == colony.unknown_trade_good_frame
	if unknown: good = colony.unknown_trade_good_frame
	resource.visible = good != null
	if resource.visible:
		view.set_sprite_frame("resource_icon", int(good))
		tooltip.set_text_tooltip(resource, _loc("unknown") if unknown else str(province.trade_good), colony.resource_tooltip if unknown else "")
	view.set_visible("strait_indicator", colony.get("has_strait", false))
	_present_modifiers(colony.get("modifiers", []))
	var natives: Variant = colony.get("native_population")
	view.set_text("natives_value", _number(natives))
	var portrait := int(colony.native_portrait_frame) if colony.native_portrait_frame != null else 0
	var has_portrait: bool = natives != null and natives > 0 and portrait > 0
	view.set_visible("natives_icon", has_portrait)
	if has_portrait:
		view.set_sprite_frame("natives_icon", portrait)
	_present_native_rating("aggressiveness", colony.get("native_aggressiveness"))
	_present_native_rating("ferocity", colony.get("native_ferocity"))


func dismiss_tooltip() -> void:
	_administration.dismiss()
	if is_instance_valid(_confirmation): _confirmation.hide()
	GameSession.ui_tooltip_manager.end_hover(view.get_control("resource_icon"))


func _present_modifiers(modifiers: Array) -> void:
	if _modifier_data == modifiers:
		return
	_modifier_data = modifiers
	var box := UiListController.replace_contents(view.get_control("modifiers"))
	for item: Dictionary in modifiers:
		var sprite: String = item.get("sprite", "")
		if sprite.is_empty(): continue
		var texture := ui.font_cache.texture_for(sprite)
		if texture == null: continue
		var icon := TextureRect.new()
		icon.texture = texture
		box.add_child(icon)
		GameSession.ui_tooltip_manager.set_text_tooltip(icon, item.name)


func _present_native_rating(name: String, rating: Variant) -> void:
	var count := int(rating) if rating != null else 0
	var box := view.get_control(name + "_box") as HBoxContainer
	if UiListController.generated_rows(box).size() == count: return
	UiListController.replace_contents(box)
	if count <= 0: return
	for index in count:
		var entry := ui.instance_template(name + "_window", box)
		if entry != null:
			entry.custom_minimum_size = entry.size
	UiListController.fit_template_overlap(box, null)
	var reflow := UiListController.fit_template_overlap.bind(box, null)
	if not box.resized.is_connected(reflow):
		box.resized.connect(reflow)


func _icon(name: String) -> TextureRect:
	return view.get_control(name) as TextureRect


static func _number(value: Variant) -> String:
	return "—" if value == null else str(value)


static func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)
