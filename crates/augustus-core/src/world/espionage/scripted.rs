// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    EventSink, GameDate, Money, OpinionModifier, OpinionModifierKind, PowerChange, World,
    espionage::{
        CovertClause as Clause, CovertEffect as E, CovertScript, ExpectedCovert, NetworkKey,
        SpyError as Error,
    },
    script::{EffectStmt, ScopeContext},
};
use std::collections::BTreeMap;

impl Clause {
    fn scalar(&self) -> Result<&str, Error> {
        self.value.as_deref().ok_or(Error::Script)
    }
    fn field(&self, name: &str) -> Result<&str, Error> {
        let mut fields = self.children.iter().filter(|c| c.key == name);
        let value = fields.next().ok_or(Error::Script)?.scalar()?;
        if fields.next().is_some() {
            return Err(Error::Script);
        }
        Ok(value)
    }
    fn milli(&self) -> Result<i64, Error> {
        let n = self
            .field("value")?
            .parse::<Money>()
            .map_err(|_| Error::Script)?
            .checked_mul(Money::from(1000))
            .ok_or(Error::Script)?;
        if n.fract() != Money::ZERO {
            return Err(Error::Script);
        }
        i64::try_from(n).map_err(|_| Error::Script)
    }
    fn limit(&self) -> Result<&[Clause], Error> {
        self.children
            .first()
            .filter(|c| c.key == "limit")
            .map(|c| c.children.as_slice())
            .ok_or(Error::Script)
    }
}

