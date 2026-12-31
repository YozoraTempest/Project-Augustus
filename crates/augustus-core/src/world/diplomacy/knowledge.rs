// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    DiplomacyError as E, DiplomaticAction, DirtyDomains as D, GameDate, KnowledgeSharing, Money,
    MonthlyBudget, World, institution::FULL_PROGRESS,
};

impl World {
    pub(in crate::world) fn valid_sharing_dates(
        &self,
        recipient: &str,
        row: &KnowledgeSharing,
        date: GameDate,
    ) -> bool {
        recipient != row.sender
            && self.script_catalog.enabled_dlcs.contains("Rule Britannia")
            && row.started_on <= date
            && date < row.expires_on
            && self
                .institution_rules
                .knowledge_sharing
                .is_some_and(|rules| {
                    row.started_on.checked_add_months(rules.duration_months) == Some(row.expires_on)
                })
    }

    // 按思潮声明顺序传播。首都区域随迁都变化，不在关系里复制省份列表。
    fn shared_institution(&self, sender: &str, recipient: &str) -> Option<&str> {
        let capital = self.country(recipient)?.capital?;
        let area = self.area_of(capital)?;
        self.institution_rules
            .definitions
            .iter()
            .map(|def| def.id.as_str())
            .find(|key| {
                self.institutions.embraced(sender, key)
                    && !self.institutions.embraced(recipient, key)
                    && self.owned_land_provinces(recipient).any(|id| {
                        self.area_of(id) == Some(area)
                            && self.institutions.progress(id, key) < FULL_PROGRESS
                    })
            })
    }

    pub(in crate::world) fn sharing_institution(
        &self,
        recipient: &str,
        date: GameDate,
    ) -> Option<&str> {
        let row = self.diplomacy.knowledge_sharing(recipient)?;
        if !self.valid_sharing_dates(recipient, row, date)
            || self.at_war(&row.sender, recipient)
            || !self.is_playable_country(&row.sender)
            || !self.is_playable_country(recipient)
            || !self.country(recipient)?.finances.loans().is_empty()
        {
            return None;
        }
        self.shared_institution(&row.sender, recipient)
    }

    pub(in crate::world) fn sharing_growth(
        &self,
        recipient: &str,
        id: u32,
        key: &str,
        date: GameDate,
    ) -> i64 {
        let Some(rules) = self.institution_rules.knowledge_sharing else {
            return 0;
        };
        if !self.diplomacy.knowledge_sharing.contains_key(recipient) {
            return 0;
        }
        if self.sharing_institution(recipient, date) == Some(key)
            && self
                .country(recipient)
                .and_then(|c| c.capital)
                .and_then(|p| self.area_of(p))
                == self.area_of(id)
        {
            rules.growth_milli_per_year
        } else {
            0
        }
    }

    /// 返回按本月预算预计的月费。答复时重新计算，不预扣或冻结资金。
    pub fn quote_knowledge_sharing(
        &self,
        sender: &str,
        recipient: &str,
        date: GameDate,
    ) -> Result<Money, E> {
        let invalid = E::KnowledgeSharingUnavailable;
        let Some(rules) = self.institution_rules.knowledge_sharing else {
            return Err(invalid);
        };
        if self.shadow_target.is_some()
            || sender == recipient
            || !self.script_catalog.enabled_dlcs.contains("Rule Britannia")
            || !self.is_playable_country(sender)
            || !self.is_playable_country(recipient)
            || self.at_war(sender, recipient)
            || self.diplomacy.knowledge_sharing.contains_key(recipient)
            || self
                .diplomacy
                .knowledge_sharing
                .values()
                .any(|row| row.sender == recipient)
            || self.diplomacy.knowledge_sharing.contains_key(sender)
            || !self.countries[recipient].finances.loans().is_empty()
            || self.shared_institution(sender, recipient).is_none()
            || rules.duration_months == 0
            || date.checked_add_months(rules.duration_months).is_none()
        {
            return Err(invalid);
        }
        let seas = self.colonial_seas(sender);
        let range = self.effective_colonial_range(sender);
        let sight = self.visibility_for(Some(sender));
        if !self.owned_land_provinces(recipient).any(|id| {
            sight.get(id as usize).is_some_and(|s| *s > 0)
                && self
                    .colonial_distance(sender, id, &seas)
                    .is_some_and(|d| d <= range)
        }) {
            return Err(invalid);
        }
        let budget = self
            .forecast_country_monthly_budget(recipient, date)
            .ok_or(E::UnknownCountry)?;
        let fee = budget.total_income() * rules.income_fraction;
        if budget.balance() < fee || fee < Money::ZERO {
            return Err(invalid);
        }
        Ok(fee)
    }

