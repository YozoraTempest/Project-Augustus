# SPDX-License-Identifier: GPL-3.0-only
class_name CountrySelectPresentation
extends RefCounted

const FIGURES := {
	"provinces_value": "province_count", "economy_value": "development", "fort_value": "fort_level",
	"admtech_value": "adm_tech", "diptech_value": "dip_tech", "miltech_value": "mil_tech",
	"selected_ruler": "ruler_name", "ruler_adm_value": "ruler_adm", "ruler_dip_value": "ruler_dip",
	"ruler_mil_value": "ruler_mil", "national_ideagroup_name": "idea_group",
	"selected_nation_status_label": "government_name",
}

static func shields(host: Control, countries: Dictionary, flags: UiFlagCache, map_view: ProvinceMapView, directory: String, bind_tip: Callable) -> Control:
	if host == null:
		return null
	var row := Control.new()
	row.name = "BookmarkShields"
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	host.add_child(row)
	var glow := GameSession.ui_font_cache.texture_for("GFX_shield_thin_glow")
	var x := 0.0
	var height := 0.0
	for tag: String in countries:
		var texture := flags.get_flag(directory, tag)
		if texture == null:
			continue
		if countries[tag] and glow != null:
			var light := TextureRect.new()
			light.texture = glow
			light.position = Vector2(x + 8.0, -5.0)
			light.mouse_filter = Control.MOUSE_FILTER_IGNORE
			row.add_child(light)
			var pulse := light.create_tween().set_loops().set_trans(Tween.TRANS_SINE).set_ease(Tween.EASE_IN_OUT)
			pulse.tween_property(light, "self_modulate:a", 0.22, 1.1)
			pulse.tween_property(light, "self_modulate:a", 1.0, 1.1)
		var mark := TextureButton.new()
		mark.texture_normal = texture
		mark.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		mark.focus_mode = Control.FOCUS_NONE
		var hit := BitMap.new()
		hit.create_from_image_alpha(texture.get_image())
		mark.texture_click_mask = hit
		bind_tip.call(mark, str(flags.assets.localise_eu4(tag)), tag)
		mark.position.x = x
		mark.pressed.connect(map_view.select_country.bind(tag))
		row.add_child(mark)
		height = maxf(height, texture.get_height())
		x += maxf(74.0, texture.get_width())
	row.size = Vector2(x, height)
	row.scale = Vector2.ONE * 1.22
	row.set_anchors_preset(Control.PRESET_CENTER_TOP)
	row.position = Vector2((host.size.x - x * 1.22) / 2.0, -height * 1.22 - 5.0)
	return row

static func diplomacy(view: UiView, lines: Array, flags: UiFlagCache, directory: String, bind_tip: Callable = Callable()) -> void:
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
		var first: Dictionary = group[0]
		var row := Control.new()
		row.custom_minimum_size = Vector2(200, 38)
		host.add_child(row)
		var icon := _icon(GameSession.ui_font_cache.texture_for(str(first.icon)), Vector2(32, 32))
		if bind_tip.is_valid():
			bind_tip.call(icon, str(first.relation))
		row.add_child(icon)
		var step := minf(17.0, 128.0 / maxi(1, group.size() - 1))
		for i in group.size():
			var entry: Dictionary = group[i]
			var flag := _icon(flags.get_flag(directory, str(entry.tag), "GFX_shield_small"), Vector2(36, 36))
			flag.position = Vector2(35.0 + i * step, 1.0)
			if bind_tip.is_valid():
				bind_tip.call(flag, "%s · %s" % [entry.name, entry.relation], str(entry.tag))
			flag.mouse_entered.connect(_raise.bind(flag, 1))
			flag.mouse_exited.connect(_raise.bind(flag, 0))
			row.add_child(flag)

static func figures(view: UiView, info: Dictionary) -> void:
	for name: String in FIGURES:
		if view.has_control(name):
			var value: Variant = info.get(FIGURES[name])
			view.set_text(name, str(value) if value != null else "")
	_icon_frame(view, "religion_icon", "GFX_icon_religion", int(info.get("religion_icon", 0)), str(info.get("religion", "")))
	_icon_frame(view, "secondary_religion_icon", "GFX_icon_religion", int(info.get("secondary_religion_icon", 0)), str(info.get("secondary_religion", "")))
	_icon_frame(view, "techgroup_icon", "GFX_tech_group_strip", int(info.get("tech_group_icon", 1)), str(info.get("tech_group_name", "")))

static func _icon_frame(view: UiView, name: String, sprite: String, frame: int, title: String) -> void:
	var icon := view.get_control(name) as TextureRect
	if icon == null:
		return
	icon.visible = frame > 0
	if frame < 1:
		return
	var frame_texture := _frame(sprite, frame)
	if frame_texture != null:
		icon.texture = frame_texture
	icon.tooltip_text = title
	icon.mouse_filter = Control.MOUSE_FILTER_STOP if not title.is_empty() else Control.MOUSE_FILTER_IGNORE

static func national_ideas(view: UiView, info: Dictionary, directory: String) -> void:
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
		for field in ["name", "desc", "effects"]:
			var text := str(tip.get(field, ""))
			if not text.is_empty():
				lines.append(text)
		slot.tooltip_text = "\n".join(lines)
		slot.mouse_filter = Control.MOUSE_FILTER_STOP if not lines.is_empty() else Control.MOUSE_FILTER_IGNORE

static func _frame(sprite: String, frame: int) -> Texture2D:
	return GameSession.ui_font_cache.inline_icon(sprite, frame)

static func dlcs(view: UiView, entries: Array) -> void:
	for column in 2:
		var host := _list_host(view, "enabled_dlc_list_%d" % column)
		if host == null:
			continue
		_clear(host)
		for index in range(column, entries.size(), 2):
			var label := Label.new()
			label.text = str(entries[index].get("name", entries[index].get("id", "")))
			label.mouse_filter = Control.MOUSE_FILTER_IGNORE
			host.add_child(label)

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
