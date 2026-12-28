# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested

const SOURCE := "interface/countrymilitaryview.gui"
const PAGE := "countrymilitaryview"
const PICKER := "domesticpanel_unit_select"
const LIST := "domesticpanel_unit_select_list"
const ROW := "domesticpanel_unit_selection_entry"
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const Commerce := preload("res://scenes/game/binders/commerce_window.gd")
const UiValue := preload("res://ui/runtime/ui_value.gd")
const Officers := preload("res://scenes/game/binders/military_officers.gd")
const KINDS := ["infantry", "cavalry", "artillery"]
const SHIPS := ["ship1", "ship2", "ship3", "ship4"]
const SHIP_ICONS := ["bigship", "smallship", "galley", "transport"]
const SHIP_NAMES := ["HEAVY_SHIP", "LIGHT_SHIP", "GALLEY", "TRANSPORT"]
const MARKER := "professionalism_marker_template"
const BRANCHES := ["army", "navy"]
const MICRO_PER_POINT := 1_000_000.0
const PIPS := ["fire_offensive", "fire_defensive", "shock_offensive", "shock_defensive",
	"morale_offensive", "morale_defensive"]

var view: UiView
var _ui: UiRuntime
var _leaders: BaseButton
var _roster: PopupMenu
var _page: Control
var _picker: Control
var _original := false
var _candidate_rows: Dictionary = {}
var _kind := ""
var _data: Dictionary = {}
var _traditions: Dictionary = {}
var _pending := false
var _outdated := true
var _receipt := ""
var _rules: Dictionary
var _progress: TextureProgressBar
var _automatic: BaseButton
var _officers: Officers
var _war_country := ""
var _at_war := false


func setup(directory: String, origin: Vector2, source: Dictionary = {}) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_ui = UiRuntime.new()
	add_child(_ui)
	if source.is_empty() and not directory.is_empty():
		var loaded := GameSession.assets.load_ui_document(directory, SOURCE)
		if loaded.ok:
			source = loaded.document
	_original = _mount_original(source, origin)
	if not _original:
		_mount_fallback()
	view = _ui.view
	_page = view.get_control(PAGE)
	_picker = view.get_control(PICKER)
	_leaders = view.get_control_in(_page, "button_recruit_admiral") as BaseButton
	if not _original and _leaders != null:
		_roster = PopupMenu.new()
		add_child(_roster)
		_leaders.tooltip_text = GameText.label("SELECT_LEADER")
		_leaders.pressed.connect(_show_roster)

	var back := view.get_control_in(_picker, "back_button") as BaseButton
	if back != null:
		back.pressed.connect(_show_page)
	var outdated := view.get_control_in(_picker, "show_outdated_checkbox") as BaseButton
	if outdated != null:
		_outdated = outdated.button_pressed
		outdated.toggled.connect(func(shown: bool) -> void:
			_outdated = shown
			_show_candidates())
	var close := view.get_control_in(_page, "close_button") as BaseButton
	if close != null:
		close.set_meta("eu4_clicksound", "close_window")
		close.pressed.connect(close_requested.emit)
	for kind: String in KINDS:
		var button := _button(kind)
		if button != null:
			button.pressed.connect(_show_picker.bind(kind))
	if _original:
		_rules = GameSession.session.get_military_view_rules()
		_setup_professionalism()
		_setup_actions()
		_officers = Officers.new()
		_officers.setup(_ui, directory)
		var heading := view.get_control_in(_page, "window_title")
		if heading != null:
			heading.z_index = _picker.z_index + 1
		for i in KINDS.size() + SHIPS.size():
			var icon: String = KINDS[i] if i < KINDS.size() else SHIP_ICONS[i - KINDS.size()]
			view.set_sprite_frame("unit_type_" + icon, i + 1)
		var background := view.get_control_in_any(_page, ["CoCbackground", "background"]) as TextureRect
		if background.texture == null:
			background = view.get_control_in(_page, "background") as TextureRect
		elif background != view.get_control_in(_page, "background"):
			view.get_control_in(_page, "background").hide()
		background.mouse_filter = Control.MOUSE_FILTER_STOP
		background.resized.connect(_resize.bind(background))
		_resize(background)
	else:
		size = _page.get_combined_minimum_size()
	_show_page()
	_present_traditions({})
	_page.visibility_changed.connect(func() -> void:
		if not _page.is_visible_in_tree() and not _traditions.is_empty():
			_present_traditions({}))
	# 首次展开按订阅分帧限额，传统和兵种共用一次刷新。
	GameSession.ui_refresh.register(self, [self], _matches_commit, _refresh_committed)


