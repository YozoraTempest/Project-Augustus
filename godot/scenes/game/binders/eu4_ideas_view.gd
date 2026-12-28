# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested

const SOURCE := "interface/countryideasview.gui"
const ROOT := "countryideasview"
const StockDialog := preload("res://scenes/save/stock_dialog.gd")
const PREFIX := "countryideaview_"
const PICKER := PREFIX + "ideagroupunlock"
const GROUP := PREFIX + "ideagroupitem"
const FREE_SLOT := PREFIX + "ideagroupunlockitem"
const CHOICE := PREFIX + "ideagroupunlocklistitem"
const IDEA := PREFIX + "ideaitem"
const PREVIEW := PREFIX + "selectideaitem"
const NATIONAL := PREFIX + "uniqueideaitem"
const LEFT := "ideagroups_listbox_left"
const RIGHT := "ideagroups_listbox_right"
const BRANCHES := ["adm", "dip", "mil"]
const POWER_SPRITES := {"adm": "GFX_icon_powers_administrative",
	"dip": "GFX_icon_powers_diplomatic", "mil": "GFX_icon_powers_military"}

var view: UiView
var _runtime: UiRuntime
var _epoch := -1
var _flags: UiFlagCache
var _source: Dictionary
var _directory: String
var _origin: Vector2
var _original := false
var _structure: Array = []
var _data: Dictionary = {}
var _choosing := false
var _pending := false
var _receipt: Dictionary = {}


func setup(directory: String, shell_origin: Vector2, source: Dictionary = {}) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_directory = directory
	_origin = shell_origin
	_source = source
	_flags = UiFlagCache.new(GameSession.assets)
	if _source.is_empty() and not directory.is_empty():
		var loaded := GameSession.assets.load_ui_document(directory, SOURCE)
		if loaded.ok:
			_source = loaded.document
	_runtime = UiRuntime.new()
	add_child(_runtime)
	GameSession.ui_refresh.register(self, [self], _matches_commit, _refresh)


func _matches_commit(change: Dictionary) -> bool:
	return change.get("date_changed", false) or (int(change.get("domains", 0)) & ~AugustusSession.DIRTY_CLOCK) != 0


func _refresh(change: Dictionary) -> void:
	var epoch := int(change.epoch) if change.has("epoch") else int(GameSession.session.get_ui_read_version().epoch)
	if epoch != _epoch:
		_choosing = false
		_pending = false
		_receipt.clear()
		_epoch = epoch
	_present(GameSession.session.get_ideas_panel())


func motion_definition() -> Control:
	return _runtime.focus if _original else null


func _present(data: Variant) -> void:
	_data = data if data is Dictionary else {}
	var groups: Array = _data.get("selected", [])
	var choices: Array = _data.get("candidates", [])
	var national: Array = _data.get("national_ideas", [])
	var structure := [_data.get("slots", 0), _data.get("used", 0),
		groups.map(func(group: Dictionary) -> Array: return [group.id, group.ideas]),
		choices.map(func(group: Dictionary) -> Array: return [group.id, group.ideas]), national]
	if structure != _structure:
		_structure = structure
		_original = _open_original(groups, choices, national)
		if not _original:
			_open_fallback()
	if choices.is_empty():
		_choosing = false
	if _original:
		_bind_original(groups, choices, national)
	else:
		_bind_fallback(groups, choices, national)


