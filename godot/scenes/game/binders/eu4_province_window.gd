# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const UiValue := preload("res://ui/runtime/ui_value.gd")
const Revolution := preload("res://scenes/game/binders/eu4_revolution.gd")
var _revolution: Revolution
const SOURCE := "interface/provinceview.gui"
const COMPACT_BACKGROUNDS := ["provinceview_bg", "provinceview_foreign_bg"]
const LARGE_BACKGROUNDS := ["provinceview_bg_large", "provinceview_foreign_bg_large"]
const Institutions := preload("res://scenes/game/binders/eu4_province_institutions.gd")
const ParliamentSeat := preload("res://scenes/game/binders/eu4_parliament_seat.gd")
const Buildings := preload("res://scenes/game/binders/eu4_province_build_menu.gd")
const STOCK_GLOW := preload("res://ui/runtime/ui_stock_glow.gd")
const Chronicle := preload("res://scenes/game/binders/province_chronicle.gd")
const HudChanges := preload("res://scenes/game/hud_changes.gd")
signal province_requested(id: int)
signal claim_requested(id: int, tag: String)
signal owner_requested(tag: String)
signal shipyard_requested(id: int)
signal recruitment_requested(id: int)
signal construction_failed(message: String)
signal area_highlight_changed(members: PackedInt64Array)
# 只组装省份页使用的原版分支。
const CONTENT := {
	"provinceview": "provinceview_bg provinceview_foreign_bg provinceview_bg_large provinceview_foreign_bg_large trade_icon military_icon province_terrain top_section_window province_window state_window buildings_window history_window institution_icon institutions_window",
	"top_section_window": "province_tab_button states_tab_button province_banner_foreign province_banner provincename capitalname area_name region_name move_capital move_trade_port add_parliament have_parliament have_capital have_trade_port history close_button",
	"province_window": "trade_company_icon trade_company_button tax_base_increase_button tax_base_exploit_button tax_base_value prod_base_increase_button prod_base_exploit_button prod_base_value mp_base_increase_button mp_base_exploit_button mp_base_value development_icon development_value tax tax_value production production_value total total_value religion_title religion bad_religion_icon religion_button religion_icon claims_title add_core_button abandon_core_button claim_province_button cores_box progress_bar_window unrest_title unrest_value local_autonomy_title local_autonomy_value inc_autonomy_button dec_autonomy_button culture_title change_culture_button culture build_landunit_button build_merc_button build_navy_button occupied_by transfer_occupation_button occupied_by_shield sailor sailor_value manpower manpower_value supply supply_value warscore_icon warscore_value no_building_fort maintenance_icon fort_maintenance_checkbox defensiveness_icon garrison_value building_fort fort_number tradepower tradepower_value tradevalue tradevalue_value goodsproduced goodsproduced_value resource_icon resource_price_value resource_price_gold queue_window foreign_province_window buildings_button tradegoods_province_window hre_button",
	"progress_bar_window": "mutually_progress_frame mutually_progress mutually_progress_icon mutually_cancel",
	"state_window": "make_state is_territory states_view_bg state_name income_label income_value governing_capacity_label governing_capacity_value prosperity_progress_frame prosperity edict_overlay edict_icon current_edict view_edicts_button is_state concentrate_development centralize_state abandon_state core_all stateviews_listbox sort_state_core sort_state_devastation sort_state_province_name sort_state_shield sort_state_development sort_state_religion sort_state_province_culture sort_state_unrest sort_state_fort provinces_listbox",
	"state_province_entry": "trade_company_icon core_status name name_overlay owner development religion culture sp_unrest fort_level sp_devastation",
	"building_progress_entry": "building required_development building_progress building_currentlybuilding building_canbuild",
	"foreign_province_window": "shield country_name demographics_header military_header trade_header miltech_icon miltech_value button_diploaction",
	"natives_buildings_window": "province_values_window",
	"natives_buildings_window_large": "province_values_window",
	"buildings_window": "natives_buildings_window natives_buildings_window_large great_projects_window general_buildings_window province_values_window building_close_button select_building select_building_large",
	"select_building": "background back_button window_title list1",
	"select_building_large": "background back_button window_title list1",
	"general_buildings_window": "provinceview_building_bg province_improvements_label center_of_trade_button center_of_trade_icon",
	"province_values_window": "center_of_revolution center_of_revolution_label spreading_to_provinces_label spreading_revolution_label spreaded_revolution_label revolution_spread revolution_progress revolution_progress_frame revolution_progress_label province_values_label naval_forcelimit_icon naval_forcelimit_value land_forcelimit_icon land_forcelimit_value province_governing_cost_icon capacity_value build_allowed_icon build_allowed_value build_cost_modifier_icon build_cost_modifier build_time_modifier_icon build_time_modifier",
	"great_projects_window": "great_projects_window_bg header_label great_projects_list",
	"great_project_entry": "great_project_pic name_label progress_bar_window build_upgrade_button tier_0_icon tier_1_icon tier_2_icon tier_3_icon",
}
const DYNAMIC := {
	"tax_base_value":"base_tax", "prod_base_value":"base_production", "mp_base_value":"base_manpower",
	"development_value":"development", "provincename":"name", "capitalname":"city_name",
	"area_name":"area_name", "region_name":"region_name", "country_name":"owner_name",
	"culture":"culture", "religion":"religion", "supply_value":"supply_limit",
	"garrison_value":"garrison", "fort_number":"fort_level", "manpower_value":"local_manpower",
}
var mounted := false
var _shortcuts: Dictionary = {}
var institutions: Institutions
var ui: UiRuntime
var directory: String
var view: UiView
var flags: UiFlagCache
var _last_decor: Array
var _buildings: Buildings
var chronicle := Chronicle.new()
var _war_hover: Control
var _core_progress_window: Control
var _core_progress: TextureProgressBar
var _progress_active := false
var _occupation_caption := ""
var _capital_actions := preload("res://scenes/game/binders/capital_actions.gd").new()
var _current: Dictionary
var _military_level: Variant
var _show_site_upgrade := false
var _state_open := false
var _buildings_open := true
var _institutions_open := false
var _area_data: Array = []
var _admin := preload("res://scenes/game/binders/administration_actions.gd").new()
var _admin_rows := {}
var _area_members := PackedInt64Array()
var _backgrounds := PackedStringArray()
var _available_backgrounds := PackedStringArray()
var _marker_offsets: Dictionary[Control, Vector2] = {}
var _sort_column := "development"
var _descending := true
var _action := Callable()
var _seat: ParliamentSeat
const AREA_COLUMNS := {
	"sort_state_core": "player_core",
	"sort_state_province_name": "name", "sort_state_shield": "owner", "sort_state_development": "development",
	"sort_state_religion": "religion", "sort_state_province_culture": "culture", "sort_state_unrest": "unrest", "sort_state_fort": "fort_level",
}

