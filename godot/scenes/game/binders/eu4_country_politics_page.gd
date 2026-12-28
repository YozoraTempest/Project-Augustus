# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested
signal reforms_requested

const Rebels := preload("res://scenes/game/binders/eu4_rebels_subview.gd")
const Disasters := preload("res://scenes/game/binders/eu4_disasters_subview.gd")
const Expansion := preload("res://scenes/game/binders/eu4_stability_expansion.gd")
const Culture := preload("res://scenes/game/binders/eu4_culture_subview.gd")
const Modifiers := preload("res://scenes/game/binders/eu4_country_modifiers.gd")
const Powers := preload("res://scenes/game/binders/eu4_government_powers.gd")
const Religion := preload("res://scenes/game/binders/eu4_religion_subview.gd")
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const Revolution := preload("res://scenes/game/binders/eu4_revolution.gd")
const Interactions := preload("res://scenes/game/binders/eu4_interactions.gd")
const SOURCE := {
	"government": "interface/countrygovernmentview.gui",
	"stability": "interface/countrystabilityview.gui",
	"religion": "interface/countryreligionview.gui",
}
const FIELDS := {
	"government": ["government_type_icon", "government_name", "monarch_cultures"],
	"stability": ["stability_value", "overex_progress_value"],
	"religion": ["current_religion_name", "secondary_religion_name", "religiousunity_value"],
}
const ART := {
	"government": ["bg_top", "background", "primary_culture"],
	"religion": ["religionpanel_bg_top", "religionpanel_bg_bottom", "current_religion_icon",
		"secondary_religion_banner", "secondary_religion_icon", "religious_unity_icon_with_frame"],
}
const BACKGROUND := {"government": "background", "stability": "countryview_bg", "religion": "religionpanel_bg_bottom"}
const TITLE := {"government": "CATEGORY_GOVERNMENT", "stability": "HEADER_STABILITY_EXPANSION", "religion": "HEADER_RELIGION"}
const BANDS := {"government": "gov_view_scaling_", "stability": "countrystabilityview_scaling_"}

var view: UiView
var _page: String
var _runtime: UiRuntime
var _original := false
var _politics: Dictionary = {}
var _epoch := -1
var _pending := false
var _background: TextureRect
var _background_spec: Dictionary
var _markers: Dictionary
var _expansion: Expansion
var _administration := preload("res://scenes/game/binders/administration_actions.gd").new()
var _revolution: Revolution
var _revolution_data: Dictionary = {}
var _culture: Node
var _modifiers: Modifiers
var _powers: Powers
var _religion: Religion
var _strengthen := {}
var _rank_action := {}
var _order := preload("res://scenes/game/binders/celestial_order.gd").new()


func _init(page: String) -> void:
	_page = page


