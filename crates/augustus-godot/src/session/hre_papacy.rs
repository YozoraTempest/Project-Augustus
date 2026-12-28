// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::text_role::Role;
use augustus_core::query::{
    HreOverview, HreScoreEntry, PapacyOverview, QueryRequest, QueryResponse,
};
use augustus_core::script::{Evaluator, ScopeContext, TriggerExpr};
use augustus_core::sync::SeatSyncTarget;
use augustus_core::{GameDate, HreReformBranch, HreReformTrack, LedgerPolicy};
use godot::builtin::vdict;
use std::cmp::Reverse;

fn loc(opening: &OpeningWorld, key: &str) -> String {
    crate::tooltip::english(opening, key)
        .unwrap_or(key)
        .to_owned()
}

fn loc_or(opening: &OpeningWorld, key: &str, fallback: &str) -> String {
    crate::tooltip::english(opening, key)
        .unwrap_or(fallback)
        .to_owned()
}

fn name_of(opening: &OpeningWorld, tag: &str) -> String {
    if tag.is_empty() {
        return String::new();
    }
    opening.display_name(tag)
}

fn signed_points(milli: i64) -> String {
    format!("{:+.2}", milli as f64 / 1000.0)
}

fn points(milli: i64) -> String {
    format!("{:.2}", milli as f64 / 1000.0)
}

fn point_cost(milli: i64) -> String {
    if milli % 1000 == 0 {
        (milli / 1000).to_string()
    } else {
        format!("{:.1}", milli as f64 / 1000.0)
    }
}

fn error_text(code: Option<&str>) -> String {
    code.map(|code| crate::error_text::project(code, &[]))
        .unwrap_or_default()
}

fn hre_score_label(opening: &OpeningWorld, key: &str) -> String {
    let loc_key = match key {
        "opinion" => "AUG_HRE_SCORE_OPINION",
        "diplomatic_reputation" => "AUG_HRE_SCORE_DIPLOMATIC_REPUTATION",
        "legitimacy" => "AUG_HRE_SCORE_LEGITIMACY",
        "prestige" => "AUG_HRE_SCORE_PRESTIGE",
        "alliance" => "AUG_HRE_SCORE_ALLIANCE",
        "overlord" => "AUG_HRE_SCORE_OVERLORD",
        "vassal_elector" => "AUG_HRE_SCORE_VASSAL_ELECTOR",
        "same_culture_group" => "AUG_HRE_SCORE_SAME_CULTURE_GROUP",
        "too_small" => "AUG_HRE_SCORE_TOO_SMALL",
        "big_country" => "AUG_HRE_SCORE_BIG_COUNTRY",
        "very_big_country" => "AUG_HRE_SCORE_VERY_BIG_COUNTRY",
        "non_member" => "AUG_HRE_SCORE_NON_MEMBER",
        "heretic" => "AUG_HRE_SCORE_HERETIC",
        "same_religion" => "AUG_HRE_SCORE_SAME_RELIGION",
        "emperor" => "AUG_HRE_SCORE_EMPEROR",
        "enemy" => "AUG_HRE_SCORE_ENEMY",
        "league_enemy" => "AUG_HRE_SCORE_LEAGUE_ENEMY",
        "core_claim" => "AUG_HRE_SCORE_CORE_CLAIM",
        "princes" => "AUG_HRE_IA_PRINCES",
        "free_cities" => "AUG_HRE_IA_FREE_CITIES",
        "missing_electors" => "AUG_HRE_IA_MISSING_ELECTORS",
        "foreign_provinces" => "AUG_HRE_IA_FOREIGN_PROVINCES",
        "heretics" => "AUG_HRE_IA_HERETICS",
        "internal_peace" => "AUG_HRE_IA_INTERNAL_PEACE",
        "imperial_authority" => "AUG_HRE_IA_MODIFIER",
        "imperial_authority_value" => "AUG_HRE_IA_VALUE",
        _ => return key.to_owned(),
    };
    loc(opening, loc_key)
}

fn papacy_influence_label(opening: &OpeningWorld, key: &str) -> String {
    let loc_key = match key {
        "base" => "AUG_PAPACY_INFLUENCE_BASE",
        "cardinals" => "AUG_PAPACY_INFLUENCE_CARDINALS",
        "opinion" => "AUG_PAPACY_INFLUENCE_OPINION",
        "papal_influence" => "AUG_PAPACY_INFLUENCE_MODIFIER",
        "age_and_rounding" => "AUG_PAPACY_INFLUENCE_AGE",
        _ => return key.to_owned(),
    };
    loc(opening, loc_key)
}

fn request_hre(
    session: &AugustusSession,
    opening: &OpeningWorld,
    tag: &str,
    date: GameDate,
) -> Option<HreOverview> {
    if session.room.is_some() {
        match session.query(QueryRequest::HreOverview).as_deref() {
            Some(QueryResponse::HreOverview(data)) => Some(data.clone()),
            _ => None,
        }
    } else {
        let state = opening.state();
        match state.execute_query(
            &SeatSyncTarget::Country(tag.to_owned()),
            state.player_visibility(),
            LedgerPolicy::Standard,
            date,
            &QueryRequest::HreOverview,
        ) {
            QueryResponse::HreOverview(data) => Some(data),
            _ => None,
        }
    }
}

fn request_papacy(
    session: &AugustusSession,
    opening: &OpeningWorld,
    tag: &str,
    date: GameDate,
) -> Option<PapacyOverview> {
    if session.room.is_some() {
        match session.query(QueryRequest::PapacyOverview).as_deref() {
            Some(QueryResponse::PapacyOverview(data)) => Some(data.clone()),
            _ => None,
        }
    } else {
        let state = opening.state();
        match state.execute_query(
            &SeatSyncTarget::Country(tag.to_owned()),
            state.player_visibility(),
            LedgerPolicy::Standard,
            date,
            &QueryRequest::PapacyOverview,
        ) {
            QueryResponse::PapacyOverview(data) => Some(data),
            _ => None,
        }
    }
}

