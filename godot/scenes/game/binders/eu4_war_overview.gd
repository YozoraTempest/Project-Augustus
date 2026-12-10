# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal peace_requested(tag: String, war_id: int)

const MENUBAR := "interface/menubar.gui"
const OVERVIEW := "interface/waroverview.gui"
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const ITEM := "waroverview_shieldItem"
const SHIELD_WINDOW := "WarOverviewButtonWindow"
const SHIELD_LIST := "WarOverviewButtonList"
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
const SHIP_ICON_SLOTS := {"oursmall": "ourtrans_icon", "ourtrans": "oursmall_icon",
	"enemysmall": "enemytrans_icon", "enemytrans": "enemysmall_icon"}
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
var _shield_window: Control
var _shield_list: Control
var _shield_items: Dictionary
var _log_offset := Vector2.ZERO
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
var _panel_spec: Dictionary
var _score_rail: Rect2
var _score_plate: Rect2
var _score_value_width := 0.0


func setup(directory: String, backend: AugustusSession, dock: Control) -> void:
	_backend = backend
	_directory = directory
	_dock = dock
	_flags = UiFlagCache.new(GameSession.assets)
	GameSession.ui_font_cache.use_directory(directory)
	_hud = _mount(MENUBAR, "", _dock)
	if _hud != null:
		_shield_window = _hud.view.get_control(SHIELD_WINDOW)
		_shield_list = _hud.view.get_control(SHIELD_LIST)
	_overview = _mount(OVERVIEW, "waroverview", self)
	if _hud == null or _overview == null:
		return
	_panel = _overview.focus
	_view = _overview.view
	var bg := _view.get_control("waroverview_bg") as Button
	_panel.mouse_filter = Control.MOUSE_FILTER_STOP
	bg.mouse_filter = Control.MOUSE_FILTER_IGNORE
	bg.focus_mode = Control.FOCUS_NONE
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
	var tick := _view.get_control("ticking_war_score") as TextureRect
	var ticking := _view.get_control("ticking_war_score_icon")
	ticking.mouse_filter = Control.MOUSE_FILTER_PASS
	tick.mouse_filter = Control.MOUSE_FILTER_PASS
	_setup_score(bg)
	refresh(true)


func layout_hud(viewport_size: Vector2, gui_scale: float, right_edge: float) -> void:
	_viewport_size = viewport_size
	_hud_scale = gui_scale
	_dock_right = right_edge
	_layout_shields()
	if _panel == null:
		return
	_overview.set_layout_resolution(viewport_size)
	var art := _view.get_control("waroverview_bg")
	var factor := minf(AppSettings.gui_scale, minf(viewport_size.x / art.size.x, viewport_size.y / art.size.y))
	_overview.scale = Vector2.ONE * factor
	_overview.position = Layout.anchor_reference(UiBuilder.resolve_node_for_resolution(_panel_spec, viewport_size), viewport_size)
	if not _current.is_empty():
		_layout_score(_current.score_milli)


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
	document.roots = loaded.document.roots.filter(func(item: Dictionary) -> bool:
		return str(item.source_type).to_lower() == "positiontype")
	if window.is_empty():
		_mount_shield_branch(document)
	else:
		_panel_spec = document.templates[window]
		document.roots.append(_panel_spec)
	var runtime := UiRuntime.new()
	runtime.responsive = window.is_empty()
	parent.add_child(runtime)
	runtime.open_spec(document, GameSession.ui_font_cache)
	runtime.set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT)
	if not window.is_empty():
		runtime.show_window(window)
	return runtime


func _mount_shield_branch(document: Dictionary) -> void:
	var menubar: Dictionary = document.templates.get("menubar", {}).duplicate()
	if menubar.is_empty():
		return
	var shield_window := Layout.child(menubar, SHIELD_WINDOW).duplicate()
	if shield_window.is_empty():
		return
	var list := Layout.child(shield_window, SHIELD_LIST).duplicate()
	if list.is_empty():
		return
	_shield_items = list.layout.items
	# 条目保留模板原点；列表满时才按声明的宽度重叠。
	list.kind = "container"
	shield_window.children = [list]
	menubar.children = [shield_window]
	document.roots.append(menubar)


