# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested
signal war_requested(tag: String)
signal peace_requested(tag: String)
signal capital_requested(province_id: int)
signal shield_hover_changed(tag: String)

const Commerce := preload("res://scenes/game/binders/commerce_window.gd")
var _covert: Commerce
var _power_dialog: UiRuntime
const POWER_TITLES := {
	"great_power_take_on_debt": "TAKEONDEBTTITLE",
	"great_power_influence_nation": "INFLUENCENATIONTITLE",
	"great_power_break_alliance": "BREAKALLIANCETITLE",
	"great_power_intervene_in_war": "INTERVENEINWARTITLE",
}
const GUI := "interface/countrydiplomacyview.gui"
const FRAME := "countrydiplomacyview"
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const UiValue := preload("res://ui/runtime/ui_value.gd")
const STOCK_GLOW := preload("res://ui/runtime/ui_stock_glow.gd")
const BACKGROUND := "domesticpanel_bg_bottom"
const RELATION_ROW := "countrydiplomacyview_diplistitem"
const ENEMY_SHIELD := "countrydiplomacyview_shielditem"
const TRUCE_SHIELD := "countrydiplomacyview_shieldprogressitem"
const Progress := preload("res://ui/runtime/ui_progress.gd")
const RIVAL_SHIELD := "countrydiplomacyview_shielditem_rival"
const CATEGORY := "diploactionentry_category"
const ACTION := "diploactionentry"
const Opinions := preload("res://scenes/game/binders/diplomacy_opinions.gd")
const ActionVisibility := preload("res://scenes/game/binders/eu4_action_visibility.gd")
const ActionSheet := preload("res://scenes/game/binders/eu4_action_sheet.gd")
const RivalPicker := preload("res://scenes/game/binders/eu4_rival_picker.gd")
const StockDialog := preload("res://scenes/save/stock_dialog.gd")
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
const ANNEX_ROW := "ANNEXVASSAL"
const CANCEL_ANNEX_ROW := "CANCELANNEX"
const ANNEX_TITLE := "ANNEXTITLE"
const CANCEL_ANNEX_TITLE := "CANCEL_ANNEXTITLE"
const RELEASE_TITLE := "PEACE_GRANT_INDEPENDENCE"
const TRIBUTARY_ACTIONS := {
	"TRIBUTARYTITLE": "offer_tributary", "ASKFORTRIBUTARYTITLE": "ask_for_tributary",
	"CANCELTRIBUTARYTITLE": "break_tributary",
}
const GROUP_ROWS := {
	"alliance": ["ALLIANCETITLE", "OFFERSUPPORTINDEPENDENCETITLE", "FORMJOINCOALITIONTITLE", "OFFERCONDOTTIERITITLE"],
	"influence": ["ENFORCEPEACETITLE", "VASSALTITLE", "CONVERT_TRIBUTARY_TO_VASSAL_DIPLO_ACTION", "CURRYFAVORSTITLE", "TRIBUTARYTITLE", "ASKFORTRIBUTARYTITLE", "CANCELTRIBUTARYTITLE", "GUARANTTITLE", "THREATENWARTITLE", ANNEX_ROW, CANCEL_ANNEX_ROW, RELEASE_TITLE],
	"relation": ["IMPROVERELATIONTITLE", "INSULTTITLE"],
	"dynasty": ["RMTITLE", "CLAIMTITLE"],
	"covert": ["BUILDSPYNETWORKTITLE", "COUNTERESPIONAGETITLE", "FABRICATECLAIMTITLE", "JUSTIFY_TRADE_CONFLICTTITLE", "STEALMAPTITLE", "SUPPORTREBELSTITLE", "SABOTAGETITLE", "SOWDISCONTENTTITLE", "AGITATEFORLIBERTYTITLE", "INFILTRATETITLE", "CORRUPTOFFICIALSTITLE", "SLANDERMERCHANTSTITLE", "SABOTAGERECRUITMENTTITLE"],
	"economy": ["TRANSFER_TRADE_POWERTITLE", "STEER_TRADETITLE", "EMBARGOTITLE", "SENDGIFTTITLE", "OFFERLOANTITLE", "WAR_SUBSIDIESTITLE", "SELLPROVTITLE", "SELLSHIPSTITLE", "CHARTER_COMPANYTITLE", "OFFER_KNOWLEDGESHARETITLE", "ASK_KNOWLEDGESHARETITLE"],
	"access": ["MILACCTITLE", "OFFERMILACCTITLE", "NAVALACCTITLE", "OFFER_NAVALACCTITLE", "SHAREMAPTITLE"],
	"favors": ["TRADE_FAVORS_FOR_TRUST_DIPLO_ACTION", "TRADE_FAVORS_FOR_GOLD_DIPLO_ACTION", "TRADE_FAVORS_FOR_MEN_DIPLO_ACTION", "TRADE_FAVORS_FOR_SAILORS_DIPLO_ACTION", "TRADE_FAVORS_FOR_HEIR_DIPLO_ACTION", "PREPARE_FOR_WAR", "BREAKALLIANCE_FAVORTITLE", "RETURN_CORETITLE", "REDUCE_OPINIONTITLE"],
	"great_powers": ["TAKEONDEBTTITLE", "INFLUENCENATIONTITLE", "INTERVENEINWARTITLE", "BREAKALLIANCETITLE"],
}
const DIPLOMAT_ROWS := ["VASSALTITLE", RELEASE_TITLE, "TRIBUTARYTITLE", "ASKFORTRIBUTARYTITLE", "CANCELTRIBUTARYTITLE", "CURRYFAVORSTITLE", "IMPROVERELATIONTITLE", "CANCEL_IMPROVERELATIONTITLE", "BUILDSPYNETWORKTITLE", "COUNTERESPIONAGETITLE", "RMTITLE", "BREAKRMTITLE", "GUARANTTITLE", "REVOKEGUARANTTITLE", "OFFERMILACCTITLE", "REVOKEMILACCTITLE"]
const DISABLED_ACCEPTANCE_ROWS := ["OFFERSUPPORTINDEPENDENCETITLE", "TRANSFER_TRADE_POWERTITLE", "STEER_TRADETITLE", "OFFERLOANTITLE", "SELLPROVTITLE", "SELLSHIPSTITLE", "CHARTER_COMPANYTITLE", "OFFER_KNOWLEDGESHARETITLE", "ASK_KNOWLEDGESHARETITLE", "NAVALACCTITLE", "OFFER_NAVALACCTITLE", "SHAREMAPTITLE"]
const ACTION_DESCRIPTIONS := {
	"WARTITLE": "WARDESC", "PEACETITLE": "PEACE_ACTIVITY", "ALLIANCETITLE": "ALLIANCENEWDESC", "CANCELALIANCETITLE": "BREAKALLIANCENEWDESC",
	"OFFERSUPPORTINDEPENDENCETITLE": "OFFERSUPPORTINDEPENDENCENEWDESC",
	"FORMCOALITIONTITLE": "FORM_COALITION_AGAINST", "FORMJOINCOALITIONTITLE": "JOIN_COALITION_AGAINST",
	"LEAVE_COALITIONTITLE": "LEAVE_COALITION_REQ_DESC", "OFFERCONDOTTIERITITLE": "OFFERCONDOTTIERI_DESC",
	"ENFORCEPEACETITLE": "ENFORCEPEACEDESC", "CONVERT_TRIBUTARY_TO_VASSAL_DIPLO_ACTION": "WE_CONVERT_TRIBUTARY_TO_VASSAL_SETUP",
	"VASSALTITLE": "VASSALNEWDESC", RELEASE_TITLE: "RELEASE_VASSAL_TOOLTIP",
	"CURRYFAVORSTITLE": "CURRYFAVORSDESC",
	"TRIBUTARYTITLE": "TRIBUTARYDESC", "CANCELTRIBUTARYTITLE": "CANCELTRIBUTARYDESC",
	"ASKFORTRIBUTARYTITLE": "ASKFORTRIBUTARYDESC", "THREATENWARTITLE": "THREATENWARDESC",
	"GUARANTTITLE": "GUARANTDESC", "REVOKEGUARANTTITLE": "REVOKEGUARANTDESC",
	"IMPROVERELATIONTITLE": "IMPROVERELATIONDESC", "CANCEL_IMPROVERELATIONTITLE": "CANCEL_IMPROVERELATIONDESC",
	"INSULTTITLE": "INSULTDESC", "RMTITLE": "RMDESCR", "BREAKRMTITLE": "BREAKMARNEWDESC", "CLAIMTITLE": "CLAIMDESC",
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
	"REVOKEMILACCTITLE": "REVOKEMILACCDESC",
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
	ANNEX_TITLE: "ANNEXDESC", CANCEL_ANNEX_TITLE: "CANCEL_ANNEXDESC",
}
const RELATIONS := {
	"marriages": ["GFX_diplomacy_royalmarriage", "DIPIRO_RM_WITH"],
	"wars": ["GFX_diplomacy_war", "ATWARWITH"],
	"allies": ["GFX_diplomacy_alliances", "ALLIEDWITH"],
	"truces": ["GFX_diplomacy_truce", "TRUCEWITH"],
	"casus_belli": ["GFX_diplomacy_casusbellis", "CASUS_BELLIS"],
	"guarantees": ["GFX_diplomacy_guaranting", "GUARANTING"],
	"guaranteed_by": ["GFX_diplomacy_guaranteed", "GUARANTEED"],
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
const MONARCH_PWR := AugustusSession.DIRTY_MONARCH_PWR
const MANPOWER := AugustusSession.DIRTY_MANPOWER
const PROVINCE_ECO := AugustusSession.DIRTY_PROVINCE_ECO
const MILITARY := AugustusSession.DIRTY_MILITARY
const DIPLOMACY := AugustusSession.DIRTY_DIPLOMACY
const MODIFIERS := AugustusSession.DIRTY_MODIFIERS
const MAP_CONTROL := AugustusSession.DIRTY_MAP_CONTROL
const DYNAMIC_COUNTRIES := AugustusSession.DIRTY_DYNAMIC_COUNTRIES

var available := false
var tag := ""
var runtime: UiRuntime
var view: UiView
var _directory := ""
var _flags: UiFlagCache
var _shield: Button
var _shield_glow: TextureRect
var _shield_pulse: Tween
var _shield_glow_range: float
var _shield_hovered := false
var _hover_target := ""
var _capital := 0
var _country: Dictionary
var _diplomacy: Dictionary
var _refresh_id := 0
var _actor: Dictionary = {}
var _quotes: Dictionary = {}
var _scripted_rows: Array = []
var _scripted_loading := false
var _relation: Dictionary
var _right: Container
var _notice: RichTextLabel
var _action_sheet: Control
var _rival_picker: RivalPicker
var _rival_quote: Dictionary = {}
var _rival_dialog: Window
var _rival_pending := false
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
		"label_rivals_not_possible", RivalPicker.WINDOW,
		"diplomatic_listbox", "diploaction_list", "button_view_player_country",
		"relation_bg", "relation_bg_2", "relation_value", "relation_value_2", "techgroup_icon"]
	keep.append_array(["spy_icon", "spy_value"])
	keep.append_array(SUBTABS)
	keep.append_array(Opinions.CONTROLS)
	var stats := STATS.keys() + MILITARY_STATS
	for stat: String in stats:
		keep.append_array([stat + "_icon", stat + "_value"])
	for power: String in POWERS:
		keep.append_array(["ruler_" + power + "_icon", "ruler_" + power + "_value"])
	frame.children = frame.children.filter(func(item: Dictionary) -> bool: return item.name in keep or UiBuilder.contains_scripted(item))
	_background_sprite = str(Layout.child(frame, BACKGROUND).style.sprite)
	for item: Dictionary in frame.children:
		if item.kind == "text" and UiBuilder.scripted_widget(item).is_empty() and item.name not in ["window_title", "monarch_heir_label", "label_enemies", "label_rivals", "label_rivals_not_possible"]:
			item.style.text = ""
	var relation: Dictionary = doc.templates[RELATION_ROW].duplicate(true)
	doc.roots = [frame]
	for item: Dictionary in loaded.document.roots:
		if str(item.source_type).to_lower() == "positiontype":
			doc.roots.append(item)
	doc.templates = {CATEGORY: _action_template(doc.templates[CATEGORY], "category_icon"),
		ACTION: _action_template(doc.templates[ACTION], "action_icon"), Opinions.ENTRY: doc.templates[Opinions.ENTRY],
		RELATION_ROW: relation, ENEMY_SHIELD: doc.templates[ENEMY_SHIELD], RIVAL_SHIELD: doc.templates[RIVAL_SHIELD]}
	if loaded.document.templates.has(TRUCE_SHIELD):
		doc.templates[TRUCE_SHIELD] = loaded.document.templates[TRUCE_SHIELD]
	if loaded.document.templates.has(RivalPicker.ENTRY):
		var candidate: Dictionary = loaded.document.templates[RivalPicker.ENTRY].duplicate()
		UiRuntime.park_at_slot(candidate)
		doc.templates[RivalPicker.ENTRY] = candidate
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
	_shield_glow_range = GameSession.assets.load_eu4_shield_glow_range(_directory)
	view.bind_button("countryshield", _go_to_capital)
	var home := view.get_control("button_view_player_country") as Button
	home.tooltip_text = _text("VIEW_PLAYER_COUNTRY")
	view.bind_button("button_view_player_country", present.bind(""))
	var actions := view.get_control("diploaction_list") as ScrollContainer
	_right = actions.get_node("Items")
	_opinions.setup(runtime, directory, _flags, present)
	_notice = _label("", 15)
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
		if child != _page_body and child.get_meta("eu4_name", "") not in ["domesticpanel_bg_top", BACKGROUND, "window_title", "close_button", RivalPicker.WINDOW]:
			child.reparent(_page_body, false)
	_rival_picker = RivalPicker.new()
	panel.add_child(_rival_picker)
	_rival_picker.setup(runtime, panel)
	_rival_picker.closed.connect(_on_rival_picker_closed)
	_action_sheet = ActionSheet.new()
	_action_sheet.host_header = header
	_action_sheet.hide()
	panel.add_child(_action_sheet)
	panel.move_child(_action_sheet, _page_body.get_index() + 1)
	panel.move_child(view.get_control("close_button"), -1)
	_action_sheet.connect("closed", _on_action_sheet_closed)
	_action_sheet.connect("reply_failed", show_action_error)
	_layout_page()
	_action_sheet.resized.connect(_update_page_size)
	get_viewport().size_changed.connect(_layout_page)
	runtime.register_dynamic_overlay(panel, FRAME, func() -> Dictionary: return {"country": tag})
	_refresh_id = runtime.watch_refresh(self, panel, _matches_commit, _on_world_committed)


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
	if _action_sheet.visible or _rival_picker.is_open():
		var panel := view.get_control(FRAME)
		var header := view.get_control("domesticpanel_bg_top")
		var edge := _action_sheet.get_rect().end if _action_sheet.visible else _rival_picker.panel_end()
		extent = panel.position - _host_origin + header.get_rect().end.max(edge)
	size = extent