fn breakdown_lines(
    opening: &OpeningWorld,
    lines: &mut Vec<String>,
    parts: &[HreScoreEntry],
    signed: bool,
) {
    for entry in parts {
        let value = if signed {
            signed_points(i64::from(entry.value))
        } else {
            format!("{:+}", entry.value)
        };
        lines.push(format!(
            "  {}: {value}",
            hre_score_label(opening, &entry.desc_key)
        ));
    }
}

fn reform_branch_name(branch: HreReformBranch) -> &'static str {
    match branch {
        HreReformBranch::NoDlc => "nodlc",
        HreReformBranch::Mainline => "mainline",
        HreReformBranch::LeftBranch => "left_branch",
        HreReformBranch::RightBranch => "right_branch",
    }
}

fn reform_track_name(track: HreReformTrack) -> &'static str {
    match track {
        HreReformTrack::Standard => "standard",
        HreReformTrack::Emperor => "emperor",
    }
}

/// 神圣罗马帝国主窗及投票、备用界面共用的只读数据字典。
pub(super) fn overview_hre(session: &AugustusSession) -> VarDictionary {
    let Some(opening) = session.world.as_ref() else {
        return VarDictionary::new();
    };
    let Some(tag) = session.player_country.as_deref() else {
        return VarDictionary::new();
    };
    let date = session.world_date(opening);
    let Some(data) = request_hre(session, opening, tag, date) else {
        if session.room.is_some() {
            return vdict! {
                "loading" => true,
                "electors" => &Array::<VarDictionary>::new(),
                "reforms" => &Array::<VarDictionary>::new(),
                "free_cities" => &Array::<VarDictionary>::new(),
                "members" => &Array::<VarDictionary>::new(),
            };
        }
        return VarDictionary::new();
    };
    let world = opening.state();
    let visibility = world.player_visibility();

    let authority_label = loc(opening, "HRE_IMPERIALAUTHORITY");
    let monthly_label = loc_or(
        opening,
        "AUG_HRE_MONTHLY_AUTHORITY",
        "Monthly Imperial Authority",
    );
    let mut authority_lines = vec![
        Role::Highlight.paint(&authority_label),
        format!(
            "{authority_label}: {}",
            points(i64::from(data.authority_milli))
        ),
        format!(
            "{monthly_label}: {}",
            signed_points(i64::from(data.monthly_authority_milli))
        ),
    ];
    breakdown_lines(
        opening,
        &mut authority_lines,
        &data.authority_breakdown,
        true,
    );
    let authority_tooltip = authority_lines.join("\n");

    let eligible: Vec<&str> = if data.own_is_elector
        || data
            .electors
            .iter()
            .any(|row| !row.is_own && row.vote.is_none())
    {
        world
            .country_tags()
            .map(String::as_str)
            .filter(|candidate| eligible_emperor(world, &data, candidate, date))
            .collect()
    } else {
        Vec::new()
    };
    let mut electors = Array::<VarDictionary>::new();
    for elector in &data.electors {
        let elector_name = name_of(opening, &elector.elector);
        let display_vote: Option<String> = elector.vote.clone().or_else(|| {
            (!elector.is_own)
                .then(|| best_vote_candidate(world, &elector.elector, &eligible))
                .flatten()
                .filter(|candidate| known_country(world, tag, visibility, candidate))
        });
        let mut lines = vec![Role::Highlight.paint(&elector_name)];
        if let Some(vote) = &display_vote {
            lines.push(format!(
                "{}: {}",
                loc_or(opening, "AUG_HRE_VOTE_TARGET", "Vote"),
                name_of(opening, vote)
            ));
        }
        if let Some(score) = &elector.vote_score {
            lines.push(format!(
                "{}: {:+}",
                loc_or(opening, "AUG_HRE_VOTE_SCORE", "Vote score"),
                score.score
            ));
            breakdown_lines(opening, &mut lines, &score.breakdown, false);
        } else if let Some(vote) = &display_vote {
            let (score, parts) = augustus_core::elector_vote_score(world, &elector.elector, vote);
            lines.push(format!(
                "{}: {:+}",
                loc_or(opening, "AUG_HRE_VOTE_SCORE", "Vote score"),
                score
            ));
            for (key, value) in &parts {
                lines.push(format!("  {}: {:+}", hre_score_label(opening, key), value));
            }
        }
        if let Some(own) = &elector.own_score {
            lines.push(format!(
                "{}: {:+}",
                loc_or(opening, "AUG_HRE_OWN_SCORE", "Score for us"),
                own.score
            ));
            breakdown_lines(opening, &mut lines, &own.breakdown, false);
        }
        if let Some(until) = elector.vote_cooldown_until {
            lines.push(format!(
                "{}: {until}",
                loc_or(opening, "AUG_HRE_VOTE_COOLDOWN", "Cannot change vote until")
            ));
        }
        let relation_text = elector
            .own_score
            .as_ref()
            .or(elector.vote_score.as_ref())
            .map(|score| {
                Role::compare(score.score, 0, false, Role::Plain)
                    .paint(format_args!("{:+}", score.score))
            })
            .unwrap_or_default();
        let mut row = vdict! {
            "id" => elector.elector.as_str(),
            "elector" => elector.elector.as_str(),
            "name" => elector_name.as_str(),
            "vote" => display_vote.as_deref().unwrap_or(""),
            "vote_name" => display_vote.as_deref().map(|t| name_of(opening, t)).unwrap_or_default().as_str(),
            "score" => i64::from(elector.vote_score.as_ref().map_or(0, |score| score.score)),
            "relation_text" => relation_text.as_str(),
            "is_own" => elector.is_own,
            "tooltip" => lines.join("\n").as_str(),
        };
        match elector.own_score.as_ref() {
            Some(score) => row.set("own_score", i64::from(score.score)),
            None => row.set("own_score", &Variant::nil()),
        }
        match elector.vote_cooldown_until {
            Some(until) => row.set("cooldown_until", until.to_string().as_str()),
            None => row.set("cooldown_until", &Variant::nil()),
        }
        electors.push(&row);
    }

    let mut reforms = Array::<VarDictionary>::new();
    for reform in &data.reforms {
        let name = crate::tooltip::english(opening, &format!("{}_title", reform.id))
            .map(str::to_owned)
            .unwrap_or_else(|| loc(opening, &reform.id));
        let desc = crate::tooltip::english(opening, &format!("{}_desc", reform.id))
            .unwrap_or("")
            .to_owned();
        let modifiers = super::ages::modifier_rows(opening, &reform.modifiers);
        let modifier_texts = super::ages::modifier_lines(opening, &reform.modifiers);
        let mut lines = vec![Role::Highlight.paint(&name)];
        if !desc.is_empty() {
            lines.push(desc.clone());
        }
        lines.push(
            loc_or(
                opening,
                "AUG_HRE_REFORM_VOTES",
                "Support: $YES$ for, $NO$ against",
            )
            .replace("$YES$", &reform.yes_votes.to_string())
            .replace("$NO$", &reform.no_votes.to_string()),
        );
        if !modifier_texts.is_empty() {
            lines.push(loc_or(opening, "AUG_HRE_REFORM_EFFECTS", "Effects:"));
            lines.extend(modifier_texts);
        }
        let failure = error_text(reform.error_code.as_deref());
        if !failure.is_empty() {
            lines.push(failure.clone());
        }
        let mut row = vdict! {
            "id" => reform.id.as_str(),
            "name" => name.as_str(),
            "desc" => desc.as_str(),
            "icon" => format!("GFX_{}", reform.id).as_str(),
            "branch" => reform_branch_name(reform.branch),
            "enacted" => reform.enacted,
            "can_enact" => reform.can_enact,
            "yes_votes" => reform.yes_votes as i64,
            "no_votes" => reform.no_votes as i64,
            "votes_text" => format!("{}/{}", reform.yes_votes, reform.no_votes).as_str(),
            "modifiers" => &modifiers,
            "tooltip" => lines.join("\n").as_str(),
        };
        crate::info::text(
            &mut row,
            "required_reform",
            reform.required_reform.as_deref(),
        );
        crate::info::text(&mut row, "disabled_by", reform.disabled_by.as_deref());
        crate::info::text(&mut row, "error_code", reform.error_code.as_deref());
        crate::info::text(
            &mut row,
            "error_text",
            (!failure.is_empty()).then_some(failure.as_str()),
        );
        reforms.push(&row);
    }

    let member_flags: BTreeMap<&str, &augustus_core::query::HreMemberView> = data
        .members
        .iter()
        .map(|member| (member.tag.as_str(), member))
        .collect();
    let mut free_cities = Array::<VarDictionary>::new();
    for city in &data.free_cities {
        let city_name = name_of(opening, city);
        let tooltip = format!(
            "{}\n{}",
            Role::Highlight.paint(&city_name),
            loc_or(opening, "AUG_HRE_FREE_CITY", "Free City")
        );
        let mut row = vdict! {
            "id" => city.as_str(),
            "tag" => city.as_str(),
            "name" => city_name.as_str(),
            "is_elector" => member_flags.get(city.as_str()).is_some_and(|m| m.is_elector),
            "is_free_city" => true,
            "tooltip" => tooltip.as_str(),
        };
        row.set(
            "is_emperor",
            member_flags
                .get(city.as_str())
                .is_some_and(|m| m.is_emperor),
        );
        row.set(
            "is_heretic",
            member_flags
                .get(city.as_str())
                .is_some_and(|m| m.is_heretic),
        );
        free_cities.push(&row);
    }

    let current_vote = data
        .electors
        .iter()
        .find(|elector| elector.elector == tag)
        .and_then(|elector| elector.vote.clone());
    let mut vote_candidates = Array::<VarDictionary>::new();
    for candidate in eligible.into_iter().filter(|_| data.own_is_elector) {
        if !known_country(world, tag, visibility, candidate) {
            continue;
        }
        let (score, parts) = augustus_core::elector_vote_score(world, tag, candidate);
        let member_name = name_of(opening, candidate);
        let mut lines = vec![Role::Highlight.paint(&member_name)];
        lines.push(format!(
            "{}: {:+}",
            loc_or(opening, "AUG_HRE_VOTE_SCORE", "Vote score"),
            score
        ));
        for (key, value) in &parts {
            lines.push(format!("  {}: {:+}", hre_score_label(opening, key), value));
        }
        let mut row = vdict! {
            "id" => candidate,
            "tag" => candidate,
            "name" => member_name.as_str(),
            "score" => i64::from(score),
            "score_text" => format!("{:+}", score).as_str(),
            "voted" => current_vote.as_deref() == Some(candidate),
            "tooltip" => lines.join("\n").as_str(),
        };
        row.set("is_player", candidate == tag);
        vote_candidates.push(&row);
    }

    let mut members = Array::<VarDictionary>::new();
    for member in &data.members {
        let member_name = name_of(opening, &member.tag);
        let mut lines = vec![Role::Highlight.paint(&member_name)];
        if member.is_emperor {
            lines.push(loc_or(opening, "AUG_HRE_ROLE_EMPEROR", "Emperor"));
        }
        if member.is_elector {
            lines.push(loc_or(opening, "AUG_HRE_ROLE_ELECTOR", "Elector"));
        }
        if member.is_free_city {
            lines.push(loc_or(opening, "AUG_HRE_FREE_CITY", "Free City"));
        }
        if member.is_heretic {
            lines.push(loc_or(opening, "AUG_HRE_ROLE_HERETIC", "Heretic Prince"));
        }
        let mut row = vdict! {
            "id" => member.tag.as_str(),
            "tag" => member.tag.as_str(),
            "name" => member_name.as_str(),
            "is_emperor" => member.is_emperor,
            "is_elector" => member.is_elector,
            "is_free_city" => member.is_free_city,
            "is_heretic" => member.is_heretic,
            "tooltip" => lines.join("\n").as_str(),
        };
        row.set("elector_outliner", member.is_elector);
        row.set("free_city_outliner", member.is_free_city);
        members.push(&row);
    }

    let emperor_name = data
        .emperor
        .as_deref()
        .map(|emperor| name_of(opening, emperor));
    let emperor_tooltip = data
        .emperor
        .as_deref()
        .map(|emperor| {
            format!(
                "{}\n{}\n{}: {}",
                Role::Highlight.paint(name_of(opening, emperor)),
                loc_or(opening, "AUG_HRE_EMPEROR_TITLE", "Holy Roman Emperor"),
                authority_label,
                points(i64::from(data.authority_milli))
            )
        })
        .unwrap_or_default();
    let dominant_religion_name = loc(opening, &data.dominant_religion);
    let mut religion_lines = vec![format!(
        "{}: {dominant_religion_name}",
        loc(opening, "HRE_DOMINANTFAITH")
    )];
    if data.religion_locked {
        religion_lines.push(loc_or(
            opening,
            "AUG_HRE_RELIGION_LOCKED",
            "The imperial religion is locked.",
        ));
    }
    if data.religion_treaty {
        religion_lines.push(loc_or(
            opening,
            "AUG_HRE_RELIGION_TREATY",
            "The Peace of Westphalia grants tolerance to Christian princes.",
        ));
    }
    let religion_tooltip = religion_lines.join("\n");

    let mut join_error_code = data.join_error_code.clone();
    if join_error_code.is_none()
        && (world.diplomacy().subject(tag).is_some() || !eligible_emperor(world, &data, tag, date))
    {
        join_error_code = Some("hre.cannot_join".to_owned());
    }
    let can_join = join_error_code.is_none();
    let join_error = error_text(join_error_code.as_deref());
    let leave_error = error_text(data.leave_error_code.as_deref());
    let dismantle_error = error_text(data.dismantle_error_code.as_deref());
    let add_all_error = error_text(data.add_all_provinces_error_code.as_deref());
    let is_member = world.is_hre_member(tag);
    let is_emperor = data.emperor.as_deref() == Some(tag);
    let cooldown_active = data
        .own_vote_cooldown_until
        .is_some_and(|until| until > date);
    let can_vote = data.own_is_elector && !data.dissolved && !cooldown_active;
    let vote_error = if data.dissolved {
        crate::error_text::project("hre.dissolved", &[])
    } else if !data.own_is_elector {
        crate::error_text::project("hre.not_elector", &[])
    } else if cooldown_active {
        data.own_vote_cooldown_until
            .map(|until| {
                loc_or(
                    opening,
                    "AUG_HRE_VOTE_COOLDOWN_UNTIL",
                    "Cannot change vote until $DATE$",
                )
                .replace("$DATE$", &until.to_string())
            })
            .unwrap_or_default()
    } else {
        String::new()
    };

    let mut result = vdict! {
        "loading" => false,
        "available" => true,
        "dissolved" => data.dissolved,
        "emperor" => data.emperor.as_deref().unwrap_or(""),
        "emperor_name" => emperor_name.as_deref().unwrap_or(""),
        "emperor_tooltip" => emperor_tooltip.as_str(),
        "benefits_tooltip" => emperor_tooltip.as_str(),
        "authority_milli" => i64::from(data.authority_milli),
        "authority_text" => points(i64::from(data.authority_milli)).as_str(),
        "monthly_authority_milli" => i64::from(data.monthly_authority_milli),
        "monthly_authority_text" => Role::compare(data.monthly_authority_milli, 0, false, Role::Plain)
            .paint(signed_points(i64::from(data.monthly_authority_milli))).as_str(),
        "authority_tooltip" => authority_tooltip.as_str(),
        "dominant_religion" => data.dominant_religion.as_str(),
        "dominant_religion_name" => dominant_religion_name.as_str(),
        "religion_locked" => data.religion_locked,
        "religion_treaty" => data.religion_treaty,
        "religion_tooltip" => religion_tooltip.as_str(),
        "internal_peace" => data.internal_peace,
        "inheritable" => data.inheritable,
        "reform_track" => reform_track_name(data.reform_track),
        "is_member" => is_member,
        "is_emperor" => is_emperor,
        "own_is_elector" => data.own_is_elector,
        "can_vote" => can_vote,
        "vote_error_text" => vote_error.as_str(),
        "electors" => &electors,
        "vote_candidates" => &vote_candidates,
        "reforms" => &reforms,
        "free_cities" => &free_cities,
        "members" => &members,
        "free_cities_text" => tooltip::eu4_text(opening, "HRE_NUM_FREE_CITIES",
            &[("NUM", &data.free_cities.len().to_string())]).unwrap_or_default(),
        "members_text" => tooltip::eu4_text(opening, "HRE_MEMBER_STAT",
            &[("NUM", &data.members.len().to_string())]).unwrap_or_default(),
        "can_join" => can_join,
        "join_error_code" => join_error_code.as_deref().unwrap_or(""),
        "join_error_text" => join_error.as_str(),
        "can_leave" => data.can_leave,
        "leave_error_code" => data.leave_error_code.as_deref().unwrap_or(""),
        "leave_error_text" => leave_error.as_str(),
        "can_dismantle" => data.can_dismantle,
        "dismantle_error_code" => data.dismantle_error_code.as_deref().unwrap_or(""),
        "dismantle_error_text" => dismantle_error.as_str(),
        "can_add_all_provinces" => data.can_add_all_provinces,
        "add_all_provinces_error_code" => data.add_all_provinces_error_code.as_deref().unwrap_or(""),
        "add_all_provinces_error_text" => add_all_error.as_str(),
        "join_tooltip" => join_error,
        "leave_tooltip" => leave_error,
        "dismantle_tooltip" => dismantle_error,
        "add_all_provinces_tooltip" => add_all_error,
    };
    match data.own_vote_cooldown_until {
        Some(until) => result.set("own_vote_cooldown_until", until.to_string().as_str()),
        None => result.set("own_vote_cooldown_until", &Variant::nil()),
    }
    match opening.religion_icon(&data.dominant_religion) {
        Some(frame) => result.set("dominant_religion_icon", i64::from(frame)),
        None => result.set("dominant_religion_icon", &Variant::nil()),
    }
    result
}