func setup(directory: String, origin: Vector2, source: Dictionary = {}) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_runtime = UiRuntime.new()
	add_child(_runtime)
	var root_name := "country%sview" % _page
	if source.is_empty() and not directory.is_empty():
		var loaded := GameSession.assets.load_ui_document(directory, SOURCE[_page])
		if loaded.ok:
			source = loaded.document
	_original = _mount_original(directory, source, root_name, origin)
	if not _original:
		_mount_fallback()
	view = _runtime.view
	view.bind_button("close_button", close_requested.emit)
	view.set_tooltip("close_button", _loc("CLOSE"))
	if _page == "government":
		visibility_changed.connect(_order.dismiss)
		_revolution = Revolution.new()
		add_child(_revolution)
		_revolution.setup_government(view)
		_revolution.confirmed.connect(_confirm_revolution)
		if _original:
			_modifiers = Modifiers.new()
			_modifiers.setup(_runtime, directory)
			_powers = Powers.new()
			_powers.setup(_runtime, directory)
			if view.has_control("government_upgrade"):
				view.set_disabled("government_upgrade", true)
				view.bind_button("government_upgrade", _confirm_rank_upgrade)
			if view.has_control("government_change"):
				view.bind_button("government_change", reforms_requested.emit)
				_tooltip("government_change", _loc("GOTO_GOVERNMENT_REFORM_VIEW"))
		if view.has_control("strengthen_government"):
			view.bind_button("strengthen_government", _confirm_strengthen)
		_culture = Culture.new()
		add_child(_culture)
		if _original and view.has_control("cultures_window") \
				and _runtime.top_level_template("gov_view_cultureviewitem") != null:
			_culture.setup(view, directory)
		elif not _original:
			_culture.setup_fallback(view)
	elif _page == "religion" and _original:
		_religion = Religion.new()
		_religion.setup(_runtime, directory)
	if _original:
		_runtime.register_dynamic_overlay(_runtime.focus, root_name, func() -> Dictionary: return {"country": GameSession.get_player_country()})
		_background.resized.connect(_fit_art)
		_runtime.focus.item_rect_changed.connect(_fit_art)
		get_viewport().size_changed.connect(_fit_art)
		_fit_art()
	else:
		size = view.root.get_combined_minimum_size()
	if _page == "stability":
		if _original:
			_expansion = Expansion.new(view)
		if _original and view.has_control(Rebels.LIST) and view.has_control(Rebels.DETAIL):
			var rebels := Rebels.new()
			add_child(rebels)
			rebels.setup(view, directory)
		if _original and view.has_control(Disasters.BOX):
			var disasters := Disasters.new()
			add_child(disasters)
			disasters.setup(view, directory)
		var player := {"scope": "player"}
		for slot in ["stability_icon", "stability_value", "stability_progress_threshold"]:
			if view.has_control(slot):
				view.set_tooltip_ref(slot, "country.stability", player)
		view.set_tooltip_ref("stability_boost", "country.boost_stability", player)
		view.bind_button("stability_boost", _boost_stability)
		visibility_changed.connect(_administration.dismiss)
	if _page != "stability":
		var interactions := Interactions.new()
		add_child(interactions)
		interactions.setup(view, _page == "government", _background if _original else null)
	GameSession.ui_refresh.register(self, [self, view.root], _matches_commit, _refresh)


func motion_definition() -> Control:
	return _runtime.focus if _original else null


func close_subview() -> bool:
	return _modifiers != null and _modifiers.close()


func _mount_original(directory: String, source: Dictionary, root_name: String, origin: Vector2) -> bool:
	var window: Dictionary = source.get("templates", {}).get(root_name, {}).duplicate(true)
	if window.is_empty():
		return false
	_background_spec = Layout.child(window, BACKGROUND[_page])
	if _background_spec.is_empty():
		return false
	if _page != "stability":
		var keep: Array = FIELDS[_page] + ART[_page] + ["window_title", "close_button"]
		if _page == "government":
			keep.append_array(Revolution.GOVERNMENT_SLOTS + ["cultures_window", "strengthen_government",
				"government_mechanics_bg", Powers.LIST, "government_change", "government_upgrade"])
			keep.append_array(Modifiers.slots(window.children))
		elif _page == "religion":
			keep.append_array(Religion.slots())
			var specific := Layout.child(window, "protestant_specific_window")
			if not specific.is_empty():
				var label := Layout.child(specific, "church_power_label")
				if not label.is_empty():
					specific.children = [label]
					keep.append("protestant_specific_window")
		window.children = window.children.filter(func(child: Dictionary) -> bool: return child.name in keep or UiBuilder.contains_scripted(child))
	_markers = UiBuilder.direct_markers(source.roots)
	var mounted := source.duplicate()
	mounted.roots = _markers.values() + [window]
	if _page == "stability":
		mounted.templates = source.templates
	else:
		mounted.templates = {}
		var needed := Religion.templates() if _page == "religion" else Modifiers.templates() + ["gov_view_cultureviewitem"]
		for template: String in needed:
			if source.templates.has(template):
				mounted.templates[template] = source.templates[template]
	mounted.coordinate_space = "baseline_1080"
	Layout.shift(window, -origin)
	GameSession.ui_font_cache.use_directory(directory)
	_runtime.open_spec(mounted, GameSession.ui_font_cache)
	_runtime.show_window(root_name)
	var candidate := _runtime.view
	_background = candidate.get_control(BACKGROUND[_page]) as TextureRect
	if _background == null or _background.texture == null or not candidate.has_control("close_button"):
		return false
	if _page == "stability" and not candidate.has_control("stability_boost"):
		return false
	_background.mouse_filter = Control.MOUSE_FILTER_STOP
	return true