func _matches_commit(change: Dictionary) -> bool:
	return change.get("date_changed", false) or (int(change.get("domains", 0)) & (AugustusSession.DIRTY_MERCENARIES | AugustusSession.DIRTY_LEADERS | AugustusSession.DIRTY_BLOCKADES | AugustusSession.DIRTY_MILITARY | AugustusSession.DIRTY_MANPOWER | AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_TREASURY | AugustusSession.DIRTY_MONARCH_PWR | AugustusSession.DIRTY_DIPLOMACY)) != 0


func _refresh_committed(_change: Dictionary) -> void:
	_refresh()
	if _page.is_visible_in_tree():
		_refresh_traditions()


func motion_definition() -> Control:
	return _page if _original else null


func _mount_original(source: Dictionary, origin: Vector2) -> bool:
	if source.is_empty() or not source.templates.has_all([PAGE, PICKER, ROW]):
		return false
	var page: Dictionary = source.templates[PAGE].duplicate(true)
	var picker: Dictionary = source.templates[PICKER].duplicate(true)
	var row: Dictionary = source.templates[ROW].duplicate(true)
	for pair: Array in [[page, "background"], [picker, LIST], [row, "unit_selection_button"]]:
		if Layout.child(pair[0], pair[1]).is_empty():
			return false
	var professionalism := Layout.child(page, "army_professionalism")
	if not professionalism.is_empty():
		var height := Layout.point(professionalism.layout.mode.size).y
		for item: Dictionary in page.children:
			if item.name not in ["background", "CoCbackground", "close_button", "window_title"] \
					and not item.name.begins_with("button_"):
				Layout.shift(item, Vector2.DOWN * height)
	row.children = row.children.filter(func(item: Dictionary) -> bool:
		return item.name not in ["power_offensive", "power_defensive"])
	Layout.shift(page, -origin)
	Layout.shift(picker, -origin)
	var document := source.duplicate()
	document.roots = [page, picker]
	document.templates = source.templates.duplicate()
	document.templates[ROW] = row
	# 顶层图标只在 roots 中，默认模板索引只收窗口和容器。
	for root: Dictionary in source.roots:
		if root.name == MARKER:
			document.templates[MARKER] = root
			break
	document.coordinate_space = "baseline_1080"
	_ui.open_spec(document, GameSession.ui_font_cache)
	var background := _ui.view.get_control("background") as TextureRect
	return background != null and background.texture != null


func _mount_fallback() -> void:
	var buttons: Array = [UiSpec.text("window_title", {"text": GameText.label("HEADER_MILITARY")})]
	for branch: String in BRANCHES:
		var key := branch.to_upper() + "_TRADITION"
		var title := GameText.label(key)
		if title != key:
			buttons.append(UiSpec.row(branch + "_tradition", {"gap": 6}, [
				UiSpec.text(branch + "_tradition_icon", {"text": title}), UiSpec.text(branch + "_tradition_value")]))
	for kind: String in KINDS:
		buttons.append(UiSpec.button(kind + "_type_button"))
	buttons.append(UiSpec.button("button_recruit_admiral", {"text": GameText.label("SELECT_LEADER")}))
	buttons.append(UiSpec.button("close_button", {"text": GameText.label("CLOSE")}))
	var picker := UiSpec.column(PICKER, {"gap": 6}, [
		UiSpec.text("description"), UiSpec.column(LIST, {"gap": 3}),
		UiSpec.button("back_button", {"text": GameText.label("DOMESTIC_BACK")})])
	_ui.open_spec(UiSpec.document("military", [UiSpec.column(PAGE, {"gap": 6}, buttons), picker]))


