# SPDX-License-Identifier: GPL-3.0-only
extends Control

const Confirmation := preload("res://scenes/game/binders/celestial_order.gd")
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const GUI := "interface/countrydiplomacyview.gui"
const CLAIM_GUI := "interface/eu3dialog.gui"
const CLAIM_ROW := "fabricateclaim_province_entry"
const PAIR := "investment_category_pair_item"
const CATEGORY := "investment_category_item"
const ITEM := "investment_item"
const POLICY := "policy_list_item"
const POLICY_LIST := "policy_list"
const REBEL := "SupportRebelsDiplomacyDialogue_rebelentry"
const PANELS := {
	"FabricateClaim": ["FabricateClaimDialog", "provincelist"],
	"ClaimState": ["FabricateClaimOnStateDialog", "provincelist"],
	"StealMaps": ["ShareMapDialog", "regionlist"],
	"SupportRebels": ["SupportRebelsDiplomacyDialogue", "rebels"],
	"JustifyTradeConflict": ["ProvDialog", "list"],
	"Cancel": ["ProvDialog", "list"],
}
const TITLES := {
	"StartNetwork": "BUILDSPYNETWORKTITLE", "RecallNetwork": "CANCEL_BUILDSPYNETWORKTITLE",
	"StartCounterespionage": "COUNTERESPIONAGETITLE", "RecallCounterespionage": "CANCEL_COUNTERESPIONAGETITLE",
	"FabricateClaim": "FABRICATECLAIMTITLE", "ClaimState": "CLAIMSTATETITLE",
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
var _closing := false
var _pending := false
var _first_page_reply := true
var _selection: Variant
var _detail: Control
var _epoch: int
var _policy_art_layout: UiBuilder

static func read(request: Dictionary) -> Dictionary:
	return GameSession.session.get_commerce_view(JSON.stringify(request))

static func title(id: Variant) -> String:
	if id is Dictionary:
		return GameText.label(str(id.get("Scripted", "")) + "_title")
	var key := str(TITLES.get(id, id))
	var text := GameText.label(key)
	if text == key:
		match id:
			"RecallNetwork": return tr_static("AUG_RECALL_NETWORK")
			"RecallCounterespionage": return tr_static("AUG_RECALL_COUNTER")
			"ClaimState": return tr_static("AUG_CLAIM_STATE")
	return text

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
	_epoch = GameSession.session.get_ui_read_version().epoch
	host.add_child(self)
	z_index = 12
	mouse_filter = Control.MOUSE_FILTER_STOP
	add_child(_ui)
	_info = Label.new()
	_info.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_info.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_info)
	_pager = HBoxContainer.new()
	add_child(_pager)
	if _request.kind == "trading_policies":
		get_viewport().size_changed.connect(_fit_policy_window)
		AppSettings.gui_scale_changed.connect(_fit_policy_window)
	elif _is_covert() or _request.kind == "espionage_overview":
		set_as_top_level(true)
		get_viewport().size_changed.connect(_fit_dialog)
		AppSettings.gui_scale_changed.connect(_fit_dialog)
	visibility_changed.connect(_on_visibility)
	GameSession.ui_refresh.register(self, [self], func(_c: Dictionary) -> bool: return true, _refresh)
	_refresh({})

func _on_visibility() -> void:
	if not is_visible_in_tree():
		_confirm.dismiss()
		queue_free()

func dismiss() -> void:
	_confirm.dismiss()
	if _closing:
		return
	_closing = true
	if _uses_native_policies() or (_native and _is_covert()):
		UiRuntime.set_window_shown(_ui.focus, false, null, _finish_dismiss)
	else:
		_finish_dismiss()

func _finish_dismiss() -> void:
	hide()
	queue_free()

func _uses_native_policies() -> bool:
	return _native and _request.kind == "trading_policies"

func _is_covert() -> bool:
	return _request.kind in ["covert_targets", "covert_quote"]

