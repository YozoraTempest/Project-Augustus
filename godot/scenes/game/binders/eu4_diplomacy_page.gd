# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested
signal war_requested(tag: String)
signal peace_requested(tag: String)
signal capital_requested(province_id: int)
signal shield_hover_changed(tag: String)

const GUI := "interface/countrydiplomacyview.gui"
const FRAME := "countrydiplomacyview"
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const BACKGROUND := "domesticpanel_bg_bottom"
const RELATION_ROW := "countrydiplomacyview_diplistitem"
const ENEMY_SHIELD := "countrydiplomacyview_shielditem"
const RIVAL_SHIELD := "countrydiplomacyview_shielditem_rival"
const CATEGORY := "diploactionentry_category"
const ACTION := "diploactionentry"
const Opinions := preload("res://scenes/game/binders/diplomacy_opinions.gd")
const ActionVisibility := preload("res://scenes/game/binders/eu4_action_visibility.gd")
const ActionSheet := preload("res://scenes/game/binders/eu4_action_sheet.gd")
const COUNTRY_SLICE := "diplomacy.country"
const POWERS := ["adm", "dip", "mil"]
const MONTHS := ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"]
const STATS := {
	"cultures": ["", "ACCEPTED_CULTURES"], "policies": ["", "HINT_POLICIES_TITLE"],
	"spy": ["", "AGGRESSIVE_EXPANSION_SPY_NETWORK"], "revanchism": ["", "recovery_motivation"],
	"stability": ["stability", "HINT_STABILITY_TITLE"], "prestige": ["", "HINT_PRESTIGE_TITLE"],
	"ideas": ["", "HINT_IDEAS_TITLE"], "score": ["", "HINT_SCORE_TITLE"], "corruption": ["", "corruption"],
	"adm": ["adm_tech", "HINT_ADMTECH_TITLE"], "dip": ["dip_tech", "HINT_DIPTECH_TITLE"],
	"mil": ["mil_tech", "HINT_MILTECH_TITLE"],
}
const MILITARY_STATS := ["land_forcelimit", "naval_forcelimit", "manpower"]
const GROUPS := ["alliance", "influence", "relation", "dynasty", "covert", "economy", "access", "favors", "great_powers"]
const GROUP_ROWS := {
	"alliance": ["ALLIANCETITLE", "OFFERSUPPORTINDEPENDENCETITLE", "FORMJOINCOALITIONTITLE", "OFFERCONDOTTIERITITLE"],
	"influence": ["ENFORCEPEACETITLE", "CONVERT_TRIBUTARY_TO_VASSAL_DIPLO_ACTION", "CURRYFAVORSTITLE", "ASKFORTRIBUTARYTITLE", "THREATENWARTITLE"],
	"relation": ["IMPROVERELATIONTITLE", "INSULTTITLE"],
	"dynasty": ["RMTITLE", "CLAIMTITLE"],
	"covert": ["BUILDSPYNETWORKTITLE", "COUNTERESPIONAGETITLE", "FABRICATECLAIMTITLE", "JUSTIFY_TRADE_CONFLICTTITLE", "STEALMAPTITLE", "SUPPORTREBELSTITLE", "SABOTAGETITLE", "SOWDISCONTENTTITLE", "AGITATEFORLIBERTYTITLE", "INFILTRATETITLE", "CORRUPTOFFICIALSTITLE", "SLANDERMERCHANTSTITLE", "SABOTAGERECRUITMENTTITLE"],
	"economy": ["TRANSFER_TRADE_POWERTITLE", "STEER_TRADETITLE", "EMBARGOTITLE", "SENDGIFTTITLE", "OFFERLOANTITLE", "WAR_SUBSIDIESTITLE", "SELLPROVTITLE", "SELLSHIPSTITLE", "CHARTER_COMPANYTITLE", "OFFER_KNOWLEDGESHARETITLE", "ASK_KNOWLEDGESHARETITLE"],
	"access": ["MILACCTITLE", "OFFERMILACCTITLE", "NAVALACCTITLE", "OFFER_NAVALACCTITLE", "SHAREMAPTITLE"],
	"favors": ["TRADE_FAVORS_FOR_TRUST_DIPLO_ACTION", "TRADE_FAVORS_FOR_GOLD_DIPLO_ACTION", "TRADE_FAVORS_FOR_MEN_DIPLO_ACTION", "TRADE_FAVORS_FOR_SAILORS_DIPLO_ACTION", "TRADE_FAVORS_FOR_HEIR_DIPLO_ACTION", "PREPARE_FOR_WAR", "BREAKALLIANCE_FAVORTITLE", "RETURN_CORETITLE", "REDUCE_OPINIONTITLE"],
	"great_powers": ["TAKEONDEBTTITLE", "INFLUENCENATIONTITLE", "INTERVENEINWARTITLE", "BREAKALLIANCETITLE"],
}
const DIPLOMAT_ROWS := ["CURRYFAVORSTITLE", "IMPROVERELATIONTITLE", "CANCEL_IMPROVERELATIONTITLE", "BUILDSPYNETWORKTITLE", "COUNTERESPIONAGETITLE", "FABRICATECLAIMTITLE"]
const DISABLED_ACCEPTANCE_ROWS := ["OFFERSUPPORTINDEPENDENCETITLE", "ASKFORTRIBUTARYTITLE", "RMTITLE", "TRANSFER_TRADE_POWERTITLE", "STEER_TRADETITLE", "OFFERLOANTITLE", "SELLPROVTITLE", "SELLSHIPSTITLE", "CHARTER_COMPANYTITLE", "OFFER_KNOWLEDGESHARETITLE", "ASK_KNOWLEDGESHARETITLE", "OFFERMILACCTITLE", "NAVALACCTITLE", "OFFER_NAVALACCTITLE", "SHAREMAPTITLE"]
const ACTION_DESCRIPTIONS := {
	"WARTITLE": "WARDESC", "PEACETITLE": "PEACE_ACTIVITY", "ALLIANCETITLE": "ALLIANCENEWDESC", "CANCELALIANCETITLE": "BREAKALLIANCENEWDESC",
	"OFFERSUPPORTINDEPENDENCETITLE": "OFFERSUPPORTINDEPENDENCENEWDESC",
	"FORMCOALITIONTITLE": "FORM_COALITION_AGAINST", "FORMJOINCOALITIONTITLE": "JOIN_COALITION_AGAINST",
	"LEAVE_COALITIONTITLE": "LEAVE_COALITION_REQ_DESC", "OFFERCONDOTTIERITITLE": "OFFERCONDOTTIERI_DESC",
	"ENFORCEPEACETITLE": "ENFORCEPEACEDESC", "CONVERT_TRIBUTARY_TO_VASSAL_DIPLO_ACTION": "WE_CONVERT_TRIBUTARY_TO_VASSAL_SETUP",
	"CURRYFAVORSTITLE": "CURRYFAVORSDESC",
	"ASKFORTRIBUTARYTITLE": "ASKFORTRIBUTARYDESC", "THREATENWARTITLE": "THREATENWARDESC",
	"IMPROVERELATIONTITLE": "IMPROVERELATIONDESC", "CANCEL_IMPROVERELATIONTITLE": "CANCEL_IMPROVERELATIONDESC",
	"INSULTTITLE": "INSULTDESC", "RMTITLE": "RMDESCR", "CLAIMTITLE": "CLAIMDESC",
	"BUILDSPYNETWORKTITLE": "BUILDSPYNETWORK_DESC", "COUNTERESPIONAGETITLE": "COUNTERESPIONAGE_DESC",
	"FABRICATECLAIMTITLE": "FABRICATECLAIMDESC", "JUSTIFY_TRADE_CONFLICTTITLE": "JUSTIFY_TRADE_CONFLICTDESC",
	"STEALMAPTITLE": "STEALMAPDESC", "SUPPORTREBELSTITLE": "SUPPORTREBELSDESC",
	"SABOTAGETITLE": "SABOTAGEDESC", "SOWDISCONTENTTITLE": "SOWDISCONTENTDESC",
	"AGITATEFORLIBERTYTITLE": "AGITATEFORLIBERTYDESC", "INFILTRATETITLE": "infiltrate_administration_desc",
	"CORRUPTOFFICIALSTITLE": "CORRUPTOFFICIALSDESC", "SLANDERMERCHANTSTITLE": "SLANDERMERCHANTSDESC",
	"SABOTAGERECRUITMENTTITLE": "SABOTAGERECRUITMENTDESC",
	"TRANSFER_TRADE_POWERTITLE": "TRANSFER_TRADE_POWERDESC", "STEER_TRADETITLE": "STEER_TRADEDESC",
	"EMBARGOTITLE": "EMBARGONEWDESC", "SENDGIFTTITLE": "SENDGIFTDESC", "OFFERLOANTITLE": "OFFER_LOAN_DESCR",
	"WAR_SUBSIDIESTITLE": "WEWARSUBSIDIES", "SELLPROVTITLE": "WESELLPROV_SETUP",
	"SELLSHIPSTITLE": "WESELLSHIPS_SETUP", "CHARTER_COMPANYTITLE": "CHARTER_COMPANY_DESC",
	"OFFER_KNOWLEDGESHARETITLE": "OFFER_KNOWLEDGESHAREDESC", "ASK_KNOWLEDGESHARETITLE": "ASK_KNOWLEDGESHAREDESC",
	"MILACCTITLE": "MILACCDESC", "CANCELMILACCTITLE": "CANCELMILACCDESC", "OFFERMILACCTITLE": "OFFERMILACCDESC",
	"NAVALACCTITLE": "NAVALACCDESC", "OFFER_NAVALACCTITLE": "OFFER_NAVALACCDESC", "SHAREMAPTITLE": "SHAREMAP_SETUP",
	"TRADE_FAVORS_FOR_TRUST_DIPLO_ACTION": "WE_TRADE_FAVORS_FOR_TRUST_SETUP",
	"TRADE_FAVORS_FOR_GOLD_DIPLO_ACTION": "WE_TRADE_FAVORS_FOR_GOLD_SETUP",
	"TRADE_FAVORS_FOR_MEN_DIPLO_ACTION": "WE_TRADE_FAVORS_FOR_MEN_SETUP",
	"TRADE_FAVORS_FOR_SAILORS_DIPLO_ACTION": "WE_TRADE_FAVORS_FOR_SAILORS_SETUP",
	"TRADE_FAVORS_FOR_HEIR_DIPLO_ACTION": "WE_TRADE_FAVORS_FOR_HEIR_SETUP",
	"PREPARE_FOR_WAR": "WE_TRADE_FAVORS_FOR_WAR_PREP_SETUP",
	"BREAKALLIANCE_FAVORTITLE": "WEFORCEDBREAKALLIANCE_FAVOR_SETUP", "RETURN_CORETITLE": "RETURN_CORE_FAVOR_DESC2",
	"REDUCE_OPINIONTITLE": "WE_REDUCED_OPINION_FAVOR_SETUP",
	"TAKEONDEBTTITLE": "TAKEONDEBTDESC2", "INFLUENCENATIONTITLE": "INFLUENCENATIONDESC2",
	"INTERVENEINWARTITLE": "INTERVENE_LONG_DESC", "BREAKALLIANCETITLE": "BREAKALLIANCEDESC2",
}
const RELATIONS := {
	"wars": ["GFX_diplomacy_war", "ATWARWITH"],
	"allies": ["GFX_diplomacy_alliances", "ALLIEDWITH"],
	"truces": ["GFX_diplomacy_truce", "TRUCEWITH"],
	"overlords": ["GFX_diplomacy_amvassal", "WEAKSUBJECTSLIST"],
	"subjects": ["GFX_diplomacy_leadvassal", "LEADSUBJECTSLIST"],
	"access_received": ["GFX_diplomacy_hasaccess", "CD_HASACCESS"],
	"access_granted": ["GFX_diplomacy_giveaccess", "CD_GIVESACCESS"],
}
const SUBTABS := ["show_diploactions", "show_opinions", "show_diplofeedback"]
const READ_COUNTRY := 1
const READ_RELATIONS := 2
const READ_COURT := 4
const DRAW_RIGHT := 8
const REFRESH_ALL := READ_COUNTRY | READ_RELATIONS | READ_COURT | DRAW_RIGHT
# 与 augustus-core::DirtyDomains 同序；这里只监听本页展示的数据。
const MONARCH_PWR := 1 << 2
const MANPOWER := 1 << 3
const PROVINCE_ECO := 1 << 4
const MILITARY := 1 << 6
const DIPLOMACY := 1 << 7
const MODIFIERS := 1 << 8
const MAP_CONTROL := 1 << 9

