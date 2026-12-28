# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested
signal origin_requested(id: int)
signal institution_map_requested(id: String)
signal highlight_provinces_changed(ids: PackedInt64Array)
signal mission_center_requested(province: int)
signal diplomacy_visibility_changed(shown: bool)

const COURT := "interface/countrycourtview.gui"
const COUNTRY := "interface/countryview.gui"
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const EconomyView := preload("res://scenes/game/binders/economy_view_binder.gd")
const TechnologyView := preload("res://scenes/game/binders/eu4_technology_view.gd")
const IdeasView := preload("res://scenes/game/binders/eu4_ideas_view.gd")
const MilitaryView := preload("res://scenes/game/binders/eu4_military_view.gd")
const TradeView := preload("res://scenes/game/binders/eu4_trade_view.gd")
const PoliticsPage := preload("res://scenes/game/binders/eu4_country_politics_page.gd")
const DecisionsView := preload("res://scenes/game/binders/eu4_decisions_view.gd")
const MissionsView := preload("res://scenes/game/binders/eu4_missions_view.gd")
const SubjectsView := preload("res://scenes/game/binders/eu4_subjects_view.gd")
const EstatesView := preload("res://scenes/game/binders/eu4_estates_view.gd")
const PAGE_TABS := {"trade": "tab_trade", "court": "tab_court", "diplomacy": "tab_diplomacy", "economy": "tab_economy",
	"technology": "tab_technology", "military": "tab_military", "ideas": "tab_ideas",
	"government": "tab_gov", "stability": "tab_stability", "religion": "tab_religion",
	"missions": "tab_missions", "subjects": "tab_subjects", "decisions": "tab_decisions",
	"estates": "tab_estates"}
const Advisors := preload("res://scenes/game/binders/court_advisors.gd")
const POWERS := Advisors.POWERS
const TAB_TITLES := {
	"tab_court": "CATEGORY_COURT", "tab_gov": "HEADER_GOVERNMENT",
	"tab_diplomacy": "HEADER_DIPLOMACY", "tab_economy": "HEADER_ECONOMY",
	"tab_trade": "HEADER_TRADE", "tab_technology": "HEADER_TECHNOLOGY",
	"tab_ideas": "HEADER_IDEAS", "tab_missions": "HEADER_MISSIONS",
	"tab_decisions": "HEADER_DECISIONS", "tab_stability": "HEADER_STABILITY_EXPANSION",
	"tab_religion": "HEADER_RELIGION", "tab_military": "HEADER_MILITARY",
	"tab_subjects": "HEADER_SUBJECTS", "tab_estates": "HEADER_ESTATES",
}
const PERSONALITY := "countrycourtview_personalityitem"
const PRUNED_COURT := ["monarch_heir_claim",
	"monarch_heir_crown_icon", "monarch_queen_crown_icon", "support_heir_button"]
const ADVISOR_SLOTS := ["advisor_name", "advisor_button", "advisor_sack", "advisor_cost", "advisor_promote",
	"advisor_indicator_religion", "advisor_indicator_religion_icon", "advisor_indicator_culture",
	"advisor_modifier_listbox",
	"advisor_ability_skill", "advisor_skill_icon", "ability_skill", "power",
	"power_progress", "progress_bar_frame"]

var available := false
var active_page := "court"
var art_origin := Vector2.ZERO
var _ui: UiRuntime
var _view: UiView
var _motion_source: Control
var _pages: Dictionary[String, Control] = {}
var _tab_keys: Dictionary[int, String] = {}
var _advisors := Advisors.new()
var _focused := true
var _meters: Dictionary[String, TextureProgressBar] = {}
var _war_sheet: Control
var _reforms: Control


