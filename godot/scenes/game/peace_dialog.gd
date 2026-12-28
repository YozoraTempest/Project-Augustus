# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested
signal confirmed_covert(war_id: int, order: Dictionary)
signal confirmed_mandate(war_id: int, order: Dictionary)
signal confirmed_peace(tag: String, provinces: PackedInt64Array, ducats_loans: int,
	war_id: int, offer: bool, annul_alliances: PackedStringArray, return_cores: Dictionary,
	special_terms: PackedStringArray)
signal _suggestion_state_changed

const SHEET := "peace_view"
const GUI := "interface/peaceview.gui"
const ENTRY := "peace_entry"
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const CB_SPRITES := {"no_cb": "GFX_nocasusbelli", "conquest": "GFX_cb_conquest",
	"reconquest": "GFX_cb_core", "coalition": "GFX_cb_super_badboy"}
const CATEGORIES := [
	["secede_provinces", "cede", "PROVINCES", "provinces"],
	["give_up_cores", "revokecores", "GIVE_UP_CORES", ""],
	["return_cores", "returncores", "PEACE_RETURN_CORES", "return_cores"],
	["cancel_vassals", "cancelvassal", "PEACE_CANCEL_VASSALLS", "special_terms"],
	["release_nations", "releasenation", "RELEASE_NATIONS", ""],
	["annul_treaties", "annultreaty", "PEACE_ANNUL", "annul_alliances"],
	["treaties", "treaties", "PEACE_TREATIES", "special_terms"],
]
const SHIELDS := ["player_shield", "opponent_shield", "ShieldButton", "country_flag", "country_flag_2"]
const CONDITIONAL_ROW_ICONS := ["wargoal_icon", "desire_icon", "claim_button",
	"core_button", "perma_claim_button", "unlawful_territory"]

var available := false
var _runtime: UiRuntime
var _view: UiView
var _flags: UiFlagCache
var _directory := ""
var _frame: Dictionary
var _backend: AugustusSession
var _tag := ""
var _war_id := 0
var _pending_sheet := {}
var _suggestion := 0
var _offer := false
var _category := 0
var _info := {}
var _war := {}
var _terms := {}
var _quote := {}
const CovertPeace := preload("res://scenes/game/binders/covert_peace.gd")
var _special := CovertPeace.new()
var _fallback := false
var _mandate := false
var _sort_key := "name"
var _sort_descending := false
var _epoch := -1
var _map_view: ProvinceMapView
var _selected_transfer_costs := {}


func _covert() -> bool:
	return str(_war.get("cb_kind", "")) in CovertPeace.CAUSES

func _setup_fallback() -> void:
	if _runtime != null:
		_runtime.free()
	_runtime = UiRuntime.new()
	add_child(_runtime)
	_fallback = true
	_special.fallback(_runtime, _send, cancel, _set_direction, _change_cash, _reset)
	_view = _runtime.view
	available = true
	GameSession.ui_refresh.register(self, [self, _view.root], _matches_commit, _refresh_status)
	visibility_changed.connect(_sync_map_visibility)