func open(root: String, runtime: UiRuntime, supplied: Dictionary = {}) -> bool:
	if root.is_empty():
		return false
	var document := supplied.duplicate()
	if document.is_empty():
		var loaded := GameSession.assets.load_ui_document(root, SOURCE)
		if not loaded.ok:
			return false
		document = loaded.document.duplicate()
	var roots: Array = []
	var has_panel := false
	for spec: Dictionary in document.roots:
		if spec.name == "provinceview":
			roots.append(_branch(spec))
			has_panel = true
		elif str(spec.source_type).to_lower() == "positiontype":
			roots.append(spec)
	if not has_panel:
		return false
	GameSession.ui_font_cache.use_directory(root)
	for panel: Dictionary in roots:
		if panel.name != "provinceview": continue
		for child: Dictionary in panel.children:
			if (child.name in LARGE_BACKGROUNDS or child.name in COMPACT_BACKGROUNDS) and GameSession.ui_font_cache.texture_for(str(child.style.sprite)) != null:
				_available_backgrounds.append(child.name)
		if not _has_background_pair(LARGE_BACKGROUNDS) and not _has_background_pair(COMPACT_BACKGROUNDS):
			return false
	document.roots = roots
	var templates := {}
	for key in ["province_institution_entry", "great_project_entry", "building_progress_entry", "new_buildings_entry2", "state_province_entry", "pasha_state_view", "janissaries_state_view"]:
		if document.templates.has(key): templates[key] = _branch(document.templates[key])
	var history_row := Chronicle.template(root)
	if not history_row.is_empty():
		templates[Chronicle.TEMPLATE] = history_row
	document.templates = templates
	document.coordinate_space = "baseline_1080"
	document.id = SOURCE
	ui = runtime
	directory = root
	flags = UiFlagCache.new(GameSession.assets)
	ui.responsive = true
	ui.open_spec(document, GameSession.ui_font_cache)
	ui.show_window("provinceview")
	view = ui.view
	_revolution = Revolution.new()
	ui.add_child(_revolution)
	_revolution.setup_province(view)
	ui.layout_resolution_changed.connect(_apply_resolution)
	_apply_resolution(ui.layout_resolution)
	chronicle.setup(ui, not history_row.is_empty())
	_present_occupation("")
	# 原版将红光铺在按钮下面，由按钮遮住中间，只露出边缘。
	var religion_glow := view.get_control("bad_religion_icon")
	if religion_glow != null:
		religion_glow.hide()
		STOCK_GLOW.linear(religion_glow, func(alpha: float) -> void: religion_glow.self_modulate.a = alpha, 0.2, 0.75)
	for key in _available_backgrounds + PackedStringArray(["great_projects_window_bg", "states_view_bg"]):
		view.get_control(key).mouse_filter = Control.MOUSE_FILTER_STOP
	view.get_control_in(view.get_control("general_buildings_window"), "provinceview_building_bg").mouse_filter = Control.MOUSE_FILTER_STOP
	# 原脚本的示例数字不属于任何省份。尚无模拟数据的栏位用短横线。
	for key in ["sailor_value", "tradepower_value", "naval_forcelimit_value", "land_forcelimit_value", "capacity_value", "build_allowed_value", "build_cost_modifier", "build_time_modifier"]:
		view.set_text(key, "—")
	for branch in ["natives_buildings_window", "natives_buildings_window_large"]:
		if view.has_control(branch):
			view.set_visible(branch, false)
	view.set_visible("state_window", false)
	view.set_visible("tradegoods_province_window", false)
	# 州背景和省份标题使用同一区域，只有标签和关闭按钮应留在州页上方。
	var header := view.get_control("top_section_window")
	header.get_parent().move_child(header, -1)
	_core_progress_window = view.get_control_in(view.get_control("province_window"), "progress_bar_window")
	_core_progress = Buildings.attach_progress(view.get_control("mutually_progress"), ui.font_cache)
	if _core_progress != null:
		_core_progress.max_value = 1000
		_core_progress.mouse_filter = Control.MOUSE_FILTER_PASS
	_core_progress_window.hide()
	mounted = true
	return true

func background_names() -> PackedStringArray:
	return _backgrounds

func _has_background_pair(names: Array) -> bool:
	return names[0] in _available_backgrounds and names[1] in _available_backgrounds

func _apply_resolution(resolution: Vector2) -> void:
	var has_large := _has_background_pair(LARGE_BACKGROUNDS)
	var has_compact := _has_background_pair(COMPACT_BACKGROUNDS)
	# 原版省份首部和建造候选页按同一个高度分界。
	var large := has_large and (Buildings.fits_large(view, resolution.y) or not has_compact)
	_backgrounds = PackedStringArray(LARGE_BACKGROUNDS if large else COMPACT_BACKGROUNDS)
	_place_marker("top_section_window", "top_section_position_big" if large else ("top_section_position_small" if not has_large else ""))
	_place_marker("history", "" if large else "top_section_lowres_history_pos")
	_place_marker("state_window", "" if large else "state_view_lowres_pos")
	for label in ["tax_base_value", "prod_base_value", "mp_base_value"]:
		_place_marker(label, "development_value_vertical_position_exploitable", true)
	_apply_backgrounds()
	if _buildings != null: _buildings.fit_slots_around_trade_center()

func _place_marker(name: String, marker: String, relative := false) -> void:
	var control := view.get_control(name)
	if control == null: return
	var position := ui.position_marker(marker, control, Vector2.INF)
	var offset := Vector2.ZERO
	if position.is_finite():
		var data: Dictionary = control.get_meta("ui_layout_data")
		var declared: Dictionary = data.layout.mode.position
		offset = position if relative else position - Vector2(float(declared.get("x", 0)), float(declared.get("y", 0)))
	control.position += offset - _marker_offsets.get(control, Vector2.ZERO)
	_marker_offsets[control] = offset

func _apply_backgrounds() -> void:
	var foreign: bool = _current.get("owner") != GameSession.get_player_country()
	var shown := _backgrounds[int(not _state_open and foreign)]
	for name in COMPACT_BACKGROUNDS + LARGE_BACKGROUNDS:
		var background := view.get_control(name)
		if background != null: background.visible = name == shown
	var terrain := view.get_control("province_terrain") as TextureRect
	terrain.visible = _backgrounds[0] == LARGE_BACKGROUNDS[0] and not _state_open and terrain.texture != null

