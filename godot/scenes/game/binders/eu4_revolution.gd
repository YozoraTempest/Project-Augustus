# SPDX-License-Identifier: GPL-3.0-only
extends Node

## 每页一个实例。宿主在自己的刷新回调中传入同一席位的视图与报价。
signal confirmed(action: String, expected: Dictionary)
signal cancelled(action: String)

const Progress := preload("res://ui/runtime/ui_progress.gd")
const PROVINCE_SLOTS := [
	"center_of_revolution", "center_of_revolution_label", "spreading_to_provinces_label",
	"spreading_revolution_label", "spreaded_revolution_label", "revolution_spread",
	"revolution_progress", "revolution_progress_frame", "revolution_progress_label",
]
const GOVERNMENT_SLOTS := [
	"revolution_target_icon", "claim_revolution_icon", "claim_revolution_button",
	"absolutism_icon", "absolutism_value", "max_absolutism_icon", "max_absolutism_value",
	"revolutionary_zeal_icon", "revolutionary_zeal_value", "max_revolutionary_zeal_icon", "max_revolutionary_zeal_value",
	"revolution_spread_button", "revolution_spread_icon", "revolution_spread_bad_bar",
	"revolution_spread_good_bar", "revolution_spread_frame",
]
const BUTTONS := {"embrace": "revolution_spread_button", "claim": "claim_revolution_button"}
const BARS := ["revolution_progress", "revolution_spread_good_bar", "revolution_spread_bad_bar"]

var _view: UiView
var _parent: Control
var _slots: Dictionary[String, Control] = {}
var _bars: Dictionary[String, Range] = {}
var _offers: Dictionary = {}
var _pending: String
var _dialog: Window


static func province_fallback() -> Dictionary:
	return UiSpec.column("province_revolution", {"gap": 4}, [
		UiSpec.text("center_of_revolution_label"),
		UiSpec.text("spreading_to_provinces_label"),
		UiSpec.text("spreading_revolution_label"),
		UiSpec.text("spreaded_revolution_label"),
		UiSpec.progress_bar("revolution_progress", {"min_size": Vector2(180, 22)}),
		UiSpec.text("revolution_progress_label"),
		UiSpec.text("no_revolution_information", {"text": TranslationServer.translate("Revolution · ?")}),
	])


static func government_fallback() -> Dictionary:
	var items: Array = []
	for key: String in ["absolutism", "revolutionary_zeal"]:
		for prefix: String in ["", "max_"]:
			var slot: String = prefix + key
			var label_key := "LEDGER_GOVERNMENT_" + slot.to_upper() if key == "absolutism" else slot.to_upper()
			items.append(UiSpec.text(slot + "_icon", {"text": _label(label_key, slot.capitalize())}))
			items.append(UiSpec.text(slot + "_value"))
	items.append_array([
		UiSpec.text("revolution_target_icon", {"text": _label("REVOLUTION_TARGET", "Revolution Target")}),
		UiSpec.text("claim_revolution_icon"),
		UiSpec.button("claim_revolution_button", {"text": _title("claim")}),
		UiSpec.text("revolution_spread_icon"),
		UiSpec.button("revolution_spread_button", {"text": _title("embrace")}),
		UiSpec.progress_bar("revolution_spread_good_bar", {"min_size": Vector2(180, 22)}),
		UiSpec.progress_bar("revolution_spread_bad_bar", {"min_size": Vector2(180, 22)}),
	])
	return UiSpec.column("government_revolution", {"gap": 4}, items)


static func _label(key: String, fallback: String) -> String:
	var value: String = GameText.label(key).strip_edges()
	return TranslationServer.translate(fallback) if value == key or value.is_empty() else value


static func _title(action: String) -> String:
	if action == "claim":
		return _label("CLAIM_REVOLUTION_BUTTON_TITLE", "Claim Revolution")
	return _label("EMBRACE_REVOLUTION", "Embrace Revolution")


static func _direct(parent: Control, key: String) -> Control:
	if parent != null:
		for child: Node in parent.get_children():
			if child is Control and child.get_meta("eu4_name", "") == key:
				return child
	return null


func setup_province(view: UiView) -> void:
	var buildings: Control = _direct(view.get_control("provinceview"), "buildings_window")
	var values: Control = _direct(buildings, "province_values_window")
	_bind(view, values, "province_revolution", PROVINCE_SLOTS + ["no_revolution_information"])


func setup_government(view: UiView) -> void:
	_bind(view, view.get_control("countrygovernmentview"), "government_revolution", GOVERNMENT_SLOTS)
	for action: String in BUTTONS:
		var button: BaseButton = _slots.get(BUTTONS[action]) as BaseButton
		if button != null:
			button.focus_mode = Control.FOCUS_ALL
			button.pressed.connect(_open.bind(action))


