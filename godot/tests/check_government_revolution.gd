# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const SLOTS := ["revolution_target_icon", "claim_revolution_icon", "claim_revolution_button",
	"revolution_spread_button", "revolution_spread_icon", "revolution_spread_good_bar",
	"revolution_spread_bad_bar", "revolution_spread_frame"]
var failed := false


func _initialize() -> void:
	_run.call_deferred()


func _check(ok: bool, why: String) -> void:
	if not ok:
		printerr(why)
		failed = true


func _visible(view: RefCounted, expected: Array) -> void:
	for slot: String in SLOTS:
		var control: Control = view.get_control(slot)
		_check(control != null and control.visible == (slot in expected), slot + " expected in " + str(expected))


func _authority(view: RefCounted, kind: String, values: Array, material: Material) -> void:
	var other := "absolutism" if kind == "revolutionary_zeal" else "revolutionary_zeal"
	for index in 2:
		var prefix := "" if index == 0 else "max_"
		var icon := view.get_control(prefix + kind + "_icon") as TextureRect
		var label := view.get_control(prefix + kind + "_value") as RichTextLabel
		_check(icon != null and icon.visible and icon.material == material, prefix + kind + " icon state")
		_check(label != null and label.visible and label.get_parsed_text() == values[index], prefix + kind + " text")
		_check(not view.get_control(prefix + other + "_icon").visible and not view.get_control(prefix + other + "_value").visible,
			prefix + other + " overlaps " + kind)


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 1:
		quit(2)
		return
	var game := root.get_node("GameSession")
	var error: String = game.load_game(args[0])
	if error.is_empty():
		error = game.start_game("TUR")
	if not error.is_empty():
		printerr(error)
		quit(1)
		return
	game.ui_font_cache.use_directory(args[0])
	var source: Dictionary = game.assets.load_ui_document(args[0], "interface/countrygovernmentview.gui").document.duplicate(true)
	var shifted := -1.0
	var rank_x := -1.0
	for child: Dictionary in source.templates.countrygovernmentview.children:
		if child.name == "revolution_spread_button":
			child.layout.mode.position.x += 9
			shifted = child.layout.mode.position.x
		if child.name == "government_upgrade":
			child.layout.mode.position.x += 4
			rank_x = child.layout.mode.position.x
	var page: Control = load("res://scenes/game/binders/eu4_country_politics_page.gd").new("government")
	root.add_child(page)
	page.setup(args[0], Vector2.ZERO, source)
	await process_frame
	await process_frame
	var view: RefCounted = page.view
	var rev: Node = page._revolution
	var opening: Dictionary = game.session.get_revolution_overview()
	_check(opening.get("domestic_spread") == false, "Opening seat should not show foreign revolutions")
	_visible(view, [])
	var rank := view.get_control("government_upgrade") as Button
	_check(rank != null and rank.visible and rank.disabled and is_equal_approx(rank.position.x, rank_x),
		"Government rank did not follow its declared button")
	if rank != null:
		var summary: Dictionary = game.session.get_government_summary()
		var level: int = summary.effective_rank
		var style := rank.get_theme_stylebox("disabled") as StyleBoxTexture
		var frame := style.texture as AtlasTexture if style != null else null
		_check(frame != null and is_equal_approx(frame.region.position.x, (level - 1) * frame.region.size.x),
			"Government rank used the wrong sprite frame")
		var tooltip: String = rank.get_meta("ui_text_tooltip", [""])[0]
		_check(not tooltip.is_empty() and "$" not in tooltip, "Missing rank explanation")
		var rank_offer: Dictionary = summary.rank_action.duplicate()
		rank_offer.expected = {"current_rank": 1, "next_rank": 2, "reason": null}
		page.present_government_rank({"effective_rank": 1, "rank_action": rank_offer})
		_check(not rank.disabled and is_equal_approx(rank.position.x, rank_x), "Upgrade hitbox ignored declaration")
		rank.pressed.emit()
		var dialog := page.get_node_or_null("DefaultConfirm") as Window
		_check(dialog != null and dialog.visible, "Upgrade skipped confirmation")
		page.present_government_rank(summary)
		_check(rank.disabled and (dialog == null or not dialog.visible), "Stale upgrade remained actionable")
	_authority(view, "absolutism", ["?", "?"], game.ui_feedback.disabled_material())
	var active := {"absolutism_enabled": true, "absolutism_text": "0", "max_absolutism_text": "64"}
	rev.present_government({"authority": "absolutism"}, {}, {}, active)
	_authority(view, "absolutism", ["0", "64"], null)
	rev.present_government({"authority": "revolutionary_zeal", "value": 23, "maximum": 85}, {}, {}, active)
	_authority(view, "revolutionary_zeal", ["23", "85"], null)
	var data := {"domestic_spread": true, "coverage": 35.5, "revolutionary": false, "is_target": false}
	rev.present_government(data, {}, {})
	_visible(view, ["revolution_spread_icon", "revolution_spread_bad_bar", "revolution_spread_frame"])
	_check(is_equal_approx(rev._bars.revolution_spread_bad_bar.ratio, 0.355), "Spread scale changed")
	var offer := {"action":"embrace", "executable":true, "expected":{"action":"embrace"}}
	rev.present_government(data, offer, {})
	_visible(view, ["revolution_spread_button", "revolution_spread_bad_bar", "revolution_spread_frame"])
	var button := view.get_control("revolution_spread_button") as BaseButton
	_check(shifted > 0.0 and is_equal_approx(button.position.x, shifted) and not button.disabled, "Embrace hitbox ignored declaration")
	data.revolutionary = true
	rev.present_government(data, offer, {})
	_visible(view, ["claim_revolution_button", "revolution_spread_icon", "revolution_spread_good_bar", "revolution_spread_frame"])
	_check(view.get_control("claim_revolution_button").disabled and rev._offers.is_empty(), "Blocked claim or stale embrace still active")
	data.is_target = true
	rev.present_government(data, {}, {})
	_visible(view, ["revolution_target_icon", "revolution_spread_icon", "revolution_spread_good_bar", "revolution_spread_frame"])
	rev.present_government(opening, {}, {}, game.session.get_country_politics_info("TUR"))
	_visible(view, [])
	_authority(view, "absolutism", ["?", "?"], game.ui_feedback.disabled_material())
	page.free()
	game.clear_game()
	if not failed:
		print("AUGUSTUS_CI_GOVERNMENT_REVOLUTION_OK")
	quit(1 if failed else 0)
