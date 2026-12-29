# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

signal hre_requested
signal papacy_requested

const Guard := preload("res://scenes/game/binders/eu4_guard_rows.gd")
const ROOT := "macro_build_interface"
const Recruitment := preload("res://scenes/game/binders/eu4_recruitment_view.gd")
const Shipyard := preload("res://scenes/game/binders/eu4_shipyard.gd")
const Progress := preload("res://ui/runtime/ui_progress.gd")
const BuildMenu := preload("res://scenes/game/binders/eu4_province_build_menu.gd")
const ActionSheet := preload("res://scenes/game/binders/eu4_action_sheet.gd")
const TABS := {
	"land": ["land_units", "MACRO_LAND_UNITS"],
	"navy": ["navy_units", "MACRO_NAVAL_UNITS"],
	"core": ["core", "CV_BUILD_CORE", "build_core_entry"],
	"missionary": ["missionary", "ENVOY_MISSIONARY", "send_missionary_entry"],
	"autonomy": ["autonomy", "MAPMODE_LOCAL_AUTONOMY", "local_autonomy_entry"],
	"culture": ["culture", "PW_CULTURE", "change_culture_entry"],
	"building": ["buildings", "PW_BUILDINGS", "building_province_list_entry"],
	"development": ["development", "LEDGER_DEVELOPMENT", "development_entry"],
	"states": ["states", "AUG_ADMIN_STATES", "states_tab_administration_entry"],
	"diplomacy": ["diplomacy", "PW_DIPLOMACY", "macro_diplo_action_item"],
}
const HEADERS := {
	"core": ["name", "development", "overextension", "cost"],
	"missionary": ["name", "religion", "time", "mission"],
	"culture": ["name", "culture", "cost"],
	"autonomy": ["name", "autonomy", "unrest", "rebels"],
	"building": ["name", "free_slots", "trade_good", "cost", "improvement_amount", "improvement_value"],
	"development": ["name", "trade_good", "cost", "development", "autonomy",
		"tax_modifier", "tax_value", "production_modifier", "production_value", "manpower_modifier", "manpower_value"]
}
const PROJECTS := {
	"core": ["coring", "province_coreprogress_bar", "province_coreprogress_frame", "province_coreprogress_cancel"],
	"missionary": ["conversion", "missionary_progress", "missionary_progress_frame", "province_missionaryprogress_cancel"],
	"culture": ["culture_conversion", "culture_progress", "culture_progress_frame", "province_cultureprogress_cancel"]
}
const GROUPS := {"relations": "relation", "alliances": "alliance", "influence": "influence", "dynastic": "dynasty", "economic": "economy"}
const ACTIONS := {
	"send_improve_relations": "IMPROVERELATIONTITLE", "recall_diplomat": "CANCEL_IMPROVERELATIONTITLE",
	"send_insult": "INSULTTITLE", "send_scornful_insult": "SCORNFUL",
	"offer_alliance": "ALLIANCETITLE", "break_alliance": "CANCELALIANCETITLE",
	"royal_marriage": "RMTITLE", "break_royal_marriage": "BREAKRMTITLE",
	"guarantee": "GUARANTTITLE", "revoke_guarantee": "REVOKEGUARANTTITLE",
	"request_military_access": "MILACCTITLE", "cancel_military_access": "CANCELMILACCTITLE",
	"offer_military_access": "OFFERMILACCTITLE", "revoke_military_access": "REVOKEMILACCTITLE",
	"demand_vassalization": "VASSALTITLE", "release_subject": "PEACE_GRANT_INDEPENDENCE",
	"start_annexation": "ANNEXTITLE", "cancel_annexation": "CANCEL_ANNEXTITLE",
}
const COMMON := AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_MAP_CONTROL
const ECONOMY := COMMON | AugustusSession.DIRTY_PROVINCE_ECO
const MILITARY := COMMON | AugustusSession.DIRTY_TREASURY | AugustusSession.DIRTY_MANPOWER | (AugustusSession.DIRTY_MILITARY | AugustusSession.DIRTY_MERCENARIES | AugustusSession.DIRTY_LEADERS | AugustusSession.DIRTY_BLOCKADES)

var _ui: UiRuntime
var _view: UiView
var _window: Control
var _map: ProvinceMapView
var _court: Control
var _refresh_id := 0
var _flags: UiFlagCache
var _tab := "land"
var _group := "relations"
var _subject := ""
var _has_guard := false
var _sort := "name"
var _descending := false
var _filters := 0
var _by_id := {}
var _catalog := {}
var _content := ""
var _units := {}
var _grid: Control
const Commerce := preload("res://scenes/game/binders/commerce_window.gd")
var _investments: Commerce
var _directory := ""
var _admin := preload("res://scenes/game/binders/administration_actions.gd").new()
var _fallback: VBoxContainer
var _action_sheet: Control
var _targets_loading := false
var _companies_open: bool = false
var _papal_button: Button
var _papal_fallback: Button


