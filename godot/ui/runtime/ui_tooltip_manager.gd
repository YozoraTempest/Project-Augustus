# SPDX-License-Identifier: GPL-3.0-only
class_name UiTooltipManager
extends CanvasLayer

var _card_width := 360.0
var _padding := Vector2(18, 16)
var _positions: Dictionary
const DETAIL_DELAY_MS := 1000
const DIVIDER_HEIGHT := 13.0

var _backend: Object
var _context: UiDataContext
var _cache: UiFontCache
var _art_directory := ""
var _face: Font
var _normal_style: StyleBox
var _fallback_style: StyleBox
var _native_tooltip: PopupPanel
var _native_extent := Vector2.ZERO
var _pointer_position := Vector2.INF
var _source: Control
var _id := ""
var _args: Dictionary
var _live: UiDataContext
var _card: Panel
var _label: RichTextLabel
var _details: RichTextLabel
var _divider: Control
var _extent := Vector2.ZERO
var _text := ""
var _delayed_text := ""
var _revealed := false
var _hover_started := 0

func _init(backend: Object = null, context: UiDataContext = null, cache: UiFontCache = null) -> void:
	layer = 100
	process_mode = Node.PROCESS_MODE_ALWAYS
	set_process(false)
	_backend = backend
	_context = context
	_cache = cache
	var style := StyleBoxFlat.new()
	style.bg_color = Color("29231a")
	style.border_color = Color("897960")
	style.set_border_width_all(1)
	_normal_style = style
	_fallback_style = style

func _ready() -> void:
	var game := get_node_or_null("/root/GameSession")
	if game != null and get_parent() == game:
		get_tree().node_added.connect(_on_node_added)
	get_viewport().size_changed.connect(_place_card)

func _exit_tree() -> void:
	_close()

func _load_art() -> void:
	var game := get_node_or_null("/root/GameSession")
	if _cache == null or game == null:
		return
	var directory: String = game.game_directory
	if _art_directory == directory:
		return
	_art_directory = directory
	var layout := _cache.tooltip_layout(directory)
	_face = layout.get("font")
	_card_width = layout.get("width", 360.0)
	_padding = layout.get("border", Vector2(18, 16))
	_positions = layout.get("positions", {})
	if is_instance_valid(_label):
		_apply_face(_label)
	if is_instance_valid(_details):
		_apply_face(_details)
	_normal_style = _fallback_style
	if layout.get("texture") == null:
		return
	var style := StyleBoxTexture.new()
	style.texture = layout.texture
	for side in [SIDE_LEFT, SIDE_TOP, SIDE_RIGHT, SIDE_BOTTOM]:
		var margin := _padding.x if side in [SIDE_LEFT, SIDE_RIGHT] else _padding.y
		style.set_texture_margin(side, margin)
		style.set_content_margin(side, margin)
	_normal_style = style

func _make_label() -> RichTextLabel:
	var label := RichTextLabel.new()
	label.scroll_active = false
	label.add_theme_color_override("default_color", Color.WHITE)
	_apply_face(label)
	return label

func _apply_face(label: RichTextLabel) -> void:
	UiType.paint_stock_effect(label, _face)
	if _face != null:
		label.add_theme_font_override("normal_font", _face)
		label.add_theme_font_size_override("normal_font_size", int(_face.get_meta("eu4_face")))
	else:
		label.remove_theme_font_override("normal_font")
		label.add_theme_font_size_override("normal_font_size", 18)

func _measure(label: RichTextLabel, text: String, bounds: Rect2) -> Vector2:
	var width := _natural_width(label, text)
	return _wrap(label, _fit_width(width, bounds)) + _padding * 2

func _natural_width(label: RichTextLabel, text: String) -> float:
	UiRichText.set_source(label, text, _cache)
	label.autowrap_mode = TextServer.AUTOWRAP_OFF
	return ceilf(label.get_content_width())

