# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const SCENE := "res://scenes/country_select/country_select.tscn"
const HOVER := "diplomacy_hover_country"

var _failed := false


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	create_timer(30.0).timeout.connect(func() -> void:
		push_error("Timed out waiting for the opening scenario")
		quit(1))
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	var session := root.get_node("GameSession")
	if not _expect(not directory.is_empty(), "Set AUGUSTUS_TEST_EU4_DIR to the installed EU4 directory"):
		quit(2)
		return
	var error: String = session.load_game(directory)
	if not _expect(error.is_empty(), "Load the stock opening: " + error) or not _expect(change_scene_to_file(SCENE) == OK, "Open country selection"):
		quit(1)
		return
	await scene_changed
	root.size = Vector2i(1920, 1080)
	_move(Vector2(root.size) * 0.5)
	await create_timer(0.36).timeout
	var lobby := current_scene
	var map: Control = lobby.map_view
	var material: ShaderMaterial = map._flat_material()
	var tur := _shield(lobby, "TUR")
	var fra := _shield(lobby, "FRA")
	if not _expect(tur != null and fra != null, "Find recommended TUR and ordinary FRA shields"):
		quit(1)
		return
	var center: Vector2 = map.camera.position
	var zoom: float = map.zoom_level
	_move(_point(tur))
	var tur_id: int = session.backend.get_country_render_id("TUR")
	_expect(tur_id > 0 and material.get_shader_parameter(HOVER) == tur_id, "Recommended shield outlines TUR")
	_expect(lobby._tips.visible and lobby._tips._source == tur, "Recommended shield still shows its tooltip")
	_move(_point(fra))
	var fra_id: int = session.backend.get_country_render_id("FRA")
	_expect(fra_id > 0 and material.get_shader_parameter(HOVER) == fra_id, "Direct switch outlines only FRA")
	_expect(lobby._tips.visible and lobby._tips._source == fra, "Ordinary shield still shows its tooltip")
	_expect(map.selected_country.is_empty() and material.get_shader_parameter("selected_country") == 0
		and map.camera.position == center and map.zoom_level == zoom and not map._diplomacy_map_active,
		"Hover preserves selection, camera and ordinary map input")
	_click(_point(fra))
	_expect(map.selected_country == "FRA", "Shield click still selects FRA")
	_move(Vector2(root.size) * 0.5)
	_expect(material.get_shader_parameter(HOVER) == 0 and map.selected_country == "FRA", "Leaving the strip clears only the outline")
	_move(_point(tur))
	var glow := lobby._shield_row.get_child(0) as TextureRect
	if _expect(glow != null and glow.is_visible_in_tree(), "Recommended shield retains its stock glow"):
		var alpha := glow.self_modulate.a
		await create_timer(0.1).timeout
		_expect(not is_equal_approx(glow.self_modulate.a, alpha), "The recommendation glow still animates")

	var independence := -1
	for i in lobby._bookmarks.size():
		if lobby._bookmarks[i].name == "USA_NAME":
			independence = i
			break
	if not _expect(independence >= 0, "Find the 1776 bookmark"):
		quit(1)
		return
	lobby._select_bookmark(independence)
	_expect(not is_instance_valid(tur) and material.get_shader_parameter(HOVER) == 0, "Replacing the hovered strip clears the old outline")
	var usa := _shield(lobby, "USA")
	if not _expect(usa != null and session.preview_active and session.preview_landed.has("USA"), "Find USA in the historical preview"):
		quit(1)
		return
	var preview_id: int = session._preview_bytes.decode_u32(int(session.preview_landed["USA"]) * 12)
	_move(_point(usa))
	_expect(preview_id > 0 and material.get_shader_parameter(HOVER) == preview_id, "Hover uses the preview palette's owner ID")
	await session.scenario_finished
	var committed_id: int = session.backend.get_country_render_id("USA")
	_expect(not session.preview_active and session.backend.get_start_date() == "1776.7.4"
		and committed_id > 0 and material.get_shader_parameter(HOVER) == committed_id,
		"Stationary hover follows the committed palette")
	usa.free()
	_expect(material.get_shader_parameter(HOVER) == 0, "Destroying a hovered shield clears its outline")
	if not _failed:
		print("[BOOKMARK_SHIELD_HOVER] PASS")
	quit(int(_failed))


func _shield(lobby: Control, tag: String) -> TextureButton:
	var index: int = lobby._shield_countries.keys().find(tag)
	var buttons: Array[Node] = lobby._shield_row.find_children("*", "TextureButton", true, false)
	return buttons[index] as TextureButton if index >= 0 and index < buttons.size() else null


func _point(button: Control) -> Vector2:
	return button.get_global_transform_with_canvas() * (button.size * 0.5)


func _move(point: Vector2) -> void:
	var event := InputEventMouseMotion.new()
	event.position = point
	root.push_input(event, true)


func _click(point: Vector2) -> void:
	for pressed: bool in [true, false]:
		var event := InputEventMouseButton.new()
		event.position = point
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = pressed
		root.push_input(event, true)


func _expect(ok: bool, label: String) -> bool:
	if not ok:
		_failed = true
		push_error(label)
	return ok
