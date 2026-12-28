# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested
signal highlight_provinces_changed(ids: PackedInt64Array)
signal mission_center_requested(province: int)

const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const WINDOW := "countrymissionsview"
const GRID := "countrymissionsview_missions_gridbox"
const LIST := GRID + "_listbox"
const ENTRY := "countrymissionsview_missions_entry"
const BUTTON := "mission_entry_button"
const CONDITIONS := "mission_entry_conditions_button"
const REWARDS := "mission_entry_rewards"
const ARROWS := ["arrow_half_top", "arrow_half_bottom_center", "arrow_half_bottom_left",
	"arrow_half_bottom_right", "skip_tier", "skip_slot", "left_branch_out", "right_branch_in",
	"right_branch_out", "left_branch_in"]
const DIRTY := (
	AugustusSession.DIRTY_MISSIONS | AugustusSession.DIRTY_MAP_CONTROL | AugustusSession.DIRTY_DIPLOMACY |
	AugustusSession.DIRTY_PROVINCE_ECO | AugustusSession.DIRTY_INSTITUTIONS |
	AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_MONARCH_PWR |
	AugustusSession.DIRTY_MILITARY | AugustusSession.DIRTY_TREASURY | AugustusSession.DIRTY_SCRIPT
)

var _runtime := UiRuntime.new()
var _grid: GridContainer
var _cells: Array = []
var _list: ScrollContainer
var _grid_top := 0.0
var _window := Vector2i(-1, -1)
var _flags: UiFlagCache
var _directory: String
var _hovered: Control
var _highlighted := PackedInt64Array()


func setup(directory: String, origin: Vector2) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_runtime)
	_directory = directory
	if not directory.is_empty():
		var loaded := GameSession.assets.load_ui_document(directory, "interface/countrymissionsview.gui")
		if loaded.ok and loaded.document.templates.has_all([WINDOW, LIST + "_entry", ENTRY]):
			_mount(loaded.document, origin)
	if _grid == null:
		_runtime.open_spec(UiSpec.document("missions", [UiSpec.panel("fallback", {}, [
			UiSpec.text("window_title", {"text": GameSession.assets.localise_eu4("HEADER_MISSIONS")}),
			UiSpec.list(LIST, {"min_size": Vector2(440, 300)}),
			UiSpec.button("close_button", {"text": tr("AUG_SCRIPT_CLOSE")}),
		])], {ENTRY: UiSpec.button(BUTTON)}))
		size = _runtime.view.get_control("fallback").get_combined_minimum_size()
	_runtime.view.bind_button("close_button", close_requested.emit)
	_runtime.view.set_tooltip("close_button", GameSession.assets.localise_eu4("CLOSE"))
	visibility_changed.connect(clear_highlight)
	_runtime.watch_refresh(self, self, _matches, _refresh)


func _mount(source: Dictionary, origin: Vector2) -> void:
	var document := source.duplicate()
	var window: Dictionary = source.templates[WINDOW].duplicate(true)
	var grid_row: Dictionary = source.templates[LIST + "_entry"].duplicate(true)
	# The grid row is stationary inside the list, not the animated country window.
	grid_row.layout.mode.show_position = null
	document.templates = source.templates.duplicate()
	document.templates[LIST + "_entry"] = grid_row
	Layout.shift(window, -origin)
	document.roots = UiBuilder.direct_markers(source.roots).values() + [window]
	document.coordinate_space = "baseline_1080"
	GameSession.ui_font_cache.use_directory(_directory)
	_runtime.repeated_templates = PackedStringArray([ENTRY])
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_runtime.show_window(WINDOW)
	var view := _runtime.view
	var art := view.get_control("domesticpanel_bg") as TextureRect
	if art == null or art.texture == null:
		return
	for child in _runtime.focus.get_children():
		var key := str(child.get_meta("eu4_name", ""))
		if key.begins_with("select_current_branch_batch_") or key.begins_with("preview_branch_batch_") or key == "countrymissionsview_country_list":
			child.hide()
	var host := view.mount_clipped_list_template(LIST + "_entry", LIST)
	_grid = view.get_control_in(host, GRID) as GridContainer
	_list = view.get_control(LIST)
	_grid_top = _grid.position.y
	_list.get_v_scroll_bar().value_changed.connect(_draw_tiers)
	_list.resized.connect(_draw_tiers)
	_flags = UiFlagCache.new(GameSession.assets)
	art.mouse_filter = Control.MOUSE_FILTER_STOP
	get_viewport().size_changed.connect(_fit.bind(art))
	_fit(art)


