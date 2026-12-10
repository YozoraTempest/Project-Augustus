# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested
signal confirmed_peace(tag: String, provinces: PackedInt64Array, ducats_loans: int,
	war_id: int, offer: bool, annul_alliances: PackedStringArray, return_cores: Dictionary)

const SHEET := "peace_view"
const GUI := "interface/peaceview.gui"
const ENTRY := "peace_entry"
const PEACE_SLICE := "diplomacy.peace"
const CB_SPRITES := {"no_cb": "GFX_nocasusbelli", "conquest": "GFX_cb_conquest",
	"reconquest": "GFX_cb_core", "coalition": "GFX_cb_super_badboy"}
const CATEGORIES := [
	["secede_provinces", "cede", "PROVINCES", "provinces"],
	["give_up_cores", "revokecores", "GIVE_UP_CORES", ""],
	["return_cores", "returncores", "PEACE_RETURN_CORES", "return_cores"],
	["cancel_vassals", "cancelvassal", "CANCEL_VASSALS", ""],
	["release_nations", "releasenation", "RELEASE_NATIONS", ""],
	["annul_treaties", "annultreaty", "PEACE_ANNUL", "annul_alliances"],
	["treaties", "treaties", "PEACE_TREATIES", ""],
]
const SHIELDS := {"player_shield": 92, "opponent_shield": 92, "BelligerentShieldButton": 32,
	"ShieldButton": 32, "country_flag": 22, "country_flag_2": 22}
const CONDITIONAL_ROW_ICONS := ["wargoal_icon", "desire_icon", "claim_button",
	"core_button", "perma_claim_button", "unlawful_territory"]
# peace_list_button 的 402×29 帧在 x=212、275、338、368 划分数值列。
const ROW_CELLS := {
	"country_flag": Rect2i(7, 6, 22, 16), "text": Rect2i(32, 0, 151, 29),
	"country_flag_2": Rect2i(187, 6, 22, 16),
	"overex": Rect2i(213, 0, 62, 29), "score": Rect2i(276, 0, 62, 29),
	"dip_cost": Rect2i(339, 0, 29, 29), "prestige": Rect2i(369, 0, 28, 29),
}

var available := false
var _runtime: UiRuntime
var _view: UiView
var _flags: UiFlagCache
var _directory := ""
var _origin := Vector2.ZERO
var _room := Vector2.ZERO
var _backend: AugustusSession
var _tag := ""
var _war_id := 0
var _offer := false
var _category := 0
var _info := {}
var _war := {}
var _terms := {}
var _quote := {}
var _sort_key := "name"
var _sort_descending := false
var _paused_here := false
var _was_paused := false
var _context: UiDataContext


