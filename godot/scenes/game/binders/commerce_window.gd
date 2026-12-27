# SPDX-License-Identifier: GPL-3.0-only
extends Control

const Confirmation := preload("res://scenes/game/binders/celestial_order.gd")
const GUI := "interface/countrydiplomacyview.gui"
const PAIR := "investment_category_pair_item"
const CATEGORY := "investment_category_item"
const ITEM := "investment_item"
const POLICY := "policy_list_item"
const REBEL := "SupportRebelsDiplomacyDialogue_rebelentry"
const PANELS := {
	"FabricateClaim": ["ProvDialog", "list"],
	"ClaimState": ["ProvDialog", "list"],
	"StealMaps": ["ShareMapDialog", "regionlist"],
	"SupportRebels": ["SupportRebelsDiplomacyDialogue", "rebels"],
	"JustifyTradeConflict": ["ProvDialog", "list"],
	"Cancel": ["ProvDialog", "list"],
}
const TITLES := {
	"StartNetwork": "BUILDSPYNETWORKTITLE", "RecallNetwork": "AUG_RECALL_NETWORK",
	"StartCounterespionage": "COUNTERESPIONAGETITLE", "RecallCounterespionage": "AUG_RECALL_COUNTER",
	"FabricateClaim": "FABRICATECLAIMTITLE", "ClaimState": "AUG_CLAIM_STATE",
	"JustifyTradeConflict": "JUSTIFY_TRADE_CONFLICTTITLE", "StealMaps": "STEALMAPTITLE",
	"SupportRebels": "SUPPORTREBELSTITLE", "SowDiscontent": "SOWDISCONTENTTITLE",
	"SlanderMerchants": "SLANDERMERCHANTSTITLE", "SabotageRecruitment": "SABOTAGERECRUITMENTTITLE",
	"SabotageReputation": "SABOTAGETITLE", "AgitateForLiberty": "AGITATEFORLIBERTYTITLE",
	"InfiltrateAdministration": "INFILTRATETITLE", "CorruptOfficials": "CORRUPTOFFICIALSTITLE",
	"Cancel": "AUG_CANCEL_COVERT",
}
var _ui := UiRuntime.new()
var _confirm := Confirmation.new()
var _request := {}
var _directory := ""
var _frame := ""
var _list := ""
var _native := false
var _chosen := {}
var _actor := ""
var _pager: HBoxContainer
var _info: Label
var _current := {}

static func read(request: Dictionary) -> Dictionary:
	return GameSession.session.get_commerce_view(JSON.stringify(request))

static func title(id: Variant) -> String:
	if id is Dictionary:
		return GameText.label(str(id.get("Scripted", "")) + "_title")
	return GameText.label(str(TITLES.get(id, id)))

static func rivalry_caption(quote: Dictionary, tag: String) -> String:
	if quote.has("treaty"):
		var term: Variant = quote.treaty.term
		if term is Dictionary:
			return GameText.label("PEACE_END_RIVALRY") + " · " + str(term.End.tag)
		return GameText.label("PEACE_SHOW_STRENGTH" if term == "ShowStrength" else "PEACE_HUMILIATE")
	var action: Dictionary = quote.expected.action
	if action.has("Embargo"):
		return GameText.label("EMBARGOTITLE" if action.Embargo else "REVOKEEMBARGOTITLE")
	var old: Variant = action.Select.replace
	if old != null:
		return "%s → %s · %d DIP" % [str(old.tag), tag, int(quote.expected.dip)]
	return GameText.label("SELECT_RIVAL_TITLE")


static func overview(data: Dictionary) -> String:
	if data.is_empty():
		return ""
	var lines := PackedStringArray(["%s → %s   %.2f   %+.2f / %s   %.2f%%" % [data.target, data.host,
		float(data.balance_milli) / 1000.0, float(data.growth_micro) / 1000000.0, tr_static("AUG_MONTH"), float(data.monthly_discovery_ppm) / 10000.0],
		"%s +%.1f%%   AE −%.1f%%" % [tr_static("AUG_SPY_SIEGE"), float(data.siege_permille) / 10.0, float(data.ae_discount_permille) / 10.0]])
	for branch: String in data.technology:
		var study: Variant = data.technology[branch].get("study")
		if study is Array:
			lines.append("%s   %s −%.1f%%" % [branch.to_upper(), study[0], float(study[1]) / 10.0])
	for mission: Dictionary in data.missions:
		lines.append("%s   %s" % [mission.mission, mission.started_on])
	if data.get("blocked_until") != null:
		lines.append(tr_static("AUG_BLOCKED_UNTIL") + " " + str(data.blocked_until))
	return "\n".join(lines)