func setup(directory: String, map: ProvinceMapView, court: Control) -> void:
	_directory = directory
	_map = map
	_court = court
	_ui = UiRuntime.new()
	_ui.responsive = true
	court.add_sibling(_ui)
	var loaded := GameSession.assets.load_ui_document(directory, "interface/macrobuildinterface_override.gui")
	var mounted := false
	if loaded.ok:
		# Like the court, use the EU4 atlas and layout adapter. All template trees stay shared.
		var document: Dictionary = loaded.document.duplicate()
		document.coordinate_space = "baseline_1080"
		GameSession.ui_font_cache.use_directory(directory)
		mounted = _ui.open_spec(document, GameSession.ui_font_cache, ROOT) and _ui.register_templates_from(directory, "interface/macrobuildinterface.gui", GameSession.assets)
	if mounted:
		_ui.show_window(ROOT)
		_window = _ui.focus
		_view = _ui.view
		_flags = UiFlagCache.new(GameSession.assets)
		_bind_window()
	else:
		if _ui.view != null: _ui.view.set_visible(ROOT, false)
		_setup_fallback()
	_action_sheet = ActionSheet.new()
	_ui.add_child(_action_sheet)
	_window.hide()
	_refresh_id = _ui.watch_refresh(_ui, _window, _matches, _refresh)
	_sync_papal_buttons()
	_map.macrobuilder_province_clicked.connect(_map_click)
	_court.visibility_changed.connect(_court_changed)


func _toggle_investments(area := "") -> void:
	if is_instance_valid(_investments):
		_investments.dismiss()
		_investments = null
		if _view != null:
			_view.set_visible("states_tab_states", _tab == "states")
			_view.set_visible("states_tab_trade_companies", false)
		return
	var host := _window
	if _view != null:
		var panel := _view.get_control("states_tab_trade_companies")
		var slot := _view.get_control_in(panel, "investments_listbox") if panel != null else null
		if slot != null:
			_view.set_visible("states_tab_states", false)
			panel.show()
			host = slot.get_node_or_null("Items") as Control
			if host == null:
				host = panel
	_investments = Commerce.new()
	var request := {"kind": "company_investments"}
	if not area.is_empty():
		request.area = area
	_investments.custom_minimum_size = Vector2(458, 460)
	_investments.open_for(host, _directory, request)
	_investments.tree_exiting.connect(_close_investments.bind(_investments))

func _close_investments(window: Commerce) -> void:
	if _investments == window:
		_investments = null
		if _view != null and is_instance_valid(_window):
			_view.set_visible("states_tab_states", _tab == "states")
			_view.set_visible("states_tab_trade_companies", false)


func _bind_state_tab(row: Control, item: Dictionary, fresh: bool) -> void:
	if not fresh:
		return
	var button := _view.get_control_in(row, "button") as Button
	var cache := _ui.font_cache
	var sprite := "GFX_macro_states_tab_" + str(item.id)
	var texture := cache.texture_for(sprite)
	if texture != null:
		var frames := maxi(1, int(cache.sprite_info(sprite).get("frames", 1)))
		for index in 4:
			button.add_theme_stylebox_override(["normal", "pressed", "hover", "disabled"][index],
				cache.frame_style(texture, frames, mini(index, frames - 1)))
	button.tooltip_text = GameText.label(item.title)
	match str(item.id):
		"states": button.pressed.connect(_switch.bind("states"))
		"trade_companies": button.pressed.connect(_toggle_investments)
		_: button.disabled = true


func _bind_window() -> void:
	if _view.has_control("tabs_gridbox") and _ui.top_level_template("tab_entry") != null:
		_view.bind_grid("tabs_gridbox", "tab_entry", [
			{"id": "states", "title": "AUG_ADMIN_STATES"},
			{"id": "edict", "title": "STATE_EDICTS"},
			{"id": "delegate_administration", "title": "DELEGATE_ADMINISTRATION"},
			{"id": "trade_companies", "title": "TRADE_COMPANY_INVESTMENTS"},
		], "id", _bind_state_tab)
	_view.get_control("background").mouse_filter = Control.MOUSE_FILTER_STOP
	for key in ["exploit_button", "recruit_mercs_button", "land_templates_button",
			"hire_mercenary_company_window", "land_template_header", "navy_template_header",
			"states_tab_states", "states_tab_edicts", "states_tab_trade_companies",
			"states_header", "exploit_header", "great_power_button",
			"improve_relations_window", "select_culture_window"]:
		_view.set_visible(key, false)
	if _view.has_control("recruit_mercs_button"):
		_view.set_disabled("recruit_mercs_button", false)
		_view.bind_button("recruit_mercs_button", _toggle_companies)
	if _view.has_control("states_button"):
		_view.set_disabled("states_button", false)
	if _view.has_control("hre_button"):
		_view.set_disabled("hre_button", false)
		_view.bind_button("hre_button", func() -> void: hre_requested.emit())
		_view.set_tooltip("hre_button", GameText.label("AUG_HUD_HRE"))
	if _view.has_control("papal_button"):
		_papal_button = _view.get_control("papal_button") as Button
		_view.bind_button("papal_button", func() -> void: papacy_requested.emit())
	for tab: String in TABS:
		var button: String = TABS[tab][0] + "_button"
		_view.bind_button(button, _switch.bind(tab))
		_view.set_tooltip(button, GameText.label(TABS[tab][1]))
	for tab: String in HEADERS:
		var header := _header(tab)
		for key: String in HEADERS[tab]:
			_view.bind_button_in_any(header, [key + "_button"], _sort_by.bind(key))
		for key in ["show_subjects", "show_subjects_title", "show_territories", "show_territories_title"]:
			var control := _view.get_control_in(header, key)
			if control != null: control.hide()
	_view.bind_button("close_button", close)
	_view.bind_button("build_troops_button", _choose.bind(""))
	_view.bind_button_in_any(_header("building"), ["close_button"], _choose.bind(""))
	_view.bind_button("can_increase_button", _filter.bind(2))
	_view.bind_button("can_decrease_button", _filter.bind(4))
	_view.bind_button("select", _toggle_cultures)
	_view.bind_button("cancel_button", _toggle_cultures)
	for group: String in GROUPS:
		_view.bind_button(group + "_button", _select_group.bind(group))
		_view.set_tooltip(group + "_button", _category(group))