func _bind(view: UiView, parent: Control, fallback: String, names: Array) -> void:
	_view = view
	_parent = parent if parent != null else view.get_control(fallback)
	if _parent == null:
		return
	_parent.visibility_changed.connect(_visibility_changed)
	for key: String in names:
		var slot: Control = _direct(_parent, key)
		if slot == null:
			continue
		_slots[key] = slot
		slot.hide()
		if key in BARS:
			slot.mouse_filter = Control.MOUSE_FILTER_IGNORE
			var bar: Range = slot as Range
			if slot is TextureRect:
				bar = Progress.attach(slot, view.runtime.font_cache)
			if bar != null:
				bar.step = 0.001
				_bars[key] = bar
		elif key.ends_with("_frame"):
			slot.mouse_filter = Control.MOUSE_FILTER_IGNORE


func _visibility_changed() -> void:
	if not _parent.is_visible_in_tree():
		clear()


func clear() -> void:
	_dismiss()
	_offers.clear()
	for slot: Control in _slots.values():
		GameSession.ui_tooltip_manager.end_hover(slot)
		slot.hide()
		if slot.has_meta("ui_text_tooltip"):
			GameSession.ui_tooltip_manager.set_text_tooltip(slot, "")


func _show(key: String, shown: bool, text: String = "", tip: String = "") -> void:
	var slot: Control = _slots.get(key)
	if slot == null:
		return
	slot.visible = shown
	if slot is BaseButton:
		slot.disabled = not shown
	if not shown:
		return
	if not text.is_empty() and (slot is RichTextLabel or slot is Label):
		_view.set_control_text(slot, text)
	if not tip.is_empty() or slot.has_meta("ui_text_tooltip"):
		GameSession.ui_tooltip_manager.set_text_tooltip(slot, tip)


func _bar(key: String, shown: bool, data: Dictionary, field: String) -> void:
	var active: bool = shown and data.has(field)
	_show(key, active)
	if active and _bars.has(key):
		_bars[key].value = float(data[field])


func present_province(data: Dictionary) -> void:
	clear()
	var state: String = data.get("state", "unknown")
	var center: bool = state == "center"
	var spreading: bool = state == "spreading"
	var spread: bool = state == "spread"
	var tip: String = data.get("source", "")
	if data.has("remaining_days"):
		tip = (tip + " " + tr("%d days") % data.remaining_days).strip_edges()
	_show("center_of_revolution", center)
	_show("center_of_revolution_label", center, _label("CENTER_OF_REVOLUTION", "Center of Revolution"))
	# 原版词条要求完整的目标数，不能用分页行数或问号填入。
	_show("spreading_to_provinces_label", center, tr("Spreading to nearby provinces"))
	_show("spreading_revolution_label", spreading, _label("REVOLUTION_IS_SPREADING", "Revolution is spreading"), tip)
	_show("spreaded_revolution_label", spread, _label("REVOLUTION_HAS_SPREADED", "Revolution has spread"))
	_show("revolution_spread", spreading or spread, "", tip)
	_bar("revolution_progress", spreading, data, "progress")
	_show("revolution_progress_frame", spreading and data.has("progress"))
	_show("revolution_progress_label", spreading, str(data.progress) + "%" if data.has("progress") else "?")
	_show("no_revolution_information", not (center or spreading or spread))


func _authorized(action: String, quote: Dictionary) -> bool:
	var expected: Dictionary = quote.get("expected", {})
	return quote.get("executable", false) and quote.get("action") == action and expected.get("action") == action


func present_government(data: Dictionary, embrace: Dictionary, claim: Dictionary, politics: Dictionary = {}) -> void:
	var target: bool = data.get("is_target", false)
	var domestic: bool = data.get("domestic_spread", false)
	var revolutionary: bool = data.get("revolutionary", false)
	var show_claim: bool = domestic and revolutionary and data.has("is_target") and not target
	var can_claim: bool = show_claim and _authorized("claim", claim)
	var can_embrace: bool = domestic and not revolutionary and not target and _authorized("embrace", embrace)
	var next: Dictionary = {}
	if can_claim:
		next.claim = claim.duplicate(true)
	if can_embrace:
		next.embrace = embrace.duplicate(true)
	if not _pending.is_empty() and next.get(_pending) != _offers.get(_pending):
		_dismiss()
	_offers = next
	_show("revolution_target_icon", target, "", _label("REVOLUTION_TARGET", "Revolution Target"))
	_show("claim_revolution_icon", false)
	_show(BUTTONS.claim, show_claim, "", _description("claim", claim) if can_claim else _reason(claim))
	if show_claim and _slots.has(BUTTONS.claim):
		_view.set_disabled(BUTTONS.claim, not can_claim)
	_show(BUTTONS.embrace, can_embrace, "", _description("embrace", embrace) if can_embrace else "")
	var spread_tip := ""
	if domestic and not can_embrace:
		spread_tip = _label("REVOLUTION_SPREAD_TITLE", "Revolutionary Ideas Spread")
		if data.has("coverage"):
			spread_tip += ": " + str(int(data.coverage)) + "%"
		if not embrace.is_empty():
			spread_tip += "\n" + _reason(embrace)
	_show("revolution_spread_icon", domestic and not can_embrace, spread_tip, spread_tip)
	var zeal: bool = data.get("authority") == "revolutionary_zeal"
	var absolutism: bool = not zeal and (politics.has("absolutism_text") or data.get("authority") == "absolutism")
	var tip: String = politics.get("absolutism_tooltip", "")
	var sources: PackedStringArray = []
	for line: Dictionary in data.get("sources", []):
		var text: String = "%s · %s · %s %s" % [_label(line.rule_key, line.rule_key), line.scope, line.get("delta", "?"), line.unit]
		if line.has("expires_on"):
			text += " · " + str(line.expires_on)
		if line.has("reason"):
			text += " · " + _reason(line)
		sources.append(text)
	var hint: String = "\n".join(sources)
	for prefix: String in ["", "max_"]:
		var slot := prefix + "absolutism"
		_show(slot + "_icon", absolutism, "", tip)
		_show(slot + "_value", absolutism, politics.get(slot + "_text", "?"), tip)
		var icon := _slots.get(slot + "_icon") as TextureRect
		if icon != null and absolutism:
			icon.material = null if politics.get("absolutism_enabled", false) else GameSession.ui_feedback.disabled_material()
		_show(prefix + "revolutionary_zeal_icon", zeal, "", hint)
		_show(prefix + "revolutionary_zeal_value", zeal, str(data.get("value" if prefix.is_empty() else "maximum", "?")))
	_bar("revolution_spread_good_bar", domestic and revolutionary, data, "coverage")
	_bar("revolution_spread_bad_bar", domestic and not revolutionary, data, "coverage")
	_show("revolution_spread_frame", domestic and data.has("coverage"))


