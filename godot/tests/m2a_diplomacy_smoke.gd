# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const WORLD := "res://tests/fixtures/m15_world"
const PARTIAL_MOD := "res://tests/fixtures/economy_missing_control"

var _tree: SceneTree
var _game: Node
var _session: AugustusSession
var _failures: Array[String] = []
var _orphan_baseline := 0

func run(tree: SceneTree) -> Array[String]:
    _tree = tree
    _game = tree.root.get_node("GameSession")
    _session = _game.session
    _orphan_baseline = Node.get_orphan_node_ids().size()
    var error := _session.load_opening(ProjectSettings.globalize_path(WORLD))
    _expect(error.is_empty(), "diplomacy smoke world loads: %s" % error)
    if not error.is_empty():
        return _failures
    error = _session.start_game("FRA")
    _expect(error.is_empty(), "diplomacy smoke game starts: %s" % error)
    if not error.is_empty():
        return _failures
    await _check_binders("")
    await _check_binders(ProjectSettings.globalize_path(PARTIAL_MOD))
    _session.return_to_opening()
    _expect(Node.get_orphan_node_ids().size() == _orphan_baseline, "diplomacy smoke leaves zero orphan nodes")
    return _failures

func _check_binders(directory: String) -> void:
    var orphan_count := Node.get_orphan_node_ids().size()
    var diplomacy := DiplomacyViewBinder.new()
    var peace := PeaceViewBinder.new()
    _tree.root.add_child(diplomacy)
    _tree.root.add_child(peace)
    diplomacy.setup(directory)
    peace.setup(directory)
    await _tree.process_frame
    diplomacy.hide()
    peace.hide()
    var stats := _session.ui_bridge_stats()
    _expect(stats.active_subscriptions == 0, "hidden diplomacy and peace panels have no active subscriptions")
    var country := diplomacy.open_for_country("FRA")
    _expect(country.is_empty(), "diplomacy panel opens for a country")
    await _tree.process_frame
    _expect(diplomacy.visible, "diplomacy panel is visible after opening")
    _expect(diplomacy._context.debug_snapshot().subscriptions["diplomacy.country"].scope == "country:FRA", "diplomacy panel rebinds country scope")
    country = diplomacy.open_for_country("FRA")
    _expect(country.is_empty(), "switching the diplomacy country keeps the subscription")
    _expect(diplomacy._context.debug_snapshot().subscriptions["diplomacy.country"].scope == "country:FRA", "diplomacy panel keeps a stable subscription id")
    diplomacy.hide()
    peace.open_for_country("FRA")
    await _tree.process_frame
    _expect(peace.visible, "peace panel opens for a country")
    _expect(peace._context.debug_snapshot().subscriptions["diplomacy.peace"].scope == "country:FRA", "peace panel binds the selected country")
    peace.open_for_country("ENG")
    _expect(peace._context.debug_snapshot().subscriptions["diplomacy.peace"].scope == "country:ENG", "peace panel rebinds a secondary country")
    peace.hide()
    var result := _session.dispatch_command("offer_alliance", {"target": "FRA"})
    _expect(not result.ok and result.code != "command.unknown_kind", "diplomacy command reaches the bridge")
    result = _session.dispatch_command("fabricate_claim", {"target": "FRA", "province_id": 1})
    _expect(not result.ok and result.code != "command.unknown_kind", "claim command reaches the bridge")
    result = _session.dispatch_command("declare_war_options", {"defender": "FRA", "cb": "no_cb", "call_allies": PackedStringArray()})
    _expect(not result.ok and result.code != "command.unknown_kind", "multilateral war command reaches the bridge")
    result = _session.dispatch_command("make_peace", {"target": "FRA", "provinces": PackedInt64Array(), "ducats_loans": 0})
    _expect(not result.ok and result.code != "command.unknown_kind", "separate peace command reaches the bridge")
    result = _session.dispatch_command("make_peace_treaty", {"target": "FRA", "provinces": PackedInt64Array(), "ducats_loans": 1, "annul_alliances": PackedStringArray(["ENG"]), "return_cores": PackedStringArray(["1|ENG"])})
    _expect(not result.ok and result.code != "command.unknown_kind", "full treaty terms reach the bridge")
    diplomacy.queue_free()
    peace.queue_free()
    await _tree.process_frame
    _expect(Node.get_orphan_node_ids().size() == orphan_count, "diplomacy binders release all controls and pooled rows")

func _expect(condition: bool, message: String) -> void:
    if not condition:
        _failures.append(message)