func _header(tab: String) -> Control:
	return _view.get_control(("building_province_list" if tab == "building" else tab) + "_header")


func layout(extent: Vector2, factor: float) -> void:
	if _window == null: return
	var bottom := _window.position.y + _window.size.y
	_ui.fit_window(extent, minf(factor, extent.y / maxf(bottom, 1.0)))


func _court_changed() -> void:
	if _court.visible: close()


func toggle() -> void:
	if UiRuntime.is_window_shown(_window):
		close()
	else:
		_court.set_shown(false)
		_map.clear_selection()
		_sync_papal_buttons()
		UiRuntime.set_window_shown(_window, true)
		GameSession.ui_refresh.request(_refresh_id)


func close() -> void:
	if not UiRuntime.is_window_shown(_window): return
	_action_sheet.dismiss()
	_admin.dismiss()
	if is_instance_valid(_investments):
		_toggle_investments()
	_map.set_macrobuilder_overlay(PackedInt64Array())
	UiRuntime.set_window_shown(_window, false)
	GameSession.ui_feedback.play_cue("close_window")


func handle_key(event: InputEvent) -> bool:
	if _window == null or not event is InputEventKey or not event.pressed or event.echo or event.get_modifiers_mask() != 0:
		return false
	var focus := _ui.get_viewport().gui_get_focus_owner()
	if focus is LineEdit or focus is TextEdit: return false
	if event.keycode == KEY_B:
		toggle()
	elif not UiRuntime.is_window_shown(_window):
		return false
	elif event.keycode == KEY_ESCAPE:
		if _action_sheet.visible:
			_action_sheet.dismiss()
		else:
			close()
	elif event.keycode == KEY_0:
		_switch("diplomacy")
	elif event.keycode >= KEY_1 and event.keycode <= KEY_8:
		_switch(TABS.keys()[event.keycode - KEY_1])
	else:
		return false
	return true


func _switch(tab: String) -> void:
	if is_instance_valid(_investments):
		_toggle_investments()
	_admin.dismiss()
	_tab = tab
	_filters = 0
	_sort = "name"
	_descending = false
	if tab == "diplomacy":
		_select_group("relations")
	else:
		_choose("")


func _choose(subject: String) -> void:
	_companies_open = false
	_subject = subject
	if _view != null:
		_view.set_visible("select_culture_window", false)
		if _tab == "diplomacy":
			(_view.get_control("action_list") as ScrollContainer).scroll_vertical = 0
		var list := _view.get_control("content_list") as ScrollContainer
		list.scroll_vertical = 0
	GameSession.ui_refresh.request(_refresh_id)


func _filter(bit: int) -> void:
	_filters ^= bit
	GameSession.ui_refresh.request(_refresh_id)


func _sort_by(key: String) -> void:
	match key:
		"mission": key = "monthly"
		"improvement_amount": key = "improvement"
		"improvement_value": key = "return"
		_: key = key.trim_suffix("_value")
	_descending = not _descending if key == _sort else false
	_sort = key
	GameSession.ui_refresh.request(_refresh_id)


func _matches(change: Dictionary) -> bool:
	if (int(change.get("domains", 0)) & (AugustusSession.DIRTY_PAPACY | AugustusSession.DIRTY_SCRIPT)) != 0:
		return true
	var mask := ECONOMY | AugustusSession.DIRTY_MONARCH_PWR | AugustusSession.DIRTY_REBELS
	match _tab:
		"states": return true
		"land", "navy": mask = MILITARY
		"building": mask = ECONOMY | AugustusSession.DIRTY_CONSTRUCTION | AugustusSession.DIRTY_TREASURY
		"missionary": mask = ECONOMY | AugustusSession.DIRTY_TREASURY
		"diplomacy": mask = AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_MILITARY | AugustusSession.DIRTY_MODIFIERS
	return (int(change.domains) & mask) != 0