func setup(directory: String) -> void:
	if directory.is_empty():
		_setup_fallback()
		return
	var loaded := GameSession.assets.load_ui_document(directory, GUI)
	if not loaded.ok or not loaded.document.templates.has_all([SHEET, ENTRY,
			"affected_allies_shield_item", "affected_enemies_shield_item"]):
		_setup_fallback()
		return
	_directory = directory
	GameSession.ui_font_cache.use_directory(directory)
	_flags = UiFlagCache.new(GameSession.assets)
	var document: Dictionary = loaded.document.duplicate(true)
	_frame = document.templates[SHEET]
	document.roots = [_frame]
	document.coordinate_space = "baseline_1080"
	# 条款原型停在 (0, 20)；peace_list 提供行原点和条款间距。
	UiRuntime.park_at_slot(document.templates[ENTRY])
	for spec: Dictionary in _frame.children:
		_prepare_shield(spec)
		if spec.name == "belligerents_box":
			# 原版保留的旧占位；各分类均通过右侧参战国列表切换谈判对象。
			spec.layout.visible = false
	for key: String in [ENTRY, "affected_allies_shield_item", "affected_enemies_shield_item"]:
		var row: Dictionary = document.templates[key]
		for item: Dictionary in row.children:
			_prepare_shield(item)
			if item.name in CONDITIONAL_ROW_ICONS:
				item.layout.visible = false
	_runtime = UiRuntime.new()
	add_child(_runtime)
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_view = _runtime.view
	var demand := _view.get_control("peace_view_demand_bg") as TextureRect
	var offer := _view.get_control("peace_view_offer_bg") as TextureRect
	if demand == null or offer == null or demand.texture == null or offer.texture == null:
		_setup_fallback()
		return
	_runtime.set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT)
	for bg: TextureRect in [demand, offer]:
		bg.mouse_filter = Control.MOUSE_FILTER_STOP
		bg.mouse_force_pass_scroll_events = false
	var desc := _view.get_control("desc") as RichTextLabel
	var builder := UiBuilder.new()
	builder.assets = _runtime.font_cache
	builder.enable_stock_text_scroll(desc)
	for key: String in ["demand_tab", "offer_tab"]:
		var button := _view.get_control(key) as Button
		button.toggle_mode = false
		button.tooltip_text = _loc("DEMAND_PEACE" if key == "demand_tab" else "OFFER_PEACE")
	_view.bind_button("demand_tab", _set_direction.bind(false))
	_view.bind_button("offer_tab", _set_direction.bind(true))
	_view.bind_button("cancel", cancel)
	_view.bind_button("reset_button", _reset)
	_view.bind_button("suggest_peace_button", _suggest)
	_view.bind_button("surrender_button", _suggest)
	for key: String in ["suggest_peace_button", "surrender_button"]:
		_view.set_tooltip(key, _loc("SUGGEST_PEACE_DESC"))
	_view.bind_button("send", _send)
	_view.bind_button("inccash", _change_cash.bind(1))
	_view.bind_button("deccash", _change_cash.bind(-1))
	_view.bind_button("sort_text", _sort.bind("name"))
	_view.bind_button("sort_cost", _sort.bind("cost_milli"))
	_view.bind_button("sort_dip_cost", _sort.bind("diplomatic_power"))
	_view.bind_button("sort_receiver", _sort.bind("recipient"))
	_view.bind_button("sort_giver", _sort.bind("payer"))
	for row: Array in [["sort_receiver", "SORT_BY_RECEIVER"], ["sort_giver", "SORT_BY_GIVER"],
			["sort_overex", "SORT_OVEREXT"], ["sort_dip_cost", "SORT_BY_DIP_COST"],
			["sort_prestige", "SORT_BY_PRESTIGE"]]:
		_view.set_tooltip(row[0], _loc(row[1]))
	for key: String in ["sort_overex", "sort_prestige"]:
		_view.set_disabled(key, true)
	for index in CATEGORIES.size():
		var item: Array = CATEGORIES[index]
		_view.bind_button(item[0], _choose_category.bind(index))
		_view.bind_button("peace_icon_" + item[1], _choose_category.bind(index))
		for control: String in [item[0], "peace_icon_" + item[1]]:
			_view.set_tooltip(control, _loc(item[2]))
			_view.set_disabled(control, item[3].is_empty())
	for key: String in ["prestige_value", "dip_value", "overex_value", "adm_value"]:
		_view.set_text(key, "—")
	available = true
	GameSession.ui_refresh.register(self, [self, _view.root], _matches_commit, _refresh_status)
	resized.connect(_layout)
	AppSettings.gui_scale_changed.connect(_layout)
	visibility_changed.connect(_sync_map_visibility)
	_layout()


func open_for_country(backend: AugustusSession, tag: String, war_id := 0) -> String:
	if not available:
		return "%s: %s" % [_loc("PEACETITLE"), GUI]
	var status: Dictionary = backend.get_peace_status(tag, war_id, false)
	if status.war_id == null:
		return GameText.label("ALLIED_OBJECTIVE_NO_WAR").replace("$ENEMY$", GameText.label(tag))
	war_id = int(status.war_id)
	var data: Dictionary = backend.get_peace_view(tag, war_id, false)
	if not data.get("ok", false) and not data.get("loading", false):
		return str(data.reason)
	_backend = backend
	_epoch = int(status.epoch)
	_pending_sheet.clear()
	_view.root.process_mode = PROCESS_MODE_INHERIT
	_war.clear()
	if data.get("loading", false):
		_tag = tag
		_wait_sheet(tag, war_id, false)
	else:
		_apply_view(data, false)
	show()
	return ""


func _wait_sheet(tag: String, war_id: int, offer: bool) -> void:
	_cancel_suggestion()
	_clear_terms()
	_pending_sheet = {"tag": tag, "war_id": war_id, "offer": offer}
	_show_quote_unavailable("…")
	_view.root.process_mode = PROCESS_MODE_DISABLED


func _show_quote_unavailable(reason: String) -> void:
	_quote = {}
	_view.set_text("summary" if _fallback else "desc", reason)
	_view.set_disabled("send", true)
	if _fallback:
		return
	for key: String in ["cash", "offer_score", "dip_value", "prestige_value", "aggressiveexp_value"]:
		_view.set_text(key, "—")
	for key: String in ["terms_accepted", "terms_declined", "coalition_icon"]:
		_view.set_visible(key, false)


func dismiss() -> void:
	_quote = {}
	_clear_terms()
	_pending_sheet.clear()
	_cancel_suggestion()
	if _view: _view.root.process_mode = PROCESS_MODE_INHERIT
	_tag = ""
	hide()


func cancel() -> void:
	if not visible:
		return
	dismiss()
	close_requested.emit()


func bind_map(map_view: ProvinceMapView) -> void:
	_map_view = map_view
	_map_view.peace_province_picked.connect(_on_map_province_picked)


func _sync_map_visibility() -> void:
	if not is_visible_in_tree() and not _tag.is_empty():
		dismiss()
	if is_instance_valid(_map_view):
		_map_view.set_peace_map_active(is_visible_in_tree())


