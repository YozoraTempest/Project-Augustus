# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const SOURCE := "interface/colonisationpanel.gui"
const OMIT := [
	"present_envoy_window", "select_minority_culture_window", "migrate_tribe_button",
	"settle_tribe_button", "add_tribal_land_button", "trade_company_button", "trade_company_icon",
	"siberian_frontier", "city_progress", "city_progress_frame", "growth_label", "growth_value",
	"growth_chance_label", "growth_chance_value",
]
const NATIVE_PORTRAITS := {"asia": 1, "africa": 2, "oceania": 3, "north_america": 5, "south_america": 6}
const UNKNOWN_RESOURCE_FRAME := 32

var ui: UiRuntime
var view: UiView
var _directory: String
var _flags: UiFlagCache
var _province_id := 0
var _modifier_data: Array


func open(directory: String, parent: Control, close: Callable) -> bool:
	var loaded := GameSession.assets.load_ui_document(directory, SOURCE)
	if not loaded.ok:
		return false
	var document: Dictionary = loaded.document.duplicate()
	for spec: Dictionary in document.roots:
		if spec.name == "colonisationpanel":
			document.roots = [_branch(spec)]
			break
	if document.roots.size() != 1 or document.roots[0].name != "colonisationpanel":
		return false
	var templates := {}
	for name in ["aggressiveness_window", "ferocity_window"]:
		if document.templates.has(name):
			templates[name] = document.templates[name]
	document.templates = templates
	document.coordinate_space = "baseline_1080"
	_directory = directory
	_flags = UiFlagCache.new(GameSession.assets)
	ui = UiRuntime.new()
	ui.responsive = true
	parent.add_child(ui)
	ui.open_spec(document, GameSession.ui_font_cache)
	ui.show_window("colonisationpanel")
	ui.focus.hide()
	view = ui.view
	view.get_control("background").mouse_filter = Control.MOUSE_FILTER_STOP
	(view.get_control("aggressiveness_label") as RichTextLabel).autowrap_mode = TextServer.AUTOWRAP_OFF
	for name: String in ["send_colonist", "abandon_colony"]:
		var button := view.get_control(name) as Button
		button.disabled = true
		button.focus_mode = Control.FOCUS_NONE
		var style := button.get_theme_stylebox("disabled") as StyleBoxTexture
		if style != null:
			var disabled := style.duplicate() as StyleBoxTexture
			var pixels := style.texture.get_image()
			pixels.adjust_bcs(0.9, 1.0, 0.0)
			disabled.texture = ImageTexture.create_from_image(pixels)
			button.add_theme_stylebox_override("disabled", disabled)
	view.bind_button("close_button", close)
	view.set_tooltip("close_button", _loc("CLOSE"))
	view.set_sprite_frame("strait_indicator", 2)
	return true


func present(province: Dictionary, colony: Dictionary) -> void:
	var resource := view.get_control("resource_icon")
	var tooltip := GameSession.ui_tooltip_manager
	if _province_id != province.id:
		tooltip.end_hover(resource)
		_province_id = province.id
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
	view.set_text("region_text", region)
	var devastation: Variant = colony.get("devastation_percent")
	view.set_text("devastation_value", "—" if devastation == null else "%g%%" % float(devastation))
	if in_progress:
		view.set_text("culture_type", _number(province.get("culture")))
		view.set_text("population_label", "%s: %s" % [_loc("LEDGER_POPULATION"), _number(colony.get("progress"))])
		view.set_text("colony_owner_name", str(province.get("owner_name", "")))
		view.set_text("colony_region_name", region)
		view.set_text("unrest_value", _number(province.get("unrest")))
		var shield := _icon("controller_shield")
		var tag: Variant = province.get("controller", province.get("owner"))
		shield.texture = _flags.get_flag(_directory, str(tag), "GFX_shield_small") if tag != null else null
		shield.visible = shield.texture != null
		if shield.visible:
			preload("res://scenes/game/binders/eu4_province_build_menu.gd").apply_dynamic_sprite_size(shield, shield.texture)
	var faith := int(province.get("religion_icon") if province.get("religion_icon") != null else 0)
	view.set_visible("religion_icon", faith > 0)
	if faith > 0:
		view.set_sprite_frame("religion_icon", faith)
		view.set_tooltip("religion_icon", str(province.get("religion", "")))
	var good: Variant = province.get("trade_good_frame")
	if not in_progress or good == null or int(good) == UNKNOWN_RESOURCE_FRAME:
		view.set_sprite_frame("resource_icon", UNKNOWN_RESOURCE_FRAME)
		tooltip.set_text_tooltip(resource, _loc("unknown"), _resource_details(colony))
	else:
		view.set_sprite_frame("resource_icon", int(good))
		tooltip.set_text_tooltip(resource, str(province.get("trade_good", "")), "")
	var days: Variant = colony.get("travel_days")
	view.set_text("time_value", "—" if days == null else _loc("DURATION_DAYS").replace("$NUM$", "§Y%d§!" % int(days)))
	var chance: Variant = colony.get("settler_chance")
	view.set_text("chance_value", "—" if chance == null else "%.1f%%" % float(chance))
	view.set_visible("strait_indicator", colony.get("has_strait", false))
	_present_modifiers(colony.get("modifiers", []))
	var natives: Variant = colony.get("native_population")
	view.set_text("natives_value", _number(natives))
	var portrait: int = NATIVE_PORTRAITS.get(colony.get("continent_key"), 0)
	var has_portrait: bool = natives != null and natives > 0 and portrait > 0
	view.set_visible("natives_icon", has_portrait)
	if has_portrait:
		view.set_sprite_frame("natives_icon", portrait)
	_present_native_rating("aggressiveness", colony.get("native_aggressiveness"))
	_present_native_rating("ferocity", colony.get("native_ferocity"))