func setup(directory: String) -> void:
	var loaded := GameSession.assets.load_ui_document(directory, GUI)
	if not loaded.ok or not loaded.document.templates.has_all([SHEET, ENTRY,
			"BelligerentShieldItem", "affected_allies_shield_item", "affected_enemies_shield_item"]):
		return
	_directory = directory
	GameSession.ui_font_cache.use_directory(directory)
	_flags = UiFlagCache.new(GameSession.assets)
	var document: Dictionary = loaded.document.duplicate(true)
	var frame: Dictionary = document.templates[SHEET]
	var start: Dictionary = frame.layout.mode.position
	_origin = Vector2(start.x, start.y)
	_set_origin(frame)
	frame.layout.mode.fullscreen = false
	frame.layout.mode.anchor = "UPPER_LEFT"
	document.roots = [frame]
	document.coordinate_space = "baseline_1080"
	for spec: Dictionary in frame.children:
		_prepare_shield(spec)
	for key: String in [ENTRY, "BelligerentShieldItem", "affected_allies_shield_item", "affected_enemies_shield_item"]:
		var row: Dictionary = document.templates[key]
		_set_origin(row)
		if key == ENTRY:
			row.layout.mode.size = {"x": 402, "y": 29}
		for item: Dictionary in row.children:
			_prepare_shield(item)
			if key == ENTRY and ROW_CELLS.has(item.name):
				var cell: Rect2i = ROW_CELLS[item.name]
				item.layout.mode.position = {"x": cell.position.x, "y": cell.position.y}
				item.layout.mode.show_position = item.layout.mode.position
				item.layout.mode.size = {"x": cell.size.x, "y": cell.size.y}
			if item.name in CONDITIONAL_ROW_ICONS:
				item.layout.visible = false
	_runtime = UiRuntime.new()
	add_child(_runtime)
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_view = _runtime.view
	var demand := _view.get_control("peace_view_demand_bg") as TextureRect
	var offer := _view.get_control("peace_view_offer_bg") as TextureRect
	if demand.texture == null or offer.texture == null:
		return
	_room = Vector2(_origin.x + demand.position.x + maxf(demand.size.x, offer.size.x), -_origin.y + 5)
	for bg: TextureRect in [demand, offer]:
		bg.mouse_filter = Control.MOUSE_FILTER_STOP
	# 两张底图的数值凹槽都在和谈窗口的 x=385 至 437；标题和接受图标沿用原版锚点。
	var offer_score := _view.get_control("offer_score") as RichTextLabel
	offer_score.position.x = 385.0
	offer_score.size.x = 52.0
	offer_score.autowrap_mode = TextServer.AUTOWRAP_OFF
	offer_score.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	var desc := _view.get_control("desc") as RichTextLabel
	desc.scroll_active = true
	desc.mouse_filter = Control.MOUSE_FILTER_STOP
	desc.set_meta("ui_text_tooltip", ["", ""])
	for key: String in ["affected_allies", "affected_enemies"]:
		_view.get_control(key).get_node("Items").add_theme_constant_override("separation", 2)
	for key: String in ["affected_allies", "affected_enemies", "belligerents_box"]:
		(_view.get_control(key) as ScrollContainer).vertical_scroll_mode = ScrollContainer.SCROLL_MODE_SHOW_NEVER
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
	_view.bind_button("sort_receiver", _sort.bind("recipient"))
	_view.bind_button("sort_giver", _sort.bind("payer"))
	for row: Array in [["sort_receiver", "SORT_BY_RECEIVER"], ["sort_giver", "SORT_BY_GIVER"],
			["sort_overex", "SORT_OVEREXT"], ["sort_dip_cost", "SORT_BY_DIP_COST"],
			["sort_prestige", "SORT_BY_PRESTIGE"]]:
		_view.set_tooltip(row[0], _loc(row[1]))
	for key: String in ["sort_overex", "sort_dip_cost", "sort_prestige"]:
		_view.set_disabled(key, true)
	for index in CATEGORIES.size():
		var item: Array = CATEGORIES[index]
		_view.bind_button(item[0], _choose_category.bind(index))
		_view.bind_button("peace_icon_" + item[1], _choose_category.bind(index))
		for control: String in [item[0], "peace_icon_" + item[1]]:
			_view.set_tooltip(control, _loc(item[2]))
			_view.set_disabled(control, item[3].is_empty() and index != 6)
	for key: String in ["prestige_value", "dip_value", "overex_value", "adm_value"]:
		_view.set_text(key, "—")
	available = true
	_context = GameSession.ui_root_context.create_child("peace")
	_runtime.attach_context(_context)
	_context.watch(PEACE_SLICE, _on_peace_patch)
	resized.connect(_layout)
	AppSettings.gui_scale_changed.connect(_layout)
	visibility_changed.connect(_restore_pause)
	_layout()


func open_for_country(backend: AugustusSession, tag: String, war_id := 0) -> String:
	if not available:
		return "%s: %s" % [_loc("PEACETITLE"), GUI]
	var data: Dictionary = backend.get_peace_view(tag, war_id, false)
	if not data.get("ok", false):
		return str(data.reason)
	_backend = backend
	_war.clear()
	_apply_view(data, false)
	if not visible:
		_was_paused = get_tree().paused
		_paused_here = true
		get_tree().paused = true
	show()
	return ""


func dismiss() -> void:
	hide()
	_tag = ""


func cancel() -> void:
	if not visible:
		return
	dismiss()
	close_requested.emit()