func _on_map_province_picked(id: int) -> void:
	if not _same_session() or not _pending_sheet.is_empty(): return
	for option: Dictionary in _info.provinces:
		if option.id == id:
			var adding := not _is_selected("provinces", option)
			if adding and not _can_add_term("provinces", option):
				return
			_cancel_suggestion()
			_set_term(_terms, adding, "provinces", option)
			if _category != 0 and not _fallback:
				_choose_category(0)
			_refresh_quote()
			return


func _layout() -> void:
	if not available:
		return
	_runtime.set_layout_resolution(get_viewport_rect().size)
	var spec := UiBuilder.resolve_node_for_resolution(_frame, get_viewport_rect().size)
	var panel := _view.get_control(SHEET)
	var demand := _view.get_control("peace_view_demand_bg")
	var offer := _view.get_control("peace_view_offer_bg")
	var bounds := demand.get_rect().merge(offer.get_rect())
	bounds.position += panel.position
	var anchor := Layout.anchor_reference(spec, size)
	var far_side := size - anchor
	var factor := AppSettings.gui_scale
	for axis: int in [0, 1]:
		if bounds.position[axis] < 0.0 and anchor[axis] > 0.0:
			factor = minf(factor, anchor[axis] / -bounds.position[axis])
		if bounds.end[axis] > 0.0 and far_side[axis] > 0.0:
			factor = minf(factor, far_side[axis] / bounds.end[axis])
	_runtime.scale = Vector2.ONE * factor
	_runtime.position = anchor


func _apply_view(info: Dictionary, offer: bool) -> void:
	_cancel_suggestion()
	var war_id: int = info.war_id
	if war_id != _war_id or _war.is_empty():
		_war = _backend.get_war_overview(war_id)
	_info = info
	_war_id = war_id
	_tag = str(info.target)
	_offer = offer
	_category = CATEGORIES.size() - 1 if _covert() else 0
	_sort_key = "name"
	_sort_descending = false
	_clear_terms()
	if _fallback:
		_refresh_quote()
		return
	_view.set_visible("peace_view_demand_bg", not _offer)
	_view.set_visible("peace_view_offer_bg", _offer)
	_view.set_visible("suggest_peace_button", not _offer)
	_view.set_visible("surrender_button", _offer)
	_view.set_sprite_frame("demand_tab", 1 if _offer else 2)
	_view.set_sprite_frame("offer_tab", 2 if _offer else 1)
	_present_war()
	_refresh_catalog()
	_refresh_quote()


func _present_war() -> void:
	if _fallback:
		return
	_view.set_text("war_name", str(_war.get("title", _loc("PEACETITLE"))))
	_view.set_text("warscore", _percent(int(_info.score_milli), true))
	var score := _view.get_control("warscore") as RichTextLabel
	score.mouse_filter = Control.MOUSE_FILTER_PASS
	score.tooltip_text = "%s\n%s" % [_info.occupation_text, _info.battle_text]
	_render_shields()


func _matches_commit(change: Dictionary) -> bool:
	return _mandate or _covert() or change.get("reset", false) or change.get("date_changed", false) or (int(change.get("domains", 0)) & ~AugustusSession.DIRTY_CLOCK) != 0


func _same_session() -> bool:
	return _backend != null and not _tag.is_empty() and _epoch == int(_backend.get_ui_read_version().epoch)


func _refresh_status(_change: Dictionary) -> void:
	if not is_visible_in_tree() or _tag.is_empty():
		return
	if not _same_session():
		cancel()
		return
	var pending := _pending_sheet
	var tag: String = pending.get("tag", _tag)
	var war_id: int = pending.get("war_id", _war_id)
	var offer: bool = pending.get("offer", _offer)
	var status: Dictionary = _backend.get_peace_status(tag, war_id, offer)
	# 无外交官仍可拟定条款；只有战争不再包含双方时，直接结束和谈。
	if status.war_id != war_id:
		cancel()
		return
	var latest: Dictionary = _backend.get_peace_view(tag, war_id, offer)
	if latest.get("loading", false):
		if pending.is_empty() and not _quote.is_empty():
			_show_quote_unavailable("…")
		return
	if not latest.get("ok", false):
		if pending.is_empty():
			_cancel_suggestion()
			_show_quote_unavailable(str(latest.reason))
		else:
			cancel()
		return
	if not pending.is_empty():
		_pending_sheet = {}
		_view.root.process_mode = PROCESS_MODE_INHERIT
		_apply_view(latest, offer)
		return
	var category: String = CATEGORIES[_category][3]
	var catalog_changed: bool = not category.is_empty() and (latest[category] != _info[category]
		or latest.payer != _info.payer or latest.recipient != _info.recipient)
	_info = latest
	_war = _backend.get_war_overview(_war_id)
	_present_war()
	if catalog_changed:
		_refresh_catalog()
	_refresh_quote()
	_suggestion_state_changed.emit()


func _set_direction(offer: bool) -> void:
	if _offer != offer:
		_change_negotiation(_tag, offer)


func _select_target(tag: String) -> void:
	if tag != _tag:
		_change_negotiation(tag, _offer)


func _change_negotiation(tag: String, offer: bool) -> void:
	if not is_visible_in_tree() or not _same_session() or not _pending_sheet.is_empty():
		return
	_cancel_suggestion()
	if _backend.get_peace_status(tag, _war_id, offer).war_id != _war_id:
		return
	var data: Dictionary = _backend.get_peace_view(tag, _war_id, offer)
	if data.get("loading", false):
		_wait_sheet(tag, _war_id, offer)
	elif data.get("ok", false):
		_apply_view(data, offer)
	else:
		_show_quote_unavailable(str(data.reason))


