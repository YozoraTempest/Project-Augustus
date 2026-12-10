// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use crate::{
    CountryFinances, EconomyError, GameDate, Loan, MIN_STABILITY, ModifierAccumulator,
    ModifierEntry, ModifierKey, ModifierScope, ModifierSource, ModifierValue, Money,
};

use crate::events::{EventKind, EventSink, emit};

use super::World;

struct CreditTerms {
    principal: Money,
    interest_permille: u32,
    max_loans: u32,
    months: u32,
}

impl CreditTerms {
    fn issue(&self, finances: &mut CountryFinances, date: GameDate) -> Result<u32, EconomyError> {
        if finances.bankrupt_until().is_some_and(|until| date < until) {
            return Err(EconomyError::AlreadyBankrupt);
        }
        if finances.loans.len() >= self.max_loans as usize {
            return Err(EconomyError::LoanLimitReached {
                max_loans: self.max_loans,
            });
        }
        let due_on = date
            .checked_add_months(self.months)
            .ok_or(EconomyError::DateOutOfRange)?;
        let id = finances.next_loan_id;
        finances.next_loan_id = id.checked_add(1).ok_or(EconomyError::LoanLimitReached {
            max_loans: self.max_loans,
        })?;
        finances.loans.push(Loan {
            id,
            principal: self.principal,
            annual_interest_permille: self.interest_permille,
            issued_on: date,
            due_on,
        });
        finances.refund(self.principal);
        Ok(id)
    }

    fn cover_deficit(
        &self,
        finances: &mut CountryFinances,
        date: GameDate,
    ) -> Result<bool, EconomyError> {
        while finances.treasury() < Money::ZERO {
            match self.issue(finances, date) {
                Ok(_) => (),
                Err(EconomyError::LoanLimitReached { .. } | EconomyError::AlreadyBankrupt) => {
                    return Ok(false);
                }
                Err(error) => return Err(error),
            }
        }
        Ok(true)
    }

    fn service_due_loans(
        &self,
        finances: &mut CountryFinances,
        date: GameDate,
        mut on_repaid: impl FnMut(u32),
    ) {
        let mut cash = finances.treasury();
        finances.loans.retain_mut(|loan| {
            if loan.due_on > date {
                return true;
            }
            if cash < loan.principal
                && let Some(next_due) = date.checked_add_months(self.months)
            {
                loan.due_on = next_due;
                return true;
            }
            cash -= loan.principal;
            on_repaid(loan.id);
            false
        });
        finances.spend(finances.treasury() - cash);
    }
}

impl World {
    pub fn country_loan_size(&self, tag: &str) -> Option<Money> {
        self.country(tag)?;
        let development: u64 = self
            .owned_land
            .get(tag)
            .into_iter()
            .flatten()
            .map(|id| &self.provinces[id])
            .filter_map(|province| province.development.total())
            .sum();
        Some(
            (Money::from(development) * self.economy_rules.loan_size_per_dev)
                .max(self.economy_rules.min_loan_size),
        )
    }

    pub fn country_loan_limit(&self, tag: &str) -> Option<u32> {
        self.country(tag)?;
        let budget = self.country_annual_budget(tag);
        Some(
            self.credit_terms(tag, budget.tax + budget.production)
                .max_loans,
        )
    }

    fn credit_terms(&self, tag: &str, annual_income: Money) -> CreditTerms {
        let principal = self.country_loan_size(tag).expect("country is registered");
        let interest_permille = self.economy_rules.base_interest_permille;
        let annual_interest = principal * Money::new(i64::from(interest_permille), 3);
        // Both amounts are annualized, so dividing each by twelve cancels out.
        let max_loans = if annual_interest.is_zero() {
            50
        } else if annual_income <= annual_interest * Money::from(5) {
            5
        } else if annual_income >= annual_interest * Money::from(50) {
            50
        } else {
            u32::try_from((annual_income / annual_interest).floor())
                .expect("loan limit is in range")
        };
        CreditTerms {
            principal,
            interest_permille,
            max_loans,
            months: self.economy_rules.loan_months,
        }
    }

