# SPDX-License-Identifier: GPL-3.0-only
class_name DiplomacyViewBinder
extends PanelContainer

const TOOLTIPS := {
    "opinion": {"id": "diplomacy.opinion", "scope_path": "display.scope"},
    "acceptance": {"id": "diplomacy.acceptance", "scope_path": "display.scope"},
    "ae": {"id": "diplomacy.ae", "scope_path": "display.scope"},
}
const BINDINGS := {
    "title": {"text": {"value": "外交"}},
    "scope": {"text": "diplomacy.country.tag"},
    "opinion": {"tooltip_ref": TOOLTIPS.opinion},
    "diplomats": {"text": {"loc": "外交官：{0}/{1}", "args": ["diplomacy.country.diplomats_available", "diplomacy.country.diplomats_total"]}, "tooltip_ref": {"id": "diplomacy.diplomats", "scope": "player"}},
    "relations": {"list_items": {"path": "diplomacy.country.relations", "template": "relation_row", "key": "key"}},
    "close": {"button_text": {"value": "关闭"}},
}
const ACTIONS := {
    "close": {"trigger": "click", "command": "close"},
}

var runtime: UiRuntime
var view: UiView
var _context: UiDataContext
var _tag := ""
var _feedback_id := 0

func setup(directory: String) -> void:
    if view != null:
        return
    runtime = UiRuntime.new()
    add_child(runtime)
    var original := runtime.open(directory, "interface/countrydiplomacyview.gui", GameSession.assets)
    if original and _has_complete_original(runtime.view):
        runtime.show_window("countrydiplomacyview")
    else:
        original = false
        _open_fallback()
    view = runtime.view
    _context = GameSession.ui_root_context.create_child("diplomacy")
    visibility_changed.connect(_sync_visibility)
    _context.subscribe("diplomacy.country", "player")
    _context.watch("diplomacy.country", _refresh_display)
    _context.watch("diplomacy.country.relations", _refresh_display)
    var bindings := BINDINGS.duplicate(true)
    if not original:
        bindings.relations.list_items.bind_row = _bind_relation_row
    runtime.bind_sheet({"BINDINGS": bindings, "ACTIONS": ACTIONS}, _context, _dispatch)
    _sync_visibility()
    _refresh_display({})
    _feedback_id = GameSession.ui_feedback_bus.register_consumer("diplomacy", _show_error)

func _has_complete_original(candidate: UiView) -> bool:
    var complete := true
    for name in ["countrydiplomacyview", "close_button", "relations_listbox"]:
        if candidate.get_control(name) == null:
            candidate.diagnostics.missing_control(name)
            complete = false
    var relation: Control = candidate.top_level_template("countrydiplomacyview_relation")
    for name in ["relation_name", "alliance", "access", "improve", "claim", "coalition"]:
        if candidate.get_control_in(relation, name) == null:
            candidate.diagnostics.missing_control(name)
            complete = false
    return complete

func _open_fallback() -> void:
    var relation_template := UiSpec.row("relation_row", {"gap": 8, "min_size": Vector2(0, 32)}, [
        UiSpec.text("relation_name", {"grow": 1}), UiSpec.text("relation_state"), UiSpec.button("alliance"), UiSpec.button("access"), UiSpec.button("improve"), UiSpec.button("claim"), UiSpec.button("coalition")])
    var document := UiSpec.document("m2a.diplomacy", [UiSpec.panel("panel", {"padding": [12, 14, 12, 14], "min_size": Vector2(420, 420)}, [
        UiSpec.text("title", {"theme_token": "text.heading"}), UiSpec.text("scope", {"theme_token": "text.muted"}),
        UiSpec.text("opinion"), UiSpec.text("diplomats"), UiSpec.list("relations", {"item_template": relation_template, "grow": 1}),
        UiSpec.button("close")])], {"relation_row": relation_template})
    runtime.open_spec(document)

func open_for_country(tag: String) -> String:
    if _context == null:
        return "外交面板尚未就绪"
    if tag.is_empty():
        return "请选择有效的国家"
    _tag = tag
    visible = true
    _context.rebind_entity("diplomacy.country", "country:" + tag)
    _refresh_display({})
    return ""

func toggle() -> void:
    visible = not visible

func close() -> void:
    visible = false

func _sync_visibility() -> void:
    if _context != null:
        _context.set_active(visible and is_visible_in_tree())

