# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal peace_requested(tag: String, war_id: int)

const MENUBAR := "interface/menubar.gui"
const OVERVIEW := "interface/waroverview.gui"
const ITEM := "waroverview_shieldItem"
const SHIELD_SCORE_BOX := Rect2(11, 55, 48, 18)
const COUNTRY := "waroverview_countryItem"
const BATTLE := "waroverview_battleItem"
const UNKNOWN := "—"
const LOSSES := "COMPACT_BATTLE_RESULT_LOSSES"
const FORCE_FIELDS := ["infantry", "cavalry", "artillery", "heavy_ships", "light_ships",
	"galleys", "transports", "known_battle_losses", "attrition_losses", "ships_lost"]
const FORCE_HELP := ["INFANTRY", "CAVALRY", "ARTILLERY", "HEAVY_SHIP", "LIGHT_SHIP", "GALLEY",
	"TRANSPORT", LOSSES, "ATTRITION", "SHIPS_LOST"]
const OWN_SLOTS := ["ourinf", "ourcav", "ourart", "ourbig", "oursmall", "ourgal",
	"ourtrans", "ourtroops_lost", "ourtroops_attrit", "ourships_lost"]
const ENEMY_SLOTS := ["enemyinf", "enemycav", "enemyart", "enemybig", "enemysmall", "enemygal",
	"enemytrans", "enemytroops_lost", "enemytroops_attrit", "enemyships_lost"]
const OWN_NUMBER_WELLS := [Vector2(98, 144), Vector2(208, 253), Vector2(317, 362),
	Vector2(95, 120), Vector2(176, 201), Vector2(257, 282), Vector2(337, 363)]
const ENEMY_NUMBER_WELLS := [Vector2(443, 488), Vector2(552, 597), Vector2(661, 707),
	Vector2(440, 465), Vector2(520, 545), Vector2(601, 627), Vector2(682, 707)]
const CB_ART := {"conquest": "GFX_cb_conquest", "reconquest": "GFX_cb_core", "coalition": "GFX_cb_super_badboy"}
const COUNTRY_COLUMNS := {"warCapacityValue": "capacity", "warExhaustionValue": "exhaustion",
	"StabilityValue": "stability", "economyValue": "blockaded", "participationValue": "participation"}
const COLUMN_HINTS := {"war_capacity": "SORT_BY_WAR_CAPACITY", "war_exhaustion": "SORT_BY_WAR_EXHAUSTION",
	"stability": "SORT_BY_STABILITY", "economy": "SORT_BY_BLOCKADE", "participation": "SORT_BY_PARTICIPATION"}
const ROLE_LABELS := {"leader": "LEADER", "co_belligerent": "FULLALLYINWAR_TITLE",
	"ally": "attitude_allied", "subject": "LEDGER_SUBJECT"}

var selected_id := 0
var _backend: AugustusSession
var _directory := ""
var _flags: UiFlagCache
var _dock: Control
var _hud: UiRuntime
var _overview: UiRuntime
var _view: UiView
var _panel: Control
var _shields: Dictionary = {}
var _last_wars: Array = []
var _current: Dictionary = {}
var _sorts: Dictionary = {}
var _viewport_size := Vector2.ZERO
var _dock_right := 0.0
var _hud_scale := 1.0
var _shield_plate_bottom := 0.0


