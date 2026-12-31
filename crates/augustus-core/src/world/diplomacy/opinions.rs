// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    DirtyDomains as D, GameDate, OpinionModifier, OpinionModifierKind, SubjectKind, World,
};

impl World {
    /// 将脚本好感从生效日推进到当前剧本日。显式月数优先，未知声明、无效双方或过期时返回 false。
    pub fn add_named_opinion(
        &mut self,
        observer: &str,
        target: &str,
        id: &str,
        applied: GameDate,
        as_of: GameDate,
        months: Option<u32>,
    ) -> bool {
        if observer == target
            || applied > as_of
            || self.country(observer).is_none()
            || self.country(target).is_none()
        {
            return false;
        }
        let Some(rule) = self.diplomacy_rules.opinions.get(id) else {
            return false;
        };
        let Some(base) = rule.value_milli else {
            return false;
        };
        let expires_on = match months.or(rule.duration_months) {
            Some(months) => match applied.checked_add_months(months) {
                Some(until) if until > as_of => Some(until),
                _ => return false,
            },
            None => None,
        };
        let min = rule.min_milli.unwrap_or(base.min(0));
        let max = rule.max_milli.unwrap_or(base.max(0));
        if min > max {
            return false;
        }
        let decay = rule.yearly_decay_milli.unwrap_or_default().unsigned_abs();
        let years = (as_of.year() - applied.year()) as u32;
        let remaining = base
            .unsigned_abs()
            .saturating_sub(decay.saturating_mul(years));
        if remaining == 0 && base != 0 {
            return false;
        }
        let value = (i64::from(remaining) * i64::from(base.signum())) as i32;
        let modifiers = self
            .diplomacy
            .opinions
            .entry((observer.into(), target.into()))
            .or_default();
        let previous = modifiers.iter_mut().find(
            |entry| matches!(&entry.kind, OpinionModifierKind::Named { id: key, .. } if key == id),
        );
        let old = previous.as_ref().map_or(0, |entry| entry.value_milli);
        let updated = OpinionModifier {
            kind: OpinionModifierKind::Named {
                id: id.into(),
                expires_on,
            },
            value_milli: old.saturating_add(value).clamp(min, max),
            yearly_decay_milli: decay,
            max_abs_milli: min.unsigned_abs().max(max.unsigned_abs()).max(decay),
        };
        match previous {
            Some(entry) if *entry == updated => return true,
            Some(entry) => *entry = updated,
            None => modifiers.push(updated),
        }
        if let Some(until) = expires_on {
            self.next_opinion_expiry =
                Some(self.next_opinion_expiry.map_or(until, |d| d.min(until)));
        }
        self.change_log.country(D::DIPLOMACY, observer);
        self.change_log.country(D::DIPLOMACY, target);
        true
    }

    pub(in crate::world) fn reindex_opinion_expiry(&mut self) {
        self.next_opinion_expiry = self
            .diplomacy
            .opinions
            .values()
            .flatten()
            .filter_map(|entry| match &entry.kind {
                OpinionModifierKind::Named { expires_on, .. } => *expires_on,
                _ => None,
            })
            .min();
    }

    pub(in crate::world) fn expire_named_opinions(&mut self, date: GameDate) {
        if self.next_opinion_expiry.is_none_or(|next| date < next) {
            return;
        }
        self.diplomacy
            .opinions
            .retain(|(observer, target), entries| {
                let count = entries.len();
                entries.retain(|entry| {
                    !matches!(entry.kind,
                        OpinionModifierKind::Named { expires_on: Some(until), .. } if until <= date
                    )
                });
                if count != entries.len() {
                    self.change_log.country(D::DIPLOMACY, observer);
                    self.change_log.country(D::DIPLOMACY, target);
                }
                !entries.is_empty()
            });
        self.reindex_opinion_expiry();
    }