func _input(event: InputEvent) -> void:
	if is_visible_in_tree() and event.is_action_pressed("ui_cancel") and not event.is_echo():
		get_viewport().set_input_as_handled()
		cancel()


func _restore_pause() -> void:
	if _paused_here and not is_visible_in_tree():
		_paused_here = false
		get_tree().paused = _was_paused


func _exit_tree() -> void:
	if _paused_here:
		get_tree().paused = _was_paused


func _layout() -> void:
	if not available:
		return
	var factor := minf(AppSettings.gui_scale, minf(size.x / _room.x, size.y / _room.y))
	_runtime.scale = Vector2.ONE * factor
	_runtime.position = Vector2(_origin.x * factor, size.y + _origin.y * factor)


func _apply_view(info: Dictionary, offer: bool) -> void:
	var war_id: int = info.war_id
	if war_id != _war_id or _war.is_empty():
		_war = _backend.get_war_overview(war_id)
	_info = info
	_war_id = war_id
	_tag = str(info.target)
	_offer = offer
	_category = 0
	_sort_key = "name"
	_sort_descending = false
	_clear_terms()
	_context.subscribe(PEACE_SLICE, "country:" + _tag, "immediate", {
		"war_id": _war_id, "offer": _offer, "summary_only": true})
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
	_view.set_text("war_name", str(_war.get("title", _loc("PEACETITLE"))))
	_view.set_text("warscore", _percent(int(_info.score_milli), true))
	var score := _view.get_control("warscore") as RichTextLabel
	score.mouse_filter = Control.MOUSE_FILTER_PASS
	score.tooltip_text = "%s\n%s" % [_info.occupation_text, _info.battle_text]
	_render_shields()


func _on_peace_patch(data: Dictionary) -> void:
	if not is_visible_in_tree() or _tag.is_empty() or data.get("target") != _tag or data.get("offer") != _offer:
		return
	if data.get("war_id") != _war_id and data.get("war_id") != null:
		return
	if data.get("state_revision") == _info.get("state_revision"):
		return
	var latest: Dictionary = _backend.get_peace_view(_tag, _war_id, _offer)
	if not latest.get("ok", false):
		_info.state_revision = data.get("state_revision")
		_view.set_text("desc", str(latest.reason))
		_view.set_disabled("send", true)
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


func _set_direction(offer: bool) -> void:
	if _offer == offer:
		return
	var data: Dictionary = _backend.get_peace_view(_tag, _war_id, offer)
	if data.get("ok", false):
		_apply_view(data, offer)
	else:
		_view.set_text("desc", str(data.reason))


func _select_target(tag: String) -> void:
	if not visible or tag == _tag:
		return
	var data: Dictionary = _backend.get_peace_view(tag, _war_id, _offer)
	if data.get("ok", false):
		_apply_view(data, _offer)
	else:
		_view.set_text("desc", str(data.reason))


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
	_render_participants("belligerents_box", "BelligerentShieldItem", enemies)
	var sprite: String = CB_SPRITES.get(_war.get("cb_kind", ""), "GFX_cb_core")
	_assign_icon("war_cb_icon", sprite)
	_assign_icon("war_wargoal_icon", sprite)
	_view.set_tooltip("war_cb_icon", str(_war.get("cb_name", _loc("CASUS_BELLI"))))
	var goal := str(_war.get("goal_name", _loc("WAR_GOAL")))
	if _war.has("goal_province_name"):
		goal += " · " + str(_war.goal_province_name)
	_view.set_tooltip("war_wargoal_icon", goal)


func _render_participants(list: String, template: String, countries: Array) -> void:
	var host := _clear_list(list)
	for country: Dictionary in countries:
		var side := _runtime.instance_template(template, host)
		var is_belligerent := template == "BelligerentShieldItem"
		var shield := _view.get_control_in(side, "BelligerentShieldButton" if is_belligerent else "ShieldButton")
		var leader: bool = country.role == "leader"
		var can_select: bool = country.can_negotiate and list != "affected_allies"
		var tip := _negotiation_tip(country.name, not leader) if can_select else str(country.get("peace_error", ""))
		if can_select and country.tag == _tag:
			tip = country.name + " · " + _loc("PEACETITLE")
		_set_shield(shield, country.tag, country.name if tip.is_empty() else tip)
		if can_select:
			shield.mouse_filter = Control.MOUSE_FILTER_STOP
			shield.gui_input.connect(_on_shield_input.bind(country.tag))
		if is_belligerent:
			_view.get_control_in(side, "leader").visible = leader
		elif list == "affected_allies":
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


