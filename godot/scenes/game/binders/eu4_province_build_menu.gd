# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const StockDialog := preload("res://scenes/save/stock_dialog.gd")
const Tooltip := preload("res://scenes/country_select/lobby_tooltip.gd")
const STOCK_GLOW := preload("res://ui/runtime/ui_stock_glow.gd")
const SLOT_TEMPLATE := "building_progress_entry"
const OVERLAY_TEMPLATE := "building_icon_overlay"
const DEFAULT_ART := "GFX_building_default"
# EU4 的建造页选择函数按视口高度 > 0x32d 切到大页。
const SMALL_PICKER_MAX_HEIGHT := 813
const SLOT_MARKERS := ["building_start", "building_offset", "building_max_per_row"]

signal open_requested
signal close_requested
signal refresh_requested
signal construction_failed(message: String)

var _ui: UiRuntime
var _tooltip: Tooltip
var _picker: Control
var _pickers: Array[Control] = []
var _grid: Control
var _slots: Array[Dictionary] = []
var _choices: Dictionary = {}
var _textures: Dictionary = {}
var _options: Dictionary = {}
var _built := PackedStringArray()
var _project: Dictionary = {}
var _choice_state: Array = []
var _slot_state: Array = []
var _province_id := 0
var _province_name := ""
var _queue: Control
var _queue_progress: TextureProgressBar
var _queue_icon: Button
var _queue_cancel: Button
var _confirmation: Window
var _pending := false
var _generation := 0
var _dispatch: Callable
var _glow_alpha := 0.55

func _init(ui: UiRuntime, tooltip: Tooltip, directory: String) -> void:
	_dispatch = GameSession.dispatch_command
	_ui = ui
	_tooltip = tooltip
	var view := ui.view
	for name in ["select_building", "select_building_large"]:
		var picker := view.get_control(name)
		_pickers.append(picker)
		if picker == null: continue
		picker.hide()
		var background := view.get_control_in(picker, "background")
		if background != null: background.mouse_filter = Control.MOUSE_FILTER_STOP
		var back := view.get_control_in(picker, "back_button") as Button
		if back == null: continue
		back.disabled = false
		# 两种布局的列表都盖到了退出按钮；把按钮放在前面接收点击。
		picker.move_child(back, -1)
		back.pressed.connect(close_requested.emit)
	_picker = _pickers[0] if _pickers[0] != null else _pickers[1]
	if _picker != null:
		_grid = view.mount_template("new_buildings_entry2", "list1", _picker)
	if _grid != null:
		_bind_choices(view, _load_overlay_source(directory))
	STOCK_GLOW.linear(ui, _paint_glow, _glow_alpha, 0.3)
	_queue = view.get_control("construction_progress_window")
	if _queue != null:
		_queue.hide()
		_queue_progress = attach_progress(view.get_control("construction_mutually_progress"), ui.font_cache)
		if _queue_progress != null: _queue_progress.mouse_filter = Control.MOUSE_FILTER_PASS
		_queue_icon = view.get_control("construction_mutually_progress_icon") as Button
		_queue_cancel = view.get_control("construction_mutually_cancel") as Button
		if _queue_icon != null:
			view.set_sprite_frame("construction_mutually_progress_icon", 4)
			_queue_icon.pressed.connect(_confirm_cancel)
		if _queue_cancel != null: _queue_cancel.pressed.connect(_confirm_cancel)
	_fit_picker_list()
	fit_resolution(ui.get_viewport_rect().size.y)

func _load_overlay_source(directory: String) -> UiRuntime:
	var loaded := GameSession.assets.load_ui_document(directory, "interface/macrobuildinterface.gui")
	if not loaded.ok or not loaded.document.templates.has(OVERLAY_TEMPLATE):
		return null
	var template: Dictionary = loaded.document.templates[OVERLAY_TEMPLATE].duplicate()
	template.children = template.children.filter(func(child: Dictionary) -> bool: return child.name == "cannot_afford")
	if template.children.is_empty():
		return null
	var document: Dictionary = loaded.document.duplicate()
	document.roots = []
	document.templates = {OVERLAY_TEMPLATE: template}
	document.coordinate_space = "baseline_1080"
	var source := UiRuntime.new()
	_ui.add_child(source)
	source.open_spec(document, _ui.font_cache)
	return source

