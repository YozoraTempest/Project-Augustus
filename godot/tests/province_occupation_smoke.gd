# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var _failures: Array[String] = []


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if directory.is_empty():
		printerr("Set AUGUSTUS_TEST_EU4_DIR to the EU4 installation directory.")
		quit(1)
		return
	var game := root.get_node("GameSession")
	var province: Control = load("res://scenes/game/binders/province_view_binder.gd").new()
	root.add_child(province)
	province.setup(directory)
	var label := province.view.get_control("occupied_by") as RichTextLabel
	if label == null or not province.uses_eu4_window():
		printerr("The original province occupation label did not mount.")
		quit(1)
		return
	var source: String = game.assets.localisation_source("PROVVIEW_OCCUPIED_BY")
	_expect("$WHO$" in source, "the original translation contains a country placeholder")
	_expect(not label.visible, "no occupation label before selecting a province")
	var owner_name: String = game.assets.localisation_source("BYZ")
	var province_info := {"id": 151, "kind": "land", "name": "Constantinople", "owner": "BYZ",
		"owner_name": owner_name, "controller": "BYZ", "controller_name": owner_name,
		"trade_good": null, "trade_good_frame": null, "religion_icon": null}
	# 当前围攻方和已取得控制权的国家是不同的数据。
	province_info.occupation_occupier_name = game.assets.localisation_source("ENG")
	province.show_info(province_info.duplicate())
	province.set_panel_open(true)
	UiRuntime.WINDOW_MOTION.set_immediate(province.runtime.focus, true)
	_expect(not label.is_visible_in_tree(), "the owner still controls the province")

	for tag in ["TUR", "FRA"]:
		var name: String = game.assets.localisation_source(tag)
		province_info.controller = tag
		province_info.controller_name = name
		province.show_info(province_info.duplicate())
		var text := label.get_parsed_text()
		_expect(label.is_visible_in_tree() and name in text and tag not in text and owner_name not in text
			and province_info.occupation_occupier_name not in text and "$WHO$" not in text,
			"the mounted label names the current controller: " + name)
		_expect(label.get_meta("ui_rich_segments", []) == game.assets.compile_rich_text(source.replace("$WHO$", name)),
			"the mounted label keeps the declared wording and colors")
		_expect(province.view.get_control("occupied_by_shield").is_visible_in_tree(), "the occupier's shield is visible")

	var unoccupied := province_info.duplicate()
	unoccupied.merge({"id": 149, "name": "Edirne", "owner": "TUR", "controller": "TUR",
		"owner_name": game.assets.localisation_source("TUR"), "controller_name": game.assets.localisation_source("TUR")}, true)
	province.show_info(unoccupied)
	_expect(not label.is_visible_in_tree(), "selecting another province clears the occupation caption")
	province.show_info(province_info.duplicate())
	_expect(label.is_visible_in_tree() and province_info.controller_name in label.get_parsed_text(),
		"reselecting the occupied province restores the correct controller")
	province_info.controller = "BYZ"
	province_info.controller_name = owner_name
	province.show_info(province_info)
	_expect(not label.is_visible_in_tree() and not province.view.get_control("occupied_by_shield").is_visible_in_tree(),
		"liberation hides the caption and occupier's shield without changing selection")
	province.free()
	for failure in _failures:
		printerr("[PROVINCE_OCCUPATION] ", failure)
	if _failures.is_empty():
		print("[PROVINCE_OCCUPATION] PASS")
	quit(int(not _failures.is_empty()))


func _expect(condition: bool, description: String) -> void:
	if not condition: _failures.append(description)
