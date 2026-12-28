// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HookAction {
    Effects(Vec<EffectStmt>),
    Events(Vec<String>),
    RandomEvents(Vec<(u64, String)>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnAction {
    BiYearlyPulse2,
    BiYearlyPulse3,
    BiYearlyPulse5,
    ThriYearlyPulse,
    ThriYearlyPulse2,
    ThriYearlyPulse3,
    ThriYearlyPulse4,
    FourYearPulse2,
    FourYearPulse4,
    FiveYearPulse,
    FiveYearPulse2,
    FiveYearPulse3,
    FiveYearPulse4,
    ColonialPulse,
    OverextensionPulse,
    Annexed,
    DiplomaticAnnex,
    Integrate,
    ColonyFinished,
    SiegeWonCountry,
    SiegeWonProvince,
    ReligionChange,
    TechTaken,
    RoyalMarriage,
    RoyalMarriageBroken,
    AllianceCreated,
    AllianceBroken,
    RebelsBreakCountry,
    HreDismantled,
    DeathElection,
    NewTermElection,
    WarWon,
    WarLost,
    SeparateWarWon,
    SeparateWarLost,
    ProvinceReligionChanged,
    ProvinceOwnerChange,
    BattleWonCountry,
    BattleLostCountry,
    BattleWonUnit,
    LeaderRecruited,
    BiYearlyPulse,
    BiYearlyPulse4,
    MonarchDeath,
    NewMonarch,
    NewHeir,
    HeirDeath,
    QueenDeath,
}

impl OnAction {
    pub fn key(self) -> &'static str {
        match self {
            Self::BiYearlyPulse2 => "on_bi_yearly_pulse_2",
            Self::BiYearlyPulse3 => "on_bi_yearly_pulse_3",
            Self::BiYearlyPulse5 => "on_bi_yearly_pulse_5",
            Self::ThriYearlyPulse => "on_thri_yearly_pulse",
            Self::ThriYearlyPulse2 => "on_thri_yearly_pulse_2",
            Self::ThriYearlyPulse3 => "on_thri_yearly_pulse_3",
            Self::ThriYearlyPulse4 => "on_thri_yearly_pulse_4",
            Self::FourYearPulse2 => "on_four_year_pulse_2",
            Self::FourYearPulse4 => "on_four_year_pulse_4",
            Self::FiveYearPulse => "on_five_year_pulse",
            Self::FiveYearPulse2 => "on_five_year_pulse_2",
            Self::FiveYearPulse3 => "on_five_year_pulse_3",
            Self::FiveYearPulse4 => "on_five_year_pulse_4",
            Self::ColonialPulse => "on_colonial_pulse",
            Self::OverextensionPulse => "on_overextension_pulse",
            Self::Annexed => "on_annexed",
            Self::DiplomaticAnnex => "on_diplomatic_annex",
            Self::Integrate => "on_integrate",
            Self::ColonyFinished => "on_colony_finished",
            Self::SiegeWonCountry => "on_siege_won_country",
            Self::SiegeWonProvince => "on_siege_won_province",
            Self::ReligionChange => "on_religion_change",
            Self::TechTaken => "on_tech_taken",
            Self::RoyalMarriage => "on_royal_marriage",
            Self::RoyalMarriageBroken => "on_royal_marriage_broken",
            Self::AllianceCreated => "on_alliance_created",
            Self::AllianceBroken => "on_alliance_broken",
            Self::RebelsBreakCountry => "on_rebels_break_country",
            Self::HreDismantled => "on_hre_dismantled",
            Self::DeathElection => "on_death_election",
            Self::NewTermElection => "on_new_term_election",
            Self::WarWon => "on_war_won",
            Self::WarLost => "on_war_lost",
            Self::SeparateWarWon => "on_separate_war_won",
            Self::SeparateWarLost => "on_separate_war_lost",
            Self::ProvinceReligionChanged => "on_province_religion_changed",
            Self::ProvinceOwnerChange => "on_province_owner_change",
            Self::BattleWonCountry => "on_battle_won_country",
            Self::BattleLostCountry => "on_battle_lost_country",
            Self::BattleWonUnit => "on_battle_won_unit",
            Self::LeaderRecruited => "on_leader_recruited",
            Self::BiYearlyPulse => "on_bi_yearly_pulse",
            Self::BiYearlyPulse4 => "on_bi_yearly_pulse_4",
            Self::MonarchDeath => "on_monarch_death",
            Self::NewMonarch => "on_new_monarch",
            Self::NewHeir => "on_new_heir",
            Self::HeirDeath => "on_heir_death",
            Self::QueenDeath => "on_queen_death",
        }
    }
}