func _open_original(groups: Array, choices: Array, national: Array) -> bool:
	var templates: Dictionary = _source.get("templates", {})
	var window: Dictionary = templates.get(ROOT, {}).duplicate(true)
	if window.is_empty():
		return false
	var left := _child(window, LEFT)
	var right := _child(window, RIGHT)
	var picker := _child(window, PICKER)
	var national_list := _child(window, "unique_ideas")
	if not national_list.is_empty():
		for idea: Dictionary in national:
			_add(national_list, templates, NATIONAL, "nation_" + idea.id)
	var rows: Array[String] = []
	for group: Dictionary in groups:
		var list := _column(left, right, rows.size())
		if not list.is_empty():
			_group_row(list, templates, GROUP, "group_" + group.id, group, IDEA)
		rows.append(group.id)
	for i in maxi(0, int(_data.get("slots", 0)) - int(_data.get("used", 0))):
		var list := _column(left, right, rows.size() + i)
		if not list.is_empty():
			_add(list, templates, FREE_SLOT, "free_" + str(i))
	if not picker.is_empty():
		for group: Dictionary in choices:
			var list := _child(picker, group.branch + "_ideaunlockgroups_listbox")
			if not list.is_empty():
				_group_row(list, templates, CHOICE, "pick_" + group.id, group, PREVIEW)
	var mounted := _source.duplicate()
	mounted.roots = [window]
	mounted.templates = {}
	mounted.coordinate_space = "baseline_1080"
	_runtime.open_spec(mounted, GameSession.ui_font_cache)
	_runtime.show_window(ROOT)
	view = _runtime.view
	var background := view.get_control("domesticpanel_bg") as TextureRect
	if background == null:
		return false
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	_runtime.focus.position -= _origin
	for column in [LEFT, RIGHT, "adm_ideaunlockgroups_listbox", "dip_ideaunlockgroups_listbox", "mil_ideaunlockgroups_listbox", "unique_ideas"]:
		_size_rows(view.get_control(column))
	for group: Dictionary in groups:
		_size_rows(view.get_control_in(view.get_control("group_" + group.id), "ideas"))
	for group: Dictionary in choices:
		_size_rows(view.get_control_in(view.get_control("pick_" + group.id), "ideas"))
	var national_shield := view.get_control("unique_ideas_category") as Button
	if national_shield != null:
		var flag := _flags.bind_button(national_shield, _directory, GameSession.get_player_country(),
			national_shield.get_meta("eu4_sprite"))
		UiFlagCache.fit_host(national_shield, flag)
		national_shield.disabled = true
		national_shield.focus_mode = Control.FOCUS_NONE
	view.bind_button("close_button", close_requested.emit)
	view.bind_button("back_button", _show_picker.bind(false))
	for i in maxi(0, int(_data.get("slots", 0)) - int(_data.get("used", 0))):
		view.bind_button_in_any(view.get_control("free_" + str(i)), ["unlock"], _show_picker.bind(true))
	return true


func _column(left: Dictionary, right: Dictionary, index: int) -> Dictionary:
	if left.is_empty():
		return right
	if right.is_empty():
		return left
	return left if index % 2 == 0 else right


func _child(spec: Dictionary, name: String) -> Dictionary:
	for item: Dictionary in spec.get("children", []):
		if item.name == name:
			return item
	return {}


func _add(list: Dictionary, templates: Dictionary, template: String, id: String) -> Dictionary:
	var row: Dictionary = templates.get(template, {}).duplicate(true)
	if not row.is_empty():
		row.name = id
		list.children.append(row)
	return row


func _group_row(list: Dictionary, templates: Dictionary, template: String, id: String, group: Dictionary, item_template: String) -> void:
	var row := _add(list, templates, template, id)
	var category := _child(row, "ideas_category")
	if not category.is_empty() and category.style.sprite == "GFX_idea_empty":
		var sprite: String = "GFX_idea_" + group.id
		if GameSession.assets.resolve_eu4_sprite(sprite).has("name"):
			category.style.sprite = sprite
	var power := _child(row, "ideas_cost")
	# The stock placeholder denotes the power category. Respect a Mod's own sprite.
	if not power.is_empty() and power.style.sprite == POWER_SPRITES.adm:
		power.style.sprite = POWER_SPRITES[group.branch]
	var items := _child(row, "ideas")
	if not items.is_empty():
		for idea: Dictionary in group.ideas:
			_add(items, templates, item_template, id + "_" + idea.id)


func _size_rows(list: Control) -> void:
	if list == null:
		return
	var host := list.get_node_or_null("Items") if list is ScrollContainer else list
	if host == null:
		return
	for row: Control in host.get_children():
		row.custom_minimum_size = row.get_meta("eu4_box", row.size)


