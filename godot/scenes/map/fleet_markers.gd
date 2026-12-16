# SPDX-License-Identifier: GPL-3.0-only
extends Control

const PROGRESS := preload("res://ui/runtime/ui_progress.gd")
const NAVY_PARTS := ["unit_panel_bg", "unit_strength", "holder_shield", "connected_to_ship"]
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
		var key := [fleet.province, fleet.get("next", 0), country]
		if not groups.has(key): groups[key] = []
		groups[key].append(fleet)
	var retired: Array[Node] = []
	for key in _markers.keys():
		if not groups.has(key):
			retired.append(_markers[key])
			_markers.erase(key)
	for key in groups:
		var engaged: bool = groups[key].any(func(fleet: Dictionary) -> bool: return fleet.engaged)
		var badge: Control = _markers.get(key)
		if badge == null or badge.get_meta("engaged") != engaged:
			if badge != null:
				retired.append(badge)
			badge = _make(key[0], key[2], engaged)
			_markers[key] = badge
		var ships := 0
		var morale := 0.0
		var tip := PackedStringArray()
		var opponent := {}
		for fleet: Dictionary in groups[key]:
			ships += fleet.ships.size()
			for ship: Dictionary in fleet.ships:
				morale += float(ship.get("morale", 0))
			tip.append(tr("AUG_FLEET_MARKER_SUMMARY").format({"id": fleet.id, "ships": fleet.ships.size()}))
			if fleet.engaged: tip.append(tr("AUG_FLEET_MARKER_IN_COMBAT"))
			if fleet.retreating: tip.append(GameSession.assets.localise_eu4("UNIT_MOVEMENT_RETREATING"))
			if fleet.get("opponent") is Dictionary and opponent.is_empty():
				opponent = fleet.opponent
		var summary := {
			"ships": ships,
			"morale": morale / maxf(float(ships) * 1000.0, 1.0),
			"country": key[2],
			"stance": str(groups[key][0].get("stance", "own")),
			"opponent": opponent,
		}
		badge.set_meta("fleets", groups[key])
		badge.set_meta("summary", summary)
		var button := badge.get_meta("hit") as BaseButton
		_set_tip(button, "\n".join(tip))
		if badge.has_meta("shield_hit"): _set_tip(badge.get_meta("shield_hit") as BaseButton, "\n".join(tip))
		var base := badge.get_meta("base") as Control if badge.has_meta("base") else null
		if engaged:
			if base != null:
				_present_combat(badge, summary, tip)
		elif base != null:
			_ui.view.set_text_in_any(base, ["unit_strength"], str(ships))
		else:
			button.text = "⚓ %d" % ships
	UiListController.retire_rows(retired)
	update_positions()

func _make(province: int, country: String, engaged: bool) -> Control:
	var holder := Control.new()
	holder.mouse_filter = Control.MOUSE_FILTER_IGNORE
	holder.set_meta("engaged", engaged)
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
				holder.set_meta("stock_battle", true)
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
			for child: Control in base.get_children():
				if child.get_meta("eu4_name", "") not in NAVY_PARTS:
					child.set_visible(false)
			button = _ui.view.get_control_in(base, "unit_panel_bg") as BaseButton
			var has_art := button != null and button.get_theme_stylebox("normal") is StyleBoxTexture
			if has_art:
				holder.set_meta("base", base)
				holder.set_meta("stock_battle", false)
				shield_hit = _ui.view.get_control_in(base, "holder_shield") as BaseButton
				if shield_hit != null:
					var sprite := str(shield_hit.get_meta("eu4_sprite"))
					var flag := _flags.bind_button(shield_hit, GameSession.game_directory, country, sprite)
					UiFlagCache.fit_host(shield_hit, flag)
			else:
				base.hide()
				button = null
	if button == null:
		button = Button.new()
		holder.add_child(button)
		button.position.y = -24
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
	hit.pressed.connect(_select.bind(holder))
	hit.gui_input.connect(func(event: InputEvent) -> void:
		if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_RIGHT:
			if map.selected_fleet != 0:
				map.move_selected_to(province)
				hit.accept_event())

func _select(holder: Control) -> void:
	var choices: Array = holder.get_meta("fleets")
	for fleet: Dictionary in choices:
		if fleet.id > map.selected_fleet:
			map.select_fleet(fleet.id)
			return
	map.select_fleet(choices[0].id)

func update_positions() -> void:
	_straits.update_fog()
	for holder: Control in _markers.values():
		var group: Array = holder.get_meta("fleets")
		var fleet: Dictionary = group[0]
		var point: Vector2 = fleet.position
		var local := map.project_marker(point)
		if fleet.has("next"):
			local = map.project_path_point(point, fleet.next_position, float(fleet.progress) / 1000.0)
		holder.visible = local.is_finite() and Rect2(Vector2.ZERO, map.size).grow(80.0).has_point(local)
		if holder.visible:
			holder.position = local
		var button := holder.get_meta("hit") as BaseButton
		var selected := group.any(func(item: Dictionary) -> bool: return item.id == map.selected_fleet)
		var fallback_battle: bool = holder.get_meta("engaged") and not holder.get_meta("stock_battle", false)
		button.modulate = Color(1.3, 0.55, 0.45) if fallback_battle else (Color(1.2, 1.2, 0.8) if selected else Color.WHITE)


func _exit_tree() -> void:
	_straits.clear()