func _resize(background: TextureRect) -> void:
	size = (_page.position + background.position + background.size).max(background.size)
	minimum_size_changed.emit()


func _button(kind: String) -> Button:
	return view.get_control_in(_page, kind + "_type_button") as Button


func _show_page() -> void:
	var returning := not _kind.is_empty()
	_kind = ""
	_picker.hide()
	_page.show()
	if returning and not _original and _page.is_visible_in_tree():
		_refresh_traditions()
	_present()


func _show_picker(kind: String) -> void:
	_kind = kind
	# 原版选择窗只覆盖军事页正文。保留页眉与下半部，阻止点击穿透到兵种按钮。
	_page.visible = _original
	_present()
	_picker.show()
	_show_candidates()


func _refresh() -> void:
	if _officers != null:
		_officers.present()
	var committed: Dictionary = GameSession.session.get_land_unit_selection() if GameSession.is_started() else {}
	if _data != committed:
		_data = committed
		_present()
		_show_candidates()


func _refresh_traditions() -> void:
	var summary := {}
	var country := GameSession.get_player_country()
	if GameSession.is_started() and not country.is_empty() and not GameSession.is_observer():
		var reply := Commerce.read({"kind": "traditions"})
		if reply.get("country") == country:
			summary = reply.summary
	if summary != _traditions:
		_present_traditions(summary)


func _present_traditions(summary: Dictionary) -> void:
	_traditions = summary
	var assets := GameSession.assets
	for branch: String in BRANCHES:
		var prefix := branch + "_tradition"
		var key := prefix.to_upper()
		var balance: Variant = summary.get(branch + "_micro")
		var amount := "—" if balance == null else "%.1f" % (float(balance) / MICRO_PER_POINT)
		var value := view.get_control_in(_page, prefix + "_value")
		view.set_control_text(value, UiValue.positive(amount) if _original else amount)
		var tip := assets.localisation_source(key) + ": " + UiValue.positive(amount)
		var month: Variant = summary.get(branch + "_month")
		if month is Dictionary:
			tip += "\n%s   %.2f → %.2f" % [month.on, float(month.opening_micro) / MICRO_PER_POINT,
				float(month.opening_micro + month.delta_micro) / MICRO_PER_POINT]
			tip += "\n" + assets.localisation_source("MONTHLY_CHANGE").replace(
				"$VAL|=+0$", _tradition_change(float(month.delta_micro) / MICRO_PER_POINT))
			tip += "\n" + assets.localisation_source("YEARLY_" + key) + ": " + \
				_tradition_change(float(month.annual_income_micro) / MICRO_PER_POINT)
			tip += "\n" + assets.localisation_source("YEARLY_" + key + "_DECAY") + ": " + \
				_tradition_change(-float(month.decay_permille) / 10.0, "%")
		var details := assets.localisation_source(key + "_DRO")
		GameSession.ui_tooltip_manager.set_text_tooltip(value, tip, details)
		GameSession.ui_tooltip_manager.set_text_tooltip(view.get_control_in(_page, prefix + "_icon"), tip, details)


func _tradition_change(amount: float, suffix := "") -> String:
	if amount == 0:
		return "0" + suffix
	var number := String.num(amount, 6) + suffix
	return UiValue.compare("+" + number if amount > 0 else number, amount, 0.0, false, true)