func _bind_original(groups: Array, choices: Array, national: Array) -> void:
	var active: int = _data.get("unlocked", 0)
	view.set_text("window_title", "%s (%d/%d)" % [_text("HEADER_IDEAS"), _data.get("used", 0), _data.get("slots", 0)])
	view.set_text("unique_ideas_idea_title", _text(_data.get("national", "")))
	var traditions: Array = _data.get("traditions", [])
	_hint(view.get_control("unique_ideas_idea_title"), "\n".join(_effect_lines(traditions)), true)
	for i in 2:
		var effect: Dictionary = traditions[i] if i < traditions.size() else {}
		_bind_effect_slot("unique_ideas_start", "_" + str(i + 1), effect, true)
	var ambition: Array = _data.get("ambition", [])
	_bind_effect_slot("unique_ideas_bonus", "", ambition.front() if not ambition.is_empty() else {},
		_data.get("ambition_active", false), "\n".join(_effect_lines(ambition)))
	for index in national.size():
		var idea: Dictionary = national[index]
		var item := view.get_control("nation_" + idea.id)
		_icon(view.get_control_in(item, "idea_icon"), idea.icon)
		_hint(view.get_control_in(item, "idea_icon"), _idea_hint(idea,
			tr("AUG_IDEA_UNLOCKED") if index < active else tr("AUG_NATIONAL_IDEA_REQUIREMENT").format({
				"count": (index + 1) * 3})), index < active)
	_progress(view.get_control("idea_unique_progress"), active, national.size(),
		tr("AUG_NATIONAL_IDEA_PROGRESS").format({"purchased": _data.get("purchased", 0),
			"unlocked": active, "total": national.size()}))
	for group: Dictionary in groups:
		_bind_group(group, false)
	for group: Dictionary in choices:
		_bind_group(group, true)
	_hint(view.get_control("window_title"), _receipt_text(), true)
	_show_picker(_choosing)


func _bind_group(group: Dictionary, choice: bool) -> void:
	var id: String = ("pick_" if choice else "group_") + group.id
	var row := view.get_control(id)
	var purchased: int = group.purchased
	var total: int = group.ideas.size()
	view.set_text_in_any(row, ["ideas_idea_title"], _text(group.id))
	var bonus_key := "CV_IDEAS_BONUS_IDEA" if purchased == total else "CV_IDEAS_BONUS_IDEA_NOTUNLOCKED"
	var bonus_text := "%d/%d\n%s\n%s" % [purchased, total, GameText.label(bonus_key), "\n".join(_effect_lines(group.bonus))]
	var bonus := view.get_control_in(row, "ideas_bonus_icon")
	_hint(bonus, bonus_text, purchased == total)
	_progress(view.get_control_in(row, "idea_progress"), purchased, total, bonus_text)
	var abandon := view.get_control_in(row, "abandon_idea_button") as BaseButton
	if abandon != null:
		abandon.visible = not choice and (group.has("abandon") or group.has("abandon_error"))
		abandon.disabled = _pending or not group.has("abandon")
		if abandon.visible:
			abandon.tooltip_text = _abandon_text(group) if group.has("abandon") else str(group.abandon_error)
			view.bind_button_in_any(row, ["abandon_idea_button"], _confirm_abandon.bind(group))
	var power := GameText.label(group.branch.to_upper() + "_POWER")
	if choice:
		var control := view.get_control_in(row, "ideagroup_background") as BaseButton
		if control != null:
			control.disabled = _pending
			var lines := PackedStringArray([_text(group.id), tr("AUG_IDEA_COST_PER_IDEA").format({
				"cost": group.cost, "power": power})])
			for entry: Dictionary in group.ideas:
				if not entry.effects.is_empty():
					lines.append(_text(entry.id) + ": " + ", ".join(_effect_lines(entry.effects)))
			control.tooltip_text = "\n".join(lines)
			view.bind_button_in_any(row, ["ideagroup_background"], _select.bind(group.id))
	for index in total:
		var idea: Dictionary = group.ideas[index]
		var item := view.get_control(id + "_" + idea.id)
		var art := view.get_control_in(item, "idea_icon")
		_icon(art, idea.icon)
		var next: bool = not choice and index == purchased and group.available != null
		var affordable := next and int(group.available) >= int(group.cost)
		var status := tr("AUG_IDEA_COST").format({"cost": group.cost, "power": power})
		if not choice:
			if index < purchased:
				status = GameText.label("IDEA_ALLREADY_SELECTED")
			elif next:
				status += "\n" + tr("AUG_POWER_POINTS_AVAILABLE").format({"points": group.available})
			else:
				status = tr("AUG_IDEA_PRECEDING_REQUIRED")
		var hint := _idea_hint(idea, status)
		if not choice:
			_hint(art, hint, index <= purchased)
		elif art != null:
			art.mouse_filter = Control.MOUSE_FILTER_IGNORE
		var button := view.get_control_in(item, "idea_button") as Button
		if button != null:
			button.visible = next
			button.disabled = _pending or not affordable
			button.tooltip_text = hint + ("\n" + _receipt_text() if not _receipt.is_empty() else "")
			_button_art(button, art as TextureRect)
			view.bind_button_in_any(item, ["idea_button"], _buy.bind(group.id, idea.id))
		for name: String in ["idea_icon_can_unlock", "idea_icon_cannot_unlock"]:
			var overlay := view.get_control_in(item, name)
			if overlay != null:
				overlay.visible = next and (affordable == (name == "idea_icon_can_unlock"))