## 空标签或玩家国家打开好感列表，外国打开互动页；分类展开状态跟随本局面板。
func present(country_tag: String) -> void:
	if country_tag != tag:
		_dismiss_power()
	if not available:
		return
	var next := GameSession.get_player_country() if country_tag.is_empty() else country_tag
	if next != tag:
		close_rival_picker()
		if is_instance_valid(_covert):
			_covert.dismiss()
		close_action_sheet()
		if _action_sheet.visible:
			return
		tag = next
		_scripted_rows = []
		runtime.refresh_dynamic_overlay(FRAME)
		_notice.hide()
		_pending_refresh |= REFRESH_ALL
	_subtab = 1 if tag == GameSession.get_player_country() else 0
	var parts := _pending_refresh | DRAW_RIGHT
	_pending_refresh = 0
	_refresh(parts)


func show_action_error(message: String) -> void:
	if available:
		UiRichText.set_source(_notice, UiValue.negative(message), GameSession.ui_font_cache)
		_notice.visible = not message.is_empty()


func _matches_commit(change: Dictionary) -> bool:
	return change.get("reset", false) or change.get("date_changed", false) \
		or (int(change.get("domains", 0)) & ~AugustusSession.DIRTY_CLOCK) != 0


func _on_world_committed(change: Dictionary) -> void:
	var domains := int(change.get("domains", 0))
	if change.get("reset", false):
		_scripted_rows = []
	if change.get("reset", false) or change.get("month_ticked", false) or domains & (AugustusSession.DIRTY_COURT | AugustusSession.DIRTY_SUCCESSION | DIPLOMACY | MAP_CONTROL | DYNAMIC_COUNTRIES):
		_opinions.invalidate()
	_refresh(REFRESH_ALL)
	refresh_rival_picker()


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
	if not _page_body.is_visible_in_tree():
		_pending_refresh |= parts
		return
	var requested := PackedStringArray()
	if parts & READ_COUNTRY: requested.append("country")
	if parts & READ_RELATIONS: requested.append("relations")
	if parts & READ_COURT: requested.append("court")
	if _subtab == 0 and tag != GameSession.get_player_country():
		requested.append("player_target")
		requested.append("quotes")
		var scripted := GameSession.get_scripted_diplomacy(tag)
		_scripted_loading = scripted.get("loading", false)
		if not _scripted_loading:
			_scripted_rows = scripted.get("rows", [])
	var groups := _expanded.keys()
	groups.erase("covert") # 间谍行动由席位总览统一提供，避免重复试算宣称。
	var data: Dictionary = GameSession.session.get_diplomacy_panel(tag, requested, PackedStringArray(groups))
	_relation = data.get("player_target", {})
	_actor = data.get("actor", {})
	_quotes = data.get("quotes", {})
	if data.has("country"):
		_country = data.country
		_present_country()
	if data.has("relations"):
		_diplomacy = data.relations
		_present_diplomacy()
	if data.has("court"):
		_present_court(data.court)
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
	_tooltip(name_label, (person + "\n" + str(_relation.get("succession", ""))).strip_edges())