func _fit_dialog() -> void:
	if _ui.view == null or _closing or not is_inside_tree():
		return
	var extent := get_viewport_rect().size
	_ui.set_layout_resolution(extent)
	if _native:
		# 原版确认按钮位于窗口声明框之外，按实际底图和按钮的并集居中。
		var bounds := Rect2(Vector2.ZERO, _ui.focus.size)
		for slot in ["Background", "AgreeButton", "DeclineButton"]:
			var control := _ui.view.get_control(slot)
			if control != null:
				var relative := _ui.focus.get_global_transform().affine_inverse() * control.get_global_transform()
				bounds = bounds.merge(relative * Rect2(Vector2.ZERO, control.size))
		size = bounds.size
		_ui.position = -bounds.position - _ui.focus.position
		var cancel := _ui.view.get_control("DeclineButton")
		var left := get_global_transform().affine_inverse() * cancel.get_global_rect().end
		_pager.position = left - Vector2(0, cancel.size.y)
	else:
		size = _ui.view.get_control("panel").get_combined_minimum_size()
		_pager.position = Vector2(0, size.y)
	var bounds_size := (size + Vector2(0, 0 if _native else _pager.get_combined_minimum_size().y)).max(Vector2.ONE)
	scale = Vector2.ONE * minf(AppSettings.gui_scale, minf(extent.x / bounds_size.x, extent.y / bounds_size.y))
	position = (extent - bounds_size * scale) * 0.5

func _policy_frame(data: Dictionary) -> String:
	return "TradeCompanyNodeInterface" if data.company_province != null else "TradeNodeInterface"

func _keep_branch(node: Dictionary, names: Array) -> bool:
	if node.name in names or str(node.source_type).to_lower() == "positiontype":
		return true
	node.children = node.children.filter(func(child: Dictionary) -> bool: return _keep_branch(child, names))
	return not node.children.is_empty()

func _covert_entry(source: Dictionary) -> Dictionary:
	var entry := source.duplicate(true)
	var slots := ["select", "name"] if _list == "rebels" else ["sell_prov_button", "info_text"]
	entry.children = entry.children.filter(func(child: Dictionary) -> bool: return _keep_branch(child, slots))
	return entry

func _fit_policy_window() -> void:
	if not _uses_native_policies():
		return
	var extent := get_viewport_rect().size
	var bounds := _ui.focus.size.max(Vector2.ONE)
	_policy_art_layout.layout_resolution = extent
	_ui.fit_window(extent, minf(AppSettings.gui_scale, minf(extent.x / bounds.x, extent.y / bounds.y)))

