# SPDX-License-Identifier: GPL-3.0-only
extends Control

const PROGRESS := preload("res://ui/runtime/ui_progress.gd")
const FIGURES := preload("res://scenes/map/fleet_figures.gd")
const CAMERA_MOTION := preload("res://scenes/map/camera_motion.gd")
const COUNTER := preload("res://scenes/map/army_counter.gd")
const NAVY_PARTS := ["unit_panel_bg", "unit_strength", "unit_panel_moral_bar", "holder_shield"]
const COMBAT_RELATIONS := {"own": 1, "ally": 2, "neutral": 3, "enemy": 4}

var map: ProvinceMapView
var fleets := {}
var _markers := {}
var _ui := UiRuntime.new()
var _flags: UiFlagCache
var _straits := preload("res://scenes/map/strait_marks.gd").new()

func setup(view: ProvinceMapView) -> void:
	map = view
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_flags = UiFlagCache.new(GameSession.assets)
	_straits.setup(view)
	_ui.responsive = true
	_ui.hide()
	add_child(_ui)
	_ui.open(GameSession.game_directory, "interface/mapicons.gui", GameSession.assets,
		GameSession.ui_font_cache, "navy_mapicon")
	_ui.layout_resolution_changed.connect(_reload_layout)
	refresh()

func _reload_layout(_resolution: Vector2) -> void:
	var retired: Array[Node] = []
	retired.assign(_markers.values())
	UiListController.retire_rows(retired)
	_markers.clear()
	if map != null: refresh()

func refresh() -> void:
	_straits.refresh()
	_sync_fleets(GameSession.backend.get_fleets())

func _sync_fleets(rows: Array) -> void:
	fleets.clear()
	var groups := {}
	for fleet: Dictionary in rows:
		fleets[fleet.id] = fleet
		var country := str(fleet.get("country", ""))
		if country.is_empty():
			country = GameSession.get_player_country()
		var key := [fleet.province, country, fleet.engaged]
		if not groups.has(key): groups[key] = []
		groups[key].append(fleet)
	var retired: Array[Node] = []
	for key in _markers.keys():
		if not groups.has(key):
			retired.append(_markers[key])
			_markers.erase(key)
	for key in groups:
		var engaged: bool = key[2]
		var badge: Control = _markers.get(key)
		if badge == null:
			badge = _make(key[0], key[1], engaged)
			_markers[key] = badge
		var group: Array = groups[key]
		group.sort_custom(func(a: Dictionary, b: Dictionary) -> bool: return a.id < b.id)
		badge.set_meta("fleets", group)
	UiListController.retire_rows(retired)
	update_selection()
	update_positions()