func _branch(spec: Dictionary) -> Dictionary:
	var node := spec.duplicate()
	node.layout = spec.layout.duplicate()
	node.layout.mode = spec.layout.mode.duplicate()
	var children: Array = []
	var names: PackedStringArray = str(CONTENT.get(spec.name, "")).split(" ", false)
	if spec.name == "progress_bar_window" and spec.children.any(func(child: Dictionary) -> bool: return child.name == "great_project_progress"):
		names = PackedStringArray(["great_project_progress", "great_project_progress_frame"])
	for child: Dictionary in spec.children:
		if not CONTENT.has(spec.name) or child.name in names or UiBuilder.contains_scripted(child):
			children.append(_branch(child))
	node.children = children
	if node.name in ["provincename", "capitalname"]:
		node.kind = "text"
	elif node.name == "occupied_by":
		var source: String = node.style.text if node.style.text != null else ""
		_occupation_caption = GameSession.assets.localisation_source(source)
		if _occupation_caption.is_empty(): _occupation_caption = source
	elif node.name == "building_canbuild":
		# 原版把高亮声明为按钮；这里只绘制动效，不用按钮的按压和禁用着色。
		node.kind = "icon"
	elif node.name in ["great_projects_list", "provinces_listbox", "stateviews_listbox", "list1"]:
		node.kind = "list"
	elif str(node.source_type).to_lower() == "checkboxtype" and str(node.name).begins_with("build_"):
		node.kind = "button"
	if node.name == "province_window":
		# 核心化和建筑工程共用原版进度条的位置；建筑分支保留同一组布局声明。
		for child: Dictionary in children.duplicate():
			if child.name != "progress_bar_window": continue
			var construction := child.duplicate(true)
			construction.name = "construction_progress_window"
			for control: Dictionary in construction.children:
				control.name = "construction_" + str(control.name)
			children.insert(children.find(child) + 1, construction)
			break
	if node.name == "queue_window":
		for child: Dictionary in children:
			if child.name in ["demographics_header", "military_header", "trade_header"]:
				child.name = "own_" + str(child.name)
	if node.name == "tradegoods_province_window":
		for child: Dictionary in children:
			if child.name == "close_button": child.name = "close_goods"
	if node.name == "history_window":
		for child: Dictionary in children:
			if child.name == "background": child.kind = "icon"
	return node

func connect_controls(close: Callable, action: Callable) -> void:
	_action = action
	var religion_button := view.get_control("religion_button")
	if religion_button != null and str(religion_button.get_meta("eu4_shortcut", "")).is_empty():
		religion_button.set_meta("eu4_shortcut", OS.get_keycode_string(KEY_F5))
	for button: BaseButton in ui.focus.find_children("*", "BaseButton", true, false):
		button.disabled = true
		button.focus_mode = Control.FOCUS_NONE
		var shortcut := str(button.get_meta("eu4_shortcut", ""))
		if shortcut.is_empty(): continue
		var key := OS.find_keycode_from_string(shortcut)
		if key != KEY_NONE:
			if not _shortcuts.has(key): _shortcuts[key] = []
			_shortcuts[key].append(button)
	for key in ["add_core_button","mutually_cancel","inc_autonomy_button","dec_autonomy_button","fort_maintenance_checkbox","hre_button"]:
		view.set_disabled(key, false)
	if view.has_control("institutions_window"):
		institutions = Institutions.new(view, _toggle_institutions, action)
	_seat = ParliamentSeat.new(ui, action)
	_buildings = Buildings.new(ui, directory)
	_buildings.open_requested.connect(_open_building_picker)
	_buildings.close_requested.connect(close_building_picker)
	_buildings.refresh_requested.connect(_refresh_construction)
	_buildings.construction_failed.connect(construction_failed.emit)
	_connect("close_button", close)
	if view.has_control("history"):
		_connect("history", _open_history)
		view.set_tooltip("history", Chronicle.caption())
	chronicle.connect_back()
	var tips := {
		"close_button": "CLOSE", "building_close_button": "CLOSE", "build_landunit_button": "MACRO_LAND_UNITS_TAB",
		"mutually_cancel": "CANCEL_CORE_PROGRESS",
	}
	for control: String in tips:
		view.set_tooltip(control, GameSession.assets.localisation_source(tips[control]))
	_connect("shield", _request_owner)
	_connect("button_diploaction", _request_owner)
	_connect("build_navy_button", func() -> void: shipyard_requested.emit(int(_current.id)))
	_connect("build_landunit_button", func() -> void: recruitment_requested.emit(int(_current.id)))
	_connect("building_close_button", _show_buildings.bind(false))
	_connect("buildings_button", _show_buildings.bind(true))
	_connect("hre_button", _toggle_hre)
	var center := view.get_control("center_of_trade_button") as Button
	if center != null:
		center.pressed.connect(_change_trade_center.bind(true))
		center.gui_input.connect(_on_trade_center_input.bind(center))
	_present_trade_center({})
	GameSession.ui_tooltip_manager.set_text_tooltip(view.get_control("buildings_button"), str(GameSession.assets.localisation_source("LEDGER_BUILDINGS")))
	_connect("resource_icon", func() -> void:
		chronicle.close()
		close_building_picker()
		view.set_visible("tradegoods_province_window", true))
	_connect("close_goods", view.set_visible.bind("tradegoods_province_window", false))
	chronicle.visibility_changed.connect(_apply_sidebar_visibility)
	_connect("province_tab_button", _show_state.bind(false))
	_connect("states_tab_button", _show_state.bind(true))
	for key: String in AREA_COLUMNS:
		_connect(key, _sort_area.bind(AREA_COLUMNS[key]))
	_connect("claim_province_button", func() -> void: claim_requested.emit(int(_current.id), str(_current.owner)))
	for key in ["warscore_icon", "warscore_value"]:
		var control := view.get_control(key)
		control.mouse_entered.connect(func() -> void: _war_hover = control; _war_total(control))
		control.mouse_exited.connect(func() -> void:
			if _war_hover == control: _war_hover = null)

func press_shortcut(code: Key) -> bool:
	var active_tab := view.get_control("states_tab_button" if _state_open else "province_tab_button")
	var goods_open := view.get_control("tradegoods_province_window").is_visible_in_tree()
	if code == KEY_ESCAPE and chronicle.is_open():
		return chronicle.close()
	if code == KEY_ESCAPE and not goods_open and close_building_picker(): return true
	for button: BaseButton in _shortcuts.get(code, []):
		if button.disabled or not button.is_visible_in_tree() or button == active_tab: continue
		if goods_open and not view.get_control("tradegoods_province_window").is_ancestor_of(button): continue
		button.pressed.emit()
		return true
	return false

func _toggle_institutions() -> void:
	_institutions_open = not UiRuntime.is_window_shown(institutions.drawer)
	if _institutions_open:
		chronicle.close()
		close_building_picker()
		view.set_visible("tradegoods_province_window", false)
	_apply_sidebar_visibility()

func begin_slide_out() -> void:
	_capital_actions.dismiss()
	_admin.dismiss()
	_seat.clear()
	chronicle.close()
	_buildings.dismiss_confirmation()
	_war_hover = null
	GameSession.ui_tooltip_manager.end_hover_within(view.root)
	if _state_open: area_highlight_changed.emit(PackedInt64Array())