func _bind_choices(view: UiView, overlay_source: UiRuntime) -> void:
	for button: Button in _grid.find_children("*", "Button", false, false):
		var name := str(button.get_meta("eu4_name"))
		var key := name.trim_prefix("build_")
		button.focus_mode = Control.FOCUS_NONE
		button.pressed.connect(_choose.bind(key))
		var marker := _icon(button)
		marker.set_anchors_preset(Control.PRESET_BOTTOM_RIGHT)
		var cost := view.get_control_in(_grid, key + "_cost") as RichTextLabel
		var cannot_afford: TextureRect
		if overlay_source != null:
			var overlay := view.mount_template(OVERLAY_TEMPLATE, name, button, overlay_source)
			if overlay != null:
				overlay.mouse_filter = Control.MOUSE_FILTER_IGNORE
				cannot_afford = view.get_control_in(overlay, "cannot_afford") as TextureRect
				cannot_afford.hide()
		_choices[key] = {"button": button, "cost": cost, "marker": marker, "cannot_afford": cannot_afford}
	# 原版列表可画到名义宽度之外；滚动区域应覆盖网格中最后一列按钮。
	_grid.resized.connect(_fit_picker_list)

func fit_resolution(height: float) -> void:
	var selected := _pickers[int(height > SMALL_PICKER_MAX_HEIGHT)]
	if _grid == null or selected == null or selected == _picker: return
	if not _ui.view.move_template(_grid, "list1", selected): return
	var opened := picker_visible()
	_picker.hide()
	_picker = selected
	_fit_picker_list()
	UiRuntime.WINDOW_MOTION.set_immediate(_picker, opened)

func picker_background() -> Control:
	return _ui.view.get_control_in(_picker, "background")

func _picker_list() -> ScrollContainer:
	return _ui.view.get_control_in(_picker, "list1") as ScrollContainer

func present(province: Dictionary, data: Dictionary, owned: bool) -> void:
	var id := int(province.get("id", 0))
	var changed := _province_id != id
	_province_id = id
	_province_name = str(province.get("name", ""))
	_options.clear()
	for option: Dictionary in data.get("options", []):
		_options[str(option.id)] = option
	var project: Variant = data.get("project")
	_project = project if project is Dictionary else {}
	_built = province.get("building_keys", PackedStringArray())
	var in_progress := str(_project.get("id", ""))
	var replaces := str(_project.get("replaces", ""))
	var capacity := int(data.get("slot_capacity", 0))
	var requirements: Array = data.get("slot_requirements", [])
	var count := maxi(int(data.get("slot_count", requirements.size())), capacity)
	var controlled: bool = province.get("controller") == province.get("owner")
	var used := _built.size() + int(not in_progress.is_empty() and replaces.is_empty())
	var state := [_built, capacity, count, requirements, in_progress, replaces, owned, controlled, _can_cancel()]
	if _slot_state != state:
		_slot_state = state
		_show_slots(capacity, maxi(count, used), requirements, in_progress, replaces, owned, controlled)
	_ui.view.set_text("build_allowed_value", "%d/%d" % [used, capacity] if not data.is_empty() else "—")
	if changed: dismiss_confirmation()
	if not in_progress.is_empty():
		var slot_index := _built.find(replaces) if not replaces.is_empty() else _built.size()
		if slot_index >= 0 and slot_index < _slots.size():
			var slot := _slots[slot_index]
			if slot.progress != null: slot.progress.value = float(_project.get("progress", 0))
			_tip(slot.button, _project_tip())
	if picker_visible(): _show_choices()

func show_picker() -> void:
	if _grid != null:
		_picker.show()
	_choice_state.clear()

func has_project() -> bool:
	return not _project.is_empty()

func hide_picker() -> bool:
	if not picker_visible(): return false
	dismiss_confirmation()
	_picker.hide()
	return true

func picker_visible() -> bool:
	return _grid != null and _picker.visible

func dismiss_confirmation() -> void:
	_generation += 1
	if is_instance_valid(_confirmation):
		_confirmation.hide()

func show_project(visible_here: bool) -> void:
	if _queue == null: return
	_queue.visible = visible_here and has_project()
	if not _queue.visible: return
	var tip := _project_tip()
	if _queue_progress != null:
		_queue_progress.value = float(_project.get("progress", 0))
		_tip(_queue_progress, tip)
	var can_cancel := _can_cancel()
	if _queue_icon != null:
		_queue_icon.disabled = not can_cancel
		_tip(_queue_icon, tip)
	if _queue_cancel != null:
		_queue_cancel.disabled = not can_cancel
		_queue_cancel.visible = can_cancel
		if can_cancel: _tip(_queue_cancel, _loc("CANCEL_BUILDING") + "\n" + _cancel_text())