func _make(province: int, country: String, engaged: bool) -> Control:
	var holder := Control.new()
	holder.mouse_filter = Control.MOUSE_FILTER_IGNORE
	holder.set_meta("engaged", engaged)
	holder.set_meta("country", country)
	var shields: Array[Control] = []
	holder.set_meta("stack_shields", shields)
	add_child(holder)
	var button: BaseButton
	var shield_hit: BaseButton
	var template := "navy_combat_mapicon" if engaged else "navy_mapicon"
	var base := _ui.instance_template(template, holder) if _ui.view != null else null
	if base != null:
		if engaged:
			_ignore_mouse(base)
			button = _ui.view.get_control_in(base, "unit_panel_bg") as BaseButton
			var swords := _ui.view.get_control_in(base, "swords") as TextureRect
			var has_art := button != null and button.get_theme_stylebox("normal") is StyleBoxTexture
			if has_art and swords != null and swords.texture != null:
				holder.set_meta("base", base)
				button.mouse_filter = Control.MOUSE_FILTER_STOP
				for name in ["attackar_shield", "defender_shield"]:
					var shield := _ui.view.get_control_in(base, name) as BaseButton
					if shield != null:
						shield.focus_mode = Control.FOCUS_NONE
						shield.mouse_filter = Control.MOUSE_FILTER_STOP
						_bind_hit(shield, holder, province)
				for name in ["attacker_combat_modifier_strip", "defender_combat_modifier_strip",
						"attacker_leader_stars", "defender_leader_stars"]:
					var status := _ui.view.get_control_in(base, name) as Control
					if status != null:
						status.visible = false
			else:
				base.hide()
				button = null
		else:
			_ignore_mouse(base)
			var overflow: Control
			for child: Control in base.get_children():
				var slot := str(child.get_meta("eu4_name", ""))
				if slot.begins_with(COUNTER.STACK_ICON_PREFIX) and child.visible and child.has_meta("eu4_sprite_sheet"):
					if slot == COUNTER.STACK_OVERFLOW_ICON:
						overflow = child
					else:
						shields.append(child)
				if slot not in NAVY_PARTS:
					child.set_visible(false)
			button = _ui.view.get_control_in(base, "unit_panel_bg") as BaseButton
			var has_art := button != null and button.get_theme_stylebox("normal") is StyleBoxTexture
			if has_art:
				shields.sort_custom(func(a: Control, b: Control) -> bool:
					return str(a.get_meta("eu4_name")).get_slice("_", 2).to_int() < str(b.get_meta("eu4_name")).get_slice("_", 2).to_int())
				if overflow != null:
					holder.set_meta("stack_overflow", overflow)
				holder.set_meta("base", base)
				shield_hit = _ui.view.get_control_in(base, "holder_shield") as BaseButton
				if shield_hit != null:
					var sprite := str(shield_hit.get_meta("eu4_sprite"))
					var flag := _flags.bind_button(shield_hit, GameSession.game_directory, country, sprite)
					UiFlagCache.fit_host(shield_hit, flag)
			else:
				shields.clear()
				base.hide()
				button = null
	if button == null:
		button = Button.new()
		holder.add_child(button)
	button.set_meta("fleet_marker", true)
	holder.set_meta("hit", button)
	_bind_hit(button, holder, province)
	if shield_hit != null:
		shield_hit.mouse_filter = Control.MOUSE_FILTER_STOP
		holder.set_meta("shield_hit", shield_hit)
		_bind_hit(shield_hit, holder, province)
	return holder

func _ignore_mouse(node: Node) -> void:
	if node is Control:
		(node as Control).mouse_filter = Control.MOUSE_FILTER_IGNORE
	for child in node.get_children():
		_ignore_mouse(child)

func _present_combat(holder: Control, summary: Dictionary, tip: PackedStringArray) -> void:
	var base := holder.get_meta("base") as Control
	var opponent: Dictionary = summary.get("opponent", {})
	var attacker_country := str(summary.get("country", ""))
	var defender_country := str(opponent.get("country", ""))
	var attacker := _ui.view.get_control_in(base, "attackar_shield") as BaseButton
	var defender := _ui.view.get_control_in(base, "defender_shield") as BaseButton
	_present_shield(attacker, attacker_country)
	_present_shield(defender, defender_country)
	var attacker_relation := _ui.view.get_control_in(base, "unit_attacker_panel_relation") as Control
	if attacker_relation != null:
		_ui.view.set_control_frame(attacker_relation,
			int(COMBAT_RELATIONS.get(str(summary.get("stance", "own")), 3)))
	var defender_relation := _ui.view.get_control_in(base, "unit_defender_panel_relation") as Control
	if defender_relation != null:
		defender_relation.visible = not defender_country.is_empty()
		if not defender_country.is_empty():
			_ui.view.set_control_frame(defender_relation,
				int(COMBAT_RELATIONS.get(str(opponent.get("stance", "enemy")), 4)))
	_ui.view.set_text_in_any(base, ["attacker_unit_strength"], str(int(summary.get("ships", 0))))
	_ui.view.set_text_in_any(base, ["defender_unit_strength"],
		str(int(opponent.get("ships", 0))) if not defender_country.is_empty() else "")
	_present_morale(_ui.view.get_control_in(base, "attackar_panel_moral_bar") as TextureRect,
		float(summary.get("morale", 0.0)) * 100.0, true)
	_present_morale(_ui.view.get_control_in(base, "defender_panel_moral_bar") as TextureRect,
		float(opponent.get("morale", 0.0)) * 100.0, not defender_country.is_empty())
	var button := holder.get_meta("hit") as BaseButton
	if not opponent.is_empty():
		_set_tip(button, "%s\n%s" % ["\n".join(tip), GameText.label("NAVAL_BATTLE")])
	for shield in [attacker, defender]:
		if shield != null:
			_set_tip(shield, "%s\n%s" % ["\n".join(tip), GameText.label("NAVAL_BATTLE")])