/// 教廷主窗、黄金诏书弹窗与备用界面共用的只读数据字典。
pub(super) fn overview_papacy(session: &AugustusSession) -> VarDictionary {
    let Some(opening) = session.world.as_ref() else {
        return VarDictionary::new();
    };
    let Some(tag) = session.player_country.as_deref() else {
        return VarDictionary::new();
    };
    let date = session.world_date(opening);
    let Some(data) = request_papacy(session, opening, tag, date) else {
        if session.room.is_some() {
            return vdict! {
                "loading" => true,
                "cardinals" => &Array::<VarDictionary>::new(),
                "actions" => &Array::<VarDictionary>::new(),
                "golden_bulls" => &Array::<VarDictionary>::new(),
                "excommunicated" => &Array::<VarDictionary>::new(),
            };
        }
        return VarDictionary::new();
    };
    let world = opening.state();
    let scripts = session.scripts();

    let mut influence_lines =
        vec![Role::Highlight.paint(loc_or(opening, "PAPACY_INFLUENCE_TITLE", "Papal Influence"))];
    influence_lines.push(format!(
        "{}: {}",
        loc_or(opening, "AUG_PAPACY_MONTHLY_INFLUENCE", "Monthly gain"),
        signed_points(i64::from(data.own_monthly_influence_milli))
    ));
    for entry in &data.own_influence_breakdown {
        influence_lines.push(format!(
            "  {}: {}",
            papacy_influence_label(opening, &entry.desc_key),
            signed_points(i64::from(entry.value_milli))
        ));
    }
    influence_lines.push(
        loc_or(
            opening,
            "AUG_PAPACY_AGE_FACTOR",
            "Age multiplier: $FACTOR$%",
        )
        .replace(
            "$FACTOR$",
            &format!("{:.0}", f64::from(data.papacy_factor_permille) / 10.0),
        ),
    );
    let own_influence_tooltip = influence_lines.join("\n");

    let reform_desire_text = format!("{:.1}%", f64::from(data.reform_desire_milli) / 1000.0);
    let reform_desire_tooltip = format!(
        "{}\n{}: {}\n{}: {:+}%",
        loc_or(opening, "AUG_PAPACY_REFORM_DESIRE", "Reform Desire"),
        loc_or(opening, "AUG_PAPACY_REFORM_DESIRE_VALUE", "Current"),
        reform_desire_text,
        loc_or(
            opening,
            "AUG_PAPACY_REFORM_DESIRE_MONTHLY",
            "Monthly change"
        ),
        f64::from(data.monthly_reform_desire_milli) / 1000.0
    );

    let eval = Evaluator::new(world, date, None);
    let scope = ScopeContext::country(tag);
    let action_rules = &world.papacy_rules().actions;
    let mut actions = Array::<VarDictionary>::new();
    let mut action_slots = 0usize;
    for (index, action) in data.actions.iter().enumerate() {
        let potential_met = action_rules
            .iter()
            .find(|rule| rule.id == action.id)
            .is_none_or(|rule| eval.eval_bool(&scope, &rule.potential));
        if !potential_met || action_slots >= 8 {
            continue;
        }
        let action_name = loc(opening, &action.id);
        let action_desc = crate::tooltip::english(opening, &format!("{}_desc", action.id))
            .unwrap_or("")
            .to_owned();
        let effects = scripts
            .as_ref()
            .map(|scripts| scripts.effects(&action.effects))
            .unwrap_or_default();
        let mut cost_parts = Vec::new();
        if action.influence_cost_milli > 0 {
            cost_parts.push(
                loc_or(
                    opening,
                    "AUG_PAPACY_ACTION_COST_INFLUENCE",
                    "$COST$ Papal Influence",
                )
                .replace(
                    "$COST$",
                    &point_cost(i64::from(action.influence_cost_milli)),
                ),
            );
        }
        if action.curia_treasury_cost > 0 {
            cost_parts.push(
                loc_or(
                    opening,
                    "AUG_PAPACY_ACTION_COST_TREASURY",
                    "$COST$ Curia Treasury",
                )
                .replace("$COST$", &action.curia_treasury_cost.to_string()),
            );
        }
        let failure = error_text(action.error_code.as_deref());
        let mut lines = vec![Role::Highlight.paint(&action_name)];
        if !action_desc.is_empty() {
            lines.push(action_desc.clone());
        }
        if !cost_parts.is_empty() {
            lines.push(format!(
                "{}: {}",
                loc_or(opening, "AUG_PAPACY_ACTION_COST", "Cost"),
                cost_parts.join(", ")
            ));
        }
        if !effects.trim().is_empty() {
            lines.extend(effects.lines().map(str::to_owned));
        }
        if !failure.is_empty() {
            lines.push(failure.clone());
        }
        let mut row = vdict! {
            "id" => action.id.as_str(),
            "name" => action_name.as_str(),
            "desc" => action_desc.as_str(),
            "frame" => (index + 1) as i64,
            "influence_cost" => i64::from(action.influence_cost),
            "influence_cost_milli" => i64::from(action.influence_cost_milli),
            "curia_treasury_cost" => i64::from(action.curia_treasury_cost),
            "cost_text" => cost_parts.join(", ").as_str(),
            "effects_text" => effects.as_str(),
            "can_trigger" => action.can_trigger,
            "potential_met" => potential_met,
            "tooltip" => lines.join("\n").as_str(),
        };
        crate::info::text(&mut row, "error_code", action.error_code.as_deref());
        crate::info::text(
            &mut row,
            "error_text",
            (!failure.is_empty()).then_some(failure.as_str()),
        );
        actions.push(&row);
        action_slots += 1;
    }

    let active_bull = data.active_golden_bull.clone();
    let mut golden_bulls = Array::<VarDictionary>::new();
    let mut active_bull_name = String::new();
    let mut active_bull_tooltip = String::new();
    for bull in &data.golden_bulls {
        let bull_name = loc(opening, &bull.id);
        let desc = crate::tooltip::english(opening, &format!("{}_DESC", bull.id))
            .unwrap_or("")
            .to_owned();
        let modifiers = super::ages::modifier_rows(opening, &bull.modifiers);
        let modifier_texts = super::ages::modifier_lines(opening, &bull.modifiers);
        let mut mechanics = Vec::new();
        for mechanic in &bull.mechanics {
            let key = match mechanic.as_str() {
                "crusades_after_age_limit" => "AUG_GOLDEN_BULL_MECH_CRUSADES",
                "cardinals_spread_institution" => "AUG_GOLDEN_BULL_MECH_CARDINALS",
                _ => continue,
            };
            mechanics.push(loc_or(opening, key, mechanic.as_str()));
        }
        let failure = error_text(bull.error_code.as_deref());
        let cost_text = format!("{:.2}", bull.cost.round_dp(2));
        let mut lines = vec![Role::Highlight.paint(&bull_name)];
        if !desc.is_empty() {
            lines.push(desc.clone());
        }
        lines.push(format!(
            "{}: {}",
            loc_or(opening, "PAPACY_COST", "Cost"),
            cost_text
        ));
        if !modifier_texts.is_empty() {
            lines.push(loc_or(opening, "AUG_GOLDEN_BULL_EFFECTS", "Effects:"));
            lines.extend(modifier_texts);
        }
        lines.extend(mechanics.iter().cloned());
        if !failure.is_empty() {
            lines.push(failure.clone());
        }
        let tooltip = lines.join("\n");
        let active = active_bull.as_deref() == Some(&bull.id);
        if active {
            active_bull_name = bull_name.clone();
            active_bull_tooltip = tooltip.clone();
        }
        let mut row = vdict! {
            "id" => bull.id.as_str(),
            "name" => bull_name.as_str(),
            "desc" => desc.as_str(),
            "icon" => format!("GFX_{}", bull.id).as_str(),
            "cost" => cost_text.as_str(),
            "can_pick" => bull.can_pick,
            "active" => active,
            "modifiers" => &modifiers,
            "mechanics_text" => mechanics.join("\n").as_str(),
            "tooltip" => tooltip.as_str(),
        };
        crate::info::text(&mut row, "error_code", bull.error_code.as_deref());
        crate::info::text(
            &mut row,
            "error_text",
            (!failure.is_empty()).then_some(failure.as_str()),
        );
        golden_bulls.push(&row);
    }

    let mut cardinals = Array::<VarDictionary>::new();
    for cardinal in &data.cardinals {
        if !cardinal.is_own && cardinal.cardinals == 0 && cardinal.invested_influence == 0 {
            continue;
        }
        let country_name = name_of(opening, &cardinal.country);
        let chance_text = format!(
            "{:.1}%",
            f64::from(cardinal.election_chance_permille) / 10.0
        );
        let influence_text = if cardinal.is_own {
            points(i64::from(data.own_influence_milli))
        } else {
            "—".to_owned()
        };
        let invested_text = cardinal.invested_influence.to_string();
        let mut lines = vec![Role::Highlight.paint(&country_name)];
        lines.push(format!(
            "{}: {}",
            loc_or(opening, "PAPACY_MEMBER_STATES", "Cardinals"),
            cardinal.cardinals
        ));
        lines.push(format!(
            "{}: {}",
            loc_or(opening, "PAPACY_LABEL_INVESTED", "Invested"),
            invested_text
        ));
        lines.push(format!(
            "{}: {}",
            loc_or(opening, "PAPACY_LABEL_CHANCE", "Chance"),
            chance_text
        ));
        if cardinal.is_own {
            lines.push(format!(
                "{}: {}",
                loc(opening, "PAPACY_INFLUENCE"),
                influence_text
            ));
        }
        let mut row = vdict! {
            "id" => cardinal.country.as_str(),
            "country" => cardinal.country.as_str(),
            "name" => country_name.as_str(),
            "loyalty" => i64::from(world.opinion_milli(&cardinal.country, &data.papal_tag).unwrap_or_default()),
            "cardinals" => cardinal.cardinals as i64,
            "number_of_cardinals" => cardinal.cardinals as i64,
            "invested" => i64::from(cardinal.invested_influence),
            "invested_text" => invested_text.as_str(),
            "chance_permille" => i64::from(cardinal.election_chance_permille),
            "chance_text" => chance_text.as_str(),
            "influence_text" => influence_text.as_str(),
            "is_own" => cardinal.is_own,
            "tooltip" => lines.join("\n").as_str(),
        };
        if cardinal.is_own {
            row.set("influence_milli", i64::from(data.own_influence_milli));
        } else {
            row.set("influence_milli", &Variant::nil());
        }
        cardinals.push(&row);
    }

    let mut excommunicated = Array::<VarDictionary>::new();
    for country in &data.excommunicated {
        let country_name = name_of(opening, country);
        let tooltip = format!(
            "{}\n{}",
            Role::Highlight.paint(&country_name),
            loc_or(opening, "AUG_PAPACY_EXCOMMUNICATED", "Excommunicated")
        );
        excommunicated.push(&vdict! {
            "id" => country.as_str(),
            "tag" => country.as_str(),
            "name" => country_name.as_str(),
            "tooltip" => tooltip.as_str(),
        });
    }

    let controller_name = data
        .controller
        .as_deref()
        .map(|controller| name_of(opening, controller));
    let controller_tooltip = data
        .controller
        .as_deref()
        .map(|controller| {
            format!(
                "{}\n{}",
                Role::Highlight.paint(name_of(opening, controller)),
                loc_or(opening, "AUG_PAPACY_CONTROLLER_TITLE", "Curia Controller")
            )
        })
        .unwrap_or_default();
    let crusade_name = data
        .crusade_target
        .as_deref()
        .map(|target| name_of(opening, target));
    let crusade_tooltip = data
        .crusade_target
        .as_deref()
        .map(|target| {
            let mut lines = vec![
                Role::Highlight.paint(name_of(opening, target)),
                loc_or(opening, "AUG_PAPACY_CRUSADE_TARGET", "Crusade target"),
            ];
            if let Some(until) = data.crusade_until {
                lines.push(
                    loc_or(opening, "AUG_PAPACY_CRUSADE_UNTIL", "Until $DATE$")
                        .replace("$DATE$", &until.to_string()),
                );
            }
            lines.join("\n")
        })
        .unwrap_or_default();
    let tithe_text = format!("{:.2}", data.monthly_tithe.round_dp(2));
    let tithe_tooltip = format!(
        "{}: {}\n{}",
        loc_or(opening, "AUG_PAPACY_MONTHLY_TITHE", "Monthly tithe"),
        tithe_text,
        loc_or(
            opening,
            "AUG_PAPACY_TITHE_DESC",
            "Catholic states contribute a share of their church income to the Curia."
        )
    );
    let invest_error = error_text(data.invest_error_code.as_deref());
    let indulgence_error = error_text(data.buy_indulgence_error_code.as_deref());
    let own_is_papal = tag == data.papal_tag.as_str();

    let mut result = vdict! {
        "loading" => false,
        "available" => !data.papal_tag.is_empty(),
        "papal_tag" => data.papal_tag.as_str(),
        "papal_name" => name_of(opening, &data.papal_tag).as_str(),
        "own_is_papal" => own_is_papal,
        "controller" => data.controller.as_deref().unwrap_or(""),
        "controller_name" => controller_name.as_deref().unwrap_or(""),
        "controller_tooltip" => controller_tooltip.as_str(),
        "curia_treasury" => format!("{:.2}", data.curia_treasury.round_dp(2)).as_str(),
        "curia_treasury_text" => format!("{:.2}", data.curia_treasury.round_dp(2)).as_str(),
        "monthly_tithe" => tithe_text.as_str(),
        "monthly_tithe_text" => tithe_text.as_str(),
        "tithe_tooltip" => tithe_tooltip.as_str(),
        "reform_desire_milli" => i64::from(data.reform_desire_milli),
        "reform_desire_text" => reform_desire_text.as_str(),
        "monthly_reform_desire_milli" => i64::from(data.monthly_reform_desire_milli),
        "monthly_reform_desire_text" => format!("{:+.1}%", f64::from(data.monthly_reform_desire_milli) / 1000.0).as_str(),
        "reform_desire_tooltip" => reform_desire_tooltip.as_str(),
        "active_golden_bull" => active_bull.as_deref().unwrap_or(""),
        "active_golden_bull_name" => active_bull_name.as_str(),
        "active_golden_bull_tooltip" => active_bull_tooltip.as_str(),
        "crusade_target" => data.crusade_target.as_deref().unwrap_or(""),
        "crusade_target_name" => crusade_name.as_deref().unwrap_or(""),
        "crusade_tooltip" => crusade_tooltip.as_str(),
        "excommunicated" => &excommunicated,
        "own_is_catholic" => data.own_is_catholic,
        "own_influence_milli" => i64::from(data.own_influence_milli),
        "own_influence_text" => points(i64::from(data.own_influence_milli)).as_str(),
        "own_monthly_influence_milli" => i64::from(data.own_monthly_influence_milli),
        "own_monthly_influence_text" => signed_points(i64::from(data.own_monthly_influence_milli)).as_str(),
        "own_influence_tooltip" => own_influence_tooltip.as_str(),
        "papacy_factor_permille" => i64::from(data.papacy_factor_permille),
        "own_invested" => i64::from(data.own_invested),
        "own_invested_text" => data.own_invested.to_string().as_str(),
        "own_election_chance_permille" => i64::from(data.own_election_chance_permille),
        "own_chance_text" => format!("{:.1}%", f64::from(data.own_election_chance_permille) / 10.0).as_str(),
        "invest_cost" => i64::from(data.invest_cost),
        "invest_cost_points" => i64::from(data.invest_cost / 1000),
        "invest_cost_text" => point_cost(i64::from(data.invest_cost)).as_str(),
        "can_invest" => data.can_invest,
        "invest_error_code" => data.invest_error_code.as_deref().unwrap_or(""),
        "invest_error_text" => invest_error.as_str(),
        "buy_indulgence_cost" => format!("{:.2}", data.buy_indulgence_cost.round_dp(2)).as_str(),
        "buy_indulgence_cost_text" => format!("{:.2}", data.buy_indulgence_cost.round_dp(2)).as_str(),
        "can_buy_indulgence" => data.can_buy_indulgence,
        "buy_indulgence_error_code" => data.buy_indulgence_error_code.as_deref().unwrap_or(""),
        "buy_indulgence_error_text" => indulgence_error.as_str(),
        "cardinals" => &cardinals,
        "actions" => &actions,
        "golden_bulls" => &golden_bulls,
    };
    match data.crusade_until {
        Some(until) => result.set("crusade_until", until.to_string().as_str()),
        None => result.set("crusade_until", &Variant::nil()),
    }
    result
}