var available := false
var tag := ""
var runtime: UiRuntime
var view: UiView
var _directory := ""
var _flags: UiFlagCache
var _shield: Button
var _shield_glow: TextureRect
var _shield_pulse: Tween
var _shield_hovered := false
var _hover_target := ""
var _capital := 0
var _country: Dictionary
var _diplomacy: Dictionary
var _context: UiDataContext
var _relation: Dictionary
var _right: Container
var _notice: RichTextLabel
var _action_sheet: Control
var _page_body: Control
var _page_size := Vector2.ZERO
var _host_origin := Vector2.ZERO
var _background_sprite := ""
var _list_extension := 0.0
var _expanded := {}
var _opinions := Opinions.new()
var _subtab := 0
var _last_rows: Array = []
var _last_relations: Array = []
var _pending_refresh := 0
var _has_heir_age := false


func setup(directory: String, host_origin := Vector2.ZERO) -> void:
	if available or directory.is_empty():
		return
	var loaded := GameSession.assets.load_ui_document(directory, GUI)
	if not loaded.ok or not loaded.document.templates.has_all([FRAME, CATEGORY, ACTION, Opinions.ENTRY, RELATION_ROW, ENEMY_SHIELD, RIVAL_SHIELD]):
		return
	_directory = directory
	_host_origin = host_origin
	_flags = UiFlagCache.new(GameSession.assets)
	var doc: Dictionary = loaded.document.duplicate()
	var frame: Dictionary = doc.templates[FRAME].duplicate(true)
	var keep := ["domesticpanel_bg_top", "domesticpanel_bg_bottom", "topGold", "bottomGold", "window_title", "close_button",
		"countryshield", "countryshield_glow", "religion_icon", "secondary_religion_icon", "label_nation", "label_fog",
		"label_ruler", "monarch_gender", "monarch_heir_label", "heir_gender", "monarch_heir_name",
		"monarch_heir_info", "label_enemies", "enemies_box", "label_rivals", "rivals_box",
		"diplomatic_listbox", "diploaction_list", "button_view_player_country",
		"relation_bg", "relation_bg_2", "relation_value", "relation_value_2", "techgroup_icon"]
	keep.append_array(SUBTABS)
	keep.append_array(Opinions.CONTROLS)
	var stats := STATS.keys() + MILITARY_STATS
	for stat: String in stats:
		keep.append_array([stat + "_icon", stat + "_value"])
	for power: String in POWERS:
		keep.append_array(["ruler_" + power + "_icon", "ruler_" + power + "_value"])
	frame.children = frame.children.filter(func(item: Dictionary) -> bool: return item.name in keep)
	_background_sprite = str(Layout.child(frame, BACKGROUND).style.sprite)
	for item: Dictionary in frame.children:
		if item.kind == "text" and item.name not in ["window_title", "monarch_heir_label", "label_enemies", "label_rivals"]:
			item.style.text = ""
	var relation: Dictionary = doc.templates[RELATION_ROW].duplicate(true)
	doc.roots = [frame]
	for item: Dictionary in loaded.document.roots:
		if str(item.source_type).to_lower() == "positiontype":
			doc.roots.append(item)
	doc.templates = {CATEGORY: _action_template(doc.templates[CATEGORY], "category_icon"),
		ACTION: _action_template(doc.templates[ACTION], "action_icon"), Opinions.ENTRY: doc.templates[Opinions.ENTRY],
		RELATION_ROW: relation, ENEMY_SHIELD: doc.templates[ENEMY_SHIELD], RIVAL_SHIELD: doc.templates[RIVAL_SHIELD]}
	doc.coordinate_space = "baseline_1080"
	runtime = UiRuntime.new()
	add_child(runtime)
	GameSession.ui_font_cache.use_directory(directory)
	runtime.open_spec(doc, GameSession.ui_font_cache)
	view = runtime.view
	var background := view.get_control(BACKGROUND) as TextureRect
	if background.texture == null:
		return
	for stat: String in stats:
		var label := view.get_control(stat + "_value") as RichTextLabel
		if label == null:
			continue
		label.autowrap_mode = TextServer.AUTOWRAP_OFF
		if label.horizontal_alignment == HORIZONTAL_ALIGNMENT_RIGHT:
			# 统计框在 position + maxWidth 处右对齐，borderSize 只挪动左边和顶部。
			var source := Layout.child(frame, stat + "_value")
			label.offset_right += float(UiBuilder._extension_object(source.extensions, "bordersize").get("x", 0.0))
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	runtime.set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT)
	runtime.position = -_host_origin
	view.set_tooltip("close_button", _text("CLOSE"))
	view.bind_button("close_button", close_requested.emit)
	_shield = view.get_control("countryshield") as Button
	_shield.hide()
	_shield.disabled = true
	_shield.mouse_entered.connect(_set_shield_hovered.bind(true))
	_shield.mouse_exited.connect(_set_shield_hovered.bind(false))
	_shield_glow = view.get_control("countryshield_glow") as TextureRect
	_shield_glow.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_shield_glow.hide()
	view.bind_button("countryshield", _go_to_capital)
	var home := view.get_control("button_view_player_country") as Button
	home.tooltip_text = _text("VIEW_PLAYER_COUNTRY")
	view.bind_button("button_view_player_country", present.bind(""))
	var actions := view.get_control("diploaction_list") as ScrollContainer
	_right = actions.get_node("Items")
	_opinions.setup(runtime, directory, _flags, present)
	_notice = _label("", 15)
	_notice.add_theme_color_override("default_color", Color("#ffb49a"))
	_notice.hide()
	view.get_control(FRAME).add_child(_notice)
	for index in SUBTABS.size():
		view.bind_button(SUBTABS[index], _open_subtab.bind(index))
	view.set_tooltip(SUBTABS[0], _text("SHOW_DIPLOMATIC_ACTIONS"))
	view.set_tooltip(SUBTABS[2], _text("SHOW_DIPLOMATIC_FEEDBACK"))
	_notice.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	var heir_name := view.get_control("monarch_heir_name")
	heir_name.clip_contents = true
	for button: BaseButton in runtime.find_children("*", "BaseButton", true, false):
		button.focus_mode = Control.FOCUS_NONE
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	available = true
	_context = GameSession.ui_root_context.create_child("diplomacy")
	runtime.attach_context(_context)
	_context.watch(COUNTRY_SLICE, _on_relation_patch)
	GameSession.world_committed.connect(_on_world_committed)
	visibility_changed.connect(_queue_refresh.bind(REFRESH_ALL))
	visibility_changed.connect(_on_page_visibility)
	var panel := view.get_control(FRAME)
	var header := view.get_control("domesticpanel_bg_top") as TextureRect
	header.set_script(Layout.ArtHit)
	header.mouse_filter = Control.MOUSE_FILTER_STOP
	_page_body = Control.new()
	_page_body.set_meta("eu4_box", panel.get_meta("eu4_box", Vector2.ZERO))
	_page_body.mouse_filter = Control.MOUSE_FILTER_IGNORE
	panel.add_child(_page_body)
	_page_body.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	panel.move_child(_page_body, background.get_index() + 1)
	for child: Control in panel.get_children():
		if child != _page_body and child.get_meta("eu4_name", "") not in ["domesticpanel_bg_top", BACKGROUND, "window_title", "close_button"]:
			child.reparent(_page_body, false)
	_action_sheet = ActionSheet.new()
	_action_sheet.host_header = header
	_action_sheet.hide()
	panel.add_child(_action_sheet)
	panel.move_child(_action_sheet, _page_body.get_index() + 1)
	panel.move_child(view.get_control("close_button"), -1)
	_action_sheet.connect("closed", _on_action_sheet_closed)
	_layout_page()
	_action_sheet.resized.connect(_update_page_size)
	get_viewport().size_changed.connect(_layout_page)