func _present_shield(country_name: String, rank_name: String) -> void:
	var flag := _flags.bind_button(_shield, _directory, tag, _shield.get_meta("eu4_sprite"))
	var capital: Variant = _country.get("capital")
	_capital = 0
	if capital is int and capital > 0 and GameSession.backend.get_province_position(capital).x >= 0.0:
		_capital = capital
	_shield.visible = flag != null
	_shield.disabled = flag == null or _capital == 0
	_shield.mouse_default_cursor_shape = Control.CURSOR_ARROW if _shield.disabled else Control.CURSOR_POINTING_HAND
	_shield.tooltip_text = country_name if rank_name.is_empty() else _format("RANK_OF_COUNTRY", {"RANK": rank_name, "COUNTRY": country_name})
	if flag != null:
		Layout.fit_intrinsic_art(_shield, flag)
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
		_shield_pulse = STOCK_GLOW.shield(_shield_glow, _shield_glow_range, PI * 0.5)


func _on_page_visibility() -> void:
	if not is_visible_in_tree():
		_dismiss_power()
		if is_instance_valid(_covert):
			_covert.dismiss()
		_set_shield_hovered(false)
		close_rival_picker()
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
		view.set_text(label_name, UiValue.styled("%+d" % number, "threshold", number))
		var subject := tag if reverse else GameSession.get_player_country()
		view.set_tooltip_ref(label_name, "diplomacy.opinion", {"country": subject, "observer": holder})
		_tooltip(label, _opinion_text(holder, other, number))


func _present_relations() -> void:
	var editable := tag == GameSession.get_player_country()
	var rival_slots := int(_diplomacy.get("rival_slots", 0)) if editable else 0
	var rivals_possible := bool(_diplomacy.get("rivals_possible", true))
	var rivals: Array = Array(_diplomacy.get("rivals", []))
	var relations: Array = [tag, _diplomacy.get("enemies", []), rivals, editable, rival_slots, rivals_possible,
		_diplomacy.get("war_relations", []),
		_diplomacy.get("subject_relations", {}), _diplomacy.get("tributary_overlords", []), _diplomacy.get("tributaries", [])]
	for key: String in RELATIONS:
		relations.append(_diplomacy.get(key, []))
	if _last_relations == relations:
		return
	_last_relations = relations
	_fill_shields(view.get_control("enemies_box"), relations[1], ENEMY_SHIELD)
	var slots := rivals.duplicate()
	if editable and rivals_possible and rival_slots > slots.size():
		slots.resize(rival_slots)
		for index in range(rivals.size(), slots.size()):
			slots[index] = ""
	_fill_shields(view.get_control("rivals_box"), slots, RIVAL_SHIELD, editable)
	var no_rivals := editable and rivals.is_empty() and not rivals_possible
	view.set_visible("label_rivals", not no_rivals)
	var unavailable := view.get_control("label_rivals_not_possible")
	if unavailable != null:
		unavailable.visible = no_rivals
	var host := UiListController.replace_contents(view.get_control("diplomatic_listbox").get_node("Items"))
	for key: String in RELATIONS:
		if key == "overlords" or key == "subjects":
			_subject_rows(host, key == "overlords")
			continue
		var tags: Array = Array(_diplomacy.get(key, []))
		var entries := {}
		if key in ["truces", "casus_belli"] and _diplomacy.has("war_relations"):
			tags = []
			for entry: Dictionary in _diplomacy.war_relations:
				if entry.icon == RELATIONS[key][0]:
					tags.append(entry.tag)
					entries[entry.tag] = entry
		if tags.is_empty():
			continue
		_relation_row(host, tags, RELATIONS[key][0], _format(RELATIONS[key][1], {"LIST": _relation_names(tags)}), entries)