    /// 计算观察国对目标国的固定好感（千分之一点）；未知国家返回 `None`。
    pub(super) fn static_opinion_milli(&self, observer: &str, target: &str) -> Option<i64> {
        let left = self.country(observer)?;
        let right = self.country(target)?;
        let diplomacy = self.diplomacy();
        let rules = &self.diplomacy_rules().opinions;
        let value = |id: &str| {
            rules
                .get(id)
                .and_then(|rule| rule.value_milli)
                .map(i64::from)
                .or_else(|| self.rivalry.rules.opinion.get(id).copied())
        };
        let mut total = 0;
        let mut add = |id: &str, fallback, active| {
            if active {
                total += value(id).unwrap_or(fallback);
            }
        };

        let republic = self
            .government(observer)
            .is_some_and(|government| government.kind == "republic");
        if let Some((left_faith, right_faith)) =
            left.religion.as_deref().zip(right.religion.as_deref())
        {
            if left_faith == right_faith {
                let religion = value("same_religion").unwrap_or(25_000);
                add("republic_same_religion", religion, republic);
                add("same_religion", religion, !republic);
            } else {
                let same_group = self
                    .script_faith_group(left_faith)
                    .zip(self.script_faith_group(right_faith))
                    .is_some_and(|(left, right)| left == right);
                let (regular, regular_border, reduced, reduced_border) = if same_group {
                    (
                        "different_religion_same_group",
                        "different_religion_same_group_border",
                        "republic_different_religion_same_group",
                        "republic_different_religion_same_group_border",
                    )
                } else {
                    (
                        "different_religions_group",
                        "different_religions_group_border",
                        "republic_different_religions_group",
                        "republic_different_religions_group_border",
                    )
                };
                let (base, border) = if republic && value(reduced).is_some() {
                    (reduced, reduced_border)
                } else {
                    (regular, regular_border)
                };
                let bordering =
                    value(border).is_some() && self.opinion_land_neighbors(observer, target);
                add(if bordering { border } else { base }, -10_000, true);
            }
        }

        let excommunicated =
            self.papacy.excommunicated.contains_key(target) && self.catholic(observer);
        let theocracy = excommunicated
            && self
                .government(observer)
                .is_some_and(|government| government.kind == "theocracy");
        add(
            "excommunicated_theocracy",
            value("excommunicated").unwrap_or(-50_000),
            theocracy,
        );
        add("excommunicated", -50_000, excommunicated && !theocracy);
        add("alliance", 50_000, diplomacy.allied(observer, target));
        add("at_war", -200_000, self.at_war(observer, target));
        add(
            "historical_friend",
            25_000,
            diplomacy.historical_friend(observer, target),
        );
        add(
            "historical_rival",
            -25_000,
            diplomacy.historical_rival(observer, target),
        );

        if let Some(tie) = diplomacy
            .subject(observer)
            .filter(|tie| tie.overlord == target)
            .or_else(|| {
                diplomacy
                    .subject(target)
                    .filter(|tie| tie.overlord == observer)
            })
        {
            let (id, fallback) = match (tie.kind, tie.script_type_id()) {
                (_, "eyalet" | "core_eyalet") => ("is_eyalet", 50_000),
                (SubjectKind::PersonalUnion, _) => ("in_union", 50_000),
                (SubjectKind::Colony, _) => ("colonial_relation", 150_000),
                _ => ("is_vassal", 50_000),
            };
            add(id, fallback, true);
        }

        add("rival", 0, diplomacy.rival(observer, target));
        add("enemy", 0, diplomacy.enemy(observer, target));
        add("embargo", 0, self.embargoes(target, observer));
        add(
            "allied_to_rival",
            0,
            value("allied_to_rival").is_some()
                && diplomacy
                    .rivals_of(observer)
                    .any(|rival| diplomacy.allied(target, rival)),
        );
        let succession = &self.diplomacy_rules().succession;
        let marriage = if left.monarch.is_some() && right.monarch.is_some() {
            succession.marriage_opinion
        } else {
            0
        };
        add(
            "royal_marriage",
            marriage,
            diplomacy.married(observer, target),
        );
        add("guaranteed", 0, diplomacy.guarantees(target, observer));
        add(
            "same_dynasty",
            succession.dynasty_opinion,
            self.same_dynasty(observer, target),
        );
        add(
            "in_war_together",
            0,
            value("in_war_together").is_some() && self.war_allies(observer, target),
        );
        add(
            "is_tributary",
            0,
            diplomacy.tributary_overlord(observer) == Some(target)
                || diplomacy.tributary_overlord(target) == Some(observer),
        );

        Some(total)
    }

    pub(in crate::world) fn opinion_land_neighbors(&self, observer: &str, target: &str) -> bool {
        let (Some(left), Some(right)) =
            (self.owned_land.get(observer), self.owned_land.get(target))
        else {
            return false;
        };
        let (smaller, larger) = if left.len() <= right.len() {
            (left, right)
        } else {
            (right, left)
        };
        smaller.iter().any(|&province| {
            self.land_neighbors(province)
                .is_some_and(|neighbors| neighbors.keys().any(|neighbor| larger.contains(neighbor)))
        })
    }
}