func motion_definition() -> Control:
	return view.get_control(FRAME)


func _layout_page() -> void:
	var resolution := get_viewport_rect().size
	runtime.set_layout_resolution(resolution)
	var band := Layout.diplomacy_band(runtime.positions, resolution.y)
	var background := view.get_control(BACKGROUND) as TextureRect
	# Mod 自己声明了条件贴图时，直接采用它的选择。
	if _background_sprite.ends_with("_standard") and not _has_conditional_sprite(background):
		var art := GameSession.ui_font_cache.texture_for(_background_sprite.trim_suffix("standard") + str(band[0]))
		if art != null:
			background.texture = art
			Layout.fit_intrinsic_art(background, art)
	# 条件布局会保留既有的位移；这里只叠加列表档位的变化。
	var extension := float(band[1])
	for slot: String in ["diploaction_list", "diploopinion_list", "diplomatic_listbox"]:
		view.get_control(slot).size.y += extension - _list_extension
	view.get_control("button_view_player_country").position.y += extension - _list_extension
	_list_extension = extension
	var actions := view.get_control("diploaction_list") as ScrollContainer
	# 行动错误提示是本项目的内容，沿用行动列表的底边和宽度。
	_notice.size = Vector2(actions.size.x, 48)
	_notice.position = Vector2(actions.position.x, actions.get_rect().end.y - _notice.size.y)
	var panel := view.get_control(FRAME)
	_page_size = panel.position - _host_origin + background.get_rect().end
	_update_page_size()
	_last_relations.clear()
	_queue_refresh(REFRESH_ALL)


