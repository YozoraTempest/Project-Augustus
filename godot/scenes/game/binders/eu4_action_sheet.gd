# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal closed
signal reply_failed(message: String)

const GUI := "interface/countrydiplomacyview.gui"
const CLAIM_GUI := "interface/eu3dialog.gui"
const CLAIM_ROW := "fabricateclaim_province_entry"
const DEFAULT_FRAME := "DefaultDiplomacyDialog"
const COALITION_FRAME := "FormCoalitionDialog"
const DOCK_REFERENCE := "CallAllyDialog"
const CLAIM_DOCK_REFERENCE := "FabricateClaimOnStateDialog"
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const TRIBUTARY := ["offer_tributary", "ask_for_tributary", "break_tributary", "respond_tributary"]
const DESCRIPTION := {
	"royal_marriage": "RMDESCR", "break_marriage": "BREAKRMDESCR", "claim_throne": "CLAIMDESC",
	"offer_alliance": "ALLIANCENEWDESC", "break_alliance": "BREAKALLIANCENEWDESC",
	"send_improve_relations": "IMPROVERELATIONDESC_NEW", "recall_diplomat": "CANCEL_IMPROVERELATIONDESC_NEW",
	"request_military_access": "MILACCNEWDESC", "cancel_military_access": "CANCELMILACCNEWDESC",
	"join_coalition": "JOIN_COALITION_AGAINST", "leave_coalition": "LEAVE_COALITION_REQ_DESC",
	"send_insult": "INSULTNEWDESC", "send_scornful_insult": "SCORNFULINSULTDESC",
	"fabricate_claim": "FABRICATECLAIMDESC",
}
const CHANCE_CONTROLS := ["diplo_chance_reasons", "diplo_chance_frame", "diplo_chance_threshold", "chance_string_bg", "chance_string"]

var runtime: UiRuntime
var view: UiView
var _directory := ""
var _action := ""
var _target := ""
var _player := ""
var _frame := ""
var _offer: Dictionary = {}
var _shown_args: Dictionary = {}
var _version: Dictionary = {}
var _claims: Array = []
var _selected := 0
var _pending := false
var _sent := false
var _scornful := false
var _positive: TextureRect
var _negative: TextureRect
var _reason_box: Control
var _threshold_origin := 0.0
var _flags: UiFlagCache
var _slot: Control
var host_header: Control


func _ready() -> void:
	GameSession.ui_refresh.register(self, [self], _matches_tributary, _on_commit)
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	hide()


## 打开一项外交确认；省份列表仅供显式选择，外交指令在确认后发送。
func open_for(directory: String, action: String, target: String, title: String, claims: Array, offer: Dictionary = {}) -> void:
	if _pending or not GameSession.is_started():
		return
	_directory = directory
	_action = action
	_offer = offer.duplicate()
	_shown_args.clear()
	_version = GameSession.session.get_ui_read_version()
	_target = target
	_player = GameSession.get_player_country()
	_claims = claims.duplicate(true)
	_selected = 0
	_sent = false
	_scornful = false
	match action:
		"fabricate_claim": _frame = "FabricateClaimDialog"
		"send_insult": _frame = "SendInsultDiplomacyDialog"
		"join_coalition": _frame = COALITION_FRAME
		_: _frame = DEFAULT_FRAME
	if not _mount():
		if _frame != COALITION_FRAME:
			dismiss()
			return
		_frame = DEFAULT_FRAME
		if not _mount():
			dismiss()
			return
	if action not in TRIBUTARY:
		view.set_text("Header" if action == "fabricate_claim" else "Title", _loc(title))
	_flags = UiFlagCache.new(GameSession.assets)
	_shield("LeftShield", _player)
	_shield("RightShield", _target)
	view.bind_button("AgreeButton", _confirm)
	if action == "respond_tributary":
		view.set_button_text("AgreeButton", offer.accept)
		view.set_button_text("DeclineButton", offer.decline)
		view.bind_button("DeclineButton", _confirm.bind(false))
	else:
		view.bind_button("DeclineButton", dismiss)
	if action == "fabricate_claim":
		_draw_claims()
	elif action == "send_insult":
		var toggle := view.get_control("scornful") as Button
		toggle.toggle_mode = true
		toggle.toggled.connect(_toggle_scornful)
		var assets := GameSession.assets
		view.set_text("scornful_effect_text", tr("AUG_SCORNFUL_INSULT_EFFECT").format({
			"insult": _loc("SCORNFUL"), "opinion": _loc("OPINION"), "opinion_change": assets.colorize_text("-100", "negative"),
			"prestige": _loc("prestige"), "prestige_change": assets.colorize_text("-5", "negative")}))
	show()
	_refresh_quote()