func setup(directory: String, diplomacy_page: Control = null, war_sheet: Control = null, staged := false) -> void:
	if available:
		return
	hide()
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	if directory.is_empty():
		return
	var assets := GameSession.assets
	var court_file := assets.load_ui_document(directory, COURT)
	var tabs_file := assets.load_ui_document(directory, COUNTRY)
	if not court_file.ok or not tabs_file.ok:
		return
	var document: Dictionary = court_file.document.duplicate()
	if not document.templates.has_all(["countrycourtview", "countrycourtview_abilitylistitem"]) \
			or not tabs_file.document.templates.has("countryview"):
		return
	var court: Dictionary = document.templates.countrycourtview.duplicate(true)
	var country: Dictionary = tabs_file.document.templates.countryview.duplicate(true)
	var advisor: Dictionary = document.templates.countrycourtview_abilitylistitem
	var background_spec := _child(court, "background")
	var list_spec := _child(court, "abilities_listbox")
	var meter_spec := _child(advisor, "power_progress")
	if background_spec.is_empty() or list_spec.is_empty() or meter_spec.is_empty():
		return
	art_origin = Layout.art_left_top(court, background_spec)
	# 同一个原版坐标系里，标签的定位以国家窗口为准、页面内容以宫廷窗口为准。
	Layout.shift(court, -art_origin)
	Layout.shift(country, -art_origin)
	court.children = court.children.filter(func(item: Dictionary) -> bool:
		return UiBuilder.contains_scripted(item) or (item.kind != "list" or item.name == "abilities_listbox" or item.name.ends_with("_personality_list")) and item.name not in PRUNED_COURT)
	for item: Dictionary in court.children:
		_prepare_text(item)
	for kind: String in POWERS:
		var row := advisor.duplicate(true)
		row.name = "advisor_" + kind
		row.children = row.children.filter(func(item: Dictionary) -> bool: return item.name in ADVISOR_SLOTS)
		for item: Dictionary in row.children:
			_prepare_text(item)
			if item.name == "advisor_skill_icon":
				item.style.sprite = _child(court, "icon_" + kind.to_upper()).style.sprite
			item.name += "_" + kind
		list_spec.children.append(row)
	document.roots = [court, country]
	var templates := {}
	for template: String in [Advisors.ENTRY, Advisors.MODIFIER, PERSONALITY]:
		if document.templates.has(template):
			templates[template] = document.templates[template]
	document.templates = templates
	document.coordinate_space = "baseline_1080"
	_ui = UiRuntime.new()
	_ui.hide()
	add_child(_ui)
	GameSession.ui_font_cache.use_directory(directory)
	_ui.open_spec(document, GameSession.ui_font_cache)
	_view = _ui.view
	var background := _view.get_control("background") as TextureRect
	if background == null or background.texture == null:
		_ui.queue_free()
		return
	size = background.size
	_ui.set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT)
	_ui.size = size
	_motion_source = _view.get_control("countrycourtview")
	_pages.court = _motion_source
	var personality := _ui.top_level_template(PERSONALITY)
	if personality != null:
		personality.custom_minimum_size = personality.size
		for prefix: String in ["monarch_ruler", "monarch_heir", "monarch_queen"]:
			var box := _view.get_control(prefix + "_personality_list") as BoxContainer
			if box != null:
				box.sort_children.connect(UiListController.fit_template_overlap.bind(box, null))
	background.resized.connect(func() -> void:
		if active_page == "court":
			_resize_to(_motion_source))
	# 顾问行的君主点数槽伸出列表宽度；保留声明的窗口和子槽，不裁掉右栏。
	var advisors := _view.get_control("abilities_listbox") as ScrollContainer
	advisors.clip_contents = false
	advisors.vertical_scroll_mode = ScrollContainer.SCROLL_MODE_SHOW_NEVER
	for kind: String in POWERS:
		var advisor_row := _view.get_control("advisor_" + kind)
		advisor_row.custom_minimum_size.y = advisor_row.size.y
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	for button: BaseButton in _ui.find_children("*", "BaseButton", true, false):
		button.disabled = true
		button.focus_mode = Control.FOCUS_NONE
	_ui.register_dynamic_overlay(_motion_source, "countrycourtview", func() -> Dictionary: return {"country": GameSession.get_player_country()})
	for name: String in TAB_TITLES:
		_view.set_tooltip(name, _text(TAB_TITLES[name]))
	_view.set_tooltip("close_button", _text("CLOSE"))
	_view.set_disabled("close_button", false)
	_view.bind_button("close_button", close_requested.emit)
	if staged:
		await get_tree().process_frame
	var economy := EconomyView.new()
	_install_page("economy", economy, directory)
	if _view.has_control("tab_trade"):
		_install_page("trade", TradeView.new(), directory)
	if _view.has_control("tab_technology"):
		var technology := TechnologyView.new()
		technology.origin_requested.connect(origin_requested.emit)
		technology.institution_map_requested.connect(institution_map_requested.emit)
		_install_page("technology", technology, directory)
	if staged:
		await get_tree().process_frame
	if _view.has_control("tab_ideas"):
		_install_page("ideas", IdeasView.new(), directory)
	if _view.has_control("tab_military"):
		_install_page("military", MilitaryView.new(), directory)
	for page: String in ["government", "stability", "religion"]:
		if _view.has_control(PAGE_TABS[page]):
			_install_page(page, PoliticsPage.new(page), directory)
	if _view.has_control("tab_estates"):
		_install_page("estates", EstatesView.new(), directory)
		_pages.estates.province_requested.connect(origin_requested.emit)
	if _view.has_control("tab_missions"):
		var missions := MissionsView.new()
		missions.highlight_provinces_changed.connect(highlight_provinces_changed.emit)
		missions.mission_center_requested.connect(mission_center_requested.emit)
		_install_page("missions", missions, directory)
	if _view.has_control("tab_decisions"):
		var decisions := DecisionsView.new()
		var tabs := _view.get_control("countryview_tabs")
		if tabs != null:
			decisions.policy_picker_visibility_changed.connect(func(shown: bool) -> void: tabs.visible = not shown)
		_install_page("decisions", decisions, directory)
	if _view.has_control("tab_subjects"):
		_install_page("subjects", SubjectsView.new(), directory)
	if staged:
		await get_tree().process_frame
	if diplomacy_page != null:
		_install_page("diplomacy", diplomacy_page, directory)
		diplomacy_page.resized.connect(func() -> void:
			if active_page == "diplomacy" and diplomacy_page.visible:
				_resize_to(diplomacy_page))
	if war_sheet != null and diplomacy_page != null and diplomacy_page.available:
		_war_sheet = war_sheet
		_war_sheet.reparent(_ui, false)
		_ui.move_child(_war_sheet, _view.get_control("countryview").get_index())
		var diplo_view: UiView = diplomacy_page.view
		_war_sheet.call("setup", directory, art_origin, diplo_view.get_control("domesticpanel_bg_top"),
			diplo_view.get_control("domesticpanel_bg_bottom"))
		_war_sheet.connect("close_requested", close_war_sheet)
		_war_sheet.resized.connect(func() -> void:
			if _war_sheet.visible:
				_resize_to(_war_sheet))
	for page: String in _pages:
		var tab := _view.get_control(PAGE_TABS[page]) as BaseButton
		tab.disabled = false
		_view.bind_button(PAGE_TABS[page], open_page.bind(page))
		var key := OS.find_keycode_from_string(str(tab.get_meta("eu4_shortcut", "")))
		if key != KEY_NONE:
			_tab_keys[key] = page
	_view.set_sprite_frame("tab_court", 2)
	for action: String in ["abdicate_ruler_button", "extend_regency_button", "assign_heir_button", "disinherit_button"]:
		_view.get_control(action).material = GameSession.ui_feedback.disabled_material()
	_view.set_tooltip("abdicate_ruler_button", _text("ABDICATETITLE"))
	_view.set_tooltip("extend_regency_button", _text("EXTEND_REGENCY_TITLE"))
	_view.set_tooltip("assign_heir_button", _text("ASSIGN_HEIR_TITLE"))
	_view.set_tooltip("disinherit_button", _text("DISINHERITTITLE"))
	for kind: String in POWERS:
		_install_meter(kind)
	_advisors.setup(_ui, _motion_source, _refresh, directory)
	available = true
	GameSession.ui_refresh.register(self, [_motion_source], _matches_commit, _refresh)


