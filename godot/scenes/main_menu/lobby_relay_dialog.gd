# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal accepted(uri: String)

const DIALOG := "relay_dialog"
const CODE_ALPHABET := "ABCDEFGHJKMNPQRSTUVWXYZ23456789"
const FALLBACK_TEXT := {
	"AUG_MP_ADDRESS": "Relay address",
	"CANCEL": "Cancel",
	"OK": "OK",
}

var _runtime: UiRuntime
var _view: UiView
var _address: LineEdit
var _code: LineEdit
var _tls: BaseButton
var _preview: RichTextLabel
var _hosting := false


func _ready() -> void:
	set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	visible = false
	var shade := ColorRect.new()
	shade.color = Color(0.02, 0.03, 0.04, 0.62)
	shade.mouse_filter = Control.MOUSE_FILTER_STOP
	shade.set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	add_child(shade)
	_runtime = UiRuntime.new()
	add_child(_runtime)
	_runtime.open_spec(UiSpec.document("relay_helper", [
		UiSpec.panel(DIALOG, {"gap": 8, "padding": [16, 16, 16, 16], "theme_token": "panel.card"}, [
			UiSpec.text("relay_title", {"text": "RELAY", "theme_token": "text.heading"}),
			UiSpec.text("relay_address_label", {"text": _text("AUG_MP_ADDRESS"), "theme_token": "text.muted"}),
			UiSpec.edit_box("relay_address", {"min_size": Vector2(360, 30)}),
			UiSpec.text("relay_code_label", {"text": "CODE", "theme_token": "text.muted"}),
			UiSpec.edit_box("relay_code", {"min_size": Vector2(160, 30)}),
			UiSpec.checkbox("relay_tls", {"text": "TLS"}),
			UiSpec.text("relay_preview", {"min_size": Vector2(360, 48), "theme_token": "text.muted"}),
			UiSpec.row("relay_buttons", {"gap": 8}, [
				UiSpec.button("relay_copy", {"text": "⧉"}),
				UiSpec.button("relay_cancel", {"text": _text("CANCEL")}),
				UiSpec.button("relay_accept", {"text": _text("OK")}),
			]),
		]),
	]), GameSession.ui_font_cache)
	_view = _runtime.view
	_address = _view.get_control("relay_address") as LineEdit
	_code = _view.get_control("relay_code") as LineEdit
	_tls = _view.get_control("relay_tls") as BaseButton
	_preview = _view.get_control("relay_preview") as RichTextLabel
	var panel := _view.get_control(DIALOG)
	panel.set_anchors_and_offsets_preset(Control.PRESET_CENTER, Control.PRESET_MODE_MINSIZE)
	panel.grow_horizontal = Control.GROW_DIRECTION_BOTH
	panel.grow_vertical = Control.GROW_DIRECTION_BOTH
	panel.mouse_filter = Control.MOUSE_FILTER_STOP
	_address.placeholder_text = "host:port"
	_code.max_length = 6
	_code.text_changed.connect(func(_value: String) -> void: _refresh())
	_address.text_changed.connect(func(_value: String) -> void: _refresh())
	_tls.toggled.connect(func(_on: bool) -> void: _refresh())
	_view.bind_button("relay_cancel", dismiss)
	_view.bind_button("relay_copy", _copy)
	_view.bind_button("relay_accept", _accept)
	set_process_unhandled_key_input(true)
	_refresh()


func popup(hosting: bool, initial := "") -> void:
	_hosting = hosting
	_code.editable = not hosting
	_tls.set_pressed_no_signal(true)
	_address.text = ""
	_code.text = ""
	var value := initial.strip_edges()
	if "://" in value:
		var scheme := value.get_slice("://", 0).to_lower()
		var rest := value.get_slice("://", 1)
		_tls.set_pressed_no_signal(scheme == "relays")
		_address.text = rest.get_slice("/", 0)
		if not hosting and "/" in rest:
			_code.text = rest.get_slice("/", 1)
	else:
		_address.text = value
	visible = true
	mouse_filter = Control.MOUSE_FILTER_STOP
	_refresh()
	_address.grab_focus()


func dismiss() -> void:
	visible = false
	mouse_filter = Control.MOUSE_FILTER_IGNORE


func is_open() -> bool:
	return visible


