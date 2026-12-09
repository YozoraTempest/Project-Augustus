# SPDX-License-Identifier: GPL-3.0-only
class_name PeaceViewBinder
extends PanelContainer

const BINDINGS := {
    "title": {"text": {"value": "和谈"}},
    "score": {"text": {"loc": "战争分数：{0}", "args": ["diplomacy.peace.score"]}},
    "battle": {"text": {"loc": "战斗分数：{0}", "args": ["diplomacy.peace.battle_score"]}},
    "occupation": {"text": {"loc": "占领分数：{0}", "args": ["diplomacy.peace.occupation_score"]}},
    "provinces": {"list_items": {"path": "diplomacy.peace.provinces", "template": "province_row", "key": "key"}},
    "annul_alliances": {"list_items": {"path": "diplomacy.peace.annul_alliances", "template": "annul_row", "key": "key"}},
    "white_peace": {"button_text": {"if_true": "diplomacy.peace.white_peace_accepted", "true": "白和平（可接受）", "false": "白和平"}},
    "close": {"button_text": {"value": "关闭"}},
}
const ACTIONS := {
    "close": {"trigger": "click", "command": "close"},
}

var runtime: UiRuntime
var view: UiView
var _context: UiDataContext
var _tag := ""
var _selected_provinces := PackedInt64Array()
var _selected_return_cores := PackedStringArray()
var _selected_annul_alliances := PackedStringArray()
var _ducats_loans := 0
var _quote := {}

func setup(_directory: String) -> void:
    if view != null:
        return
    runtime = UiRuntime.new()
    add_child(runtime)
    var province_row := UiSpec.row("province_row", {"gap": 6, "min_size": Vector2(0, 34)}, [
        UiSpec.checkbox("selected"), UiSpec.text("province_name", {"grow": 1}), UiSpec.text("province_cost"), UiSpec.button("return_core")])
    var annul_row := UiSpec.row("annul_row", {"gap": 6, "min_size": Vector2(0, 30)}, [
        UiSpec.checkbox("selected"), UiSpec.text("alliance_name", {"grow": 1})])
    runtime.open_spec(UiSpec.document("m2a.peace", [UiSpec.panel("panel", {"padding": [12, 14, 12, 14], "min_size": Vector2(460, 520)}, [
        UiSpec.text("title", {"theme_token": "text.heading"}), UiSpec.text("score"), UiSpec.text("battle"), UiSpec.text("occupation"),
        UiSpec.text("reason", {"theme_token": "text.muted"}), UiSpec.text("warning", {"theme_token": "debt"}),
        UiSpec.text("provinces_title", {"text": "割地与归还核心"}), UiSpec.list("provinces", {"item_template": province_row, "grow": 1}),
        UiSpec.text("alliances_title", {"text": "拆除对方同盟"}), UiSpec.list("annul_alliances", {"item_template": annul_row, "grow": 1}),
        UiSpec.text("ducats_label", {"text": "赔款份数"}), UiSpec.slider("ducats_loans", {"min": 0, "max": 5, "step": 1}),
        UiSpec.button("white_peace"), UiSpec.button("make_peace"), UiSpec.button("close")])], {"province_row": province_row, "annul_row": annul_row}))
    view = runtime.view
    _context = GameSession.ui_root_context.create_child("peace")
    visibility_changed.connect(_sync_visibility)
    _context.subscribe("diplomacy.peace", "country:" + GameSession.get_player_country())
    var bindings := BINDINGS.duplicate(true)
    bindings.provinces.list_items.bind_row = _bind_province_row
    bindings.annul_alliances.list_items.bind_row = _bind_annul_row
    runtime.bind_sheet({"BINDINGS": bindings, "ACTIONS": ACTIONS}, _context, _dispatch)
    var white := view.get_control("white_peace") as Button
    if white != null:
        white.pressed.connect(_confirm_white)
    var make := view.get_control("make_peace") as Button
    if make != null:
        make.pressed.connect(_confirm_treaty)
    var loans := view.get_control("ducats_loans") as Range
    if loans != null:
        loans.value_changed.connect(func(value: float) -> void:
            _ducats_loans = int(value)
            _refresh_quote())
    _sync_visibility()

func open_for_country(tag: String) -> String:
    if _context == null:
        return "和谈面板尚未就绪"
    if tag.is_empty():
        return "请选择有效的国家"
    _tag = tag
    _selected_provinces = PackedInt64Array()
    _selected_return_cores = PackedStringArray()
    _selected_annul_alliances = PackedStringArray()
    _ducats_loans = 0
    visible = true
    _context.rebind_entity("diplomacy.peace", "country:" + tag)
    _refresh_quote()
    return ""

func close() -> void:
    visible = false

func _sync_visibility() -> void:
    if _context != null:
        _context.set_active(visible and is_visible_in_tree())