static func _has_conditional_sprite(control: Control) -> bool:
	var source: Dictionary = control.get_meta("ui_layout_source", {})
	for condition: Dictionary in source.get("extensions", []):
		if str(condition.key).to_lower() != "if_resolution" or condition.value.type != "object":
			continue
		for field: Dictionary in condition.value.value:
			if str(field.key).to_lower() in ["spritetype", "quadtexturesprite"]:
				return true
	return false


func _update_page_size() -> void:
	var extent := _page_size
	if _action_sheet.visible:
		var panel := view.get_control(FRAME)
		var header := view.get_control("domesticpanel_bg_top")
		extent = panel.position - _host_origin + header.get_rect().end.max(_action_sheet.get_rect().end)
	size = extent


## 空标签或玩家国家打开好感列表，外国打开互动页；分类展开状态跟随本局面板。
func present(country_tag: String) -> void:
	if not available:
		return
	var next := GameSession.get_player_country() if country_tag.is_empty() else country_tag
	if next != tag:
		close_action_sheet()
		if _action_sheet.visible:
			return
		tag = next
		_bind_country()
		_read_relation(_context.resolve(COUNTRY_SLICE, {}))
		_notice.hide()
		_pending_refresh |= REFRESH_ALL
	_subtab = 1 if tag == GameSession.get_player_country() else 0
	var parts := _pending_refresh | DRAW_RIGHT
	_pending_refresh = 0
	_refresh(parts)


func _bind_country() -> void:
	if not tag.is_empty():
		_context.subscribe(COUNTRY_SLICE, "player", "immediate", {"target": tag})


func _on_relation_patch(data: Dictionary) -> void:
	_read_relation(data)
	if _subtab == 0:
		_queue_refresh(DRAW_RIGHT)


func _read_relation(data: Dictionary) -> void:
	_relation = {}
	for relation: Dictionary in data.get("relations", []):
		if relation.tag == tag:
			_relation = relation
			break


func show_action_error(message: String) -> void:
	if available:
		UiRichText.set_source(_notice, message, GameSession.ui_font_cache)
		_notice.visible = not message.is_empty()


func _on_world_committed(change: Dictionary) -> void:
	var domains: int = change.domains
	if change.reset or change.month_ticked or domains & (DIPLOMACY | MAP_CONTROL):
		_opinions.invalidate()
	if not is_visible_in_tree() or tag.is_empty():
		return
	if change.reset:
		_queue_refresh(REFRESH_ALL)
		return
	var parts := 0
	var affected: PackedStringArray = change.countries
	var target_dirty := affected.is_empty() or tag in affected
	var pair_dirty := target_dirty or GameSession.get_player_country() in affected
	if change.month_ticked or (pair_dirty and domains & (DIPLOMACY | MAP_CONTROL)):
		parts |= READ_COUNTRY | READ_RELATIONS
	if target_dirty and domains & (MONARCH_PWR | MANPOWER | PROVINCE_ECO | MILITARY | MODIFIERS):
		parts |= READ_COUNTRY
	if target_dirty and domains & (PROVINCE_ECO | MODIFIERS):
		parts |= READ_RELATIONS
	if (target_dirty and domains & (MONARCH_PWR | MODIFIERS)) or (change.date_changed and _has_heir_age):
		parts |= READ_COURT
	if change.date_changed and _truce_expired():
		parts |= READ_COUNTRY | READ_RELATIONS
	if _subtab == 1 and (change.month_ticked or domains & (DIPLOMACY | MAP_CONTROL | MILITARY)):
		parts |= DRAW_RIGHT
	if _subtab == 0 and (change.date_changed or (pair_dirty and domains & (DIPLOMACY | MAP_CONTROL | MILITARY | MONARCH_PWR | MANPOWER | MODIFIERS))):
		parts |= DRAW_RIGHT
	if _subtab == 2 and domains & (MILITARY | MAP_CONTROL) and not _country.get("wars", []).is_empty():
		parts |= READ_COUNTRY
	_queue_refresh(parts)


func _truce_expired() -> bool:
	var date := ""
	for truce: Dictionary in _country.get("truces", []):
		if truce.active:
			if date.is_empty():
				date = str(GameSession.get_clock_state().get("date", ""))
			if date.naturalnocasecmp_to(str(truce.until)) >= 0:
				return true
	return false


func _queue_refresh(parts: int) -> void:
	if parts == 0 or not is_visible_in_tree():
		return
	if _pending_refresh == 0:
		_flush_refresh.call_deferred()
	_pending_refresh |= parts


func _flush_refresh() -> void:
	var parts := _pending_refresh
	_pending_refresh = 0
	if is_visible_in_tree():
		_refresh(parts)


func _refresh(parts: int) -> void:
	if parts == 0 or not available or not GameSession.is_started() or tag.is_empty():
		return
	var backend := GameSession.backend
	if parts & READ_COUNTRY:
		_country = backend.get_country_info(tag)
		_present_country()
	if parts & READ_RELATIONS:
		_diplomacy = backend.call("get_country_diplomacy", tag, false)
		_present_diplomacy()
	if parts & READ_COURT:
		_present_court(backend.get_country_court(tag))
	if parts & (READ_COUNTRY | READ_RELATIONS | DRAW_RIGHT):
		_render_right()