func _reconcile_shields(wars: Array) -> void:
	var next := {}
	for war: Dictionary in wars:
		var id: int = war.id
		var shield: Control = _shields.get(id)
		if shield == null:
			shield = _hud.instance_template(ITEM, _shield_list if _shield_list != null else _dock)
			var button := _hud.view.get_control_in(shield, "button_war_overview_item") as Button
			button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
			button.pressed.connect(open_war.bind(id))
			# 盾的点击区也覆盖底部的分数，HUD 其余区域仍让地图处理。
			var progress := _hud.view.get_control_in(shield, "progress") as RichTextLabel
			_single_line(progress)
			var slot := Layout.child(_hud._template_specs[ITEM], "progress")
			if progress.horizontal_alignment == HORIZONTAL_ALIGNMENT_CENTER and button.size.x > 0.0:
				# 缎带比声明的字盒宽；把左右留白保持相等，字盒原点仍沿用 menubar。
				progress.size.x += button.size.x - Layout.point(slot.layout.mode.max_size).x
			var enthusiasm := _hud.view.get_control_in(shield, "war_enthusiasm_icon")
			enthusiasm.material = GameSession.ui_feedback.disabled_material()
		var emblem := _hud.view.get_control_in(shield, "waroverview_icon") as TextureRect
		var frame := _hud.view.get_control_in(shield, "button_war_overview_item") as Button
		emblem.texture = _flags.get_flag(_directory, war.target, emblem.get_meta("eu4_sprite"))
		Layout.fit_intrinsic_art(emblem, emblem.texture)
		frame.tooltip_text = "%s · %s\n%s %s\n%s %s" % [war.title, war.target_name, _loc("WARSCORECOLON"),
			_percent(war.score_milli), _loc("WAR_ENTHUSIASM").strip_edges(), UNKNOWN]
		_set_score(_hud.view.get_control_in(shield, "progress"), war.score_milli, false, "Y")
		next[id] = shield
	for id: int in _shields:
		if not next.has(id):
			_shields[id].free()
	_shields = next
	_layout_shields()


func _layout_shields() -> void:
	if _dock == null or _shields.is_empty():
		return
	var definition := _hud.top_level_template(ITEM)
	var step := definition.size.x
	var count := _shields.size()
	var start := 0.0
	if _shield_list != null:
		_hud.fit_window(_viewport_size, _hud_scale)
		# 消息日志关闭时，盾牌窗口停在原版声明的关闭端点，但仍保持可见。
		var hidden: Variant = _shield_window.get_meta("eu4_hide_position", null)
		var offset := Layout.point(hidden) - Layout.point(_shield_window.get_meta("eu4_show_position")) if hidden != null else Vector2.ZERO
		_shield_window.position += offset - _log_offset
		_log_offset = offset
		if count > 1:
			step = minf(step + float(_shield_items.spacing), (_shield_list.size.x - step) / (count - 1))
		var empty := _shield_list.size.x - definition.size.x - step * (count - 1)
		match str(_shield_items.alignment):
			"right": start = empty
			"left": start = 0.0
			_: start = empty * 0.5
		start += step * (count - 1)
	else:
		var offset := Vector2(_dock_right - _viewport_size.x, -definition.size.y)
		var factor := minf(_hud_scale, _viewport_size.x / maxf(1.0, step * (count - 1) - offset.x))
		_dock.scale = Vector2.ONE * factor
		_dock.position = _viewport_size + offset * factor
	for row: Control in _shields.values():
		row.position.x = definition.position.x + start
		start -= step


