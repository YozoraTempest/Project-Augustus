# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const UiValue := preload("res://ui/runtime/ui_value.gd")
const Progress := preload("res://ui/runtime/ui_progress.gd")
const INDICATOR := "stability_progress_threshold"
const NEGATIVE := "stability_negative_progress"
const POSITIVE := "stability_positive_progress"
const BREAK_METER := "break_country_progress"
const VALUE_ART := {"warex_progress_value": "warex_progress_frame",
	"govcap_progress_value": "govcap_progress_frame"}
const RECESSED_VALUES := ["overex_progress_value", "colonial_range_value", "colonial_growth_value", "base_unrest_value"]
const NATIVE_POLICIES := ["coexist", "trade", "hostile"]
const CORE_WINDOW := "manage_overext_window"
const CORE_ROW := "countrystabilityview_overext_item"
const CORE_SORT := {"sort_overext_province": "name", "sort_overext_tax": "development",
	"sort_overext_culture": "culture", "sort_overext_overext": "overextension",
	"sort_overext_cost": "cost", "sort_cores": "state"}
const CORE_FIELDS := {"name": "name", "tax": "development", "culture": "culture", "cost": "cost"}

var _view: UiView
var _meters: Dictionary[String, TextureProgressBar] = {}
var _drawer: Control
var _core_cultures: Dictionary = {}
var _core_order := "name"
var _core_reverse := false
var _core_pending := false
var _policy_pending := false
var _stability := 0
var _stability_origins: Dictionary[Control, Vector2] = {}
var _value_offsets := {}
var _art_centers := {}
var _recess_centers := {}


func _init(view: UiView) -> void:
	_view = view
	UiBuilder.fit_centered_number(view.get_control("stability_value") as RichTextLabel)
	for name in [INDICATOR, "stability_value"]:
		var control := view.get_control(name)
		if control != null:
			_stability_origins[control] = control.position
	for slot: String in [NEGATIVE, POSITIVE, "warex_progress", "govcap_progress", BREAK_METER]:
		var meter := Progress.attach(view.get_control(slot) as TextureRect, view.runtime.font_cache)
		if meter != null:
			meter.step = 0.0
			_meters[slot] = meter
	view.runtime.layout_resolution_changed.connect(_relayout_values.unbind(1))
	for policy: String in NATIVE_POLICIES:
		var slot := "native_policy_" + policy
		if view.has_control(slot):
			view.bind_button(slot, _select_policy.bind(policy))
			view.set_disabled(slot, true)
	for slot in ["reduce_warex", "show_subject_revolts"]:
		if view.has_control(slot):
			view.set_disabled(slot, true)
	_drawer = view.get_control(CORE_WINDOW)
	if _drawer != null:
		_drawer.hide()
		var background := view.get_control_in(_drawer, "bg")
		if background != null:
			background.mouse_filter = Control.MOUSE_FILTER_STOP
		view.bind_button_in_any(_drawer, ["back"], _show_drawer.bind(false))
		for slot: String in CORE_SORT:
			view.bind_button_in_any(_drawer, [slot], _sort_cores.bind(CORE_SORT[slot]))
		var core_all := view.get_control_in(_drawer, "core_all") as BaseButton
		if core_all != null:
			core_all.disabled = true
	if view.has_control("overex_manage"):
		view.bind_button("overex_manage", _show_drawer.bind(true))
		view.set_disabled("overex_manage", true)
	_text("govcap_progress_value", "-")


func _select_policy(policy: String) -> void:
	if _policy_pending:
		return
	_policy_pending = true
	await GameSession.dispatch_command("set_native_policy", {"policy": policy})
	_policy_pending = false