func _present_country() -> void:
	var foreign := _foreign()
	var name := str(_country.get("name", tag))
	view.set_tooltip(SUBTABS[1], _format("SHOW_OPINIONS", {"WHO|Y": name}))
	view.set_text("label_nation", name)
	var government: Variant = _country.get("country_rank_name", _country.get("government_name"))
	view.set_text("label_fog", "" if government == null else str(government))
	_present_shield(name, "" if government == null else str(government))
	_icon_frame("religion_icon", int(_country.get("religion_icon", 0)), _country.get("religion"))
	_icon_frame("secondary_religion_icon", int(_country.get("secondary_religion_icon", 0)), _country.get("secondary_religion"))
	_icon_frame("techgroup_icon", int(_country.get("tech_group_icon", 0)), _country.get("tech_group_name"))
	for name_key: String in STATS:
		if name_key == "prestige":
			continue
		_stat(name_key, _country.get(STATS[name_key][0]), _format(STATS[name_key][1], {"COUNTRY": name}))
	var soldiers: Variant = null
	if _country.has("armies"):
		soldiers = 0
		for army: Dictionary in _country.armies:
			soldiers += int(army.strength)
	_stat("land_forcelimit", soldiers, _format("DIP_LAND_FORCE", {"NAME|Y": name}))
	_stat("naval_forcelimit", null, _format("DIP_NAVAL_FORCE", {"NAME|Y": name}))
	_stat("manpower", _country.get("manpower", {}).get("available"), _format("DIP_MANPOWER_V", {"NAME": name}))
	view.set_visible("button_view_player_country", foreign)
	view.set_disabled(SUBTABS[0], not foreign)


func _present_court(court: Dictionary) -> void:
	var ruler: Dictionary = court.get("ruler", {})
	var heir: Dictionary = court.get("heir", {})
	_has_heir_age = int(heir.get("age", -1)) >= 0
	view.set_text("label_ruler", _text("INTERREGNUM") if ruler.is_empty() else _person_name(ruler))
	_present_heir(heir)
	_person_gender("monarch_gender", ruler)
	_person_gender("heir_gender", heir)
	for power: String in POWERS:
		var slot := "ruler_" + power
		view.set_visible(slot + "_icon", ruler.has(power))
		view.set_text(slot + "_value", str(ruler[power]) if ruler.has(power) else "")


func _present_diplomacy() -> void:
	_stat("prestige", _diplomacy.get("prestige"), _text("HINT_PRESTIGE_TITLE"))
	_set_opinion("relation", _diplomacy.get("target_opinion"), tag, _name(GameSession.get_player_country()))
	_set_opinion("relation_2", _diplomacy.get("player_opinion"), GameSession.get_player_country(), str(_country.get("name", tag)))
	_present_relations()


func _present_heir(heir: Dictionary) -> void:
	var name_label := view.get_control("monarch_heir_name") as RichTextLabel
	var age_label := view.get_control("monarch_heir_info") as RichTextLabel
	var person := _text("NO_HEIR") if heir.is_empty() else _person_name(heir)
	var age := int(heir.get("age", -1))
	view.set_text("monarch_heir_name", person)
	view.set_text("monarch_heir_info", "" if age < 0 else _format("AGE", {"AGE": age}))
	age_label.visible = age >= 0
	_tooltip(name_label, person if name_label.get_content_width() > name_label.size.x else "")


func _present_shield(country_name: String, rank_name: String) -> void:
	var flag := _flags.get_flag(_directory, tag, _shield.get_meta("eu4_sprite"))
	var capital: Variant = _country.get("capital")
	_capital = 0
	if capital is int and capital > 0 and GameSession.backend.get_province_position(capital).x >= 0.0:
		_capital = capital
	_shield.visible = flag != null
	_shield.disabled = flag == null or _capital == 0
	_shield.mouse_default_cursor_shape = Control.CURSOR_ARROW if _shield.disabled else Control.CURSOR_POINTING_HAND
	_shield.tooltip_text = country_name if rank_name.is_empty() else _format("RANK_OF_COUNTRY", {"RANK": rank_name, "COUNTRY": country_name})
	if flag != null:
		var style := StyleBoxTexture.new()
		style.texture = flag
		Layout.fit_intrinsic_art(_shield, flag)
		for state: String in ["normal", "hover", "pressed", "disabled", "focus"]:
			_shield.add_theme_stylebox_override(state, style)
	_update_shield_glow(flag != null and GameSession.is_recommended_opening_country(tag))
	_emit_shield_hover()


func _update_shield_glow(enabled: bool) -> void:
	if enabled == _shield_glow.visible:
		return
	_shield_glow.visible = enabled
	if _shield_pulse != null:
		_shield_pulse.kill()
		_shield_pulse = null
	if enabled:
		_shield_glow.self_modulate.a = 0.2
		_shield_pulse = _shield_glow.create_tween().set_loops().set_trans(Tween.TRANS_SINE)
		_shield_pulse.tween_property(_shield_glow, "self_modulate:a", 1.0, 1.15)
		_shield_pulse.tween_property(_shield_glow, "self_modulate:a", 0.2, 1.35)


func _on_page_visibility() -> void:
	if not is_visible_in_tree():
		_set_shield_hovered(false)
		close_action_sheet()


func _set_shield_hovered(hovered: bool) -> void:
	_shield_hovered = hovered
	_emit_shield_hover()


func _emit_shield_hover() -> void:
	var target := tag if _shield_hovered and _shield.is_visible_in_tree() else ""
	if target != _hover_target:
		_hover_target = target
		shield_hover_changed.emit(target)


func _go_to_capital() -> void:
	if _capital > 0 and not _shield.disabled:
		capital_requested.emit(_capital)


func _person_gender(slot: String, person: Dictionary) -> void:
	_icon_frame(slot, 0 if person.is_empty() else (1 if person.female else 2), _person_name(person))


func _icon_frame(slot: String, frame: int, tip: Variant) -> void:
	var icon := view.get_control(slot) as TextureRect
	icon.visible = frame > 0 and icon.texture != null
	if icon.visible:
		view.set_sprite_frame(slot, frame)
		_tooltip(icon, "" if tip == null else str(tip))


func _stat(key: String, value: Variant, tip: String) -> void:
	var text := "–" if value == null else str(value)
	if value != null and key in ["land_forcelimit", "manpower"]:
		var count := int(value)
		if count >= 1000000:
			@warning_ignore("integer_division")
			text = "%dM" % (count / 1000000)
		elif count >= 1000:
			@warning_ignore("integer_division")
			text = "%dk" % (count / 1000)
	view.set_text(key + "_value", text)
	if key in POWERS and value != null:
		tip = _format("CV_DIPLOMACY_TECH_LEVEL", {"NAME": tip, "LEVEL|Y": value})
	elif value != null:
		tip = "%s: %s" % [tip, value]
	_tooltip(view.get_control(key + "_icon"), tip)