func _setup_lists() -> void:
	var battles := _view.get_control("battles") as ScrollContainer
	var battle_inset := 0.0
	# 战斗行的类型和名称列在列表原点左侧。将 Godot 的裁剪边扩到左侧列，条目仍用原声明坐标。
	for child: Control in _overview.top_level_template(BATTLE).get_children():
		battle_inset = maxf(battle_inset, -child.get_rect().position.x)
	battles.position.x -= battle_inset
	battles.size.x += battle_inset
	for slot: String in ["us", "them", "battles"]:
		var template := _overview.top_level_template(BATTLE if slot == "battles" else COUNTRY)
		template.custom_minimum_size.y = template.size.y
		for child: Control in template.get_children():
			if child is RichTextLabel:
				_single_line(child)
			if slot == "battles":
				child.position.x += battle_inset
	var name := _overview.find_named("BattleName", _overview.top_level_template(BATTLE)) as RichTextLabel
	var spec := Layout.child(_overview._template_specs[BATTLE], "BattleName")
	var extra := maxf(0.0, name.size.x - Layout.point(spec.layout.mode.max_size).x)
	name.position.x += extra * 0.5
	name.size.x -= extra
	for slot: String in ["us", "them"]:
		_sort_button("sort_%s_name" % slot, slot, "name")
		for key: String in COLUMN_HINTS:
			var id := "sort_%s_%s" % [slot, key]
			var hint := _plain(GameSession.assets.localisation_source(COLUMN_HINTS[key]))
			if key in ["war_exhaustion", "stability"]:
				_sort_button(id, slot, "exhaustion" if key == "war_exhaustion" else key, hint)
			else:
				_disable(id, hint)
	_sort_button("sort_type", "battles", "kind")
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
	_layout_score(score)
	_set_score(_view.get_control("waroverview_value"), score)
	pointer.mouse_filter = Control.MOUSE_FILTER_PASS
	var occupation := _plain(GameSession.assets.localisation_source("ADM_SCORE_OCCUPATION")
		.replace("$VAL$", _percent(data.occupation_milli, true))).strip_edges()
	pointer.tooltip_text = "%s %s\n%s: %s\n%s" % [
		_loc("WARSCORECOLON"), _percent(score), _loc("Battles"), _percent(data.battle_milli, true), occupation]
	_bind_forces(OWN_SLOTS, data.our_forces)
	_bind_forces(ENEMY_SLOTS, data.enemy_forces)
	_bind_lists()


func _setup_score(background: Button) -> void:
	var pointer := _view.get_control("waroverview_icon") as TextureRect
	var value := _view.get_control("waroverview_value") as RichTextLabel
	_single_line(value)
	_score_value_width = value.size.x
	var first := pointer.get_rect().get_center()
	_score_rail = Rect2(first, Vector2((background.get_rect().get_center().x - first.x) * 2.0, 0.0))
	_score_plate = Rect2(Vector2.ZERO, pointer.size)
	var style := background.get_theme_stylebox("normal") as StyleBoxTexture
	if style != null and style.texture != null:
		var image := style.texture.get_image()
		var ratio := background.size / Vector2(image.get_size())
		var probe := Vector2i((first - background.position) / ratio)
		probe.x = image.get_width() / 2
		# 轨道画在底图上：在声明的指示器附近找到金色轨道的格线。
		var rows := _score_span(image, probe, Vector2i.DOWN, true)
		if rows.y > rows.x:
			probe.y = rows.x
			var columns := _score_span(image, probe, Vector2i.RIGHT, true)
			if columns.y > columns.x:
				var start := Vector2(columns.x + 0.5, rows.x)
				var extent := Vector2(columns.y - columns.x - 1.0, rows.y - rows.x)
				_score_rail = Rect2(background.position + start * ratio, extent * ratio)
	if pointer.texture != null:
		var image := pointer.texture.get_image()
		var middle := image.get_size() / 2
		var rows := _score_span(image, middle, Vector2i.DOWN, false)
		var columns := _score_span(image, middle, Vector2i.RIGHT, false)
		if rows.y > rows.x and columns.y > columns.x:
			var ratio := pointer.size / Vector2(image.get_size())
			_score_plate = Rect2(Vector2(columns.x, rows.x) * ratio,
				Vector2(columns.y - columns.x, rows.y - rows.x) * ratio)


static func _score_span(image: Image, point: Vector2i, step: Vector2i, gold: bool) -> Vector2i:
	if not _score_pixel(image, point, gold):
		return Vector2i.ZERO
	var first := point
	var last := point + step
	while _score_pixel(image, first - step, gold):
		first -= step
	while _score_pixel(image, last, gold):
		last += step
	return Vector2i(first.x, last.x) if step.x else Vector2i(first.y, last.y)