func _present_shield(shield: BaseButton, country: String) -> void:
	if shield == null:
		return
	if country.is_empty():
		shield.visible = false
		return
	shield.visible = true
	if str(shield.get_meta("flag_country", "")) == country:
		return
	shield.set_meta("flag_country", country)
	var sprite := str(shield.get_meta("eu4_sprite"))
	var flag := _flags.bind_button(shield, GameSession.game_directory, country, sprite)
	UiFlagCache.fit_host(shield, flag)

func _set_tip(control: Control, text: String) -> void:
	if control != null:
		GameSession.ui_tooltip_manager.set_text_tooltip(control, text)

func _present_morale(meter: TextureRect, value: float, shown: bool) -> void:
	if meter == null:
		return
	if not shown:
		meter.visible = false
		return
	meter.visible = true
	var bar: TextureProgressBar = null
	if meter.has_meta("ui_progress_bar"):
		bar = meter.get_meta("ui_progress_bar") as TextureProgressBar
	if bar == null or not is_instance_valid(bar):
		bar = PROGRESS.attach(meter, _ui.font_cache)
		if bar == null:
			meter.visible = false
			return
		meter.set_meta("ui_progress_bar", bar)
	bar.max_value = 100.0
	bar.value = clampf(value, 0.0, 100.0)

func _bind_hit(hit: BaseButton, holder: Control, province: int) -> void:
	hit.focus_mode = Control.FOCUS_NONE
	hit.mouse_filter = Control.MOUSE_FILTER_STOP
	hit.set_meta("fleet_destination", province)
	hit.pressed.connect(_select.bind(holder))
	hit.gui_input.connect(func(event: InputEvent) -> void:
		if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_RIGHT:
			if map.selected_fleet != 0:
				if map._click_origin.is_finite():
					map._cancel_selection_box()
				elif not map._peace_map_active:
					var rows: Array = holder.get_meta("fleets")
					var ids := PackedInt64Array(rows.map(func(row: Dictionary) -> int: return row.id))
					if event.shift_pressed or not map.right_click_fleets(ids):
						map._right_click_province(province, event.shift_pressed)
				hit.accept_event()
		elif event is InputEventMouseMotion or (event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT):
			var in_map := map.get_global_transform_with_canvas().affine_inverse() * hit.get_global_transform_with_canvas()
			if map.handle_selection_input(event.xformed_by(in_map), null if map._diplomacy_map_active else hit):
				hit.accept_event())

func _select(holder: Control) -> void:
	var choices: Array = holder.get_meta("fleets")
	for fleet: Dictionary in choices:
		if fleet.id > map.selected_fleet:
			map.select_fleet(fleet.id)
			return
	map.select_fleet(choices[0].id)


## 返回与地图本地框选矩形相交的可见兵牌所代表的舰队。
func ids_in_rect(rect: Rect2) -> PackedInt64Array:
	var ids := PackedInt64Array()
	if map.zoom_level < FIGURES.NEAR_ZOOM or not is_visible_in_tree():
		return ids
	var from_canvas := map.get_global_transform_with_canvas().affine_inverse()
	for holder: Control in _markers.values():
		if not holder.visible:
			continue
		var panel := holder.get_meta("hit") as BaseButton
		var shield := holder.get_meta("shield_hit") as BaseButton if holder.has_meta("shield_hit") else null
		var overflow := holder.get_meta("stack_overflow") as Control if holder.has_meta("stack_overflow") else null
		var shields: Array[Control] = holder.get_meta("stack_shields")
		if not _hit_intersects(panel, from_canvas, rect) and not _hit_intersects(shield, from_canvas, rect) \
				and not _hit_intersects(overflow, from_canvas, rect) \
				and not shields.any(func(icon: Control) -> bool: return _hit_intersects(icon, from_canvas, rect)):
			continue
		for fleet: Dictionary in holder.get_meta("fleets"):
			ids.append(fleet.id)
	return ids


func _hit_intersects(hit: Control, from_canvas: Transform2D, rect: Rect2) -> bool:
	return hit != null and hit.visible and rect.intersects(
		from_canvas * hit.get_global_transform_with_canvas() * Rect2(Vector2.ZERO, hit.size))