func _render_shields() -> void:
	var player := _backend.get_player_country()
	var attacking: bool = _war.get("player_attacking", true)
	var players: Array = _war.get("attackers" if attacking else "defenders", [])
	var enemies: Array = _war.get("defenders" if attacking else "attackers", [])
	var our_leader := str(_war.get("attacker" if attacking else "defender", ""))
	var enemy_leader := str(_war.get("defender" if attacking else "attacker", ""))
	_set_shield(_view.get_control("player_shield"), player, _info.player_name)
	_set_shield(_view.get_control("opponent_shield"), _tag, _info.target_name)
	_view.set_visible("player_shield_AL", player == our_leader)
	_view.set_visible("opponent_shield_AL", _tag == enemy_leader)
	GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control("opponent_shield"),
		_negotiation_tip(_info.target_name, _info.separate), "")
	GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control("player_shield"),
		_info.player_name + "\n" + _loc("PO_WENOTLEAD" if player != our_leader else "PO_WELEAD"), "")
	_render_participants("affected_allies", "affected_allies_shield_item", players)
	_render_participants("affected_enemies", "affected_enemies_shield_item", enemies)
	var sprite: String = _war.get("cb_sprite", CB_SPRITES.get(_war.get("cb_kind", ""), "GFX_cb_core"))
	_assign_icon("war_cb_icon", sprite)
	_assign_icon("war_wargoal_icon", sprite)
	_view.set_tooltip("war_cb_icon", str(_war.get("cb_name", _loc("CASUS_BELLI"))))
	_view.set_tooltip("war_wargoal_icon", str(_war.get("goal_detail", _loc("WAR_GOAL"))))


func _render_participants(list: String, template: String, countries: Array) -> void:
	var slot := _clear_list(list)
	for country: Dictionary in countries:
		var side := _runtime.instance_template(template, slot)
		var shield := _view.get_control_in(side, "ShieldButton")
		var leader: bool = country.role == "leader"
		var can_select: bool = country.can_negotiate and list != "affected_allies"
		var tip := _negotiation_tip(country.name, not leader) if can_select else str(country.get("peace_error", ""))
		if can_select and country.tag == _tag:
			tip = country.name + " · " + _loc("PEACETITLE")
		_set_shield(shield, country.tag, country.name if tip.is_empty() else tip)
		if can_select:
			shield.mouse_filter = Control.MOUSE_FILTER_STOP
			shield.gui_input.connect(_on_shield_input.bind(country.tag))
		if list == "affected_allies":
			_view.get_control_in(side, "Opinion_icon").visible = false
		else:
			_view.get_control_in(side, "no_peace").visible = not can_select


func _on_shield_input(event: InputEvent, tag: String) -> void:
	if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT and event.pressed:
		get_viewport().set_input_as_handled()
		# 当前盾牌随绑定对象重建，等鼠标处理完成后切换。
		_select_target.call_deferred(tag)


func _choose_category(index: int) -> void:
	_category = index
	_sort_key = "name"
	_sort_descending = false
	_refresh_catalog()
	_sync_catalog_selection()


func _sort(key: String) -> void:
	_sort_descending = not _sort_descending if key == _sort_key else false
	_sort_key = key
	_refresh_catalog()
	_sync_catalog_selection()


func _refresh_catalog(keep_scroll := false) -> void:
	if _fallback:
		return
	for index in CATEGORIES.size():
		var item: Array = CATEGORIES[index]
		_view.set_visible("peace_icon_%s_glow" % item[1], index == _category)
		_view.set_sprite_frame(item[0], 2 if index == _category else 1)
		_view.set_sprite_frame("peace_icon_" + item[1], 2 if index == _category else 1)
	var kind: String = CATEGORIES[_category][3]
	_view.set_disabled("sort_dip_cost", kind != "special_terms")
	var list := _clear_list("peace_list")
	if not keep_scroll:
		list.scroll_vertical = 0
	if _category == CATEGORIES.size() - 1:
		var row := _runtime.instance_template(ENTRY, list)
		var button := _view.get_control_in(row, "select") as Button
		_row_text(row, "text", _loc("WHITEPEACEWE_3"))
		button.tooltip_text = _loc("WHITE_PEACE")
		for slot: String in ["score", "overex", "dip_cost", "prestige"]:
			_row_text(row, slot, "")
		_row_frame(button)
		button.pressed.connect(_reset)
		_render_mandate(list)
		if _covert():
			_render_covert(list)
	var options: Array = _info.get(kind, []).duplicate()
	if kind == "special_terms":
		options = options.filter(func(option: Dictionary) -> bool:
			return option.category == CATEGORIES[_category][0])
	if options.is_empty():
		return
	options.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		if _sort_key in ["cost_milli", "diplomatic_power"] and a[_sort_key] != b[_sort_key]:
			return a[_sort_key] > b[_sort_key] if _sort_descending else a[_sort_key] < b[_sort_key]
		if _sort_key in ["recipient", "payer"]:
			var left := _option_party(kind, a, _sort_key)
			var right := _option_party(kind, b, _sort_key)
			if left != right:
				return left > right if _sort_descending else left < right
		return a.name.naturalnocasecmp_to(b.name) > 0 if _sort_descending else a.name.naturalnocasecmp_to(b.name) < 0)
	for option: Dictionary in options:
		var row := _runtime.instance_template(ENTRY, list)
		var button := _view.get_control_in(row, "select") as Button
		button.toggle_mode = true
		button.set_pressed_no_signal(_is_selected(kind, option))
		button.set_meta("peace_term", option)
		var text := _option_text(kind, option)
		var tip := str(option.get("detail", text))
		if option.has("cost_text"):
			tip += "\n" + str(option.cost_text)
		GameSession.ui_tooltip_manager.set_text_tooltip(button, tip, "")
		_row_frame(button)
		_row_text(row, "text", text)
		_row_text(row, "score", _percent(option.cost_milli))
		for name: String in ["overex", "prestige"]:
			_row_text(row, name, "-")
		_row_text(row, "dip_cost", str(option.get("diplomatic_power", "-")))
		_set_shield(_view.get_control_in(row, "country_flag"), _option_party(kind, option, "recipient"), "")
		_set_shield(_view.get_control_in(row, "country_flag_2"), _option_party(kind, option, "payer"), "")
		button.toggled.connect(_toggle_term.bind(kind, option))