static func _score_pixel(image: Image, point: Vector2i, gold: bool) -> bool:
	if not Rect2i(Vector2i.ZERO, image.get_size()).has_point(point):
		return false
	var color := image.get_pixelv(point)
	return color.a > 0.0 and (minf(color.r, color.g) > color.b if gold else minf(color.g, color.b) > color.r)


func _layout_score(score: int) -> void:
	var pointer := _view.get_control("waroverview_icon")
	var value := _view.get_control("waroverview_value") as RichTextLabel
	var fraction := (clampf(float(score) / 100000.0, -1.0, 1.0) + 1.0) * 0.5
	var axis := Vector2(lerpf(_score_rail.position.x, _score_rail.end.x, fraction), _score_rail.get_center().y)
	pointer.position = axis - _score_plate.get_center()
	var text := _percent(score)
	var advance := _text_width(value, text)
	value.size.x = maxf(_score_value_width, advance)
	var font := value.get_theme_font("normal_font")
	var face := value.get_theme_font_size("normal_font_size")
	var start := 0.0
	match value.horizontal_alignment:
		HORIZONTAL_ALIGNMENT_CENTER: start = (value.size.x - advance) * 0.5
		HORIZONTAL_ALIGNMENT_RIGHT: start = value.size.x - advance
	var ink := Rect2(start, 0, advance, font.get_height(face))
	if font is FontFile and font.has_meta("eu4_face"):
		ink = _score_glyphs(font, face, text, start)
	# 字体行盒有基线留白；对齐墨迹本身，并给最长的百分数留出框内边距。
	var available := (_score_plate.size - Vector2(2, 2)).max(Vector2.ONE)
	var fit := minf(1.0, minf(available.x / ink.size.x, available.y / ink.size.y))
	value.scale = Vector2.ONE * fit
	value.position = axis - ink.get_center() * fit


static func _score_glyphs(font: FontFile, face: int, text: String, start: float) -> Rect2:
	var bounds := Rect2()
	var cache := Vector2i(face, 0)
	var pen := Vector2(start, font.get_ascent(face))
	for index in text.length():
		var glyph := font.get_glyph_index(face, text.unicode_at(index), 0)
		var shape := Rect2(pen + font.get_glyph_offset(0, cache, glyph), font.get_glyph_size(0, cache, glyph))
		bounds = bounds.merge(shape) if bounds.has_area() else shape
		pen.x += font.get_glyph_advance(0, face, glyph).x
	return bounds


func _bind_lists() -> void:
	var friendly: Array = _current.attackers if _current.player_attacking else _current.defenders
	var enemy: Array = _current.defenders if _current.player_attacking else _current.attackers
	_view.bind_keyed_list("us", COUNTRY, _items(friendly, "us"), "tag", _country_row)
	_view.bind_keyed_list("them", COUNTRY, _items(enemy, "them"), "tag", _country_row)
	_view.bind_keyed_list("battles", BATTLE, _items(_current.battles, "battles"), "", _battle_row)


func _country_row(row: Control, item: Dictionary) -> void:
	var shield := _view.get_control_in(row, "shield") as Button
	var flag := _flags.get_flag(_directory, item.tag, shield.get_meta("eu4_sprite"))
	if flag != null:
		var style := StyleBoxTexture.new()
		style.texture = flag
		for state: String in ["normal", "hover", "pressed", "disabled", "focus"]:
			shield.add_theme_stylebox_override(state, style)
		Layout.fit_intrinsic_art(shield, flag)
	shield.focus_mode = Control.FOCUS_NONE
	shield.tooltip_text = "%s · %s\n%s: %d · %s: %d" % [item.name, _loc(ROLE_LABELS[item.role]),
		_loc("INFANTRY"), item.infantry, _loc("CAVALRY"), item.cavalry]
	_view.get_control_in(row, "leader").visible = item.role == "leader"
	_view.get_control_in(row, "no_peace").hide()
	_view.get_control_in(row, "no_demand").hide()
	_view.get_control_in(row, "no_full_ally").visible = item.role == "ally"
	var name := _view.get_control_in(row, "CountryName") as RichTextLabel
	_bind_line(name, item.name, item.name)
	for key: String in COUNTRY_COLUMNS:
		var amount: Variant = item.get(COUNTRY_COLUMNS[key])
		var text := "" if amount == null else ("%.1f" % float(amount) if key == "warExhaustionValue" else str(amount))
		_view.set_text_in_any(row, [key], text)