func _present_policies(data: Dictionary) -> void:
	var costs: Dictionary = data.get("native_policy_costs", {})
	for policy: String in NATIVE_POLICIES:
		var slot := "native_policy_" + policy
		if not _view.has_control(slot):
			continue
		var active: bool = data.get("native_policy", "") == policy
		_view.set_disabled(slot, not costs.has(policy))
		var key := "CURRENT_NATIVE_POLICY" if active else "CHANGE_NATIVE_POLICY"
		if costs.get(policy, 0) > 0:
			key = "CONFIRM_NATIVE_POLICY_DESC"
		var tip := GameSession.assets.localisation_source(key).replace("$NAME$", GameSession.assets.localisation_source(slot))
		tip += "\n" + GameSession.assets.localisation_source(slot + "_desc")
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control(slot), tip)


func present(stability: int, data: Dictionary) -> void:
	_present_policies(data)
	_stability = stability
	# 左侧进度表示黑色覆盖比例，右侧表示绿色填充比例，两侧均按整百分比刷新。
	var negative := maxi(1, -int(data.get("stability_min", 0)))
	var positive := maxi(1, int(data.get("stability_max", 0)))
	_meter(NEGATIVE, 100.0 - roundf(100.0 * maxi(-stability, 0) / negative), 100.0)
	_meter(POSITIVE, roundf(100.0 * maxi(stability, 0) / positive), 100.0)
	var exhaustion: Variant = data.get("war_exhaustion")
	var limit: Variant = data.get("war_exhaustion_max")
	_text("warex_progress_value", "%.2f/%d" % [exhaustion, limit] if exhaustion != null and limit != null else "—")
	_meter("warex_progress", float(exhaustion) if exhaustion != null else 0.0, float(limit) if limit != null else 0.0)
	_text("warex_development_value", str(data.get("war_exhaustion_change", "")))
	if _view.has_control("warex_development_icon") and data.has("war_exhaustion_delta_milli"):
		# The shipped arrow strip uses separate frames for small and large changes.
		var delta := int(data.war_exhaustion_delta_milli)
		var frame := 1 if delta < -100 else (2 if delta < 0 else (3 if delta == 0 else (4 if delta <= 100 else 5)))
		_view.set_sprite_frame("warex_development_icon", frame)
	_text("colonial_range_value", str(data.get("colonial_range", "—")))
	_text("colonial_growth_value", UiValue.styled("%+d" % data.settler_growth,
		"threshold", data.settler_growth) if data.has("settler_growth") else "—")
	_text("administrative_efficiency_value", "%.0f%%" % (float(data.administrative_efficiency) / 10.0)
		if data.has("administrative_efficiency") else "—")
	_text("base_unrest_value", str(data.get("national_unrest", "—")))
	_layout_values()
	_count("states_text", "STATES_INFO_TEXT", data.get("states"))
	_count("territories_text", "TERRITORIES_INFO_TEXT", data.get("territories"))
	_meter(BREAK_METER, float(data.get("rebel_occupied", 0)), float(data.get("owned", 0)) / 2.0)
	var tip := GameSession.assets.localisation_source("CV_BREAK_COUNTRY_DESC")
	if data.has("owned"):
		tip += "\n" + GameSession.assets.localisation_source("CV_BREAK_COUNTRY_CITIES") \
			.replace("$NUM$", str(data.rebel_occupied)).replace("$OF$", str(data.owned))
	for slot in ["break_country", BREAK_METER]:
		var control := _view.get_control(slot)
		if control != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tip)
	_core_cultures = data.get("core_cultures", {})
	if _view.has_control("overex_manage"):
		_view.set_disabled("overex_manage", _drawer == null or _core_cultures.is_empty())
	if _drawer != null and UiRuntime.is_window_shown(_drawer):
		_bind_cores()


func _relayout_values() -> void:
	_recess_centers.clear()
	_layout_values()