static func tr_static(key: String) -> String:
	return TranslationServer.translate(key)

func open_for(host: Control, directory: String, request: Dictionary) -> void:
	_directory = directory
	_request = request.duplicate(true)
	_actor = GameSession.get_player_country()
	host.add_child(self)
	z_index = 12
	mouse_filter = Control.MOUSE_FILTER_STOP
	size = Vector2(470, 460)
	add_child(_ui)
	_info = Label.new()
	_info.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_info.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_info)
	_pager = HBoxContainer.new()
	add_child(_pager)
	visibility_changed.connect(_on_visibility)
	GameSession.ui_refresh.register(self, [self], func(_c: Dictionary) -> bool: return true, _refresh)
	_refresh({})

func _on_visibility() -> void:
	if not is_visible_in_tree():
		_confirm.dismiss()
		queue_free()

func dismiss() -> void:
	_confirm.dismiss()
	hide()
	queue_free()

func _mount(data: Dictionary) -> void:
	var file := GUI
	var templates := []
	var keep := ["Background", "Title", "Description", "AgreeButton", "DeclineButton"]
	match _request.kind:
		"company_investments":
			file = "interface/trade_company_investments_view.gui"
			_frame = "trade_company_investment_view"
			_list = "investment_category_pair_list"
			templates = [PAIR, CATEGORY, ITEM]
			keep = ["background", "title", _list]
		"trading_policies":
			file = "interface/tradeinterface.gui"
			_frame = "TradeCompanyNodeInterface" if data.company_province != null else "TradeNodeInterface"
			_list = "policy_list"
			templates = [POLICY]
			keep = ["background", "closebutton", "tradecompany_region_label", "add_trade_to_company_button", _list]
			size = Vector2(700, 500)
		_:
			var pair: Array = PANELS.get(str(_request.get("action", "")), ["DefaultDiplomacyDialog", ""])
			_frame = pair[0]
			_list = pair[1]
			keep.append(_list)
			if _list in ["list", "regionlist"]:
				templates = ["diploactionentry"]
			if _list == "rebels":
				templates = [REBEL]
				keep.append_array(["rebel_money_label", "rebel_money_value", "rebel_supporteff_label", "rebel_supporteff_value"])
	_ui.repeated_templates = PackedStringArray(templates)
	if not _directory.is_empty():
		var loaded := GameSession.assets.load_ui_document(_directory, file)
		if loaded.ok and loaded.document.templates.has_all([_frame] + templates):
			var doc: Dictionary = loaded.document.duplicate()
			var panel: Dictionary = doc.templates[_frame].duplicate(true)
			panel.children = panel.children.filter(func(child: Dictionary) -> bool: return child.name in keep)
			doc.roots = [panel]
			doc.templates = doc.templates.duplicate()
			doc.templates[_frame] = panel
			doc.coordinate_space = "baseline_1080"
			_native = _ui.open_spec(doc, GameSession.ui_font_cache, _frame)
			if _native:
				_ui.show_window(_frame)
				_ui.focus.position = Vector2.ZERO
				_native = (_list.is_empty() or _ui.view.has_control(_list)) and (file != GUI or _ui.view.has_control("AgreeButton") and _ui.view.has_control("DeclineButton"))
	if not _native:
		_list = "options"
		_ui.open_spec(UiSpec.document("commerce", [UiSpec.panel("panel", {"gap": 6}, [
			UiSpec.text("Title"), UiSpec.text("Description"),
			UiSpec.list(_list, {"min_size": Vector2(450, 320)}),
			UiSpec.button("DeclineButton", {"text": tr("AUG_SCRIPT_CLOSE")})
		])], {"choice": UiSpec.button("select")}))
	var view := _ui.view
	if view.has_control("AgreeButton"):
		view.bind_button("AgreeButton", _accept)
	if view.has_control("DeclineButton"):
		view.bind_button("DeclineButton", dismiss)
	if view.has_control("closebutton"):
		view.bind_button("closebutton", dismiss)
	if _native and _request.kind == "company_investments":
		view.get_control(_list).size.y = 350
	if _native and _request.kind == "trading_policies":
		var slot := view.get_control(_list)
		slot.position = Vector2(88, 70)
		slot.size = Vector2(508, 365)
	if _request.kind != "company_investments":
		global_position = (get_viewport_rect().size - size) * 0.5
	_pager.position = Vector2(6, size.y - 40)
	_info.position = Vector2(20, 8)
	_info.size = Vector2(size.x - 60, 55)