func _show_slots(capacity: int, count: int, requirements: Array,
		in_progress: String, replaces: String, owned: bool, controlled: bool) -> void:
	var project_index := -1 if in_progress.is_empty() else (_built.size() if replaces.is_empty() else _built.find(replaces))
	var next_lock := maxi(capacity, maxi(_built.size(), project_index + 1))
	for i in count:
		if i == _slots.size():
			var created := _make_slot(i)
			if created.is_empty(): break
			created.button.pressed.connect(_slot_clicked.bind(i))
			_slots.append(created)
		var slot := _slots[i]
		var working := i == project_index
		var id := in_progress if working else (_built[i] if i < _built.size() else "")
		var locked := i >= capacity and id.is_empty()
		var at := int(requirements[i]) if locked and i == next_lock and i < requirements.size() else 0
		var opens_picker := owned and not locked and not working
		slot.row.show()
		slot.button.visible = not locked or at > 0
		if slot.button.visible:
			_art(slot.button, "GFX_locked_building_slot" if locked else _building_art(id))
		var interactive := opens_picker or (working and _can_cancel())
		slot.button.disabled = not interactive
		slot.button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if interactive else Control.CURSOR_ARROW
		slot.glow.visible = opens_picker and id.is_empty() and controlled
		slot.active.visible = working
		slot.development.visible = at > 0
		if at > 0: _ui.view.set_text_in_any(slot.row, ["required_development"], str(at))
		var tip := ""
		if working: tip = _project_tip()
		elif not id.is_empty(): tip = _building_name(id)
		elif at > 0: tip = _loc("BUIDLING_SLOT_UNLOCKED_AT_DEVELOPMENT").replace("$VAL$", str(at))
		elif not locked: tip = _loc("EMPTY_BUILDING_SLOT" if owned else "EMPTY_BUILDING_SLOT_OTHER")
		_tip(slot.button, tip)
	for i in range(count, _slots.size()): _slots[i].row.hide()

func _show_choices() -> void:
	var project_id := str(_project.get("id", ""))
	var state := [_province_id, _built, _options.duplicate(), project_id, _can_cancel()]
	if _choice_state == state: return
	_choice_state = state
	for key: String in _choices:
		var choice: Dictionary = _choices[key]
		var option: Dictionary = _options.get(key, {})
		var button: Button = choice.button
		_art(button, _building_art(key))
		button.disabled = not option.get("can_build", false) and not (key == project_id and _can_cancel())
		button.mouse_default_cursor_shape = Control.CURSOR_ARROW if button.disabled else Control.CURSOR_POINTING_HAND
		var status := str(option.get("status", "unavailable"))
		var unaffordable := status == "unaffordable" and button.disabled and key not in _built and key != project_id
		var cannot_afford: TextureRect = choice.cannot_afford
		var has_afford_marker := cannot_afford != null and cannot_afford.texture != null
		if cannot_afford != null:
			cannot_afford.visible = unaffordable and has_afford_marker
		var marker: TextureRect = choice.marker
		marker.texture = _ui.font_cache.inline_icon("GFX_building_currentlybuilding") if key == project_id else (
			_ui.font_cache.texture_for("GFX_built_building_icon") if key in _built else (
			_ui.font_cache.texture_for("GFX_obsolete_building_icon") if status == "obsolete" else null))
		if marker.texture:
			marker.offset_left = -marker.texture.get_width()
			marker.offset_top = -marker.texture.get_height()
		var price: Variant = option.get("cost")
		var value := "—" if price == null else str(price)
		if "." in value: value = value.rstrip("0").trim_suffix(".")
		var cost: RichTextLabel = choice.cost
		if price != null: value += "¤"
		if unaffordable and not has_afford_marker:
			value = GameSession.assets.colorize_text(value, "negative")
		UiRichText.set_source(cost, value, _ui.font_cache)
		var tip := "§Y%s§!" % _building_name(key)
		if key == project_id:
			tip = _project_tip()
		elif key in _built:
			tip += "\n" + _loc("BUILDING_BUILT")
		elif button.disabled:
			tip += "\n" + str(option.get("reason", _loc("MACRO_REQUIREMENT_NOT_FULFILLED").replace("$BUILDING$", _building_name(key))))
		else:
			var replaces := str(option.get("replaces", ""))
			if not replaces.is_empty(): tip += "\n↑ " + _building_name(replaces)
			var date: Variant = option.get("completes_on")
			if date != null: tip += "\n" + _project_line(_building_name(key), str(date))
		_tip(button, tip)
	_fit_picker_list()