func _mount(data: Dictionary) -> void:
	var file := GUI
	var templates := []
	var keep := ["Background", "Title", "Description", "AgreeButton", "DeclineButton", "LeftShield", "RightShield"]
	var policies: bool = _request.kind == "trading_policies"
	_native = false
	match _request.kind:
		"company_investments":
			file = "interface/trade_company_investments_view.gui"
			_frame = "trade_company_investment_view"
			_list = "investment_category_pair_list"
			templates = [PAIR, CATEGORY, ITEM]
			keep = ["background", "title", _list]
		"trading_policies":
			file = "interface/tradeinterface.gui"
			_frame = _policy_frame(data)
			_list = POLICY_LIST
			templates = [POLICY]
			keep = ["background", "closebutton", "tradenode_label", "tradecompany_region_label", "add_trade_to_company_button", _list]
		_:
			var pair: Array = PANELS.get(str(_request.get("action", "")), ["DefaultDiplomacyDialog", ""])
			_frame = pair[0]
			_list = pair[1]
			keep.append(_list)
			if _list == "provincelist":
				file = CLAIM_GUI
				templates = [CLAIM_ROW]
				keep.append_array(["Header", "info_text"])
			if _list in ["list", "regionlist"]:
				templates = ["sell_province_entry"]
			if _list == "rebels":
				templates = [REBEL]
				keep.append_array(["rebel_money_label", "rebel_money_value"])
	_ui.repeated_templates = PackedStringArray(templates)
	_ui.responsive = policies or _is_covert()
	if not _directory.is_empty() and _request.kind != "espionage_overview":
		var loaded := GameSession.assets.load_ui_document(_directory, file)
		if loaded.ok and loaded.document.templates.has_all([_frame] + templates):
			var doc: Dictionary = loaded.document.duplicate()
			var panel: Dictionary = doc.templates[_frame].duplicate(true)
			panel.children = panel.children.filter(func(child: Dictionary) -> bool:
				return _keep_branch(child, keep) if policies or _is_covert() else child.name in keep)
			doc.roots = UiBuilder.direct_markers(doc.roots).values() + [panel]
			doc.templates = doc.templates.duplicate()
			doc.templates[_frame] = panel
			if _is_covert() and not templates.is_empty():
				doc.templates[templates[0]] = _covert_entry(doc.templates[templates[0]])
			doc.coordinate_space = "baseline_1080"
			GameSession.ui_font_cache.use_directory(_directory)
			_native = _ui.open_spec(doc, GameSession.ui_font_cache, _frame)
			if _native:
				_ui.show_window(_frame)
				if not policies and not _is_covert():
					_ui.focus.position = Vector2.ZERO
				_native = _list.is_empty() or _ui.view.has_control(_list)
				if _is_covert():
					var background := _ui.view.get_control("Background") as TextureRect
					_native = _native and background != null and background.texture != null \
						and _ui.view.get_control("AgreeButton") is Button and _ui.view.get_control("DeclineButton") is Button \
						and _ui.view.has_control("info_text" if _list == "provincelist" else "Description")
	if not _native:
		_ui.responsive = false
		_list = "options"
		var buttons := [UiSpec.button("DeclineButton", {"text": tr("AUG_SCRIPT_CLOSE")})]
		if _is_covert() or _request.kind == "espionage_overview":
			buttons.append(UiSpec.button("AgreeButton", {"text": GameText.label("OK")}))
		_ui.open_spec(UiSpec.document("commerce", [UiSpec.panel("panel", {"gap": 6}, [
			UiSpec.text("Title"), UiSpec.text("Description"),
			UiSpec.list(_list, {"min_size": Vector2(450, 320)}),
			UiSpec.row("buttons", {"gap": 6}, buttons)
		])], {"choice": UiSpec.button("select")}))
	var view := _ui.view
	_detail = view.get_control("info_text" if _list == "provincelist" else "Description")
	if view.has_control("AgreeButton"):
		view.bind_button("AgreeButton", _accept)
		view.set_disabled("AgreeButton", true)
	if view.has_control("DeclineButton"):
		view.bind_button("DeclineButton", dismiss)
	if view.has_control("closebutton"):
		view.bind_button("closebutton", dismiss)
	if _is_covert() or _request.kind == "espionage_overview":
		if _native:
			var flags := UiFlagCache.new(GameSession.assets)
			for slot in ["LeftShield", "RightShield"]:
				var icon := view.get_control(slot) as TextureRect
				if icon != null:
					var tag: String = _actor if slot == "LeftShield" else _request.target
					icon.texture = flags.get_flag(_directory, tag, str(icon.get_meta("eu4_sprite", "")))
					Layout.fit_intrinsic_art(icon, icon.texture)
					GameSession.ui_tooltip_manager.set_text_tooltip(icon, GameText.label(tag))
			_fit_dialog()
			_ui.focus.hide()
			UiRuntime.set_window_shown(_ui.focus, true)
		return
	size = Vector2(470, 460)
	if _native and _request.kind == "company_investments":
		view.get_control(_list).size.y = 350
	if policies:
		_ui.set_as_top_level(_native)
		mouse_filter = Control.MOUSE_FILTER_IGNORE if _native else Control.MOUSE_FILTER_STOP
		if _native:
			var background := view.get_control("background")
			if background != null:
				background.mouse_filter = Control.MOUSE_FILTER_STOP
			var close := view.get_control("closebutton") as Button if view.has_control("closebutton") else null
			if close != null:
				var key := OS.find_keycode_from_string(str(close.get_meta("eu4_shortcut", "")))
				if key != KEY_NONE:
					var event := InputEventKey.new()
					event.keycode = key
					close.shortcut = Shortcut.new()
					close.shortcut.events = [event]
			_policy_art_layout = UiBuilder.new()
			_policy_art_layout.baseline_layout = true
			_policy_art_layout.responsive_layout = true
			_policy_art_layout.assets = _ui.font_cache
			_fit_policy_window()
			_ui.focus.hide()
			UiRuntime.set_window_shown(_ui.focus, true)
			return
	if _request.kind != "company_investments":
		global_position = (get_viewport_rect().size - size) * 0.5
	_pager.position = Vector2(6, size.y - 40)
	_info.position = Vector2(20, 8)
	_info.size = Vector2(size.x - 60, 55)