func _setup_professionalism() -> void:
	var professionalism := view.get_control_in(_page, "army_professionalism")
	var meter := view.get_control_in(professionalism, "army_professionalism_progress") as TextureRect
	if meter == null:
		return
	_progress = preload("res://ui/runtime/ui_progress.gd").attach(meter, _ui.font_cache)
	_progress.step = 0.0
	for rank: Dictionary in _rules.get("markers", []):
		var badge := view.mount_template(MARKER, "army_professionalism", _page) as TextureRect
		if badge == null:
			continue
		badge.texture = _ui.font_cache.texture_for(rank.sprite)
		Layout.fit_intrinsic_art(badge, badge.texture)
		var level := float(rank.level)
		var update := func(value: float) -> void:
			badge.material = null if value >= level else GameSession.ui_feedback.disabled_material()
		_progress.value_changed.connect(update)
		update.call(_progress.value)
		var offset := badge.position
		var place := func() -> void:
			var threshold := meter.position + meter.size * Vector2(level, 0.5)
			badge.position = threshold + offset - badge.size / 2.0
		meter.resized.connect(place)
		_ui.layout_resolution_changed.connect(place.unbind(1))
		place.call()
		var tip := GameSession.assets.localisation_source("PROFESSIONALISM_MARKER_TOOLTIP")
		GameSession.ui_tooltip_manager.set_text_tooltip(badge, tip.replace("$NAME|Y$", UiValue.highlight(_text(rank.name)))
			.replace("$VALUE|Y%1$", UiValue.highlight("%.1f%%" % (float(rank.level) * 100.0))))


func _setup_actions() -> void:
	_automatic = view.get_control_in(_page, "automatic_full_maintenance_checkbox") as BaseButton
	if _automatic != null:
		_automatic.toggle_mode = true
		var spec: Dictionary = _automatic.get_meta("ui_declared_layout")
		_automatic.set_pressed_no_signal(int(spec.style.frame if spec.style.frame != null else 1) == 2)
		_automatic.toggled.connect(func(enabled: bool) -> void:
			view.set_control_frame(_automatic, 2 if enabled else 1))
		_tip("automatic_full_maintenance_checkbox", GameSession.assets.localisation_source("AUTOMATIC_MAINTENANCE_DESC"))
		# 战时自动维护独立于面板显隐，订阅随面板退出场景时注销。
		GameSession.ui_refresh.register(self, [], func(_change: Dictionary) -> bool: return true, _check_war)
	for field: String in ["slacken_button", "naval_doctrine_button", "mothball_all", "activate_all"]:
		view.set_disabled_in_any(_page, [field], true)
	var consort := view.get_control_in(_page, "button_makeconsortgeneral")
	if consort != null:
		consort.hide()


func _check_war(change: Dictionary) -> void:
	if not GameSession.is_started() or GameSession.is_observer():
		_war_country = ""
		return
	var country := GameSession.get_player_country()
	if country == _war_country and not change.is_empty() and (int(change.get("domains", 0)) & AugustusSession.DIRTY_DIPLOMACY) == 0:
		return
	var war := not GameSession.session.get_player_wars().is_empty()
	var raise := country == _war_country and war and not _at_war and _automatic.button_pressed
	_at_war = war
	_war_country = country
	if raise:
		var result := await GameSession.dispatch_command("set_army_maintenance", {"ratio_permille": 1000})
		if result.ok and country == GameSession.get_player_country():
			var state: Dictionary = GameSession.session.get_land_unit_selection()
			for id: int in state.get("inactive_forts", []):
				if country != GameSession.get_player_country():
					return
				await GameSession.dispatch_command("set_fort_mothballed", {"province": id, "mothballed": false})


func _tip(field: String, tip: String) -> void:
	GameSession.ui_tooltip_manager.set_text_tooltip(view.get_control_in(_page, field), tip)


func _percent(permille: Variant) -> String:
	return String.num(float(permille) / 10.0, 1).trim_suffix(".0") + "%"


func _bonus(permille: float) -> String:
	var text := ("+" if permille >= 0.0 else "") + _percent(permille)
	return UiValue.compare(text, permille)