func setup(directory: String, backend: AugustusSession, dock: Control) -> void:
	_backend = backend
	_directory = directory
	_dock = dock
	_flags = UiFlagCache.new(GameSession.assets)
	GameSession.ui_font_cache.use_directory(directory)
	_hud = _mount(MENUBAR, "", _dock)
	_overview = _mount(OVERVIEW, "waroverview", self)
	if _hud == null or _overview == null:
		return
	var shield_frame := _hud.view.get_control_in(_hud.top_level_template(ITEM), "button_war_overview_item") as Button
	_shield_plate_bottom = _plate_bottom(shield_frame)
	_panel = _overview.focus
	_view = _overview.view
	var bg := _view.get_control("waroverview_bg") as Button
	_panel.size = bg.size
	_panel.mouse_filter = Control.MOUSE_FILTER_STOP
	bg.mouse_filter = Control.MOUSE_FILTER_IGNORE
	bg.focus_mode = Control.FOCUS_NONE
	_overview.position = Vector2.ZERO
	_view.get_control("left_side").hide()
	_view.get_control("war_goal_progress").hide()
	_view.set_tooltip("war_cb_icon", _loc("CASUS_BELLI"))
	_view.bind_button("close", close)
	_view.set_button_text("close", _loc("CLOSE"))
	_view.bind_button("goto_peace_view", _negotiate)
	_view.set_tooltip("goto_peace_view", _loc("PEACETITLE"))
	_view.get_control("assume_leadership_button").hide()
	_disable("goto_unconditional_surrender", _loc("UNCONDITIONALSURRENDERTITLE"))
	_setup_lists()
	# 原版脚本的左列轻船与运输船图标位置相反；数字框按底图凹槽对齐。
	_view.get_control("oursmall_icon").position.x = 142.0
	_view.get_control("ourtrans_icon").position.x = 304.0
	_align_forces(OWN_SLOTS, OWN_NUMBER_WELLS)
	_align_forces(ENEMY_SLOTS, ENEMY_NUMBER_WELLS)
	var tick := _view.get_control("ticking_war_score") as TextureRect
	var tick_sheet := GameSession.ui_font_cache.texture_from_path(directory.path_join("gfx/interface/ticking_war_score.dds"))
	if tick_sheet != null:
		tick.texture = GameSession.ui_font_cache.atlas_frame(tick_sheet, 5, 2)
		tick.position = Vector2(685, 424)
		tick.size = tick.texture.get_size()
	var ticking := _view.get_control("ticking_war_score_icon")
	ticking.mouse_filter = Control.MOUSE_FILTER_PASS
	tick.mouse_filter = Control.MOUSE_FILTER_PASS
	refresh(true)


func layout_hud(viewport_size: Vector2, gui_scale: float, right_edge: float) -> void:
	_viewport_size = viewport_size
	_hud_scale = gui_scale
	_dock_right = right_edge
	_layout_shields()
	if _panel == null:
		return
	var available := (viewport_size - Vector2(20, 20)).max(Vector2.ONE)
	var factor := minf(AppSettings.gui_scale, minf(available.x / _panel.size.x, available.y / _panel.size.y))
	_panel.scale = Vector2.ONE * factor
	_panel.position = ((viewport_size - _panel.size * factor) * 0.5).round()


func refresh(reset := false) -> void:
	if _view == null:
		return
	if reset:
		close()
	var wars: Array = _backend.get_player_wars()
	if wars != _last_wars:
		_reconcile_shields(wars)
		_last_wars = wars
	if selected_id > 0 and not _shields.has(selected_id):
		close()
	elif visible:
		var data: Dictionary = _backend.get_war_overview(selected_id)
		if data != _current:
			_present(data)


func open_war(id: int) -> void:
	var data: Dictionary = _backend.get_war_overview(id)
	if data.is_empty():
		return
	selected_id = id
	_sorts.clear()
	for slot: String in ["us", "them", "battles"]:
		var list := _view.get_control(slot) as ScrollContainer
		list.scroll_vertical = 0
	_present(data)
	show()


func resume_overview() -> void:
	if selected_id > 0:
		_present(_backend.get_war_overview(selected_id))
		if selected_id > 0:
			show()


func close() -> void:
	hide()
	selected_id = 0
	_current.clear()


func _mount(relative: String, window: String, parent: Control) -> UiRuntime:
	var loaded := GameSession.assets.load_ui_document(_directory, relative)
	if not loaded.ok:
		return null
	var document: Dictionary = loaded.document.duplicate()
	document.coordinate_space = "baseline_1080"
	document.roots = [document.templates[window]] if not window.is_empty() else []
	var runtime := UiRuntime.new()
	parent.add_child(runtime)
	runtime.open_spec(document, GameSession.ui_font_cache)
	if not window.is_empty():
		runtime.show_window(window)
	return runtime