func _subject_rows(host: Control, as_subject: bool) -> void:
	var key := "overlords" if as_subject else "subjects"
	var tribute_key := "tributary_overlords" if as_subject else "tributaries"
	var details: Dictionary = _diplomacy.get("subject_relations", {})
	var groups := {}
	var tags: Array = Array(_diplomacy.get(key, []))
	var tributaries: Array = Array(_diplomacy.get(tribute_key, []))
	for country: String in tags + tributaries:
		var relation: Dictionary = details.get(country, {})
		var view_class := int(relation.get("diplomacy_view_class", 1))
		if view_class == 0:
			continue
		var tribute := country in tributaries and country not in tags
		var type_id := str(relation.get("type_id", "tributary_state" if tribute else ""))
		var group_id: Variant = type_id if view_class == 1 else view_class
		if not groups.has(group_id):
			var fallback := ("GFX_diplomacy_amtributary" if as_subject else "GFX_diplomacy_leadtributary") if tribute else str(RELATIONS[key][0])
			groups[group_id] = {"sprite": str(relation.get("sprite", fallback)), "types": {}, "tags": []}
		var group: Dictionary = groups[group_id]
		if country in group.tags:
			continue
		group.tags.append(country)
		if not group.types.has(type_id):
			group.types[type_id] = []
		group.types[type_id].append(country)
	for group: Dictionary in groups.values():
		var lines := PackedStringArray()
		for type_id: String in group.types:
			lines.append(_format(RELATIONS[key][1], {
				"LIST": _relation_names(group.types[type_id]),
				"SUBJECTTYPE": _text_or(type_id + "_title", _text("LEDGER_SUBJECT")).to_lower(),
				"SUBJECTTYPES": _text_or(type_id + "_title_plural", _text("HEADER_SUBJECTS")),
			}))
		_relation_row(host, group.tags, group.sprite, "\n".join(lines))


func _relation_names(countries: Array) -> String:
	var names := PackedStringArray()
	for country: String in countries:
		names.append(_name(country))
	return ", ".join(names)


func _relation_row(host: Control, tags: Array, sprite: String, tip: String, entries := {}) -> void:
	var row := runtime.instance_template(RELATION_ROW, host)
	row.custom_minimum_size.y = row.size.y
	var icon := view.get_control_in(row, "icon") as TextureRect
	icon.texture = GameSession.ui_font_cache.inline_icon(sprite)
	Layout.fit_intrinsic_art(icon, icon.texture)
	icon.mouse_filter = Control.MOUSE_FILTER_PASS
	GameSession.ui_tooltip_manager.set_text_tooltip(icon, tip)
	var template := ENEMY_SHIELD
	if sprite == RELATIONS.truces[0] and runtime.top_level_template(TRUCE_SHIELD) != null:
		template = TRUCE_SHIELD
	_fill_shields(view.get_control_in(row, "box"), tags, template, false, entries)


func _fill_shields(host: Control, countries: Variant, template: String, editable := false, entries := {}) -> void:
	var old := host.get_node_or_null("GeneratedShields")
	if old != null:
		old.free()
	if countries.is_empty():
		return
	var canvas := Control.new()
	canvas.name = "GeneratedShields"
	canvas.mouse_filter = Control.MOUSE_FILTER_IGNORE
	host.add_child(canvas)
	var definition := runtime.top_level_template(template)
	var right := definition.size.x
	for index in countries.size():
		var other := str(countries[index])
		var item := runtime.instance_template(template, canvas)
		var entry: Dictionary = entries.get(other, {})
		if template == TRUCE_SHIELD:
			var meter := view.get_control_in(item, "progress") as TextureRect
			var frame := view.get_control_in(item, "progressframe")
			var show_progress := meter != null and entry.has("truce_progress")
			if frame != null:
				frame.visible = show_progress
			if meter != null:
				meter.visible = show_progress
				if show_progress:
					Progress.attach(meter, runtime.font_cache).ratio = float(entry.truce_progress)
		var mark := view.get_control_in(item, "shield") as Button
		var flag_tag := "REB" if editable and other.is_empty() else other
		var flag := _flags.bind_button(mark, _directory, flag_tag, mark.get_meta("eu4_sprite"))
		if flag != null:
			Layout.fit_intrinsic_art(mark, flag)
		right = maxf(right, mark.position.x + mark.size.x * mark.scale.x)
		mark.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		mark.focus_mode = Control.FOCUS_NONE
		var tip := str(entry.get("tooltip", entry.get("name", _name(other))))
		if editable:
			tip = (_text("CLICK_NO_RIVAL_SELECTED") + _text("CLICK_TO_SELECT_RIVAL")
				if other.is_empty() else _name(other) + _text("CLICK_CHANGE_RIVAL"))
			mark.pressed.connect(_open_rival_picker.bind(other))
		else:
			mark.pressed.connect(present.bind(other))
		GameSession.ui_tooltip_manager.set_text_tooltip(mark, tip)
	var gaps: int = countries.size() - 1
	var free_width := maxf(0.0, host.size.x - right)
	var pitch := minf(definition.size.x + float(host.get_meta("spacing")), free_width / maxi(1, gaps))
	var remaining := free_width - pitch * gaps
	var alignment: String = host.get_meta("alignment")
	var start := remaining if alignment == "right" else (remaining * 0.5 if alignment == "center" else 0.0)
	for index in countries.size():
		(canvas.get_child(index) as Control).position.x += start + index * pitch


func _open_rival_picker(current: String) -> void:
	if _rival_pending or tag != GameSession.get_player_country() or not _page_body.is_visible_in_tree() or _rival_picker.is_open():
		return
	_notice.hide()
	GameSession.ui_tooltip_manager.end_hover_within(_page_body)
	_set_body_visible(false)
	_rival_picker.open(_directory, _read_rival_quote(current), _confirm_rival)
	_update_page_size()


func _on_rival_picker_closed() -> void:
	_set_body_visible(true)
	_update_page_size()
	_flush_refresh()


## 联机候选报价返回后，只刷新仍打开的槽位。
func refresh_rival_picker() -> void:
	if _rival_picker != null and _rival_picker.is_open():
		_rival_picker.refresh(_read_rival_quote(str(_rival_quote.get("current", ""))))


func _read_rival_quote(current: String) -> Dictionary:
	_rival_quote = GameSession.get_rival_picker(current).duplicate()
	_rival_quote["current"] = current
	return _rival_quote


## 先关闭确认框，再关闭候选窗口；上层 Esc 以返回值决定是否继续关闭外交页。
func close_rival_picker() -> bool:
	if is_instance_valid(_rival_dialog) and _rival_dialog.visible:
		_rival_dialog.hide()
		return true
	if _rival_picker == null or not _rival_picker.is_open():
		return false
	_rival_picker.close()
	_rival_quote.clear()
	return true