func _morale(value: float) -> String:
	return UiValue.styled("%.2f" % value, "threshold", value)


func _stat(field: String, key: String, amount: String, detail := "") -> void:
	var label := field + ("_label" if field == "cavalry_ratio" else "_value")
	var icon := "icon_military_tactics" if field == "military_tactics" else field + "_icon"
	view.set_text_in_any(_page, [label], amount)
	var tip := _text(key) + ": " + amount
	if not detail.is_empty():
		tip += "\n" + detail
	_tip(label, tip)
	_tip(icon, tip)


func _present() -> void:
	var kinds: Dictionary = _data.get("kinds", {})
	var tech: Array = _rules.get("tech", [])
	var level := int(_data.get("dip_level", -1))
	var navy: Dictionary = tech[level] if level >= 0 and level < tech.size() else {}
	var land := 0
	var naval := 0
	var group := str(_data.get("unit_group", ""))
	var title := (_text(group) + " " if not group.is_empty() else "") + _text("UNIT_TECH")
	view.set_text_in_any(_page, ["unit_types_label"], UiValue.highlight(title))
	for kind: String in KINDS + SHIPS:
		var entry: Dictionary = kinds.get(kind, {})
		var button := _button(kind)
		var selected := str(entry.get("selected", ""))
		var ship := SHIPS.find(kind)
		var type_name := _text(SHIP_NAMES[ship] if ship >= 0 else kind.to_upper())
		var model := _text(selected) if not selected.is_empty() else ""
		if model.is_empty() and (ship >= 0 or not _original):
			model = type_name
		var count := int(entry.get("count", 0))
		if ship >= 0:
			naval += count
			view.set_text_in_any(_page, [kind + "_type_label"], model)
			_tip(kind + "_type_label", type_name + ": " + model)
		else:
			land += count
		if button != null:
			button.visible = _kind.is_empty()
			button.text = model
			button.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
			button.disabled = entry.get("candidates", []).is_empty()
			button.tooltip_text = tr("AUG_NO_UNLOCKED_UNIT_TYPE") if selected.is_empty() else _text(selected)
			if not _receipt.is_empty():
				button.tooltip_text += "\n" + _receipt
		var number_tip := GameSession.assets.localisation_source("MIL_VIEW_NUMBER").replace("$NO|Y$", UiValue.highlight(str(count))).replace("$TYPE$", type_name)
		_tip("unit_type_" + (SHIP_ICONS[ship] if ship >= 0 else kind), number_tip)
		var fields := {"cost": "HEADER_COST", "power": "COMBAT_ABILITY", "fire": "CANNONS" if ship >= 0 else "FIRE",
			"shock": "HULLSIZE" if ship >= 0 else "SHOCK", "count": "LEDGER_AMOUNT"}
		for field: String in fields:
			var cell := view.get_control_in(_page, kind + "_" + field) as RichTextLabel
			if cell == null:
				continue
			cell.autowrap_mode = TextServer.AUTOWRAP_OFF
			var amount := str(entry.get(field, "—"))
			if field in ["cost", "count"]:
				amount = UiValue.highlight(amount)
			elif field == "power":
				if entry.has("power"):
					amount = _bonus(float(entry.power))
				elif ship >= 0 and not navy.is_empty():
					amount = _bonus(float(navy.get(SHIP_NAMES[ship].to_lower() + "_power", 0)))
			view.set_control_text(cell, amount)
			_tip(kind + "_" + field, number_tip if field == "count" else type_name + "\n" + _text(fields[field]) + ": " + amount)
	if not _original:
		return
	_stat("land_morale", "LEDGER_LAND_MORALE", _morale(float(_data.morale)) if _data.has("morale") else "—")
	_stat("military_tactics", "MILITARY_TACTICS", UiValue.positive("%.1f" % float(_data.tactics)) if _data.has("tactics") else "—")
	_stat("combat_width", "HINT_COMBATWIDTH_TITLE", UiValue.highlight(str(_data.get("width", "—"))))
	_stat("discipline", "MODIFIER_DISCIPLINE",
		UiValue.compare(_percent(_data.discipline), _data.discipline, 1000) if _data.has("discipline") else "—")
	_stat("cavalry_ratio", "MODIFIER_CAV_TO_INF_RATIO",
		UiValue.highlight(_percent(_data.cavalry_ratio)) if _data.has("cavalry_ratio") else "—")
	_stat("defensiveness", "MIL_DEFENSIVENESS", _bonus(_data.defensiveness) if _data.has("defensiveness") else "—")
	_stat("siegeability", "MIL_SIEGEABILITY", _bonus(_data.siegeability) if _data.has("siegeability") else "—")
	for branch: String in ["land", "naval"]:
		var used := land if branch == "land" else naval
		var limit: Variant = _data.get(branch + "_limit")
		var detail := ""
		var usage := "—"
		if limit != null:
			detail = GameSession.assets.localisation_source("MIL_VIEW_" + branch.to_upper() + "_SUPPORT").replace("$NO$", str(limit))
			usage = UiValue.compare("%d/%d" % [used, limit], used, limit, true)
		_stat(branch + "_support_limit", branch.to_upper() + "_FORCELIMIT", usage, detail)
	_stat("ship_durability", "MODIFIER_SHIP_DURABILITY", UiValue.highlight(_percent(navy.get("ship_durability", 0))) if not navy.is_empty() else "—")
	_stat("naval_engagement", "ENGAGEMENT_WIDTH", UiValue.highlight(str(navy.get("width", "—"))))
	_stat("naval_morale", "LEDGER_NAVAL_MORALE", _morale(float(navy.morale) * float(_data.naval_morale_factor) / 1000.0) if not navy.is_empty() else "—")
	var active: int = _data.get("active_forts", []).size()
	var total: int = active + _data.get("inactive_forts", []).size()
	var forts := "%d/%d" % [active, total]
	if total > 0:
		forts = UiValue.styled(forts, "coverage", active, total)
	view.set_text_in_any(_page, ["mothball_label"], forts)
	_tip("mothball_label", GameSession.assets.localisation_source("FORTS_ACTIVE").replace("$X$", forts))
	if _progress != null:
		_progress.max_value = float(_data.get("professionalism_cap", 1))
		_progress.value = float(_data.get("professionalism", 0))
		var tip := GameSession.assets.localisation_source("ARMY_PROFESSIONALISM_VALUE").replace("$VALUE|Y%2$", String.num(_progress.value * 100.0, 2) + "%")
		for element: String in ["army_professionalism_icon", "army_professionalism_progress_frame", "army_professionalism_progress"]:
			GameSession.ui_tooltip_manager.set_text_tooltip(view.get_control_in(_page, element), tip, GameSession.assets.localisation_source("ARMY_PROFESSIONALISM_DESC"))