func _reconcile_shields(wars: Array) -> void:
	var next := {}
	for war: Dictionary in wars:
		var id: int = war.id
		var shield: Control = _shields.get(id)
		if shield == null:
			shield = _hud.instance_template(ITEM, _dock)
			var button := _hud.view.get_control_in(shield, "button_war_overview_item") as Button
			button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
			button.pressed.connect(open_war.bind(id))
			# 盾的点击区也覆盖底部的分数，HUD 其余区域仍让地图处理。
			var progress := _hud.view.get_control_in(shield, "progress") as RichTextLabel
			progress.mouse_filter = Control.MOUSE_FILTER_IGNORE
			# 按蓝缎带正文区定位；缎带下缘的卷边不参与文字居中。
			progress.position = button.position + SHIELD_SCORE_BOX.position
			progress.size = SHIELD_SCORE_BOX.size
			progress.autowrap_mode = TextServer.AUTOWRAP_OFF
			var enthusiasm := _hud.view.get_control_in(shield, "war_enthusiasm_icon")
			enthusiasm.material = GameSession.ui_feedback.disabled_material()
		var emblem := _hud.view.get_control_in(shield, "waroverview_icon") as TextureRect
		var frame := _hud.view.get_control_in(shield, "button_war_overview_item") as Button
		emblem.texture = _flags.get_flag(_directory, war.target, "GFX_shield_medium")
		emblem.size = emblem.texture.get_size() if emblem.texture != null else Vector2(64, 64)
		frame.tooltip_text = "%s · %s\n%s %s\n%s %s" % [war.title, war.target_name, _loc("WARSCORECOLON"),
			_percent(war.score_milli), _loc("WAR_ENTHUSIASM").strip_edges(), UNKNOWN]
		_hud.view.set_text_in_any(shield, ["progress"], _score_rich(war.score_milli))
		next[id] = shield
	for id: int in _shields:
		if not next.has(id):
			_shields[id].free()
	_shields = next
	_layout_shields()


func _layout_shields() -> void:
	if _dock == null or _shields.is_empty():
		return
	var step := 70.0
	var count := _shields.size()
	var factor := minf(_hud_scale, maxf(1.0, _dock_right - 12.0) / (step * count))
	_dock.scale = Vector2.ONE * factor
	_dock.position = Vector2(roundf(_dock_right - step * count * factor), _viewport_size.y - _shield_plate_bottom * factor)
	var index := count - 1
	for row: Control in _shields.values():
		row.position = Vector2(step * index + 3.0, 0)
		index -= 1


static func _plate_bottom(button: Button) -> float:
	var style := button.get_theme_stylebox("normal") as StyleBoxTexture
	if style == null or style.texture == null:
		return button.position.y + button.size.y
	var image := style.texture.get_image()
	if image.is_compressed():
		image.decompress()
	# DDS 底部还有低透明度阴影；把蓝色牌沿的实边贴到屏幕边缘。
	for y in range(image.get_height() - 1, -1, -1):
		for x in image.get_width():
			if image.get_pixel(x, y).a >= 0.5:
				return button.position.y + float(y + 1) * button.size.y / image.get_height()
	return button.position.y + button.size.y


func _setup_lists() -> void:
	# 原版战斗条目以表头左侧为负坐标；把可滚动区展开到红带下方的分栏。
	var battles := _view.get_control("battles") as ScrollContainer
	battles.position = Vector2(67, 555) - battles.get_parent_control().position
	battles.size = Vector2(646, 121)
	for slot: String in ["us", "them", "battles"]:
		var template := _overview.top_level_template(BATTLE if slot == "battles" else COUNTRY)
		template.custom_minimum_size.y = template.size.y
	for slot: String in ["us", "them"]:
		_sort_button("sort_%s_name" % slot, slot, "name")
		for key: String in COLUMN_HINTS:
			var id := "sort_%s_%s" % [slot, key]
			var hint := _plain(GameSession.assets.localisation_source(COLUMN_HINTS[key]))
			if key == "stability":
				_sort_button(id, slot, "stability", hint)
			else:
				_disable(id, hint)
	_disable("sort_type", _loc("LAND_BATTLE"))
	_sort_button("sort_name", "battles", "name")
	_sort_button("sort_winloose", "battles", "losses")
	_sort_button("sort_score", "battles", "score_milli")
	_sort_button("sort_win", "battles", "won")
	_view.set_button_text("sort_type", _loc("LEDGER_TYPE"))
	_view.set_button_text("sort_score", _loc("LEDGER_SCORE"))
	_view.set_button_text("sort_win", _loc("RESULT"))
	_view.set_button_text("sort_winloose", _loss_text("").trim_suffix(":").trim_suffix("："))
	_view.set_text("BattlesHeader", _loc("Battles"))


