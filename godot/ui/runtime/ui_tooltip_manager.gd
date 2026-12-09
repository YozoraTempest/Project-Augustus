# SPDX-License-Identifier: GPL-3.0-only
class_name UiTooltipManager
extends CanvasLayer

const MAX_DEPTH := 4
const HOVER_OPEN_MS := 220
const LOCK_DELAY_MS := 600
const CLOSE_GRACE_MS := 180
const FALLBACK_VIEWPORT := Vector2(1280, 720)
const CARD_WIDTH := 360.0
const EDGE := 8.0
const GAP := 12.0
const POSITIVE := Color("a6d39b")
const NEGATIVE := Color("ef9d92")

class TooltipCard extends Panel:
	var tooltip_id: String
	var source: Control
	var scope_args: Dictionary
	var document: Dictionary
	var anchor: Vector2
	var opened_at: int
	var away_ms: int
	var locked: bool
	var context: UiDataContext
	var content: VBoxContainer
	var progress: ProgressBar
	var scroll: ScrollContainer

var _backend: Object
var _context: UiDataContext
var _cache: UiFontCache
var _stack: Array[TooltipCard] = []
var _pool: Array[TooltipCard] = []
var _pending: Dictionary = {}
var _clock_ms := 0
var _process_fraction := 0.0
var _normal_style: StyleBoxFlat
var _locked_style: StyleBoxFlat

func _init(backend: Object = null, context: UiDataContext = null, cache: UiFontCache = null) -> void:
	layer = 100
	_backend = backend
	_context = context
	_cache = cache
	_normal_style = StyleBoxFlat.new()
	_normal_style.bg_color = Color("172028")
	_normal_style.border_color = Color("6f7b85")
	_normal_style.set_border_width_all(1)
	_normal_style.set_corner_radius_all(5)
	_locked_style = _normal_style.duplicate()
	_locked_style.border_color = Color("d9b875")

func _ready() -> void:
	var game := get_node_or_null("/root/GameSession")
	if _backend == null and game != null:
		_backend = game.session
		_context = game.ui_root_context
		_cache = game.ui_font_cache

func _exit_tree() -> void:
	close_all()

func _process(delta: float) -> void:
	if _pending.is_empty() and _stack.is_empty():
		return
	var elapsed := _process_fraction + delta * 1000.0
	var whole_ms := int(elapsed)
	_process_fraction = elapsed - whole_ms
	step_clock_ms(whole_ms, get_viewport().get_mouse_position())

func begin_hover(source: Control, tooltip_id: String, scope_args: Dictionary, depth: int = 0) -> void:
	if tooltip_id.is_empty() or not is_instance_valid(source) or not _can_open(tooltip_id, depth):
		return
	if _pending.get("source") == source and _pending.get("id") == tooltip_id:
		return
	_pending = {"source": source, "id": tooltip_id, "scope_args": scope_args.duplicate(true),
		"depth": depth, "opens_at": _clock_ms + HOVER_OPEN_MS}

func end_hover(source: Control) -> void:
	if _pending.get("source") == source:
		_pending.clear()

func detach_source(source: Control) -> void:
	end_hover(source)
	for index in _stack.size():
		if _stack[index].source == source:
			while _stack.size() > index:
				_pop()
			break

func handle_source_input(event: InputEvent, source: Control) -> void:
	if _stack.is_empty() or (_stack.back() as TooltipCard).source != source:
		return
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_MIDDLE:
		if lock_top():
			source.accept_event()

func lock_top() -> bool:
	if _stack.is_empty():
		return false
	var card := _stack.back() as TooltipCard
	if not card.document.get("lockable", false):
		return false
	if card.locked:
		return true
	card.locked = true
	card.mouse_behavior_recursive = Control.MOUSE_BEHAVIOR_INHERITED
	card.add_theme_stylebox_override("panel", _locked_style)
	card.progress.value = LOCK_DELAY_MS
	_subscribe(card)
	return true

func step_clock_ms(delta_ms: int, pointer_pos: Vector2) -> void:
	_clock_ms += delta_ms
	for card in _stack:
		_place(card)
	if not _pending.is_empty() and _clock_ms >= _pending.opens_at:
		var pending := _pending
		_pending = {}
		if _source_contains(pending.source, pointer_pos):
			_open(pending, pointer_pos)
	var remaining := delta_ms
	while not _stack.is_empty():
		var card := _stack.back() as TooltipCard
		var on_source := _source_contains(card.source, pointer_pos)
		if not card.locked:
			if not on_source:
				_pop()
				continue
			card.progress.value = _clock_ms - card.opened_at
			if _clock_ms - card.opened_at >= LOCK_DELAY_MS:
				lock_top()
			break
		if on_source or card.get_rect().grow(GAP).has_point(pointer_pos):
			card.away_ms = 0
			break
		var until_close := CLOSE_GRACE_MS - card.away_ms
		if remaining < until_close:
			card.away_ms += remaining
			break
		remaining -= until_close
		_pop()

