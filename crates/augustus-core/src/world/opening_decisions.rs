// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use crate::{Country, DirtyDomains, GameDate, Province, World, WorldError, script::ScriptError};

impl World {
    /// 用目标日的国家和省份建立独立的决议预览，沿用当前内容的脚本和索引。
    /// 省份表须包含该国首都；其他省主和控制国只登记标识。数据无效时返回构造错误。
    pub fn opening_decision_preview(
        &self,
        country: Country,
        provinces: BTreeMap<u32, Province>,
    ) -> Result<Self, WorldError> {
        let mut countries = BTreeMap::from([(country.tag().to_owned(), country)]);
        for province in provinces.values() {
            for tag in province.owner.iter().chain(&province.controller) {
                if !countries.contains_key(tag) {
                    countries.insert(tag.clone(), Country::new(tag));
                }
            }
        }
        let active: Vec<_> = provinces.keys().copied().collect();
        let geography = active
            .iter()
            .filter_map(|id| self.script_geography.get(id).map(|geo| (*id, geo.clone())))
            .collect();
        let mut preview = Self::new(
            countries.into_values(),
            provinces,
            active,
            self.building_definitions().values().cloned(),
            self.military_rules().clone(),
            [],
        )?
        .with_script_geography(geography);
        preview.modifier_keys.faith.take();
        preview.script_catalog = self.script_catalog.clone();
        preview.script_index = self.script_index.clone();
        preview.culture_groups = self.culture_groups.clone();
        preview.religion_rules = self.religion_rules.clone();
        preview.technology_rules = self.technology_rules.clone();
        Ok(preview)
    }

    /// 按已排好的历史顺序施行 (日期、国家、决议 ID)，返回失败条目的序号及原因。
    /// 根层没有日期，使用开局日。历史已实施的决议只执行效果，不重新检查点击条件。
    pub fn replay_opening_decisions<'a>(
        &mut self,
        opening: GameDate,
        decisions: impl IntoIterator<Item = (Option<GameDate>, &'a str, &'a str)>,
    ) -> Vec<(usize, String)> {
        let mut errors = Vec::new();
        let mut day_seen = None;
        let mut applied = false;
        for (index, (day, tag, id)) in decisions.into_iter().enumerate() {
            let date = day.unwrap_or(opening);
            if date > opening {
                continue;
            }
            if applied && day.is_some() && day != day_seen {
                self.expire_script_modifiers(date, None);
                self.expire_named_opinions(date);
            }
            day_seen = day;
            match self.apply_opening_decision(tag, id, date) {
                Ok(changed) => applied |= changed,
                Err(reason) => errors.push((index, reason)),
            }
        }
        if applied {
            self.expire_script_modifiers(opening, None);
            self.expire_named_opinions(opening);
        }
        errors
    }

    fn apply_opening_decision(
        &mut self,
        tag: &str,
        id: &str,
        date: GameDate,
    ) -> Result<bool, String> {
        if self.country(tag).is_none() {
            return Err(ScriptError::InvalidScope.to_string());
        }
        if self
            .script_state
            .enacted_decisions
            .get(tag)
            .is_some_and(|history| history.contains(id))
        {
            return Ok(false);
        }
        let catalog = self.script_catalog.clone();
        let decision = catalog
            .decisions
            .get(id)
            .ok_or_else(|| ScriptError::UnknownDecision.to_string())?;
        if let Some(gap) = catalog
            .audit_effects(&decision.effect)
            .gaps
            .into_iter()
            .find(|gap| gap.code.is_blocking())
        {
            return Err(match gap.key {
                Some(key) => format!("{:?} '{key}' at {}", gap.code, gap.path),
                None => format!("{:?} at {}", gap.code, gap.path),
            });
        }
        self.country_effects(tag, &decision.effect, date, None, None, |_| {})
            .map_err(|error| error.to_string())?;
        self.record_enacted_decision(tag, id);
        self.change_log.country(DirtyDomains::SCRIPT, tag);
        Ok(true)
    }
}