func _show_picker(show_picker: bool) -> void:
	if _original:
		var picker := view.get_control(PICKER)
		var choices: Array = _data.get("candidates", [])
		# A Mod can remove a picker column or its back button.
		var accessible := choices.any(func(group: Dictionary) -> bool:
			return view.get_control_in(view.get_control("pick_" + group.id), "ideagroup_background") != null)
		_choosing = show_picker and picker != null and accessible and view.has_control("back_button")
		if picker != null:
			picker.visible = _choosing
		for name: String in [LEFT, RIGHT, "unique_ideas", "unique_ideas_category",
			"unique_ideas_idea_title", "idea_unique_progress", "progress_frame_army", "window_title"]:
			var control := view.get_control_in(_runtime.focus, name)
			if control != null:
				control.visible = not _choosing
		var backdrop := view.get_control("domesticpanel_overlay") as TextureRect if _choosing else view.get_control("domesticpanel_bg") as TextureRect
		if backdrop != null:
			backdrop.mouse_filter = Control.MOUSE_FILTER_STOP
			var extent := _runtime.focus.position + backdrop.position + backdrop.size
			size = extent.max(backdrop.size)
	else:
		_choosing = show_picker
		_bind_fallback(_data.get("selected", []), _data.get("candidates", []), _data.get("national_ideas", []))


func _bind_effect_slot(prefix: String, suffix: String, effect: Dictionary, active: bool, hint_text := "") -> void:
	var slot := view.get_control(prefix + "_icon" + suffix)
	var value := view.get_control(prefix + "_desc" + suffix)
	if slot != null:
		slot.visible = not effect.is_empty()
		if not effect.is_empty():
			var texture := GameSession.ui_font_cache.texture_for("GFX_idea_%s" % effect.key)
			if texture == null:
				texture = GameSession.ui_font_cache.texture_for("GFX_modifier_%s" % effect.key)
			if slot is TextureRect:
				slot.texture = texture
			_hint(slot, _effect_line(effect) if hint_text.is_empty() else hint_text, active)
	if value != null:
		value.visible = not effect.is_empty()
		if not effect.is_empty():
			view.set_text(prefix + "_desc" + suffix, _effect_amount(effect))
			value.modulate = Color.WHITE if active else Color(0.60, 0.60, 0.60)


func _progress(control: Control, done: int, total: int, hint: String) -> void:
	if control == null:
		return
	_hint(control, hint, true)
	var bar := control.get_node_or_null("IdeaProgress") as TextureProgressBar
	if bar == null and control is TextureRect:
		var art: Texture2D = control.texture
		bar = preload("res://ui/runtime/ui_progress.gd").attach(control, _runtime.font_cache)
		bar.name = "IdeaProgress"
		if bar.texture_progress == null:
			bar.texture_progress = art
	if bar != null:
		bar.max_value = maxi(1, total)
		bar.value = done


func _icon(control: Control, path: String) -> void:
	if control is TextureRect and not path.is_empty():
		var texture := GameSession.ui_font_cache.texture_from_path(_directory.path_join(path))
		if texture != null:
			control.texture = texture


func _button_art(button: Button, icon: TextureRect) -> void:
	if icon == null or icon.texture == null:
		return
	var paint := StyleBoxTexture.new()
	paint.texture = icon.texture
	for state: String in ["normal", "hover", "pressed", "disabled"]:
		button.add_theme_stylebox_override(state, paint)