func close_all() -> void:
	_pending.clear()
	while not _stack.is_empty():
		_pop()

func stack_depth() -> int:
	return _stack.size()

func is_top_locked() -> bool:
	return not _stack.is_empty() and (_stack.back() as TooltipCard).locked

func stack_snapshot() -> Array[Dictionary]:
	var layers: Array[Dictionary] = []
	for depth in _stack.size():
		var card := _stack[depth]
		layers.append({"tooltip_id": card.tooltip_id, "depth": depth,
			"locked": card.locked, "rect": card.get_rect()})
	return layers

func _input(event: InputEvent) -> void:
	if _stack.is_empty():
		return
	if event.is_action_pressed("ui_cancel"):
		close_all()
		get_viewport().set_input_as_handled()
	elif event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_MIDDLE:
		var card := _stack.back() as TooltipCard
		if card.get_rect().has_point(event.position) and lock_top():
			get_viewport().set_input_as_handled()

func _can_open(id: String, depth: int) -> bool:
	if depth < 0 or depth >= MAX_DEPTH or depth > _stack.size():
		return false
	if depth > 0 and not _stack[depth - 1].locked:
		return false
	for card in _stack:
		if card.tooltip_id.replace("concept.", "concept:") == id.replace("concept.", "concept:"):
			return false
	return true

func _open(request: Dictionary, pointer: Vector2) -> void:
	if _backend == null or not _can_open(request.id, request.depth):
		return
	var doc: Dictionary = _backend.get_tooltip(request.id, request.scope_args)
	if doc.is_empty():
		return
	while _stack.size() > request.depth:
		_pop()
	var card: TooltipCard = _new_card() if _pool.is_empty() else _pool.pop_back()
	card.move_to_front()
	card.tooltip_id = request.id
	card.source = request.source
	card.scope_args = request.scope_args
	card.anchor = pointer
	card.opened_at = request.opens_at
	card.away_ms = 0
	card.locked = false
	card.progress.value = 0
	card.mouse_behavior_recursive = Control.MOUSE_BEHAVIOR_DISABLED
	card.add_theme_stylebox_override("panel", _normal_style)
	_stack.append(card)
	_render(card, doc)
	card.show()
	_place(card)

func _pop() -> void:
	var card: TooltipCard = _stack.pop_back()
	end_hover(card)
	if card.context != null:
		card.context.dispose()
		card.context = null
	card.source = null
	card.document = {}
	card.scope_args = {}
	card.hide()
	_pool.append(card)

func _subscribe(card: TooltipCard) -> void:
	var scope: Variant = card.document.get("subscribe_scope")
	if _context == null or scope == null:
		return
	var slice := _tooltip_slice(card.tooltip_id)
	if slice.is_empty():
		return
	card.context = _context.create_child("tooltip:" + card.tooltip_id)
	if not card.context.subscribe(slice, scope).is_empty():
		card.context.watch(slice, _refresh.bind(card))

func _refresh(_fields: Variant, card: TooltipCard) -> void:
	var depth := _stack.find(card)
	if depth < 0:
		return
	var args := card.scope_args.duplicate()
	args["scope"] = card.document.subscribe_scope
	var doc: Dictionary = _backend.get_tooltip(card.tooltip_id, args)
	if doc.is_empty():
		for _index in _stack.size() - depth:
			_pop()
	elif doc != card.document:
		_render(card, doc)
		_place(card)

static func _tooltip_slice(id: String) -> String:
	match id:
		"finance.loan", "finance.bankruptcy": return "economy"
		"finance.treasury", "finance.balance", "finance.balance_breakdown": return "finances"
		"country.manpower": return "manpower"
		"country.stability", "country.power.adm", "country.power.dip", "country.power.mil": return "politics"
		"province.production", "province.autonomy": return "province.core"
		"province.coring": return "province.politics"
	return ""

func _new_card() -> TooltipCard:
	var card := TooltipCard.new()
	card.mouse_filter = Control.MOUSE_FILTER_STOP
	card.hide()
	add_child(card)
	card.scroll = ScrollContainer.new()
	card.scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	card.scroll.vertical_scroll_mode = ScrollContainer.SCROLL_MODE_SHOW_NEVER
	card.add_child(card.scroll)
	card.content = VBoxContainer.new()
	card.content.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	card.scroll.add_child(card.content)
	card.progress = ProgressBar.new()
	card.progress.show_percentage = false
	card.progress.max_value = LOCK_DELAY_MS
	card.add_child(card.progress)
	return card