func _ordinary_terms_empty() -> bool:
	return (_terms.ducats_loans == 0 and _terms.provinces.is_empty()
		and _terms.annul_alliances.is_empty() and _terms.return_cores.is_empty()
		and _terms.special_terms.is_empty())


func _mandate_quote() -> Dictionary:
	if _offer or _war.get("cb_kind") not in ["take_mandate", "cb_claim_throne", "cb_restore_personal_union", "succession"] or _info.separate or not _same_session():
		return {}
	return _backend.get_mandate_peace_quote(_tag, _war_id)


func _render_covert(list: ScrollContainer) -> void:
	for item: Dictionary in _special.rows:
		var row: Control = _runtime.instance_template(ENTRY, list)
		var button: Button = _view.get_control_in(row, "select") as Button
		_row_text(row, "text", str(item.title))
		_row_text(row, "score", _percent(int(item.cost_milli)) if item.has("cost_milli") else "—")
		for slot: String in ["overex", "dip_cost", "prestige"]:
			_row_text(row, slot, "")
		_special.configure(button, item, _refresh_quote)
		_row_frame(button)

func _render_mandate(list: ScrollContainer) -> void:
	var proposal := _quote if _mandate else _mandate_quote()
	if proposal.is_empty():
		return
	var row := _runtime.instance_template(ENTRY, list)
	var button := _view.get_control_in(row, "select") as Button
	_row_text(row, "text", str(proposal.get("title", "—")))
	_row_text(row, "score", str(proposal.get("cost", "—")))
	_row_text(row, "prestige", str(proposal.get("prestige", "—")))
	for slot: String in ["overex", "dip_cost"]:
		_row_text(row, slot, "")
	button.toggle_mode = true
	button.set_pressed_no_signal(_mandate)
	button.disabled = not _mandate and (not proposal.get("ok", false) or not _ordinary_terms_empty())
	button.tooltip_text = str(proposal.get("tip", "")) + "\n" + str(proposal.get("reason", ""))
	_row_frame(button)
	button.toggled.connect(_toggle_mandate.bind(_war_id, _tag))


func _toggle_mandate(on: bool, war_id: int, target: String) -> void:
	if (not visible or not _same_session() or not _pending_sheet.is_empty()
			or war_id != _war_id or target != _tag or _offer or not _ordinary_terms_empty()):
		return
	_cancel_suggestion()
	_mandate = on
	_refresh_quote()


func _row_text(row: Control, slot: String, text: String) -> void:
	var label := _view.get_control_in(row, slot) as RichTextLabel
	UiRichText.set_source(label, text, GameSession.ui_font_cache)


func _row_frame(button: Button) -> void:
	var style := GameSession.ui_font_cache.frame_style(button.get_meta("eu4_sprite_sheet"),
		button.get_meta("eu4_sprite_frames"), (4 if _offer else 1) if button.button_pressed else 0)
	for state: String in ["normal", "hover", "pressed", "focus"]:
		button.add_theme_stylebox_override(state, style)


func _option_text(kind: String, option: Dictionary) -> String:
	match kind:
		"return_cores":
			return _loc("PEACEOFFER_RETURN_CORES_TO").replace("$PROV$", option.name).replace("$COUNTRY$", option.recipient_name)
		"annul_alliances":
			return _loc("ANNUL_TREATY_WITH").replace("$WHO$", option.name)
		_:
			return option.name


func _option_party(kind: String, option: Dictionary, part: String) -> String:
	if (kind == "return_cores" and part == "recipient") or (kind == "annul_alliances" and part == "payer"):
		return str(option.tag)
	return str(_info[part])


func _is_selected(kind: String, item: Dictionary) -> bool:
	match kind:
		"return_cores": return _terms.return_cores.get(item.id, "") == item.tag
		"annul_alliances": return item.tag in _terms.annul_alliances
		"special_terms": return item.id in _terms.special_terms
		_: return item.id in _terms.provinces