func _layout_values() -> void:
	var step := _view.runtime.position_marker("stability_progress_threshold_move", null, Vector2.ZERO)
	var offset := Vector2(step.x * _stability, step.y)
	# 两个控件各有自己的声明起点；只有横向步长乘稳定度。
	for control: Control in _stability_origins:
		var origin := _stability_origins[control] + offset
		if control is RichTextLabel and control.horizontal_alignment == HORIZONTAL_ALIGNMENT_CENTER:
			# 位图文字居中时 Godot 向下取整，奇数宽的数字按最近像素对齐。
			var margin: float = (control.size.x - control.get_content_width()) * 0.5
			origin.x += roundf(margin) - floorf(margin)
		control.position = origin
	var backdrop := _view.get_control("countryview_bg") as TextureRect
	var pixels: Image
	for slot: String in VALUE_ART.keys() + RECESSED_VALUES:
		var label := _view.get_control(slot) as RichTextLabel
		if label == null:
			continue
		var base := label.position - Vector2(_value_offsets.get(slot, Vector2.ZERO))
		var font := label.get_theme_font("normal_font")
		var face := label.get_theme_font_size("normal_font_size")
		var line_height := font.get_height(face)
		var text := label.get_parsed_text()
		var advance := font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, face).x
		var ink := Vector2(advance * 0.5, line_height * 0.5)
		if label.horizontal_alignment == HORIZONTAL_ALIGNMENT_CENTER:
			ink.x = label.size.x * 0.5
		elif label.horizontal_alignment == HORIZONTAL_ALIGNMENT_RIGHT:
			ink.x = label.size.x - ink.x
		if font is FontFile and font.has_meta("eu4_face"):
			ink.y = _ink_y(font, face, text)
		var center := base + ink
		if VALUE_ART.has(slot):
			var art := _view.get_control(VALUE_ART[slot]) as TextureRect
			if art != null and art.texture != null and art.get_parent() == label.get_parent():
				if not _art_centers.has(art.texture):
					var image := art.texture.get_image()
					_art_centers[art.texture] = Rect2(image.get_used_rect()).get_center() / Vector2(image.get_size())
				center = art.position + art.size * _art_centers[art.texture]
		elif _recess_centers.has(slot):
			center = _recess_centers[slot]
		elif backdrop != null and backdrop.texture != null and backdrop.get_parent() == label.get_parent():
			# 凹槽画在底图上；用声明里的字盒确定查找范围，用贴图边缘确定实际中心。
			if pixels == null:
				pixels = backdrop.texture.get_image()
			var pixel_scale := Vector2(pixels.get_size()) / backdrop.size
			var seed := (base + Vector2(label.size.x, line_height) * 0.5 - backdrop.position) * pixel_scale
			var sample := _recess_center(pixels, Vector2i(seed.round()),
				Vector2i(Vector2(label.size.x * 0.5 + line_height * 0.5, line_height) * pixel_scale))
			if sample != Vector2.INF:
				center = backdrop.position + sample / pixel_scale
			_recess_centers[slot] = center
		_value_offsets[slot] = center - base - ink
		label.position = center - ink


static func _ink_y(font: FontFile, face: int, text: String) -> float:
	var top := INF
	var bottom := -INF
	var cache := Vector2i(face, 0)
	for index in text.length():
		var glyph := font.get_glyph_index(face, text.unicode_at(index), 0)
		var height := font.get_glyph_size(0, cache, glyph).y
		if height > 0.0:
			var y := font.get_glyph_offset(0, cache, glyph).y
			top = minf(top, y)
			bottom = maxf(bottom, y + height)
	return font.get_ascent(face) + (top + bottom) * 0.5 if top != INF else font.get_height(face) * 0.5


static func _recess_center(image: Image, seed: Vector2i, reach: Vector2i) -> Vector2:
	var center := Vector2(seed)
	var bounds := Rect2i(Vector2i.ZERO, image.get_size()).grow(-2)
	for direction: Vector2i in [Vector2i.LEFT, Vector2i.RIGHT, Vector2i.UP, Vector2i.DOWN]:
		var limit := reach.x if direction.x != 0 else reach.y
		var side := Vector2i(direction.y, direction.x)
		var edge := 0
		for distance in range(1, limit + 1):
			var point := seed + direction * distance
			if not bounds.has_point(point) or not bounds.has_point(point - direction):
				break
			var contrast := 0.0
			for index in range(-2, 3):
				var sample := point + side * index
				contrast += image.get_pixelv(sample).get_luminance() - image.get_pixelv(sample - direction).get_luminance()
			if contrast / 5.0 > 0.075:
				edge = distance
				break
		if edge == 0:
			return Vector2.INF
		center += Vector2(direction) * float(edge) * 0.5
	return center