func _sort(key: String) -> void:
	_sort_descending = not _sort_descending if key == _sort_key else false
	_sort_key = key
	_refresh_catalog()


func _refresh_catalog() -> void:
	for index in CATEGORIES.size():
		var item: Array = CATEGORIES[index]
		_view.set_visible("peace_icon_%s_glow" % item[1], index == _category)
		_view.set_sprite_frame(item[0], 2 if index == _category else 1)
		_view.set_sprite_frame("peace_icon_" + item[1], 2 if index == _category else 1)
	var kind: String = CATEGORIES[_category][3]
	var host := _clear_list("peace_list")
	(_view.get_control("peace_list") as ScrollContainer).scroll_vertical = 0
	if _category == CATEGORIES.size() - 1:
		var row := _runtime.instance_template(ENTRY, host)
		var button := _view.get_control_in(row, "select") as Button
		row.custom_minimum_size.y = button.size.y
		_row_text(row, "text", _loc("WHITEPEACEWE_3"))
		button.tooltip_text = _loc("WHITE_PEACE")
		for slot: String in ["score", "overex", "dip_cost", "prestige"]:
			_row_text(row, slot, "")
		_row_frame(button)
		button.pressed.connect(_prepare_white_peace)
		return
	var options: Array = _info.get(kind, []).duplicate()
	if options.is_empty():
		return
	options.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		if _sort_key == "cost_milli" and a.cost_milli != b.cost_milli:
			return a.cost_milli > b.cost_milli if _sort_descending else a.cost_milli < b.cost_milli
		if _sort_key in ["recipient", "payer"]:
			var left := _option_party(kind, a, _sort_key)
			var right := _option_party(kind, b, _sort_key)
			if left != right:
				return left > right if _sort_descending else left < right
		return a.name.naturalnocasecmp_to(b.name) > 0 if _sort_descending else a.name.naturalnocasecmp_to(b.name) < 0)
	for option: Dictionary in options:
		var row := _runtime.instance_template(ENTRY, host)
		var button := _view.get_control_in(row, "select") as Button
		row.custom_minimum_size.y = button.size.y
		row.clip_contents = true
		button.toggle_mode = true
		button.set_pressed_no_signal(_is_selected(kind, option))
		button.set_meta("peace_term", option)
		if kind == "return_cores":
			button.set_meta("province_id", option.id)
		var text := _option_text(kind, option)
		var tip := text + "\n" + str(option.cost_text) if option.has("cost_text") else text
		GameSession.ui_tooltip_manager.set_text_tooltip(button, tip, "")
		_row_frame(button)
		_row_text(row, "text", text)
		_row_text(row, "score", _percent(option.cost_milli))
		for name: String in ["overex", "dip_cost", "prestige"]:
			_row_text(row, name, "-")
		_set_shield(_view.get_control_in(row, "country_flag"), _option_party(kind, option, "recipient"), "", "GFX_flag_small")
		_set_shield(_view.get_control_in(row, "country_flag_2"), _option_party(kind, option, "payer"), "", "GFX_flag_small")
		button.toggled.connect(_toggle_term.bind(kind, option, button))


func _row_text(row: Control, slot: String, text: String) -> void:
	var label := _view.get_control_in(row, slot) as RichTextLabel
	label.autowrap_mode = TextServer.AUTOWRAP_OFF
	label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	label.horizontal_alignment = HORIZONTAL_ALIGNMENT_LEFT if slot == "text" else HORIZONTAL_ALIGNMENT_CENTER
	label.clip_contents = true
	UiRichText.set_source(label, text, GameSession.ui_font_cache)


