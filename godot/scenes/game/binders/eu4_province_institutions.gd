# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const UiValue := preload("res://ui/runtime/ui_value.gd")
const Progress := preload("res://ui/runtime/ui_progress.gd")
const BUTTONS := {"tax": "tax_base_increase_button", "production": "prod_base_increase_button", "manpower": "mp_base_increase_button"}
const DOMAINS := AugustusSession.DIRTY_INSTITUTIONS | AugustusSession.DIRTY_MONARCH_PWR | AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_PROVINCE_ECO | AugustusSession.DIRTY_MAP_CONTROL

var _view: UiView
var drawer: Control
var background: Control
var _rows: Array = []


func _init(view: UiView, toggle: Callable, action: Callable) -> void:
	_view = view
	drawer = view.get_control("institutions_window")
	drawer.hide()
	drawer.visibility_changed.connect(_refresh_rows)
	view.set_visible("all_present", false)
	background = view.get_control_in(drawer, "provinceview_building_bg")
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	for slot in ["institution_icon", "institution_close_button"]:
		view.set_disabled(slot, false)
		view.bind_button(slot, toggle)
	for kind: String in BUTTONS:
		view.bind_button(BUTTONS[kind], action.bind("develop_province", {"kind": kind}))


func present(id: int) -> void:
	var data := GameSession.session.get_province_institutions(id)
	if data.is_empty():
		return
	for kind: String in BUTTONS:
		var button := _view.get_control(BUTTONS[kind]) as BaseButton
		button.disabled = not data[kind].enabled
		GameSession.ui_tooltip_manager.set_text_tooltip(button, data[kind].tooltip)
	_view.set_text("growth_mod", data.local_institution_spread)
	if _rows != data.institutions:
		_rows = data.institutions
		_refresh_rows()
	var tips := PackedStringArray([GameText.label("INSTITUTIONS")])
	for item: Dictionary in data.institutions:
		tips.append("%s: %s" % [item.name, _status(item)])
	GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control("institution_icon"), "\n".join(tips))
	GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control("growth_mod"), data.spread_tooltip)


func _refresh_rows() -> void:
	if drawer.is_visible_in_tree():
		_view.bind_keyed_list("institutions", "province_institution_entry", _rows, "id", _entry, drawer)


func _entry(row: Control, item: Dictionary) -> void:
	# 让滚动容器按行内金框和月增长文字的实际右缘计算最小宽度。
	var frame := _view.get_control_in(row, "power_progress_frame")
	var growth := _view.get_control_in(row, "growth_per_month")
	row.custom_minimum_size = Vector2(maxf(frame.get_rect().end.x, growth.get_rect().end.x), row.get_meta("eu4_box", row.size).y)
	var icon := _view.get_control_in(row, "icon") as TextureRect
	icon.texture = GameSession.ui_font_cache.inline_icon("GFX_icon_institution_" + str(item.id))
	icon.material = null if item.spawned else GameSession.ui_feedback.disabled_material()
	if icon.texture != null:
		var declared: Vector2 = icon.get_meta("eu4_box")
		icon.size = Vector2(declared.x if declared.x > 0 else icon.texture.get_width(),
			declared.y if declared.y > 0 else icon.texture.get_height())
	_view.get_control_in(row, "highlight").visible = item.origin
	var meter := _view.get_control_in(row, "progress") as TextureRect
	meter.visible = item.spawned
	var base: String = meter.get_meta("institution_base_sprite", meter.get_meta("eu4_sprite"))
	meter.set_meta("institution_base_sprite", base)
	var sprite := base + "_embraced" if item.embraced else base
	if item.embraced and not GameSession.ui_font_cache.sprite_info(sprite).has("absolute_path_1"):
		sprite = base
	var bar := meter.get_node_or_null("InstitutionProgress") as TextureProgressBar
	if bar == null or meter.get_meta("eu4_sprite") != sprite:
		if bar != null:
			bar.free()
		meter.set_meta("eu4_sprite", sprite)
		bar = Progress.attach(meter, GameSession.ui_font_cache)
		bar.name = "InstitutionProgress"
		bar.step = 0.001
	bar.value = item.progress
	var title := _view.get_control_in(row, "name")
	var color := Color.TRANSPARENT if item.embraced else UiValue.palette(title, "highlight" if item.spawned else "muted")
	_view.set_control_text(title, item.name, color)
	_view.set_text_in_any(row, ["progress_label"], _status(item))
	var monthly := ""
	if item.spawned and not item.present:
		monthly = GameText.label("X_PER_MONTH").replace("$X$", "+%.3f" % (item.monthly_milli / 1000.0))
	_view.set_text_in_any(row, ["growth_per_month"], monthly)
	for slot in ["icon", "name", "growth_per_month", "progress_label", "progress"]:
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control_in(row, slot), item.tooltip)


func _status(item: Dictionary) -> String:
	if not item.spawned:
		return GameSession.assets.localisation_source("NOT_CREATED")
	if item.embraced:
		return GameText.label("EMBRACED")
	if item.present:
		return GameText.label("PRESENT")
	return "%.2f%%" % item.progress