func _confirm_rival(next: String) -> void:
	var current := str(_rival_quote.get("current", ""))
	var key := "CONFIRMADDRIVAL" if current.is_empty() else ("CONFIRMREMOVERIVAL" if next.is_empty() else "CONFIRMREPLACERIVAL")
	var current_name := str(_rival_quote.get("current_name", _name(current)))
	var next_name := _name(next)
	var effect := str(_rival_quote.get("effect", ""))
	for candidate: Dictionary in _rival_quote.get("rows", []):
		if str(candidate.get("tag", "")) == next:
			next_name = str(candidate.get("name", next_name))
			effect = str(candidate.get("effect", effect))
			break
	var title := _text(key)
	var message := _format(key + "_TEXT", {
		"NAME": current_name if next.is_empty() else next_name,
		"OLDRIVAL": current_name, "COST": int(_rival_quote.get("cost", 0)), "EFF": effect,
	})
	_rival_quote = {}
	var commit := _submit_rival_change.bind(current, next)
	_rival_dialog = StockDialog.open(self, title, message, commit)
	if _rival_dialog == null:
		var fallback := ConfirmationDialog.new()
		fallback.title = title
		fallback.dialog_text = _plain(message)
		fallback.ok_button_text = _text("OK")
		fallback.cancel_button_text = _text("CANCEL")
		fallback.transient = true
		fallback.exclusive = true
		fallback.confirmed.connect(commit)
		fallback.close_requested.connect(fallback.hide)
		fallback.visibility_changed.connect(func() -> void:
			if not fallback.visible:
				fallback.queue_free())
		add_child(fallback)
		_rival_dialog = fallback
		fallback.popup_centered()
		fallback.get_cancel_button().grab_focus()


func _submit_rival_change(current: String, next: String) -> void:
	var player := GameSession.get_player_country()
	if _rival_pending or tag != player:
		return
	_rival_pending = true
	var result := await GameSession.change_rival(current, next)
	_rival_pending = false
	if tag != player or player != GameSession.get_player_country():
		return
	if not result.get("ok", false):
		show_action_error(str(result.get("message", "")))
	_refresh(READ_RELATIONS)


func _open_subtab(index: int) -> void:
	if index == 0 and not _foreign():
		return
	close_rival_picker()
	_subtab = index
	_notice.hide()
	_refresh(READ_COUNTRY if index == 2 else DRAW_RIGHT)


func _toggle_group(group: String) -> void:
	if not _expanded.erase(group):
		_expanded[group] = true
	_notice.hide()
	_refresh(DRAW_RIGHT)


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
	var visibility := ActionVisibility.snapshot(GameSession.get_player_country(), tag, _actor, _country, _diplomacy, _relation) if foreign and _subtab == 0 else {}
	var powers: Array[Dictionary] = []
	if foreign and _subtab == 0:
		powers = GameSession.session.get_great_power_actions(tag)
	var shown := {}
	if foreign and _subtab == 0:
		for group: String in GROUPS:
			var keys: Array = GROUP_ROWS[group].filter(func(key: String) -> bool: return _row_shown(key, visibility))
			for quote: Dictionary in _scripted_rows:
				if quote.category == group:
					if not _expanded.has(group):
						keys.append(quote.id)
					elif _scripted_loading:
						keys.append({"id": quote.id, "title": quote.title, "loading": true})
					else:
						keys.append(quote)
			if group == "covert" or (group == "great_powers" and not powers.is_empty()) or not keys.is_empty():
				shown[group] = keys
	var actions := {}
	if foreign and _subtab == 0:
		if _expanded.has("dynasty"):
			actions.RMTITLE = _choice("married", ["royal_marriage", "RMTITLE"], ["break_marriage", "BREAKRMTITLE"])
			actions.CLAIMTITLE = _action_state("claim_throne", "CLAIMTITLE")
		if _expanded.has("alliance"):
			actions.ALLIANCETITLE = _choice("is_allied", ["offer_alliance", "ALLIANCETITLE"], ["break_alliance", "CANCELALIANCETITLE"])
			actions.FORMJOINCOALITIONTITLE = _choice("coalition_member", ["join_coalition", "FORMCOALITIONTITLE"], ["leave_coalition", "LEAVE_COALITIONTITLE"])
		if _expanded.has("relation"):
			actions.IMPROVERELATIONTITLE = _choice("is_improving_relations", ["send_improve_relations", "IMPROVERELATIONTITLE"], ["recall_diplomat", "CANCEL_IMPROVERELATIONTITLE"])
			actions.INSULTTITLE = _action_state("send_insult", "INSULTTITLE")
		if _expanded.has("access"):
			actions.MILACCTITLE = _choice("has_military_access", ["request_military_access", "MILACCTITLE"], ["cancel_military_access", "CANCELMILACCTITLE"])
			actions.OFFERMILACCTITLE = _choice("grants_military_access", ["offer_military_access", "OFFERMILACCTITLE"], ["revoke_military_access", "REVOKEMILACCTITLE"])
		if _expanded.has("influence"):
			actions.GUARANTTITLE = _choice("is_guaranteeing", ["guarantee", "GUARANTTITLE"], ["revoke_guarantee", "REVOKEGUARANTTITLE"])
			if _row_shown("VASSALTITLE", visibility):
				actions.VASSALTITLE = _action_state("demand_vassalization", "VASSALTITLE")
			if _row_shown(RELEASE_TITLE, visibility):
				actions[RELEASE_TITLE] = _action_state("release_subject", RELEASE_TITLE)
			for title: String in TRIBUTARY_ACTIONS:
				var command: String = TRIBUTARY_ACTIONS[title]
				if _quotes.has(command):
					actions[title] = _action_state(command, title)
			if _annex().get("active", false):
				actions[CANCEL_ANNEX_ROW] = _annex_state("cancel_annexation", CANCEL_ANNEX_TITLE)
			elif _annex().get("vassal", false):
				actions[ANNEX_ROW] = _annex_state("start_annexation", ANNEX_TITLE)
	var covert := Commerce.read({"kind": "espionage_overview", "target": tag}) if foreign and _subtab == 0 and not GameSession.is_observer() else {}
	var summary: Dictionary = covert.get("summary", {})
	for key in ["spy_icon", "spy_value"]:
		if view.has_control(key):
			view.set_visible(key, not summary.is_empty())
			view.set_tooltip(key, Commerce.overview(summary))
	if not summary.is_empty() and view.has_control("spy_value"):
		view.set_text("spy_value", "%.1f" % (float(summary.balance_milli) / 1000.0))
	var rivalry: Array = GameSession.session.get_rivalry(tag).get("actions", []) if foreign and _subtab == 0 else []
	var details := _detail_lines()
	var covert_rows: Array = []
	if _expanded.has("covert"):
		for item: Dictionary in covert.get("actions", []):
			var count := int(item.get("count", 0))
			var blocked := str(item.get("reason", ""))
			if str(item.id) == "FabricateClaim" and not item.available:
				if count == 0:
					blocked = _text("FABRICATECLAIMDESC_NOPROV")
				elif _relation.get("at_war", false):
					blocked = _text("FABRICATECLAIMDESC_AT_WAR")
			covert_rows.append([item.id, bool(item.available) or count > 1, blocked])
	var power_rows := powers.map(func(action: Dictionary) -> Array: return [action.kind, action.quote])
	var rivalry_rows := rivalry.map(func(action: Dictionary) -> Array: return [action.kind, action.quote])
	var state: Array = [tag, _subtab, _expanded.duplicate(), foreign, peace, can_offer,
		declaration, reason, actions, details, summary, covert_rows, power_rows, rivalry_rows, shown, _peace_hint()]
	if state == _last_rows:
		return
	_last_rows = state
	var actions_host := view.get_control("diploaction_list").get_node("Items") as BoxContainer
	_right = UiListController.replace_contents(actions_host, true)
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
	var rendered_titles := []
	for order: Dictionary in rivalry:
		if order.quote.get("expected", {}).get("action", {}).has("Embargo"):
			rendered_titles.append("EMBARGOTITLE")
		var caption: String = Commerce.rivalry_caption(order.quote, tag)
		_action_row(ACTION, caption, "", _open_rival.bind(order, caption), true, caption, 0, {"title": caption, "description": caption})
	for group: String in shown:
		var group_row := _action_row(CATEGORY, "DIPLOMACYACTION_CATEGORY_" + group, group,
			_toggle_group.bind(group), foreign, "")
		var expand := view.get_control_in(group_row, "expand") as TextureRect
		expand.texture = GameSession.ui_font_cache.inline_icon("GFX_diplo_expand_contract", 2 if _expanded.has(group) else 1)
		if not foreign or not _expanded.has(group):
			continue
		if group == "covert":
			var hint := Commerce.overview(summary)
			for item: Array in covert_rows:
				var key := str(Commerce.TITLES.get(str(item[0]), ""))
				_action_row(ACTION, key, "", _open_covert.bind(item[0]), item[1], item[2], 0,
					{"title": Commerce.title(item[0]), "description": hint})
		if group == "great_powers":
			for power: Dictionary in powers:
				var title: String = POWER_TITLES.get(power.kind, power.kind)
				rendered_titles.append(title)
				var label: String = _text(title)
				if label.is_empty() or label == title:
					label = str(power.kind).trim_prefix("great_power_").capitalize()
				var q: Dictionary = power.quote
				if q.has("war_id"):
					label += " #%d" % int(q.war_id)
				elif q.has("ally"):
					label += " · " + _name(str(q.ally.tag))
				_action_row(ACTION, title, "", _open_power.bind(power, label), true, label, 0, {"title": label})
		for entry: Variant in shown[group]:
			if entry is Dictionary:
				var scripted: Dictionary = entry
				var enabled: bool = not scripted.get("loading", false) and scripted.get("allowed", false)
				var acceptance := 0
				if scripted.get("needs_acceptance", false):
					acceptance = 2 if scripted.get("accepted", false) else 1
				_action_row(ACTION, "", "", _open_action.bind("send_scripted_action", "", [], {}, scripted.id),
					enabled, "", acceptance, scripted)
				continue
			var key := str(entry)
			if group == "covert":
				if covert.is_empty():
					_action_row(ACTION, key, "", Callable(), false, tr("AUG_ORDER_UNAVAILABLE"))
				continue
			if key in rendered_titles:
				continue
			if key == ANNEX_ROW or key == CANCEL_ANNEX_ROW:
				var action: Array = actions[key]
				_action_row(ACTION, action[1], "", _open_action.bind(action[0], action[1], []), action[2],
					action[4] if not action[2] else _annex_hint(), 0, action[5])
			elif actions.has(key):
				var action: Array = actions[key]
				var blocked := ActionSheet.bond_block_reason(str(action[0]), str(action[3]), tag)
				_action_row(ACTION, action[1], "", _open_action.bind(action[0], action[1], []), action[2],
					blocked if not blocked.is_empty() else _action_reason(str(action[3])), action[4], action[5])
			else:
				_action_row(ACTION, key, "", Callable(), false, "", 1 if key in DISABLED_ACCEPTANCE_ROWS else 0)