func _sort_button(id: String, list: String, field: String, hint := "") -> void:
	var button := _view.get_control(id) as Button
	button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	if not hint.is_empty():
		button.tooltip_text = hint
	_view.bind_button(id, _sort_by.bind(list, field))


func _disable(id: String, title: String) -> void:
	_view.set_disabled(id, true)
	_view.set_tooltip(id, title + " · " + UNKNOWN)


func _sort_by(slot: String, field: String) -> void:
	var previous: Array = _sorts.get(slot, [])
	_sorts[slot] = [field, not (previous.size() == 2 and previous[0] == field and previous[1])]
	_bind_lists()


func _items(source: Array, slot: String) -> Array:
	var sort: Array = _sorts.get(slot, [])
	if sort.is_empty():
		return source
	var rows := source.duplicate()
	rows.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		var x: Variant = a[sort[0]]
		var y: Variant = b[sort[0]]
		if x is bool:
			x = int(x)
			y = int(y)
		return x < y if sort[1] else x > y)
	return rows


func _present(data: Dictionary) -> void:
	if data.is_empty():
		close()
		return
	_current = data
	_view.set_text("nameofwar", data.title)
	_view.set_text("startofwar", data.started_on)
	_view.set_text("war_goal_title", _loc("WAR_GOAL"))
	_view.set_text("war_goal", data.goal_name)
	var goal := _view.get_control("war_goal")
	goal.mouse_filter = Control.MOUSE_FILTER_PASS
	goal.tooltip_text = data.goal_name + (" · " + str(data.goal_province_name) if data.has("goal_province_name") else "")
	var cb := _view.get_control("war_cb_icon") as TextureRect
	var cb_kind: String = data.get("cb_kind", "")
	var sprite: String = CB_ART.get(cb_kind, "")
	# 原版在 nocasusbelli 时隐藏宣战理由图标，保留 No War Goal 文字。
	cb.texture = GameSession.ui_font_cache.inline_icon(sprite) if not sprite.is_empty() else null
	cb.visible = cb.texture != null
	cb.mouse_filter = Control.MOUSE_FILTER_PASS
	cb.tooltip_text = data.cb_name
	var tick_key := "WAR_OVERVIEW_TICKING_WARSCORE" if cb_kind == "no_cb" else "WAR_OVERVIEW_TICKING_WARSCORE_WG"
	var tick_tip := _plain(GameSession.assets.localisation_source(tick_key)
		.replace("$SCORE$", UNKNOWN).replace("$MORE$", UNKNOWN).replace("$GOAL|Y$", data.goal_name))
	_view.set_tooltip("ticking_war_score_icon", tick_tip)
	_view.set_tooltip("ticking_war_score", tick_tip)
	_view.set_disabled("goto_peace_view", not data.can_negotiate)
	_view.set_tooltip("goto_peace_view", _loc("PEACETITLE") if data.can_negotiate else data.peace_error)
	var score: int = data.score_milli
	var pointer := _view.get_control("waroverview_icon")
	var percent := _view.get_control("waroverview_value")
	pointer.position = Vector2(360.0 + 226.0 * clampf(float(score) / 100000.0, -1.0, 1.0), 422.0)
	percent.position = pointer.position + Vector2(0, 5)
	percent.size.x = pointer.size.x
	_view.set_text("waroverview_value", _score_rich(score))
	pointer.mouse_filter = Control.MOUSE_FILTER_PASS
	var occupation := _plain(GameSession.assets.localisation_source("ADM_SCORE_OCCUPATION")
		.replace("$VAL$", _percent(data.occupation_milli, true))).strip_edges()
	pointer.tooltip_text = "%s %s\n%s: %s\n%s" % [
		_loc("WARSCORECOLON"), _percent(score), _loc("Battles"), _percent(data.battle_milli, true), occupation]
	_bind_forces(OWN_SLOTS, data.our_forces)
	_bind_forces(ENEMY_SLOTS, data.enemy_forces)
	_bind_lists()


func _bind_lists() -> void:
	var friendly: Array = _current.attackers if _current.player_attacking else _current.defenders
	var enemy: Array = _current.defenders if _current.player_attacking else _current.attackers
	_view.bind_keyed_list("us", COUNTRY, _items(friendly, "us"), "tag", _country_row)
	_view.bind_keyed_list("them", COUNTRY, _items(enemy, "them"), "tag", _country_row)
	_view.bind_keyed_list("battles", BATTLE, _items(_current.battles, "battles"), "", _battle_row)