func _fit(art: TextureRect) -> void:
	var extra := 0.0
	var suffix := ""
	for band in ["huge", "large"]:
		var marker := _runtime.position_marker(WINDOW + "_scaling_%s_min_inc" % band)
		if get_viewport_rect().size.y >= marker.x:
			extra = marker.y
			suffix = "_" + band
			break
	var list := _runtime.view.get_control(LIST)
	if list.get_meta("ui_declared_layout").layout.responsive_rules.is_empty():
		list.size.y = list.get_meta("eu4_box").y + extra
	if art.get_meta("ui_declared_layout").layout.responsive_rules.is_empty():
		var base: String = art.get_meta("eu4_sprite")
		var texture := _runtime.font_cache.texture_for(base + suffix)
		art.texture = texture if texture != null else _runtime.font_cache.texture_for(base)
		Layout.fit_intrinsic_art(art, art.texture)
	size = (_runtime.focus.position + art.get_rect().end).max(art.size)


## 滚动范围覆盖整张任务树；只挂载可见层及上下相接的箭头。
func _draw_tiers(_offset := 0.0) -> void:
	if _cells.is_empty():
		return
	var slot: Vector2 = _grid.get_meta("ui_grid_slot_size")
	var gap := _grid.get_theme_constant("v_separation")
	var stride := slot.y + gap
	var count := ceili(float(_cells.size()) / _grid.columns)
	var first := 0
	var end := count
	if stride > 0.0:
		var top := _list.get_v_scroll_bar().value - _grid_top
		first = clampi(floori(top / stride) - 1, 0, count - 1)
		end = clampi(ceili((top + _list.size.y) / stride) + 1, first + 1, count)
	if _window == Vector2i(first, end):
		return
	_window = Vector2i(first, end)
	_grid.position.y = _grid_top + first * stride
	_runtime.view.bind_grid(GRID, ENTRY, _cells.slice(first * _grid.columns, end * _grid.columns),
		"cell", _bind_cell, _read_cell)
	var host := _grid.get_parent() as Control
	host.custom_minimum_size.y = _grid_top + (stride * count - gap if stride > 0.0 else _grid.get_combined_minimum_size().y)


func motion_definition() -> Control:
	return _runtime.focus if _grid != null else null


func _matches(change: Dictionary) -> bool:
	return change.reset or (change.domains & DIRTY) != 0


func _refresh(_change: Dictionary) -> void:
	GameSession.ui_refresh.reads.read_source(self, self, GameSession.session.read_country_missions, _present)


func _present(model: Dictionary) -> void:
	var missions: Array = model.get("missions", [])
	if _grid == null:
		_runtime.view.bind_keyed_list(LIST, ENTRY, missions, "mission_id", _bind_fallback)
	else:
		var nodes := {}
		var country := GameSession.get_player_country()
		var last := 0
		for mission: Dictionary in missions:
			nodes[Vector2i(mission.slot, mission.position)] = mission
			last = maxi(last, mission.position)
		var cells := []
		for tier in range(1, last + 1):
			for slot in range(1, _grid.columns + 1):
				var cell := Vector2i(slot, tier)
				var mission: Dictionary = nodes.get(cell, {})
				var arrows: PackedStringArray = model.connections.get(cell, PackedStringArray())
				cells.append({"cell": cell, "mission": mission, "arrows": arrows,
					"_ver": [mission, arrows, country]})
		_cells = cells
		_window = Vector2i(-1, -1)
		if _cells.is_empty():
			_runtime.view.bind_grid(GRID, ENTRY, [], "cell", _bind_cell)
			_grid.get_parent().custom_minimum_size.y = _grid_top
		else:
			_draw_tiers()
	if is_instance_valid(_hovered):
		if _hovered.is_visible_in_tree():
			_highlight(_hovered)
		else:
			clear_highlight()


static func _read_cell(source: Dictionary) -> Dictionary:
	var item := source.duplicate()
	var mission: Dictionary = item.mission
	var links := {}
	for arrow: String in ARROWS:
		links[arrow] = arrow in item.arrows
	item.links = links
	if not mission.is_empty():
		item.locked = mission.status == "prerequisite"
		item.completed = mission.status == "completed"
		item.reward_frame = 3 if item.completed else (2 if mission.can_complete else 1)
	return item