func _refresh(_change: Dictionary) -> void:
	if _closing or not is_visible_in_tree():
		return
	if not GameSession.is_started() or _actor != GameSession.get_player_country() or GameSession.session.get_ui_read_version().epoch != _epoch:
		dismiss()
		return
	_render(read(_request))

func _render(reply: Dictionary) -> void:
	if _directory.is_empty() and _request.kind == "espionage_overview":
		var rivalry: Dictionary = GameSession.session.get_rivalry(str(_request.target))
		for action: Dictionary in rivalry.get("actions", []):
			if reply.is_empty():
				reply = {"actions": [], "summary": {}}
			var caption: String = rivalry_caption(action.quote, str(_request.target))
			reply.actions.append(action.merged({"id": caption, "caption": caption, "available": true}))
	if reply == _current and not _frame.is_empty() and not _first_page_reply:
		return
	_current = reply
	_confirm.dismiss()
	var dialog: bool = _is_covert() or _request.kind == "espionage_overview"
	_ui.visible = dialog or not reply.is_empty()
	_pager.show()
	_info.text = ""
	UiListController.retire_rows(_pager.get_children(), true)
	if not _ui.visible:
		_info.show()
		_info.text = tr("AUG_ORDER_UNAVAILABLE")
		_page_button(tr("AUG_SCRIPT_CLOSE"), dismiss)
		return
	var data: Dictionary = reply.get("summary", {})
	var rows: Array = reply.get("actions", [])
	if _frame.is_empty() or (_request.kind == "trading_policies" and _frame != _policy_frame(data)):
		_mount(data)
	_pager.visible = not _uses_native_policies()
	_info.visible = not dialog and not _uses_native_policies()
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
			detail = overview(data) if not _is_covert() else GameText.label(_request.target)
			if reply.is_empty():
				detail = tr("AUG_ORDER_UNAVAILABLE")
			_ui.view.set_visible("AgreeButton", _is_covert())
			if _request.kind == "covert_targets":
				_pages(int(data.get("total", 0)))
	if _ui.view.has_control("Header"):
		_ui.view.set_text("Header", label)
	elif _ui.view.has_control("Title"):
		_ui.view.set_text("Title", label)
	elif _ui.view.has_control("title"):
		_ui.view.set_text("title", label)
	elif _uses_native_policies():
		if _ui.view.has_control("tradenode_label"):
			_ui.view.set_text("tradenode_label", label)
			GameSession.ui_tooltip_manager.set_text_tooltip(_ui.view.get_control("tradenode_label"), detail)
	else:
		_info.text = label + "   " + detail
	if _detail != null:
		_ui.view.set_control_text(_detail, detail)
	if _is_covert():
		_chosen = {}
		for item: Dictionary in rows:
			if (_first_page_reply and rows.size() == 1) or item.selection == _selection:
				_chosen = item
				break
		if not reply.is_empty():
			_selection = _chosen.get("selection")
		_show_quote()
	if not reply.is_empty():
		_first_page_reply = false
	if _native and _request.kind == "company_investments":
		_investments(rows)
		_page_button(tr("AUG_SCRIPT_CLOSE"), dismiss)
	elif not _list.is_empty():
		var template := "choice" if not _native else _ui.repeated_templates[0]
		var keyed := []
		for item: Dictionary in rows:
			keyed.append(item.merged({"key": JSON.stringify([item.id, item.get("selection")])}))
		_ui.view.bind_keyed_list(_list, template, keyed, "key", _choice)
	if dialog and not _native:
		_fit_dialog.call_deferred()

