// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use crate::{
    CountryFinances, EconomyError, GameDate, Loan, MIN_STABILITY, ModifierAccumulator,
    ModifierEntry, ModifierKey, ModifierScope, ModifierSource, ModifierValue, Money,
};

use crate::events::{EventKind, EventSink, emit};

use super::World;

struct CreditTerms {
    inflation: Money,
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
        finances.inflation += self.inflation;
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
        let interest_permille = self
            .country_modifier_breakdown(tag, ModifierKey::InterestRate)
            .expect("registered country")
            .permille_total
            .clamp(0, 1000) as u32;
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
            inflation: self.economy_rules.inflation_per_loan,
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
        let id = credit.issue(&mut self.countries.get_mut(tag).unwrap().finances, date)?;
        self.change_log.country(D::TREASURY | D::MODIFIERS, tag);
        Ok(id)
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
        self.terminate_companies(tag, date);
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
        if current.inflation != finances.inflation {
            self.change_log.country(D::MODIFIERS, tag);
        }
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
        if self.countries[payer].finances.inflation != finances.inflation {
            self.change_log.country(D::MODIFIERS, payer);
        }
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