impl Runner<'_> {
    fn hook_event(&mut self, c: &ScopeContext, d: &EventDef) -> Result {
        let Some((tag, province)) = self.hook_target(c, d, self.eval()) else {
            return Ok(());
        };
        self.fire(
            d,
            &tag,
            province,
            c.from.country(),
            c.event_targets.clone(),
            false,
        )
    }

    fn hook_target(
        &self,
        c: &ScopeContext,
        d: &EventDef,
        eval: Evaluator<'_>,
    ) -> Option<(String, Option<u32>)> {
        if self.world.script_state.fired_unique_events.contains(&d.id) {
            return None;
        }
        let tag = c.root.owner(self.world)?;
        let province = match d.kind {
            ScopeKind::Country => None,
            ScopeKind::Province => Some(c.root.province()?),
        };
        let eligible = self
            .world
            .company_event_trigger(tag, &d.id, self.date)
            .or_else(|| {
                self.world
                    .revolution_event_trigger(tag, &d.id, province, self.date)
            })
            .unwrap_or_else(|| {
                // 国家脉冲的每个候选都使用相同的根作用域；跨作用域事件仍须重建目标。
                if province.is_none()
                    && c.root.country() == Some(tag)
                    && c.current == c.root
                    && c.from.country().is_some()
                    && c.prev.is_none()
                    && c.depth == 0
                {
                    return eval.eval_bool(c, &d.trigger);
                }
                let mut target = context(province, tag, c.from.country());
                target.event_targets.clone_from(&c.event_targets);
                eval.eval_bool(&target, &d.trigger)
            });
        eligible.then(|| (tag.to_owned(), province))
    }

    pub(super) fn after_transfer(&mut self, id: u32, previous: Option<&str>, depth: u8) -> Result {
        if self.world.province(id).and_then(|p| p.owner.as_deref()) == previous {
            return Ok(());
        }
        self.clear_script_caches();
        self.dispatch(
            OnAction::ProvinceOwnerChange,
            context(Some(id), "", previous),
            depth + 1,
        )
    }

    pub(super) fn dispatch(&mut self, hook: OnAction, c: ScopeContext, depth: u8) -> Result {
        self.dispatch_with_ledger(hook, c, depth, None)
    }

    pub(super) fn dispatch_with_ledger(
        &mut self,
        hook: OnAction,
        mut c: ScopeContext,
        depth: u8,
        ledger: Option<&TradeLedger>,
    ) -> Result {
        if depth > MAX_SCOPE_DEPTH {
            return Err(ScriptError::StepLimit);
        }
        let catalog = self.world.script_catalog.clone();
        let Some(actions) = catalog.on_actions.get(hook.key()) else {
            return Ok(());
        };
        for (position, action) in actions.iter().enumerate() {
            self.step()?;
            match action {
                HookAction::Effects(body) => {
                    // Independent subscribers share a hook. Check only the selected arm of each
                    // top-level conditional, so dormant DLC effects cannot veto a transfer.
                    for stmt in body {
                        if let EffectStmt::If {
                            branches,
                            otherwise,
                        } = stmt
                        {
                            self.step()?;
                            let mut selected = otherwise.as_slice();
                            for (limit, branch) in branches {
                                match self.eval().eval_tri(&c, limit) {
                                    TriBool::True => {
                                        selected = branch;
                                        break;
                                    }
                                    TriBool::False => {}
                                    TriBool::Unknown => {
                                        selected = &[];
                                        break;
                                    }
                                }
                            }
                            self.run(&mut c, selected, depth + 1)?;
                        } else {
                            self.run(&mut c, std::slice::from_ref(stmt), depth)?;
                        }
                    }
                }
                HookAction::Events(ids) => {
                    for id in ids {
                        self.step()?;
                        if let Some(d) = catalog.events.get(id) {
                            self.hook_event(&c, d)?;
                        }
                    }
                }
                HookAction::RandomEvents(table) => {
                    // 只有第一张随机表仍保证与事务前的只读账本一致。
                    let prices = ledger.filter(|_| position == 0);
                    let weights: Vec<_> = self.eval().with_trade_ledger(prices, |eval| {
                        table
                            .iter()
                            .map(|(weight, id)| {
                                if id == "0" {
                                    return *weight;
                                }
                                let Some(d) = catalog.events.get(id) else {
                                    return 0;
                                };
                                if self.hook_target(&c, d, eval).is_some() {
                                    *weight
                                } else {
                                    0
                                }
                            })
                            .collect()
                    });
                    if let Some(i) = self.weighted(&weights)
                        && table[i].1 != "0"
                        && let Some(d) = catalog.events.get(&table[i].1)
                    {
                        self.hook_event(&c, d)?;
                    }
                }
            }
        }
        Ok(())
    }
}