func _matches_commit(change: Dictionary) -> bool:
	return change.get("date_changed", false) or (int(change.get("domains", 0)) & (AugustusSession.DIRTY_COURT | AugustusSession.DIRTY_SUCCESSION | AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_TREASURY | AugustusSession.DIRTY_MONARCH_PWR | AugustusSession.DIRTY_FAITH | AugustusSession.DIRTY_GOVERNMENT_MECHANICS | AugustusSession.DIRTY_DIPLOMACY)) != 0


func _notification(what: int) -> void:
	if what == NOTIFICATION_APPLICATION_FOCUS_OUT:
		_focused = false
		if available:
			_advisors.clear()
	elif what == NOTIFICATION_APPLICATION_FOCUS_IN:
		_focused = true
		_refresh()


func close_advisor_picker() -> bool:
	return _advisors.close_picker()


func install_reforms(panel: Control, directory: String) -> void:
	_reforms = panel
	_pages.government.add_child(panel)
	panel.setup(directory, art_origin)
	_pages.government.reforms_requested.connect(toggle_reforms)


func toggle_reforms() -> void:
	if _reforms == null:
		return
	open_page("government")
	_pages.government.close_subview()
	_reforms.toggle()


func close_country_subview() -> bool:
	if active_page == "government":
		if _reforms != null and _reforms.is_shown():
			_reforms.close()
			return true
		return _pages.government.close_subview()
	return false


