# SPDX-License-Identifier: GPL-3.0-only
class_name CountrySelectPresentation
extends RefCounted

const RELATION_ROW := "countrydiplomacyview_diplistitem"
const RELATION_SHIELD := "countrydiplomacyview_shielditem"
const FIGURES := {
	"provinces_value": "province_count", "economy_value": "development", "fort_value": "fort_level",
	"admtech_value": "adm_tech", "diptech_value": "dip_tech", "miltech_value": "mil_tech",
	"selected_ruler": "ruler_name", "ruler_adm_value": "ruler_adm", "ruler_dip_value": "ruler_dip",
	"ruler_mil_value": "ruler_mil", "national_ideagroup_name": "idea_group",
	"selected_nation_status_label": "government_name",
}

static func shields(host: Control, countries: Dictionary, flags: UiFlagCache, map_view: ProvinceMapView, directory: String, bind_tip: Callable, ui: UiRuntime) -> Control:
	if host == null:
		return null
	var row := Control.new()
	row.name = "BookmarkShields"
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	host.add_child(row)
	var template := ui.top_level_template("shield")
	var sprite: String = template.get_meta("eu4_sprite", "GFX_shield_thin") if template != null else "GFX_shield_thin"
	var offset: Vector2 = ui.positions.get("shield_offset", Vector2(70, 0))
	var shortcut := str(flags.assets.localisation_source("SHORTCUT_SHIELD"))
	var easy := str(flags.assets.localisation_source("BOOKMARK_COUNTRY_EASY"))
	var next := Vector2.ZERO
	var extent := Vector2.ZERO
	for tag: String in countries:
		var mark := TextureButton.new()
		var texture := flags.bind_button(mark, directory, tag, sprite)
		if texture == null:
			mark.free()
			continue
		var light := ui.instance_template("shield_thin_glow", row) as TextureRect if countries[tag] else null
		if light != null:
			light.position += next
			light.mouse_filter = Control.MOUSE_FILTER_IGNORE
			var pulse := light.create_tween().set_loops().set_trans(Tween.TRANS_SINE).set_ease(Tween.EASE_IN_OUT)
			pulse.tween_property(light, "self_modulate:a", 0.22, 1.1)
			pulse.tween_property(light, "self_modulate:a", 1.0, 1.1)
		mark.set_meta("eu4_effect", template.get_meta("eu4_effect", "maskedflag") if template else "maskedflag")
		mark.set_meta("eu4_clicksound", template.get_meta("eu4_clicksound", "country_select") if template else "country_select")
		mark.ignore_texture_size = true
		mark.stretch_mode = TextureButton.STRETCH_SCALE
		mark.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		mark.focus_mode = Control.FOCUS_NONE
		var hit := BitMap.new()
		hit.create_from_image_alpha(texture.get_image())
		mark.texture_click_mask = hit
		var message := shortcut.replace("$TAG$", str(flags.assets.localisation_source(tag)))
		if countries[tag] and not easy.is_empty():
			message = easy if message.is_empty() else message + "\n" + easy
		bind_tip.call(mark, message)
		var item := ui.instance_template("shield", row) as Button
		if item != null:
			UiFlagCache.fit_host(item, texture)
			item.position += next
			item.self_modulate.a = 0.0
			item.mouse_filter = Control.MOUSE_FILTER_IGNORE
			item.focus_mode = Control.FOCUS_NONE
			item.add_child(mark)
			mark.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
			extent = extent.max(item.position + item.size * item.scale)
		else:
			row.add_child(mark)
			mark.position = next
			mark.size = texture.get_size()
			extent = extent.max(mark.get_rect().end)
		mark.pressed.connect(map_view.select_country.bind(tag))
		mark.mouse_entered.connect(map_view.set_country_outline_hover.bind(tag))
		mark.mouse_exited.connect(map_view.clear_country_outline_hover.bind(tag))
		mark.tree_exiting.connect(map_view.clear_country_outline_hover.bind(tag))
		next += offset
	var anchor: Vector2 = ui.positions.get("shield_position", Vector2(0.0, -extent.y - 10.0))
	var preset := Control.PRESET_CENTER_BOTTOM if ui.positions.has("shield_position") else Control.PRESET_CENTER_TOP
	row.set_anchors_preset(preset)
	# The bookmark strip centers a slot per country, not the combined shield texture bounds.
	row.offset_left = anchor.x - (int(countries.size() * offset.x * 0.5) if ui.positions.has("shield_position") else extent.x * 0.5)
	row.offset_top = anchor.y
	row.offset_right = row.offset_left + extent.x
	row.offset_bottom = row.offset_top + extent.y
	return row

