# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

func _init() -> void:
	_run.call_deferred()


func _run() -> void:
	var visibility := load("res://scenes/game/binders/eu4_action_visibility.gd") as GDScript
	var player := {"government_key": "monarchy", "religion_key": "catholic", "dip_tech": 3}
	var target := {"government_key": "monarchy", "religion_key": "catholic"}
	var normal: Dictionary = visibility.snapshot("FRA", "ENG", player, target, {}, {
		"can_offer_alliance": false, "can_fabricate_claim": false, "at_war": true})
	# Ordinary rows do not depend on quotes, a free diplomat, valid claims or acceptance.
	for key: String in ["ALLIANCETITLE", "IMPROVERELATIONTITLE", "INSULTTITLE", "FABRICATECLAIMTITLE",
		"FORMJOINCOALITIONTITLE", "THREATENWARTITLE", "OFFERLOANTITLE", "RMTITLE", "CLAIMTITLE"]:
		if not _expect(visibility.is_shown(key, normal), "ordinary action remains visible: " + key):
			return
	for key: String in ["OFFERSUPPORTINDEPENDENCETITLE", "AGITATEFORLIBERTYTITLE", "CONVERT_TRIBUTARY_TO_VASSAL_DIPLO_ACTION",
		"ASKFORTRIBUTARYTITLE", "ENFORCEPEACETITLE", "PREPARE_FOR_WAR", "INTERVENEINWARTITLE",
		"TAKEONDEBTTITLE", "STEALMAPTITLE", "INFILTRATETITLE"]:
		if not _expect(not visibility.is_shown(key, normal), "inapplicable action hidden: " + key):
			return
	player.dip_tech = 27
	var subject: Dictionary = visibility.snapshot("FRA", "ENG", player, target, {"overlords": ["POR"], "is_allied": true}, {})
	var own: Dictionary = visibility.snapshot("FRA", "ENG", player, target, {"overlords": ["FRA"]}, {})
	if not _expect(visibility.is_shown("OFFERSUPPORTINDEPENDENCETITLE", subject)
		and visibility.is_shown("AGITATEFORLIBERTYTITLE", subject)
		and not visibility.is_shown("OFFERSUPPORTINDEPENDENCETITLE", own)
		and not visibility.is_shown("AGITATEFORLIBERTYTITLE", own)
		and visibility.is_shown("PREPARE_FOR_WAR", subject), "foreign subject and alliance"):
		return
	target.wars = [{"attacker": "ENG", "defender": "POR", "status": "ongoing"}]
	target.religion_key = "confucianism"
	target.diplomacy = [{"icon": "GFX_diplomacy_amtributary", "tag": "FRA"}]
	player.government_reforms = ["celestial_empire"]
	var tributary: Dictionary = visibility.snapshot("FRA", "ENG", player, target, {}, {})
	if not _expect(visibility.is_shown("CONVERT_TRIBUTARY_TO_VASSAL_DIPLO_ACTION", tributary)
		and not visibility.is_shown("OFFERSUPPORTINDEPENDENCETITLE", tributary)
		and visibility.is_shown("ENFORCEPEACETITLE", tributary)
		and not visibility.is_shown("ASKFORTRIBUTARYTITLE", tributary)
		and not visibility.is_shown("CLAIMTITLE", tributary), "tribute, war and dynasty identity"):
		return
	target.diplomacy = []
	target.government_key = "republic"
	var republic: Dictionary = visibility.snapshot("FRA", "ENG", player, target, {}, {})
	if not _expect(visibility.is_shown("ASKFORTRIBUTARYTITLE", republic)
		and not visibility.is_shown("RMTITLE", republic), "tributary eligibility and republic"):
		return
	print("[DIPLOMACY_VISIBILITY] PASS")
	quit()


func _expect(condition: bool, message: String) -> bool:
	if not condition:
		push_error(message)
		quit(1)
	return condition