func _matches_tributary(_change: Dictionary) -> bool:
	return _action in TRIBUTARY


func _on_commit(_change: Dictionary) -> void:
	if not visible or _action not in TRIBUTARY:
		return
	if not GameSession.is_started() or GameSession.get_player_country() != _player:
		dismiss()
		return
	var version := GameSession.session.get_ui_read_version()
	if version.epoch != _version.epoch:
		dismiss()
	elif not _pending and not _sent:
		_version = version
		_refresh_quote()


func _mount() -> bool:
	var loaded := GameSession.assets.load_ui_document(_directory, CLAIM_GUI if _action == "fabricate_claim" else GUI)
	if not loaded.ok or not loaded.document.templates.has(_frame):
		return false
	var doc: Dictionary = loaded.document.duplicate()
	var root: Dictionary = doc.templates[_frame].duplicate(true)
	var keep := ["Background", "Title", "Header", "Description", "info_text", "provincelist", "LeftShield", "RightShield", "AgreeButton", "DeclineButton", "scornful", "scornful_button_text", "scornful_effect_text"]
	keep.append_array(CHANCE_CONTROLS)
	root.children = root.children.filter(func(row: Dictionary) -> bool: return row.name in keep)
	var reasons: Dictionary
	for row: Dictionary in root.children:
		if row.name == "scornful":
			row.kind = "check_box"
		elif row.name == "diplo_chance_reasons":
			row.kind = "container"
			reasons = GameSession.assets.resolve_eu4_sprite(row.style.sprite)
			if row.layout.mode.size == null and reasons.has("size"):
				var extent: Vector2 = reasons.size
				row.layout.mode.size = {"x": extent.x, "y": extent.y}
		elif row.name == "AgreeButton" and _action != "fabricate_claim" and _frame != COALITION_FRAME:
			row.style.text = "CONFIRM"
		elif row.kind == "text" and row.name != "scornful_button_text":
			row.style.text = ""
	doc.roots = [root]
	doc.templates = {}
	if _action == "fabricate_claim":
		var row: Dictionary = loaded.document.templates[CLAIM_ROW].duplicate(true)
		row.children = row.children.filter(func(item: Dictionary) -> bool: return item.name in ["sell_prov_button", "info_text"])
		for item: Dictionary in row.children:
			if item.name == "sell_prov_button":
				item.kind = "check_box"
		doc.templates[CLAIM_ROW] = row
	doc.coordinate_space = "baseline_1080"
	if runtime == null:
		runtime = UiRuntime.new()
		add_child(runtime)
		get_viewport().size_changed.connect(_layout_sheet)
	GameSession.ui_font_cache.use_directory(_directory)
	runtime.open_spec(doc, GameSession.ui_font_cache)
	view = runtime.view
	var background := view.get_control("Background") as TextureRect
	if background == null or background.texture == null:
		return false
	if _frame == COALITION_FRAME and not ["Title", "Description", "LeftShield", "RightShield",
			"AgreeButton", "DeclineButton"].all(func(name: String) -> bool: return view.has_control(name)):
		return false
	runtime.set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT)
	background.set_script(Layout.ArtHit)
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	if host_header != null:
		if _slot == null:
			_slot = Control.new()
			_slot.mouse_filter = MOUSE_FILTER_IGNORE
		var reference_name := CLAIM_DOCK_REFERENCE if _action == "fabricate_claim" else DOCK_REFERENCE
		var reference: Dictionary = loaded.document.templates.get(reference_name, {})
		var art_origin := Layout.shown(Layout.child(reference if not reference.is_empty() else root, "Background"))
		Layout.dock_sheet(_slot, host_header, reference, art_origin, true)
		runtime.place_template(view.get_control(_frame), _slot, runtime)
	for button: BaseButton in runtime.find_children("*", "BaseButton", true, false):
		button.focus_mode = Control.FOCUS_NONE
	_reason_box = view.get_control("diplo_chance_reasons")
	if _reason_box != null:
		_positive = _bar(_reason_box, str(reasons.get("absolute_path_1", "")))
		_negative = _bar(_reason_box, str(reasons.get("absolute_path_2", "")))
		_threshold_origin = view.get_control("diplo_chance_threshold").position.x
	_layout_sheet()
	return true