    pub(super) fn country_annual_interest(&self, tag: &str) -> Money {
        self.countries[tag]
            .finances
            .loans()
            .iter()
            .map(Loan::annual_interest)
            .sum()
    }

    pub fn take_loan(&mut self, tag: &str, date: GameDate) -> Result<u32, EconomyError> {
        self.country(tag).ok_or(EconomyError::UnknownCountry)?;
        let budget = self.country_annual_budget(tag);
        let credit = self.credit_terms(tag, budget.tax + budget.production);
        credit.issue(&mut self.countries.get_mut(tag).unwrap().finances, date)
    }

    pub fn repay_loan(&mut self, tag: &str, loan_id: u32) -> Result<(), EconomyError> {
        let finances = &mut self
            .countries
            .get_mut(tag)
            .ok_or(EconomyError::UnknownCountry)?
            .finances;
        let index = finances
            .loans
            .iter()
            .position(|loan| loan.id == loan_id)
            .ok_or(EconomyError::UnknownLoan { loan_id })?;
        let required = finances.loans[index].principal;
        let available = finances.treasury();
        if available < required {
            return Err(EconomyError::InsufficientFunds {
                required,
                available,
            });
        }
        finances.spend(required);
        finances.loans.remove(index);
        Ok(())
    }

    pub fn declare_bankruptcy(&mut self, tag: &str, date: GameDate) -> Result<(), EconomyError> {
        self.declare_bankruptcy_observed(tag, date, None)
    }

    pub(crate) fn declare_bankruptcy_observed(
        &mut self,
        tag: &str,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), EconomyError> {
        let finances = &self
            .country(tag)
            .ok_or(EconomyError::UnknownCountry)?
            .finances;
        if finances.bankrupt_until().is_some_and(|until| date < until) {
            return Err(EconomyError::AlreadyBankrupt);
        }
        if finances.loans().is_empty() {
            return Err(EconomyError::NoLoansToBankrupt);
        }
        let until = self.bankruptcy_expiry(date)?;
        self.apply_bankruptcy(tag, date, until, false, sink);
        Ok(())
    }

    fn bankruptcy_expiry(&self, date: GameDate) -> Result<GameDate, EconomyError> {
        self.economy_rules
            .bankruptcy_years
            .checked_mul(12)
            .and_then(|months| date.checked_add_months(months))
            .ok_or(EconomyError::DateOutOfRange)
    }

    fn apply_bankruptcy(
        &mut self,
        tag: &str,
        date: GameDate,
        until: GameDate,
        forced: bool,
        mut sink: Option<&mut EventSink>,
    ) {
        let country = self.countries.get_mut(tag).unwrap();
        let from = country.stability;
        country.finances.clear_for_bankruptcy(until);
        country.stability = MIN_STABILITY;
        country.monarch_power.adm = 0;
        country.monarch_power.dip = 0;
        country.monarch_power.mil = 0;
        self.change_log
            .country(D::TREASURY | D::MONARCH_PWR | D::MODIFIERS, tag);
        for (&id, province) in &mut self.provinces {
            if province
                .construction
                .as_ref()
                .is_some_and(|project| project.country == tag)
            {
                province.construction = None;
                self.change_log
                    .province(D::CONSTRUCTION, id, province.owner.as_deref());
            }
            if province
                .coring
                .as_ref()
                .is_some_and(|project| project.country == tag)
            {
                province.coring = None;
                self.change_log
                    .province(D::PROVINCE_ECO, id, province.owner.as_deref());
            }
        }
        self.military.recruitments.retain(|&id, queue| {
            let before = queue.len();
            queue.retain(|order| order.country != tag);
            if queue.len() != before {
                self.change_log.province(D::MILITARY, id, Some(tag));
            }
            !queue.is_empty()
        });
        self.clamp_country_army_morale(tag);
        emit(sink.as_deref_mut(), date, || {
            EventKind::BankruptcyDeclared {
                country: tag.to_owned(),
                until,
                forced,
            }
        });
        if from != MIN_STABILITY {
            emit(sink, date, || EventKind::StabilityChanged {
                country: tag.to_owned(),
                from,
                to: MIN_STABILITY,
            });
        }
    }