func _render(card: TooltipCard, doc: Dictionary) -> void:
	card.document = doc
	for child in card.content.get_children():
		child.free()
	_rich_label(card, doc.title, 18, Color("fae3af"))
	if doc.get("subtitle") != null:
		_rich_label(card, doc.subtitle, 15, Color("c5dbea"))
	for block: Dictionary in doc.blocks:
		match block.kind:
			"paragraph": _rich_label(card, block.segments, 14)
			"action_hint": _rich_label(card, block.segments, 13, Color("b7c4d0"))
			"divider": card.content.add_child(HSeparator.new())
			"breakdown_table":
				var heading: Variant = block.title
				if heading != null:
					_rich_label(card, [{"kind": "plain", "text": heading}], 14, Color("fae3af"))
				for row: Dictionary in block.rows:
					_add_row(card.content, row)
	card.progress.visible = doc.get("lockable", false)

func _rich_label(card: TooltipCard, segments: Array, font_size: int, color: Color = Color.WHITE) -> void:
	var label := RichTextLabel.new()
	label.fit_content = true
	label.scroll_active = false
	label.custom_maximum_size.x = CARD_WIDTH - EDGE * 2
	label.add_theme_font_size_override("normal_font_size", font_size)
	label.add_theme_color_override("default_color", color)
	UiRichText.render(label, segments, _cache)
	label.meta_hover_started.connect(_concept_hover.bind(card))
	label.meta_hover_ended.connect(_concept_ended.bind(card))
	label.meta_clicked.connect(_concept_clicked.bind(card))
	card.content.add_child(label)

func _add_row(content: VBoxContainer, row: Dictionary) -> void:
	var line := HBoxContainer.new()
	var source := Label.new()
	source.text = row.source_label
	source.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	source.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	line.add_child(source)
	var amount := Label.new()
	amount.text = row.delta_text
	match row.polarity:
		"positive": amount.add_theme_color_override("font_color", POSITIVE)
		"negative": amount.add_theme_color_override("font_color", NEGATIVE)
	line.add_child(amount)
	content.add_child(line)

func _concept_hover(meta: Variant, card: TooltipCard) -> void:
	var depth := _stack.find(card)
	if depth < 0:
		return
	begin_hover(card, meta.tooltip_id, card.scope_args, depth + 1)

func _concept_ended(meta: Variant, card: TooltipCard) -> void:
	if _pending.get("id") == meta.tooltip_id:
		end_hover(card)

func _concept_clicked(meta: Variant, card: TooltipCard) -> void:
	var depth := _stack.find(card)
	if depth < 0:
		return
	_open({"id": meta.tooltip_id, "source": card, "scope_args": card.scope_args,
		"depth": depth + 1, "opens_at": _clock_ms}, get_viewport().get_mouse_position())

func _place(card: TooltipCard) -> void:
	var viewport := get_viewport().get_visible_rect().size if is_inside_tree() else Vector2.ZERO
	if DisplayServer.get_name() == "headless" and is_inside_tree() and get_viewport() is Window:
		viewport = FALLBACK_VIEWPORT
	if viewport.x <= 0.0 or viewport.y <= 0.0:
		viewport = FALLBACK_VIEWPORT
	var bounds := viewport - Vector2.ONE * EDGE * 2
	var footer := 6.0 if card.progress.visible else 0.0
	var height := card.content.get_combined_minimum_size().y + EDGE * 2 + footer
	var extent := Vector2(minf(CARD_WIDTH, bounds.x), minf(height, bounds.y)).max(Vector2.ONE)
	var origin := card.anchor + Vector2.ONE * GAP
	if origin.x + extent.x > viewport.x - EDGE:
		origin.x = card.anchor.x - GAP - extent.x
	if origin.y + extent.y > viewport.y - EDGE:
		origin.y = card.anchor.y - GAP - extent.y
	card.position = origin.clamp(Vector2.ONE * EDGE, (viewport - extent - Vector2.ONE * EDGE).max(Vector2.ONE * EDGE))
	card.size = extent
	card.scroll.position = Vector2.ONE * EDGE
	card.scroll.size = (extent - Vector2(EDGE * 2, EDGE * 2 + footer)).max(Vector2.ONE)
	card.progress.position = Vector2(EDGE, extent.y - EDGE - footer)
	card.progress.size = Vector2(maxf(1.0, extent.x - EDGE * 2), footer)

static func _source_contains(source: Control, point: Vector2) -> bool:
	if not is_instance_valid(source) or not source.is_visible_in_tree():
		return false
	var local := source.get_global_transform_with_canvas().affine_inverse() * point
	return Rect2(Vector2.ZERO, source.size).has_point(local)