func _refresh(_change: Dictionary) -> void:
	_sync_papal_buttons()
	var units := _tab in ["land", "navy"]
	var grid := _tab == "building" and _subject.is_empty()
	if units or grid or (_tab == "culture" and (_change.get("reset", false) or _catalog.is_empty())):
		_catalog = GameSession.backend.get_macrobuilder_catalog()
		if _tab == "land":
			_catalog = _catalog.duplicate(true)
			var ids := []
			_has_guard = false
			for item: Dictionary in _catalog.land_units:
				item["id"] = str(item.kind) + ":regular"
				ids.append(item.id)
			if Guard.controlled_seat():
				for item: Dictionary in AugustusGuardView.catalog(GameSession.session):
					_has_guard = true
					item["name"] = Guard.caption(item)
					ids.append(item.id)
					for ordinary: Dictionary in _catalog.land_units:
						if ordinary.kind == item.kind:
							ordinary.in_production -= item.in_production
							break
					_catalog.land_units.append(item)
			if _content == "land" and ids != _units.keys():
				_content = ""
			if _subject not in ids:
				_subject = ""
	var rows: Array = []
	var states := PackedInt64Array()
	var tips := {}
	_targets_loading = false
	_by_id.clear()
	if _tab == "states":
		rows = _state_rows()
	elif not grid and (not units or not _subject.is_empty()):
		var result: Dictionary
		if _tab == "land" and _has_guard and Guard.controlled_seat():
			result = AugustusGuardView.provinces(GameSession.session, _subject, Guard.day())
		else:
			var subject := _subject.trim_suffix(":regular") if _tab == "land" else _subject
			result = GameSession.backend.get_macrobuilder_rows(_tab, subject, _sort, _descending, _filters)
		rows = result.get("rows", [])
		states = result.map_states
		_targets_loading = bool(result.get("loading", false))
		if _tab != "diplomacy":
			for item: Dictionary in rows:
				_by_id[item.id] = item
				tips[item.id] = _tip(item)
	if _tab == "development":
		# Keep the public state codes unchanged. Only the LUT receives a price tint.
		states = states.duplicate()
		for index in range(0, states.size(), 2):
			if states[index + 1] == 1:
				var cost := int(_by_id[states[index]].cost)
				states[index + 1] |= mini(cost, 255) << 8
	_map.set_macrobuilder_overlay(states, tips)
	if _fallback != null:
		_fallback_rows(rows)
		return
	for tab: String in TABS:
		_mark(_view.get_control(TABS[tab][0] + "_button"), tab == _tab)
	for key: String in HEADERS: _header(key).visible = key == _tab and not grid
	_view.set_text("macro_title", GameText.label(TABS[_tab][1]))
	if _tab == "culture" and not _catalog.cultures.is_empty():
		_view.set_button_text("select", _catalog.cultures[0].name)
	if _tab == "autonomy":
		_mark(_view.get_control("can_increase_button"), (_filters & 2) != 0)
		_mark(_view.get_control("can_decrease_button"), (_filters & 4) != 0)
	_view.set_visible("recruit_mercs_button", _tab == "land" and Guard.controlled_seat())
	_view.set_visible("hire_mercenary_company_window", _companies_open)
	_view.set_visible("content_list", not _companies_open and _tab not in ["diplomacy", "states"])
	_view.set_visible("states_tab_states", _tab == "states" and not is_instance_valid(_investments))
	_view.set_visible("states_header", _tab == "states")
	_view.set_visible("land_units_header", _tab == "land")
	for key in ["force_limit", "units_in_production"]: _view.set_visible(key, units)
	for key in ["diplomacy_header", "select_diplo_action_type_window", "diplomacy_target_list_window"]:
		_view.set_visible(key, _tab == "diplomacy")
	if _tab == "diplomacy":
		_diplomacy(rows)
	elif _tab == "states":
		var panel := _view.get_control("states_tab_states")
		if panel != null and _ui.top_level_template("states_tab_administration_entry") != null:
			_virtual("listbox", "states_tab_administration_entry", rows, _state_row, panel)
	elif _companies_open:
		_virtual("mercenary_company_list", "mercenary_company_entry", _company_offers(), _company_row, _view.get_control("hire_mercenary_company_window"))
	elif units or grid:
		_short_list()
	else:
		_content = ""
		_units.clear()
		_virtual("content_list", TABS[_tab][2], rows, _province_row)


func _virtual(slot: String, template: String, items: Array, binder: Callable, within: Control = null) -> void:
	var entry := _ui.top_level_template(template)
	var fetch := func(start: int, count: int) -> Array: return items.slice(start, start + count)
	_view.bind_virtual_list(slot, template, items.size(), entry.size.y, fetch, binder, 3, within)


func _append_row(host: BoxContainer, template: String) -> Control:
	var row := _ui.instance_template(template, host)
	row.custom_minimum_size = _ui.top_level_template(template).size
	return row


func _short_list() -> void:
	var host := _view.get_control("content_list").get_node("Items") as BoxContainer
	if _content != _tab:
		# Switching the schema releases the preceding virtual list and its scroll callbacks.
		_view.bind_keyed_list("content_list", "", [], "id", Callable())
		UiListController.replace_contents(host)
		_content = _tab
		_units.clear()
		if _tab == "building":
			_grid = _append_row(host, "new_buildings_entry")
			_bind_buildings()
		else:
			var kind := "land" if _tab == "land" else "naval"
			for item: Dictionary in _catalog[kind + "_units"]:
				var category := _append_row(host, "build_category_entry_" + kind)
				var label: String = item.name if _tab == "land" else GameText.label(Shipyard.TYPE_KEYS[Shipyard.KINDS.find(item.id)])
				_text(category, "title", label)
				var row := _append_row(host, "window_for_" + kind + "_units")
				var icon := _view.get_control_in(row, "icon_type") as TextureRect
				var frame: int = Recruitment.UNITS.find(item.kind) + 1 if _tab == "land" else Shipyard.FRAMES[Shipyard.KINDS.find(item.id)]
				icon.texture = _ui.font_cache.inline_icon(icon.get_meta("eu4_sprite"), frame)
				_units[item.id] = row
				_view.bind_button_in_any(row, ["build_button"], _choose.bind(item.id))
	if _tab == "building":
		_show_buildings()
	else:
		_show_units()