func _country_row(row: Control, item: Dictionary) -> void:
	var shield := _view.get_control_in(row, "shield") as Button
	var flag := _flags.get_flag(_directory, item.tag, "GFX_shield_small")
	if flag != null:
		var style := StyleBoxTexture.new()
		style.texture = flag
		for state: String in ["normal", "hover", "pressed", "disabled", "focus"]:
			shield.add_theme_stylebox_override(state, style)
		shield.size = flag.get_size()
	shield.focus_mode = Control.FOCUS_NONE
	shield.tooltip_text = "%s · %s\n%s: %d · %s: %d" % [item.name, _loc(ROLE_LABELS[item.role]),
		_loc("INFANTRY"), item.infantry, _loc("CAVALRY"), item.cavalry]
	_view.get_control_in(row, "leader").visible = item.role == "leader"
	_view.get_control_in(row, "no_peace").hide()
	_view.get_control_in(row, "no_demand").hide()
	_view.get_control_in(row, "no_full_ally").visible = item.role == "ally"
	_view.set_text_in_any(row, ["CountryName"], item.name)
	for key: String in COUNTRY_COLUMNS:
		_view.set_text_in_any(row, [key], str(item.get(COUNTRY_COLUMNS[key], UNKNOWN)))


func _battle_row(row: Control, battle: Dictionary) -> void:
	for child: Control in row.get_children():
		if not child.has_meta("war_battle_offset"):
			child.position.x += 68.0
			child.set_meta("war_battle_offset", true)
	var land := _view.get_control_in(row, "land_battle")
	land.position = Vector2(9, 0)
	land.size = Vector2(25, 26)
	_view.get_control_in(row, "naval_battle").hide()
	_view.set_text_in_any(row, ["BattleName"], "%s · %s" % [battle.on, battle.name])
	_view.set_text_in_any(row, ["Numbers"], "%s · %d" % [battle.loser, battle.losses])
	_view.set_text_in_any(row, ["battlescore"], _score_rich(battle.score_milli, true))
	_view.set_text_in_any(row, ["WinOrLoose"], GameSession.assets.localisation_source("WON" if battle.won else "LOST"))


func _align_forces(slots: Array, wells: Array) -> void:
	for index in slots.size():
		var label := _view.get_control(slots[index]) as RichTextLabel
		var well: Vector2 = wells[index if index < 7 else index - 7]
		label.position.x = well.x
		label.size.x = well.y - well.x
		label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		label.autowrap_mode = TextServer.AUTOWRAP_OFF


func _bind_forces(slots: Array, values: Dictionary) -> void:
	for index in FORCE_FIELDS.size():
		var field: String = FORCE_FIELDS[index]
		var amount: int = values.get(field, -1)
		var value := UNKNOWN if amount < 0 else str(amount)
		var display := "%dk" % floori(float(amount) / 1000.0) if amount >= 100000 else value
		var label := _view.get_control(slots[index])
		_view.set_text(slots[index], display)
		label.mouse_filter = Control.MOUSE_FILTER_PASS
		var key: String = FORCE_HELP[index]
		label.tooltip_text = _loss_text(value) if key == LOSSES else "%s: %s" % [_loc(key), value]


func _negotiate() -> void:
	if _current.get("can_negotiate", false):
		peace_requested.emit(_current.peace_target, selected_id)


static func _percent(milli: int, precise := false) -> String:
	return "%+.2f%%" % (float(milli) / 1000.0) if precise and milli != 0 else "%d%%" % roundi(float(milli) / 1000.0)


static func _score_rich(milli: int, precise := false) -> String:
	var color := "§G" if milli > 0 else ("§R" if milli < 0 else "")
	return color + _percent(milli, precise) + ("§!" if not color.is_empty() else "")


func _loc(key: String) -> String:
	return GameSession.assets.localise_eu4(key)


func _loss_text(value: String) -> String:
	return _loc(LOSSES).replace("$NUMBER$", value).strip_edges()


func _plain(source: String) -> String:
	var result := ""
	for segment: Dictionary in GameSession.assets.compile_rich_text(source):
		if segment.kind == "plain":
			result += segment.text
		elif segment.kind == "concept":
			result += segment.label
	return result
