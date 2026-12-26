# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const Progress := preload("res://ui/runtime/ui_progress.gd")
const CLASS := "revolutionary_guard"


static func day() -> String:
	return str(GameSession.get_clock_state().get("date", ""))


static func local_seat() -> bool:
	return GameSession.session != null and not GameSession.session.is_network_game() and not GameSession.is_observer()


static func key(item: Dictionary) -> String:
	return str(item.kind_id) + ":" + str(item.get("class", "regular"))


static func label() -> String:
	return GameText.label("REGCAT_revolutionary_guard")


static func caption(item: Dictionary) -> String:
	return "%s · %d/%d" % [label(), item.free, item.cap]


static func recruitment(id: int) -> Dictionary:
	var info: Dictionary = GameSession.backend.get_recruitment_info(id).duplicate(true)
	if local_seat():
		var extra := AugustusGuardView.recruitment(GameSession.session, id, day())
		if not info.has("offers"):
			return info
		for offer: Dictionary in extra.get("offers", []):
			info.offers.append(offer)
		for order: Dictionary in info.get("orders", []):
			if order.id in extra.get("orders", []):
				order["class"] = CLASS
	return info


static func army(id: int) -> Dictionary:
	var info: Dictionary = GameSession.backend.get_army_info(id).duplicate(true)
	if not info.get("can_command", false) or not local_seat():
		return info
	var data := AugustusGuardView.army(GameSession.session, id, day())
	var units: Array = data.get("units", [])
	if units.size() != info.regiments.size():
		return info
	info["training"] = data
	for index in units.size():
		info.regiments[index].merge(units[index], true)
	return info


static func paint(ui: UiRuntime, row: Control, slot: String, value: int) -> void:
	var meter := ui.view.get_control_in(row, slot) as TextureRect
	if meter == null:
		return
	if not meter.has_meta("drill_progress"):
		meter.set_meta("drill_progress", Progress.attach(meter, ui.font_cache))
	var bar: TextureProgressBar = meter.get_meta("drill_progress")
	bar.max_value = 100000
	bar.value = maxi(0, value)
	meter.visible = value >= 0
	meter.mouse_filter = Control.MOUSE_FILTER_IGNORE


static func regiment(ui: UiRuntime, row: Control, data: Dictionary, reorganizing := false) -> void:
	var slot := "band_reorg_regiment_revolutionary_guard" if reorganizing else "band_regiment_revolutionary_guard"
	var band := ui.view.get_control_in(row, slot)
	if band != null:
		band.visible = data.get("class") == CLASS
		band.mouse_filter = Control.MOUSE_FILTER_IGNORE
	paint(ui, row, "subunit_drill", data.get("drill_milli", -1))


static func describe(data: Dictionary) -> String:
	var title := label() if data.get("class") == CLASS else str(data.get("kind", ""))
	if data.has("drill_milli"):
		title += " · %s %.2f" % [GameText.label("ARMY_DRILL"), data.drill_milli / 1000.0]
	return title


static func submit(item: Dictionary, province: int) -> Dictionary:
	var args := {"province_id": province, "kind": item.kind_id}
	if item.get("class") == CLASS:
		args["class"] = CLASS
		args["expected"] = item.expected
		return await GameSession.dispatch_command("start_guard_recruitment", args)
	return await GameSession.dispatch_command("start_recruitment", args)


static func fallback(host: Control, title: String, close: Callable) -> VBoxContainer:
	var runtime := UiRuntime.new()
	host.add_child(runtime)
	runtime.open_spec(UiSpec.document("guard", [UiSpec.panel("guard_panel", {"gap": 5}, [
		UiSpec.text("title", {"text": GameText.label(title)}),
		UiSpec.button("close", {"text": GameText.label("CLOSE")}),
		UiSpec.column("rows", {"gap": 3}),
	])]), GameSession.ui_font_cache)
	runtime.view.bind_button("close", close)
	var rows := VBoxContainer.new()
	var scroll := ScrollContainer.new()
	scroll.custom_minimum_size = Vector2(360, 320)
	runtime.view.get_control("rows").add_child(scroll)
	scroll.add_child(rows)
	return rows


static func action(host: Control, title: String, enabled: bool, callback: Callable) -> void:
	var button := Button.new()
	button.text = title
	button.disabled = not enabled
	if enabled:
		button.pressed.connect(callback)
	host.add_child(button)