func dismiss_tooltip() -> void:
	GameSession.ui_tooltip_manager.end_hover(view.get_control("resource_icon"))


static func _branch(spec: Dictionary) -> Dictionary:
	var node := spec.duplicate()
	var children: Array = []
	for child: Dictionary in spec.children:
		if child.name not in OMIT and (spec.name != "no_colonist_window" or child.name != "tribal_owner"):
			children.append(_branch(child))
	node.children = children
	if spec.name == "controller_window":
		for child: Dictionary in children:
			if child.name == "region_text": child.name = "colony_region_name"
			if child.name == "tribal_owner": child.name = "colony_owner_name"
	elif spec.name == "controller_shield":
		node.kind = "icon"
	return node


func _present_modifiers(modifiers: Array) -> void:
	if _modifier_data == modifiers:
		return
	_modifier_data = modifiers
	var box := UiListController.replace_contents(view.get_control("modifiers"))
	for item: Dictionary in modifiers:
		var sprite: String = item.get("sprite", "")
		if sprite.is_empty(): continue
		var texture := ui.font_cache.texture_from_path(_directory.path_join("gfx/interface/ideas_EU4/%s.dds" % sprite))
		if texture == null: continue
		var icon := _add_icon(box, texture)
		icon.mouse_filter = Control.MOUSE_FILTER_PASS
		icon.tooltip_text = item.name


func _present_native_rating(name: String, rating: Variant) -> void:
	var count := int(rating) if rating != null else 0
	var box := view.get_control(name + "_box") as HBoxContainer
	var rows := box.get_node_or_null("GeneratedRows") as BoxContainer
	if rows != null and rows.get_child_count() == count: return
	rows = UiListController.replace_contents(box)
	if count <= 0: return
	for index in count:
		var entry := ui.instance_template(name + "_window", rows)
		if entry != null:
			entry.custom_minimum_size = entry.size
	_reflow_native_rating(rows, box)
	var reflow := _reflow_native_rating.bind(rows, box)
	rows.resized.connect(reflow)


static func _reflow_native_rating(rows: BoxContainer, box: HBoxContainer) -> void:
	var count := rows.get_child_count()
	var separation: int = box.get_meta("spacing")
	if count > 1:
		var widths := 0.0
		for item: Control in rows.get_children():
			widths += item.get_combined_minimum_size().x
		separation = mini(separation, floori((float(box.get_meta("eu4_box").x) - widths) / (count - 1)))
	if rows.get_theme_constant("separation") != separation:
		rows.add_theme_constant_override("separation", separation)


static func _add_icon(box: HBoxContainer, texture: Texture2D) -> TextureRect:
	var icon := TextureRect.new()
	icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
	icon.texture = texture
	box.add_child(icon)
	return icon


static func _resource_details(colony: Dictionary) -> String:
	var rows: Array = colony.get("trade_good_chances", []).duplicate()
	rows.sort_custom(func(a: Dictionary, b: Dictionary) -> bool: return a.chance > b.chance)
	var text := _loc("unknownDESC") + "\n\n" + _loc("TRADE_GOODS_ONMAP_UNKNOWN_1")
	for row: Dictionary in rows:
		var chance := floorf(float(row.chance) * 10.0 + 1e-9) / 10.0
		text += "\n§G%s§!: §Y%.1f%%§!" % [row.name, chance]
	var latent := PackedStringArray()
	for good: String in colony.get("latent_trade_goods", []):
		latent.append("§Y%s§!" % good)
	return text + "\n" + _loc("LATENT_TRADE_GOODS_TOOLTIP_HEADER").replace("$BODY$", "\n".join(latent))


func _icon(name: String) -> TextureRect:
	return view.get_control(name) as TextureRect


static func _number(value: Variant) -> String:
	return "—" if value == null else str(value)


static func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)