func close_policy_picker() -> bool:
	return active_page == "decisions" and _pages.decisions.close_policy_picker()


func close_estate_picker() -> bool:
	return active_page == "estates" and _pages.estates.close_picker()


func install_fallback_decisions(actions: Control) -> void:
	var page := DecisionsView.new()
	add_child(page)
	page.setup("", Vector2.ZERO)
	page.close_requested.connect(hide)
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	page.set_anchors_and_offsets_preset(Control.PRESET_CENTER, Control.PRESET_MODE_KEEP_SIZE)
	var builder := UiBuilder.new()
	builder.flow_layout = true
	var button := builder.build_node(UiSpec.button("tab_decisions", {"text": tr("AUG_DECISIONS")}), actions) as Button
	_ui = UiRuntime.new()
	add_child(_ui)
	_ui.open_spec(UiSpec.document("court", [UiSpec.panel("court_panel", {"gap": 12}, [
		UiSpec.text("ruler"), UiSpec.text("heir"), UiSpec.text("consort"),
		UiSpec.button("close_court", {"text": tr("AUG_SCRIPT_CLOSE")}),
	])]))
	_view = _ui.view
	_view.bind_button("close_court", hide)
	_ui.hide()
	_ui.watch_refresh(self, _ui, _matches_commit, _refresh_fallback)
	var court_button := builder.build_node(UiSpec.button("tab_court", {"text": _text("CATEGORY_COURT")}), actions) as Button
	court_button.pressed.connect(func() -> void:
		if visible and _ui.visible:
			hide()
			return
		page.hide()
		show()
		_ui.show()
		_refresh_fallback())
	button.pressed.connect(func() -> void:
		if visible and page.visible:
			hide()
			return
		_ui.hide()
		page.show()
		show())


func _refresh_fallback(_change: Dictionary = {}) -> void:
	if not _ui.is_visible_in_tree() or not GameSession.is_started():
		return
	var data: Dictionary = GameSession.session.call("get_court_view")
	for role: String in ["ruler", "heir", "consort"]:
		var person: Dictionary = data.get(role, {})
		var names := PackedStringArray()
		for item: Dictionary in person.get("personalities", []):
			names.append(_text(item.key))
		var text := "—" if person.is_empty() else "%s %s   %d / %d / %d" % [person.name, person.dynasty, person.adm, person.dip, person.mil]
		_view.set_text(role, "%s   %s\n%s" % [_text(role), text, ", ".join(names)])
		_show_personalities(role, person.get("personalities", []), role)
	_ui.size = _view.get_control("court_panel").get_combined_minimum_size()
	_ui.set_anchors_and_offsets_preset(Control.PRESET_CENTER, Control.PRESET_MODE_KEEP_SIZE)


func _install_page(page: String, content: Control, directory: String) -> void:
	content.hide()
	_ui.add_child(content)
	_ui.move_child(content, _view.get_control("countryview").get_index())
	content.call("setup", directory, art_origin)
	content.connect("close_requested", close_requested.emit)
	_pages[page] = content
	content.resized.connect(func() -> void:
		if active_page == page and content.visible:
			_resize_to(content))


## 打开相应国家标签。外交页用 tag 指定国家，空值由外交页解释为玩家国家。
func has_page(page: String) -> bool:
	return _pages.has(page)


func open_page(page: String, tag: String = "") -> void:
	if not available or not _pages.has(page):
		return
	close_war_sheet()
	var changed := active_page != page
	if changed:
		close_country_subview()
		close_policy_picker()
		_pages[active_page].hide()
		_view.set_sprite_frame(PAGE_TABS[active_page], 1)
		active_page = page
		_pages[page].show()
		_view.set_sprite_frame(PAGE_TABS[page], 2)
	if page == "diplomacy":
		_pages[page].call("present", tag)
	_resize_to(_pages[page])
	if not is_shown():
		set_shown(true)
	elif changed:
		diplomacy_visibility_changed.emit(_is_diplomacy_page())
		_refresh()
		GameSession.ui_feedback.play_cue(PAGE_TABS[page])


func open_war_sheet(backend: AugustusSession, tag: String) -> String:
	if _war_sheet == null or active_page != "diplomacy":
		return GameSession.assets.localise_eu4("FE_NO_COUNTRY_SELECTED")
	var error: String = _war_sheet.call("open_for_country", backend, tag)
	if error.is_empty():
		_pages.diplomacy.call("close_action_sheet")
		_pages.diplomacy.call("set_declaration_visible", true)
		_war_sheet.show()
		_resize_to(_war_sheet)
	return error