func _company(province: int) -> void:
	var page: Dictionary = GameSession.session.get_company_province(province)
	if _native:
		if _ui.view.has_control("add_trade_to_company_button"):
			var button := _ui.view.get_control("add_trade_to_company_button") as BaseButton
			_admin.bind(self, button, page, ["add_trade_company_area"], _refresh.bind({}))
		if _ui.view.has_control("tradecompany_region_label"):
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
	if _pending:
		return
	_request.erase("area")
	_request.offset = offset
	_chosen = {}
	_selection = null
	_first_page_reply = true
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
		var key := "PROV%d" % selection.Province.province
		var province := GameText.label(key)
		return "%s   %s" % [selection.Province.beneficiary, province if province != key else "#%d" % selection.Province.province]
	if selection.has("Area"):
		return "%s   %s" % [selection.Area.beneficiary, GameText.label(selection.Area.area)]
	if selection.has("Faction"):
		return "%s #%d" % [GameText.label("REBEL_FACTION"), selection.Faction]
	for field in ["Region", "Node"]:
		if selection.has(field):
			return GameText.label(str(selection[field]))
	return "#" + str(selection.values().front())

func _policy_art(button: Button, item: Dictionary, caption: String) -> void:
	var cache := _ui.font_cache
	var sprite := str(item.get("button_gfx") if item.get("button_gfx") != null else "")
	var texture := cache.texture_for(sprite)
	if texture == null:
		var source: Dictionary = button.get_meta("ui_layout_data", {})
		sprite = str(source.get("style", {}).get("sprite", ""))
		texture = cache.texture_for(sprite)
	if texture == null:
		button.text = caption
		return
	var info := cache.sprite_info(sprite)
	var frames := maxi(1, int(info.frames)) if info.get("frames") != null else 1
	var frame := 2 if item.get("active", false) else 1
	var art := cache.atlas_frame(texture, frames, mini(frame, frames) - 1)
	var extent: Vector2 = info.get("size") if info.get("size") is Vector2 else art.get_size()
	var declared: Vector2 = button.get_meta("eu4_box", Vector2.ZERO)
	button.text = ""
	button.set_meta("eu4_sprite_sheet", texture)
	button.set_meta("eu4_sprite_frames", frames)
	button.set_meta("eu4_art_size", extent)
	button.custom_minimum_size = Vector2(0.0 if declared.x > 0.0 else extent.x, 0.0 if declared.y > 0.0 else extent.y)
	_ui.view.set_control_frame(button, frame)
	_policy_art_layout.apply_responsive_rules(button)

func _choice(row: Control, item: Dictionary, _fresh: bool) -> void:
	var view := _ui.view
	var button := row as Button
	if button == null:
		var slot := "select" if _list == "rebels" else "sell_prov_button"
		button = view.get_control_in(row, slot if _is_covert() else "button") as Button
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
			var target := _selection_name(item.selection)
			tip += "   " + target
			if _is_covert():
				caption = target
		if _is_covert() and _native:
			var field := "name" if _list == "rebels" else "info_text"
			view.set_text_in_any(row, [field], caption)
			var extent: Vector2 = row.get_meta("eu4_box", row.size)
			row.custom_minimum_size.y = extent.y
			button.toggle_mode = true
			button.set_meta("selection", item.selection)
			_mark_choice(button)
		elif _uses_native_policies():
			# BoxContainer takes only minimum size on its flow axis; copy the live row extent before sorting.
			var host := row.get_parent() as BoxContainer
			if host != null:
				var minimum := row.custom_minimum_size
				var axis := Vector2.AXIS_Y if host.vertical else Vector2.AXIS_X
				minimum[axis] = row.get_meta("eu4_box", row.size)[axis]
				row.custom_minimum_size = minimum
			_policy_art(button, item, caption)
		else:
			button.text = caption
	if item.has("reason"):
		var reason := str(item.reason)
		var translations := {"trade company: InsufficientFunds": "AUG_INV_FUNDS", "trade company: UpgradeRequired": "AUG_INV_PREREQUISITE", "trade company: RegionLimit": "AUG_INV_EXCLUSIVE", "trade company: Unchanged": "AUG_INV_BUILT"}
		tip += "\n" + (tr(translations[reason]) if translations.has(reason) else reason)
	if item.get("expected", {}).has("quote"):
		tip += "\n" + _quote_text(item.expected)
	button.disabled = not item.available and not (_request.kind == "espionage_overview" and int(item.get("count", 0)) > 1)
	GameSession.ui_tooltip_manager.set_text_tooltip(button, tip)
	row.set_meta("commerce", item.merged({"title": caption, "tip": tip}))
	var pick := _pick.bind(row)
	if not button.pressed.is_connected(pick):
		button.pressed.connect(pick)

