# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const Progress := preload("res://ui/runtime/ui_progress.gd")
const BUTTONS := {"tax": "tax_base_increase_button", "production": "prod_base_increase_button", "manpower": "mp_base_increase_button"}
const DOMAINS := AugustusSession.DIRTY_INSTITUTIONS | AugustusSession.DIRTY_MONARCH_PWR | AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_PROVINCE_ECO | AugustusSession.DIRTY_MAP_CONTROL

var _view: UiView
var drawer: Control
var background: Control


func _init(view: UiView, toggle: Callable, action: Callable) -> void:
	_view = view
	drawer = view.get_control("institutions_window")
	drawer.hide()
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
	_view.set_text("all_present", data.present_label)
	_view.set_visible("all_present", data.all_present)
	_view.set_visible("institutions", not data.all_present)
	_view.bind_keyed_list("institutions", "province_institution_entry", data.institutions, "id", _entry)
	var tips := PackedStringArray([GameText.label("INSTITUTIONS")])
	for item: Dictionary in data.institutions:
		tips.append(item.tooltip)
	GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control("institution_icon"), "\n".join(tips))
	GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control("growth_mod"), data.spread_tooltip)
	GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control("all_present"), "\n".join(tips))


func _entry(row: Control, item: Dictionary) -> void:
	row.custom_minimum_size.y = row.get_meta("eu4_box", row.size).y
	var icon := _view.get_control_in(row, "icon") as TextureRect
	icon.texture = GameSession.ui_font_cache.inline_icon("GFX_icon_institution_" + str(item.id))
	if icon.texture != null:
		var declared: Vector2 = icon.get_meta("eu4_box")
		icon.size = Vector2(declared.x if declared.x > 0 else icon.texture.get_width(),
			declared.y if declared.y > 0 else icon.texture.get_height())
	_view.get_control_in(row, "highlight").visible = item.origin
	var meter := _view.get_control_in(row, "progress") as TextureRect
	var bar := meter.get_meta("institution_bar") as TextureProgressBar if meter.has_meta("institution_bar") else null
	if bar == null:
		bar = Progress.attach(meter, GameSession.ui_font_cache)
		bar.step = 0.001
		meter.set_meta("institution_bar", bar)
	bar.value = item.progress
	_view.set_text_in_any(row, ["name"], item.name)
	_view.set_text_in_any(row, ["progress_label"], "%.2f%%" % item.progress)
	_view.set_text_in_any(row, ["growth_per_month"], "+%.3f" % (item.monthly_milli / 1000.0))
	for slot in ["icon", "name", "growth_per_month", "progress_label", "progress"]:
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control_in(row, slot), item.tooltip)