func _toggle_term(on: bool, kind: String, item: Dictionary) -> void:
	if not _same_session() or not _pending_sheet.is_empty() or (on and not _can_add_term(kind, item)):
		return
	_cancel_suggestion()
	_set_term(_terms, on, kind, item)
	_refresh_quote()


func _set_term(terms: Dictionary, on: bool, kind: String, item: Dictionary) -> void:
	match kind:
		"return_cores":
			if on:
				var index: int = terms.provinces.find(item.id)
				if index >= 0:
					terms.provinces.remove_at(index)
				terms.return_cores[item.id] = item.tag
			else:
				terms.return_cores.erase(item.id)
		"annul_alliances":
			if on:
				terms.annul_alliances.append(item.tag)
			else:
				terms.annul_alliances.remove_at(terms.annul_alliances.find(item.tag))
		"special_terms":
			if on:
				terms.special_terms.append(item.id)
			else:
				terms.special_terms.remove_at(terms.special_terms.find(item.id))
		_:
			if on:
				terms.return_cores.erase(item.id)
				terms.provinces.append(item.id)
			else:
				terms.provinces.remove_at(terms.provinces.find(item.id))


func _clear_terms() -> void:
	_special.clear()
	_mandate = false
	_terms = _empty_terms()


func _empty_terms() -> Dictionary:
	return {"provinces": PackedInt64Array(), "ducats_loans": 0,
		"annul_alliances": PackedStringArray(), "return_cores": {}, "special_terms": PackedStringArray()}


func _reset() -> void:
	_cancel_suggestion()
	_clear_terms()
	_refresh_quote()


func _cash_step() -> int:
	if _covert() and not _special.revolutionary:
		return int(_special.quote.get("loan_cost_milli", _info.ducats_loan_cost_milli))
	return int(_info.ducats_loan_cost_milli)


func _change_cash(delta: int) -> void:
	if _mandate or not _same_session() or not _pending_sheet.is_empty():
		return
	if delta > 0 and ((_covert() and not _special.gold) or int(_quote.get("cost_milli", 0)) + _cash_step() > int(_info.cost_cap_milli)):
		return
	_cancel_suggestion()
	_terms.ducats_loans = clampi(_terms.ducats_loans + delta, 0, _info.max_ducats_loans)
	_refresh_quote()


func _cancel_suggestion() -> void:
	_suggestion += 1
	_suggestion_state_changed.emit()


func _suggest_quote(serial: int, draft: Dictionary) -> Dictionary:
	while serial == _suggestion:
		var result: Dictionary = _backend.quote_peace_offer(_tag, _war_id, _offer, draft)
		if not result.get("loading", false):
			return result
		# 联机报价回执会经外交脏域触发刷新；编辑与关闭也立即结束等待。
		await _suggestion_state_changed
	return {}


func _suggest() -> void:
	if _mandate or _covert() or not is_visible_in_tree() or not _same_session() or not _pending_sheet.is_empty():
		return
	_cancel_suggestion()
	var serial := _suggestion
	var draft := _empty_terms()
	var quote := {}
	if _offer:
		for shares in range(1, int(_info.max_ducats_loans) + 1):
			draft.ducats_loans = shares
			quote = await _suggest_quote(serial, draft)
			if serial != _suggestion: return
			if quote.get("accepted", false):
				break
		if not quote.get("accepted", false):
			draft.ducats_loans = 0
			quote = {}
			for option: Dictionary in _info.provinces:
				_set_term(draft, true, "provinces", option)
				quote = await _suggest_quote(serial, draft)
				if serial != _suggestion: return
				if quote.get("accepted", false):
					break
	else:
		# 只采纳可由真实报价接受的金额与省份。
		var remaining := int(_info.get("acceptance_score_milli", _info.score_milli))
		var options: Array = _info.provinces.duplicate()
		options.sort_custom(func(a: Dictionary, b: Dictionary) -> bool: return a.cost_milli > b.cost_milli)
		for option: Dictionary in options:
			if option.cost_milli <= remaining:
				_set_term(draft, true, "provinces", option)
				var trial := await _suggest_quote(serial, draft)
				if serial != _suggestion: return
				if trial.get("accepted", false):
					quote = trial
					remaining -= int(option.cost_milli)
				else:
					_set_term(draft, false, "provinces", option)
		for shares in range(1, int(_info.max_ducats_loans) + 1):
			draft.ducats_loans = shares
			var trial := await _suggest_quote(serial, draft)
			if serial != _suggestion: return
			if not trial.get("accepted", false):
				draft.ducats_loans = shares - 1
				break
			quote = trial
	if quote.is_empty():
		quote = await _suggest_quote(serial, draft)
		if serial != _suggestion: return
	if not quote.get("accepted", false):
		_clear_terms()
		quote = {}
	else:
		_terms = draft
	_refresh_quote(quote)


func _can_add_term(kind: String, item: Dictionary) -> bool:
	if _covert() and (kind != "provinces" or not _special.land):
		return false
	if _mandate:
		return false
	var replace_cost := int(_selected_transfer_costs.get(item.id, 0)) if kind in ["provinces", "return_cores"] else 0
	return int(_quote.get("cost_milli", 0)) + int(item.cost_milli) - replace_cost <= int(_info.cost_cap_milli)