impl World {
    pub(crate) fn term_elections(&mut self, date: GameDate) {
        if !self.has_hook(OnAction::NewTermElection) {
            return;
        }
        let due: Vec<_> = self
            .landed_country_tags()
            .filter(|t| {
                let Some(since) = self
                    .officeholder(t, crate::court::Role::Ruler)
                    .and_then(|person| person.office.since)
                else {
                    return false;
                };
                let years = date.year() - since.year();
                years > 0
                    && years % 4 == 0
                    && date.month() == since.month()
                    && date.day() == since.day()
                    && self.has_attribute(t, "has_term_election") == Some(true)
            })
            .cloned()
            .collect();
        for t in due {
            self.court_hook(OnAction::NewTermElection, &t, date);
        }
    }
    pub(crate) fn court_hook(&mut self, hook: OnAction, tag: &str, date: GameDate) {
        if !self.has_hook(hook) {
            return;
        }
        let mut next = self.clone();
        match next.dispatch_hook(
            hook,
            ScopeTarget::Country(tag.into()),
            None,
            date,
            None,
            None,
        ) {
            Ok(()) => *self = next,
            Err(e) => self.push_policy_diagnostic(
                tag,
                date,
                e.error_code(),
                format!("{}: {e}", hook.key()),
            ),
        }
    }
    pub(crate) fn scoped_hook(
        &mut self,
        hook: OnAction,
        root: ScopeTarget,
        from: ScopeTarget,
        date: GameDate,
    ) {
        if !self.has_hook(hook) {
            return;
        }
        let mut c = ScopeContext::new(root);
        c.from = from;
        let mut runner = self.country_runner(date, None, None);
        if let Err(err) = runner.attempt(|r| r.dispatch(hook, c.clone(), 0)) {
            let tag = c.root.owner(runner.world).unwrap_or_default().to_owned();
            runner.world.push_policy_diagnostic(
                &tag,
                date,
                err.error_code(),
                format!("{}: {err}", hook.key()),
            );
        }
    }
    pub(crate) fn military_hook(
        &mut self,
        hook: OnAction,
        country: &str,
        from: Option<&str>,
        date: GameDate,
    ) {
        if !self.has_hook(hook) {
            return;
        }
        let mut candidate = self.clone();
        if candidate
            .dispatch_hook(
                hook,
                ScopeTarget::Country(country.into()),
                from,
                date,
                None,
                None,
            )
            .is_ok()
        {
            *self = candidate;
        }
    }

    pub(crate) fn has_hook(&self, hook: OnAction) -> bool {
        self.script_catalog
            .on_actions
            .get(hook.key())
            .is_some_and(|a| !a.is_empty())
    }

    /// Called only on the candidate world of an authoritative transaction.
    pub(crate) fn dispatch_hook(
        &mut self,
        hook: OnAction,
        root: ScopeTarget,
        from: Option<&str>,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result {
        let mut c = ScopeContext::new(root);
        if hook == OnAction::BattleWonUnit {
            c.event_targets.insert("unit_owner".into(), c.root.clone());
        }
        if let Some(tag) = from {
            c.from = ScopeTarget::Country(tag.into());
        }
        self.country_runner(date, humans, sink).dispatch(hook, c, 0)
    }

    pub(crate) fn owner_changed(
        &mut self,
        id: u32,
        previous: Option<&str>,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result {
        self.country_runner(date, humans, sink)
            .after_transfer(id, previous, 0)
    }

    /// Explicit title transfers only. Occupation and identity rewrites never enter here.
    pub(crate) fn transfer_with_hooks(
        &mut self,
        ids: impl IntoIterator<Item = u32>,
        date: GameDate,
        sink: Option<&mut EventSink>,
        transfer: impl FnOnce(&mut World, Option<&mut EventSink>),
    ) -> Result {
        if !self.has_hook(OnAction::ProvinceOwnerChange) {
            transfer(self, sink);
            return Ok(());
        }
        let mut next = self.clone();
        let mut staged = EventSink::for_commit();
        transfer(&mut next, Some(&mut staged));
        for id in ids {
            let old = self.province(id).and_then(|p| p.owner.as_deref());
            next.owner_changed(id, old, date, None, Some(&mut staged))?;
        }
        *self = next;
        if let Some(out) = sink {
            for event in staged.drain() {
                out.push(event.date, event.kind);
            }
        }
        Ok(())
    }
}