func _refresh(_change: Dictionary) -> void:
	if not is_visible_in_tree():
		return
	if not GameSession.is_started() or _actor != GameSession.get_player_country():
		dismiss()
		return
	var reply: Dictionary = read(_request)
	if _directory.is_empty() and _request.kind == "espionage_overview":
		var rivalry: Dictionary = GameSession.session.get_rivalry(str(_request.target))
		for action: Dictionary in rivalry.get("actions", []):
			if reply.is_empty():
				reply = {"actions": [], "summary": {}}
			var caption: String = rivalry_caption(action.quote, str(_request.target))
			reply.actions.append(action.merged({"id": caption, "caption": caption, "available": true}))
	if reply == _current and not reply.is_empty():
		return
	_current = reply
	_confirm.dismiss()
	_chosen = {}
	_ui.visible = not reply.is_empty()
	_pager.visible = _ui.visible
	_info.text = ""
	if reply.is_empty():
		_info.text = tr("AUG_ORDER_UNAVAILABLE")
		return
	var data: Dictionary = reply.summary
	var rows: Array = reply.actions
	if _frame.is_empty():
		_mount(data)
	UiListController.retire_rows(_pager.get_children(), true)
	var label := ""
	var detail := ""
	match _request.kind:
		"company_investments":
			label = GameText.label(str(data.area)) if data.area != null else tr("AUG_NO_COMPANY")
			_areas(data)
		"trading_policies":
			label = GameText.label(str(data.node))
			if not data.merchant:
				detail = tr("AUG_POST_MERCHANT")
			elif data.slot is Dictionary and data.slot.cooldown_until != null:
				detail = tr("AUG_BLOCKED_UNTIL") + " " + str(data.slot.cooldown_until)
			if data.company_province != null:
				_company(int(data.company_province))
		_:
			label = title(_request.action) if _request.has("action") else GameText.label("DIPLOMACYACTION_CATEGORY_covert")
			detail = overview(data) if _request.kind == "espionage_overview" else str(_request.target)
			if _request.kind == "covert_targets":
				_pages(int(data.total))
	if _ui.view.has_control("Title"):
		_ui.view.set_text("Title", label)
	elif _ui.view.has_control("title"):
		_ui.view.set_text("title", label)
	else:
		_info.text = label + "   " + detail
	if _ui.view.has_control("Description"):
		_ui.view.set_text("Description", detail)
	if _native and _request.kind == "company_investments":
		_investments(rows)
		_page_button(tr("AUG_SCRIPT_CLOSE"), dismiss)
	elif not _list.is_empty():
		var template := POLICY if _list == "policy_list" else ("choice" if not _native else "diploactionentry")
		if _list == "rebels":
			template = REBEL
		for item: Dictionary in rows:
			item.key = str(item.id) + str(item.get("selection", ""))
		_ui.view.bind_keyed_list(_list, template, rows, "key", _choice)
	if _native and _request.kind in ["covert_targets", "covert_quote"]:
		_choose(rows[0] if rows.size() == 1 else {})

func _company(province: int) -> void:
	var page: Dictionary = GameSession.session.get_company_province(province)
	if _native and _ui.view.has_control("add_trade_to_company_button"):
		var button := _ui.view.get_control("add_trade_to_company_button") as BaseButton
		_admin.bind(self, button, page, ["add_trade_company_area"], _refresh.bind({}))
		_ui.view.set_text("tradecompany_region_label", GameText.label(str(page.get("region", ""))))
	else:
		for row: Dictionary in page.get("actions", []):
			if row.kind == "add_trade_company_area" and row.available:
				_page_button(tr("AUG_ADMIN_ADD_TRADE_COMPANY_AREA"), _confirm_admin.bind(row))