func _sync_catalog_selection() -> void:
	var kind: String = CATEGORIES[_category][3]
	if kind.is_empty():
		return
	for button: Button in _catalog_buttons():
		var item: Dictionary = button.get_meta("peace_term")
		var selected := _is_selected(kind, item)
		button.set_pressed_no_signal(selected)
		button.disabled = not selected and not _can_add_term(kind, item)
		_row_frame(button)


func _catalog_buttons() -> Array[Button]:
	var buttons: Array[Button] = []
	var host := _view.get_control("peace_list").get_node("Items")
	for slot: Control in host.get_children():
		var button := _view.get_control_in(slot, "select") as Button
		if button.has_meta("peace_term"):
			buttons.append(button)
	return buttons


func _ask_quote() -> Dictionary:
	if _covert():
		_special.revolutionary = str(_war.get("cb_kind", "")) in CovertPeace.REVOLUTION
		var special_quote: Dictionary = _special.read(_backend, _tag, _war_id, _offer, _terms)
		if not _special.selected.is_empty():
			return special_quote
	if _mandate:
		var proposal := _mandate_quote()
		return proposal if not proposal.is_empty() else {"ok": false, "reason": _loc("PEACETITLE")}
	return _backend.quote_peace_offer(_tag, _war_id, _offer, _terms)


func _refresh_quote(quote: Dictionary = {}) -> void:
	if not _same_session():
		_quote.clear()
		_view.set_disabled("send", true)
		return
	_quote = _ask_quote() if _mandate or _covert() or quote.is_empty() else quote
	if _category == CATEGORIES.size() - 1 and (_covert() or _war.get("cb_kind") == "take_mandate"):
		_refresh_catalog(true)
	_selected_transfer_costs.clear()
	for kind: String in ["provinces", "return_cores"]:
		for item: Dictionary in _info[kind]:
			if _is_selected(kind, item):
				_selected_transfer_costs[item.id] = item.cost_milli
	_refresh_map_colors()
	if _fallback:
		var step := _cash_step()
		var special_quote: Dictionary = _special.quote
		_special.quote = _quote
		_special.gold = not _covert() or _special.gold
		_special.render_fallback(_view, _info, _terms, _refresh_quote)
		_special.quote = special_quote
		_view.set_disabled("plus", not _special.gold or _terms.ducats_loans >= _info.max_ducats_loans \
			or int(_quote.get("cost_milli", 0)) + step > int(_info.cost_cap_milli))
		return
	_sync_catalog_selection()
	var accepted: bool = _quote.get("accepted", false)
	var summary: Array[String] = []
	for term: Dictionary in _special.selected:
		summary.append(_special.title(term))
	var cessions: Array[String] = []
	for item: Dictionary in _info.provinces:
		if item.id in _terms.provinces:
			cessions.append(item.name)
	if not cessions.is_empty():
		summary.append(_loc("SECEDE_PROVINCES").replace("$WHO$", _info.payer_name)
			.replace("$WHAT$", ", ".join(cessions)).replace("$TO$", _info.recipient_name))
	for kind: String in ["return_cores", "annul_alliances"]:
		for item: Dictionary in _info[kind]:
			if _is_selected(kind, item):
				summary.append(_option_text(kind, item))
	for item: Dictionary in _info.special_terms:
		if _is_selected("special_terms", item):
			summary.append(item.detail)
	var money := str(_quote.get("ducats", "—"))
	if _terms.ducats_loans > 0:
		summary.append(_loc("PAY_CASH").replace("$WHO$", _info.payer_name).replace("$WHAT$", money).strip_edges())
	if _mandate:
		summary.append(str(_quote.get("title", "—")))
		if _quote.has("score"):
			summary.append("%s%% / %s%% · %s %s" % [_quote.cost, _quote.score, _loc("prestige"), _quote.prestige])
	if summary.is_empty():
		summary.append(_loc("WHITE_PEACE"))
	if accepted:
		summary.append(_loc("PEACEOFFER_TRUCE").replace("$DATE$", str(_quote.until)))
	else:
		summary.append(str(_quote.get("reason", "")))
	summary.append(_negotiation_tip(_info.target_name, _info.separate))
	_view.set_text("desc", "\n".join(summary))
	_view.set_text("cash", money)
	_view.set_text("dip_value", str(_quote.get("diplomatic_power", "—")))
	# 原版提议价值四舍五入到整点，直接显示数字。
	_view.set_text("offer_score", str(roundi(float(_quote.cost_milli) / 1000.0)) if _quote.has("cost_milli") else "—")
	if _mandate:
		_view.set_text("offer_score", str(_quote.get("cost", "—")))
	_view.set_text("prestige_value", str(_quote.get("prestige", "—")) if _mandate else "—")
	if _covert():
		_view.set_text("prestige_value", "%.2f" % (float(_quote.get("prestige_milli", 0)) / 1000.0))
	for key: String in ["suggest_peace_button", "surrender_button"]:
		_view.set_disabled(key, _mandate or _covert())
	_view.set_disabled("deccash", _terms.ducats_loans == 0)
	var step := _cash_step()
	_view.set_disabled("inccash", (_covert() and not _special.gold) or _mandate or _terms.ducats_loans >= _info.max_ducats_loans \
		or int(_quote.get("cost_milli", 0)) + step > int(_info.cost_cap_milli))
	var cash_help := _loc("PEACE_VIEW_GOLD_ADD_REMOVE")
	cash_help = cash_help.replace("$GOLD|+$", str(_info.loan_ducats)).replace("$WS|+1$", _percent(step))
	for key: String in ["inccash", "deccash"]:
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control(key), cash_help, "")
	_view.set_disabled("send", not _quote.get("can_send", false))
	var tip := _loc("PEACE_WILL_PROBABLY_ACCEPT" if accepted else "PEACE_WILL_PROBABLY_NOT_ACCEPT")
	var send_error := str(_quote.get("send_error", ""))
	_view.set_tooltip("send", send_error if not send_error.is_empty() else tip + "\n" + str(_quote.get("reason", "")))
	for key: String in ["terms_accepted", "terms_declined"]:
		_view.set_visible(key, not _quote.get("loading", false) and accepted == (key == "terms_accepted"))
		_view.get_control(key).mouse_filter = Control.MOUSE_FILTER_PASS
		_view.set_tooltip(key, tip)
	_view.set_visible("better_offer_icon", false)
	var impacts: Dictionary = _quote.get("ae_impacts", {})
	var biggest := 0
	for amount: int in impacts.values():
		biggest = maxi(biggest, amount)
	_view.set_text("aggressiveexp_value", "%.1f" % (float(biggest) / 1000.0) if _quote.get("ok", false) else "—")
	var risk: PackedStringArray = _quote.get("coalition_risk_countries", PackedStringArray())
	_view.set_visible("coalition_icon", not risk.is_empty())
	_view.get_control("coalition_icon").mouse_filter = Control.MOUSE_FILTER_PASS
	_view.set_tooltip("coalition_icon", ", ".join(risk))