func _show_units() -> void:
	var land := _tab == "land"
	var kind := "land" if land else "naval"
	var limit: Dictionary = _catalog.force_limit
	var units := "%d/%d" % [limit[kind + "_used"], limit[kind + "_limit"]]
	_view.set_text("force_limit", GameText.label("MACRO_ARMY_FORCE_LIMIT" if land else "MACRO_NAVAL_FORCE_LIMIT").replace("$VAL$", units))
	var production := GameText.label("MACRO_LAND_UNIT_PRODUCTION" if land else "MACRO_NAVAL_UNIT_PRODUCTION")
	for item: Dictionary in _catalog[kind + "_units"]:
		var row: Control = _units[item.id]
		var title: String = item.get("unit", item.name)
		if land and item.get("class") == Guard.CLASS:
			title = Guard.caption(item)
		_text(row, "unit_name", title)
		_text(row, "base_cost", item.get("cost", "—"))
		_text(row, "amount", item.in_production)
		for key in ["fire_offensive", "fire_defensive", "shock_offensive", "shock_defensive", "morale_offensive", "morale_defensive"] if land else ["sailors", "trade_power", "size_value", "cannons_value", "speed_value"]:
			_text(row, key, item.get(key, "—"))
		if land:
			_text(row, "sailors", item.manpower)
			_view.get_control_in(row, "icon_sailors").hide()
		var button := _view.get_control_in(row, "build_button") as BaseButton
		_mark(button, item.id == _subject)
		GameSession.ui_tooltip_manager.set_text_tooltip(button, _tip(item))
		if land and item.get("class") == Guard.CLASS:
			continue
		var token: String = item.kind.left(3) if land else item.id
		var total: int = item.in_production
		if land and _has_guard:
			for special: Dictionary in _catalog.land_units:
				if special.kind == item.kind and special.get("class") == Guard.CLASS:
					total += special.in_production
		production = production.replace("$" + token.to_upper() + "$", str(total))
	_view.set_text("units_in_production", production.replace("$VAL$", str(limit[kind + "_in_prod"])))


func _mark(button: BaseButton, active: bool) -> void:
	button.toggle_mode = true
	button.set_pressed_no_signal(active)
	if button.get_meta("eu4_sprite_frames", 1) > 1 and button.get_meta("eu4_sprite_sheet") != null:
		_view.set_control_frame(button, 2 if active else 1)


func _bind_buildings() -> void:
	for button in _grid.get_children():
		if not button is Button: continue
		var key := str(button.get_meta("eu4_name", ""))
		if not key.begins_with("build_"): continue
		var id := key.trim_prefix("build_")
		button.pressed.connect(_choose.bind(id), CONNECT_DEFERRED)
		var overlay := _view.mount_template("building_icon_overlay", key, button)
		overlay.mouse_filter = Control.MOUSE_FILTER_IGNORE
		for layer: Control in overlay.get_children():
			layer.mouse_filter = Control.MOUSE_FILTER_IGNORE
			layer.hide()
		var sprite := GameSession.assets.resolve_eu4_sprite("GFX_" + id)
		var path := str(sprite.get("absolute_path", ""))
		var texture := _ui.font_cache.texture_from_path(path) if not path.is_empty() else null
		if texture != null:
			texture = GameSession.assets.province_build_texture(path, texture)
			BuildMenu.apply_dynamic_sprite_size(button, texture)
			var style := StyleBoxTexture.new()
			style.texture = texture
			for state in ["normal", "disabled", "hover", "pressed", "focus"]:
				button.add_theme_stylebox_override(state, style)
		button.disabled = true
		_view.get_control_in(overlay, "cannot_select").show()
		_text(_grid, id + "_cost", "—")
	_view.get_control_in(_grid, "current_building").hide()
	var extent := _grid.custom_minimum_size
	for child: Control in _grid.get_children():
		extent.y = maxf(extent.y, child.position.y + child.size.y * child.scale.y)
	_grid.custom_minimum_size = extent


func _show_buildings() -> void:
	for item: Dictionary in _catalog.buildings:
		var button := _view.get_control_in(_grid, "build_" + item.id) as Button
		if button == null: continue
		button.disabled = not item.unlocked and item.building_count == 0
		_view.get_control_in(button, "cannot_select").visible = button.disabled
		_text(_grid, item.id + "_cost", item.base_cost)
		GameSession.ui_tooltip_manager.set_text_tooltip(button, "%s  %s  (%d)" % [item.name, item.base_cost, item.can_build_count])


func _toggle_cultures() -> void:
	var panel := _view.get_control("select_culture_window")
	panel.visible = not panel.visible
	if panel.visible:
		_virtual("listbox", "macro_dropdown_listitem_expanded", _catalog.cultures, _culture_row, panel)


func _culture_row(row: Control, item: Dictionary) -> void:
	_text(row, "list_item_label", item.name)
	_text(row, "list_item_pts_label", "")
	_view.get_control_in(row, "list_item_cost_icon").hide()
	_view.bind_button_in_any(row, ["list_button"], _choose.bind(item.id))


func _category(group: String) -> String:
	return GameText.label("DIPLOMACYACTION_CATEGORY_" + GROUPS[group])


func _select_group(group: String) -> void:
	_group = group
	if _catalog.is_empty(): _catalog = GameSession.backend.get_macrobuilder_catalog()
	var commands: PackedStringArray = _catalog.diplomacy_categories[group]
	_choose("" if commands.is_empty() else commands[0])


func _diplomacy(rows: Array) -> void:
	for group: String in GROUPS:
		_mark(_view.get_control(group + "_button"), _group == group)
	var actions := []
	for id: String in _catalog.diplomacy_categories[_group]:
		actions.append({"id": id, "name": GameText.label(ACTIONS[id])})
	var title := _category(_group)
	if actions.is_empty():
		title = GameText.label("MACRO_NO_VALID_DIPLO_ACTIONS").replace("$CATEGORY$", title)
	_view.set_text("action_type_label", title)
	_virtual("action_type_list", "macro_diplo_action_type_item", actions, _action_row)
	var targets := _view.get_control("diplomacy_target_list_window")
	targets.visible = not actions.is_empty()
	if targets.visible:
		var caption := GameText.label(ACTIONS[_subject])
		_text(targets, "label", caption + " …" if _targets_loading else caption)
		_virtual("action_list", "macro_diplo_action_item", rows, _target_row)