func _fit_picker_list() -> void:
	if _grid == null: return
	var list := _picker_list()
	var declared: Vector2 = list.get_meta("eu4_box")
	var extent := declared
	extent.y = _grid.get_meta("eu4_box").y
	for item: Control in _grid.get_children():
		var right_bottom := _grid.position + item.position + item.size * item.scale
		extent.y = maxf(extent.y, right_bottom.y)
		if item is Button:
			extent.x = maxf(extent.x, right_bottom.x)
	_grid.custom_minimum_size.y = extent.y
	list.size.x = extent.x

func _slot_clicked(index: int) -> void:
	if _slots[index].active.visible:
		_confirm_cancel()
	else:
		open_requested.emit()

func _choose(key: String) -> void:
	if not picker_visible(): return
	if key == _project.get("id"):
		_confirm_cancel()
		return
	var quote: Dictionary = _options.get(key, {})
	if not quote.get("can_build", false): return
	var question := _loc("CONFIRMBUILDTEXTLEDGER").replace("$BUILDING$", _building_name(key)).replace("$PROVINCE$", _province_name)
	var price := _loc("BUILDING_COST2").replace("$AMOUNT$", "%.2f" % float(quote.cost)).replace("$TIME$", str(quote.months))
	var body := question + "\n" + price
	var maintenance := float(quote.get("monthly_maintenance", 0))
	if maintenance > 0:
		body += "\n" + _loc("BUILDING_MAINTENANCE_COST").replace("$AMOUNT$", "%.2f" % maintenance)
	for effect: String in quote.get("effects", PackedStringArray()):
		body += "\n" + effect
	_confirm(_loc("CONFIRMBUILDTITLE"), body, "start_construction",
		{"province_id": _province_id, "building": key})

func _can_cancel() -> bool:
	return _project.has_all(["order_id", "refund_permille", "refund"])

func _cancel_text() -> String:
	return _loc("CANCEL_BUILDING_PROGRESS").replace("$BUILDING$", str(_project.get("name", ""))).replace("$PROVINCE$", _province_name).replace(
		"$PERCENTAGE_RETURNED|%1Y$", "§Y%.1f%%§! (§Y%s§!¤)" % [float(_project.refund_permille) / 10.0, _project.refund])

func _confirm_cancel(notice := "") -> void:
	if _can_cancel():
		var args := {"province_id": _province_id, "building": str(_project.id),
			"order_id": int(_project.order_id), "refund_permille": int(_project.refund_permille),
			"refund": str(_project.refund)}
		var message := _cancel_text()
		if not notice.is_empty(): message = notice + "\n" + message
		_confirm(_loc("CANCEL_BUILDING"), message, "cancel_construction", args)

func _confirm(title: String, message: String, command: String, args: Dictionary) -> void:
	if _pending or is_instance_valid(_confirmation): return
	_tooltip.hide()
	var apply := _submit.bind(command, args)
	_confirmation = StockDialog.open(_ui, title, message, apply, func() -> void: _confirmation = null)
	if _confirmation == null:
		var dialog := ConfirmationDialog.new()
		dialog.title = title
		dialog.ok_button_text = _loc("OK")
		dialog.cancel_button_text = _loc("CANCEL")
		var content := RichTextLabel.new()
		content.custom_minimum_size.x = 320
		content.fit_content = true
		content.scroll_active = false
		dialog.add_child(content)
		UiRichText.set_source(content, message, _ui.font_cache)
		_ui.add_child(dialog)
		dialog.confirmed.connect(apply)
		dialog.close_requested.connect(dialog.hide)
		dialog.visibility_changed.connect(func() -> void:
			if not dialog.visible:
				_confirmation = null
				dialog.queue_free())
		_confirmation = dialog
		dialog.popup_centered()

func _submit(command: String, args: Dictionary) -> void:
	if _pending or args.province_id != _province_id: return
	_pending = true
	var generation := _generation
	var result: Dictionary = await _dispatch.call(command, args)
	_pending = false
	if generation != _generation: return
	if result.ok:
		if command == "start_construction": close_requested.emit()
	refresh_requested.emit()
	if not result.ok:
		var message := str(result.message)
		if command == "cancel_construction" and result.get("code") == "construction.refund_changed" \
				and args.province_id == _province_id and _can_cancel() and _project.order_id == args.order_id:
			_confirm_cancel(message)
		else:
			construction_failed.emit(message)