func _set_opinion(slot: String, opinion: Variant, holder: String, other: String) -> void:
	var reverse := slot.ends_with("_2")
	var label := view.get_control("relation_value_2" if reverse else "relation_value")
	var frame := view.get_control("relation_bg_2" if reverse else "relation_bg")
	label.visible = opinion != null
	frame.visible = label.visible
	if label.visible:
		var number := int(opinion)
		var label_name := "relation_value_2" if reverse else "relation_value"
		view.set_text(label_name, "%+d" % number,
			Color("#eca69e") if number < 0 else Color("#cbe5b1"))
		var subject := tag if reverse else GameSession.get_player_country()
		view.set_tooltip_ref(label_name, "diplomacy.opinion", {"country": subject, "observer": holder})
		_tooltip(label, _opinion_text(holder, other, number))


func _present_relations() -> void:
	var relations: Array = [tag, _diplomacy.get("enemies", []), _diplomacy.get("rivals", [])]
	for key: String in RELATIONS:
		relations.append(_diplomacy.get(key, []))
	if _last_relations == relations:
		return
	_last_relations = relations
	_fill_shields(view.get_control("enemies_box"), relations[1], ENEMY_SHIELD)
	_fill_shields(view.get_control("rivals_box"), relations[2], RIVAL_SHIELD)
	var host := view.get_control("diplomatic_listbox").get_node("Items")
	_clear(host)
	var index := 3
	for key: String in RELATIONS:
		var tags: Array = Array(relations[index])
		index += 1
		if tags.is_empty():
			continue
		var row := runtime.instance_template(RELATION_ROW, host)
		row.custom_minimum_size.y = row.size.y
		var icon := view.get_control_in(row, "icon") as TextureRect
		icon.texture = GameSession.ui_font_cache.inline_icon(RELATIONS[key][0])
		Layout.fit_intrinsic_art(icon, icon.texture)
		var names := PackedStringArray()
		for country: String in tags:
			names.append(_name(country))
		_tooltip(icon, _format(RELATIONS[key][1], {
			"LIST": ", ".join(names), "SUBJECTTYPE": _text("vassal"),
			"SUBJECTTYPES": _text("HEADER_SUBJECTS"),
		}))
		_fill_shields(view.get_control_in(row, "box"), tags, ENEMY_SHIELD)


func _fill_shields(host: Control, countries: Variant, template: String) -> void:
	_clear(host)
	if countries.is_empty():
		return
	var canvas := Control.new()
	canvas.mouse_filter = Control.MOUSE_FILTER_IGNORE
	host.add_child(canvas)
	var definition := runtime.top_level_template(template)
	var right := definition.size.x
	for index in countries.size():
		var other := str(countries[index])
		var item := runtime.instance_template(template, canvas)
		var mark := view.get_control_in(item, "shield") as Button
		var flag := _flags.get_flag(_directory, other, mark.get_meta("eu4_sprite"))
		if flag != null:
			var style := StyleBoxTexture.new()
			style.texture = flag
			for state: String in ["normal", "hover", "pressed", "disabled", "focus"]:
				mark.add_theme_stylebox_override(state, style)
			Layout.fit_intrinsic_art(mark, flag)
		right = maxf(right, mark.position.x + mark.size.x * mark.scale.x)
		mark.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		mark.focus_mode = Control.FOCUS_NONE
		mark.tooltip_text = _name(other)
		mark.pressed.connect(present.bind(other))
	var gaps: int = countries.size() - 1
	var free_width := maxf(0.0, host.size.x - right)
	var pitch := minf(definition.size.x + float(host.get_meta("spacing")), free_width / maxi(1, gaps))
	var remaining := free_width - pitch * gaps
	var alignment: String = host.get_meta("alignment")
	var start := remaining if alignment == "right" else (remaining * 0.5 if alignment == "center" else 0.0)
	for index in countries.size():
		(canvas.get_child(index) as Control).position.x += start + index * pitch


func _open_subtab(index: int) -> void:
	if index == 0 and not _foreign():
		return
	_subtab = index
	_notice.hide()
	_refresh(READ_COUNTRY if index == 2 else DRAW_RIGHT)


func _toggle_group(group: String) -> void:
	if not _expanded.erase(group):
		_expanded[group] = true
	_notice.hide()
	_render_right()


func _render_right() -> void:
	for index in SUBTABS.size():
		view.set_sprite_frame(SUBTABS[index], 2 if index == _subtab else 1)
	_opinions.set_shown(_subtab == 1)
	view.set_visible("diploaction_list", _subtab != 1)
	if _subtab == 1:
		_opinions.present(tag)
		return
	var foreign := _foreign()
	var peace: bool = GameSession.get_player_country() in _diplomacy.get("wars", [])
	var can_offer := bool(_country.get("can_offer_peace", false))
	var declaration := bool(_country.get("can_declare_war", false))
	var reason := _declaration_hint()
	var visibility := ActionVisibility.context(tag, _country, _diplomacy, _relation) if foreign and _subtab == 0 else {}
	var shown := {}
	if foreign and _subtab == 0:
		for group: String in GROUPS:
			var keys: Array = GROUP_ROWS[group].filter(func(key: String) -> bool: return ActionVisibility.is_shown(key, visibility))
			if not keys.is_empty():
				shown[group] = keys
	var actions := {}
	if foreign and _subtab == 0:
		if _expanded.has("alliance"):
			actions.ALLIANCETITLE = _choice("is_allied", ["offer_alliance", "ALLIANCETITLE"], ["break_alliance", "CANCELALIANCETITLE"])
			actions.FORMJOINCOALITIONTITLE = _choice("coalition_member", ["join_coalition", "FORMCOALITIONTITLE"], ["leave_coalition", "LEAVE_COALITIONTITLE"])
		if _expanded.has("relation"):
			actions.IMPROVERELATIONTITLE = _choice("is_improving_relations", ["send_improve_relations", "IMPROVERELATIONTITLE"], ["recall_diplomat", "CANCEL_IMPROVERELATIONTITLE"])
			actions.INSULTTITLE = _action_state("send_insult", "INSULTTITLE")
		if _expanded.has("access"):
			actions.MILACCTITLE = _choice("has_military_access", ["request_military_access", "MILACCTITLE"], ["cancel_military_access", "CANCELMILACCTITLE"])
	var claim_targets: Array = _relation.get("claim_targets", []) if _expanded.has("covert") else []
	var claim_hint := ""
	var can_claim := bool(_relation.get("can_fabricate_claim", false))
	if _expanded.has("covert") and not can_claim:
		claim_hint = "FABRICATECLAIMDESC_NOPROV"
		if int(_context.resolve(COUNTRY_SLICE + ".diplomats_available", 0)) <= 0:
			claim_hint = "NODIPLOMATS"
		elif _relation.get("at_war", false):
			claim_hint = "FABRICATECLAIMDESC_AT_WAR"
	var details := _detail_lines()
	var state: Array = [tag, _subtab, _expanded.duplicate(), foreign, peace, can_offer,
		declaration, reason, actions, details, claim_targets, claim_hint, shown, _peace_hint()]
	if state == _last_rows:
		return
	_last_rows = state
	_clear(_right)
	if _subtab != 0:
		for line: String in details:
			var label := _label(line, 17)
			label.fit_content = true
			_right.add_child(label)
		return
	if foreign:
		_action_row(ACTION, "PEACETITLE" if peace else "WARTITLE",
			"requestpeace" if peace else "declarewar", _war_or_peace.bind(peace),
			can_offer if peace else declaration, _peace_hint() if peace else reason)
	for group: String in shown:
		var group_row := _action_row(CATEGORY, "DIPLOMACYACTION_CATEGORY_" + group, group,
			_toggle_group.bind(group), foreign, "")
		var expand := view.get_control_in(group_row, "expand") as TextureRect
		expand.texture = GameSession.ui_font_cache.inline_icon("GFX_diplo_expand_contract", 2 if _expanded.has(group) else 1)
		if not foreign or not _expanded.has(group):
			continue
		for key: String in shown[group]:
			if key == "FABRICATECLAIMTITLE":
				_present_claim_actions(claim_targets, claim_hint)
			elif actions.has(key):
				var action: Array = actions[key]
				_action_row(ACTION, action[1], "", _open_action.bind(action[0], action[1], []), action[2],
					_action_reason(str(action[3])), action[4], action[5])
			else:
				_action_row(ACTION, key, "", Callable(), false, "", 1 if key in DISABLED_ACCEPTANCE_ROWS else 0)