func _fit_width(width: float, bounds: Rect2) -> float:
	return clampf(width, 32.0,
		maxf(32.0, minf(_card_width, bounds.size.x) - _padding.x * 2))

func _wrap(label: RichTextLabel, width: float) -> Vector2:
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	label.size = Vector2(width, 0)
	label.size.y = label.get_content_height()
	return label.size

func _on_node_added(node: Node) -> void:
	if node is PopupPanel and node.theme_type_variation == &"TooltipPanel":
		var popup := node as PopupPanel
		popup.about_to_popup.connect(_prepare_native_tooltip.bind(popup))
	elif node is Control and node.has_meta("ui_text_tooltip"):
		_watch_text_tooltip(node)

func _prepare_native_tooltip(popup: PopupPanel) -> void:
	var native := popup.get_child(0) as Label if popup.get_child_count() > 0 else null
	if native == null or native.theme_type_variation != &"TooltipLabel":
		return
	_load_art()
	var theme := Theme.new()
	theme.set_stylebox("panel", "TooltipPanel", _normal_style)
	popup.theme = theme
	_native_tooltip = popup
	var label := _make_label()
	popup.add_child(label)
	_native_extent = _measure(label, native.text, _native_bounds(popup))
	# PopupPanel includes hidden children in its minimum size.
	native.text = ""
	native.add_theme_font_size_override("font_size", 1)
	native.hide()
	popup.visibility_changed.connect(func() -> void:
		if not popup.visible:
			return
		if is_instance_valid(_source):
			popup.hide.call_deferred()
		else:
			_place_native(popup))

static func _native_bounds(popup: PopupPanel) -> Rect2:
	var owner := popup.get_parent().get_window()
	var bounds := owner.get_visible_rect()
	if popup.is_embedded():
		return bounds
	var on_screen := owner.get_screen_transform() * bounds
	return on_screen.intersection(Rect2(DisplayServer.screen_get_usable_rect(owner.current_screen)))

func _place_native(popup: PopupPanel) -> void:
	var source := popup.get_parent()
	var viewport := source.get_viewport()
	var mouse := _pointer() if viewport == get_viewport() else viewport.get_mouse_position()
	var pointer := viewport.get_screen_transform() * mouse
	if popup.is_embedded():
		pointer = source.get_window().get_screen_transform().affine_inverse() * pointer
	var rect := placement_rect(_native_bounds(popup), pointer, _native_extent, _positions, true)
	popup.content_scale_factor = rect.size.x / _native_extent.x
	popup.size = Vector2i(rect.size.ceil())
	popup.position = Vector2i(rect.position.floor())

func begin_hover(source: Control, tooltip_id: String, scope_args: Dictionary) -> void:
	if _backend == null or tooltip_id.is_empty() or not source.is_visible_in_tree():
		return
	if _source == source and _id == tooltip_id and _args == scope_args:
		return
	_close()
	var document: Dictionary = _backend.get_tooltip(tooltip_id, scope_args)
	var content: String = document.get("text", "")
	if content.is_empty():
		return
	_start_hover(source)
	_id = tooltip_id
	_args = scope_args.duplicate()
	_apply_text(content, _document_details(document))
	var scope: Variant = document.get("subscribe_scope")
	var slice := _tooltip_slice(tooltip_id)
	if _context != null and scope != null and not slice.is_empty():
		_live = _context.create_child("tooltip:" + tooltip_id)
		if not _live.subscribe(slice, scope).is_empty():
			_live.watch(slice, _refresh)

func set_text_tooltip(source: Control, text: String, delayed_text: String) -> void:
	source.set_meta("ui_text_tooltip", [text, delayed_text])
	source.tooltip_text = ""
	_watch_text_tooltip(source)
	if _source == source and _id.is_empty():
		_apply_text(text, delayed_text)
	elif source.is_inside_tree() and source.get_viewport().gui_get_hovered_control() == source:
		_begin_text_hover(source)