static func set_flag(view: UiView, tag: String, directory: String, flags: UiFlagCache) -> void:
	var host := view.get_control("player_shield")
	if host == null:
		return
	var shield := host.get_node_or_null("CountryFlag") as TextureRect
	if shield == null:
		shield = TextureRect.new()
		shield.name = "CountryFlag"
		shield.mouse_filter = Control.MOUSE_FILTER_IGNORE
		shield.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		shield.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		host.add_child(shield)
		shield.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	shield.texture = null if tag.is_empty() else flags.get_flag(directory, tag, host.get_meta("eu4_sprite", "GFX_shield_thin"))
	UiFlagCache.fit_host(host, shield.texture)

static func open_relations(parent: Control, directory: String, cache: UiFontCache) -> UiRuntime:
	if parent == null:
		return null
	var loaded := cache.backend.load_ui_document(directory, "interface/countrydiplomacyview.gui")
	if not loaded.ok or not loaded.document.templates.has_all([RELATION_ROW, RELATION_SHIELD]):
		return null
	var document: Dictionary = loaded.document.duplicate()
	document.roots = []
	document.templates = {RELATION_ROW: document.templates[RELATION_ROW], RELATION_SHIELD: document.templates[RELATION_SHIELD]}
	document.coordinate_space = "baseline_1080"
	var ui := UiRuntime.new()
	ui.responsive = true
	parent.add_child(ui)
	ui.open_spec(document, cache)
	var row := ui.top_level_template(RELATION_ROW)
	var shield := ui.top_level_template(RELATION_SHIELD)
	if not ui.find_named("box", row) is Container or not ui.find_named("icon", row) is TextureRect \
			or not ui.find_named("shield", shield) is Button:
		ui.free()
		return null
	return ui

static func diplomacy(view: UiView, lines: Array, flags: UiFlagCache, directory: String, bind_tip: Callable,
		stock: UiRuntime = null) -> void:
	var host := _list_host(view, "diplomatic_listbox")
	if host == null:
		return
	_clear(host)
	var groups := {}
	for entry: Dictionary in lines:
		var key := "%s:%s" % [entry.icon, entry.relation]
		if not groups.has(key):
			groups[key] = []
		groups[key].append(entry)
	for group: Array in groups.values():
		if stock != null:
			_stock_relation(view, stock, group, flags, directory, bind_tip)
			continue
		var first: Dictionary = group[0]
		var row := Control.new()
		row.custom_minimum_size.y = 38
		host.add_child(row)
		var icon := _icon(_sprite(str(first.icon), flags.assets, directory), Vector2(32, 32))
		var members := PackedStringArray()
		for entry: Dictionary in group:
			members.append(str(entry.name))
		bind_tip.call(icon, str(first.relation) + "\n" + ", ".join(members))
		row.add_child(icon)
		var step := minf(17.0, 128.0 / maxi(1, group.size() - 1))
		for i in group.size():
			var entry: Dictionary = group[i]
			var flag := _icon(flags.get_flag(directory, str(entry.tag), "GFX_shield_small"), Vector2(36, 36))
			flag.position = Vector2(35.0 + i * step, 1.0)
			bind_tip.call(flag, str(entry.get("tooltip", "%s: %s" % [entry.relation, entry.name])))
			flag.mouse_entered.connect(_raise.bind(flag, 1))
			flag.mouse_exited.connect(_raise.bind(flag, 0))
			row.add_child(flag)

static func _stock_relation(view: UiView, ui: UiRuntime, group: Array, flags: UiFlagCache,
		directory: String, bind_tip: Callable) -> void:
	var first: Dictionary = group[0]
	var row := view.mount_clipped_list_template(RELATION_ROW, "diplomatic_listbox", null, ui)
	if row == null:
		return
	var icon := ui.find_named("icon", row) as TextureRect
	icon.texture = _sprite(str(first.icon), flags.assets, directory)
	UiFlagCache.fit_host(icon, icon.texture)
	icon.mouse_filter = Control.MOUSE_FILTER_STOP
	var members := PackedStringArray()
	for entry: Dictionary in group:
		members.append(str(entry.name))
	bind_tip.call(icon, str(first.relation) + "\n" + ", ".join(members))
	var items := view.mount_overlapping_templates(RELATION_SHIELD, "box", group.size(), row, ui)
	for index in items.size():
		var item := items[index]
		var entry: Dictionary = group[index]
		var button := ui.find_named("shield", item) as Button
		var flag := flags.get_flag(directory, str(entry.tag), button.get_meta("eu4_sprite"))
		if flag != null:
			var style := StyleBoxTexture.new()
			style.texture = flag
			for state in ["normal", "hover", "pressed", "disabled", "focus"]:
				button.add_theme_stylebox_override(state, style)
			UiFlagCache.fit_host(button, flag)
		button.focus_mode = Control.FOCUS_NONE
		bind_tip.call(button, str(entry.get("tooltip", "%s: %s" % [entry.relation, entry.name])))
		button.mouse_entered.connect(_raise.bind(item, 1))
		button.mouse_exited.connect(_raise.bind(item, 0))