func close_war_sheet() -> bool:
	if _war_sheet == null or not _war_sheet.visible:
		return active_page == "diplomacy" and (
			_pages.diplomacy.call("close_rival_picker") or _pages.diplomacy.call("close_action_sheet"))
	_war_sheet.call("dismiss")
	_pages.diplomacy.call("set_declaration_visible", false)
	_resize_to(_pages.diplomacy)
	return true


func _resize_to(page: Control) -> void:
	var extent := _view.get_control("background").size if page == _motion_source else page.size
	if size == extent:
		return
	size = extent
	_ui.size = size
	minimum_size_changed.emit()


func _shortcut_input(event: InputEvent) -> void:
	if not is_shown() or not event is InputEventKey or not event.is_pressed() or event.is_echo():
		return
	if event.ctrl_pressed or event.alt_pressed or event.meta_pressed or event.shift_pressed:
		return
	var tabs := _view.get_control("countryview_tabs")
	if tabs != null and not tabs.visible:
		return
	var page: String = _tab_keys.get(event.keycode, "")
	if not page.is_empty():
		open_page(page)
		get_viewport().set_input_as_handled()


func set_shown(shown: bool) -> void:
	if not available or shown == is_shown():
		return
	var motion := _motion_source
	if _is_diplomacy_page() or active_page not in ["court", "diplomacy"]:
		var page_motion: Control = _pages[active_page].call("motion_definition")
		if page_motion != null:
			motion = page_motion
	if shown:
		show()
		UiRuntime.set_window_shown(_ui, true, motion)
		_refresh()
		GameSession.ui_feedback.play_cue(PAGE_TABS[active_page])
	else:
		_advisors.clear()
		close_country_subview()
		close_policy_picker()
		close_estate_picker()
		close_war_sheet()
		if active_page == "technology":
			_pages.technology.close_institutions()
		if active_page == "missions":
			_pages.missions.clear_highlight()
		UiRuntime.set_window_shown(_ui, false, motion, hide)
	diplomacy_visibility_changed.emit(shown and _is_diplomacy_page())


func _is_diplomacy_page() -> bool:
	return active_page == "diplomacy" and _pages.diplomacy.get("available")


func is_shown() -> bool:
	return available and UiRuntime.is_window_shown(_ui)


func _refresh(change: Dictionary = {}) -> void:
	if change.get("reset", false):
		_advisors.clear()
	if not _focused or active_page != "court" or not is_shown() or not is_visible_in_tree():
		return
	var court: Dictionary = GameSession.session.call("get_court_view") if GameSession.is_started() else {}
	_present(court)
	_advisors.present(court.get("advisors", {}))


func _present(court: Dictionary) -> void:
	if court.has("prestige"):
		_view.set_text("election_info", "%s %s    %s %s" % [_text("prestige"), court.prestige, _text("legitimacy"), court.legitimacy])
		var prestige: Dictionary = GameSession.session.get_tooltip("country.prestige", {})
		var legitimacy: Dictionary = GameSession.session.get_tooltip("country.legitimacy", {})
		_view.set_tooltip("election_info", str(prestige.get("text", "")) + "\n" + str(legitimacy.get("text", "")))
	var heir: Dictionary = court.get("heir", {})
	_show_person("monarch", "monarch_gender", "monarch_title", "monarch_ruler_age", court.get("ruler", {}), "—")
	_show_person("monarch_heir", "heir_gender", "monarch_heir_name", "monarch_heir_age", heir, _text("NO_HEIR"))
	_show_person("monarch_queen", "queen_gender", "monarch_queen_name", "monarch_queen_age", court.get("consort", {}), _text("NO_QUEEN"))
	_view.set_visible("disinherit_button", not heir.is_empty())
	_view.set_visible("assign_heir_button", heir.is_empty())
	var powers: Dictionary = court.get("powers", {})
	var cap := int(powers.get("cap", 0))
	for kind: String in POWERS:
		var points: Dictionary = powers.get(kind, {})
		var current: Variant = points.get("current")
		var monthly: Variant = points.get("monthly")
		_view.set_text("ability_skill_" + kind, "—" if monthly == null else str(monthly))
		_view.set_text("power_" + kind, "—" if current == null else _template("CV_COURT_POWER", "$POWER$", current))
		var meter := _meters[kind]
		meter.max_value = maxi(cap, 1)
		meter.value = float(current) if current != null and cap > 0 else 0.0
		var power_name := _text("MON_" + kind.to_upper() + "_LONG")
		_view.set_tooltip("icon_" + kind.to_upper(), power_name)
		_view.set_tooltip("progress_bar_frame_" + kind, "%s: %s / %s" % [power_name, current, cap] if cap > 0 and current != null else power_name)