func _layout_sheet() -> void:
	if view == null:
		return
	var threshold := view.get_control("diplo_chance_threshold")
	if threshold != null:
		threshold.position.x = _threshold_origin
	runtime.set_layout_resolution(get_viewport_rect().size)
	var artwork := view.get_control("Background")
	size = get_global_transform().affine_inverse() * (artwork.get_global_transform() * artwork.size)
	if threshold != null:
		_threshold_origin = threshold.position.x
		if visible:
			_show_acceptance(_quote())


func _shield(slot: String, tag: String) -> void:
	var icon := view.get_control(slot) as TextureRect
	icon.texture = _flags.get_flag(_directory, tag, str(icon.get_meta("eu4_sprite", "")))
	Layout.fit_intrinsic_art(icon, icon.texture)
	GameSession.ui_tooltip_manager.set_text_tooltip(icon, _loc(tag), "")


func _bar(host: Control, path: String) -> TextureRect:
	var icon := TextureRect.new()
	icon.texture = GameSession.ui_font_cache.texture_from_path(path)
	icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	icon.stretch_mode = TextureRect.STRETCH_SCALE
	icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
	host.add_child(icon)
	return icon


func _draw_claims() -> void:
	var host := UiListController.replace_contents(view.get_control("provincelist").get_node("Items"))
	for claim: Dictionary in _claims:
		var row := runtime.instance_template(CLAIM_ROW, host)
		row.custom_minimum_size.y = row.size.y
		var button := view.get_control_in(row, "sell_prov_button") as Button
		button.toggle_mode = true
		button.focus_mode = Control.FOCUS_NONE
		button.tooltip_text = str(claim.name)
		button.pressed.connect(_select_claim.bind(int(claim.id)))
		var label := view.get_control_in(row, "info_text") as RichTextLabel
		UiRichText.set_source(label, str(claim.name), GameSession.ui_font_cache)
		row.set_meta("province_id", int(claim.id))
	_update_claim_selection()


func _select_claim(id: int) -> void:
	_selected = id
	_update_claim_selection()
	_refresh_quote()


func _update_claim_selection() -> void:
	for row: Control in view.get_control("provincelist").get_node("Items").get_children():
		var button := view.get_control_in(row, "sell_prov_button") as Button
		var chosen: bool = row.get_meta("province_id") == _selected
		button.set_pressed_no_signal(chosen)
		_set_check_art(button, chosen)


func _toggle_scornful(checked: bool) -> void:
	_scornful = checked
	_set_check_art(view.get_control("scornful") as Button, checked)
	_refresh_quote()


func _set_check_art(button: Button, checked: bool) -> void:
	var sheet: Texture2D = button.get_meta("eu4_sprite_sheet")
	if sheet != null:
		var frames: int = button.get_meta("eu4_sprite_frames")
		var style := GameSession.ui_font_cache.frame_style(sheet, frames, 1 if checked else 0)
		for state: String in ["normal", "hover", "pressed", "disabled", "focus", "hover_pressed"]:
			button.add_theme_stylebox_override(state, style)


func _command() -> String:
	return "send_scornful_insult" if _scornful else _action