func _hint(control: Control, hint: String, active: bool) -> void:
	if control != null:
		control.tooltip_text = hint
		control.mouse_filter = Control.MOUSE_FILTER_PASS
		control.modulate = Color.WHITE if active else Color(0.60, 0.60, 0.60)


func _text(key: String) -> String:
	return GameSession.assets.localise_eu4(key)


func _effect_amount(effect: Dictionary) -> String:
	if effect.has("flat"):
		var amount := str(effect.flat)
		return amount if amount.begins_with("-") else "+" + amount
	var permille := int(effect.permille)
	return "%+.1f%%" % (float(permille) / 10.0)


func _effect_line(effect: Dictionary) -> String:
	var key: String = "MODIFIER_" + effect.key.to_upper()
	var label := _text(key)
	if label == key:
		label = effect.key.replace("_", " ").capitalize()
	return "%s %s" % [label, _effect_amount(effect)]


func _effect_lines(effects: Array) -> PackedStringArray:
	var lines := PackedStringArray()
	for effect: Dictionary in effects:
		lines.append(_effect_line(effect))
	return lines


func _idea_hint(idea: Dictionary, status: String) -> String:
	var effects := _effect_lines(idea.effects)
	if effects.is_empty():
		effects.append(tr("AUG_IDEA_NO_IMPLEMENTED_EFFECT"))
	return _text(idea.id) + "\n" + status + "\n" + "\n".join(effects)


func _select(group: String) -> void:
	await _dispatch("select_idea_group", {"group": group})


func _abandon_text(group: Dictionary) -> String:
	var q: Dictionary = JSON.parse_string(group.abandon)
	var lines := PackedStringArray([tr("AUG_ABANDON_IDEAS") % [_text(group.id), int(q.refund), GameText.label(group.branch.to_upper() + "_POWER")]])
	for index in q.lost.size():
		lines.append("− " + _text(q.lost[index]) + " " + ", ".join(_effect_lines(group.ideas[index].effects)))
	if q.bonus:
		lines.append("− " + ", ".join(_effect_lines(group.bonus)))
	for policy: String in q.policies:
		lines.append("− " + _text(policy))
	if q.national_before != null:
		lines.append(_text(_data.get("national", "")) + " %d → %d" % [int(q.national_before[0]), int(q.national_after[0])])
		if q.national_before[1] and not q.national_after[1]:
			lines.append("− " + ", ".join(_effect_lines(_data.get("ambition", []))))
	if q.standard_count > 0:
		lines.append(tr("AUG_ABANDON_STANDARD") % int(q.standard_count))
	return "\n".join(lines)


func _confirm_abandon(group: Dictionary) -> void:
	StockDialog.open(self, _text(group.id), _abandon_text(group), _dispatch.bind("abandon_idea_group", {"expected": group.abandon}))


func _buy(group_id: String, idea_id: String) -> void:
	for group: Dictionary in _data.get("selected", []):
		if group.id == group_id and group.available != null and group.available >= group.cost:
			var index: int = group.purchased
			if index < group.ideas.size() and group.ideas[index].id == idea_id:
				await _dispatch("buy_idea", {"group": group_id, "idea": idea_id, "quoted_cost": group.cost})
			return


func _dispatch(command: String, args: Dictionary) -> void:
	if _pending:
		return
	_pending = true
	var epoch := _epoch
	var result := await GameSession.dispatch_command(command, args)
	if epoch != int(GameSession.session.get_ui_read_version().epoch):
		return
	_pending = false
	_receipt = result
	if result.ok:
		if command == "buy_idea": GameSession.ui_feedback.play_cue("bought_new_idea")
		if command == "select_idea_group":
			_choosing = false
	else:
		StockDialog.open_notice(self, _text("HEADER_IDEAS"), result.message)
	_present(_data)


func _receipt_text() -> String:
	if not _receipt.get("ok", false):
		return str(_receipt.get("message", ""))
	var outcome: Dictionary = _receipt.outcome
	if outcome.has("idea"):
		return tr("AUG_IDEA_PURCHASED").format({"idea": _text(outcome.idea), "points": outcome.paid,
			"power": GameText.label(outcome.branch.to_upper() + "_POWER")})
	if not outcome.has("group"):
		return ""
	return GameText.label("IDEAGROUP_LOG").replace("$TYPE$", _text(outcome.group))