func _present_claim_actions(provinces: Array, reason := "") -> void:
	_action_row(ACTION, "FABRICATECLAIMTITLE", "", _open_action.bind("fabricate_claim", "FABRICATECLAIMTITLE", provinces),
		not provinces.is_empty() and reason.is_empty(), "" if reason.is_empty() else _text(reason))


func _action_description(title: String) -> String:
	var name := _name(tag)
	var description := _format(ACTION_DESCRIPTIONS[title], {"COUNTRY": name, "TARGET": name, "WHO": name})
	if title == "CHARTER_COMPANYTITLE":
		# 原版第二行起展示选定省份的价格明细，当前列表只展示行动说明。
		return description.get_slice("\n", 0)
	return description.strip_edges()


func _action_reason(code: String) -> String:
	match code:
		"": return ""
		"diplomacy_no_diplomat": return _text("NODIPLOMATS")
		"diplomacy_subject_restricted":
			return _text("THEY_SUBJECT" if not _diplomacy.get("overlords", []).is_empty() else "WE_SUBJECT")
		"diplomacy_coalition_ineligible":
			if _relation.has("aggressive_expansion") and int(_relation.aggressive_expansion) < 50:
				return _text("MINAGGRESSIVEEXPANSION")
			if _relation.get("allied", false):
				return _text("FORMCOALITION_OTHERALLIANCE")
			if _relation.get("at_war", false):
				return _text("FORMCOALITION_HASWAR")
			for truce: Dictionary in _country.get("truces", []):
				if truce.active and truce.other == GameSession.get_player_country():
					return _text("NO_TRUCE_COALITION")
		"diplomacy_already_in_coalition": return _format("COALITION_WHY_ALREADY", {"WHO": _name(tag)})
		"diplomacy_not_in_coalition": return _format("TRIG_IS_NOT_IN_COALITION_AGAINST", {"WHO": _name(tag)})
		"diplomacy_already_allied": return _text("ALLIEDWITHTHEM")
		"diplomacy_not_allied": return _format("BLOCK_OFFENSIVE_WARS_CANNOT_NOT_ALLY", {"COUNTRY": _name(tag)})
		"diplomacy_already_has_access": return _text("NO_WAR_MIL_ACC")
		"diplomacy_no_access": return _format("NOT_RECEIVES_MILITARY_ACCESS_TRIGGER", {"COUNTRY|Y": _name(tag)})
		"diplomacy_already_improving": return _format("IS_IMPROVE_RELATIONS", {"WHO": _name(tag)})
		"diplomacy_not_improving": return _format("IS_NOT_IMPROVE_RELATIONS", {"WHO": _name(tag)})
	return ""


func _action_details(quote: Dictionary) -> String:
	if quote.has("aggressive_expansion"):
		return _format("AGGRESSIVE_EXPANSION_OPINION", {"FROM": _name(GameSession.get_player_country()),
			"TO": _name(tag), "VAL|+": "%+d" % -int(quote.aggressive_expansion)})
	if not quote.get("needs_acceptance", false) or not quote.get("allowed", false):
		return ""
	var lines := PackedStringArray()
	lines.append(_format("DIPLO_POSITIVE", {"VAL|G": "§G%d§!" % int(quote.get("positive", 0))}))
	lines.append(_format("DIPLO_NEGATIVE", {"VAL|R": "§R%d§!" % int(quote.get("negative", 0))}))
	for reason: Dictionary in quote.get("reasons", []):
		var amount := int(reason.score)
		lines.append("%s %s%+d§!" % [reason.label, "§G" if amount >= 0 else "§R", amount])
	return "\n".join(lines)


func _choice(key: String, before: Array, after: Array) -> Array:
	var choice: Array = after if _relation.get(key, false) else before
	return _action_state(choice[0], choice[1])


func _action_state(action: String, title: String) -> Array:
	var quote: Dictionary = GameSession.backend.call("get_diplomatic_quote", action, tag)
	var allowed := bool(quote.get("allowed", _relation.get("can_" + action, false)))
	var code: Variant = quote.get("error_code", _relation.get(action + "_code", ""))
	var acceptance := 0
	if quote.get("needs_acceptance", false):
		acceptance = 2 if quote.get("accepted", false) else 1
	if action in ["join_coalition", "leave_coalition"] and _relation.has("aggressive_expansion"):
		quote["aggressive_expansion"] = _relation.aggressive_expansion
	return [action, title, allowed, code, acceptance, quote]


func _detail_lines() -> PackedStringArray:
	var lines := PackedStringArray()
	if _subtab == 2:
		for war: Dictionary in _country.get("wars", []):
			if war.status == "ongoing":
				var title := _format("NORMAL_WAR_NAME", {"ORDER": "", "FIRST": _adjective(war.attacker), "SECOND": _adjective(war.defender)})
				var score := str(war.get("score", ""))
				lines.append("%s\n%s%s" % [title, _date(war.started_on), "" if score.is_empty() else "\n" + _text("DIPLO_WAR_SCORE") + score])
		for truce: Dictionary in _country.get("truces", []):
			if truce.active:
				lines.append(_format("TRUCE_DIPVIEW_IRO", {"WHO": truce.other_name, "DATE": _date(truce.until)}))
		if lines.is_empty():
			lines.append(_text("ATPEACE"))
	return lines


func _opinion_text(holder: String, other: String, amount: int) -> String:
	return _format("OPINIONOF_IS", {"WHO_ADJ": _adjective(holder), "NAME": other, "VAL|+": "%+d" % amount})


func _adjective(country: String) -> String:
	var value := str(GameSession.assets.localisation_source(country + "_ADJ"))
	return _name(country) if value.is_empty() else value