func _show_buildings(opened: bool) -> void:
	_buildings_open = opened
	_apply_sidebar_visibility()

func _open_building_picker() -> void:
	if _current.get("kind") != "land" or _state_open: return
	chronicle.close()
	GameSession.ui_tooltip_manager.end_hover_within(view.root)
	view.set_visible("tradegoods_province_window", false)
	_buildings.show_picker()
	_refresh_construction()
	_apply_sidebar_visibility()

func _open_history() -> void:
	close_building_picker()
	GameSession.ui_tooltip_manager.end_hover_within(view.root)
	view.set_visible("tradegoods_province_window", false)
	chronicle.open(province_id())

func close_building_picker() -> bool:
	if not _buildings.hide_picker(): return false
	GameSession.ui_tooltip_manager.end_hover_within(view.root)
	_show_buildings(true)
	return true

func _apply_sidebar_visibility() -> void:
	var picker_open := _buildings.picker_visible()
	var history_open := chronicle.background() != null
	var drawer_open: bool = _institutions_open and _current.get("kind") == "land" and not _state_open and not picker_open and not history_open
	if institutions != null:
		UiRuntime.set_window_shown(institutions.drawer, drawer_open)
	var overview := not _state_open and not picker_open and not drawer_open
	var overview_open := overview and _buildings_open
	view.set_visible("buildings_window", not _state_open and (overview_open or picker_open))
	for key in ["general_buildings_window", "province_values_window", "building_close_button"]:
		view.set_visible(key, overview_open)
	view.set_visible("great_projects_window", overview_open and not _current.get("great_projects", []).is_empty())
	view.set_visible("buildings_button", overview and not _buildings_open)

func _request_owner() -> void:
	if _current.get("owner") != null: owner_requested.emit(str(_current.owner))

func _connect(key: String, callback: Callable) -> void:
	view.set_disabled(key, false)
	view.bind_button(key, callback)

func province_id() -> int:
	return int(_current.get("id", 0))


func present(p: Dictionary, military_level: Variant, reset: bool) -> void:
	if _revolution != null:
		_revolution.present_province(GameSession.session.get_province_revolution(int(p.id)))
	var player := GameSession.get_player_country()
	# 观察者切换视角时，玩家国家字段也会随视角改变。
	var show_site_upgrade: bool = not player.is_empty() and p.get("owner") == player and not GameSession.is_observer()
	var site_access_changed := _show_site_upgrade != show_site_upgrade
	if not reset and not site_access_changed and _current == p and _military_level == military_level:
		_seat.present(p, _state_open)
		return
	var changed: bool = _current.get("id") != p.id
	var sites_changed: bool = changed or reset or site_access_changed or _current.get("great_projects", []) != p.get("great_projects", [])
	if changed or reset: _capital_actions.dismiss()
	_current = p
	_military_level = military_level
	_show_site_upgrade = show_site_upgrade
	if changed:
		_admin.dismiss()
		_admin_rows.clear()
		close_state()
		close_building_picker()
		_buildings_open = true
		_area_data.clear()
		GameSession.ui_tooltip_manager.end_hover_within(view.root)
		view.set_visible("tradegoods_province_window", false)
	if changed or reset:
		_refresh_administration()
		if institutions != null: institutions.present(province_id())
		chronicle.present(province_id())
	var same_faith: Variant = p.get("same_faith")
	view.set_visible("bad_religion_icon", same_faith != null and not same_faith)
	for key: String in DYNAMIC:
		var v: Variant = p.get(DYNAMIC[key])
		var value := str(v) if v != null else ""
		if key in ["manpower_value", "garrison_value"] and v != null:
			for at in range(value.length() - 3, 0, -3): value = value.insert(at, ",")
		var condition: Variant = p.get("accepted_culture") if key == "culture" else (same_faith if key == "religion" else null)
		if condition != null:
			value = UiValue.status(value, condition)
		view.set_text(key, value)
	view.set_button_text("province_tab_button", str(p.name))
	view.set_button_text("states_tab_button", str(p.get("area_name") if p.get("area_name") != null else ""))
	var owner := str(p.owner) if p.get("owner") != null else ""
	var foreign := owner.is_empty() or owner != player
	var controlled: bool = not owner.is_empty() and p.get("controller") == owner
	var occupied: bool = not controlled and p.get("controller") != null
	var land: bool = p.get("kind") == "land"
	if changed: _refresh_construction()
	if institutions != null: view.set_visible("institution_icon", land and not _state_open)
	view.set_disabled("buildings_button", not land)
	view.set_visible("foreign_province_window", foreign)
	view.set_visible("queue_window", not foreign)
	for key in ["queue_header","land_amount","land_amount_icon","naval_amount","naval_amount_icon"]:
		view.set_visible(key, controlled)
	view.set_text("land_amount", str(p.get("land_orders", 0)))
	view.set_text("naval_amount", str(p.get("ship_orders", 0)))
	view.set_visible("build_navy_button", p.get("port", false) and not occupied)
	view.set_disabled("build_navy_button", foreign or not controlled)
	for key in ["build_landunit_button","build_merc_button"]:
		view.set_visible(key, not occupied)
	_present_occupation(str(p.controller_name) if occupied else "")
	view.set_disabled("build_landunit_button", foreign or not controlled)
	view.set_disabled("states_tab_button", not p.get("area_name"))
	view.set_visible("abandon_core_button", not foreign and p.get("is_core", false))
	_apply_tabs()
	for key in ["shield","button_diploaction","miltech_icon","miltech_value"]:
		view.set_visible(key, not owner.is_empty())
	view.set_text("miltech_value", str(military_level) if military_level != null else "")
	var income: Variant = p.get("monthly_tax")
	var production: Variant = p.get("monthly_production")
	view.set_text("tax_value", _income(income))
	view.set_text("production_value", _income(production))
	view.set_text("total_value", _income(float(income) + float(production)) if income != null and production != null else "—")
	var unrest: Variant = p.get("unrest")
	view.set_text("unrest_value", _unrest(unrest))
	view.set_text("goodsproduced_value", _decimal(p.get("goods_produced")))
	view.set_text("tradevalue_value", _decimal(p.get("trade_value")))
	view.set_text("land_forcelimit_value", _decimal(p.get("land_force_limit")))
	view.set_text("resource_price_value", _decimal(p.get("trade_good_price")))
	view.set_text("tradegoods_name", str(p.trade_good) if p.get("trade_good") != null else "")
	for price in ["tradegoods_base_price_value", "tradegoods_current_price_value"]:
		view.set_text(price, _decimal(p.get("trade_good_price")))
	view.set_text("tradegoods_production_value", _decimal(p.get("goods_produced")))
	_war_cost(p)
	show_coring(p.get("coring_completes_on"), p.get("coring_progress_permille"))
	var fort := int(p.get("fort_level", 0)) > 0
	if fort:
		view.set_sprite_frame("fort_maintenance_checkbox", 1 if p.get("fort_mothballed", false) else 2)
		var fort_tip := "FORT_MAIN_DRO" if p.get("can_toggle_fort_mothball", false) else "FORT_MAIN_NONC"
		var fort_button := view.get_control("fort_maintenance_checkbox")
		var fort_source := str(GameSession.assets.localisation_source(fort_tip))
		GameSession.ui_tooltip_manager.set_text_tooltip(fort_button, fort_source)
	for key in ["fort_number","garrison_value","maintenance_icon","defensiveness_icon"]:
		view.set_visible(key, fort)
	view.set_visible("no_building_fort", not fort)
	_present_hre(p)
	if sites_changed:
		_sites(p.get("great_projects", []))
	var decor := [p.id, owner, p.get("controller"), foreign, p.get("cores", []), p.get("claims", []), p.get("building_keys", []), fort, p.get("religion_icon"), p.get("trade_good_frame")]
	if not reset and _last_decor == decor:
		return
	_last_decor = decor
	var cache := ui.font_cache
	var terrain := str(p.get("terrain_key")) if p.get("terrain_key") != null else ""
	_picture("province_terrain", cache.texture_for("GFX_combat_terrain_" + terrain) if not terrain.is_empty() else null)
	_apply_backgrounds()
	var religious: int = int(p.religion_icon) if p.get("religion_icon") != null else 0
	view.set_visible("religion_icon", religious > 0)
	if religious > 0: view.set_sprite_frame("religion_icon", religious)
	if not owner.is_empty():
		_button_shield(view.get_control("shield"), owner)
	if occupied:
		_button_shield(view.get_control("occupied_by_shield"), str(p.controller))
	var badges: Array = []
	for kind in ["cores", "claims"]:
		for tag: String in p.get(kind, []):
			badges.append({"id": kind + ":" + tag, "tag": tag, "sprite": "GFX_shield_small" if kind == "cores" else "GFX_shield_small_claim"})
	view.bind_overlapping("cores_box", badges, func(badge: TextureRect, item: Dictionary) -> void:
		badge.texture = flags.get_flag(directory, item.tag, item.sprite)
		badge.custom_minimum_size = badge.texture.get_size() if badge.texture != null else Vector2.ZERO
		badge.tooltip_text = str(GameSession.assets.localisation_source(item.tag)))
	var frame := int(p.trade_good_frame) if p.get("trade_good_frame") != null else 0
	view.set_visible("resource_icon", frame > 0)
	if frame > 0:
		view.set_sprite_frame("resource_icon", frame)
		view.set_tooltip("resource_icon", str(p.get("trade_good", "")))
	# 建筑图集自带等级数字；军事栏用没有数字的底图，单独叠加当前等级。
	_picture("building_fort", cache.texture_for("GFX_fort" if p.get("fort_building_key") else "GFX_fort0") if fort else null)