var _admin := preload("res://scenes/game/binders/administration_actions.gd").new()
func _confirm_admin(row: Dictionary) -> void:
	_confirm.confirm(self, row.kind, _admin.describe(row), _refresh.bind({}))

func _page_button(text: String, callback: Callable) -> void:
	var button := Button.new()
	button.text = text
	button.pressed.connect(callback)
	_pager.add_child(button)

func _areas(data: Dictionary) -> void:
	var menu := OptionButton.new()
	for area: String in data.areas:
		menu.add_item(GameText.label(area))
		if area == data.area:
			menu.select(menu.item_count - 1)
	menu.item_selected.connect(func(index: int) -> void:
		_request.area = data.areas[index]
		_refresh({}))
	_pager.add_child(menu)
	_pages(int(data.total))

func _pages(total: int) -> void:
	var offset := int(_request.get("offset", 0))
	if offset > 0:
		_page_button("◀", _turn.bind(offset - 32))
	if offset + 32 < total:
		_page_button("▶", _turn.bind(offset + 32))

func _turn(offset: int) -> void:
	_request.erase("area")
	_request.offset = offset
	_refresh({})

func _investments(rows: Array) -> void:
	var groups := {}
	for row: Dictionary in rows:
		var key: String = row.rule.category
		if not groups.has(key):
			groups[key] = {"id": key, "items": []}
		groups[key].items.append(row)
	var pairs := []
	for group: Dictionary in groups.values():
		group.items.sort_custom(func(a: Dictionary, b: Dictionary) -> bool: return float(a.rule.cost) < float(b.rule.cost))
		if pairs.is_empty() or pairs.back().items.size() == 2:
			pairs.append({"id": group.id, "items": []})
		pairs.back().items.append(group)
	_ui.view.bind_keyed_list(_list, PAIR, pairs, "id", _pair)

func _pair(row: Control, data: Dictionary, _fresh: bool) -> void:
	row.custom_minimum_size.y = 118
	_ui.view.bind_keyed_list("investment_category_list", CATEGORY, data.items, "id", _category, row)

func _category(row: Control, data: Dictionary, _fresh: bool) -> void:
	row.custom_minimum_size.x = 225
	_ui.view.set_text_in_any(row, ["title"], GameText.label(data.id))
	_ui.view.bind_keyed_list("investment_list", ITEM, data.items, "id", _choice, row)

func _benefits(rule: Dictionary) -> String:
	var lines := PackedStringArray()
	for scope: String in ["member", "area", "region", "owner"]:
		var amounts := PackedStringArray()
		for key: String in rule[scope]:
			var value: Dictionary = rule[scope][key]
			var number := "%+.1f%%" % (float(value.permille) / 10.0) if value.has("permille") else "%+.2f" % float(value.flat)
			amounts.append("%s %s" % [GameText.label(key), number])
		if not amounts.is_empty():
			lines.append(tr("AUG_INV_" + scope.to_upper()) + "   " + ", ".join(amounts))
	if int(rule.steering_permille) != 0:
		lines.append(tr("AUG_INV_STEERING") + "   %+.1f%%" % (float(rule.steering_permille) / 10.0))
	if not rule.exclusions.is_empty():
		lines.append(tr("AUG_INV_EXCLUSIVE"))
	return "\n".join(lines)

func _investment_art(button: Button, id: String, caption: String) -> void:
	var sprite := "GFX_investment_" + ("permanent_quarter" if id == "permanent_quarters" else id)
	var texture := GameSession.ui_font_cache.texture_for(sprite)
	button.text = caption.left(3) if texture == null else ""
	if texture == null:
		return
	for state in ["normal", "hover", "pressed", "disabled"]:
		var original := button.get_theme_stylebox(state) as StyleBoxTexture
		if original != null:
			var art := original.duplicate() as StyleBoxTexture
			art.texture = texture
			button.add_theme_stylebox_override(state, art)

func _selection_name(selection: Dictionary) -> String:
	if selection.has("Province"):
		return "%s   #%d" % [selection.Province.beneficiary, selection.Province.province]
	if selection.has("Area"):
		return "%s   %s" % [selection.Area.beneficiary, GameText.label(selection.Area.area)]
	for field in ["Region", "Node"]:
		if selection.has(field):
			return GameText.label(str(selection[field]))
	return "#" + str(selection.values().front())