func _action_row(row: Control, item: Dictionary) -> void:
	var button := _view.get_control_in(row, "button") as Button
	button.text = item.name
	_mark(button, item.id == _subject)
	_view.bind_button_in_any(row, ["button"], _choose.bind(item.id))


func _target_row(row: Control, item: Dictionary) -> void:
	if item.needs_acceptance and ActionSheet.bond_human_recipient(_subject, item.id):
		item = item.duplicate()
		item.needs_acceptance = false
	_text(row, "country", item.name)
	_text(row, "acceptance_label", "%+d" % item.score if item.needs_acceptance else "")
	var arrow := _view.get_control_in(row, "ai_accept") as TextureRect
	arrow.visible = item.needs_acceptance
	if arrow.visible:
		arrow.texture = _ui.font_cache.inline_icon(arrow.get_meta("eu4_sprite"), 2 if item.accepted else 1)
	var flag := _view.get_control_in(row, "flag") as BaseButton
	_flags.bind_button(flag, GameSession.game_directory, item.id, flag.get_meta("eu4_sprite"))
	flag.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_button(row, "button_diploaction", item, item.allowed and (item.accepted or not item.needs_acceptance), _subject)


func _text(row: Control, key: String, value: Variant) -> void:
	_view.set_control_text(_view.get_control_in(row, key), str(value))


func _province_row(row: Control, item: Dictionary) -> void:
	_text(row, "core_name" if _tab == "core" else "province_name", item.name)
	var cost: String = item.get("cost", "—")
	if _tab in ["development", "core"]: _text(row, "development", item.development)
	if _tab in ["development", "autonomy"]: _text(row, "autonomy", "%.1f%%" % (item.autonomy / 1000.0))
	if _tab in ["development", "building"]:
		var icon := _view.get_control_in(row, "trade_good" if _tab == "development" else "tradegood_icon")
		icon.visible = item.has("frame")
		if icon.visible: _view.set_control_frame(icon, item.frame)
	match _tab:
		"core":
			_text(row, "overextension", "%.1f%%" % (item.overextension / 10.0))
			_text(row, "coring_cost", cost)
		"missionary":
			var religion := _view.get_control_in(row, "province_religion")
			religion.visible = item.has("religion_frame") and religion.has_meta("eu4_sprite_sheet")
			if religion.visible: _view.set_control_frame(religion, item.religion_frame)
			_text(row, "religion", item.religion)
			_text(row, "time", item.get("time", "—"))
		"culture":
			_text(row, "culture", item.culture)
			_text(row, "cost", cost)
		"autonomy":
			_text(row, "rebels", item.get("rebels", "—"))
			_text(row, "unrest", item.unrest)
			_button(row, "increase", item, item.raise, "raise")
			_button(row, "decrease", item, item.lower, "lower")
		"development":
			_text(row, "cost", cost)
			for key in ["tax", "production", "manpower"]:
				_text(row, key, item[key])
				_button(row, key + "_button", item, item[key + "_reason"].is_empty(), key)
		"building":
			_text(row, "building_cost", cost)
			_text(row, "free_slots", item.free_slots)
			_text(row, "improvement_text", "%+.2f" % float(item.improvement) if item.has("improvement") else "—")
			_button(row, "province_button", item, item.state == 1 or item.has("order_id"))
	if PROJECTS.has(_tab):
		var project: Array = PROJECTS[_tab]
		var active: bool = item.state == 3
		for key: String in project.slice(1): _view.get_control_in(row, key).visible = active
		_view.get_control_in(row, "send").visible = not active
		if active:
			var meter := _view.get_control_in(row, project[1]) as TextureRect
			if not meter.has_meta("progress_bar") or not is_instance_valid(meter.get_meta("progress_bar")):
				meter.set_meta("progress_bar", Progress.attach(meter, _ui.font_cache))
			var bar: TextureProgressBar = meter.get_meta("progress_bar")
			bar.max_value = 1000
			bar.value = item.progress
		_button(row, project[3] if active else "send", item, active or item.state == 1)


func _tip(item: Dictionary, key := "") -> String:
	var parts := PackedStringArray([item.name])
	if item.get("class") == Guard.CLASS:
		parts.append(Guard.caption(item))
		parts.append("%s %s" % [GameText.label("PW_MANPOWER"), item.get("manpower_cost", item.get("manpower", 0))])
	var cost: Variant = item.get(key + "_cost", item.get("cost"))
	if cost != null:
		var pool: String = {"core": "ADM_POWER", "culture": "DIP_POWER", "tax": "ADM_POWER",
			"production": "DIP_POWER", "manpower": "MIL_POWER"}.get(key if not key.is_empty() else _tab, "HEADER_COST")
		parts.append("%s  %s" % [GameText.label(pool), cost])
	if item.has("monthly"): parts.append("%s  %s" % [GameText.label("MONTHLY_COST"), item.monthly])
	if item.has("autonomy"): parts.append("%s  %.1f%%" % [GameText.label("MAPMODE_LOCAL_AUTONOMY"), item.autonomy / 1000.0])
	if item.get("reason_key", "") == "diplomacy_no_diplomat": parts.append(GameText.label("NODIPLOMATS"))
	if item.get("needs_acceptance", false): parts.append("%s  %+d" % [GameText.label("YES" if item.accepted else "NO"), item.score])
	if item.has("time") or item.has("days"): parts.append("%s %s" % [item.get("time", item.get("days")), GameText.label("DAYS")])
	if item.has("ready"): parts.append(item.ready)
	if item.has("refund"): parts.append("%s %s" % [GameText.label("CANCEL"), item.refund])
	var reason: String = item.get(key + "_reason", item.get("reason", ""))
	if not reason.is_empty(): parts.append(reason)
	return "\n".join(parts)