func _row_frame(button: Button) -> void:
	var style := GameSession.ui_font_cache.frame_style(button.get_meta("eu4_sprite_sheet"),
		5, (4 if _offer else 1) if button.button_pressed else 0)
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
		_: return item.id in _terms.provinces


func _toggle_term(on: bool, kind: String, item: Dictionary, button: Button) -> void:
	_set_term(on, kind, item)
	_row_frame(button)
	if kind == "return_cores":
		# 同一省份不能同时还给两个国家。
		for row: Control in button.get_parent().get_parent().get_children():
			var other := _view.get_control_in(row, "select") as Button
			if other != button and other.get_meta("province_id", -1) == item.id and on:
				other.set_pressed_no_signal(false)
				_row_frame(other)
	_refresh_quote()


func _set_term(on: bool, kind: String, item: Dictionary) -> void:
	match kind:
		"return_cores":
			if on:
				_terms.return_cores[item.id] = item.tag
			else:
				_terms.return_cores.erase(item.id)
		"annul_alliances":
			if on:
				_terms.annul_alliances.append(item.tag)
			else:
				_terms.annul_alliances.remove_at(_terms.annul_alliances.find(item.tag))
		_:
			if on:
				_terms.provinces.append(item.id)
			else:
				_terms.provinces.remove_at(_terms.provinces.find(item.id))


func _clear_terms() -> void:
	_terms = {"provinces": PackedInt64Array(), "ducats_loans": 0,
		"annul_alliances": PackedStringArray(), "return_cores": {}}


func _reset() -> void:
	_clear_terms()
	_sync_catalog_selection()
	_refresh_quote()


func _prepare_white_peace() -> void:
	_clear_terms()
	_refresh_quote()


func _change_cash(delta: int) -> void:
	_terms.ducats_loans = clampi(_terms.ducats_loans + delta, 0, 5)
	_refresh_quote()


func _suggest() -> void:
	_clear_terms()
	var quote := {}
	if _offer:
		for shares in range(1, 6):
			_terms.ducats_loans = shares
			quote = _ask_quote()
			if quote.get("accepted", false):
				break
		if not quote.get("accepted", false):
			_terms.ducats_loans = 0
			quote = {}
			for option: Dictionary in _info.provinces:
				_set_term(true, "provinces", option)
				quote = _ask_quote()
				if quote.get("accepted", false):
					break
	else:
		# 只采纳可由真实报价接受的金额与省份。
		var remaining := int(_info.get("acceptance_score_milli", _info.score_milli))
		var options: Array = _info.provinces.duplicate()
		options.sort_custom(func(a: Dictionary, b: Dictionary) -> bool: return a.cost_milli > b.cost_milli)
		for option: Dictionary in options:
			if option.cost_milli <= remaining:
				_set_term(true, "provinces", option)
				var trial := _ask_quote()
				if trial.get("accepted", false):
					quote = trial
					remaining -= int(option.cost_milli)
				else:
					_set_term(false, "provinces", option)
		for shares in range(1, 6):
			_terms.ducats_loans = shares
			var trial := _ask_quote()
			if not trial.get("accepted", false):
				_terms.ducats_loans = shares - 1
				break
			quote = trial
	if quote.is_empty():
		quote = _ask_quote()
	if not quote.get("accepted", false):
		_clear_terms()
		quote = {}
	_sync_catalog_selection()
	_refresh_quote(quote)


func _sync_catalog_selection() -> void:
	var kind: String = CATEGORIES[_category][3]
	if kind.is_empty():
		return
	var host := _view.get_control("peace_list").get_node("Items")
	for row: Control in host.get_children():
		var button := _view.get_control_in(row, "select") as Button
		button.set_pressed_no_signal(_is_selected(kind, button.get_meta("peace_term")))
		_row_frame(button)


func _ask_quote() -> Dictionary:
	return _backend.quote_peace_offer(_tag, _war_id, _offer, _terms)