func update_positions() -> void:
	_straits.update_fog()
	if map.zoom_level < FIGURES.NEAR_ZOOM or not map._draw_armies:
		for holder: Control in _markers.values():
			holder.hide()
		return
	# 原版声明给出基础尺寸，按镜头可用近景范围统一放大整张兵牌及其点击区。
	var span := map._unzoomed_span()
	var nearest := span / CAMERA_MOTION.span_for_height(map._camera_height_limits(span).x)
	var zoom_fraction := clampf((map.zoom_level - FIGURES.NEAR_ZOOM) / maxf(nearest - FIGURES.NEAR_ZOOM, 1.0), 0.0, 1.0)
	var factor := AppSettings.gui_scale * lerpf(1.0, 1.5, zoom_fraction)
	var screen := Rect2(Vector2.ZERO, map.size).grow(80.0 * factor)
	for holder: Control in _markers.values():
		var group: Array = holder.get_meta("fleets")
		var fleet: Dictionary = group[0]
		var local := map._fleet_figures.project_badge(fleet) if map._fleet_figures != null else map.project_marker(fleet.position)
		holder.visible = local.is_finite() and screen.has_point(local)
		if holder.visible:
			var panel := holder.get_meta("base") as Control if holder.has_meta("base") else holder.get_meta("hit") as Control
			holder.scale = Vector2.ONE * factor
			holder.position = local - Vector2(panel.position.x + panel.size.x * panel.scale.x * 0.5, 0.0) * factor


func update_selection() -> void:
	for holder: Control in _markers.values():
		var group: Array = holder.get_meta("fleets")
		var selected := group.filter(func(row: Dictionary) -> bool: return row.id in map.selected_fleets)
		var engaged: bool = holder.get_meta("engaged")
		var shown := group if engaged or selected.is_empty() else selected
		var ships := 0
		var morale := 0.0
		var tip := PackedStringArray()
		var opponent := {}
		for fleet: Dictionary in shown:
			ships += fleet.ships.size()
			for ship: Dictionary in fleet.ships:
				morale += float(ship.get("morale", 0))
			tip.append(tr("AUG_FLEET_MARKER_SUMMARY").format({"id": fleet.id, "ships": fleet.ships.size()}))
			if fleet.engaged: tip.append(tr("AUG_FLEET_MARKER_IN_COMBAT"))
			if fleet.retreating: tip.append(GameSession.assets.localise_eu4("UNIT_MOVEMENT_RETREATING"))
			if fleet.get("opponent") is Dictionary and opponent.is_empty():
				opponent = fleet.opponent
		var button := holder.get_meta("hit") as BaseButton
		var text := "\n".join(tip)
		_set_tip(button, text)
		if holder.has_meta("shield_hit"): _set_tip(holder.get_meta("shield_hit") as BaseButton, text)
		var base := holder.get_meta("base") as Control if holder.has_meta("base") else null
		var ratio := morale / maxf(float(ships) * 1000.0, 1.0)
		button.modulate = Color(1.3, 0.55, 0.45) if engaged and base == null \
			else (Color(1.2, 1.2, 0.8) if not selected.is_empty() else Color.WHITE)
		if base == null:
			button.text = "⚓ %d" % ships
		elif engaged:
			_present_combat(holder, {"ships": ships, "morale": ratio, "country": holder.get_meta("country"),
				"stance": str(group[0].get("stance", "own")), "opponent": opponent}, tip)
		else:
			_ui.view.set_text_in_any(base, ["unit_strength"], str(ships))
			_present_morale(_ui.view.get_control_in(base, "unit_panel_moral_bar") as TextureRect, ratio * 100.0, true)
			var shields: Array[Control] = holder.get_meta("stack_shields")
			var frames := COUNTER.stack_icon_frames(group, map.selected_fleets, shields.size())
			for slot in shields.size():
				var shield := shields[slot]
				shield.visible = slot < frames.size()
				if shield.visible:
					_ui.view.set_control_frame(shield, frames[slot])
			if holder.has_meta("stack_overflow"):
				var overflow := holder.get_meta("stack_overflow") as Control
				overflow.visible = frames.size() > shields.size()
				if overflow.visible:
					_ui.view.set_control_frame(overflow, frames[-1])


func _exit_tree() -> void:
	_straits.clear()