func _watch_text_tooltip(source: Control) -> void:
	var entered := _begin_text_hover.bind(source)
	if source.mouse_entered.is_connected(entered):
		return
	if source.mouse_filter == Control.MOUSE_FILTER_IGNORE:
		source.mouse_filter = Control.MOUSE_FILTER_PASS
	source.mouse_entered.connect(entered)
	source.mouse_exited.connect(end_hover.bind(source))
	source.tree_exiting.connect(end_hover.bind(source))

func _begin_text_hover(source: Control) -> void:
	if source.has_meta("ui_tooltip_ref") or not source.is_visible_in_tree():
		return
	var content: Array = source.get_meta("ui_text_tooltip")
	if content[0].is_empty() or _source == source:
		return
	_close()
	_start_hover(source)
	_apply_text(content[0], content[1])

func _start_hover(source: Control) -> void:
	_source = source
	_hover_started = Time.get_ticks_msec()
	set_process(true)
	if is_instance_valid(_native_tooltip):
		_native_tooltip.hide()

func end_hover(source: Control) -> void:
	if _source == source:
		_close()

func _close() -> void:
	if _live != null:
		_live.dispose()
		_live = null
	_source = null
	_id = ""
	_text = ""
	_delayed_text = ""
	_revealed = false
	set_process(false)
	if is_instance_valid(_card):
		_card.hide()

func _refresh(_fields: Variant) -> void:
	var document: Dictionary = _backend.get_tooltip(_id, _args)
	_apply_text(document.get("text", ""), _document_details(document))

func _document_details(document: Dictionary) -> String:
	var imported: Array = _source.get_meta("ui_text_tooltip", ["", ""])
	return document.get("delayed_text", imported[1])

func _apply_text(text: String, delayed_text: String) -> void:
	if text.is_empty():
		_close()
		return
	delayed_text = delayed_text.strip_edges()
	if text == _text and delayed_text == _delayed_text:
		return
	_text = text
	_delayed_text = delayed_text
	_revealed = _can_reveal()
	_show()

func _can_reveal() -> bool:
	return not _delayed_text.is_empty() and Time.get_ticks_msec() - _hover_started >= DETAIL_DELAY_MS

func _process(_delta: float) -> void:
	if not is_instance_valid(_source) or not _source.is_visible_in_tree():
		_close()
	elif not _revealed and _can_reveal():
		_revealed = true
		_show()

static func _tooltip_slice(id: String) -> String:
	match id:
		"finance.loan", "finance.repay_loan", "finance.bankruptcy", "finance.income", "finance.expenses": return "economy"
		"finance.treasury", "finance.balance": return "finances"
		"country.manpower": return "manpower"
		"country.stability", "country.boost_stability", "country.power.adm", "country.power.dip", "country.power.mil": return "politics"
		"province.production", "province.autonomy": return "province.core"
		"province.coring": return "province.politics"
	return ""

func _show() -> void:
	_load_art()
	if _card == null:
		_card = Panel.new()
		_card.mouse_filter = Control.MOUSE_FILTER_IGNORE
		_card.mouse_behavior_recursive = Control.MOUSE_BEHAVIOR_DISABLED
		add_child(_card)
		_label = _make_label()
		_card.add_child(_label)
	_label.position = _padding
	_card.add_theme_stylebox_override("panel", _normal_style)
	var bounds := get_viewport().get_visible_rect()
	if _revealed:
		_show_details(bounds)
	else:
		if _details != null:
			_details.hide()
			_divider.hide()
		_extent = _measure(_label, _text, bounds)
	_place_card()
	_card.show()