func _open_rival(order: Dictionary, caption: String) -> void:
	_dismiss_power()
	_power_dialog = UiRuntime.new()
	add_child(_power_dialog)
	var loaded: Dictionary = GameSession.assets.load_ui_document(_directory, GUI)
	if loaded.ok and loaded.document.templates.has("possible_rival_entry") and order.quote.get("expected", {}).get("action", {}).has("Select"):
		var doc: Dictionary = loaded.document.duplicate()
		var window: Dictionary = Layout.child(doc.templates[FRAME], "select_rivals_window").duplicate(true)
		if not window.is_empty():
			window.children = window.children.filter(func(item: Dictionary) -> bool: return item.name in ["choose_rivals_bg", "rival_name_label", "list", "back"])
			doc.roots = [window]
			doc.templates = {"possible_rival_entry": doc.templates.possible_rival_entry}
			_power_dialog.open_spec(doc, GameSession.ui_font_cache)
			var dialog: UiView = _power_dialog.view
			dialog.bind_button("back", _dismiss_power)
			var row: Control = dialog.mount_clipped_list_template("possible_rival_entry", "list")
			var button: Button = dialog.get_control_in(row, "button_action") as Button
			var flag: Button = dialog.get_control_in(row, "flag") as Button
			_flags.bind_button(flag, _directory, tag, flag.get_meta("eu4_sprite"))
			button.tooltip_text = caption
			button.pressed.connect(_confirm_power.bind(order, true))
			flag.pressed.connect(_confirm_power.bind(order, true))
			dialog.set_text("rival_name_label", caption)
			var label: RichTextLabel = dialog.get_control_in(row, "name") as RichTextLabel
			if label != null:
				label.text = _name(tag)
			return
	var spec: Dictionary = UiSpec.document("rivalry", [UiSpec.panel("dialog", {"gap": 6}, [
		UiSpec.text("title", {"text": caption + " · " + _name(tag)}),
		UiSpec.button("confirm", {"text": _text("CONFIRM")}), UiSpec.button("cancel", {"text": _text("CANCEL")})])])
	_power_dialog.open_spec(spec, GameSession.ui_font_cache)
	_power_dialog.view.bind_button("confirm", _confirm_power.bind(order, true))
	_power_dialog.view.bind_button("cancel", _dismiss_power)


func _dismiss_power() -> void:
	if is_instance_valid(_power_dialog):
		_power_dialog.hide()
		_power_dialog.queue_free()
	_power_dialog = null