func _meter(slot: String, value: float, maximum: float) -> void:
	var bar: TextureProgressBar = _meters.get(slot)
	if bar == null:
		return
	bar.max_value = maxf(maximum, 1.0)
	bar.value = value


func _count(slot: String, key: String, count: Variant) -> void:
	_text(slot, "—" if count == null else GameSession.assets.localisation_source(key)
		.replace("$VAL|Y$", UiValue.highlight(str(count))))


func _text(slot: String, value: String) -> void:
	if _view.has_control(slot):
		_view.set_text(slot, value)


func _show_drawer(shown: bool) -> void:
	if _drawer == null:
		return
	UiRuntime.set_window_shown(_drawer, shown)
	if shown:
		_bind_cores()


func _sort_cores(key: String) -> void:
	_core_reverse = _core_order == key and not _core_reverse
	_core_order = key
	_bind_cores()


func _bind_cores() -> void:
	var model := GameSession.session.get_macrobuilder_rows("core", "", _core_order, _core_reverse, 0)
	var rows: Array = model.get("rows", []).filter(func(row: Dictionary) -> bool: return _core_cultures.has(row.id))
	for row: Dictionary in rows:
		row.culture = _core_cultures[row.id]
	if _core_order == "culture":
		rows.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
			return a.culture > b.culture if _core_reverse else a.culture < b.culture)
	_view.bind_keyed_list("list", CORE_ROW, rows, "id", _bind_core_row, _drawer)


func _bind_core_row(row: Control, data: Dictionary, _first: bool) -> void:
	for field: String in CORE_FIELDS:
		_view.set_text_in_any(row, [field], str(data.get(CORE_FIELDS[field], "—")))
	_view.set_text_in_any(row, ["overext"], "%.1f%%" % (float(data.overextension) / 10.0))
	var building: bool = data.state == 3
	for slot in ["build", "build_text"]:
		var control := _view.get_control_in(row, slot)
		if control != null:
			control.visible = not building
	var build := _view.get_control_in(row, "build") as BaseButton
	if build != null:
		build.disabled = _core_pending or data.state != 1
		GameSession.ui_tooltip_manager.set_text_tooltip(build, str(data.get("reason", "")))
		_view.bind_button_in_any(row, ["build"], _order_core.bind(row))
	row.set_meta("core_id", data.id)
	var progress := _view.get_control_in(row, "province_coreprogress_bar") as TextureRect
	var progress_frame := _view.get_control_in(row, "province_coreprogress_frame")
	for control in [progress, progress_frame]:
		if control != null:
			control.visible = building
	var cancel := _view.get_control_in(row, "province_coreprogress_cancel") as BaseButton
	if cancel != null:
		cancel.visible = building
		cancel.disabled = _core_pending
		_view.bind_button_in_any(row, ["province_coreprogress_cancel"], _order_core.bind(row, true))
	var goto := _view.get_control_in(row, "goto") as BaseButton
	if goto != null:
		goto.disabled = true
	if building and progress != null:
		if not progress.has_meta("core_meter"):
			progress.set_meta("core_meter", Progress.attach(progress, _view.runtime.font_cache))
		var meter: TextureProgressBar = progress.get_meta("core_meter")
		meter.max_value = 1000
		meter.value = float(data.progress)


func _order_core(row: Control, cancel := false) -> void:
	if _core_pending:
		return
	_core_pending = true
	var id: int = row.get_meta("core_id")
	_bind_cores()
	await GameSession.dispatch_command("cancel_coring" if cancel else "start_coring", {"province_id": id})
	_core_pending = false
	if is_instance_valid(_drawer):
		_bind_cores()
