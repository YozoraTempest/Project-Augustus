# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var viewport: SubViewport


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 1:
		printerr("Expected: <EU4 directory with Domination>")
		quit(2)
		return
	var game := root.get_node("GameSession")
	var error: String = game.load_game(args[0])
	if error.is_empty():
		error = game.start_game("TUR")
	if error.is_empty():
		viewport = SubViewport.new()
		viewport.size = Vector2i(1920, 1080)
		root.add_child(viewport)
		error = await _check(game, args[0])
		viewport.queue_free()
		await process_frame
	if game.is_started():
		game.clear_game()
	if not error.is_empty():
		printerr(error)
		quit(1)
		return
	print("AUGUSTUS_CI_COUNTRY_MODIFIERS_CHECK_OK")
	quit()


func _check(game: Node, directory: String) -> String:
	var loaded: Dictionary = game.assets.load_ui_document(directory, "interface/countrygovernmentview.gui")
	if not loaded.ok:
		return "Government view declaration unavailable"
	var document: Dictionary = loaded.document.duplicate(true)
	var window: Dictionary = document.templates.countrygovernmentview
	var moved := -1.0
	for slot: Dictionary in window.children:
		if slot.name == "modifier_view_button":
			slot.layout.mode.position.x += 9
			moved = slot.layout.mode.position.x
	var page: Control = load("res://scenes/game/binders/eu4_country_politics_page.gd").new("government")
	viewport.add_child(page)
	var origin: Dictionary = window.layout.mode.show_position
	page.setup(directory, Vector2(origin.x, origin.y), document)
	await process_frame
	await process_frame
	var view: RefCounted = page.view
	var button := view.get_control("modifier_view_button") as BaseButton
	if button == null or button.disabled or not is_equal_approx(button.position.x, moved):
		return "Modifier button did not follow the changed declaration"
	var icon := view.get_control_in(view.get_control("modifiers_box_1"), "icon") as TextureRect
	var data: Dictionary = game.session.get_country_modifier_overview(false)
	if data.get("icons", []).size() != 1 or icon == null or not icon.is_visible_in_tree():
		return "Expected one visible opening country modifier"
	var effect := "ottoman_decadence_gain_modifier"
	var art: Texture2D = game.ui_font_cache.texture_from_path(directory.path_join("gfx/interface/ideas_EU4/monthly_ottoman_decadence.dds"))
	if art == null or icon.texture != art:
		return "Expected the first declared effect's artwork on the opening modifier"
	var source: String = game.assets.localise_eu4("rise_of_the_ottomans")
	var value: String = game.assets.localise_eu4(effect) + ": §G-50.0%§!"
	if source.is_empty() or source not in data.icons[0].tooltip or value not in data.icons[0].tooltip:
		return "Opening tooltip omitted the source or inverted benefit"
	var hit := button.get_global_rect()
	var panel: Control = view.get_control("modifier_view")
	_click(Vector2(hit.position.x - 4, hit.get_center().y))
	if panel == null or panel.is_visible_in_tree():
		return "Modifier panel missing or still responding at the old button edge"
	_click(Vector2(hit.end.x - 4, hit.get_center().y))
	await process_frame
	if not panel.is_visible_in_tree():
		return "The moved button did not open country modifiers"
	var rows: Array = game.session.get_country_modifier_overview(true).rows
	var problem := _check_opening_effects(game, rows)
	if not problem.is_empty():
		return problem
	var privilege: String = game.assets.localise_eu4("estate_dhimmi_guaranteed_autonomy")
	var estate_name := ""
	var land := 0
	var land_source := ""
	for estate: Dictionary in game.session.get_estates_overview().estates:
		if estate.estate_id == "estate_dhimmi":
			estate_name = estate.name
			for part: Dictionary in estate.loyalty_breakdown:
				if part.key == "estate_land_ownership_modifier":
					land = part.value_milli
					land_source = part.name
	var expected := {}
	if estate_name.is_empty():
		print("Dhimmi checks skipped: estate unavailable (requires The Cossacks or King of Kings)")
	else:
		if privilege.is_empty() or land <= 0:
			return "Expected the opening Dhimmi privilege and land ownership"
		var loyalty := ("%.1f" % (5.0 + land / 1000.0)).trim_suffix(".0")
		expected["dhimmi_influence_modifier"] = "§Y+5%§!"
		expected["dhimmi_loyalty_modifier"] = "§G+" + loyalty + "%§!"
	var matches := 0
	for row: Dictionary in rows:
		if expected.has(row.id):
			var label: String = game.assets.localisation_source(row.id).replace("[Country.GetDhimmiName]", estate_name)
			if row.icon != row.id or row.text != label + ": " + expected[row.id]:
				return "Wrong estate modifier label, icon, color or amount: " + row.text
			if row.tooltip.count(privilege) != 1:
				return "Expected the Dhimmi privilege once in " + row.id
			if row.id == "dhimmi_loyalty_modifier" and row.tooltip.count(land_source) != 1:
				return "Expected land ownership once in Dhimmi loyalty equilibrium"
			expected.erase(row.id)
		elif row.id in ["dhimmi_influence_modifier", "dhimmi_loyalty_modifier"]:
			return "Duplicate estate modifier: " + row.id
		if row.id == "monthly_ottoman_decadence":
			return "A suppressed monthly effect entered the totals"
		if row.id == effect:
			matches += 1
			if row.text != value or row.tooltip.count(source) != 1:
				return "Gain total or its source was counted incorrectly"
	if not expected.is_empty():
		return "Missing estate modifiers: " + str(expected.keys())
	return "" if matches == 1 else "Expected one gain modifier in the expanded list"