    pub(crate) fn expire_bankruptcies(&mut self, date: GameDate) {
        let expired: Vec<_> = self
            .countries
            .iter()
            .filter(|(_, country)| {
                country
                    .finances
                    .bankrupt_until()
                    .is_some_and(|until| until <= date)
            })
            .map(|(tag, _)| tag.clone())
            .collect();
        for tag in expired {
            let country = self.countries.get_mut(&tag).unwrap();
            country.finances.bankrupt_until = None;
            self.change_log.country(D::TREASURY | D::MODIFIERS, &tag);
        }
    }

    fn resolve_deficit(
        &self,
        credit: &CreditTerms,
        finances: &mut CountryFinances,
        date: GameDate,
    ) -> Result<Option<GameDate>, EconomyError> {
        if credit.cover_deficit(finances, date)? {
            return Ok(None);
        }
        if finances.bankrupt_until().is_some_and(|until| date < until) {
            // During bankruptcy a further shortfall cannot create new loans or restart its duration.
            finances.refund(-finances.treasury());
            return Ok(None);
        }
        let until = self.bankruptcy_expiry(date)?;
        finances.clear_for_bankruptcy(until);
        Ok(Some(until))
    }

    pub(crate) fn settle_country_debt(
        &mut self,
        tag: &str,
        annual_income: Money,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        let current = &self.countries[tag].finances;
        if current.treasury() >= Money::ZERO
            && current.loans().iter().all(|loan| loan.due_on > date)
        {
            return;
        }
        let credit = self.credit_terms(tag, annual_income);
        let mut finances = current.clone();
        if let Some(sink) = sink.as_deref_mut() {
            credit.service_due_loans(&mut finances, date, |loan_id| {
                sink.push(
                    date,
                    EventKind::LoanRepaid {
                        country: tag.to_owned(),
                        loan_id,
                    },
                )
            });
        } else {
            credit.service_due_loans(&mut finances, date, |_| {});
        }
        let next_loan_id = finances.next_loan_id;
        let bankruptcy = self.resolve_deficit(&credit, &mut finances, date);
        record_auto_loans(
            sink.as_deref_mut(),
            date,
            tag,
            next_loan_id..finances.next_loan_id,
        );
        self.countries.get_mut(tag).unwrap().finances = finances;
        if let Ok(Some(until)) = bankruptcy {
            self.apply_bankruptcy(tag, date, until, true, sink);
        }
    }

    pub(super) fn forecast_settled_treasury(
        &self,
        tag: &str,
        next: GameDate,
        annual_income: Money,
        operating_balance: Money,
    ) -> Money {
        let current = &self.countries[tag].finances;
        let settled = current.treasury() + operating_balance;
        if settled >= Money::ZERO && current.loans().iter().all(|loan| loan.due_on > next) {
            return settled;
        }
        let mut finances = current.clone();
        if finances.bankrupt_until().is_some_and(|until| until <= next) {
            finances.bankrupt_until = None;
        }
        finances.refund(operating_balance);
        let credit = self.credit_terms(tag, annual_income);
        credit.service_due_loans(&mut finances, next, |_| {});
        let _ = self.resolve_deficit(&credit, &mut finances, next);
        finances.treasury()
    }