func _present_occupation(controller_name: String) -> void:
	var occupied := not controller_name.is_empty()
	view.set_text("occupied_by", _occupation_caption.replace("$WHO$", controller_name) if occupied else "")
	for key in ["occupied_by", "transfer_occupation_button", "occupied_by_shield"]:
		view.set_visible(key, occupied)


func _present_hre(p: Dictionary) -> void:
	if not view.has_control("hre_button"):
		return
	var land: bool = p.get("kind") == "land"
	var owner: Variant = p.get("owner")
	var available: bool = land and owner != null and not str(owner).is_empty()
	view.set_visible("hre_button", available)
	if not available:
		return
	var frame := 1
	if bool(p.get("hre", false)):
		frame = 2
	elif bool(p.get("can_toggle_hre", false)):
		frame = 3
	if bool(p.get("hre_is_emperor", false)):
		frame = 4
	var button := view.get_control("hre_button")
	if button != null and button.has_meta("eu4_sprite_sheet"):
		view.set_control_frame(button, frame)
	var enabled := bool(p.get("can_toggle_hre", false))
	view.set_disabled("hre_button", not enabled)
	if button != null:
		GameSession.ui_tooltip_manager.set_text_tooltip(button, str(p.get("hre_tooltip", "")))


func _toggle_hre() -> void:
	if _current.is_empty() or not bool(_current.get("can_toggle_hre", false)):
		return
	if not _action.is_valid():
		return
	_action.call("set_province_in_hre", {"join": not bool(_current.get("hre", false))})


func show_coring(completes: Variant, progress: Variant) -> void:
	_progress_active = completes != null
	UiRuntime.set_window_shown(_core_progress_window, _progress_active)
	_buildings.show_project(not _progress_active)
	if completes == null or _core_progress == null:
		return
	_core_progress.value = float(progress)
	view.set_sprite_frame("mutually_progress_icon", 2)
	view.set_disabled("mutually_progress_icon", true)
	var tip := str(GameSession.assets.localisation_source("TIME_UNTIL_CORE")).replace("$COUNTRY$", str(_current.owner_name)).replace("$DATE$", str(completes))
	GameSession.ui_tooltip_manager.set_text_tooltip(_core_progress, tip)
	var icon := view.get_control("mutually_progress_icon")
	GameSession.ui_tooltip_manager.set_text_tooltip(icon, tip)


func show_conversion_progress(progress: float, tip: String, details := "", missionary := false, enabled := false) -> void:
	if _core_progress == null:
		return
	_progress_active = true
	UiRuntime.set_window_shown(_core_progress_window, true)
	_buildings.show_project(false)
	_core_progress.value = progress
	view.set_sprite_frame("mutually_progress_icon", 3 if missionary else 1)
	view.set_disabled("mutually_progress_icon", not enabled)
	for control: Control in [_core_progress, view.get_control("mutually_progress_icon")]:
		GameSession.ui_tooltip_manager.set_text_tooltip(control, tip, details)
	if missionary:
		view.set_visible("mutually_cancel", enabled)
		view.set_disabled("mutually_cancel", not enabled)
		GameSession.ui_tooltip_manager.set_text_tooltip(view.get_control("mutually_cancel"), tip, details)


func _refresh_construction() -> void:
	var data := {}
	if not _current.is_empty() and _current.get("kind") == "land":
		data = GameSession.backend.get_construction_info(province_id()) if _buildings.picker_visible() else GameSession.backend.get_construction_overview(province_id())
	_buildings.present(_current, data, _current.get("owner") == GameSession.get_player_country())
	_buildings.show_project(not _progress_active)