func _mount_fallback() -> void:
	var rows: Array = [UiSpec.text("window_title", {"text": _loc(TITLE[_page])})]
	for slot: String in FIELDS[_page]:
		if slot != "government_type_icon":
			rows.append(UiSpec.text(slot))
	if _page == "stability":
		rows.append(UiSpec.button("stability_boost", {"text": _loc("BOOST")}))
		rows.append(UiSpec.text("govcap_progress_value"))
		rows.append(UiSpec.button("core_all", {"text": tr("AUG_ADMIN_CORE_ALL")}))
		rows.append(UiSpec.text("disaster_summary"))
	elif _page == "government":
		rows.append(Revolution.government_fallback())
		rows.append(UiSpec.button("strengthen_government", {"text": _loc("STRENGTHEN_GOVERNMENT")}))
	var templates := {}
	if _page == "government":
		rows.append_array(Culture.fallback_rows())
		templates = Culture.fallback_templates()
	rows.append(UiSpec.button("close_button", {"text": _loc("CLOSE")}))
	_runtime.open_spec(UiSpec.document("country_" + _page, [UiSpec.column("fallback", {"gap": 6}, rows)], templates))


func _fit_art() -> void:
	# 原版用文档位置标记选择普通、大、超大底图；显式分辨率规则由运行时处理。
	var resolution := get_viewport_rect().size
	var band_extension := 0.0
	if BANDS.has(_page) and _background_spec.layout.responsive_rules.is_empty():
		var base: String = _background_spec.style.sprite
		var art: Texture2D
		for band: String in ["huge", "large"]:
			var marker: Dictionary = _markers.get(BANDS[_page] + band + "_min_inc", {})
			if marker.is_empty():
				continue
			var point := UiBuilder.marker_position(marker, resolution)
			if resolution.y < point.x:
				continue
			# 布局扩展跟随命中的分辨率标记；底图纹理缺失时继续按档位回退到普通底图。
			band_extension = maxf(band_extension, point.y)
			if art == null:
				art = _runtime.font_cache.texture_for(base + "_" + band)
		if art == null:
			art = _runtime.font_cache.texture_for(base)
		if art != null and art != _background.texture:
			_background.texture = art
			Layout.fit_intrinsic_art(_background, art)
	if _page == "government" and _culture != null:
		# 原版高分辨率底图的 gov_view_scaling_*_min_inc 同时抬高文化列表并下移槽位计数。
		_culture.apply_band(band_extension)
	size = (_runtime.focus.position + _background.get_rect().end).max(_background.size)


func _matches_commit(change: Dictionary) -> bool:
	return change.get("date_changed", false) or (int(change.get("domains", 0)) & ~AugustusSession.DIRTY_CLOCK) != 0


func _refresh(change: Dictionary) -> void:
	var epoch := int(change.epoch) if change.has("epoch") else int(GameSession.session.get_ui_read_version().epoch)
	if epoch != _epoch:
		_epoch = epoch
		_pending = false
	_politics = GameSession.session.get_country_politics_info(GameSession.get_player_country())
	if _page == "government":
		if _modifiers != null:
			_modifiers.present(change)
			_powers.present(change)
		_revolution_data = GameSession.session.get_revolution_overview()
		_revolution.present_government(_revolution_data, _revolution_data.get("embrace", {}),
			_revolution_data.get("claim", {}), _politics)
		if view.has_control("strengthen_government"):
			var data: Dictionary = GameSession.session.get_celestial_overview(false)
			var next: Dictionary = data.get("strengthen", {})
			if next != _strengthen or change.get("reset", false):
				_order.dismiss()
			_strengthen = next
			view.set_visible("strengthen_government", true)
			view.set_disabled("strengthen_government", not next.has("order"))
			GameSession.ui_tooltip_manager.set_text_tooltip(view.get_control("strengthen_government"), next.get("tip", ""))
	else:
		_present_politics(_politics)
		if _religion != null:
			_religion.present(GameSession.session.get_country_religion_overview())
	if _page == "stability":
		_present_disaster_summary()
	if _page != "stability":
		_refresh_country()