func _refresh_map_colors() -> void:
	if not is_instance_valid(_map_view):
		return
	var candidates := {}
	for item: Dictionary in _info.provinces:
		var state := ProvinceMapView.PeaceTermState.AVAILABLE if _can_add_term("provinces", item) \
			else ProvinceMapView.PeaceTermState.OVER_LIMIT
		if _selected_transfer_costs.has(item.id):
			state = ProvinceMapView.PeaceTermState.SELECTED
		candidates[item.id] = state
	_map_view.set_peace_map_colors(_info.friendly, _info.hostile, candidates)


func _send() -> void:
	if not visible or not _same_session() or not _pending_sheet.is_empty():
		return
	if _covert() and not _special.selected.is_empty():
		var confirmed: Dictionary = _special.order.duplicate(true)
		_refresh_quote()
		if confirmed.is_empty() or confirmed != _special.order or not bool(_quote.get("can_send", false)):
			return
		confirmed_covert.emit(_war_id, confirmed)
		dismiss()
		return
	if _mandate:
		var order: Dictionary = _quote.get("order", {})
		if order.is_empty() or not _ordinary_terms_empty() or _offer:
			return
		if _mandate_quote().get("order", {}) != order:
			_refresh_quote()
			return
		confirmed_mandate.emit(_war_id, order)
		dismiss()
		return
	_refresh_quote()
	if not _quote.get("can_send", false):
		return
	confirmed_peace.emit(_tag, _terms.provinces, _terms.ducats_loans, _war_id,
		_offer, _terms.annul_alliances, _terms.return_cores, _terms.special_terms)
	dismiss()


func _negotiation_tip(country: String, separate: bool) -> String:
	return _loc("NEGOTIATE_SEPARATE_PEACE_WITH" if separate else "NEGOTIATE_PEACE_WITH_WARLEADER").replace("$COUNTRY|Y$", country)


func _set_shield(slot: Control, tag: String, tip: String) -> void:
	var icon := slot as TextureRect
	icon.texture = _flags.get_flag(_directory, tag, icon.get_meta("eu4_sprite"))
	Layout.fit_intrinsic_art(icon, icon.texture)
	if not tip.is_empty():
		GameSession.ui_tooltip_manager.set_text_tooltip(icon, tip, "")


func _assign_icon(slot: String, sprite: String) -> void:
	var icon := _view.get_control(slot) as TextureRect
	if not sprite.is_empty():
		var texture := GameSession.ui_font_cache.inline_icon(sprite)
		if texture != null:
			icon.texture = texture
	icon.mouse_filter = Control.MOUSE_FILTER_PASS


func _clear_list(key: String) -> ScrollContainer:
	var list := _view.get_control(key) as ScrollContainer
	var host := list.get_node("Items")
	UiListController.retire_rows(host.get_children(), true)
	return list


static func _prepare_shield(spec: Dictionary) -> void:
	if spec.name in SHIELDS:
		Layout.flag_icon(spec)


static func _percent(milli: int, signed_value := false) -> String:
	var value := float(milli) / 1000.0
	var shown := "%.0f" % value if milli % 1000 == 0 else "%.1f" % value
	return ("+" if signed_value and milli > 0 else "") + shown + "%"


func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)