    pub(super) fn sharing_recipient<'a>(&self, a: &'a str, b: &'a str) -> Option<&'a str> {
        [(a, b), (b, a)]
            .into_iter()
            .find_map(|(sender, recipient)| {
                self.diplomacy
                    .knowledge_sharing(recipient)
                    .filter(|row| row.sender == sender)
                    .map(|_| recipient)
            })
    }

    pub(super) fn commit_sharing(
        &mut self,
        a: &str,
        b: &str,
        action: DiplomaticAction,
        date: GameDate,
    ) {
        if action == DiplomaticAction::CancelKnowledgeSharing {
            if let Some(recipient) = self.sharing_recipient(a, b) {
                self.end_sharing(recipient);
            }
        } else {
            let rules = self.institution_rules.knowledge_sharing.unwrap();
            self.diplomacy.knowledge_sharing.insert(
                b.into(),
                KnowledgeSharing {
                    sender: a.into(),
                    started_on: date,
                    expires_on: date.checked_add_months(rules.duration_months).unwrap(),
                },
            );
            self.sharing_changed(a, b);
        }
    }

    fn sharing_changed(&mut self, sender: &str, recipient: &str) {
        for tag in [sender, recipient] {
            self.change_log.country(
                D::DIPLOMACY
                    | D::INSTITUTIONS
                    | D::TREASURY
                    | D::GOVERNMENT_MECHANICS
                    | D::MODIFIERS,
                tag,
            );
        }
    }

    fn end_sharing(&mut self, recipient: &str) {
        if let Some(row) = self.diplomacy.knowledge_sharing.remove(recipient) {
            self.sharing_changed(&row.sender, recipient);
        }
    }

    pub(in crate::world) fn end_country_sharing(&mut self, tag: &str) {
        let ended: Vec<_> = self
            .diplomacy
            .knowledge_sharing
            .iter()
            .filter(|(to, row)| *to == tag || row.sender == tag)
            .map(|(to, _)| to.clone())
            .collect();
        for to in ended {
            self.end_sharing(&to);
        }
    }

    pub(in crate::world) fn prune_sharing(&mut self, date: GameDate) {
        let ended: Vec<_> = self
            .diplomacy
            .knowledge_sharing
            .keys()
            .filter(|to| self.sharing_institution(to, date).is_none())
            .cloned()
            .collect();
        for to in ended {
            self.end_sharing(&to);
        }
    }

    pub(in crate::world) fn forecast_sharing(&self, tag: &str, budget: &mut MonthlyBudget) {
        let Some(rules) = self.institution_rules.knowledge_sharing else {
            return;
        };
        if self.diplomacy.knowledge_sharing.contains_key(tag) {
            budget.knowledge_sharing_fee = budget.total_income() * rules.income_fraction;
        }
        for (to, row) in &self.diplomacy.knowledge_sharing {
            if row.sender == tag {
                let (base, _) = self.before_reinforcement_with_trade(to, self.trade_income(to));
                budget.knowledge_sharing_income += base.total_income() * rules.income_fraction;
            }
        }
    }

    pub(in crate::world) fn settle_sharing(&mut self, date: GameDate) {
        if self.diplomacy.knowledge_sharing.is_empty() {
            return;
        }
        self.prune_sharing(date);
        let Some(rules) = self.institution_rules.knowledge_sharing else {
            return;
        };
        let mut ended = vec![];
        for (to, row) in &self.diplomacy.knowledge_sharing {
            let finances = &self.countries[to].finances;
            let account = finances.last_settlement().unwrap();
            let fee = (account.tax + account.production + account.trade + account.vassal_income)
                * rules.income_fraction;
            if account.balance() < fee || finances.treasury() < fee {
                ended.push(to.clone());
                continue;
            }
            self.countries
                .get_mut(to)
                .unwrap()
                .finances
                .settle_sharing(Money::ZERO, fee);
            self.countries
                .get_mut(&row.sender)
                .unwrap()
                .finances
                .settle_sharing(fee, Money::ZERO);
        }
        for to in ended {
            self.end_sharing(&to);
        }
    }
}