func _unhandled_key_input(event: InputEvent) -> void:
	if visible and event is InputEventKey and event.pressed and not event.echo and event.keycode == KEY_ESCAPE:
		dismiss()
		get_viewport().set_input_as_handled()


func _refresh() -> void:
	if _preview == null:
		return
	_view.set_text("relay_title", "RELAY HOST" if _hosting else "RELAY JOIN")
	_view.set_visible("relay_code_label", not _hosting)
	_view.set_visible("relay_code", not _hosting)
	_view.set_text("relay_preview", _uri())
	_view.set_disabled("relay_accept", not _valid())


func _uri() -> String:
	var address := _address.text.strip_edges()
	if address.is_empty():
		return ""
	if "://" in address:
		address = address.get_slice("://", 1)
	address = address.trim_prefix("/").trim_suffix("/")
	var scheme := "relays" if _tls.button_pressed else "relay"
	var code := "" if _hosting else _code.text.strip_edges().to_upper()
	return "%s://%s%s" % [scheme, address, "/" + code if not code.is_empty() else ""]


func _valid() -> bool:
	if _parse_address().is_empty():
		return false
	if _hosting:
		return _code.text.strip_edges().is_empty()
	var code := _code.text.strip_edges().to_upper()
	if code.length() != 6:
		return false
	for index in code.length():
		if CODE_ALPHABET.find(code[index]) < 0:
			return false
	return true


func _parse_address() -> Dictionary:
	var address := _address.text.strip_edges()
	if "://" in address:
		var scheme := address.get_slice("://", 0).to_lower()
		if scheme != "relay" and scheme != "relays":
			return {}
		if (scheme == "relays") != _tls.button_pressed:
			return {}
		address = address.get_slice("://", 1)
	if address.is_empty() or "/" in address or address.contains(" ") or address.contains("\t"):
		return {}
	var split := address.rfind(":")
	if split <= 0 or split >= address.length() - 1:
		return {}
	var host := address.substr(0, split)
	var port_text := address.substr(split + 1)
	if not port_text.is_valid_int() or port_text.begins_with("+") or port_text.begins_with("-"):
		return {}
	var port := port_text.to_int()
	if port < 1 or port > 65535:
		return {}
	if host.begins_with("["):
		if not host.ends_with("]"):
			return {}
		var ipv6 := host.substr(1, host.length() - 2)
		if not ":" in ipv6 or "%" in ipv6 or not ipv6.is_valid_ip_address():
			return {}
	elif not _valid_hostname(host):
		return {}
	return {"host": host, "port": port}


func _valid_hostname(host: String) -> bool:
	if host.is_empty() or host.length() > 253:
		return false
	var name := host
	if name.ends_with("."):
		name = name.left(name.length() - 1)
		if name.is_empty():
			return false
	var labels := name.split(".", true)
	if labels.is_empty():
		return false
	for label: String in labels:
		if label.is_empty() or label.length() > 63:
			return false
		if label.begins_with("-") or label.ends_with("-"):
			return false
		for index in label.length():
			var code := label.unicode_at(index)
			var alpha_numeric := (code >= 48 and code <= 57) \
				or (code >= 65 and code <= 90) or (code >= 97 and code <= 122)
			if not alpha_numeric and code != 45:
				return false
	if _numeric_final_label(labels[labels.size() - 1]) and not host.is_valid_ip_address():
		return false
	return true


func _numeric_final_label(label: String) -> bool:
	var all_digits := true
	for index in label.length():
		var code := label.unicode_at(index)
		if code < 48 or code > 57:
			all_digits = false
			break
	if all_digits:
		return true
	if label.length() < 2 or label[0] != "0" or (label[1] != "x" and label[1] != "X"):
		return false
	for index in range(2, label.length()):
		var code := label.unicode_at(index)
		var is_hex := (code >= 48 and code <= 57) \
			or (code >= 65 and code <= 70) or (code >= 97 and code <= 102)
		if not is_hex:
			return false
	return true


func _copy() -> void:
	if _valid():
		DisplayServer.clipboard_set(_uri())


func _accept() -> void:
	if not _valid():
		return
	accepted.emit(_uri())
	dismiss()


func _text(key: String) -> String:
	var value := GameSession.assets.localise_eu4(key) if GameSession.assets != null else ""
	return value if not value.is_empty() else str(FALLBACK_TEXT.get(key, key))