func _make_slot(index: int) -> Dictionary:
	var row := _ui.view.mount_template(SLOT_TEMPLATE, "general_buildings_window",
		null, null, null, PackedStringArray(SLOT_MARKERS), index)
	if row == null:
		return {}
	var view := _ui.view
	var button := view.get_control_in(row, "building") as Button
	button.focus_mode = Control.FOCUS_NONE
	button.disabled = true
	var glow := view.get_control_in(row, "building_canbuild")
	glow.self_modulate.a = _glow_alpha
	glow.hide()
	var development := view.get_control_in(row, "required_development")
	development.hide()
	var active := view.get_control_in(row, "building_currentlybuilding") as TextureRect
	active.hide()
	var meter := view.get_control_in(row, "building_progress")
	var progress := attach_progress(meter, _ui.font_cache)
	if meter != null:
		meter.hide()
		active.visibility_changed.connect(func() -> void: meter.visible = active.visible)
	return {"row": row, "button": button, "glow": glow, "development": development, "active": active, "progress": progress}

func _paint_glow(alpha: float) -> void:
	_glow_alpha = alpha
	for slot in _slots:
		slot.glow.self_modulate.a = alpha

func _art(button: Button, sprite: String) -> void:
	if button.get_meta("province_build_art", "") == sprite: return
	button.set_meta("province_build_art", sprite)
	var info := GameSession.assets.resolve_eu4_sprite(sprite)
	var texture := _build_texture(sprite, str(info.get("absolute_path", "")))
	if texture == null and sprite != DEFAULT_ART:
		info = GameSession.assets.resolve_eu4_sprite(DEFAULT_ART)
		texture = _build_texture(DEFAULT_ART, str(info.get("absolute_path", "")))
	var effect := str(info.get("effect_file", ""))
	button.set_meta("eu4_effect_file", effect)
	button.set_meta("eu4_effect", effect.get_file().get_basename().to_lower())
	# 单图建筑和多帧图集一样，由原版精灵按普通按钮状态绘制。
	button.set_meta("eu4_default_button_effect", GameSession.ui_feedback.DEFAULT_BUTTON_EFFECT)
	var style := StyleBoxTexture.new()
	style.texture = texture
	if texture != null: apply_dynamic_sprite_size(button, texture)
	for state in ["normal", "hover", "pressed", "disabled", "focus"]:
		button.add_theme_stylebox_override(state, style)

static func apply_dynamic_sprite_size(control: Control, texture: Texture2D) -> void:
	var declared: Vector2 = control.get_meta("eu4_box", Vector2.ZERO)
	var native := texture.get_size()
	var extent := Vector2(declared.x if declared.x > 0.0 else native.x,
		declared.y if declared.y > 0.0 else native.y)
	control.custom_minimum_size = Vector2.ZERO
	control.size = extent

static func attach_progress(meter: TextureRect, cache: UiFontCache) -> TextureProgressBar:
	return preload("res://ui/runtime/ui_progress.gd").attach(meter, cache)

func _build_texture(sprite: String, path: String) -> Texture2D:
	if _textures.has(sprite): return _textures[sprite]
	var texture := _ui.font_cache.texture_from_path(path)
	if texture != null and path.get_extension().to_lower() == "tga":
		var file := FileAccess.open(path, FileAccess.READ)
		if file != null:
			file.seek(16)
			if file.get_8() == 16 and (file.get_8() & 0x0f) == 1:
				# 旧建筑 TGA 的属性位全为 0；Godot 将该位读成透明度，原版用的是 RGB555。
				var pixels := texture.get_image()
				if not pixels.get_used_rect().has_area():
					pixels.convert(Image.FORMAT_RGB8)
					texture = ImageTexture.create_from_image(pixels)
	_textures[sprite] = texture
	return texture

func _tip(control: Control, text: String) -> void:
	if control.get_meta("lobby_tip_text", "") != text: _tooltip.bind_tip(control, text)

func _building_name(id: String) -> String:
	return str(_options[id].name) if _options.has(id) else _loc("building_" + id)

func _project_tip() -> String:
	return _project_line(str(_project.name), str(_project.completes_on))

func _project_line(building: String, date: String) -> String:
	return _loc("OL_BUILDING_CONSTRUCTION").replace("$BUILDING$", building).replace("$PROV$", _province_name).replace("$DATE$", date)

static func _building_art(id: String) -> String:
	return DEFAULT_ART if id.is_empty() else "GFX_" + id

static func _icon(parent: Control) -> TextureRect:
	var rect := TextureRect.new()
	rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
	rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	parent.add_child(rect)
	return rect

static func _loc(key: String) -> String:
	return str(GameSession.assets.localisation_source(key))
