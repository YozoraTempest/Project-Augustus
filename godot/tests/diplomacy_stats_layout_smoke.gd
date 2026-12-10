# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const GUI := "interface/countrydiplomacyview.gui"
const FRAME := "countrydiplomacyview"
const LAYOUT := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const STOCK_VALUES := {
	"cultures": "–", "stability": "-2", "adm": "3", "policies": "–", "prestige": "0",
	"dip": "9", "spy": "–", "ideas": "–", "mil": "12", "revanchism": "–", "score": "–",
	"corruption": "–", "land_forcelimit": "29k", "naval_forcelimit": "–", "manpower": "507k",
}

var _failed := false

func _initialize() -> void:
	_run.call_deferred()

func _run() -> void:
	var stock := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if stock.is_empty():
		printerr("Set AUGUSTUS_TEST_EU4_DIR to the installed EU4 directory.")
		quit(2)
		return
	var stock_right := _check_directory(stock)
	var changed := OS.get_environment("AUGUSTUS_TEST_EU4_LAYOUT_VARIANT")
	if not changed.is_empty():
		_expect(not is_equal_approx(stock_right, _check_directory(changed)), "the modified GUI moves the manpower text box")
	if not _failed:
		print("[DIPLOMACY_STATS_LAYOUT] PASS")
	quit(int(_failed))

func _check_directory(directory: String) -> float:
	var game := root.get_node("GameSession")
	var frame: Dictionary = game.assets.load_ui_document(directory, GUI).document.templates[FRAME]
	var page = load("res://scenes/game/binders/eu4_diplomacy_page.gd").new()
	root.add_child(page)
	page.setup(directory)
	_expect(page.available, "diplomacy page loads the original interface")
	page._country = {"name": "Example", "stability": -2, "adm_tech": 3, "dip_tech": 9, "mil_tech": 12,
		"manpower": {"available": 507000, "capacity": 619000},
		"armies": [{"strength": 17010, "regiment_count": 18}, {"strength": 11990, "regiment_count": 12}]}
	page._diplomacy = {"land_force_limit": 41, "prestige": 0}
	page._present_country()
	page._present_diplomacy()
	_expect(page.view.get_control("land_forcelimit_icon").tooltip_text.ends_with(": 29000"),
		"the army tooltip keeps the exact soldier count, not the regiment count or force limit")
	_expect(page.view.get_control("manpower_icon").tooltip_text.ends_with(": 507000"),
		"the reserve tooltip uses the available count, not the reserve capacity")
	for zoom: float in [0.85, 1.25]:
		page.scale = Vector2.ONE * zoom
		for key: String in STOCK_VALUES:
			_check_value(page, frame, key, STOCK_VALUES[key], zoom)
		for sample: Array in [["manpower", 999, "999"], ["manpower", 1000, "1k"],
			["manpower", 1800, "1k"], ["manpower", 20500, "20k"], ["manpower", 1234567, "1M"],
			["manpower", null, "–"], ["prestige", -100, "-100"], ["naval_forcelimit", 22, "22"]]:
			page._stat(sample[0], sample[1], "")
			_check_value(page, frame, sample[0], sample[2], zoom)
		page._present_country()
		page._present_diplomacy()
	page._country.armies = []
	page._present_country()
	_check_value(page, frame, "land_forcelimit", "0", 1.25)
	page.tag = "FRA"
	page._pending_refresh = 0
	page._on_world_committed({"domains": page.MILITARY, "reset": false, "month_ticked": false,
		"date_changed": false, "countries": PackedStringArray(["FRA"])})
	_expect((page._pending_refresh & page.READ_COUNTRY) != 0,
		"a military change for the displayed country refreshes soldier strength")
	var right := _get_text(page, "manpower").get_rect().end.x
	page.free()
	return right

func _check_value(page: Control, frame: Dictionary, key: String, expected: String, zoom: float) -> void:
	var label := _get_text(page, key)
	var spec := LAYOUT.child(frame, key + "_value")
	var border := UiBuilder._extension_object(spec.extensions, "bordersize")
	var position := LAYOUT.shown(spec) + Vector2(float(border.x), float(border.y))
	var right := LAYOUT.shown(spec).x + LAYOUT.point(spec.layout.mode.max_size).x
	var right_on_screen := label.get_global_transform() * Vector2(label.size.x, 0.0)
	_expect(label.get_parsed_text() == expected, "%s at %s: expected %s, got %s" % [key, zoom, expected, label.get_parsed_text()])
	_expect(label.horizontal_alignment == HORIZONTAL_ALIGNMENT_RIGHT and label.has_meta("eu4_bitmap_font")
		and label.get_line_count() == 1 and label.get_content_width() <= label.size.x and label.scale == Vector2.ONE,
		key + " fits one line at the original bitmap font proportions")
	_expect(label.position.is_equal_approx(position), key + " keeps the declared top and left text insets")
	_expect(is_equal_approx(right_on_screen.x, (page.get_global_transform() * Vector2(right, 0.0)).x),
		key + " right-aligns to the end of the declared maxWidth")

func _get_text(page: Control, key: String) -> RichTextLabel:
	return page.view.get_control(key + "_value") as RichTextLabel

func _expect(ok: bool, message: String) -> void:
	if not ok:
		_failed = true
		printerr("[DIPLOMACY_STATS_LAYOUT] " + message)