func _open_power(power: Dictionary, label: String) -> void:
	_dismiss_power()
	var q: Dictionary = power.quote
	var details: String = _name(tag)
	var side_names: Dictionary = {}
	if q.has("war_id"):
		for side: String in ["joining", "opposing"]:
			var names: PackedStringArray = []
			for participant: Array in q[side].participants:
				names.append(_name(str(participant[0].tag)))
			side_names[side] = "%d · %s" % [int(q[side].great_powers), ", ".join(names)]
		details += " · " + str(q.side)
	elif q.has("ally"):
		details += " · %s · %+d" % [_name(str(q.ally.tag)), int(q.acceptance)]
	else:
		details += " · %s ¤" % str(q.get("total", q.get("price", "")))
		if q.has("power"):
			details += " · %s · %s" % [str(q.power).to_upper(), str(q.expires_on)]
	_power_dialog = UiRuntime.new()
	add_child(_power_dialog)
	var document: Dictionary = {}
	if q.has("war_id") and not _directory.is_empty():
		var loaded: Dictionary = GameSession.assets.load_ui_document(_directory, GUI)
		if loaded.ok and loaded.document.templates.has("InterveneDiplomacyDialogue"):
			document = loaded.document.duplicate()
			var root: Dictionary = document.templates.InterveneDiplomacyDialogue.duplicate(true)
			root.children = root.children.filter(func(child: Dictionary) -> bool:
				return child.name in ["Background", "Title", "Description", "warslist", "allieslist", "enemieslist", "AgreeButton", "DeclineButton"])
			document.roots = [root]
			document.templates = {}
	if document.is_empty():
		document = UiSpec.document("power_action", [UiSpec.panel("dialog", {"gap": 6}, [
			UiSpec.text("Title"), UiSpec.text("Description"), UiSpec.text("warslist"),
			UiSpec.text("allieslist"), UiSpec.text("enemieslist"),
			UiSpec.button("AgreeButton", {"text": _text("CONFIRM")}),
			UiSpec.button("DeclineButton", {"text": _text("CANCEL")})])])
	_power_dialog.open_spec(document, GameSession.ui_font_cache)
	var dialog: UiView = _power_dialog.view
	dialog.set_text("Title", label)
	dialog.set_text("Description", details)
	for key: String in ["warslist", "allieslist", "enemieslist"]:
		var text: String = str(side_names.get("joining" if key == "allieslist" else "opposing", ""))
		if key == "warslist":
			text = label if q.has("war_id") else ""
		var slot: Control = dialog.get_control(key)
		if slot is ScrollContainer:
			var row := Label.new()
			row.text = text
			slot.get_node("Items").add_child(row)
		elif slot != null:
			dialog.set_text(key, text)
	dialog.bind_button("DeclineButton", _dismiss_power)
	dialog.bind_button("AgreeButton", _confirm_power.bind(power))
	dialog.get_control("DeclineButton").grab_focus()


func _confirm_power(power: Dictionary, rivalry := false) -> void:
	_dismiss_power()
	var target := tag
	var orders: Array = GameSession.session.get_rivalry(target).get("actions", []) if rivalry else GameSession.session.get_great_power_actions(target)
	for latest: Dictionary in orders:
		if latest.kind == power.kind and latest.quote == power.quote:
			var result: Dictionary = await GameSession.dispatch_command(latest.kind, latest.order)
			if tag == target and is_visible_in_tree():
				if not result.ok:
					show_action_error(result.message)
				_render_right()
			return
	show_action_error(tr("AUG_ORDER_UNAVAILABLE"))
	_render_right()


func _open_covert(action: Variant) -> void:
	if is_instance_valid(_covert):
		_covert.dismiss()
	_covert = Commerce.new()
	_covert.open_for(self, _directory, {"kind": "covert_targets", "target": tag, "action": action})


func _action_description(title: String) -> String:
	var key: String = ACTION_DESCRIPTIONS.get(title, "")
	if key.is_empty():
		return ""
	var name := _name(tag)
	var description := _format(key, {"COUNTRY": name, "TARGET": name, "WHO": name,
		"VASSAL": name, "OVERLORD": _name(GameSession.get_player_country())})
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


func _annex() -> Dictionary:
	return _relation.get("annex", {})


func _row_shown(key: String, visibility: Dictionary) -> bool:
	if key == "RMTITLE":
		return _relation.get("married", false) or _relation.get("marriage_governments", false)
	if key == "CLAIMTITLE":
		return _relation.get("pu_eligible", false)
	if TRIBUTARY_ACTIONS.has(key):
		return _quotes.has(TRIBUTARY_ACTIONS[key])
	if key == ANNEX_ROW:
		return _annex().get("vassal", false) and not _annex().get("active", false)
	if key == CANCEL_ANNEX_ROW:
		return _annex().get("vassal", false) and _annex().get("active", false)
	if key == "VASSALTITLE":
		return _diplomacy.get("overlords", []).is_empty() and _diplomacy.get("tributary_overlords", []).is_empty()
	if key == RELEASE_TITLE:
		return not _annex().is_empty()
	return ActionVisibility.is_shown(key, visibility)


func _annex_state(action: String, title: String) -> Array:
	var annex := _annex()
	var quote: Dictionary = _quotes.get(action, {})
	if quote.is_empty():
		quote = {
			"allowed": bool(_relation.get("can_" + action, false)),
			"error_code": str(_relation.get(action + "_code", "")),
		}
	quote = quote.duplicate()
	quote["annex"] = annex
	var code := str(quote.get("error_code", ""))
	return [action, title, bool(quote.get("allowed", false)), code,
		_annex_reason(code, annex), quote]


func _annex_hint() -> String:
	var annex := _annex()
	return _annex_reason(str(annex.get("start_error" if not annex.get("active", false) else "cancel_error", "")), annex)


func _annex_reason(code: String, annex: Dictionary) -> String:
	match code:
		"diplomacy.subject_too_young":
			return _format("ANNEXINVALID", {"YEARS": int(annex.get("min_years", 10))})
		"diplomacy.opinion_too_low":
			return _text("ANNEX_TOO_LOW")
		"diplomacy.liberty_desire_too_high":
			return _format("NO_ANNEX_PROGRESS_LIBERTY", {
				"LIMIT": int(annex.get("liberty_threshold", 50)),
				"AMOUNT": int(annex.get("liberty", 0)),
			})
		"diplomacy.at_war":
			return _text("NO_ANNEX_PROGRESS_AT_WAR")
		"diplomacy.no_free_diplomat":
			return _text("NODIPLOMATS")
		"diplomacy.already_annexing":
			return _text("ANNEX_IN_PROGRESS")
		"diplomacy.not_annexing":
			return _text("ANNEX_NOT_IN_PROGRESS")
		"diplomacy.subject_not_annexable":
			return _text("CANNOT_ANNEX")
	return ""


func _annex_details(annex: Dictionary) -> String:
	var lines := PackedStringArray()
	if annex.get("active", false):
		var completes := str(annex.get("completes_on", "")).strip_edges()
		var values := {
			"PROGRESS|1": "%.1f" % float(annex.get("progress_percent", 0.0)),
			"VAL|G": "%.1f" % float(annex.get("progress_dip", 0.0)),
			"COST|Y": "%.1f" % float(annex.get("total_dip", 0.0)),
			"DRAIN": "%.1f" % float(annex.get("monthly_dip", 0.0)),
		}
		if completes.is_empty():
			lines.append(_format_or("AUG_ANNEX_PROGRESS_NO_DATE", values,
				"Annexation progress $PROGRESS|1$% ($VAL|G$/$COST|Y$).\nUses $DRAIN$ DIP each month."))
		else:
			values["DATE|Y"] = completes
			lines.append(_format_or("ANNEX_INPROGRESS3", values,
				"Annexation progress $PROGRESS|1$% ($VAL|G$/$COST|Y$), estimated to be done $DATE|Y$.\nUses $DRAIN$ DIP each month."))
		match str(annex.get("pause_reason", "")):
			"war", "battle":
				lines.append(_text_or("NO_ANNEX_PROGRESS_AT_WAR",
					"Both countries need to be at peace for an annexation to progress."))
			"capital":
				lines.append(_text_or("NO_ANNEX_PROGRESS_WHILE_CAPITAL_TAKEN",
					"Annexation will not progress while they don't control their capital."))
			"liberty":
				lines.append(_format_or("NO_ANNEX_PROGRESS_LIBERTY", {
					"LIMIT": int(annex.get("liberty_threshold", 50)),
					"AMOUNT": int(annex.get("liberty", 0)),
				}, "They must have less than $LIMIT$ Liberty desire for annexation to progress, but currently have $AMOUNT$."))
			"dip":
				lines.append(_format_or("NO_ANNEX_PROGRESS_LACK_DIP", {
					"COST": "%.1f" % float(annex.get("monthly_dip", 0.0)),
				}, "Needs at least $COST$ DIP to progress."))
			"rate":
				lines.append(_text_or("AUG_ANNEX_PAUSED_NO_RATE",
					"No diplomatic power can be spent each month, so annexation cannot progress."))
	else:
		lines.append(_format_or("ANNEXTOTALAMOUNT", {
			"COST": "%.1f" % float(annex.get("total_dip", 0.0)),
		}, "The annexation is estimated to cost a total of $COST$ DIP."))
		var done_date := str(annex.get("completes_on", "")).strip_edges()
		if not done_date.is_empty():
			lines.append(_format_or("ANNEX_NATION_ESTIMATED_DONE2", {
				"DATE|Y": done_date,
				"VAL|Y": "%.1f" % float(annex.get("monthly_dip", 0.0)),
			}, "Annexation is estimated to be done $DATE|Y$, and will cost $VAL|Y$ DIP per month, unless conditions change."))
	return "\n".join(lines)