func _open_fallback() -> void:
	_runtime.open_spec(UiSpec.document("ideas", [UiSpec.column("ideas_fallback", {"gap": 6}, [
		UiSpec.text("fallback_title"), UiSpec.text("fallback_receipt"), UiSpec.text("fallback_nation"),
		UiSpec.list("fallback_actions", {"min_size": Vector2(320, 400), "item_template": UiSpec.button("idea_action")}),
		UiSpec.button("fallback_close", {"text": GameText.label("CLOSE")}),
	])]))
	view = _runtime.view
	view.bind_button("fallback_close", close_requested.emit)


func _bind_fallback(groups: Array, choices: Array, national: Array) -> void:
	view.set_text("fallback_title", "%s (%d/%d)" % [_text("HEADER_IDEAS"), _data.get("used", 0), _data.get("slots", 0)])
	view.set_text("fallback_receipt", _receipt_text())
	var unlocked: int = _data.get("unlocked", 0)
	view.set_text("fallback_nation", "%s · %d/%d" % [_text(_data.get("national", "")), unlocked, national.size()])
	var effects := _effect_lines(_data.get("traditions", []))
	for index in national.size():
		effects.append(_idea_hint(national[index], tr("AUG_IDEA_UNLOCKED") if index < unlocked else tr("AUG_IDEA_LOCKED")))
	effects.append(tr("AUG_IDEA_AMBITION").format({
		"status": tr("AUG_IDEA_UNLOCKED") if _data.get("ambition_active", false) else tr("AUG_IDEA_LOCKED")}))
	effects.append_array(_effect_lines(_data.get("ambition", [])))
	_hint(view.get_control("fallback_nation"), "\n".join(effects), true)
	var rows: Array[Dictionary] = []
	if _choosing:
		for group: Dictionary in choices:
			rows.append({"id": group.id, "text": "%s · %s" % [_text(group.id), GameText.label(group.branch.to_upper())],
				"action": _select.bind(group.id), "enabled": not _pending})
		rows.append({"id": "back", "text": GameText.label("BACK"), "action": _show_picker.bind(false), "enabled": true})
	else:
		for group: Dictionary in groups:
			var index: int = group.purchased
			var total: int = group.ideas.size()
			var label := "%s · %d/%d" % [_text(group.id), index, total]
			if index < total and group.available != null:
				var idea: Dictionary = group.ideas[index]
				rows.append({"id": group.id, "text": "%s · %s (%d %s)" % [label, _text(idea.id), group.cost,
					GameText.label(group.branch.to_upper() + "_POWER")],
					"action": _buy.bind(group.id, idea.id), "enabled": not _pending and group.available >= group.cost,
					"hint": _idea_hint(idea, tr("AUG_POWER_POINTS_AVAILABLE").format({"points": group.available}))})
			else:
				rows.append({"id": group.id, "text": label, "enabled": false,
					"hint": "\n".join(_effect_lines(group.bonus))})
			if group.has("abandon") or group.has("abandon_error"):
				rows.append({"id": "abandon_" + group.id, "text": tr("AUG_ABANDON_GROUP") % _text(group.id),
					"action": _confirm_abandon.bind(group), "enabled": not _pending and group.has("abandon"),
					"hint": _abandon_text(group) if group.has("abandon") else str(group.abandon_error)})
		if not choices.is_empty():
			rows.append({"id": "select", "text": GameText.label("CV_IDEAS_GROUP_UNLOCK"), "action": _show_picker.bind(true), "enabled": true})
	view.bind_keyed_list("fallback_actions", "idea_action", rows, "id", _bind_fallback_row)
	size = view.get_control("ideas_fallback").get_combined_minimum_size()


func _bind_fallback_row(control: Control, row: Dictionary, _index: int) -> void:
	var button := control as Button
	button.text = row.text
	button.disabled = not row.enabled
	button.tooltip_text = row.get("hint", "")
	if row.has("action"):
		view.bind_button_in_any(button, ["idea_action"], row.action)