func _quote() -> Dictionary:
	if _player != GameSession.get_player_country() or not GameSession.is_started():
		return {}
	if _action == "respond_tributary":
		var inbox := GameSession.session.get_tributary_inbox()
		if inbox.get("loading", false):
			return {"loading": true}
		for item: Dictionary in inbox.get("offers", []):
			if item == _offer and item.actor == _target and item.target == _player:
				return {"allowed": true, "title": item.title, "description": item.detail,
					"args": {"target": item.actor, "offer_id": item.offer_id, "epoch": item.epoch}}
		return {}
	if _action in TRIBUTARY:
		var actions := GameSession.session.get_tributary_actions(_target)
		return {"loading": true} if actions.get("loading", false) else actions.get(_action, {})
	if _action in ["fabricate_claim", "join_coalition", "leave_coalition"]:
		var data := GameSession.backend.get_country_diplomacy(_target)
		return {"allowed": bool(data.get("can_" + _action, false)), "accepted": true,
			"claim_targets": data.get("claim_targets", []), "has_coalition": data.get("has_coalition", false),
			"error_code": data.get(_action + "_code", ""),
			"script_requirements": data.get(_action + "_script_requirements", "")}
	return GameSession.backend.get_diplomatic_quote(_command(), _target)


func _refresh_quote() -> Dictionary:
	var quote := _quote()
	if _action in TRIBUTARY:
		if quote.is_empty() or not GameSession.is_started() or GameSession.session.get_ui_read_version().epoch != _version.epoch:
			dismiss()
			return {}
		if quote.get("loading", false):
			_shown_args.clear()
			view.set_disabled("AgreeButton", true)
			if _action == "respond_tributary":
				view.set_disabled("DeclineButton", true)
			return {}
		_shown_args = quote.args.duplicate()
		view.set_text("Title", quote.title)
		if _action == "respond_tributary":
			view.set_disabled("DeclineButton", not _can_send(quote))
	if _action == "fabricate_claim":
		var now: Array = quote.get("claim_targets", [])
		if now != _claims:
			_claims = now
			if not _claim_available():
				_selected = 0
			_draw_claims()
		view.set_text("info_text", _description(quote))
	else:
		if _action == "join_coalition":
			view.set_text("Title", _loc("JOIN_COALITIONTITLE" if quote.get("has_coalition", false) else "FORMCOALITIONTITLE"))
		view.set_text("Description", _description(quote))
		_show_acceptance(quote)
	var agree := view.get_control("AgreeButton") as Button
	agree.disabled = not _can_send(quote)
	agree.self_modulate = Color(0.65, 0.65, 0.65) if agree.disabled else Color.WHITE
	view.set_tooltip("AgreeButton", _reason_text(quote) if quote.get("needs_acceptance", false) else "")
	return quote


func _claim_available() -> bool:
	return _selected > 0 and _claims.any(func(claim: Dictionary) -> bool: return int(claim.id) == _selected)


func _can_send(quote: Dictionary) -> bool:
	return not _pending and not _sent and quote.get("allowed", false) and (_action != "fabricate_claim" or _claim_available())


func _show_acceptance(quote: Dictionary) -> void:
	var needs: bool = quote.get("needs_acceptance", false)
	for slot: String in CHANCE_CONTROLS:
		if view.has_control(slot):
			view.set_visible(slot, needs)
	if not needs:
		return
	var positive := int(quote.get("positive", 0))
	var negative := absi(int(quote.get("negative", 0)))
	var width := _reason_box.size.x
	var percent := floori(100.0 * float(positive) / float(maxi(positive + negative, 1)))
	var split := width * percent / 100.0
	_positive.size = Vector2(split, _reason_box.size.y)
	_negative.position.x = split
	_negative.size = Vector2(width - split, _reason_box.size.y)
	var threshold := view.get_control("diplo_chance_threshold")
	threshold.position.x = _threshold_origin + width * 0.5
	var yes: bool = quote.get("accepted", false)
	view.set_text("chance_string", _loc("YES" if yes else "NO"))
	var reason := _reason_text(quote)
	for slot: String in ["diplo_chance_frame", "chance_string"]:
		GameSession.ui_tooltip_manager.set_text_tooltip(view.get_control(slot), reason, "")


