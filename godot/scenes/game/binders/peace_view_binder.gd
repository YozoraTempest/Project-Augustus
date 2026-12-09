# SPDX-License-Identifier: GPL-3.0-only
class_name PeaceViewBinder
extends PanelContainer

const BINDINGS := {
    "title": {"text": {"value": "和谈"}},
    "score": {"text": {"loc": "战争分数：{0}", "args": ["diplomacy.peace.score"]}},
    "battle": {"text": {"loc": "战斗分数：{0}", "args": ["diplomacy.peace.battle_score"]}},
    "occupation": {"text": {"loc": "占领分数：{0}", "args": ["diplomacy.peace.occupation_score"]}},
    "provinces": {"list_items": {"path": "diplomacy.peace.provinces", "template": "province_row", "key": "key"}},
    "white_peace": {"button_text": {"if_true": "diplomacy.peace.white_peace_accepted", "true": "白和平（可接受）", "false": "白和平"}},
    "close": {"button_text": {"value": "关闭"}},
}
const ACTIONS := {
    "close": {"trigger": "click", "command": "close"},
    "white_peace": {"trigger": "click", "command": "make_peace", "args": {"provinces": [], "ducats_loans": 0}},
}

var runtime: UiRuntime
var view: UiView
var _context: UiDataContext
var _tag := ""

func setup(_directory: String) -> void:
    if view != null:
        return
    runtime = UiRuntime.new()
    add_child(runtime)
    var row := UiSpec.row("province_row", {"gap": 6, "min_size": Vector2(0, 30)}, [UiSpec.text("province_name", {"grow": 1}), UiSpec.text("province_cost")])
    runtime.open_spec(UiSpec.document("m2a.peace", [UiSpec.panel("panel", {"padding": [12, 14, 12, 14], "min_size": Vector2(420, 380)}, [
        UiSpec.text("title", {"theme_token": "text.heading"}), UiSpec.text("score"), UiSpec.text("battle"), UiSpec.text("occupation"),
        UiSpec.list("provinces", {"item_template": row, "grow": 1}), UiSpec.button("white_peace"), UiSpec.button("close")])], {"province_row": row}))
    view = runtime.view
    _context = GameSession.ui_root_context.create_child("peace")
    visibility_changed.connect(_sync_visibility)
    _context.subscribe("diplomacy.peace", "country:"
        + GameSession.get_player_country())
    var bindings := BINDINGS.duplicate(true)
    bindings.provinces.list_items.bind_row = _bind_province_row
    runtime.bind_sheet({"BINDINGS": bindings, "ACTIONS": ACTIONS}, _context, _dispatch)
    _sync_visibility()

func open_for_country(tag: String) -> String:
    if _context == null:
        return "和谈面板尚未就绪"
    _tag = tag
    visible = true
    _context.rebind_entity("diplomacy.peace", "country:" + tag)
    return ""

func close() -> void:
    visible = false

func _sync_visibility() -> void:
    if _context != null:
        _context.set_active(visible and is_visible_in_tree())

func _bind_province_row(row: Control, item: Dictionary, _index: int) -> void:
    var name := row.get_node_or_null("province_name") as Label
    var cost := row.get_node_or_null("province_cost") as Label
    if name != null:
        name.text = "省份 #%d" % int(item.get("id", 0))
    if cost != null:
        cost.text = "发展度 %d" % int(item.get("development", 0))

func _dispatch(command: String, args: Dictionary, _action: Dictionary = {}) -> void:
    if command == "close":
        close()
        return
    args["target"] = _tag
    GameSession.dispatch_command(command, args)

func _exit_tree() -> void:
    pass