    pub(super) fn transfer_peace_ducats(
        &mut self,
        recipient: &str,
        payer: &str,
        amount: Money,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> Result<(), EconomyError> {
        let budget = self.country_annual_budget(payer);
        let credit = self.credit_terms(payer, budget.tax + budget.production);
        let mut finances = self.countries[payer].finances.clone();
        let next_loan_id = finances.next_loan_id;
        finances.spend(amount);
        let bankruptcy = self.resolve_deficit(&credit, &mut finances, date)?;
        record_auto_loans(
            sink.as_deref_mut(),
            date,
            payer,
            next_loan_id..finances.next_loan_id,
        );
        self.countries.get_mut(payer).unwrap().finances = finances;
        if let Some(until) = bankruptcy {
            self.apply_bankruptcy(payer, date, until, true, sink);
        }
        self.countries
            .get_mut(recipient)
            .unwrap()
            .finances
            .refund(amount);
        self.change_log.country(D::TREASURY, payer);
        self.change_log.country(D::TREASURY, recipient);
        Ok(())
    }

    pub(super) fn collect_economy_country_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        modifiers: &mut ModifierAccumulator,
    ) {
        match key {
            ModifierKey::InterestRate => modifiers.push(ModifierEntry {
                scope: ModifierScope::Global,
                source: ModifierSource::BaseRule,
                value: ModifierValue::Permille(i64::from(
                    self.economy_rules.base_interest_permille,
                )),
            }),
            ModifierKey::LandMoraleModifier
                if self.countries[tag].finances.bankruptcy().is_some() =>
            {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::Bankruptcy,
                    value: ModifierValue::Permille(
                        self.economy_rules.bankruptcy_morale_penalty_permille,
                    ),
                });
            }
            _ => {}
        }
    }
}