func refresh_related(commits: Array[Dictionary], date_stamp: int, player: String, reset: bool) -> void:
	if province_id() > 0 and (reset or date_stamp != 0 or not commits.is_empty()):
		_refresh_administration()
	var institution_dirty := false
	var project_dirty := reset or (date_stamp != 0 and (_buildings.has_project() or _buildings.picker_visible()))
	var area_dirty := _state_open and (reset or _area_data.any(func(row: Dictionary) -> bool: return HudChanges.autonomy_expires(row, date_stamp)))
	var war_total_dirty := reset
	for change in commits:
		institution_dirty = institution_dirty or HudChanges.has_domain(change, Institutions.DOMAINS)
		var slots_changed := HudChanges.has_domain(change, HudChanges.CONSTRUCTION | HudChanges.PROVINCE_ECO | HudChanges.MAP_CONTROL)
		var country_modifiers := HudChanges.has_domain(change, HudChanges.MODIFIERS)
		project_dirty = project_dirty or (slots_changed and province_id() in change.provinces)
		if _buildings.picker_visible() and player in change.countries:
			project_dirty = project_dirty or HudChanges.has_domain(change, HudChanges.TREASURY | HudChanges.MODIFIERS)
		if _state_open and not area_dirty:
			if slots_changed:
				for id in _area_members:
					if id in change.provinces:
						area_dirty = true
						break
			if country_modifiers:
				area_dirty = area_dirty or _area_data.any(func(row: Dictionary) -> bool: return row.owner != null and row.owner in change.countries)
		war_total_dirty = war_total_dirty or ((slots_changed or country_modifiers) and _current.get("owner") in change.countries)
	if institution_dirty and institutions != null and province_id() > 0 and not reset:
		institutions.present(province_id())
	if project_dirty: _refresh_construction()
	if area_dirty:
		if reset:
			var members := GameSession.backend.get_area_provinces(province_id())
			if members != _area_members:
				_area_members = members
				area_highlight_changed.emit(_area_members)
		_fill_area(reset)
	if war_total_dirty and _war_hover != null and _war_hover.is_visible_in_tree(): _war_total(_war_hover)

func _present_trade_center(center: Dictionary) -> void:
	var level := int(center.get("level", 0))
	var coastal := bool(center.get("coastal", false))
	var button := view.get_control("center_of_trade_button") as Button
	var icon := view.get_control("center_of_trade_icon")
	var upgrade: bool = center.get("can_upgrade", false) and _current.get("upgrade_trade_center", {}).get("affordable", true)
	var interactive: bool = button != null and (upgrade or center.get("can_downgrade", false))
	var displayed := button if interactive or icon == null else icon
	if button != null:
		button.disabled = not interactive
		button.button_mask = MOUSE_BUTTON_MASK_LEFT if upgrade else 0
	for control: Control in [button, icon]:
		if control == null: continue
		var shown := level > 0 and control == displayed
		if shown:
			var declared: Dictionary = control.get_meta("ui_declared_layout")
			if not control.has_meta("trade_center_base_sprite"):
				control.set_meta("trade_center_base_sprite", declared.style.sprite)
			var sprite: String = control.get_meta("trade_center_base_sprite") if not coastal and level == 1 else (
				"GFX_center_of_trade_%s_%d" % ["coastal" if coastal else "inland", level])
			if declared.style.sprite != sprite:
				declared = declared.duplicate()
				declared.style = declared.style.duplicate()
				declared.style.sprite = sprite
				control.set_meta("ui_declared_layout", declared)
				ui._builder.apply_responsive_rules(control)
			GameSession.ui_tooltip_manager.set_text_tooltip(control, str(center.get("tooltip", "")))
		UiRuntime.set_window_shown(control, shown)
	_buildings.fit_slots_around_trade_center()

func _on_trade_center_input(event: InputEvent, button: Button) -> void:
	if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_RIGHT and event.pressed:
		button.accept_event()
		_change_trade_center(false)

func _change_trade_center(upgrade: bool) -> void:
	# 有迁都面板报价时，左键由同一套确认框提交一次。
	if upgrade and _current.has("upgrade_trade_center"):
		return
	var center: Dictionary = _current.get("trade_center", {})
	if center.get("can_upgrade" if upgrade else "can_downgrade", false):
		_action.call("change_trade_center", {"upgrade": upgrade})

func _sites(sites: Array) -> void:
	if view.has_control("great_projects_list") and ui.top_level_template("great_project_entry") != null:
		view.bind_keyed_list("great_projects_list", "great_project_entry", sites, "key", _bind_site)

func _bind_site(row: Control, site: Dictionary) -> void:
	row.custom_minimum_size = row.size
	view.set_text_in_any(row, ["name_label"], str(site.name))
	var pic := view.get_control_in(row, "great_project_pic") as TextureRect
	var tooltip := str(site.get("tooltip", ""))
	var art := ui.font_cache.texture_for("GFX_great_project_" + str(site.key))
	if pic != null and art != null: pic.texture = art
	GameSession.ui_tooltip_manager.set_text_tooltip(pic, tooltip)
	for tier in 4:
		var icon := view.get_control_in(row, "tier_%d_icon" % tier)
		if icon != null:
			icon.modulate = Color.WHITE if tier <= int(site.tier) else Color(0.38,0.38,0.38)
	var progress := float(site.get("progress", -1.0))
	var building := progress >= 0.0
	var upgrade := view.get_control_in(row, "build_upgrade_button") as Button
	if upgrade != null:
		var shown := _show_site_upgrade and not building
		upgrade.disabled = not shown or not site.get("can_upgrade", false)
		UiRuntime.set_window_shown(upgrade, shown)
		upgrade.focus_mode = Control.FOCUS_NONE
		view.bind_button_in_any(row, ["build_upgrade_button"], _upgrade_project.bind(upgrade, str(site.key)))
		GameSession.ui_tooltip_manager.set_text_tooltip(upgrade, tooltip)
	var progress_window := view.get_control_in(row, "progress_bar_window")
	if progress_window != null:
		UiRuntime.set_window_shown(progress_window, building)
	var meter := view.get_control_in(progress_window, "great_project_progress") as TextureRect
	if not building or meter == null:
		return
	var bar := meter.get_node_or_null("GreatProjectProgress") as TextureProgressBar
	if bar == null:
		bar = Buildings.attach_progress(meter, ui.font_cache)
		bar.name = "GreatProjectProgress"
		bar.max_value = 1.0
		bar.step = 0.0
	bar.value = progress
	GameSession.ui_tooltip_manager.set_text_tooltip(meter, tooltip)

func _upgrade_project(button: Button, key: String) -> void:
	if not button.disabled and button.is_visible_in_tree():
		_action.call("upgrade_great_project", {"project": key})

func _picture(key: String, texture: Texture2D) -> void:
	var icon := view.get_control(key) as TextureRect
	icon.texture = texture
	icon.visible = texture != null

func _button_shield(button: Button, tag: String) -> void:
	var texture := flags.bind_button(button, directory, tag, str(button.get_meta("eu4_sprite", ""))) if not tag.is_empty() else null
	if texture == null:
		button.hide()
		return
	Buildings.apply_dynamic_sprite_size(button, texture)
	button.show()

