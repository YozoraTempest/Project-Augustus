# SPDX-License-Identifier: GPL-3.0-only
class_name UiSpec
extends RefCounted

const THEME_TOKENS := {
	"panel.card": {"background": Color("252c35"), "border": Color("465261")},
	"text.heading": {"color": Color("f4e7c8"), "font_size": 22},
	"text.muted": {"color": Color("aab5c1")},
	"positive": {"color": Color("81d18a")},
	"debt": {"color": Color("ed897f")},
}

static func document(id: String, roots: Array, templates: Dictionary = {}) -> Dictionary:
	return _readonly({
		"id": id, "source_layer": "native", "coordinate_space": "flow_layout",
		"roots": _nodes(roots), "templates": templates, "properties": _nodes([]),
	})

static func panel(name: String, props: Dictionary = {}, children: Array = []) -> Dictionary:
	return _node("window", name, props, children, _flex("column", props))

static func row(name: String, props: Dictionary = {}, children: Array = []) -> Dictionary:
	return _node("container", name, props, children, _flex("row", props))

static func column(name: String, props: Dictionary = {}, children: Array = []) -> Dictionary:
	return _node("container", name, props, children, _flex("column", props))

static func grid(name: String, props: Dictionary = {}, children: Array = []) -> Dictionary:
	return _node("grid", name, props, children, {
		"kind": "grid", "columns": props.get("columns", 1), "max_rows": props.get("max_rows"),
		"slot_size": props.get("slot_size"), "h_gap": float(props.get("h_gap", 0.0)),
		"v_gap": float(props.get("v_gap", 0.0)),
	})

static func text(name: String, props: Dictionary = {}) -> Dictionary:
	return _leaf("text", name, props)

static func icon(name: String, props: Dictionary = {}) -> Dictionary:
	return _leaf("icon", name, props)

static func button(name: String, props: Dictionary = {}) -> Dictionary:
	return _leaf("button", name, props)

static func edit_box(name: String, props: Dictionary = {}) -> Dictionary:
	return _leaf("edit_box", name, props)

static func checkbox(name: String, props: Dictionary = {}) -> Dictionary:
	return _leaf("check_box", name, props)

static func slider(name: String, props: Dictionary = {}) -> Dictionary:
	return _leaf("slider", name, props)

static func progress_bar(name: String, props: Dictionary = {}) -> Dictionary:
	return _leaf("progress_bar", name, props)

static func list(name: String, props: Dictionary = {}) -> Dictionary:
	var children: Array = [props.item_template] if props.has("item_template") else []
	return _node("list", name, props, children, _flex("column", props))

static func slot_anchor(name: String, props: Dictionary = {}, children: Array = []) -> Dictionary:
	return _node("slot_anchor", name, props, children, _flex("column", props))

static func _leaf(kind: String, name: String, props: Dictionary) -> Dictionary:
	return _node(kind, name, props, [], _flex("column", props))

static func _flex(direction: String, props: Dictionary) -> Dictionary:
	var padding: Array[float] = []
	padding.assign(props.get("padding", [0.0, 0.0, 0.0, 0.0]))
	padding.make_read_only()
	return {
		"kind": "flex", "direction": direction, "gap": float(props.get("gap", 0.0)), "padding": padding,
		"align_items": props.get("align_items", "stretch"), "justify": props.get("justify", "start"),
		"grow": float(props.get("grow", 0.0)), "min_size": props.get("min_size"),
	}

static func _node(kind: String, name: String, props: Dictionary, children: Array, mode: Dictionary) -> Dictionary:
	var interaction := {
		"pass_through": props.get("pass_through"), "moveable": props.get("moveable", false),
		"shortcut": props.get("shortcut"), "click_sound": props.get("click_sound"),
		"tooltip_key": props.get("tooltip_key"), "tooltip_ref": props.get("tooltip_ref"),
		"delayed_tooltip_key": props.get("delayed_tooltip_key"),
	}
	var style := {}
	for field in ["sprite", "frame", "scale", "rotation_deg", "font", "text", "text_align", "theme_token"]:
		style[field] = props.get(field)
	var slots: Array[String] = []
	slots.assign(props.get("slots", [name] if kind == "slot_anchor" else []))
	slots.make_read_only()
	var extensions: Array[Dictionary] = _nodes(props.get("extensions", [])).duplicate()
	# Numeric widget attributes live in UiField extensions; the wire format uses decimal strings.
	for key in ["min", "max", "step", "value"]:
		if props.has(key):
			extensions.append({"key": key, "operator": "=", "value": {"type": "decimal", "value": str(props[key])}})
	return _readonly({
		"name": name if not name.is_empty() else null, "source_type": null,
		"kind": kind, "unknown_kind": null, "style": style, "interaction": interaction,
		"layout": {
			"mode": props.get("mode", mode), "visible": props.get("visible", true),
			"clipping": props.get("clipping", false), "items": props.get("items"),
			"responsive_rules": _nodes(props.get("responsive_rules", [])),
		},
		"bindings": _nodes(props.get("bindings", [])), "actions": _nodes(props.get("actions", [])),
		"slots": slots, "children": _nodes(children), "extensions": _nodes(extensions),
	})

static func _nodes(values: Array) -> Array[Dictionary]:
	var nodes: Array[Dictionary] = []
	for value: Dictionary in values:
		nodes.append(_readonly(value))
	nodes.make_read_only()
	return nodes

static func _readonly(values: Dictionary) -> Dictionary:
	if values.is_read_only():
		return values
	var result := {}
	for key: Variant in values:
		var value: Variant = values[key]
		if value is Dictionary:
			value = _readonly(value)
		elif value is Array and not value.is_read_only():
			value = value.duplicate()
			value.make_read_only()
		result[key] = value
	result.make_read_only()
	return result