/// 省份视图的帝国成员标记及切换合法性；与 `SetProvinceInHre` 的拒绝条件保持一致。
pub(super) fn province_hre(
    info: &mut VarDictionary,
    opening: &OpeningWorld,
    id: u32,
    player: Option<&str>,
    date: GameDate,
) {
    let world = opening.state();
    let Some(province) = world.province(id) else {
        return;
    };
    info.set("hre", province.hre);
    let Some(tag) = player else {
        return;
    };
    let Some(overview) = request_hre_raw(world, tag, date) else {
        return;
    };
    let join = !province.hre;
    let is_member = world.is_hre_member(tag);
    let is_emperor = overview.emperor.as_deref() == Some(tag);
    let capital = world.country(tag).and_then(|country| country.capital);
    let owns = world.owned_land_provinces(tag).any(|owned| owned == id);
    let error_code = if overview.dissolved || overview.emperor.is_none() {
        Some("hre.dissolved")
    } else if world.owned_land_provinces(tag).next().is_none() {
        Some("hre.not_member")
    } else if (!join && is_emperor && capital == Some(id))
        || (join
            && !is_member
            && (capital != Some(id)
                || world.diplomacy().subject(tag).is_some()
                || !eligible_emperor(world, &overview, tag, date)))
    {
        Some("hre.cannot_join")
    } else if !owns {
        Some("hre.province_not_eligible")
    } else {
        None
    };
    let error = error_text(error_code);
    let action_label = if join {
        loc_or(
            opening,
            "AUG_HRE_ADD_PROVINCE",
            "Add to the Holy Roman Empire",
        )
    } else {
        loc_or(
            opening,
            "AUG_HRE_REMOVE_PROVINCE",
            "Remove from the Holy Roman Empire",
        )
    };
    let state_label = if province.hre {
        loc_or(opening, "AUG_HRE_PROVINCE_MEMBER", "Imperial province")
    } else {
        loc_or(
            opening,
            "AUG_HRE_PROVINCE_FOREIGN",
            "Not in the Holy Roman Empire",
        )
    };
    let mut tooltip = vec![Role::Highlight.paint(state_label), action_label];
    if !error.is_empty() {
        tooltip.push(error.clone());
    }
    info.set("hre_action_join", join);
    info.set("can_toggle_hre", error_code.is_none());
    crate::info::text(info, "hre_error_code", error_code);
    crate::info::text(
        info,
        "hre_error_text",
        (!error.is_empty()).then_some(error.as_str()),
    );
    info.set("hre_is_emperor", is_emperor);
    info.set("hre_tooltip", tooltip.join("\n").as_str());
}