func _refresh_display(_value: Variant) -> void:
    if view == null:
        return
    var data: Dictionary = _context.resolve("diplomacy.country", {})
    var tag := str(data.get("tag", _tag))
    if view.has_control("scope"):
        view.set_text("scope", "国家：" + tag)
    if view.has_control("opinion"):
        var opinion := 0
        for relation: Dictionary in data.get("relations", []):
            if str(relation.get("tag", "")) == _tag:
                opinion = int(relation.get("opinion", 0))
                break
        view.set_text("opinion", "好感度：%d" % opinion)

func _bind_relation_row(row: Control, item: Dictionary, is_new: bool) -> void:
    row.set_meta("diplomacy_relation", item.duplicate(true))
    var name := row.get_node_or_null("relation_name") as Label
    var state := row.get_node_or_null("relation_state") as Label
    var alliance := row.get_node_or_null("alliance") as Button
    var access := row.get_node_or_null("access") as Button
    var improve := row.get_node_or_null("improve") as Button
    var claim := row.get_node_or_null("claim") as Button
    var coalition := row.get_node_or_null("coalition") as Button
    if is_new:
        if alliance != null:
            alliance.pressed.connect(_on_relation_alliance.bind(row))
        if access != null:
            access.pressed.connect(_on_relation_access.bind(row))
        if improve != null:
            improve.pressed.connect(_on_relation_improve.bind(row))
        if claim != null:
            claim.pressed.connect(_on_relation_claim.bind(row))
        if coalition != null:
            coalition.pressed.connect(_on_relation_coalition.bind(row))
    if name != null:
        name.text = "%s (%s)" % [item.get("name", item.get("tag", "")), item.get("tag", "")]
    if state != null:
        state.text = "同盟" if item.get("allied", false) else ("交战" if item.get("at_war", false) else "外交")
    if alliance != null:
        alliance.text = "断盟" if item.get("allied", false) else "结盟"
        alliance.disabled = not item.get("offer_alliance_allowed", false) and not item.get("allied", false)
    if access != null:
        access.text = "撤通行" if item.get("military_access", false) else "通行"
        access.disabled = not item.get("access_allowed", false) and not item.get("military_access", false)
    if improve != null:
        improve.text = "改善"
        improve.disabled = not item.get("improve_allowed", false)
    if claim != null:
        claim.text = "造宣称"
        claim.disabled = item.get("claim_targets", []).is_empty()
    if coalition != null:
        coalition.text = "入包围网" if not item.get("coalition_member", false) else "退包围网"
        coalition.disabled = item.get("at_war", false)

func _relation_item(row: Control) -> Dictionary:
    var item: Variant = row.get_meta("diplomacy_relation", {})
    return item if item is Dictionary else {}

func _on_relation_alliance(row: Control) -> void:
    var item := _relation_item(row)
    var command := "break_alliance" if item.get("allied", false) else "offer_alliance"
    _dispatch(command, {"target": item.get("tag", "")}, {})

func _on_relation_access(row: Control) -> void:
    var item := _relation_item(row)
    var command := "cancel_military_access" if item.get("military_access", false) else "request_military_access"
    _dispatch(command, {"target": item.get("tag", "")}, {})

func _on_relation_improve(row: Control) -> void:
    var item := _relation_item(row)
    _dispatch("improve_relations", {"target": item.get("tag", "")}, {})

func _on_relation_claim(row: Control) -> void:
    var item := _relation_item(row)
    var targets: Array = item.get("claim_targets", [])
    if targets.is_empty():
        return
    _dispatch("fabricate_claim", {"target": item.get("tag", ""), "province_id": int(targets[0].get("id", 0))}, {})

func _on_relation_coalition(row: Control) -> void:
    var item := _relation_item(row)
    var command := "leave_coalition" if item.get("coalition_member", false) else "join_coalition"
    _dispatch(command, {"target": item.get("tag", "")}, {})

func _dispatch(command: String, args: Dictionary, _action: Dictionary = {}) -> void:
    if command == "close":
        close()
        return
    GameSession.dispatch_command(command, args)

func _show_error(message: String) -> void:
    if view != null and view.has_control("scope"):
        view.set_text("scope", message)

func _exit_tree() -> void:
    if GameSession.ui_feedback_bus != null:
        GameSession.ui_feedback_bus.unregister_consumer("diplomacy", _feedback_id)