func _confirm_strengthen() -> void:
	_order.confirm(self, "strengthen_government", _strengthen, _refresh.bind({}))


func _confirm_rank_upgrade() -> void:
	_order.confirm(self, "upgrade_government_rank", _rank_action, _refresh.bind({}))


func present_government_rank(summary: Dictionary) -> void:
	var level := int(summary.effective_rank) if summary.get("effective_rank") != null else 0
	var action: Dictionary = summary.get("rank_action", {}).duplicate()
	var expected: Variant = action.get("expected")
	if level > 0 and expected is Dictionary and expected.get("current_rank") == level and expected.get("reason") == null:
		action.order = {"expected": JSON.stringify(action.expected)}
	if _rank_action.has("order") and action != _rank_action:
		_order.dismiss()
	_rank_action = action
	_show_icon("government_upgrade", level)
	view.set_disabled("government_upgrade", not action.has("order"))
	_tooltip("government_upgrade", action.get("tip", ""))


func _refresh_country() -> void:
	if not is_visible_in_tree():
		return
	var country := GameSession.backend.get_country_preview(GameSession.get_player_country())
	if _page == "government":
		var summary: Dictionary = GameSession.session.get_government_summary()
		var rank := _text(summary.get("rank_name", country.get("country_rank_name")))
		var reform := _text(country.get("government_name"))
		var type_name := _text(country.get("government_type_name"))
		_show_text("government_name", rank if not rank.is_empty() else reform)
		_tooltip("government_name", _join_lines([rank, reform]))
		_show_icon("government_type_icon", clampi(int(country.get("government_type_icon_frame", 1)), 1, 5))
		_tooltip("government_type_icon", _join_lines([type_name, rank]))
		if view.has_control("government_upgrade"):
			present_government_rank(summary)
	else:
		var religion := _text(country.get("religion"))
		_show_text("current_religion_name", religion)
		var secondary := _text(country.get("secondary_religion"))
		var secondary_name := _loc(secondary) if not secondary.is_empty() else ""
		_show_text("secondary_religion_name", secondary_name)
		_show_icon("current_religion_icon", int(country.get("religion_icon", 0)))
		_show_icon("secondary_religion_icon", int(country.get("secondary_religion_icon", 0)))
		_tooltip("current_religion_icon", religion)
		_tooltip("secondary_religion_icon", secondary_name)
		if view.has_control("secondary_religion_banner"):
			view.set_visible("secondary_religion_banner", not secondary.is_empty())


func _present_politics(data: Variant) -> void:
	var politics: Dictionary = data if data is Dictionary else {}
	if _page == "religion":
		var unity := _percent(politics.get("religious_unity_permille"), "MODIFIER_RELIGIOUS_UNITY")
		_show_text("religiousunity_value", unity)
		_tooltip("religious_unity_icon_with_frame", _loc("MODIFIER_RELIGIOUS_UNITY") + " " + unity)
		return
	var stability: Variant = politics.get("stability")
	var number := 0 if stability == null else int(stability)
	var value := "" if stability == null else ("%+d" % number if number != 0 else "0")
	_show_text("stability_value", value if _original or value.is_empty() else _loc("stability") + " " + value)
	_show_text("overex_progress_value", _percent(politics.get("overextension_permille"), "GOVSC_OVEREXTENSION"))
	if politics.get("overextension_permille") != null:
		_tooltip("overex_icon", "%s %.1f%%" % [_loc("GOVSC_OVEREXTENSION"), float(politics.overextension_permille) / 10.0])
	var can_core_all := _present_capacity()
	if _expansion != null:
		_expansion.present(number, GameSession.session.call("get_stability_expansion"))
	if can_core_all and view.has_control("overex_manage"):
		view.set_disabled("overex_manage", false)
	view.set_disabled("stability_boost", _pending or not politics.get("can_boost_stability", false))


