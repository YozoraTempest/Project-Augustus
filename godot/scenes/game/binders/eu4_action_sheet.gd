# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal closed

const GUI := "interface/countrydiplomacyview.gui"
const CLAIM_GUI := "interface/eu3dialog.gui"
const CLAIM_ROW := "fabricateclaim_province_entry"
const DESCRIPTION := {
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
var _claims: Array = []
var _selected := 0
var _pending := false
var _sent := false
var _scornful := false
var _positive: TextureRect
var _negative: TextureRect
var _reason_box: Control
var _flags: UiFlagCache


func _ready() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	hide()


## 打开一项外交确认；省份列表仅供显式选择，外交指令在确认后发送。
func open_for(directory: String, action: String, target: String, title: String, claims: Array) -> void:
	if _pending or not GameSession.is_started():
		return
	_directory = directory
	_action = action
	_target = target
	_player = GameSession.get_player_country()
	_claims = claims.duplicate(true)
	_selected = 0
	_sent = false
	_scornful = false
	_frame = "FabricateClaimDialog" if action == "fabricate_claim" else ("SendInsultDiplomacyDialog" if action == "send_insult" else "DefaultDiplomacyDialog")
	if not _mount():
		dismiss()
		return
	view.set_text("Header" if action == "fabricate_claim" else "Title", _loc(title))
	_flags = UiFlagCache.new(GameSession.assets)
	_shield("LeftShield", _player)
	_shield("RightShield", _target)
	view.bind_button("AgreeButton", _confirm)
	view.bind_button("DeclineButton", dismiss)
	if action == "fabricate_claim":
		_draw_claims()
	elif action == "send_insult":
		var toggle := view.get_control("scornful") as Button
		toggle.toggle_mode = true
		toggle.toggled.connect(_toggle_scornful)
		view.set_text("scornful_button_text", _loc("SCORNFUL"))
		view.set_text("scornful_effect_text", "%s: %s §R-100§!, %s §R-5§!" % [_loc("SCORNFUL"), _loc("OPINION"), _loc("prestige")])
	show()
	_refresh_quote()


func _mount() -> bool:
	var loaded := GameSession.assets.load_ui_document(_directory, CLAIM_GUI if _action == "fabricate_claim" else GUI)
	if not loaded.ok or not loaded.document.templates.has(_frame):
		return false
	var doc: Dictionary = loaded.document.duplicate()
	var root: Dictionary = doc.templates[_frame].duplicate(true)
	# 原版弹窗坐标属于独立窗口；在外交页内从同一个面板原点绘制。
	root.layout.mode.position = {"x": 0, "y": 0}
	root.layout.mode.show_position = root.layout.mode.position
	root.layout.mode.hide_position = root.layout.mode.position
	var keep := ["Background", "Title", "Header", "Description", "info_text", "provincelist", "LeftShield", "RightShield", "AgreeButton", "DeclineButton", "scornful", "scornful_button_text", "scornful_effect_text"]
	keep.append_array(CHANCE_CONTROLS)
	root.children = root.children.filter(func(row: Dictionary) -> bool: return row.name in keep)
	for row: Dictionary in root.children:
		row.layout.responsive_rules = []
		if row.name in ["LeftShield", "RightShield"]:
			row.kind = "icon"
			row.style.sprite = ""
		elif row.name == "scornful":
			row.kind = "check_box"
		elif row.name == "diplo_chance_reasons":
			row.kind = "container"
			row.layout.mode.size = {"x": 343, "y": 18}
		elif row.name == "AgreeButton" and _action != "fabricate_claim":
			row.style.text = "CONFIRM"
		elif row.kind == "text":
			row.style.text = ""
	doc.roots = [root]
	doc.templates = {}
	if _action == "fabricate_claim":
		var row: Dictionary = loaded.document.templates[CLAIM_ROW].duplicate(true)
		row.children = row.children.filter(func(item: Dictionary) -> bool: return item.name in ["sell_prov_button", "info_text"])
		for item: Dictionary in row.children:
			item.layout.mode.position.y -= 10
			item.layout.responsive_rules = []
			if item.name == "sell_prov_button":
				item.kind = "check_box"
		doc.templates[CLAIM_ROW] = row
	doc.coordinate_space = "baseline_1080"
	if runtime == null:
		runtime = UiRuntime.new()
		add_child(runtime)
	GameSession.ui_font_cache.use_directory(_directory)
	runtime.open_spec(doc, GameSession.ui_font_cache)
	view = runtime.view
	var background := view.get_control("Background") as TextureRect
	if background.texture == null:
		return false
	var sheet := view.get_control(_frame)
	sheet.size = background.texture.get_size() + background.position
	size = sheet.size
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	for button: BaseButton in runtime.find_children("*", "BaseButton", true, false):
		button.focus_mode = Control.FOCUS_NONE
	if _action != "fabricate_claim":
		_reason_box = view.get_control("diplo_chance_reasons")
		_positive = _bar(_reason_box, "green")
		_negative = _bar(_reason_box, "red")
	return true


func _shield(slot: String, tag: String) -> void:
	var icon := view.get_control(slot) as TextureRect
	icon.texture = _flags.get_flag(_directory, tag, "standarddialogshield")
	if icon.texture != null:
		icon.size = icon.texture.get_size()
	GameSession.ui_tooltip_manager.set_text_tooltip(icon, _loc(tag), "")


func _bar(host: Control, color: String) -> TextureRect:
	var icon := TextureRect.new()
	icon.texture = GameSession.ui_font_cache.texture_from_path(_directory.path_join("gfx/interface/diplomacy_view_diplo_chance_progressbar_w343_h18_" + color + ".dds"))
	icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	icon.stretch_mode = TextureRect.STRETCH_SCALE
	icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
	host.add_child(icon)
	return icon


func _draw_claims() -> void:
	var host := view.get_control("provincelist").get_node("Items")
	for old: Node in host.get_children():
		host.remove_child(old)
		old.queue_free()
	for claim: Dictionary in _claims:
		var row := runtime.instance_template(CLAIM_ROW, host)
		row.custom_minimum_size = Vector2(202, 30)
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
	if _action in ["fabricate_claim", "join_coalition", "leave_coalition"]:
		var data := GameSession.backend.get_country_diplomacy(_target)
		return {"allowed": bool(data.get("can_" + _action, false)), "accepted": true, "claim_targets": data.get("claim_targets", []), "error_code": data.get(_action + "_code", "")}
	return GameSession.backend.get_diplomatic_quote(_command(), _target)


func _refresh_quote() -> Dictionary:
	var quote := _quote()
	if _action == "fabricate_claim":
		var now: Array = quote.get("claim_targets", [])
		if now != _claims:
			_claims = now
			if not _claim_available():
				_selected = 0
			_draw_claims()
		view.set_text("info_text", _description(quote))
	else:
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
	threshold.position.x = _reason_box.position.x + width * 0.5 - threshold.size.x * 0.5
	var yes: bool = quote.get("accepted", false)
	view.set_text("chance_string", _loc("YES" if yes else "NO"))
	var reason := _reason_text(quote)
	for slot: String in ["diplo_chance_frame", "chance_string"]:
		GameSession.ui_tooltip_manager.set_text_tooltip(view.get_control(slot), reason, "")


func _reason_text(quote: Dictionary) -> String:
	var lines := PackedStringArray()
	var yes: bool = quote.get("accepted", false)
	lines.append(_loc("DIPLOMACYACTION_ACCEPT" if yes else "DIPLOMACYACTION_NOACCEPT"))
	lines.append(_loc("DIPLO_POSITIVE").replace("$VAL|G$", "§G%d§!" % int(quote.get("positive", 0))))
	lines.append(_loc("DIPLO_NEGATIVE").replace("$VAL|R$", "§R%d§!" % int(quote.get("negative", 0))))
	for reason: Dictionary in quote.get("reasons", []):
		var amount := int(reason.score)
		lines.append("%s %s%+d§!" % [reason.label, "§G" if amount >= 0 else "§R", amount])
	return "\n".join(lines)


func _description(quote: Dictionary) -> String:
	var name := _loc(_target)
	var desc := _loc(DESCRIPTION[_command()])
	for placeholder: String in ["$COUNTRY$", "$WHO$", "$TARGET$"]:
		desc = desc.replace(placeholder, name)
	desc = desc.replace("$COUNTRY|Y$", "§Y" + name + "§!").replace("$MODIFIER|R$", "§R%d§!" % (-100 if _scornful else -50))
	if _action == "fabricate_claim" and _claim_available():
		for claim: Dictionary in _claims:
			if int(claim.id) == _selected:
				desc = _loc("FABRICATECLAIMS_TARGET").replace("$TARGET$", str(claim.name))
				break
	if not quote.get("allowed", false):
		var code := str(quote.get("error_code", ""))
		if code == "diplomacy_no_diplomat":
			desc += "\n\n§R" + _loc("NODIPLOMATS") + "§!"
		elif _action == "fabricate_claim":
			desc += "\n\n§R" + _loc("FABRICATECLAIMDESC_NOPROV") + "§!"
	return desc


func _confirm() -> void:
	if _pending or _sent or not visible:
		return
	# 重新读取当前世界，确认选择仍在有效候选中，而不是使用打开时的报价。
	var quote := _refresh_quote()
	if not _can_send(quote):
		return
	_pending = true
	_sent = true
	view.set_disabled("AgreeButton", true)
	view.set_disabled("DeclineButton", true)
	var args := {"target": _target}
	if _action == "fabricate_claim":
		args.province_id = _selected
	var result := await GameSession.dispatch_command(_command(), args)
	_pending = false
	if not visible:
		return
	if result.ok:
		dismiss()
	else:
		view.set_disabled("DeclineButton", false)
		view.set_text("info_text" if _action == "fabricate_claim" else "Description", str(result.message))


## 关闭当前确认界面，不发送外交指令。
func dismiss() -> void:
	if not visible:
		return
	hide()
	closed.emit()


func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)