func _check_opening_effects(game: Node, rows: Array) -> String:
	var base: String = game.assets.localise_eu4("base_values")
	var yes: String = "§G" + game.assets.localise_eu4("LEDGER_YES") + "§!"
	var checks := {
		"HasMarines": ["has_marines", "MODIFIER_HAS_MARINES", yes, [base + ": " + yes]],
		"CavToInfRatio": ["cav_to_inf_ratio", "MODIFIER_CAV_TO_INF_RATIO", "§G+60.0%§!", [
			base + ": §G+50%§!", game.assets.localise_eu4("sunni") + ": §G+10%§!"]],
		"Discipline": ["discipline", "MODIFIER_DISCIPLINE", "§G+5.0%§!", [
			game.assets.localise_eu4("TUR_ideas_start") + ": §G+5%§!"]],
		"GoverningCapacity": ["governing_capacity", "MODIFIER_GOVERNING_CAPACITY", "§G+550§!", [
			base + ": §G+200.000§!", game.assets.localise_eu4("GOV_RANK") + " 2: §G+200.000§!",
			game.assets.localise_eu4("ottoman_government") + ": §G+150.000§!"]],
	}
	if not game.session.get_country_religion_overview().get("school", "").is_empty():
		checks["AdmTechCostModifier"] = ["adm_tech_cost_modifier", "adm_tech_cost_modifier", "§G-5.0%§!", [
			game.assets.localise_eu4("hanafi_school") + ": §G-5%§!"]]
	for row: Dictionary in rows:
		if not checks.has(row.id):
			continue
		var spec: Array = checks[row.id]
		var label: String = game.assets.localise_eu4(spec[1])
		if label.is_empty() or row.icon != spec[0] or row.text != label + ": " + spec[2]:
			return "Wrong opening modifier %s: %s" % [row.id, row.text]
		for part: String in spec[3]:
			if row.tooltip.count(part) != 1:
				return "Expected one contribution %s in %s" % [part, row.tooltip]
		checks.erase(row.id)
	return "" if checks.is_empty() else "Missing opening modifiers: " + str(checks.keys())


func _click(point: Vector2) -> void:
	var motion := InputEventMouseMotion.new()
	motion.position = point
	motion.global_position = point
	viewport.push_input(motion, true)
	for down in [true, false]:
		var click := InputEventMouseButton.new()
		click.position = point
		click.global_position = point
		click.button_index = MOUSE_BUTTON_LEFT
		click.pressed = down
		viewport.push_input(click, true)