fn request_hre_raw(world: &augustus_core::World, tag: &str, date: GameDate) -> Option<HreOverview> {
    match world.execute_query(
        &SeatSyncTarget::Country(tag.to_owned()),
        world.player_visibility(),
        LedgerPolicy::Standard,
        date,
        &QueryRequest::HreOverview,
    ) {
        QueryResponse::HreOverview(data) => Some(data),
        _ => None,
    }
}

fn eligible_emperor(
    world: &augustus_core::World,
    overview: &HreOverview,
    tag: &str,
    date: GameDate,
) -> bool {
    let Some(religion) = world
        .country(tag)
        .and_then(|country| country.religion.as_deref())
    else {
        return false;
    };
    let papal_tag = world.papacy_rules().papal_tag.as_str();
    let christian_treaty = overview.religion_treaty
        && Evaluator::new(world, date, None).eval_bool(
            &ScopeContext::country(tag),
            &TriggerExpr::ReligionGroup("christian".to_owned()),
        );
    world.owned_land_provinces(tag).next().is_some()
        && tag != papal_tag
        && !overview.free_cities.iter().any(|city| city == tag)
        && world.diplomacy().subject(tag).is_none()
        && (religion == overview.dominant_religion || christian_treaty)
}

fn known_country(world: &augustus_core::World, player: &str, visibility: &[u8], tag: &str) -> bool {
    tag == player
        || world
            .owned_land_provinces(tag)
            .any(|id| visibility.get(id as usize).is_some_and(|&value| value > 0))
}

/// 开局 AI 选帝侯尚未落票时，按运行时同一评分规则展示其当前倾向目标。
fn best_vote_candidate(
    world: &augustus_core::World,
    elector: &str,
    eligible: &[&str],
) -> Option<String> {
    eligible
        .iter()
        .copied()
        .min_by_key(|tag| {
            (
                Reverse(augustus_core::elector_vote_score(world, elector, tag).0),
                *tag,
            )
        })
        .map(str::to_owned)
}