func _date(date: String) -> String:
	var parts := date.split(".")
	if parts.size() != 3 or int(parts[1]) not in range(1, 13):
		return date
	return _format("LONG_EU3_DATE_STRING", {"DD": int(parts[2]), "MONTH": _text(MONTHS[int(parts[1]) - 1]), "YYYY": parts[0]})


func _declaration_hint() -> String:
	match str(_country.get("declare_war_code", "")):
		"war.truce":
			for truce: Dictionary in _country.get("truces", []):
				if truce.active and truce.other == GameSession.get_player_country():
					return _format("TRUCE_DIPVIEW_IRO", {"WHO": _name(tag), "DATE": _date(truce.until)})
		"war.friendly_target":
			return _format("DIPIRO_ALLIED_WITH", {"NAME": _name(tag)})
		"war.subject_restricted":
			return _text("CANNOT_DECLARE_WARS_OTHER_THAN_INDEPENDENCE_WARS")
	return ""


func _peace_hint() -> String:
	match str(_country.get("peace_code", "")):
		"peace.subject_separate_peace":
			return _text("PEACE_DEAL_SUBJECTS")
		"peace.not_war_leader", "peace.coalition_separate_peace":
			return _format("WAR_OVERVIEW_NO_PEACE", {"COUNTRY": _name(tag)})
		"diplomacy_no_diplomat":
			return _text("NODIPLOMATS")
	return ""


func _action_row(template: String, title: String, sprite: String, press: Callable, enabled: bool, hint: String, acceptance: int = 0, quote: Dictionary = {}) -> Control:
	var row := runtime.instance_template(template, _right)
	row.custom_minimum_size.y = row.size.y
	var button := view.get_control_in(row, "button_diploaction") as Button
	var icon := view.get_control_in(row, "category_icon" if template == CATEGORY else "action_icon") as TextureRect
	var caption := _text(title)
	button.text = _plain(caption)
	button.tooltip_text = ""
	button.focus_mode = Control.FOCUS_NONE
	button.disabled = not enabled
	if sprite in ["declarewar", "requestpeace"]:
		var texture := GameSession.ui_font_cache.inline_icon("GFX_diploaction_sub_buttons", 2 if sprite == "declarewar" else 1)
		var style := StyleBoxTexture.new()
		style.texture = texture
		for state: String in ["normal", "hover", "pressed", "disabled", "focus"]:
			button.add_theme_stylebox_override(state, style)
	icon.visible = not sprite.is_empty()
	if icon.visible:
		icon.texture = GameSession.ui_font_cache.inline_icon("GFX_diplomacy_action_" + sprite)
	if template == ACTION:
		var diplomat := view.get_control_in(row, "diplomat") as TextureRect
		diplomat.visible = title in DIPLOMAT_ROWS
		var ai_accept := view.get_control_in(row, "ai_accept") as TextureRect
		ai_accept.visible = acceptance != 0
		if ai_accept.visible:
			ai_accept.texture = GameSession.ui_font_cache.inline_icon("GFX_diplomacy_arrowupdown", acceptance)
		var description := _action_description(title)
		if not enabled:
			description += "\n\n§R" + (hint if not hint.is_empty() else _text("DISABLED")) + "§!"
		elif quote.get("needs_acceptance", false):
			description += "\n\n" + _text("DIPLOMACYACTION_ACCEPT" if quote.get("accepted", false) else "DIPLOMACYACTION_NOACCEPT")
		GameSession.ui_tooltip_manager.set_text_tooltip(button, description, _action_details(quote))
	if not enabled or acceptance == 1:
		button.material = GameSession.ui_feedback.disabled_material()
		button.set_meta("menu_local_visual", true)
	if enabled:
		button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		button.pressed.connect(press)
		button.mouse_entered.connect(func(): button.self_modulate = Color(1.16, 1.16, 1.16))
		button.mouse_exited.connect(func(): button.self_modulate = Color.WHITE)
	return row


func _war_or_peace(peace: bool) -> void:
	_notice.hide()
	if peace:
		peace_requested.emit(tag)
	else:
		war_requested.emit(tag)


func _open_action(action: String, title: String, claims: Array) -> void:
	_notice.hide()
	_action_sheet.call("open_for", _directory, action, tag, title, claims)
	if _action_sheet.visible:
		_set_body_visible(false)
		_context.set_active(false)
		_update_page_size()


func close_action_sheet() -> bool:
	if _action_sheet == null or not _action_sheet.visible:
		return false
	_action_sheet.call("dismiss")
	return true


func _on_action_sheet_closed() -> void:
	_set_body_visible(true)
	_context.set_active(is_visible_in_tree())
	size = _page_size
	_last_rows.clear()
	_queue_refresh(REFRESH_ALL)


func set_declaration_visible(shown: bool) -> void:
	_set_body_visible(not shown)
	_context.set_active(not shown and is_visible_in_tree())


func _set_body_visible(shown: bool) -> void:
	if not shown:
		_set_shield_hovered(false)
	_page_body.visible = shown
	view.set_visible(BACKGROUND, shown)


func _foreign() -> bool:
	var player := GameSession.get_player_country()
	return not player.is_empty() and not _country.is_empty() and player != tag


func _name(country: String) -> String:
	return _text(country)


func _text(key: String) -> String:
	return GameSession.assets.localisation_source(key)


func _format(key: String, values: Dictionary) -> String:
	var message := _text(key)
	for field: String in values:
		message = message.replace("$" + field + "$", str(values[field]))
	return message


func _plain(message: String) -> String:
	var result := ""
	for segment: Dictionary in GameSession.assets.compile_rich_text(message):
		if segment.kind == "plain":
			result += segment.text
		elif segment.kind == "concept":
			result += segment.label
	return result


static func _person_name(person: Dictionary) -> String:
	return ("%s %s" % [person.get("name", ""), person.get("dynasty", "")]).strip_edges()


func _label(text: String, font_size: int) -> RichTextLabel:
	var label := RichTextLabel.new()
	label.scroll_active = false
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	var font := GameSession.ui_font_cache.font_for("vic_18")
	if font != null:
		label.add_theme_font_override("normal_font", font)
	label.add_theme_font_size_override("normal_font_size", font_size)
	UiRichText.set_source(label, text, GameSession.ui_font_cache)
	return label


static func _tooltip(control: Control, tip: String) -> void:
	control.tooltip_text = tip
	control.mouse_filter = Control.MOUSE_FILTER_PASS if not tip.is_empty() else Control.MOUSE_FILTER_IGNORE


static func _clear(host: Node) -> void:
	for node: Node in host.get_children():
		host.remove_child(node)
		node.queue_free()


static func _action_template(source: Dictionary, icon_name: String) -> Dictionary:
	var spec := source.duplicate()
	spec.children = spec.children.filter(func(item: Dictionary) -> bool:
		return item.name in ["button_diploaction", "expand", icon_name, "diplomat", "ai_accept"])
	return spec