func _confirm_revolution(action: String, expected: Dictionary) -> void:
	var offer: Dictionary = _revolution_data.get(action, {})
	if offer.get("expected", {}) != expected or not offer.has("order"):
		return
	var command: String = "embrace_revolution" if action == "embrace" else "claim_revolution_target"
	var result: Dictionary = await GameSession.dispatch_command(command, offer.order)
	if not result.ok:
		GameSession.ui_feedback.play_cue("cancel")
	_refresh({})


func _present_disaster_summary() -> void:
	if _original or not view.has_control("disaster_summary"):
		return
	var data: Variant = GameSession.session.get_disaster_progress() if GameSession.is_started() else {}
	var model: Dictionary = data if data is Dictionary else {}
	if bool(model.get("loading", false)):
		return
	var lines := PackedStringArray()
	var active: Variant = model.get("active")
	if active is Dictionary:
		lines.append("%s 100%%" % str(active.get("name", active.get("id", ""))))
	for candidate: Variant in model.get("candidates", []):
		if not candidate is Dictionary:
			continue
		if active is Dictionary and str(candidate.get("id", "")) == str(active.get("id", "")):
			continue
		lines.append("%s %.1f%%" % [str(candidate.get("name", candidate.get("id", ""))),
			float(candidate.progress_milli) / 1000.0])
	var summary := "—" if lines.is_empty() else "\n".join(lines)
	_show_text("disaster_summary", "%s\n%s" % [_loc("DISASTERS"), summary])


func _boost_stability() -> void:
	if _pending or not _politics.get("can_boost_stability", false):
		return
	_pending = true
	view.set_disabled("stability_boost", true)
	var request_epoch := _epoch
	await GameSession.dispatch_command("boost_stability")
	if request_epoch != int(GameSession.session.get_ui_read_version().epoch):
		return
	_pending = false
	_refresh({})


func _show_icon(slot: String, frame: int) -> void:
	if view.has_control(slot):
		view.set_visible(slot, frame > 0)
		if frame > 0:
			view.set_sprite_frame(slot, frame)


func _show_text(slot: String, text: String) -> void:
	if view.has_control(slot):
		view.set_text(slot, text)


func _tooltip(slot: String, title: String) -> void:
	var control := view.get_control(slot)
	if control != null:
		GameSession.ui_tooltip_manager.set_text_tooltip(control, title, "")


func _percent(value: Variant, caption: String) -> String:
	if value == null:
		return ""
	var number := "%.1f%%" % (float(value) / 10.0)
	return number if _original else _loc(caption) + " " + number


static func _text(value: Variant) -> String:
	return "" if value == null else str(value)


static func _join_lines(lines: Array) -> String:
	var parts: Array[String] = []
	for line: Variant in lines:
		var value := "" if line == null else str(line)
		if not value.strip_edges().is_empty():
			parts.append(value)
	return "\n".join(parts)


static func _loc(key: String) -> String:
	return GameSession.assets.localise_eu4(key)


func _present_capacity() -> bool:
	var data: Dictionary = GameSession.session.get_administration(0, "")
	var used := float(data.get("used", 0))
	var limit := float(data.get("limit", 0))
	if _expansion != null:
		_expansion._meter("govcap_progress", used, limit)
	var format := GameSession.assets.localisation_source("GOVCAP_PROGRESS_VALUE")
	var caption := format.replace("$USED|0$", str(roundi(used))).replace("$CAP|0$", str(roundi(limit)))
	if format.is_empty():
		caption = "%d/%d" % [roundi(used), roundi(limit)]
	_show_text("govcap_progress_value", "—" if data.is_empty() else caption)
	var tip: String = data.get("capacity_tooltip", "")
	var detail := GameSession.assets.localisation_source("STATE_DRO")
	for slot in ["governing_capacity_icon", "Governing Capacity_label", "govcap_progress",
			"govcap_progress_frame", "govcap_progress_value"]:
		GameSession.ui_tooltip_manager.set_text_tooltip(view.get_control(slot), tip, detail)
	var panel := view.get_control("manage_overext_window") if view.has_control("manage_overext_window") else view.root
	var core_all := view.get_control_in(panel, "core_all") as BaseButton
	_administration.bind(self, core_all, data, ["core_all"], _refresh.bind({}))
	return core_all != null and not core_all.disabled