func _show_candidates() -> void:
	if _kind.is_empty():
		return
	view.set_text_in_any(_picker, ["description"], _text("SELECT_" + _kind.to_upper() + "_TYPE"))
	var list := view.get_control_in(_picker, LIST)
	var host: Node = list.get_node("Items") if _original else list
	var next := {}
	var state: Dictionary = _data.get("kinds", {}).get(_kind, {})
	var candidates: Array = state.get("candidates", [])
	var latest := 0
	for model: Dictionary in candidates:
		if model.unlocked:
			latest = maxi(latest, model.level)
	for model: Dictionary in candidates:
		var selected: bool = model.id == state.get("selected")
		if not _outdated and model.unlocked and model.level < latest:
			continue
		var key := [_kind, model.id]
		var entry: Dictionary = _candidate_rows.get(key, {})
		if entry.is_empty():
			entry = _candidate(model, list)
		if entry.is_empty():
			continue
		var button: BaseButton = entry.button
		var slot: Node = entry.slot
		host.move_child(slot, next.size())
		next[key] = entry
		button.disabled = not model.unlocked or _pending
		if _original:
			var level := view.get_control_in(entry.row, "level_required")
			view.set_control_text(level, str(model.level), UiType.palette_color(level, "G" if model.unlocked else "R"))
		button.set_meta("unit_model", model.id)
		var name := _text(model.id)
		button.tooltip_text = tr("AUG_UNIT_TYPE_STATS").format({
			"unit": name, "tech": GameText.label("mil_tech_short"), "level": model.level,
			"fire": GameText.label("FIRE"), "fire_offense": model.fire_offensive, "fire_defense": model.fire_defensive,
			"shock": GameText.label("SHOCK"), "shock_offense": model.shock_offensive, "shock_defense": model.shock_defensive,
			"morale": GameText.label("MORALE"), "morale_offense": model.morale_offensive, "morale_defense": model.morale_defensive,
		})
		if model.unlocked:
			button.tooltip_text += "\n" + (GameSession.assets.localisation_source("MIL_VIEW_TYPE").replace("$TYPE$", name) \
				if selected else tr("AUG_UNIT_TYPE_REFIT_EFFECT"))
	var retired: Array[Node] = []
	for key: Array in _candidate_rows.keys():
		if not next.has(key):
			retired.append(_candidate_rows[key].slot)
	UiListController.retire_rows(retired)
	_candidate_rows = next


