# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const UiValue := preload("res://ui/runtime/ui_value.gd")


func _initialize() -> void:
	var cases := [
		[UiValue.compare("+0%", 0), "§Y+0%§!"],
		[UiValue.compare("105%", 105, 100), "§G105%§!"],
		[UiValue.compare("-5%", -5), "§R-5%§!"],
		[UiValue.compare("3/4", 3, 4, true), "§G3/4§!"],
		[UiValue.compare("4/4", 4, 4, true), "§Y4/4§!"],
		[UiValue.compare("5/4", 5, 4, true), "§R5/4§!"],
		[UiValue.highlight(UiValue.positive("2.50")), "§G2.50§!"],
		[UiValue.positive(""), ""],
		[UiValue.highlight("—"), "—"],
		[UiValue.compare("0", 0, 0, false, true), "0"],
		[UiValue.styled("0.35", "plain"), "0.35"],
		[UiValue.styled("2/4", "coverage", 2, 4), "§Y2/4§!"],
		[UiValue.styled("0", "available", 0), "§g0§!"],
		[UiValue.styled("5/4", "limit", 5, 4), "§R5/4§!"],
		[UiValue.status("Blocked", false), "§RBlocked§!"],
		[UiValue.highlight("§GAlly§! and §REnemy§!"), "§GAlly§! and §REnemy§!"],
	]
	for pair: Array in cases:
		if pair[0] != pair[1]:
			printerr("Expected %s, got %s" % [pair[1], pair[0]])
			quit(1)
			return
	print("AUGUSTUS_CI_UI_VALUE_CHECK_OK")
	quit()