func _reason_text(quote: Dictionary) -> String:
	var lines := PackedStringArray()
	var assets := GameSession.assets
	var yes: bool = quote.get("accepted", false)
	lines.append(_loc("DIPLOMACYACTION_ACCEPT" if yes else "DIPLOMACYACTION_NOACCEPT"))
	lines.append(_loc("DIPLO_POSITIVE").replace("$VAL|G$", assets.colorize_text(str(int(quote.get("positive", 0))), "positive")))
	lines.append(_loc("DIPLO_NEGATIVE").replace("$VAL|R$", assets.colorize_text(str(int(quote.get("negative", 0))), "negative")))
	for reason: Dictionary in quote.get("reasons", []):
		var amount := int(reason.score)
		lines.append("%s %s" % [reason.label, assets.colorize_text("%+d" % amount, "positive" if amount >= 0 else "negative")])
	return "\n".join(lines)


func _description(quote: Dictionary) -> String:
	if _action in TRIBUTARY:
		var text := str(quote.get("description", ""))
		var message := str(quote.get("script_requirements", quote.get("reason", "")))
		return text if message.is_empty() else text + "\n" + message
	var assets := GameSession.assets
	var name := _loc(_target)
	var key: String = DESCRIPTION[_command()]
	if _action == "join_coalition" and not quote.get("has_coalition", false):
		key = "FORM_COALITION_AGAINST"
	var desc := _loc(key)
	for placeholder: String in ["$COUNTRY$", "$WHO$", "$TARGET$"]:
		desc = desc.replace(placeholder, name)
	desc = desc.replace("$COUNTRY|Y$", assets.colorize_text(name, "highlight")) \
		.replace("$MODIFIER|R$", assets.colorize_text("-100" if _scornful else "-50", "negative"))
	if _action == "fabricate_claim" and _claim_available():
		for claim: Dictionary in _claims:
			if int(claim.id) == _selected:
				desc = _loc("FABRICATECLAIMS_TARGET").replace("$TARGET$", str(claim.name))
				break
	if not quote.get("allowed", false):
		var code := str(quote.get("error_code", ""))
		var requirements := str(quote.get("script_requirements", ""))
		if not requirements.is_empty():
			desc += "\n\n" + requirements
		elif code == "diplomacy_no_diplomat":
			desc += "\n\n" + assets.colorize_text(_loc("NODIPLOMATS"), "negative")
		elif _action == "fabricate_claim":
			desc += "\n\n" + assets.colorize_text(_loc("FABRICATECLAIMDESC_NOPROV"), "negative")
	return desc


func _confirm(accept := true) -> void:
	if _pending or _sent or not visible:
		return
	# 重新读取当前世界，确认选择仍在有效候选中，而不是使用打开时的报价。
	var previous := _shown_args.duplicate()
	var quote := _refresh_quote()
	if not _can_send(quote) or (_action in TRIBUTARY and previous != _shown_args):
		return
	_pending = true
	_sent = true
	view.set_disabled("AgreeButton", true)
	view.set_disabled("DeclineButton", true)
	var args := {"target": _target}
	if _action in TRIBUTARY:
		args = _shown_args.duplicate()
		if _action == "respond_tributary":
			args.accept = accept
	if _action == "fabricate_claim":
		args.province_id = _selected
	var result := await GameSession.dispatch_command(_command(), args)
	_pending = false
	if not visible:
		return
	if result.ok:
		dismiss()
	elif _action == "respond_tributary":
		dismiss()
		reply_failed.emit(str(result.message))
	else:
		view.set_disabled("DeclineButton", false)
		view.set_text("info_text" if _action == "fabricate_claim" else "Description", str(result.message))


## 关闭当前确认界面，不发送外交指令。
func dismiss() -> void:
	if not visible:
		return
	_offer.clear()
	_shown_args.clear()
	hide()
	closed.emit()


func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)