func _candidate(model: Dictionary, list: Control) -> Dictionary:
	if not _original:
		var fallback := Button.new()
		fallback.text = tr("AUG_UNIT_TYPE_TECH_REQUIREMENT").format({
			"unit": _text(model.id), "tech": GameText.label("mil_tech_short"), "level": model.level,
		})
		list.add_child(fallback)
		fallback.pressed.connect(_select.bind(_kind, model.id))
		return {"button": fallback, "slot": fallback}
	var row := view.mount_clipped_list_template(ROW, LIST, _picker)
	if row == null:
		return {}
	view.set_text_in_any(row, ["name"], _text(model.id))
	for field: String in PIPS:
		var icon := view.get_control_in(row, field) as TextureRect
		if icon != null and icon.has_meta("eu4_sprite_sheet"):
			var sheet: Texture2D = icon.get_meta("eu4_sprite_sheet")
			var frames := int(icon.get_meta("eu4_sprite_frames"))
			icon.texture = _ui.font_cache.atlas_frame(sheet, frames, clampi(model[field], 0, frames - 1))
	var button := view.get_control_in(row, "unit_selection_button") as BaseButton
	button.pressed.connect(_select.bind(_kind, model.id))
	return {"button": button, "slot": row.get_parent(), "row": row}


func _select(kind: String, id: String) -> void:
	if _pending or id == _data.get("kinds", {}).get(kind, {}).get("selected"):
		return
	_pending = true
	_show_candidates()
	var result := await GameSession.dispatch_command("select_land_unit", {"kind": kind, "unit": id})
	_pending = false
	_refresh()
	if result.ok:
		GameSession.ui_feedback.play_cue("change_unit_type")
		_receipt = tr("AUG_UNIT_TYPE_SELECTED").format({"unit": _text(id)})
		_show_page()
	else:
		_show_candidates()


func _text(key: String) -> String:
	return GameSession.assets.localise_eu4(key)


func _show_roster() -> void:
	if not GameSession.is_started():
		return
	var data: Dictionary = GameSession.session.get_leader_roster(0)
	_roster.clear()
	_roster.add_separator(GameText.label("SELECT_LEADER") + "    Fire / Shock / Maneuver / Siege")
	for row: Dictionary in data.get("leaders", []):
		_roster.add_item("%s  %s" % [row.label, row.effects])
	if _roster.item_count == 1:
		_roster.add_item(GameText.label("NO_LEADER"))
	_roster.position = Vector2i(_leaders.get_screen_position())
	_roster.popup()