struct Scope<'a> {
    key: &'a NetworkKey,
    target: &'a str,
    date: GameDate,
}
impl Scope<'_> {
    fn check(&self, w: &World, tag: &str, block: &[Clause]) -> Result<bool, Error> {
        for c in block {
            if !self.test(w, tag, c)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn test(&self, w: &World, tag: &str, c: &Clause) -> Result<bool, Error> {
        let a = &self.key.actor;
        let t = self.target;
        let value = c.value.as_deref().unwrap_or_default();
        let country = &w.countries[tag];
        let dev = |country: &str| {
            w.owned_land_provinces(country)
                .filter_map(|p| w.provinces[&p].development.total())
                .sum::<u64>()
        };
        let tech = |tag: &str| -> Result<i64, Error> {
            let country = &w.countries[tag];
            [country.adm_tech, country.dip_tech, country.mil_tech]
                .into_iter()
                .map(|l| l.map(i64::from).ok_or(Error::Script))
                .sum()
        };
        Ok(match c.key.as_str() {
            "always" if matches!(value, "yes" | "no") => value == "yes",
            "FROM" => self.check(w, t, &c.children)?,
            "ROOT" => self.check(w, a, &c.children)?,
            "NOT" => !self.check(w, tag, &c.children)?,
            "AND" | "custom_trigger_tooltip" => self.check(w, tag, &c.children)?,
            "tooltip" => true,
            "OR" => {
                for branch in &c.children {
                    if self.test(w, tag, branch)? {
                        return Ok(true);
                    }
                }
                false
            }
            "if" => !self.check(w, tag, c.limit()?)? || self.check(w, tag, &c.children[1..])?,
            "has_government_attribute" => w
                .has_attribute_at(tag, c.scalar()?, self.date, None)
                .ok_or(Error::Script)?,
            "has_government_mechanic" => w
                .has_government_mechanic_at(tag, c.scalar()?, self.date, None)
                .ok_or(Error::Script)?,
            "has_government_power" => w
                .eval_has_government_power(
                    tag,
                    c.field("mechanic_type")?,
                    c.field("power_type")?,
                    c.milli()?,
                    self.date,
                    None,
                )
                .ok_or(Error::Script)?,
            "has_unlocked_diplomatic_action" => {
                let id = c.field("type")?;
                w.espionage
                    .privileges
                    .get(tag)
                    .is_some_and(|p| p.actions.contains(id))
            }
            "has_estate_privilege" => w.estates().countries.get(tag).is_some_and(|state| {
                state
                    .slots
                    .values()
                    .any(|slot| slot.privileges.iter().any(|p| p.id == value))
            }),
            "has_country_flag" => w
                .script_state
                .country_flags
                .get(tag)
                .is_some_and(|flags| flags.contains(value)),
            "full_idea_group" => country.idea_groups.iter().any(|g| {
                g.group == value
                    && w.idea_rules()
                        .groups
                        .get(value)
                        .is_some_and(|d| g.purchased == d.ideas.len())
            }),
            "is_subject" if matches!(value, "yes" | "no") => {
                (w.diplomacy.subject(tag).is_some()
                    || w.diplomacy.tributary_overlord(tag).is_some())
                    == (value == "yes")
            }
            "is_neighbor_of" if value.eq_ignore_ascii_case("FROM") => {
                w.owned_land_provinces(tag).any(|p| {
                    w.land_neighbors(p).is_some_and(|n| {
                        n.keys().any(|p| w.provinces[p].owner.as_deref() == Some(t))
                    })
                })
            }
            "total_development" => {
                dev(tag)
                    >= if value.eq_ignore_ascii_case("FROM") {
                        dev(t)
                    } else {
                        value.parse().map_err(|_| Error::Script)?
                    }
            }
            "tech_difference" => {
                tech(tag)? - tech(a)? >= value.parse::<i64>().map_err(|_| Error::Script)?
            }
            "religion" if value.eq_ignore_ascii_case("FROM") => {
                country.religion.as_ref().ok_or(Error::Script)?
                    == w.countries[t].religion.as_ref().ok_or(Error::Script)?
            }
            "war_with" if value.eq_ignore_ascii_case("FROM") => w.at_war(tag, t),
            "capital_scope" if c.field("trade_range")?.eq_ignore_ascii_case("ROOT") => country
                .capital
                .and_then(|p| w.colonial_distance(a, p, &w.colonial_seas(a)))
                .is_some_and(|d| d <= w.merchant_range(a)),
            "has_spy_network_in" if tag == a && c.field("who")?.eq_ignore_ascii_case("FROM") => {
                i64::from(w.spy_network(self.key).balance_milli) >= c.milli()?
            }
            "has_casus_belli" if c.field("target")?.eq_ignore_ascii_case("FROM") => w
                .covert_casus_belli(tag, t, self.date)
                .contains(&c.field("type")?),
            "has_opinion_modifier" if c.field("who")?.eq_ignore_ascii_case("ROOT") => {
                let id = c.field("modifier")?;
                w.espionage.operations.values().any(|o| {
                    o.actor == *a
                        && o.target == tag
                        && o.expires_on > self.date
                        && matches!(&o.effect,E::Visit(name) if name==id)
                })
            }
            _ => return Err(Error::Script),
        })
    }

    fn effects(
        &self,
        w: &mut World,
        tag: &str,
        block: &[Clause],
        expected: &mut ExpectedCovert,
        sink: &mut EventSink,
    ) -> Result<(), Error> {
        let mut chain = None;
        for c in block {
            let name = c.key.as_str();
            if matches!(name, "if" | "else_if" | "else") {
                let previous = if name == "if" {
                    false
                } else {
                    chain.ok_or(Error::Script)?
                };
                let take = !previous && (name == "else" || self.check(w, tag, c.limit()?)?);
                if take {
                    self.effects(
                        w,
                        tag,
                        &c.children[usize::from(name != "else")..],
                        expected,
                        sink,
                    )?;
                }
                chain = (name != "else").then_some(previous || take);
                continue;
            }
            chain = None;
            match name {
                "FROM" => self.effects(w, self.target, &c.children, expected, sink)?,
                "set_country_flag" => w
                    .script_change(
                        &ScopeContext::country(tag),
                        &EffectStmt::SetCountryFlag(c.scalar()?.replace("@ROOT", &self.key.actor)),
                        self.date,
                        Some(sink),
                    )
                    .map_err(|_| Error::Script)?,
                "add_spy_network_in"
                    if tag == self.key.actor && c.field("who")?.eq_ignore_ascii_case("FROM") =>
                {
                    let cost = c
                        .milli()?
                        .checked_neg()
                        .and_then(|v| u32::try_from(v).ok())
                        .ok_or(Error::Script)?;
                    w.spend_spy_network(self.key, cost)?;
                    expected.quote.network_milli += cost;
                }
                "add_casus_belli"
                    if tag == self.key.actor && c.field("target")?.eq_ignore_ascii_case("FROM") =>
                {
                    if expected.effect.is_some() || w.at_war(tag, self.target) {
                        return Err(Error::Unavailable);
                    }
                    let months = c.field("months")?.parse().map_err(|_| Error::Script)?;
                    expected.quote.expires_on = Some(
                        self.date
                            .checked_add_months(months)
                            .ok_or(Error::Calendar)?,
                    );
                    expected.effect = Some(E::CasusBelli(c.field("type")?.into()));
                }
                "reverse_add_opinion"
                    if tag == self.key.actor
                        && c.field("who")?.eq_ignore_ascii_case("FROM")
                        && c.field("modifier")? == "royal_ambassador_visit" =>
                {
                    w.diplomacy.add_opinion_modifier(
                        self.target,
                        tag,
                        OpinionModifier {
                            kind: OpinionModifierKind::ImprovedRelations,
                            value_milli: 50_000,
                            yearly_decay_milli: 0,
                            max_abs_milli: 50_000,
                        },
                    );
                    w.change_log
                        .country(crate::DirtyDomains::DIPLOMACY, self.target);
                    expected.effect = Some(E::Visit(c.field("modifier")?.into()));
                    expected.quote.expires_on =
                        Some(self.date.checked_add_months(60).ok_or(Error::Calendar)?);
                }
                "add_government_power" if tag == self.key.actor => {
                    let mechanic = c.field("mechanic_type")?;
                    let power = c.field("power_type")?;
                    let n = c.milli()?;
                    if w.has_government_mechanic_at(tag, mechanic, self.date, None) == Some(false) {
                        continue;
                    }
                    if n < 0 && !expected.resources.is_empty() {
                        return Err(Error::Unavailable);
                    }
                    let balance = w
                        .power_balance(tag, mechanic, power, self.date, None)
                        .map_err(|_| Error::Unavailable)?;
                    expected
                        .resources
                        .push((mechanic.into(), power.into(), balance.value_milli));
                    let change = if n < 0 {
                        PowerChange::SpendMilli(n.checked_neg().ok_or(Error::Script)?)
                    } else {
                        PowerChange::AddMilli(n)
                    };
                    w.change_government_power(
                        tag,
                        mechanic,
                        power,
                        change,
                        self.date,
                        None,
                        Some(sink),
                    )
                    .map_err(|_| Error::Script)?;
                }
                _ => return Err(Error::Script),
            }
        }
        Ok(())
    }
}

impl World {
    pub fn with_covert_scripts(mut self, scripts: BTreeMap<String, CovertScript>) -> Self {
        self.espionage.scripts = scripts.into();
        self
    }

    pub(super) fn covert_ai_script(
        &self,
        id: &str,
        key: &NetworkKey,
        target: &str,
        date: GameDate,
    ) -> bool {
        self.espionage.scripts.get(id).is_some_and(|script| {
            !script.ai.is_empty()
                && Scope { key, target, date }.check(self, &key.actor, &script.ai) == Ok(true)
        })
    }

    pub(crate) fn covert_script_visible(
        &self,
        id: &str,
        key: &NetworkKey,
        target: &str,
        date: GameDate,
    ) -> bool {
        self.espionage.scripts.get(id).is_some_and(|script| {
            Scope { key, target, date }.check(self, &key.actor, &script.visible) == Ok(true)
        })
    }

    pub(super) fn apply_covert_script(
        &mut self,
        id: &str,
        key: &NetworkKey,
        target: &str,
        expected: &mut ExpectedCovert,
        sink: &mut EventSink,
    ) -> Result<(), Error> {
        let scripts = self.espionage.scripts.clone();
        let script = scripts.get(id).ok_or(Error::Unavailable)?;
        let scope = Scope {
            key,
            target,
            date: expected.date,
        };
        let actor = &key.actor;
        if !scope.check(self, actor, &script.visible)?
            || !scope.check(self, actor, &script.allowed)?
        {
            return Err(Error::Unavailable);
        }
        scope.effects(self, actor, &script.accept, expected, sink)?;
        match id {
            "steal_modern_ideas" if !expected.resources.is_empty() && expected.effect.is_none() => {
                Ok(())
            }
            "send_royal_ambassador"
                if expected.resources.len() == 1
                    && matches!(expected.effect, Some(E::Visit(_))) =>
            {
                Ok(())
            }
            _ if matches!(expected.effect, Some(E::CasusBelli(_))) => Ok(()),
            _ => Err(Error::Script),
        }
    }
}