func _choice(row: Control, item: Dictionary, fresh: bool) -> void:
	var view := _ui.view
	var button := row as Button
	if button == null:
		button = view.get_control_in(row, "button_diploaction" if _list in ["regionlist", "list"] else ("select" if _list == "rebels" else "button")) as Button
	if button == null:
		return
	var caption: String = str(item.caption) if item.has("caption") else title(item.id)
	var tip := caption
	if item.get("active", false) or item.get("built", false):
		caption = "✓ " + caption
	if item.has("rule"):
		var rule: Dictionary = item.rule
		var price := str(item.get("expected", {}).get("price", rule.cost))
		tip += "   " + price + " ¤"
		tip += "\n" + _benefits(rule)
		if _native:
			view.set_text_in_any(row, ["cost_text"], price)
			for icon in ["built_icon", "upgrade_arrow"]:
				var control := view.get_control_in(row, icon)
				if control != null:
					control.visible = item.built if icon == "built_icon" else rule.upgrades_to != null
			_investment_art(button, item.id, caption)
		else:
			button.text = caption + "   " + price + " ¤"
	else:
		if item.get("selection") is Dictionary:
			caption += "   " + _selection_name(item.selection)
			tip = caption
		button.text = caption
		if _list == "policy_list":
			row.custom_minimum_size = Vector2(460, 42)
			button.size = Vector2(450, 38)
		if _list == "rebels":
			view.set_text_in_any(row, ["name"], caption)
	if item.has("reason"):
		var reason := str(item.reason)
		var translations := {"trade company: InsufficientFunds": "AUG_INV_FUNDS", "trade company: UpgradeRequired": "AUG_INV_PREREQUISITE", "trade company: RegionLimit": "AUG_INV_EXCLUSIVE", "trade company: Unchanged": "AUG_INV_BUILT"}
		tip += "\n" + (tr(translations[reason]) if translations.has(reason) else reason)
	if item.get("expected", {}).has("quote"):
		var quote: Dictionary = item.expected.quote
		tip += "\n%.2f   %s ¤   %s" % [float(quote.network_milli) / 1000.0, quote.treasury, str(quote.expires_on)]
	button.disabled = not item.available and not (_request.kind == "espionage_overview" and int(item.get("count", 0)) > 1)
	GameSession.ui_tooltip_manager.set_text_tooltip(button, tip)
	row.set_meta("commerce", item.merged({"title": caption, "tip": tip}))
	if fresh:
		button.pressed.connect(func() -> void: _choose(row.get_meta("commerce")))

func _choose(item: Dictionary) -> void:
	if _request.kind == "espionage_overview" and not item.has("caption"):
		var next := {"kind": "covert_targets", "target": _request.target, "action": item.id}
		_request = next
		_refresh({})
		return
	_chosen = item
	if not _native or _request.kind not in ["covert_targets", "covert_quote"]:
		if item.has("order"):
			_confirm.confirm(self, item.kind, item, _refresh.bind({}))
		return
	var view := _ui.view
	view.set_disabled("AgreeButton", not item.has("order"))
	if item.is_empty():
		return
	var info := str(item.get("tip", item.get("reason", title(item.id))))
	if item.get("expected", {}).has("quote"):
		var quote: Dictionary = item.expected.quote
		info = "%.2f → %.2f   %s ¤   %s" % [float(item.expected.balance_milli) / 1000.0, float(item.expected.balance_milli - quote.network_milli) / 1000.0, quote.treasury, str(quote.expires_on)]
		if _list == "rebels":
			view.set_text("rebel_money_value", str(quote.treasury))
			view.set_text("rebel_supporteff_value", str(quote.count))
	view.set_text("Description", info)

func _accept() -> void:
	if not _chosen.has("order"):
		return
	var item := _chosen
	_chosen = {}
	_ui.view.set_disabled("AgreeButton", true)
	var result := await GameSession.dispatch_command(item.kind, item.order)
	if not is_inside_tree():
		return
	if result.ok:
		dismiss()
	else:
		_ui.view.set_text("Description", result.message)