func _bind_cell(row: Control, item: Dictionary, _fresh: bool) -> void:
	var view := _row_view(row)
	var mission: Dictionary = item.mission
	for child in row.get_children():
		var key: String = child.get_meta("eu4_name", "")
		child.visible = item.links.get(key, not mission.is_empty())
	if mission.is_empty():
		return
	view.set_text("mission_title", mission.title)
	var locked: bool = item.locked
	var icon := view.get_control("mission_icon") as TextureRect
	icon.texture = _runtime.font_cache.texture_for(mission.art_key)
	icon.material = GameSession.ui_feedback.disabled_material() if locked or mission.branching else null
	Layout.fit_intrinsic_art(icon, icon.texture)
	var shield := view.get_control("country_icon") as TextureRect
	shield.visible = mission.has_country_shield
	if shield.visible:
		shield.texture = _flags.get_flag(_directory, GameSession.get_player_country(), shield.get_meta("eu4_sprite"))
		Layout.fit_intrinsic_art(shield, shield.texture)
	var completed: bool = item.completed
	var frame := view.get_control("mission_entry_icon") as TextureRect
	frame.visible = not completed
	var base: String = frame.get_meta("eu4_sprite")
	# The banner marks tree progression; the reward glow and button mark eligibility to claim.
	frame.texture = _runtime.font_cache.texture_for(base + "_locked" if locked else base)
	var button := view.get_control(BUTTON) as BaseButton
	button.self_modulate = Color.WHITE if completed else Color.TRANSPARENT
	view.set_visible("mission_entry_rewards_glow", mission.can_complete)
	view.set_sprite_frame(REWARDS, item.reward_frame)
	view.set_visible("mission_entry_conditions", false)
	_bind_action(view, button, mission)
	_bind_hover(view, CONDITIONS, mission, "mission.conditions")
	_bind_hover(view, REWARDS, mission, "mission.rewards")
	var conditions := view.get_control(CONDITIONS) as BaseButton
	if not conditions.pressed.is_connected(_center_targets.bind(conditions)):
		conditions.pressed.connect(_center_targets.bind(conditions))


func _row_view(row: Control) -> UiView:
	if not row.has_meta("mission_view"):
		row.set_meta("mission_view", UiView.new(row, null, _runtime))
	return row.get_meta("mission_view")


func _bind_fallback(button: BaseButton, mission: Dictionary, _fresh: bool) -> void:
	button.text = mission.title
	_bind_action(_row_view(button), button, mission)


func _bind_action(view: UiView, button: BaseButton, mission: Dictionary) -> void:
	button.disabled = not mission.can_complete
	if not button.pressed.is_connected(_claim.bind(button)):
		button.pressed.connect(_claim.bind(button))
	_bind_hover(view, BUTTON, mission, "mission.details")


func _bind_hover(view: UiView, name: String, mission: Dictionary, tooltip_id: String) -> void:
	var control := view.get_control(name)
	control.set_meta("mission_id", mission.mission_id)
	control.set_meta("has_targets", mission.has_targets)
	view.set_tooltip_ref(name, tooltip_id, {"id": mission.mission_id})
	if not control.mouse_entered.is_connected(_highlight.bind(control)):
		control.mouse_entered.connect(_highlight.bind(control))
		control.mouse_exited.connect(_leave.bind(control))


func _claim(button: BaseButton) -> void:
	var result := await GameSession.dispatch_command("complete_mission", {"mission_id": button.get_meta("mission_id")})
	if result.ok: GameSession.ui_feedback.play_cue("complete_mission")


func _highlight(control: Control) -> void:
	_hovered = control
	var ids := PackedInt64Array()
	if control.get_meta("has_targets"):
		ids = GameSession.session.get_mission_highlight_provinces(control.get_meta("mission_id"))
	if _highlighted != ids:
		_highlighted = ids
		highlight_provinces_changed.emit(_highlighted)


func _center_targets(control: Control) -> void:
	if _hovered != control:
		_highlight(control)
	if not _highlighted.is_empty():
		mission_center_requested.emit(_highlighted[0])


func _leave(control: Control) -> void:
	if _hovered == control:
		clear_highlight()


func clear_highlight() -> void:
	_hovered = null
	if not _highlighted.is_empty():
		_highlighted = PackedInt64Array()
		highlight_provinces_changed.emit(_highlighted)