func _decimal(value: Variant, digits: int = 2) -> String:
	return "—" if value == null else ("%.*f" % [digits, float(value)])

func _income(value: Variant) -> String:
	if value == null: return "—"
	return UiValue.compare(_decimal(value), float(value))

func _unrest(value: Variant, percent := false) -> String:
	if value == null: return "—"
	var amount := _decimal(value, 1)
	return UiValue.compare(amount.trim_suffix(".0") + "%" if percent else amount, float(value), 0.0, true)

func _war_cost(p: Dictionary) -> void:
	var value: Variant = p.get("war_cost_milli")
	var tip := ""
	if value != null:
		var amount := float(value) / 1000.0
		view.set_text("warscore_value", "%d%%" % floori(amount))
		tip = str(GameSession.assets.localisation_source("WARSCORE_COST_VAL")).replace("$VALUE$", "%.2f" % amount) + "\n--------------\n"
		for pair in [["WARSCORE_COST_DEV", "war_cost_dev"], ["WARSCORE_COST_CAPITAL", "war_cost_capital"]]:
			if p[pair[1]] != 0:
				var cost := UiValue.positive("+%.2f" % (float(p[pair[1]]) / 1000.0))
				tip += str(GameSession.assets.localisation_source(pair[0])).replace("$VALUE$", cost)
		var demand := UiValue.positive("%d%%" % int(p.war_demand_percent))
		tip += "\n" + str(GameSession.assets.localisation_source("WARSCORE_COST_DEMAND_PROVINCE_FACTOR")).replace("$PERCENT|%=-0$", demand)
		tip += "\n\n" + str(GameSession.assets.localisation_source("WARSCORE_COST_DESC"))
	else:
		view.set_text("warscore_value", "—")
	for key in ["warscore_icon", "warscore_value"]:
		var control := view.get_control(key)
		control.mouse_filter = Control.MOUSE_FILTER_PASS
		if not control.has_meta("province_cost_tip") or control.get_meta("province_cost_tip") != tip:
			control.set_meta("province_cost_tip", tip)
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tip)
			if _war_hover == control and control.is_visible_in_tree(): _war_total(control)

func _war_total(control: Control) -> void:
	var tip: String = control.get_meta("province_cost_tip", "")
	if tip.is_empty(): return
	var tag := str(_current.owner)
	var adj := str(GameSession.assets.localisation_source(tag + "_ADJ"))
	var total := GameSession.backend.get_country_province_cost_milli(tag)
	var line := str(GameSession.assets.localisation_source("WARSCORE_COST_TOTAL")).replace("$ADJ$", adj if not adj.is_empty() else str(_current.owner_name)).replace("$VALUE$", str(floori(total / 1000.0)))
	var complete := tip + "\n\n" + line
	GameSession.ui_tooltip_manager.set_text_tooltip(control, complete)

func _show_state(opened: bool) -> void:
	if _state_open == opened or _current.is_empty(): return
	if opened: close_building_picker()
	if opened: chronicle.close()
	_admin.dismiss()
	_state_open = opened
	_apply_tabs()
	if opened:
		_area_members = GameSession.backend.get_area_provinces(int(_current.id))
		_refresh_administration()
		_fill_area()
	else:
		_area_members = PackedInt64Array()
	area_highlight_changed.emit(_area_members)

func close_state() -> void:
	if _state_open: _show_state(false)

func _present_sites() -> void:
	var port: bool = _current.get("have_trade_port", false)
	if view.has_control("have_trade_port"):
		view.set_visible("have_trade_port", not _state_open and port)
	_capital_actions.present(ui.focus, view, _current, _refresh_administration, _state_open, false)
	_present_trade_center(_current.get("trade_center", {}))
	view.set_text("tradepower_value", str(_current.get("trade_power", "—")))

func _apply_tabs() -> void:
	_seat.present(_current, _state_open)
	if institutions != null: view.set_visible("institution_icon", not _state_open and _current.get("kind") == "land")
	var foreign: bool = _current.get("owner") != GameSession.get_player_country()
	view.set_visible("state_window", _state_open)
	view.set_visible("province_window", not _state_open)
	_apply_sidebar_visibility()
	# 州贴图在红叉下预留了透明凹口，由同位置的绿色省份底图补齐卷轴。
	_apply_backgrounds()
	view.set_visible("province_banner", not _state_open and not foreign)
	view.set_visible("province_banner_foreign", not _state_open and foreign)
	for key in ["trade_icon","military_icon","provincename","capitalname","area_name","region_name"]:
		view.set_visible(key, not _state_open)
	var capital: bool = _current.get("is_country_capital", false)
	view.set_visible("have_capital", not _state_open and capital)
	_present_sites()
	if view.has_control("history"):
		view.set_visible("history", not _state_open and _current.get("kind") == "land")

func _fill_area(reset := false) -> void:
	var data: Array = []
	for id in _area_members:
		var p: Dictionary = _current if id == province_id() else GameSession.backend.get_province_info(id, false)
		if p.get("kind") == "land":
			var row := {"player_core": int(GameSession.get_player_country() in p.get("cores", []))}
			for key in ["id", "name", "owner", "development", "culture", "religion", "religion_icon", "unrest", "fort_level",
					"is_country_capital", "state_pashas", "state_janissaries", "monthly_tax", "monthly_production", "autonomy_cooldown_until"]:
				row[key] = p.get(key)
			data.append(row)
	if not reset and _area_data == data: return
	_area_data = data
	_draw_area()

func _sort_area(column: String) -> void:
	_descending = not _descending if column == _sort_column else false
	_sort_column = column
	_draw_area()