func _button(row: Control, key: String, item: Dictionary, enabled: bool, action := "") -> void:
	var button := _view.get_control_in(row, key) as BaseButton
	button.disabled = not enabled
	GameSession.ui_tooltip_manager.set_text_tooltip(button, _tip(item, action))
	# The same virtual control can survive a re-quote, reorder or a change of subject.
	button.set_meta("order", [item, action])
	_view.bind_button_in_any(row, [key], _pressed.bind(button))


func _pressed(button: BaseButton) -> void:
	var order: Array = button.get_meta("order")
	_order(order[0], order[1], order[0].get("state") == 3)


func _map_click(id: int, secondary: bool) -> void:
	if not _by_id.has(id): return
	var item: Dictionary = _by_id[id]
	if secondary:
		if item.state == 3: _order(item, "", true)
	elif _tab in ["development", "autonomy"]:
		_map.pan_to_province(id)
	elif item.state == 1 or item.get("can_queue", false):
		_order(item, "", false)


func _order(item: Dictionary, action: String, cancel: bool) -> void:
	var args := {"province_id": item.id}
	var command := ""
	match _tab:
		"land":
			command = "cancel_recruitment" if cancel else "start_recruitment"
			if cancel and not item.has("order_id"): return
			if cancel:
				args.order_id = item.order_id
				args["class"] = item.get("class", "regular")
			elif item.get("class") == Guard.CLASS:
				if not item.get("can_queue", false): return
				command = "start_guard_recruitment"
				args.kind = item.kind_id
				args["class"] = Guard.CLASS
				args.expected = item.expected
			else:
				args.kind = _subject.trim_suffix(":regular")
				args.expected = item.expected
		"navy":
			if cancel: return
			command = "build_ship"
			args.kind = _subject
		"building":
			command = "cancel_construction" if cancel else "start_construction"
			args.building = _subject
			if cancel:
				if not item.has("order_id"): return
				for key in ["order_id", "refund_permille", "refund"]: args[key] = item[key]
		"autonomy":
			command = "change_autonomy"
			args.action = action
		"development":
			command = "develop_province"
			args.kind = action
		"diplomacy":
			_action_sheet.open_for(GameSession.game_directory, action, item.id, ACTIONS[action], [])
			return
		_:
			command = ("cancel_" if cancel else "start_") + PROJECTS[_tab][0]
	var cue: String = {"land": "build_army", "navy": "build_navy", "building": "build_building"}.get(_tab, "click")
	var result := await GameSession.dispatch_command(command, args)
	if _tab == "land": GameSession.ui_refresh.request(_refresh_id)
	if result.ok:
		GameSession.ui_feedback.play_cue("close_window" if cancel else cue)
	elif is_instance_valid(_window) and _view != null:
		_view.set_text("macro_title", result.message)


func _setup_fallback() -> void:
	var box := VBoxContainer.new()
	_ui.add_child(box)
	_window = box
	var tabs := VBoxContainer.new()
	box.add_child(tabs)
	for tab: String in TABS:
		_add_button(tabs, GameText.label(TABS[tab][1]), _switch.bind(tab))
	_add_button(tabs, GameText.label("CLOSE"), close)
	_add_button(tabs, GameText.label("AUG_HUD_HRE"), func() -> void: hre_requested.emit())
	_papal_fallback = _add_button(tabs, GameText.label("AUG_HUD_PAPACY"), func() -> void: papacy_requested.emit())
	var scroll := UiBuilder.stock_scroll(GameSession.ui_font_cache)
	box.add_child(scroll)
	_fallback = VBoxContainer.new()
	scroll.add_child(_fallback)
	box.set_anchors_and_offsets_preset(Control.PRESET_LEFT_WIDE)
	box.custom_minimum_size.x = tabs.get_combined_minimum_size().x
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL


func _add_button(host: Control, title: String, callback: Callable) -> Button:
	var button := Button.new()
	button.text = title
	button.pressed.connect(callback, CONNECT_DEFERRED)
	host.add_child(button)
	return button


func _is_catholic() -> bool:
	if not GameSession.is_started():
		return false
	var info: Dictionary = GameSession.session.get_country_info(GameSession.get_player_country())
	return str(info.get("religion_key", "")) == "catholic"


func _sync_papal_buttons() -> void:
	var catholic := _is_catholic()
	var tip := GameText.label("AUG_HUD_PAPACY") if catholic else GameText.label("AUG_PAPACY_CATHOLIC_ONLY")
	for button: Button in [_papal_button, _papal_fallback]:
		if button == null or not is_instance_valid(button):
			continue
		button.disabled = not catholic
		button.mouse_default_cursor_shape = (
			Control.CURSOR_POINTING_HAND if catholic else Control.CURSOR_ARROW
		)
		button.tooltip_text = tip