func _bind_province_row(row: Control, item: Dictionary, is_new: bool) -> void:
    row.set_meta("peace_province", item.duplicate(true))
    var selected := row.get_node_or_null("selected") as CheckBox
    var name := row.get_node_or_null("province_name") as Label
    var cost := row.get_node_or_null("province_cost") as Label
    var return_core := row.get_node_or_null("return_core") as Button
    if is_new and selected != null:
        selected.toggled.connect(_on_province_toggled.bind(row))
    if is_new and return_core != null:
        return_core.pressed.connect(_on_return_core.bind(row))
    var id := int(item.get("id", 0))
    if selected != null:
        selected.set_pressed_no_signal(_selected_provinces.has(id))
    if name != null:
        name.text = "省份 #%d" % id
    if cost != null:
        cost.text = "发展度 %d · 花费 %.1f" % [int(item.get("development", 0)), float(item.get("cost_milli", 0)) / 1000.0]
    var targets: Array = item.get("return_core_targets", [])
    if return_core != null:
        return_core.text = "归还核心" if not _return_core_for_province(id) else "核心已选"
        return_core.disabled = targets.is_empty()

func _bind_annul_row(row: Control, item: Dictionary, is_new: bool) -> void:
    row.set_meta("peace_alliance", item.duplicate(true))
    var selected := row.get_node_or_null("selected") as CheckBox
    var name := row.get_node_or_null("alliance_name") as Label
    if is_new and selected != null:
        selected.toggled.connect(_on_annul_toggled.bind(row))
    var tag := str(item.get("tag", ""))
    if selected != null:
        selected.set_pressed_no_signal(_selected_annul_alliances.has(tag))
    if name != null:
        name.text = "与 %s 拆盟" % tag

func _on_province_toggled(pressed: bool, row: Control) -> void:
    var item: Dictionary = row.get_meta("peace_province", {})
    var id := int(item.get("id", 0))
    if pressed and not _selected_provinces.has(id):
        _selected_provinces.append(id)
    elif not pressed:
        _selected_provinces.remove_at(_selected_provinces.find(id))
    _refresh_quote()

func _on_return_core(row: Control) -> void:
    var item: Dictionary = row.get_meta("peace_province", {})
    var id := int(item.get("id", 0))
    var targets: Array = item.get("return_core_targets", [])
    if targets.is_empty():
        return
    var current := _return_core_for_province(id)
    if current.is_empty():
        _selected_return_cores.append("%d|%s" % [id, str(targets[0].get("tag", ""))])
    else:
        _selected_return_cores.remove_at(_selected_return_cores.find(current))
    _refresh_quote()

func _on_annul_toggled(pressed: bool, row: Control) -> void:
    var item: Dictionary = row.get_meta("peace_alliance", {})
    var tag := str(item.get("tag", ""))
    if pressed and not _selected_annul_alliances.has(tag):
        _selected_annul_alliances.append(tag)
    elif not pressed:
        _selected_annul_alliances.remove_at(_selected_annul_alliances.find(tag))
    _refresh_quote()

func _return_core_for_province(id: int) -> String:
    var prefix := "%d|" % id
    for value in _selected_return_cores:
        if value.begins_with(prefix):
            return value
    return ""

func _refresh_quote() -> void:
    if _tag.is_empty() or GameSession.backend == null:
        return
    _quote = GameSession.backend.quote_peace_treaty(_tag, _selected_provinces, _ducats_loans, _selected_annul_alliances, _selected_return_cores)
    if view == null:
        return
    view.set_text("reason", str(_quote.get("reason", "")))
    var risk: PackedStringArray = _quote.get("coalition_risk", PackedStringArray())
    view.set_text("warning", "包围网风险：" + ", ".join(risk)) if not risk.is_empty() else view.set_text("warning", "")
    var make := view.get_control("make_peace") as Button
    if make != null:
        make.disabled = not _quote.get("accepted", false)

func _confirm_white() -> void:
    _selected_provinces = PackedInt64Array()
    _selected_return_cores = PackedStringArray()
    _selected_annul_alliances = PackedStringArray()
    _ducats_loans = 0
    _dispatch("make_peace_treaty", {"provinces": _selected_provinces, "ducats_loans": 0, "annul_alliances": _selected_annul_alliances, "return_cores": _selected_return_cores}, {})

func _confirm_treaty() -> void:
    _dispatch("make_peace_treaty", {"provinces": _selected_provinces, "ducats_loans": _ducats_loans, "annul_alliances": _selected_annul_alliances, "return_cores": _selected_return_cores}, {})

func _dispatch(command: String, args: Dictionary, _action: Dictionary = {}) -> void:
    if command == "close":
        close()
        return
    args["target"] = _tag
    GameSession.dispatch_command(command, args)

func _exit_tree() -> void:
    pass
