# SPDX-License-Identifier: GPL-3.0-only
extends UiRuntime

signal close_requested
signal province_requested
signal armies_requested(ids: PackedInt64Array)
signal merge_requested(target: int, sources: PackedInt64Array)
signal country_requested(tag: String)

const SOURCE := "interface/siege.gui"
const UNKNOWN := "—"
const MORALE_SIZE := Vector2(136, 18)
const RESULT_FRAMES := {
	"STATUS_QUO": 1, "SUPPLIES_SHORTAGE": 2, "FOOD_SHORTAGE": 3,
	"WATER_SHORTAGE": 4, "BREACH": 5, "DEF_DESERT": 6, "SIEGE_DISEASE": 7,
}
const ILLUSTRATIONS := ["siege_default", "siege_native", "siege_asian", "siege_muslim", "siege_indian", "siege_polynesian"]

var available := false
var _armies := PackedInt64Array()
var _directory := ""
var _flags: UiFlagCache
var _phase_pie: Control
var _phase := 0.0
var _morale: TextureProgressBar


func setup(directory: String) -> void:
	var loaded := GameSession.assets.load_ui_document(directory, SOURCE)
	if not loaded.ok or not loaded.document.templates.has("siege"):
		return
	var document: Dictionary = loaded.document.duplicate()
	document.roots = [document.templates.siege]
	document.coordinate_space = "baseline_1080"
	responsive = true
	GameSession.ui_font_cache.use_directory(directory)
	open_spec(document, GameSession.ui_font_cache)
	show_window("siege")
	var backdrop := view.get_control("siege_attacker_bg") as TextureRect
	if backdrop == null or backdrop.texture == null:
		return
	_directory = directory
	_flags = UiFlagCache.new(GameSession.assets)
	available = true
	# 这张原版底图上方为红色守方，下方为绿色攻方。
	view.set_visible("siege_bg", false)
	backdrop.mouse_filter = Control.MOUSE_FILTER_STOP
	view.set_text("defender_title", _loc("DEFENDER"))
	view.set_text("attacker_title", _loc("ATTACKER"))
	for entry: Array in [
		["fort_def_value", "fort_def_icon", "DEFENSIVENESS"],
		["modifier_leader_value", "modifier_leader_icon", "LEADER"],
		["modifier_noblockade_value", "modifier_noblockade_icon", "BLOCKADE"],
		["attacker_attrition_value", "attacker_attrition_icon", "ATTRITION"],
	]:
		view.set_text(entry[0], UNKNOWN)
		_tooltip(entry[1], "%s: %s" % [_loc(entry[2]), UNKNOWN])
	# 当前陆军只有步兵和骑兵，炮兵人数与围城加成为零。
	view.set_text("attacker_unit3_value", "0")
	view.set_text("modifier_art_value", "0")
	_tooltip("unit_type_3", _loc("SIEGE_ATTACKER_ARTILLERY_DESC").replace("$NUM|Y$", "§Y0§!"))
	_tooltip("modifier_art_icon", _loc("SIEGEINFO_ARTILLERY").replace("$VAL$", "0"))
	for slot in ["sorties_button", "assault_button", "naval_barrage_button", "artillery_barrage_button"]:
		var action := view.get_control(slot) as Button
		action.disabled = true
		action.modulate = Color(0.55, 0.55, 0.55)
	view.bind_button("closebutton", close_requested.emit)
	view.bind_button("open_province_view", province_requested.emit)
	view.bind_button("open_unit_view", _select_armies)
	view.bind_button("merge_button", _merge_armies)
	for slot in ["attacker_shield", "defender_shield"]:
		view.bind_button(slot, _open_country.bind(slot))
	view.set_sprite_frame("unit_type_2", 2)
	view.set_sprite_frame("unit_type_3", 3)
	for slot in ["open_province_view", "open_unit_view"]:
		var button := view.get_control(slot) as Button
		var style := button.get_theme_stylebox("normal") as StyleBoxTexture
		# 原版按钮字面比底纹中心向左、向下各 1 像素。
		style.set_content_margin(SIDE_RIGHT, 2)
		style.set_content_margin(SIDE_TOP, 2)
	_tooltip("closebutton", _loc("CLOSE"))
	_tooltip("open_province_view", _loc("OPEN_PROVINCE_VIEW"))
	_tooltip("open_unit_view", _loc("OPEN_UNIT_VIEW"))
	_tooltip("modifier_roll_icon", _loc("SIEGE_BONUS_DICE"))
	_setup_meters()
	UiRuntime.WINDOW_MOTION.set_immediate(focus, false)