func _pick(row: Control) -> void:
	_choose(row.get_meta("commerce"))

func _mark_choice(button: Button) -> void:
	var checked: bool = button.get_meta("selection") == _chosen.get("selection")
	button.set_pressed_no_signal(checked)
	if button.has_meta("eu4_sprite_sheet"):
		_ui.view.set_control_frame(button, 2 if checked else 1)

func _quote_text(expected: Dictionary) -> String:
	var quote: Dictionary = expected.quote
	var text := "%s   %.2f → %.2f" % [GameText.label("AGGRESSIVE_EXPANSION_SPY_NETWORK"),
		float(expected.balance_milli) / 1000.0, float(expected.balance_milli - quote.network_milli) / 1000.0]
	if float(quote.treasury) != 0.0:
		text += "   %s ¤" % quote.treasury
	if int(quote.count) > 1:
		text += "   ×%d" % quote.count
	if quote.expires_on != null:
		var until := GameText.label("LASTS_UNTIL_DATE")
		text += "\n" + (until.replace("$DATE|Y$", str(quote.expires_on)) if "$DATE|Y$" in until else str(quote.expires_on))
	return text

func _choose(item: Dictionary) -> void:
	if _request.kind == "espionage_overview" and not item.has("caption"):
		var next := {"kind": "covert_targets", "target": _request.target, "action": item.id}
		_request = next
		_first_page_reply = true
		_refresh({})
		return
	if not _is_covert():
		if item.has("order"):
			_confirm.confirm(self, item.kind, item, _refresh.bind({}))
		return
	if not _pending:
		for current: Dictionary in _current.get("actions", []):
			if current.selection == item.selection:
				_selection = current.selection
				_chosen = current
				_show_quote()
				break
	if _native and not _list.is_empty():
		for button: Button in _ui.view.get_control(_list).find_children("*", "Button", true, false):
			if button.has_meta("selection"):
				_mark_choice(button)

func _show_quote(message := "") -> void:
	var view := _ui.view
	view.set_disabled("AgreeButton", _pending or not _chosen.get("available", false) or not _chosen.get("order") is Dictionary)
	if _list == "rebels" and view.has_control("rebel_money_value"):
		var amount: Variant = _chosen.get("expected", {}).get("quote", {}).get("treasury")
		view.set_text("rebel_money_value", "—" if amount == null else "%s ¤" % amount)
	if _chosen.is_empty():
		if not message.is_empty():
			view.set_control_text(_detail, message)
		return
	var info := GameText.label(_request.target)
	if _chosen.selection is Dictionary:
		info += "   " + _selection_name(_chosen.selection)
	if _chosen.get("expected", {}).has("quote"):
		info += "\n" + _quote_text(_chosen.expected)
	elif _chosen.has("reason"):
		info += "\n" + str(_chosen.reason)
	if not message.is_empty():
		info += "\n" + message
	view.set_control_text(_detail, info)

func _accept() -> void:
	if _pending or _closing or not is_visible_in_tree() or not _chosen.get("order") is Dictionary:
		return
	var item := _chosen
	_refresh({})
	if _closing or not _chosen.get("available", false) or _chosen.get("order") != item.order:
		return
	_pending = true
	_ui.view.set_disabled("AgreeButton", true)
	var result := await GameSession.dispatch_command(item.kind, item.order)
	_pending = false
	if not is_inside_tree() or _closing:
		return
	if result.ok:
		dismiss()
	else:
		_refresh({})
		if not _closing:
			_show_quote(str(result.message))