fn record_auto_loans(
    sink: Option<&mut EventSink>,
    date: GameDate,
    tag: &str,
    ids: std::ops::Range<u32>,
) {
    if let Some(sink) = sink {
        for loan_id in ids {
            sink.push(
                date,
                EventKind::LoanTaken {
                    country: tag.to_owned(),
                    loan_id,
                    auto: true,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, time::Duration};

    use crate::{
        CombatRules, Command, Country, Development, ManpowerRules, MilitaryRules, Province,
        ProvinceKind, SaveCodec, SaveEnvelope, SaveError, SavedGame, Simulation, WorldError,
    };

    use super::*;

    fn date() -> GameDate {
        GameDate::new(1444, 12, 1).unwrap()
    }

    fn world(tax: u32, production: u32, manpower: u32) -> World {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some("AAA".into());
        province.controller = Some("AAA".into());
        province.cores.insert("AAA".into());
        province.development = Development {
            tax: Some(tax),
            production: Some(production),
            manpower: Some(manpower),
        };
        World::new(
            [Country::new("AAA"), Country::new("BBB")],
            BTreeMap::from([(1, province)]),
            [1],
            [],
            MilitaryRules {
                infantry_cost: Money::from(10),
                cavalry_cost: Money::from(25),
                infantry_days: 30,
                cavalry_days: 30,
                infantry_speed: Money::ONE,
                cavalry_speed: Money::ONE,
                artillery_cost: Money::from(30),
                artillery_days: 120,
                artillery_speed: Money::ONE,
                recruitment_full_refund_progress: Money::ZERO,
                land_maintenance_factor: Money::ONE,
                monthly_reinforce: Money::ZERO,
                extra_land_reinforce_cost: Money::ZERO,
                supply_base: 6,
                base_land_forcelimit: Money::ONE,
                development_land_forcelimit: Money::ZERO,
                land_forcelimit_extra_cost_factor: Money::ZERO,
                goods_land_forcelimit: BTreeMap::new(),
                tax_recruitment_time: Money::ZERO,
                starting_army_size: Money::ZERO,
                starting_army_size_at_war: Money::ZERO,
                manpower: ManpowerRules {
                    base_capacity: 1_000,
                    per_development: 1_000,
                    recovery_months: 10,
                    minimum_monthly: 1,
                    infantry_cost: 1_000,
                    cavalry_cost: 1_000,
                },
                combat: CombatRules::baseline(),
            },
            [],
        )
        .unwrap()
    }

    fn finances(world: &World) -> &CountryFinances {
        &world.country("AAA").unwrap().finances
    }
    fn finances_mut(world: &mut World) -> &mut CountryFinances {
        &mut world.countries.get_mut("AAA").unwrap().finances
    }

    fn settle(world: &mut World, on: GameDate) {
        world.expire_bankruptcies(on);
        for (tag, budget) in world.settle_monthly_finances(on) {
            world.settle_country_debt(&tag, budget.tax + budget.production, on, None);
        }
    }

    #[test]
    fn loan_principal_uses_owned_development_and_has_a_minimum() {
        let world = world(10, 7, 8);
        assert_eq!(world.country_loan_size("AAA"), Some(Money::new(125, 1)));
        assert_eq!(world.country_loan_size("BBB"), Some(Money::from(10)));
        assert_eq!(world.country_loan_size("XXX"), None);
    }

    #[test]
    fn dynamic_loan_limit_uses_production_and_stays_within_bounds() {
        let productive = world(12, 8, 0);
        assert_eq!(productive.country_loan_limit("AAA"), Some(38));
        assert_eq!(productive.country_loan_limit("BBB"), Some(5));
        assert_eq!(world(10, 0, 100).country_loan_limit("AAA"), Some(5));
        assert_eq!(world(55, 0, 0).country_loan_limit("AAA"), Some(50));
    }

    #[test]
    fn taking_and_repaying_a_loan_updates_cash_and_keeps_ids_monotonic() {
        let mut world = world(0, 0, 0);
        world
            .execute(
                Command::TakeLoan {
                    country: "AAA".into(),
                },
                date(),
            )
            .unwrap();
        assert_eq!(finances(&world).treasury(), Money::from(10));
        assert_eq!(
            finances(&world).loans(),
            &[Loan {
                id: 1,
                principal: Money::from(10),
                annual_interest_permille: 40,
                issued_on: date(),
                due_on: date().checked_add_months(60).unwrap()
            }]
        );
        world
            .execute(
                Command::RepayLoan {
                    country: "AAA".into(),
                    loan_id: 1,
                },
                date(),
            )
            .unwrap();
        assert_eq!(finances(&world).treasury(), Money::ZERO);
        assert_eq!(world.take_loan("AAA", date()), Ok(2));
    }

    #[test]
    fn failed_repayment_preserves_loan_and_cash() {
        let mut world = world(0, 0, 0);
        let id = world.take_loan("AAA", date()).unwrap();
        finances_mut(&mut world).spend(Money::ONE);
        assert_eq!(
            world.repay_loan("AAA", id + 1),
            Err(EconomyError::UnknownLoan { loan_id: id + 1 })
        );
        assert_eq!(
            world.repay_loan("AAA", id),
            Err(EconomyError::InsufficientFunds {
                required: Money::from(10),
                available: Money::from(9)
            })
        );
        assert_eq!(finances(&world).loans().len(), 1);
        assert_eq!(finances(&world).treasury(), Money::from(9));
    }

    #[test]
    fn manual_borrowing_enforces_the_limit_without_changing_cash() {
        let mut world = world(0, 0, 0);
        for _ in 0..5 {
            world.take_loan("AAA", date()).unwrap();
        }
        assert_eq!(
            world.take_loan("AAA", date()),
            Err(EconomyError::LoanLimitReached { max_loans: 5 })
        );
        assert_eq!(finances(&world).treasury(), Money::from(50));
    }

    #[test]
    fn auto_borrowing_covers_the_monthly_deficit_in_whole_loans() {
        let mut world = world(0, 0, 0);
        finances_mut(&mut world).spend(Money::from(11));
        let mut simulation = Simulation::new(GameDate::new(1444, 11, 30).unwrap());
        simulation.set_paused(false);
        simulation.advance(&mut world, Duration::from_secs(1));
        assert_eq!(finances(&world).treasury(), Money::from(9));
        assert_eq!(finances(&world).loans().len(), 2);
        assert_eq!(
            finances(&world).last_settlement().unwrap().loan_interest,
            Money::ZERO
        );
    }

    #[test]
    fn a_year_of_interest_settles_exactly() {
        let mut world = world(0, 0, 0);
        world.take_loan("AAA", date()).unwrap();
        for month in 1..=12 {
            settle(&mut world, date().checked_add_months(month).unwrap());
        }
        assert_eq!(finances(&world).treasury(), Money::new(96, 1));
        assert_eq!(finances(&world).loans().len(), 1);
    }

    #[test]
    fn cash_pays_a_due_loan_after_the_monthly_interest_charge() {
        let mut world = world(0, 0, 0);
        world.take_loan("AAA", date()).unwrap();
        finances_mut(&mut world).refund(Money::ONE);
        let due = date().checked_add_months(60).unwrap();
        settle(&mut world, due);
        assert!(finances(&world).loans().is_empty());
        assert_eq!(finances(&world).treasury(), Money::new(967, 3));
    }

    #[test]
    fn an_unaffordable_due_loan_rolls_over_without_new_principal() {
        let mut world = world(0, 0, 0);
        let id = world.take_loan("AAA", date()).unwrap();
        let due = date().checked_add_months(60).unwrap();
        settle(&mut world, due);
        let [loan] = finances(&world).loans() else {
            panic!("expected one rolled loan")
        };
        assert_eq!(loan.id, id);
        assert_eq!(loan.issued_on, date());
        assert_eq!(loan.due_on, due.checked_add_months(60).unwrap());
        assert_eq!(finances(&world).treasury(), Money::new(9967, 3));
    }

    #[test]
    fn exhausting_credit_triggers_bankruptcy_and_expires_after_five_years() {
        let mut world = world(0, 0, 0);
        world.countries.get_mut("AAA").unwrap().monarch_power.adm = 120;
        let pre_bankruptcy_morale = world.country_morale_milli("AAA");
        finances_mut(&mut world).spend(Money::from(51));
        settle(&mut world, date());
        let end = date().checked_add_months(60).unwrap();
        assert_eq!(finances(&world).bankrupt_until(), Some(end));
        assert_eq!(finances(&world).treasury(), Money::ZERO);
        assert!(finances(&world).loans().is_empty());
        assert_eq!(world.country("AAA").unwrap().stability, MIN_STABILITY);
        assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 0);
        assert_eq!(world.country_morale_milli("AAA"), pre_bankruptcy_morale / 2);
        let breakdown = world
            .country_modifier_breakdown("AAA", ModifierKey::LandMoraleModifier)
            .unwrap();
        assert_eq!(breakdown.entries[0].source, ModifierSource::Bankruptcy);
        world.expire_bankruptcies(end.add_days(-1));
        assert_eq!(finances(&world).bankrupt_until(), Some(end));
        world.expire_bankruptcies(end);
        assert_eq!(finances(&world).bankruptcy(), None);
        assert_eq!(world.country_morale_milli("AAA"), pre_bankruptcy_morale);
        assert!(world.take_loan("AAA", end).is_ok());
    }

    #[test]
    fn manual_bankruptcy_requires_loans_and_cannot_be_repeated() {
        let mut world = world(0, 0, 0);
        assert_eq!(
            world.declare_bankruptcy("AAA", date()),
            Err(EconomyError::NoLoansToBankrupt)
        );
        world.take_loan("AAA", date()).unwrap();
        world
            .execute(
                Command::DeclareBankruptcy {
                    country: "AAA".into(),
                },
                date(),
            )
            .unwrap();
        assert_eq!(
            world.declare_bankruptcy("AAA", date()),
            Err(EconomyError::AlreadyBankrupt)
        );
        assert_eq!(
            world.take_loan("AAA", date()),
            Err(EconomyError::AlreadyBankrupt)
        );
    }

    #[test]
    fn loan_save_validates_ratio_ids_and_loan_terms() {
        let mut world = world(0, 0, 0);
        world.take_loan("AAA", date()).unwrap();
        let game = SavedGame::capture(&world, &Simulation::new(date()), "AAA");
        let original = serde_json::to_value(&game).unwrap();
        for (field, value) in [
            ("army_maintenance_permille", serde_json::json!(1001)),
            ("next_loan_id", serde_json::json!(1)),
            (
                "loans",
                serde_json::json!([finances(&world).loans()[0], finances(&world).loans()[0]]),
            ),
        ] {
            let mut bad = original.clone();
            bad["countries"][0]["finances"][field] = value;
            let decoded: SavedGame = serde_json::from_value(bad).unwrap();
            assert!(matches!(
                decoded.restore(&world),
                Err(SaveError::InvalidWorld(WorldError::InvalidFinances(_)))
            ));
        }
        for (field, value) in [
            ("annual_interest_permille", serde_json::json!(1001)),
            ("due_on", serde_json::json!(date())),
        ] {
            let mut bad = original.clone();
            bad["countries"][0]["finances"]["loans"][0][field] = value;
            let decoded: SavedGame = serde_json::from_value(bad).unwrap();
            assert!(matches!(
                decoded.restore(&world),
                Err(SaveError::InvalidWorld(WorldError::InvalidFinances(_)))
            ));
        }
    }

    #[test]
    fn old_finances_default_to_full_maintenance_without_debt() {
        let mut value = serde_json::to_value(CountryFinances::default()).unwrap();
        for name in [
            "army_maintenance_permille",
            "loans",
            "next_loan_id",
            "bankrupt_until",
            "interest_remainder",
            "fort_remainder",
            "production_remainder",
        ] {
            value.as_object_mut().unwrap().remove(name);
        }
        let finance: CountryFinances = serde_json::from_value(value).unwrap();
        assert_eq!(finance.army_maintenance_permille(), 1_000);
        assert!(finance.loans().is_empty());
        assert_eq!(finance.next_loan_id, 1);
        assert_eq!(finance.bankrupt_until(), None);
    }

    #[test]
    fn economy_state_round_trips_through_save_codec_v1() {
        let mut world = world(12, 7, 10);
        world.take_loan("AAA", date()).unwrap();
        world.take_loan("BBB", date()).unwrap();
        world.declare_bankruptcy("BBB", date()).unwrap();
        world.set_army_maintenance("AAA", 375).unwrap();
        let on = date().checked_add_months(1).unwrap();
        settle(&mut world, on);
        let save = SaveEnvelope {
            debug_tainted: false,
            schema_version: crate::SAVE_SCHEMA_VERSION,
            module_id: "test".into(),
            content_root: ".".into(),
            opening_date: date(),
            game: SavedGame::capture(&world, &Simulation::new(on), "AAA"),
        };
        let mut restored = SaveCodec::decode_json(&SaveCodec::encode_json(&save).unwrap())
            .unwrap()
            .game
            .restore(&world)
            .unwrap()
            .world;
        assert_eq!(finances(&restored).army_maintenance_permille(), 375);
        assert_eq!(finances(&restored).loans(), finances(&world).loans());
        assert_eq!(
            restored.country("BBB").unwrap().finances.bankrupt_until(),
            world.country("BBB").unwrap().finances.bankrupt_until()
        );
        let next = on.checked_add_months(1).unwrap();
        settle(&mut world, next);
        settle(&mut restored, next);
        assert_eq!(finances(&restored).treasury(), finances(&world).treasury());
        assert_eq!(
            finances(&restored).last_settlement(),
            finances(&world).last_settlement()
        );
    }

    #[test]
    fn bankruptcy_cancels_unfinished_construction_coring_and_recruitment() {
        let mut world = world(0, 0, 2);
        world.take_loan("AAA", date()).unwrap();
        let country = "AAA".to_owned();
        let future = date().checked_add_months(1).unwrap();
        let province = world.provinces.get_mut(&1).unwrap();
        province.construction = Some(crate::Construction {
            building: "workshop".into(),
            country: country.clone(),
            paid_cost: Money::from(100),
            started_on: date(),
            completes_on: future,
        });
        province.cores.clear();
        world.countries.get_mut("AAA").unwrap().monarch_power.adm = 100;
        world.start_coring("AAA", 1, date()).unwrap();
        world
            .start_recruitment("AAA", 1, crate::UnitKind::Infantry, date())
            .unwrap();
        let pool = &mut world.countries.get_mut("AAA").unwrap().monarch_power;
        pool.dip = 15;
        pool.mil = 36;
        world.declare_bankruptcy("AAA", date()).unwrap();
        assert!(world.province(1).unwrap().construction.is_none());
        assert!(world.province(1).unwrap().coring.is_none());
        assert!(world.military.recruitments.is_empty());
        let pool = &world.country("AAA").unwrap().monarch_power;
        assert_eq!((pool.adm, pool.dip, pool.mil), (0, 0, 0));
    }
}