func _refresh_quote(quote: Dictionary = {}) -> void:
	_quote = _ask_quote() if quote.is_empty() else quote
	var accepted: bool = _quote.get("accepted", false)
	var summary: Array[String] = []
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
	var money := str(_quote.get("ducats", "—"))
	if _terms.ducats_loans > 0:
		summary.append(_loc("PAY_CASH").replace("$WHO$", _info.payer_name).replace("$WHAT$", money).strip_edges())
	if summary.is_empty():
		summary.append(_loc("WHITE_PEACE"))
	if accepted:
		summary.append(_loc("PEACEOFFER_TRUCE").replace("$DATE$", str(_quote.until)))
	else:
		summary.append(str(_quote.reason))
	summary.append(_negotiation_tip(_info.target_name, _info.separate))
	_view.set_text("desc", "\n".join(summary))
	_view.set_text("cash", money)
	_view.set_text("offer_score", _percent(_quote.cost_milli) if _quote.has("cost_milli") else "—")
	_view.set_disabled("deccash", _terms.ducats_loans == 0)
	_view.set_disabled("inccash", _terms.ducats_loans == 5)
	var cash_help := _loc("PEACE_VIEW_GOLD_ADD_REMOVE")
	cash_help = cash_help.replace("$GOLD|+$", str(_info.loan_ducats)).replace("$WS|+1$", _percent(5000))
	for key: String in ["inccash", "deccash"]:
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control(key), cash_help, "")
	_view.set_disabled("send", not accepted)
	var tip := _loc("PEACE_WILL_PROBABLY_ACCEPT" if accepted else "PEACE_WILL_PROBABLY_NOT_ACCEPT")
	_view.set_tooltip("send", tip + "\n" + str(_quote.get("reason", "")))
	for key: String in ["terms_accepted", "terms_declined"]:
		_view.set_visible(key, accepted == (key == "terms_accepted"))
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


func _send() -> void:
	_refresh_quote()
	if not _quote.get("accepted", false):
		return
	confirmed_peace.emit(_tag, _terms.provinces, _terms.ducats_loans, _war_id,
		_offer, _terms.annul_alliances, _terms.return_cores)
	dismiss()


func _negotiation_tip(country: String, separate: bool) -> String:
	return _loc("NEGOTIATE_SEPARATE_PEACE_WITH" if separate else "NEGOTIATE_PEACE_WITH_WARLEADER").replace("$COUNTRY|Y$", country)


func _set_shield(slot: Control, tag: String, tip: String, art := "GFX_shield_thin") -> void:
	var icon := slot as TextureRect
	if art == "GFX_flag_small":
		icon.texture = _flags.get_banner(_directory, tag)
		icon.stretch_mode = TextureRect.STRETCH_SCALE
	else:
		icon.texture = _flags.get_flag(_directory, tag, "GFX_shield_small" if icon.size.x == 32 else art)
	if not tip.is_empty():
		GameSession.ui_tooltip_manager.set_text_tooltip(icon, tip, "")


func _assign_icon(slot: String, sprite: String) -> void:
	var icon := _view.get_control(slot) as TextureRect
	if not sprite.is_empty():
		var texture := GameSession.ui_font_cache.inline_icon(sprite)
		if texture != null:
			icon.texture = texture
	icon.mouse_filter = Control.MOUSE_FILTER_PASS


func _clear_list(key: String) -> VBoxContainer:
	var host := _view.get_control(key).get_node("Items") as VBoxContainer
	for row: Node in host.get_children():
		host.remove_child(row)
		row.queue_free()
	return host


static func _prepare_shield(spec: Dictionary) -> void:
	if not SHIELDS.has(spec.name):
		return
	var pixels: int = SHIELDS[spec.name]
	spec.kind = "icon"
	spec.style.sprite = ""
	spec.layout.mode.size = {"x": pixels, "y": 16 if pixels == 22 else pixels}


static func _set_origin(spec: Dictionary) -> void:
	spec.layout.mode.position = {"x": 0, "y": 0}
	spec.layout.mode.show_position = spec.layout.mode.position
	spec.layout.mode.hide_position = spec.layout.mode.position


static func _percent(milli: int, signed_value := false) -> String:
	var value := float(milli) / 1000.0
	var shown := "%.0f" % value if milli % 1000 == 0 else "%.1f" % value
	return ("+" if signed_value and milli > 0 else "") + shown + "%"


func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)