func present(province: Dictionary) -> void:
	var siege: Dictionary = province.siege_panel
	_armies = siege.armies
	view.set_text("label_siegename", "%s %s" % [_loc("SIEGE_OF"), province.name])
	_shield("defender_shield", siege.defender, siege.defender_name)
	_shield("attacker_shield", province.siege_besieger, province.siege_besieger_name)
	for variant in ILLUSTRATIONS:
		var art := view.get_control(variant)
		var chosen: bool = variant == siege.illustration
		art.visible = chosen
		if chosen:
			var no_walls: bool = province.fort_mothballed or province.fort_level == 0
			var slot := "siege_town_no_walls" if no_walls else "siege_town"
			view.get_control_in(art, "siege_town").visible = not no_walls
			view.get_control_in(art, "siege_town_no_walls").visible = no_walls
			var town := view.get_control_in(art, slot) as TextureRect
			town.texture = font_cache.inline_icon(str(town.get_meta("eu4_sprite")), int(province.siege_breaches) + 1)
			view.get_control_in(art, "has_assault").hide()
			view.get_control_in(art, "has_breach").visible = not no_walls and province.siege_breaches > 0
	var enough: bool = siege.enough_men
	view.set_text("regiments_needed", str(siege.required_regiments), Color.WHITE if enough else Color("f18c79"))
	var required := _loc("REGIMENTS_NEEDED").get_slice("\n", 0).replace("$VAL$", str(siege.required_regiments))
	_tooltip("regiments_needed_icon", required if enough else required + "\n" + _loc("SIEGE_TO_FEW_MEN"))
	var garrison := _count(province.garrison) if province.garrison != null else UNKNOWN
	view.set_text("garrison_value", garrison)
	_tooltip("garrison_icon", "%s: %s / %s" % [_loc("GARRISON_SIZE"), garrison, _count(province.garrison_cap)])
	view.set_text("wall_size", str(province.fort_level))
	_tooltip("fort_icon", _loc("FORT_LEVEL"))
	var infantry := _count(siege.infantry)
	var cavalry := _count(siege.cavalry)
	view.set_text("attacker_unit1_value", infantry)
	view.set_text("attacker_unit2_value", cavalry)
	_tooltip("unit_type_1", _loc("SIEGE_ATTACKER_INFANTRY_DESC").replace("$NUM|Y$", "§Y%s§!" % infantry))
	_tooltip("unit_type_2", _loc("SIEGE_ATTACKER_CAVALRY_DESC").replace("$NUM|Y$", "§Y%s§!" % cavalry))
	_morale.visible = siege.has("morale")
	var morale_readout := UNKNOWN
	if _morale.visible:
		_morale.value = siege.morale
		morale_readout = "§Y%.2f / %.2f§!" % [siege.morale_current, siege.morale_max]
	_tooltip("attacker_morale_frame", "%s: %s\n%s" % [_loc("MORALE"), morale_readout, _loc("SIEGE_MORALE_DESC")])
	_present_phase(province, siege)
	_set_action_available("open_unit_view", not _armies.is_empty())
	_set_action_available("merge_button", _armies.size() > 1)
	_tooltip("merge_button", _loc("SIEGE_MERGE_UNITS" if _armies.size() > 1 else
		"SIEGE_MERGE_UNITS_MERGED" if _armies.size() == 1 else "SIEGE_MERGE_UNITS_DEFENDER"))
	if not visible:
		show()
		UiRuntime.set_window_shown(focus, true)


func dismiss() -> void:
	if visible:
		hide()
		UiRuntime.WINDOW_MOTION.set_immediate(focus, false)
		_armies.clear()


func try_shortcut(key: Key) -> bool:
	if not visible:
		return false
	match key:
		KEY_V: province_requested.emit()
		KEY_B: _select_armies()
		KEY_G: _merge_armies()
		_: return false
	return true