func _action_details(quote: Dictionary) -> String:
	if quote.get("loading", false): return "…"
	if quote.has("annex"):
		return _annex_details(quote.annex)
	if quote.has("aggressive_expansion"):
		return _format("AGGRESSIVE_EXPANSION_OPINION", {"FROM": _name(GameSession.get_player_country()),
			"TO": _name(tag), "VAL|+": "%+d" % -int(quote.aggressive_expansion)})
	if not quote.get("needs_acceptance", false) or not quote.get("allowed", false):
		return ""
	return ActionSheet.acceptance_details(quote)


func _choice(key: String, before: Array, after: Array) -> Array:
	var choice: Array = after if _relation.get(key, false) else before
	return _action_state(choice[0], choice[1])


func _action_state(action: String, title: String) -> Array:
	var quote: Dictionary = _quotes.get(action, {}).duplicate()
	if quote.is_empty() and (action in ActionSheet.BOND_ACTIONS or action in ["demand_vassalization", "release_subject"]):
		quote = GameSession.backend.get_diplomatic_quote(action, tag)
	var allowed := bool(quote.get("allowed", _relation.get("can_" + action, false)))
	var code: Variant = quote.get("error_code", _relation.get(action + "_code", ""))
	var acceptance := 0
	if quote.get("needs_acceptance", false) and ActionSheet.bond_human_recipient(action, tag):
		quote["needs_acceptance"] = false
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
		"diplomacy.script_requirements":
			return str(_country.get("declare_war_script_requirements", ""))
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
	var row := view.mount_clipped_list_template(template, "diploaction_list", null, null, _right)
	var button := view.get_control_in(row, "button_diploaction") as Button
	var icon := view.get_control_in(row, "category_icon" if template == CATEGORY else "action_icon") as TextureRect
	var caption := str(quote.title) if quote.has("title") else _text(title)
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
		diplomat.visible = title in DIPLOMAT_ROWS or quote.has("id")
		var ai_accept := view.get_control_in(row, "ai_accept") as TextureRect
		ai_accept.visible = acceptance != 0
		if ai_accept.visible:
			ai_accept.texture = GameSession.ui_font_cache.inline_icon("GFX_diplomacy_arrowupdown", acceptance)
		var description := str(quote.get("tooltip", quote.get("description", _action_description(title))))
		hint = str(quote.get("reason", hint))
		if not enabled and not quote.get("loading", false):
			var requirements := str(quote.get("script_requirements", ""))
			description += "\n\n" + (requirements if not requirements.is_empty() else
				UiValue.negative(hint if not hint.is_empty() else _text("DISABLED")))
		elif quote.get("needs_acceptance", false):
			description += "\n\n" + _text("DIPLOMACYACTION_ACCEPT" if quote.get("accepted", false) else "DIPLOMACYACTION_NOACCEPT")
		GameSession.ui_tooltip_manager.set_text_tooltip(button, description, _action_details(quote))
	button.set_meta("eu4_greyed", acceptance == 1)
	if enabled:
		button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		button.pressed.connect(press)
	return row


func _war_or_peace(peace: bool) -> void:
	_notice.hide()
	if peace:
		peace_requested.emit(tag)
	else:
		war_requested.emit(tag)


func answer_offer(offer: Dictionary) -> void:
	if tag != offer.actor or offer.target != GameSession.get_player_country():
		return
	close_action_sheet()
	_open_action(offer.get("response", "respond_tributary"), "", [], offer)


func _open_action(action: String, title: String, claims: Array, offer: Dictionary = {}, scripted_id := "") -> void:
	_notice.hide()
	_action_sheet.call("open_for", _directory, action, tag, title, claims, offer, scripted_id)
	if _action_sheet.visible:
		_set_body_visible(false)
		GameSession.ui_refresh.set_active(_refresh_id, false)
		_update_page_size()


func close_action_sheet() -> bool:
	if _action_sheet == null or not _action_sheet.visible:
		return false
	_action_sheet.call("dismiss")
	return true


func _on_action_sheet_closed() -> void:
	_set_body_visible(true)
	GameSession.ui_refresh.set_active(_refresh_id, true)
	size = _page_size
	_last_rows.clear()
	_queue_refresh(REFRESH_ALL)


func set_declaration_visible(shown: bool) -> void:
	_set_body_visible(not shown)
	GameSession.ui_refresh.set_active(_refresh_id, not shown)
	if not shown:
		GameSession.ui_refresh.request(_refresh_id)


func _set_body_visible(shown: bool) -> void:
	if not shown:
		close_rival_picker()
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


func _text_or(key: String, fallback: String) -> String:
	var message := _text(key)
	return message if not message.is_empty() else fallback


func _format_or(key: String, values: Dictionary, fallback: String) -> String:
	var message := _text_or(key, fallback)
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
	var font := GameSession.ui_font_cache.font_for("vic_18", true)
	if font != null:
		label.set_meta("eu4_bitmap_font", font)
		label.add_theme_font_override("normal_font", font)
		UiType.paint_stock_effect(label, font)
	label.add_theme_font_size_override("normal_font_size", font_size)
	UiRichText.set_source(label, text, GameSession.ui_font_cache)
	return label


static func _tooltip(control: Control, tip: String) -> void:
	control.tooltip_text = tip
	control.mouse_filter = Control.MOUSE_FILTER_PASS if not tip.is_empty() else Control.MOUSE_FILTER_IGNORE


static func _action_template(source: Dictionary, icon_name: String) -> Dictionary:
	var spec := source.duplicate()
	# 两种行动原型都停在 (0, 20)；行原点由 diploaction_list 分配。
	UiRuntime.park_at_slot(spec)
	spec.children = spec.children.filter(func(item: Dictionary) -> bool:
		return item.name in ["button_diploaction", "expand", icon_name, "diplomat", "ai_accept"])
	return spec