func _battle_row(row: Control, battle: Dictionary) -> void:
	var naval: bool = battle.kind == "naval"
	_view.get_control_in(row, "land_battle").visible = not naval
	_view.get_control_in(row, "naval_battle").visible = naval
	var name := _view.get_control_in(row, "BattleName") as RichTextLabel
	var detail := "%s · %s" % [battle.on, battle.name]
	_bind_line(name, detail if _text_width(name, detail) <= name.size.x else battle.name, detail)
	_view.set_text_in_any(row, ["Numbers"], "%s · %d" % [battle.loser, battle.losses])
	_set_score(_view.get_control_in(row, "battlescore"), battle.score_milli, true)
	_view.set_text_in_any(row, ["WinOrLoose"], GameSession.assets.localisation_source("WON" if battle.won else "LOST"))


func _bind_forces(slots: Array, values: Dictionary) -> void:
	for index in FORCE_FIELDS.size():
		var slot: String = slots[index]
		var amount: int = values.get(FORCE_FIELDS[index], -1)
		var value := UNKNOWN if amount < 0 else str(amount)
		var label := _view.get_control(slot) as RichTextLabel
		_single_line(label)
		var display := "" if amount < 0 else value
		if amount >= 1000 and _text_width(label, display) > label.size.x:
			display = "%dk" % floori(float(amount) / 1000.0)
		if amount >= 1000000 and _text_width(label, display) > label.size.x:
			display = "%dM" % floori(float(amount) / 1000000.0)
		var key: String = FORCE_HELP[index]
		var tip := _loss_text(value) if key == LOSSES else "%s: %s" % [_loc(key), value]
		_bind_line(label, display, tip)
		# 原版轻型船和运输船的图标名写反，实际船型由 GFX 的帧区分。
		var icon := _view.get_control(SHIP_ICON_SLOTS.get(slot, slot + "_icon"))
		icon.mouse_filter = Control.MOUSE_FILTER_PASS
		icon.tooltip_text = tip


static func _single_line(label: RichTextLabel) -> void:
	label.autowrap_mode = TextServer.AUTOWRAP_OFF
	label.clip_contents = true


static func _text_width(label: RichTextLabel, text: String) -> float:
	return label.get_theme_font("normal_font").get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT,
		-1.0, label.get_theme_font_size("normal_font_size")).x


func _bind_line(label: RichTextLabel, text: String, tip: String) -> void:
	if _text_width(label, text) > label.size.x:
		while not text.is_empty() and _text_width(label, text + "...") > label.size.x:
			text = text.left(-1)
		text += "..."
	UiRichText.set_source(label, text, GameSession.ui_font_cache)
	label.tooltip_text = tip
	label.mouse_filter = Control.MOUSE_FILTER_PASS


func _negotiate() -> void:
	if _current.get("can_negotiate", false):
		peace_requested.emit(_current.peace_target, selected_id)


static func _percent(milli: int, precise := false) -> String:
	return "%+.2f%%" % (float(milli) / 1000.0) if precise and milli != 0 else "%d%%" % roundi(float(milli) / 1000.0)


func _set_score(label: RichTextLabel, milli: int, precise := false, neutral := "") -> void:
	var key := "G" if milli > 0 else ("R" if milli < 0 else neutral)
	var palette: Dictionary = label.get_theme_font("normal_font").get_meta("eu4_text_colors", {})
	var color := str(palette.get(key, ""))
	var text := _percent(milli, precise)
	if color.is_empty():
		label.remove_theme_color_override("default_color")
		if not key.is_empty():
			text = "§%s%s§!" % [key, text]
	else:
		label.add_theme_color_override("default_color", Color(color))
	UiRichText.set_source(label, text, GameSession.ui_font_cache)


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