func _show_person(prefix: String, gender: String, title: String, age: String, person: Dictionary, empty_text: String) -> void:
	_show_personalities("monarch_ruler" if prefix == "monarch" else prefix, person.get("personalities", []), title)
	var present := not person.is_empty()
	var full_name := (str(person.get("name", "")) + " " + str(person.get("dynasty", ""))).strip_edges()
	_view.set_text(title, full_name if present else empty_text)
	_view.set_visible(gender, present)
	if present:
		_view.set_sprite_frame(gender, 1 if person.get("female", false) else 2)
	var years: Variant = person.get("age")
	_view.set_text(age, "" if years == null or int(years) < 0 else _template("AGE", "$AGE$", years))
	for kind: String in POWERS:
		var skill: Variant = person.get(kind)
		_view.set_visible("%s_%s_icon" % [prefix, kind], present and skill != null)
		_view.set_text("%s_%s_value" % [prefix, kind], str(skill) if present and skill != null else "")


func _show_personalities(prefix: String, traits: Array, title: String) -> void:
	var tips := PackedStringArray()
	for trait_row: Dictionary in traits:
		var lines := PackedStringArray([_text(trait_row.key), str(trait_row.acquired)])
		for group: String in ["modifiers", "ai"]:
			var values: Dictionary = trait_row.get(group, {})
			for key: String in values:
				lines.append(("AI · " if group == "ai" else "") + _text(key) + "  " + str(values[key]))
		tips.append("\n".join(lines))
	_view.set_tooltip(title, "\n\n".join(tips))
	var slot := prefix + "_personality_list"
	if _view.has_control(slot) and _ui.top_level_template(PERSONALITY) != null:
		_view.bind_keyed_list(slot, PERSONALITY, range(traits.size()), "", _bind_personality.bind(traits, tips))


func _bind_personality(row: Control, index: int, _fresh: bool, traits: Array, tips: PackedStringArray) -> void:
	var icon := _view.get_control_in(row, "personality_icon") as TextureRect
	if icon == null:
		return
	GameSession.ui_tooltip_manager.set_text_tooltip(icon, tips[index])
	var sprite := GameSession.assets.resolve_eu4_sprite("GFX_" + str(traits[index].key))
	if not sprite.has("absolute_path"):
		sprite = GameSession.assets.resolve_eu4_sprite("GFX_ancestor_" + str(traits[index].key))
	if not sprite.has("absolute_path"):
		sprite = GameSession.assets.resolve_eu4_sprite("GFX_idea_unknown")
	icon.texture = _ui.font_cache.texture_from_path(str(sprite.get("absolute_path", "")))


func _install_meter(kind: String) -> void:
	var slot := _view.get_control("power_progress_" + kind) as TextureRect
	var sprite := GameSession.assets.resolve_eu4_sprite(slot.get_meta("eu4_sprite"))
	var meter := TextureProgressBar.new()
	meter.texture_under = _ui.font_cache.texture_from_path(str(sprite.get("absolute_path_2", "")))
	meter.texture_progress = _ui.font_cache.texture_from_path(str(sprite.get("absolute_path_1", "")))
	meter.nine_patch_stretch = true
	meter.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if slot.get_meta("eu4_box") == Vector2.ZERO and sprite.has("size"):
		slot.size = sprite.size
	slot.texture = null
	slot.add_child(meter)
	meter.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_meters[kind] = meter


func _text(key: String) -> String:
	return GameSession.assets.localise_eu4(key)


func _template(key: String, placeholder: String, value: Variant) -> String:
	return GameSession.assets.localisation_source(key).replace(placeholder, str(value))


static func _child(parent: Dictionary, wanted: String) -> Dictionary:
	for item: Dictionary in parent.children:
		if item.name == wanted:
			return item
	return {}


static func _prepare_text(spec: Dictionary) -> void:
	if spec.kind != "text":
		return
	if spec.name != "window_title" and UiBuilder.scripted_widget(spec).is_empty():
		spec.style.text = ""