func _show_details(bounds: Rect2) -> void:
	if _details == null:
		_details = _make_label()
		_card.add_child(_details)
		_divider = Control.new()
		_card.add_child(_divider)
		_divider.draw.connect(func() -> void:
			for x in range(0, int(_divider.size.x), 6):
				var y := floorf(DIVIDER_HEIGHT / 2.0) + 0.5
				_divider.draw_line(Vector2(x, y), Vector2(minf(x + 3, _divider.size.x), y), Color("b4aa99"), 1.0))
	var width := _fit_width(maxf(_natural_width(_label, _text), _natural_width(_details, _delayed_text)), bounds)
	var intro := _wrap(_label, width)
	_divider.position = _padding + Vector2(0, intro.y)
	_divider.size = Vector2(minf(width, 90.0), DIVIDER_HEIGHT)
	_divider.queue_redraw()
	_divider.show()
	_details.position = _divider.position + Vector2(0, DIVIDER_HEIGHT)
	var details := _wrap(_details, width)
	_details.show()
	_extent = Vector2(width, intro.y + DIVIDER_HEIGHT + details.y) + _padding * 2

func _pointer() -> Vector2:
	return _pointer_position if _pointer_position.is_finite() else get_viewport().get_mouse_position()

func _place_card() -> void:
	if not is_instance_valid(_source):
		return
	var rect := placement_rect(get_viewport().get_visible_rect(), _pointer(), _extent, _positions, true)
	_card.size = _extent
	_card.scale = Vector2.ONE * (rect.size.x / _extent.x)
	_card.position = rect.position

func inspect() -> Dictionary:
	if not is_instance_valid(_source):
		return {}
	return {"tooltip_id": _id, "rect": _card.get_global_rect(), "delayed_visible": _revealed}

func _input(event: InputEvent) -> void:
	if event is InputEventMouse:
		_pointer_position = event.position
	if event is InputEventMouseMotion:
		_place_card()
		if is_instance_valid(_native_tooltip) and _native_tooltip.visible:
			_place_native(_native_tooltip)

## 在与 pointer 相同的坐标系内返回提示框。默认保留滚动区宽度；整框缩放的提示传入 uniform_fit。
static func placement_rect(bounds: Rect2, pointer: Vector2, desired: Vector2, positions: Dictionary = {}, uniform_fit := false) -> Rect2:
	var threshold: Vector2 = positions.get("tooltip_offset_change_above_res", Vector2(1960, 1440))
	var gap: Vector2 = positions.get("tooltip_offset_small", Vector2(21, 24))
	if bounds.size.x >= threshold.x and bounds.size.y >= threshold.y:
		gap = positions.get("tooltip_offset_big", Vector2(42, 48))
	var preferred := pointer + gap
	var rect := Rect2(preferred, desired)
	if bounds.encloses(rect):
		return rect
	var best_area := 0.0
	var best_distance := INF
	var after := preferred.clamp(bounds.position, bounds.end)
	var before := (pointer - gap).clamp(bounds.position, bounds.end)
	rect = Rect2(preferred.clamp(bounds.position, (bounds.end - desired).max(bounds.position)), desired.min(bounds.size))
	for space: Rect2 in [
		Rect2(Vector2(bounds.position.x, after.y), Vector2(bounds.size.x, bounds.end.y - after.y)),
		Rect2(Vector2(after.x, bounds.position.y), Vector2(bounds.end.x - after.x, bounds.size.y)),
		Rect2(bounds.position, Vector2(bounds.size.x, before.y - bounds.position.y)),
		Rect2(bounds.position, Vector2(before.x - bounds.position.x, bounds.size.y)),
	]:
		if not space.has_area():
			continue
		var extent := desired.min(space.size)
		if uniform_fit:
			extent = desired * minf(extent.x / desired.x, extent.y / desired.y)
		var area := extent.x * extent.y
		var origin := preferred.clamp(space.position, (space.end - extent).max(space.position))
		var distance := origin.distance_squared_to(preferred)
		if area > best_area or (area == best_area and distance < best_distance):
			best_area = area
			best_distance = distance
			rect = Rect2(origin, extent)
	return rect