func _present_phase(province: Dictionary, siege: Dictionary) -> void:
	var result: Variant = siege.result_key
	view.set_visible("defender_status", result in RESULT_FRAMES)
	if result in RESULT_FRAMES:
		view.set_sprite_frame("defender_status", int(RESULT_FRAMES[result]))
		_tooltip("defender_status", _loc(result))
	var phase_tip := _loc("SIEGE_PHASE_DESC").replace("$DAYS|Y$", "§Y%d§!" % maxi(0, province.siege_total - province.siege_days))
	phase_tip = phase_tip.replace("$PHASEDAYS|Y$", "§Y%d§!" % province.siege_total)
	_tooltip("siege_tick_pie_overlay", phase_tip)
	_phase = siege.phase
	_phase_pie.queue_redraw()
	view.set_text("modifier_progress_value", _score(province.siege_status))
	view.set_text("modifier_fort_value", _score(-province.fort_level))
	view.set_text("modifier_breach_value", _score(province.siege_breaches))
	view.set_text("modifier_roll_value", UNKNOWN if province.siege_roll == null else str(province.siege_roll))
	_tooltip("modifier_progress_icon", _loc("SIEGEINFO_HISTORY").replace("$VAL$", str(province.siege_status)))
	_tooltip("modifier_fort_icon", _loc("SIEGEINFO_FORTLEVEL").replace("$VAL$", str(province.fort_level)))
	_tooltip("modifier_breach_icon", _loc("SIEGEINFO_BREACH").replace("$VAL$", str(province.siege_breaches)))
	view.set_text("siege_chance_value", "%d%%" % siege.chance, Color("279f2f"))
	_tooltip("siege_chance_icon", _loc("SIEGE_PERCENTAGE").replace("$VALUE$", str(siege.chance)))


func _setup_meters() -> void:
	var chart := view.get_control("siege_tick_pie_overlay")
	_phase_pie = Control.new()
	_phase_pie.position = Vector2(9, 5)
	_phase_pie.size = Vector2(40, 40)
	_phase_pie.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_phase_pie.show_behind_parent = true
	_phase_pie.draw.connect(_draw_phase)
	chart.add_child(_phase_pie)
	for side: String in ["defender", "attacker"]:
		var slot := view.get_control(side + "_morale") as TextureRect
		slot.texture = null
		var neutral := ColorRect.new()
		neutral.color = Color("384048")
		neutral.size = MORALE_SIZE
		neutral.mouse_filter = Control.MOUSE_FILTER_IGNORE
		slot.add_child(neutral)
		view.set_text(side + "_morale_text", _loc("MORALE"))
	_tooltip("defender_morale_frame", "%s: %s" % [_loc("MORALE"), UNKNOWN])
	var art := GameSession.assets.resolve_eu4_sprite("GFX_combat_morale")
	_morale = TextureProgressBar.new()
	_morale.step = 0.0
	_morale.max_value = 1.0
	_morale.texture_under = font_cache.texture_from_path(str(art.get("absolute_path_2", "")))
	_morale.texture_progress = font_cache.texture_from_path(str(art.get("absolute_path_1", "")))
	_morale.nine_patch_stretch = true
	_morale.size = MORALE_SIZE
	_morale.mouse_filter = Control.MOUSE_FILTER_IGNORE
	view.get_control("attacker_morale").add_child(_morale)


func _draw_phase() -> void:
	var center := Vector2(20, 20)
	_phase_pie.draw_circle(center, 20, Color("808080"), true, -1.0, true)
	if _phase > 0.0:
		var points := PackedVector2Array([center])
		for i in 33:
			points.append(center + Vector2.from_angle(-PI / 2.0 + TAU * _phase * i / 32.0) * 20.0)
		_phase_pie.draw_colored_polygon(points, Color("00ff00"))


func _shield(slot: String, tag: String, title: String) -> void:
	var button := view.get_control(slot) as Button
	if button.get_meta("country", "") != tag:
		button.set_meta("country", tag)
		var texture := _flags.get_flag(_directory, tag)
		if texture != null:
			var style := StyleBoxTexture.new()
			style.texture = texture
			button.custom_minimum_size = texture.get_size()
			button.size = texture.get_size()
			for state in ["normal", "hover", "pressed", "disabled", "focus"]:
				button.add_theme_stylebox_override(state, style)
		button.visible = texture != null
	_tooltip(slot, title)


func _set_action_available(slot: String, allowed: bool) -> void:
	var button := view.get_control(slot) as Button
	button.disabled = not allowed
	button.modulate = Color.WHITE if allowed else Color(0.62, 0.62, 0.62)


func _open_country(slot: String) -> void:
	country_requested.emit(str(view.get_control(slot).get_meta("country", "")))


func _select_armies() -> void:
	if not _armies.is_empty():
		armies_requested.emit(_armies)


func _merge_armies() -> void:
	if _armies.size() > 1:
		merge_requested.emit(_armies[0], _armies.slice(1))


func _tooltip(slot: String, text: String) -> void:
	var target := view.get_control(slot)
	if target is not BaseButton:
		target.mouse_filter = Control.MOUSE_FILTER_STOP
	GameSession.ui_tooltip_manager.set_text_tooltip(target, text.strip_edges(), "")


func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)


static func _score(value: int) -> String:
	return "+%d" % value if value > 0 else str(value)


static func _count(value: int) -> String:
	var digits := str(value)
	for index in range(digits.length() - 3, 0, -3):
		digits = digits.insert(index, ",")
	return digits
