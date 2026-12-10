# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const BINDER := "res://scenes/game/binders/economy_view_binder.gd"
const COIN := "GFX_icon_font_gold"
var _failures: Array[String] = []


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var stock := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	# The optional variant changes loan_background.x to -22 and pay_button.x to 353 in countryeconomyview.gui.
	var variant := OS.get_environment("AUGUSTUS_TEST_EU4_LOAN_VARIANT")
	if stock.is_empty():
		printerr("Set AUGUSTUS_TEST_EU4_DIR to the installed EU4 directory.")
		quit(2)
		return
	root.size = Vector2i(1280, 900)
	var game := root.get_node("GameSession")
	var error: String = game.load_game(stock)
	if error.is_empty():
		error = game.start_game("ENG")
	_expect(error.is_empty(), "loan fixture starts: " + error)
	if error.is_empty():
		await _check(game, stock, false)
		if not variant.is_empty():
			await _check(game, variant, true)
	if _failures.is_empty():
		print("[ECONOMY_LOAN_LAYOUT] PASS")
	else:
		for failure: String in _failures:
			printerr("[ECONOMY_LOAN_LAYOUT] " + failure)
	quit(int(not _failures.is_empty()))


func _check(game: Node, directory: String, changed: bool) -> void:
	var script: GDScript = load(BINDER)
	var economy: Control = script.new()
	root.add_child(economy)
	economy.setup(directory)
	var view: UiView = economy.view
	var list := view.get_control("loans_listbox") as ScrollContainer
	_expect(list != null, "opens the installed loan list")
	if list == null:
		economy.free()
		return
	var items := list.get_node("Items") as VBoxContainer
	while items.get_child_count() < 3:
		var count := items.get_child_count()
		var result: Dictionary = await game.dispatch_command("take_loan")
		if not result.ok or not await _wait_until(func() -> bool: return items.get_child_count() > count):
			_expect(false, "taking a loan adds the matching item: %s" % result)
			economy.free()
			return
	(view.get_control("repay_loan") as Button).pressed.emit()

	var template: Control = economy.runtime.top_level_template("countryeconomyview_loanrepayitem")
	var template_art := view.get_control_in(template, "loan_background") as TextureRect
	var tag := "variant" if changed else "stock"
	for factor: float in [0.85, 1.25]:
		economy.scale = Vector2.ONE * factor
		await process_frame
		var label := "%s at %s" % [tag, factor]
		var clip: Rect2 = script.ART._loan_clip_rect(list, template_art)
		_expect(list.clip_contents and list.draw.is_connected(script.ART._fit_loan_clip.bind(list, template_art))
			and clip.end.y == list.size.y, label + " retains scroll clipping at the list bottom")
		var to_screen := list.get_global_transform_with_canvas()
		var first := items.get_child(0) as Control
		var second := items.get_child(1) as Control
		_expect(first.position.x == second.position.x
			and second.position.y - first.position.y == template.size.y + items.get_theme_constant("separation"),
			label + " row pitch follows the declared row height and list spacing")
		var keep_id: int = _loan(first).loan_id
		var pay_id: int = _loan(second).loan_id
		var pay := view.get_control_in(second, "pay_button") as Button
		var presses := [0]
		pay.pressed.connect(func() -> void: presses[0] += 1)
		for row: Control in [first, second]:
			_check_row(game, view, row, to_screen * clip, to_screen * Rect2(Vector2.ZERO, list.size), changed, label)
		var button_to_screen := pay.get_global_transform_with_canvas()
		if changed:
			_click(button_to_screen * Vector2(-10.0, pay.size.y * 0.5))
			_expect(presses[0] == 0, label + " previous button location does not repay")
		_click(button_to_screen * (pay.size * 0.5))
		_expect(presses[0] == 1 and await _wait_until(func() -> bool: return not _contains_loan(game, pay_id))
			and _contains_loan(game, keep_id), label + " clicking the loaded button repays only the second loan")
		_expect(await _wait_until(func() -> bool: return second.get_parent() != items),
			label + " repaid row is removed from the list")
	economy.free()


func _check_row(game: Node, view: UiView, row: Control, clip: Rect2, nominal_clip: Rect2, changed: bool, tag: String) -> void:
	var art := view.get_control_in(row, "loan_background") as TextureRect
	var lender := view.get_control_in(row, "loan_lender") as RichTextLabel
	var amount := view.get_control_in(row, "loan_amount_interest") as RichTextLabel
	var expiry := view.get_control_in(row, "loan_expire") as RichTextLabel
	var pay := view.get_control_in(row, "pay_button") as Button
	var art_pixels := _pixels(art, art.texture)
	var button_pixels := _pixels(pay, (pay.get_theme_stylebox("normal") as StyleBoxTexture).texture)
	_expect(art_pixels.has_area() and art_pixels.position.x < nominal_clip.position.x
		and clip.grow(0.01).encloses(art_pixels), tag + " preserves the actual DDS frame beyond the nominal left edge")
	_expect(art.position == Vector2(-22 if changed else -16, -5) and pay.position == Vector2(353 if changed else 337, 15)
		and art_pixels.encloses(button_pixels) and button_pixels.position.x > amount.get_global_rect().end.x,
		tag + " frame and Repay use the authored offsets and occupy separate columns")
	_expect(lender.position == Vector2(6, 6) and amount.position == Vector2(6, 23) and expiry.position == Vector2(6, 40)
		and lender.get_line_count() == 1 and amount.get_line_count() == 1 and expiry.get_line_count() == 1,
		tag + " text keeps the three authored line origins")
	var loan := _loan(row)
	var icons: Array = amount.get_meta("ui_rich_segments").filter(func(segment: Dictionary) -> bool: return segment.kind == "icon")
	var coin := view.runtime.font_cache.inline_icon(COIN)
	_expect(lender.get_parsed_text().contains(game.assets.localise_eu4("BANK"))
		and amount.get_parsed_text().contains(str(loan.principal))
		and amount.get_parsed_text().contains(str(loan.interest_percent))
		and icons.size() == 1 and icons[0].sprite == COIN and coin.get_image().get_used_rect().has_area()
		and expiry.get_parsed_text().contains(loan.due_on) and not pay.disabled,
		tag + " row shows its lender, principal, gold icon, interest, date and repayment state")


func _contains_loan(game: Node, loan_id: int) -> bool:
	var economy: Dictionary = game.session.get_country_economy_info("ENG")
	return economy.loans.any(func(loan: Dictionary) -> bool: return loan.id == loan_id)


static func _loan(row: Control) -> Dictionary:
	return (row.get_meta("loan_context") as UiDataContext).resolve("loan")


static func _pixels(control: Control, texture: Texture2D) -> Rect2:
	var image := texture.get_image()
	var bounds := Rect2(image.get_used_rect())
	var ratio := control.size / Vector2(image.get_size())
	return control.get_global_transform_with_canvas() * Rect2(bounds.position * ratio, bounds.size * ratio)


func _wait_until(condition: Callable) -> bool:
	var deadline := Time.get_ticks_msec() + 3000
	while not condition.call() and Time.get_ticks_msec() < deadline:
		await process_frame
	return condition.call()


func _click(point: Vector2) -> void:
	var motion := InputEventMouseMotion.new()
	motion.position = point
	motion.global_position = point
	root.push_input(motion, true)
	for pressed: bool in [true, false]:
		var event := InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = pressed
		event.position = point
		event.global_position = point
		root.push_input(event, true)


func _expect(ok: bool, message: String) -> void:
	if not ok:
		_failures.append(message)