func _reason(quote: Dictionary) -> String:
	var key: String = quote.get("reason", "revolution.unavailable")
	var reason: String = _label(key, key.trim_prefix("revolution.").capitalize())
	if quote.has("cooldown_until"):
		reason += " · " + str(quote.cooldown_until)
	return reason


func _description(action: String, quote: Dictionary) -> String:
	var lines: PackedStringArray = [_title(action), tr("Military power · cost %s / balance %s") % [
		quote.get("military_power_cost", "?"), quote.get("military_power_balance", "?")]]
	for key: String in ["reform_changes", "alliance_changes"]:
		var changes: PackedStringArray = quote.get(key, PackedStringArray())
		if not changes.is_empty():
			lines.append(tr(key.capitalize()) + " · " + ", ".join(changes))
	for key: String in quote.get("consequences", []):
		lines.append(_label(key, key.trim_prefix("revolution.").capitalize()))
	return "\n".join(lines)


func _open(action: String) -> void:
	if not _pending.is_empty() or not _offers.has(action) or not _parent.is_visible_in_tree():
		return
	GameSession.ui_tooltip_manager.end_hover_within(_parent)
	_pending = action
	_dialog = Window.new()
	_dialog.hide()
	_dialog.title = _title(action)
	_dialog.transient = true
	_dialog.exclusive = true
	_dialog.close_requested.connect(_cancel)
	_dialog.window_input.connect(_input_dialog)
	add_child(_dialog)
	var runtime: UiRuntime = UiRuntime.new()
	_dialog.add_child(runtime)
	runtime.open_spec(UiSpec.document("revolution_quote", [
		UiSpec.panel("quote", {"gap": 10, "padding": [12, 12, 12, 12], "theme_token": "panel.card"}, [
			UiSpec.text("details", {"grow": 1.0}),
			UiSpec.row("actions", {"gap": 8}, [
				UiSpec.button("confirm", {"text": _label("CONFIRM", "Confirm")}),
				UiSpec.button("cancel", {"text": _label("CANCEL", "Cancel")}),
			]),
		]),
	]), GameSession.ui_font_cache)
	var body: RichTextLabel = runtime.view.get_control("details") as RichTextLabel
	body.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	runtime._builder.enable_stock_text_scroll(body)
	runtime.view.set_text("details", _description(action, _offers[action]))
	runtime.view.bind_button("confirm", _confirm)
	runtime.view.bind_button("cancel", _cancel)
	for key: String in ["confirm", "cancel"]:
		runtime.view.get_control(key).focus_mode = Control.FOCUS_ALL
	_dialog.min_size = Vector2i(320, 220).min(Vector2i(_parent.get_viewport_rect().size * 0.9))
	_dialog.popup_centered_clamped(Vector2i(480, 320), 0.9)
	runtime.view.get_control("cancel").grab_focus()


func _input_dialog(event: InputEvent) -> void:
	if event.is_action_pressed("ui_cancel"):
		_dialog.set_input_as_handled()
		_cancel()


func _dismiss() -> void:
	if is_instance_valid(_dialog):
		_dialog.hide()
		_dialog.queue_free()
		_dialog = null
	_pending = ""


func _cancel() -> void:
	var action: String = _pending
	_dismiss()
	cancelled.emit(action)


func _confirm() -> void:
	if _pending.is_empty() or not _parent.is_visible_in_tree():
		return
	var action: String = _pending
	var expected: Dictionary = _offers[action].expected
	_offers.erase(action)
	_dismiss()
	confirmed.emit(action, expected.duplicate(true))