func _draw_area() -> void:
	var list := view.get_control("provinces_listbox") as ScrollContainer
	var items := UiListController.replace_contents(list.get_node("Items"))
	var income := 0.0
	var player := GameSession.get_player_country()
	var own := _area_data.any(func(p: Dictionary) -> bool: return p.get("owner") == player and not player.is_empty())
	var tag := player if own else (str(_current.owner) if _current.get("owner") != null else "")
	var capital := _area_data.any(func(p: Dictionary) -> bool: return p.get("owner") == tag and p.get("is_country_capital", false))
	var title := UiValue.highlight(str(_current.area_name))
	view.set_text("state_name", str(GameSession.assets.localisation_source("CAPITAL_STATE_OF")).replace("$NAME|Y$", title) if capital else title)
	view.set_text("governing_capacity_label", str(GameSession.assets.localisation_source("GOVERNING_CAPACITY")) + ":")
	if _admin_rows.is_empty():
		view.set_visible("is_state", capital)
	view.set_text("current_edict", str(GameSession.assets.localisation_source("NO_CURRRENT_EDICT")))
	var label := view.get_control("income_label") as RichTextLabel
	var parts := str(GameSession.assets.localisation_source("STATE_INCOME_LABEL")).split("@$OWNER$", true, 1)
	label.clear()
	label.add_text(parts[0])
	if parts.size() == 2:
		var flag := flags.get_banner(directory, tag) if not tag.is_empty() else null
		if flag != null: label.add_image(flag, 23, 14, Color.WHITE, INLINE_ALIGNMENT_CENTER)
		elif not tag.is_empty(): label.add_text(tag)
		label.add_text(parts[1])
	var panels := view.get_control("stateviews_listbox") as ScrollContainer
	var actions := UiListController.replace_contents(panels.get_node("Items"))
	for spec in [["state_pashas", "pasha_state_view", "add_pasha_button"], ["state_janissaries", "janissaries_state_view", "create_janissaries_button"]]:
		if own and _area_data.any(func(p: Dictionary) -> bool: return p.get("owner") == tag and p.get(spec[0], false)):
			var action := ui.instance_template(spec[1], actions)
			action.custom_minimum_size.y = action.size.y
			(view.get_control_in(action, spec[2]) as Button).disabled = true
	panels.visible = actions.get_child_count() > 0
	var list_size: Vector2 = list.get_meta("eu4_box")
	# 动态州行动出现时才限制省份行，避免两个可滚动区域相互遮挡。
	list.size = Vector2(list_size.x, minf(list_size.y, panels.position.y - list.position.y) if panels.visible else list_size.y)
	var rows := _area_data.duplicate()
	rows.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		var first: Variant = a.get(_sort_column)
		var second: Variant = b.get(_sort_column)
		if first == second: return a.id < b.id
		if first == null: return false
		if second == null: return true
		if _sort_column == "unrest": return float(first) > float(second) if _descending else float(first) < float(second)
		return first > second if _descending else first < second)
	for p: Dictionary in rows:
		var row := ui.instance_template("state_province_entry", items)
		row.custom_minimum_size.y = row.size.y
		for pair in [["name","name"],["development","development"],["culture","culture"],["fort_level","fort_level"]]:
			var value: Variant = p.get(pair[1])
			view.set_text_in_any(row, [pair[0]], str(value) if value != null else "—")
		view.set_text_in_any(row, ["sp_unrest"], _unrest(p.get("unrest"), true))
		view.set_text_in_any(row, ["sp_devastation"], "—")
		var admin: Dictionary = _admin_rows.get(p.id, {})
		var core := view.get_control_in(row, "core_status")
		var grade: Variant = admin.get("grade")
		core.visible = p.player_core != 0 or grade != null
		if grade != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(core, _admin.grade(grade))
			view.set_control_frame(core, 2 if grade == "territorial" else 1)
		var member := view.get_control_in(row, "trade_company_icon")
		if member != null:
			member.visible = admin.get("member", false)
		var owner := view.get_control_in(row, "owner") as Button
		_button_shield(owner, str(p.owner) if p.get("owner") != null else "")
		if owner.visible: owner.pressed.connect(owner_requested.emit.bind(str(p.owner)))
		var religion := view.get_control_in(row, "religion") as TextureRect
		religion.texture = ui.font_cache.inline_icon("GFX_icon_religion_small", int(p.religion_icon)) if p.get("religion_icon") != null else null
		var select := view.get_control_in(row, "name_overlay") as Button
		select.pressed.connect(_select_area_province.bind(int(p.id)))
		if p.owner == tag:
			for key in ["monthly_tax", "monthly_production"]:
				if p.get(key) != null: income += float(p[key])
	# 原版行模板宽度只写到中段，最后一列在模板右边；列表不能裁掉这些列。
	var width := list.size.x
	if items.get_child_count() > 0:
		for column: Control in items.get_child(0).get_children():
			width = maxf(width, column.position.x + column.size.x)
	RenderingServer.canvas_item_set_custom_rect(list.get_canvas_item(), true, Rect2(Vector2.ZERO, Vector2(width, list.size.y)))
	view.set_text("income_value", _decimal(income) + "¤" if not tag.is_empty() else "—")

func _select_area_province(id: int) -> void:
	_show_state(false)
	province_requested.emit(id)

func clear_selection() -> void:
	_capital_actions.dismiss()
	if _revolution != null:
		_revolution.clear()
	_admin.dismiss()
	_admin_rows.clear()
	chronicle.close()
	_buildings.dismiss_confirmation()
	close_state()
	close_building_picker()
	view.set_visible("bad_religion_icon", false)
	_present_occupation("")
	_seat.clear()
	_current = {}
	_apply_sidebar_visibility()
	_area_data.clear()
	_war_hover = null
	GameSession.ui_tooltip_manager.end_hover_within(view.root)


func _refresh_administration() -> void:
	var own: bool = _current.get("owner") == GameSession.get_player_country() and GameSession.is_started()
	var id := province_id() if own else 0
	_admin.company(ui.focus, view, view.get_control("province_window"), id, _refresh_administration)
	var data: Dictionary = GameSession.session.get_administration(id, "") if own else {}
	var rows: Array = data.get("provinces", [])
	var value := str(rows[0].used) if not rows.is_empty() else "—"
	var buildings := view.get_control("buildings_window")
	for panel in [buildings, view.get_control_in(buildings, "natives_buildings_window"), view.get_control_in(buildings, "natives_buildings_window_large")]:
		var values := view.get_control_in(panel, "province_values_window")
		if values != null:
			view.set_text_in_any(values, ["capacity_value"], value)
	var area := str(rows[0].area) if not rows.is_empty() and rows[0].area != null else ""
	if _state_open:
		var state: Dictionary = GameSession.session.get_administration(0, area) if not area.is_empty() else {}
		var next := {}
		for province: Dictionary in state.get("provinces", []):
			next[province.id] = province
		if next != _admin_rows:
			_admin_rows = next
			_fill_area(true)
		_present_state(state)

func _present_state(data: Dictionary) -> void:
	var state := false
	var cost := 0.0
	for row: Dictionary in _admin_rows.values():
		state = row.state
		cost += float(row.used)
	var panel := view.get_control("state_window")
	view.set_text_in_any(panel, ["governing_capacity_value"], _decimal(cost) if not _admin_rows.is_empty() else "—")
	for key: String in ["is_state", "is_territory", "make_state", "abandon_state"]:
		var slot := view.get_control_in(panel, key)
		if slot != null and (key != "is_state" or not _admin_rows.is_empty()):
			slot.visible = not _admin_rows.is_empty() and state == (key in ["is_state", "abandon_state"])
	_admin.bind(ui.focus, view.get_control_in(panel, "abandon_state" if state else "make_state") as BaseButton, data, ["set_area_status"], _refresh_administration)
	_admin.bind(ui.focus, view.get_control_in(panel, "core_all") as BaseButton, data, ["core_all"], _refresh_administration)