static func figures(view: UiView, info: Dictionary, bind_tip: Callable) -> void:
	for name: String in FIGURES:
		if view.has_control(name):
			var value: Variant = info.get(FIGURES[name])
			view.set_text(name, str(value) if value != null else "")
	_icon_frame(view, "religion_icon", "GFX_icon_religion", int(info.get("religion_icon", 0)), str(info.get("religion", "")), bind_tip)
	_icon_frame(view, "secondary_religion_icon", "GFX_icon_religion", int(info.get("secondary_religion_icon", 0)), str(info.get("secondary_religion", "")), bind_tip)
	_icon_frame(view, "techgroup_icon", "GFX_tech_group_strip", int(info.get("tech_group_icon", 1)), str(info.get("tech_group_name", "")), bind_tip)

static func _icon_frame(view: UiView, name: String, sprite: String, frame: int, title: String, bind_tip: Callable) -> void:
	var icon := view.get_control(name) as TextureRect
	if icon == null:
		return
	icon.visible = frame > 0
	if frame < 1:
		return
	var frame_texture := _frame(sprite, frame)
	if frame_texture != null:
		icon.texture = frame_texture
	bind_tip.call(icon, title)
	icon.mouse_filter = Control.MOUSE_FILTER_STOP if not title.is_empty() else Control.MOUSE_FILTER_IGNORE

static func national_ideas(view: UiView, info: Dictionary, directory: String, bind_tip: Callable) -> void:
	var paths: Array = info.get("national_idea_icons", [])
	var tips: Array = info.get("national_idea_tips", [])
	if view.has_control("ideas_value"):
		view.set_text("ideas_value", str(paths.size()) if not paths.is_empty() else "")
	var empty := _frame("GFX_idea_empty", 1)
	for index in 7:
		var slot := view.get_control("national_idea%d" % (index + 1)) as TextureRect
		if slot == null:
			continue
		var texture: Texture2D
		if index < paths.size():
			texture = GameSession.ui_font_cache.texture_from_path(directory.path_join(str(paths[index])))
		slot.texture = texture if texture != null else empty
		var tip: Dictionary = tips[index] if index < tips.size() else {}
		var lines := PackedStringArray()
		if not str(tip.get("name", "")).is_empty():
			lines.append("§Y%s§!" % tip.name)
		if not str(tip.get("desc", "")).is_empty():
			lines.append(str(tip.desc))
		for effect: Dictionary in tip.get("effect_rows", []):
			var value := str(effect.value)
			if value.ends_with("%") and "." not in value:
				value = value.trim_suffix("%") + ".0%"
			var color_code := "G" if int(effect.benefit) > 0 else ("R" if int(effect.benefit) < 0 else "W")
			lines.append("%s: §%s%s§!" % [effect.name, color_code, value])
		bind_tip.call(slot, "\n".join(lines))
		slot.mouse_filter = Control.MOUSE_FILTER_STOP if not lines.is_empty() else Control.MOUSE_FILTER_IGNORE

static func _frame(sprite: String, frame: int) -> Texture2D:
	return GameSession.ui_font_cache.inline_icon(sprite, frame)

static func summary(info: Dictionary, localise: Callable) -> String:
	return "%s %s" % [info.get("province_count", 0), localise.call("PROVINCES")]

static func stats(info: Dictionary, localise: Callable) -> String:
	var values := PackedStringArray()
	for key in ["religion", "government_name", "tech_group_name", "primary_culture"]:
		var value := str(info.get(key, ""))
		if not value.is_empty():
			values.append(str(localise.call(value)))
	return " · ".join(values)

static func ideas(info: Dictionary, localise: Callable) -> String:
	var names := PackedStringArray()
	for idea: Dictionary in info.get("ideas", []):
		names.append(str(localise.call(str(idea.get("name", idea.get("id", ""))))))
	return "\n".join(names)

static func _list_host(view: UiView, name: String) -> Container:
	var control := view.get_control(name)
	if control == null:
		return null
	var host := control.get_node_or_null("Items") as Container
	return host if host != null else control as Container

static func _clear(host: Node) -> void:
	for child in host.get_children():
		host.remove_child(child)
		child.queue_free()

static func _sprite(name: String, assets: AugustusAssetBridge, directory: String) -> Texture2D:
	var path := str(assets.resolve_eu4_sprite(name).get("absolute_path", ""))
	if path.is_empty() and not name.is_empty():
		path = directory.path_join("gfx/interface").path_join(name.trim_prefix("GFX_") + ".dds")
	return assets.load_texture(path) if not path.is_empty() else null

static func _icon(texture: Texture2D, size: Vector2) -> TextureRect:
	var icon := TextureRect.new()
	icon.texture = texture
	icon.size = size
	icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	icon.mouse_filter = Control.MOUSE_FILTER_STOP
	return icon

static func _raise(icon: Control, layer: int) -> void:
	icon.z_index = layer