func _fallback_rows(rows: Array) -> void:
	UiListController.replace_contents(_fallback)
	if _tab == "land":
		for offer: Dictionary in _company_offers():
			Guard.action(_fallback, _company_label(offer), offer.enabled, _hire_company.bind(offer))
	if _tab in ["land", "navy", "building"]:
		var key: String = {"land": "land_units", "navy": "naval_units", "building": "buildings"}[_tab]
		for item: Dictionary in _catalog[key]: _add_button(_fallback, item.name, _choose.bind(item.id))
	if _tab == "diplomacy":
		for key: String in ACTIONS: _add_button(_fallback, GameText.label(ACTIONS[key]), _choose.bind(key))
		if _targets_loading:
			var pending := Label.new()
			pending.text = "…"
			_fallback.add_child(pending)
	for item: Dictionary in rows:
		if _tab == "diplomacy":
			if item.needs_acceptance and ActionSheet.bond_human_recipient(_subject, item.id):
				item = item.duplicate()
				item.needs_acceptance = false
			if item.allowed and (item.accepted or not item.needs_acceptance):
				_add_button(_fallback, _tip(item), _order.bind(item, _subject, false))
		elif _tab == "states":
			if item.company:
				_add_button(_fallback, item.name + " · " + GameText.label("TRADE_COMPANY_INVESTMENTS"), _toggle_investments.bind(item.id))
			for kind in ["set_area_status", "core_all"]:
				var button := _add_button(_fallback, item.name + " · " + tr("AUG_ADMIN_" + kind.to_upper()), func() -> void: pass)
				_admin.bind(_window, button, item.data, [kind], _refresh.bind({}))
		elif _tab == "autonomy" or _tab == "development":
			for key in ["raise", "lower"] if _tab == "autonomy" else ["tax", "production", "manpower"]:
				if item.get(key + "_reason", "").is_empty():
					_add_button(_fallback, item.name + " · " + key, _order.bind(item, key, false))
		elif (item.get("allowed", false) and item.accepted) or item.get("state") in [1, 3]:
			_add_button(_fallback, _tip(item), _order.bind(item, "", item.get("state") == 3))


func _state_rows() -> Array:
	var data: Dictionary = GameSession.session.get_administration(0, "")
	var rows := {}
	for province: Dictionary in data.get("provinces", []):
		if province.area == null:
			continue
		var key: String = province.area
		if not rows.has(key):
			rows[key] = {"id": key, "name": GameText.label(key), "state": province.state, "count": 0, "company": false}
		rows[key].count += 1
		rows[key].company = rows[key].company or province.member
		if _fallback != null and not rows[key].has("data"):
			rows[key].data = GameSession.session.get_administration(0, key)
	return rows.values()

func _state_row(row: Control, item: Dictionary) -> void:
	var data: Dictionary = GameSession.session.get_administration(0, item.id)
	_text(row, "state_name", item.name)
	_text(row, "provinces", item.count)
	for key in ["development", "income", "prosperity"]:
		_text(row, key, "—")
	for key in ["is_state_status", "is_territory_status", "is_trade_company_status", "abandon_state", "make_state", "concentrate_development", "centralize_state"]:
		var control := _view.get_control_in(row, key)
		if control != null:
			control.visible = (item.state and key in ["is_state_status", "abandon_state"]) or (not item.state and key in ["is_territory_status", "make_state"]) or (key == "is_trade_company_status" and item.company)
	_admin.bind(_window, _view.get_control_in(row, "abandon_state" if item.state else "make_state") as BaseButton, data, ["set_area_status"], _refresh.bind({}))
	_admin.bind(_window, _view.get_control_in(row, "core_all") as BaseButton, data, ["core_all"], _refresh.bind({}))


func _toggle_companies() -> void:
	_companies_open = not _companies_open
	_refresh({})


func _company_offers() -> Array:
	if not Guard.controlled_seat(): return []
	return AugustusGuardView.companies(GameSession.session, 0, Guard.day())


func _company_label(item: Dictionary) -> String:
	return "%s · %s · %s · %s/%s/%s · %s · %s¤ · %s¤ · %s" % [item.name, item.location, item.ready, item.infantry, item.cavalry, item.artillery, item.leader, item.cost, item.monthly, item.reason]


func _company_row(row: Control, item: Dictionary) -> void:
	_text(row, "list_item_label", item.name)
	_text(row, "origin", item.home)
	_text(row, "company_leader", item.leader)
	_text(row, "hiring_cost", item.cost)
	_text(row, "maintenance_cost", item.monthly)
	_text(row, "manpower", item.manpower)
	_text(row, "modifier_1_text", item.ready)
	for kind: String in ["infantry", "cavalry", "artillery"]:
		_text(row, kind + "_count", item[kind])
	_view.get_control_in(row, "list_button2").hide()
	var button: BaseButton = _view.get_control_in(row, "list_button1") as BaseButton
	button.disabled = not item.enabled
	button.set_meta("company", item)
	GameSession.ui_tooltip_manager.set_text_tooltip(button, _company_label(item))
	_view.bind_button_in_any(row, ["list_button1"], _hire_selected.bind(button))


func _hire_selected(button: BaseButton) -> void:
	await _hire_company(button.get_meta("company"))


func _hire_company(item: Dictionary) -> void:
	var result: Dictionary = await GameSession.dispatch_command("hire_mercenary", {"expected": item.expected})
	GameSession.ui_refresh.request(_refresh_id)
	if result.ok: GameSession.ui_feedback.play_cue("build_army")
	elif _view != null: _view.set_text("macro_title", result.message)
