// SPDX-License-Identifier: GPL-3.0-only

use super::compiler::{Compiler, Field, UnknownContext, scope};
use super::event_modifiers::parse_modifier_key;
use augustus_core::script::{
    CompareOp, FervorSelector, GeoKind, Metric, ProvinceUnit, ScopeRef, TriggerExpr as T,
    WarCountry, WarFilter,
};
use augustus_core::{FaithResourceKind, Money, ShipKind, UnitKind};
use jomini::text::Operator;

fn metric(f: &Field) -> Option<(Metric, i64)> {
    use Metric::*;
    use augustus_core::court::Role;
    let key = f.key.to_ascii_lowercase();
    for (prefix, role) in [
        ("heir_", Role::Heir),
        ("consort_", Role::Consort),
        ("ruler_", Role::Ruler),
    ] {
        if let Some(suffix) = key.strip_prefix(prefix) {
            let idx = match suffix {
                "adm" => 0,
                "dip" => 1,
                "mil" => 2,
                "age" => 3,
                "claim" => 4,
                _ => continue,
            };
            return Some((CourtMetric(role, idx), 1));
        }
    }

    Some(match f.key.as_str() {
        "crown_land_share" => (CrownLandShare, 1000),
        "current_institution" => (CurrentInstitution, 1),
        "is_year" => (Year, 1),
        "is_month" => (Month, 1),
        "treasury" => (Treasury, 1000),
        "years_of_income" => (YearsOfIncome, 1000),
        "monthly_income" => (MonthlyIncome, 1000),
        "manpower" => (Manpower, 1000),
        "manpower_percentage" => (ManpowerPercentage, 1000),
        "war_exhaustion" => (WarExhaustion, 1000),
        "overextension_percentage" => (OverextensionPercentage, 1000),
        "religious_unity" => (ReligiousUnity, 1000),
        "local_autonomy" => (LocalAutonomy, 1000),
        "num_of_rebel_armies" => (NumOfRebelArmies, 1),
        "num_of_rebel_controlled_provinces" => (NumOfRebelControlledProvinces, 1),
        "nationalism" => (Nationalism, 1000),
        "unrest" => (Unrest, 1000),
        "num_of_allies" => (NumOfAllies, 1),
        "num_of_royal_marriages" => (NumOfRoyalMarriages, 1),
        "num_of_free_diplomatic_relations" => (NumOfFreeDiplomaticRelations, 1),
        "num_of_subjects" => (NumOfSubjects, 1),
        "num_of_non_tributary_subjects" => (NumOfNonTributarySubjects, 1),
        "war_score" => (WarScore, 1000),
        "num_of_loans" => (NumOfLoans, 1),
        "current_size_of_parliament" => (CurrentSizeOfParliament, 1),
        "monthly_adm" => (MonthlyAdm, 1),
        "monthly_dip" => (MonthlyDip, 1),
        "monthly_mil" => (MonthlyMil, 1),
        "tariff_value" => (TariffValue, 1000),
        "liberty_desire" => (LibertyDesire, 1),
        "num_of_missionaries" => (NumOfMissionaries, 1),
        "num_of_ports" => (NumOfPorts, 1),
        "num_of_colonists" => (NumOfColonists, 1),
        "num_of_generals" => (NumOfGenerals, 1),
        "army_size_percentage" => (ArmySizePercentage, 1000),
        "navy_size_percentage" => (NavySizePercentage, 1000),
        "trade_share" => (TradeShare(scope(f.text("country")?)?), 10),
        "army_size" => (ArmySize, 1),
        "navy_size" => (NavySize, 1),
        "stability" => (Stability, 1),
        "prestige" => (Prestige, 1000),
        "inflation" => (Inflation, 1000),
        "republican_tradition" => (RepublicanTradition, 1000),
        "devotion" => (Devotion, 1000),
        "legitimacy" => (Legitimacy, 1000),
        "empire_of_china_num_reforms_passed" => (CelestialReformCount, 1),
        "imperial_mandate" => (ImperialMandate, 1000),
        "meritocracy" => (Meritocracy, 1000),
        "adm_power" => (AdmPower, 1),
        "dip_power" => (DipPower, 1),
        "mil_power" => (MilPower, 1),
        "adm" | "ADM" => (Adm, 1),
        "dip" | "DIP" => (Dip, 1),
        "mil" | "MIL" => (Mil, 1),
        "adm_tech" => (AdmTech, 1),
        "dip_tech" => (DipTech, 1),
        "mil_tech" => (MilTech, 1),
        "num_of_cities" => (NumOfCities, 1),
        "total_development" => (TotalDevelopment, 1),
        "base_tax" => (BaseTax, 1),
        "base_production" => (BaseProduction, 1),
        "base_manpower" => (BaseManpower, 1),
        "development" | "development_discounting_tribal" => (Development, 1),
        "hre_size" => (HreSize, 1),
        "imperial_influence" => (ImperialInfluence, 1000),
        "num_of_free_cities" => (NumOfFreeCities, 1),
        "num_of_electors" => (NumOfElectors, 1),
        "papal_influence" => (PapalInfluence, 1000),
        "invested_papal_influence" => (InvestedPapalInfluence, 1),
        "reform_desire" => (ReformDesire, 100000),
        "curia_treasury" => (CuriaTreasury, 1000),
        "mercantilism" => (Mercantilism, 1000),
        "num_of_cardinals" => (NumOfCardinals, 1),
        "absolutism" => (Absolutism, 1000),
        "max_absolutism" => (MaxAbsolutism, 1),
        "splendor" => (Splendor, 1),
        "num_of_continents" => (NumOfContinents, 1),
        "num_accepted_cultures" => (NumAcceptedCultures, 1),
        "vassal" => (NumOfVassals, 1),
        "land_forcelimit" => (LandForcelimit, 1),
        "num_of_age_rewards" => (NumOfAgeRewards, 1),
        "has_opinion" => (Opinion(scope(f.text("who")?)?), 1000),
        "government_reform_progress" => (GovernmentReformProgress, 1000),
        "revolution_spread" => (RevolutionSpread, 100000),
        "power_projection" => (PowerProjection, 1),
        "great_power_rank" => (GreatPowerRank, 1),
        "num_of_great_powers" => (NumOfGreatPowers, 1),
        "government_rank" => (GovernmentRank, 1),
        "reform_level" => (ReformLevel, 1),
        _ => return None,
    })
}

fn scalar_id(f: &Field) -> Option<&str> {
    if !f.fields.is_empty() {
        return None;
    }
    f.value.as_deref().filter(|id| !id.is_empty())
}

/// 从字段读取非空标识符字面量；块、占位符、动态作用域引用与布尔词返回 None。
fn literal_id(f: &Field) -> Option<&str> {
    if !f.fields.is_empty() {
        return None;
    }
    let raw = f.value.as_deref()?;
    if raw.is_empty() || raw.trim() != raw {
        return None;
    }
    if raw
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '$' | '{' | '}' | '"' | ':' | '/' | '.'))
    {
        return None;
    }
    let mut chars = raw.chars();
    let first = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_')
        || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    if matches!(
        raw,
        "yes"
            | "no"
            | "true"
            | "false"
            | "ROOT"
            | "root"
            | "FROM"
            | "from"
            | "PREV"
            | "prev"
            | "EMPEROR"
            | "emperor"
            | "owner"
            | "controller"
            | "capital_scope"
            | "overlord"
            | "colonial_parent"
            | "sea_zone"
            | "home_trade_node"
    ) {
        return None;
    }
    let bytes = raw.as_bytes();
    if bytes.len() == 3
        && bytes
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        return None;
    }
    Some(raw)
}

fn strict_whole(f: &Field) -> Option<i64> {
    if !f.fields.is_empty() {
        return None;
    }
    let value = f.value.as_deref()?.parse::<Money>().ok()?;
    if value < Money::ZERO || value != value.trunc() {
        return None;
    }
    i64::try_from(value.trunc()).ok()
}

fn faith_metric(k: &str) -> Option<FaithResourceKind> {
    Some(match k {
        "piety" => FaithResourceKind::Piety,
        "karma" => FaithResourceKind::Karma,
        "harmony" => FaithResourceKind::Harmony,
        "fervor" => FaithResourceKind::Fervor,
        "church_power" => FaithResourceKind::ChurchPower,
        _ => return None,
    })
}

/// 严格解析资源阈值：标量、不变量化到百万分之一、不丢失精度、不溢出。
fn strict_scalar_micro(f: &Field) -> Option<i64> {
    if !f.fields.is_empty() {
        return None;
    }
    let raw = f.value.as_deref()?.trim();
    if raw.is_empty()
        || raw
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '$' | '{' | '}' | '"'))
    {
        return None;
    }
    let value = raw.parse::<Money>().ok()?;
    let scaled = value.checked_mul(Money::from(1_000_000))?;
    if scaled != scaled.trunc() {
        return None;
    }
    i64::try_from(scaled).ok()
}

pub(super) fn strict_scalar_milli(f: &Field) -> Option<i64> {
    if !f.fields.is_empty() {
        return None;
    }
    let value = f.value.as_deref()?.trim().parse::<Money>().ok()?;
    let scaled = value.checked_mul(Money::from(1000))?;
    if scaled != scaled.trunc() {
        return None;
    }
    i64::try_from(scaled).ok()
}

/// 严格解析政府机制目标对象：仅允许指定标量键，逐个检查等号、重复与嵌套。
pub(super) fn strict_power_object(
    f: &Field,
    with_value: bool,
    allow_gain_modifier: bool,
) -> Option<(String, String, Option<i64>, bool)> {
    let expected = if with_value { 3 } else { 2 };
    if f.value.is_some()
        || f.non_object
        || !(expected..=expected + usize::from(allow_gain_modifier)).contains(&f.fields.len())
    {
        return None;
    }
    let mut mechanic_type = None;
    let mut power_type = None;
    let mut value = None;
    let mut scaled = None;
    for child in &f.fields {
        if child.op != Operator::Equal || !child.fields.is_empty() {
            return None;
        }
        let scalar = child.value.as_deref().filter(|text| !text.is_empty());
        match child.key.as_str() {
            "mechanic_type" if mechanic_type.is_none() => mechanic_type = scalar.map(str::to_owned),
            "power_type" if power_type.is_none() => power_type = scalar.map(str::to_owned),
            "value" if with_value && value.is_none() => {
                value = Some(strict_scalar_milli(child)?);
            }
            "scaled_with_gain_modifier" if allow_gain_modifier && scaled.is_none() => {
                scaled = Some(match scalar? {
                    "yes" => true,
                    "no" => false,
                    _ => return None,
                });
            }
            _ => return None,
        }
    }
    if with_value && value.is_none() {
        return None;
    }
    Some((mechanic_type?, power_type?, value, scaled.unwrap_or(true)))
}

fn unlocked_reform(f: &Field) -> Option<String> {
    if f.value.is_some() || f.fields.len() != 1 {
        return None;
    }
    let child = &f.fields[0];
    (child.key == "government_reform")
        .then(|| scalar_id(child))
        .flatten()
        .map(str::to_owned)
}

fn compare(f: &Field, m: Metric, scale: i64) -> Option<T> {
    let op = comparison(f.op)?;
    if let Some(value) = f.number(scale) {
        return Some(T::Compare(m, op, value));
    }
    if matches!(
        m,
        Metric::ArmySize
            | Metric::NavySize
            | Metric::TotalDevelopment
            | Metric::AdmTech
            | Metric::DipTech
            | Metric::MilTech
    ) {
        return Some(T::CompareCountry(m, op, country_scope(scalar_id(f)?)?));
    }
    None
}

pub(super) fn country_scope(value: &str) -> Option<ScopeRef> {
    let reference = scope(value)?;
    (!matches!(
        reference,
        ScopeRef::ProvinceId(_) | ScopeRef::Capital | ScopeRef::SeaZone | ScopeRef::HomeTradeNode
    ))
    .then_some(reference)
}

fn war_filter(f: &Field) -> Option<T> {
    if f.op != Operator::Equal || f.non_object || f.fields.is_empty() {
        return None;
    }
    let mut filter = WarFilter::default();
    for field in &f.fields {
        if field.op != Operator::Equal {
            return None;
        }
        let value = scalar_id(field)?;
        let slot = match field.key.as_str() {
            "attacker_leader" => &mut filter.attacker_leader,
            "defender_leader" => &mut filter.defender_leader,
            "attackers" => &mut filter.attackers,
            "defenders" => &mut filter.defenders,
            "casus_belli" if filter.casus_belli.is_none() && value.starts_with("cb_") => {
                filter.casus_belli = Some(literal_id(field)?.into());
                continue;
            }
            _ => return None,
        };
        if slot.is_some() {
            return None;
        }
        *slot = Some(if value.eq_ignore_ascii_case("this") {
            WarCountry::Current
        } else {
            WarCountry::Scope(country_scope(value)?)
        });
    }
    use WarCountry::{Current, Scope};
    Some(match filter {
        WarFilter {
            defender_leader: Some(Scope(r)),
            ..
        } if f.fields.len() == 1 => T::WarWithDefenderLeader(r),
        WarFilter {
            attackers: Some(Scope(r)),
            ..
        } if f.fields.len() == 1 => T::WarWithAttacker(r),
        WarFilter {
            defender_leader: Some(Current),
            attacker_leader: Some(Scope(r)),
            ..
        } if f.fields.len() == 2 => T::DefendingAgainstLeader(r),
        rest => T::IsInWar(Box::new(rest)),
    })
}

fn comparison(op: Operator) -> Option<CompareOp> {
    Some(match op {
        Operator::Equal | Operator::GreaterThanEqual => CompareOp::Ge,
        Operator::Exact => CompareOp::Eq,
        Operator::NotEqual => CompareOp::Ne,
        Operator::LessThan => CompareOp::Lt,
        Operator::LessThanEqual => CompareOp::Le,
        Operator::GreaterThan => CompareOp::Gt,
        Operator::Exists => return None,
    })
}

// Fold two local exports into one live comparison. No writes to persistent script variables.
fn exported_comparison(f: &Field) -> Option<T> {
    let object =
        |field: &Field| field.op == Operator::Equal && !field.non_object && field.value.is_none();
    let [a, b, test] = f.fields.as_slice() else {
        return None;
    };
    if !object(f) {
        return None;
    }
    let mut exports = std::collections::BTreeMap::new();
    for export in [a, b] {
        if !object(export)
            || export.key != "export_to_variable"
            || export.fields.len() != 2
            || export.fields.iter().any(|v| v.op != Operator::Equal)
        {
            return None;
        }
        let name = scalar_id(export.get("variable_name")?)?;
        let key = parse_modifier_key(scalar_id(export.get("value")?)?.strip_prefix("modifier:")?)?;
        if exports.insert(name, key).is_some() {
            return None;
        }
    }
    let negated = test.key.eq_ignore_ascii_case("not");
    let check = if negated && object(test) && test.fields.len() == 1 {
        &test.fields[0]
    } else {
        test
    };
    if check.key != "check_variable" || !object(check) {
        return None;
    }
    let [left, right] = check.fields.as_slice() else {
        return None;
    };
    let resolve = |v: &Field| {
        if v.key != "which" || v.op != Operator::Equal {
            return None;
        }
        exports.get(scalar_id(v)?).copied()
    };
    let expr = T::CompareModifiers(resolve(left)?, resolve(right)?);
    Some(if negated {
        T::Not(Box::new(expr))
    } else {
        expr
    })
}

fn global_modifier_condition(f: &Field) -> Option<T> {
    if f.non_object || f.op != Operator::Equal || f.fields.len() != 2 {
        return None;
    }
    let which = f.get("which")?;
    if which.op != Operator::Equal {
        return None;
    }
    let name = scalar_id(which)?;
    let key = parse_modifier_key(name)?;
    let value = f.get("value")?;
    let mut threshold = strict_scalar_micro(value)?;
    if name == "interest" {
        // interest 按百分点书写，interest_rate 与其他比例以 1 表示 100%。
        if threshold % 100 != 0 {
            return None;
        }
        threshold /= 100;
    }
    Some(T::Compare(
        Metric::GlobalModifierValue(key),
        comparison(value.op)?,
        threshold,
    ))
}

impl Field {
    // “no” 否定整次触发器调用。实参、运算符和展开预算仍由宏编译器校验。
    pub(super) fn positive_call_for_negation(&self) -> Option<Self> {
        if self.value.as_deref() != Some("no") {
            return None;
        }
        let mut call = self.without_children();
        call.value = Some("yes".into());
        Some(call)
    }
}

impl Compiler<'_> {
    pub fn condition(&mut self, f: &Field, key: &str) -> T {
        f.get(key)
            .map_or(T::Always(true), |b| self.conditions(b, &[], false))
    }
    pub fn conditions(&mut self, f: &Field, skip: &[&str], or: bool) -> T {
        let mut terms = self.condition_terms(f, skip);
        if terms.len() == 1 {
            terms.pop().unwrap()
        } else if or {
            T::Or(terms)
        } else {
            T::And(terms)
        }
    }
    fn condition_terms(&mut self, f: &Field, skip: &[&str]) -> Vec<T> {
        if f.non_object {
            self.invalid(f);
            return vec![T::Unsupported];
        }
        let mut fields = f
            .fields
            .iter()
            .filter(|x| !skip.contains(&x.key.as_str()))
            .peekable();
        let mut terms = vec![];
        while let Some(x) = fields.next() {
            let term = self.nested(x, |c| {
                if x.key == "if" {
                    let mut branches = vec![x];
                    while let Some(next) = fields.next_if(|n| n.key == "else_if") {
                        branches.push(next)
                    }
                    // Older missions put the fallback inside the if block.
                    let fallback = fields
                        .next_if(|n| n.key == "else")
                        .or_else(|| branches.last()?.get("else"));
                    if branches.len() > usize::from(augustus_core::script::MAX_SCOPE_DEPTH) {
                        c.invalid(x);
                        return T::Unsupported;
                    }
                    // Keep long sibling chains flat. Lowering each arm into nested AND/OR
                    // otherwise consumes the scope budget before the fallback is reached.
                    if branches.len() > usize::from(augustus_core::script::MAX_SCOPE_DEPTH / 2) {
                        let mut arms = Vec::new();
                        for branch in branches {
                            let Some(limit) = branch.get("limit") else {
                                c.invalid(branch);
                                return T::Unsupported;
                            };
                            arms.push((
                                c.conditions(limit, &[], false),
                                c.conditions(branch, &["limit", "else"], false),
                            ));
                        }
                        if let Some(other) = fallback {
                            arms.push((T::Always(true), c.conditions(other, &[], false)));
                        }
                        return T::FirstMatch(arms);
                    }
                    let mut tail = fallback.map(|b| c.conditions(b, &[], false));
                    // Each arm gates the remaining chain with the inverse limit.
                    for branch in branches.into_iter().rev() {
                        let Some(limit) = branch.get("limit") else {
                            c.invalid(branch);
                            return T::Unsupported;
                        };
                        let limit = c.conditions(limit, &[], false);
                        let body = c.conditions(branch, &["limit", "else"], false);
                        let arm = T::TriggerIf {
                            limit: Box::new(limit.clone()),
                            body: Box::new(body),
                        };
                        tail = Some(match tail {
                            None => arm,
                            Some(rest) => T::And(vec![arm, T::Or(vec![limit, rest])]),
                        });
                    }
                    return tail.unwrap_or(T::Unsupported);
                }
                c.trigger(x).unwrap_or_else(|| {
                    c.invalid(x);
                    T::Unsupported
                })
            });
            terms.push(term.unwrap_or(T::Unsupported));
        }
        terms
    }
    pub(super) fn trigger(&mut self, f: &Field) -> Option<T> {
        let k = f.key.as_str();
        if let Some(def) = self.macros.triggers.get(k) {
            let positive = f.positive_call_for_negation();
            let gate = self.expand(positive.as_ref().unwrap_or(f), def, |c, b| {
                c.conditions(b, &[], false)
            });
            return Some(match gate {
                None => T::Unsupported,
                Some(t) if positive.is_some() => T::Not(Box::new(t)),
                Some(t) => t,
            });
        }
        if self.macros.institutions.contains(k)
            && f.value
                .as_ref()
                .is_some_and(|s| s.parse::<augustus_core::Money>().is_ok())
        {
            return compare(f, Metric::InstitutionProgress(k.into()), 1000);
        }
        if let Some(metric) = faith_metric(k).map(Metric::FaithResource).or(match k {
            "isolationism" => Some(Metric::Isolationism),
            "doom" => Some(Metric::Doom),
            "corruption" => Some(Metric::Corruption),
            "army_tradition" => Some(Metric::ArmyTradition),
            "navy_tradition" => Some(Metric::NavyTradition),
            "army_professionalism" => Some(Metric::ArmyProfessionalism),
            _ => None,
        }) {
            let Some(op) = comparison(f.op) else {
                self.invalid(f);
                return Some(T::Unsupported);
            };
            let Some(value) = strict_scalar_micro(f) else {
                self.invalid(f);
                return Some(T::Unsupported);
            };
            return Some(T::Compare(metric, op, value));
        }
        if matches!(k, "adm_power_cost" | "dip_power_cost" | "mil_power_cost") {
            let metric = match k {
                "adm_power_cost" => Metric::AdmPower,
                "dip_power_cost" => Metric::DipPower,
                _ => Metric::MilPower,
            };
            let amount = scalar_id(f)?.parse::<i32>().ok()?;
            return Some(T::Compare(metric, comparison(f.op)?, amount.into()));
        }
        if let Some((m, scale)) = metric(f) {
            if matches!(
                m,
                Metric::CelestialReformCount
                    | Metric::GreatPowerRank
                    | Metric::NumOfGreatPowers
                    | Metric::GovernmentRank
                    | Metric::ReformLevel
                    | Metric::CurrentSizeOfParliament
            ) {
                let Some(op) = comparison(f.op) else {
                    self.invalid(f);
                    return Some(T::Unsupported);
                };
                let Some(value) = strict_whole(f) else {
                    self.invalid(f);
                    return Some(T::Unsupported);
                };
                // The first-place shorthand selects the leader. Other EU4 thresholds
                // keep numeric >=, so NOT { great_power_rank = 2 } also selects the leader.
                let op =
                    if m == Metric::GreatPowerRank && value == 1 && matches!(f.op, Operator::Equal)
                    {
                        CompareOp::Eq
                    } else {
                        op
                    };
                return Some(T::Compare(m, op, value));
            }
            return compare(
                if k == "trade_share" {
                    f.get("share")?
                } else if k == "has_opinion" {
                    f.get("value")?
                } else {
                    f
                },
                m,
                scale,
            );
        }
        let v = f.value.as_deref();
        let boolean = |t: T| {
            let value = v?;
            if value.eq_ignore_ascii_case("yes") || value.eq_ignore_ascii_case("true") {
                Some(t)
            } else if value.eq_ignore_ascii_case("no") || value.eq_ignore_ascii_case("false") {
                Some(T::Not(Box::new(t)))
            } else {
                None
            }
        };
        let geographic_scope = |key: &str| {
            if key.eq_ignore_ascii_case("capital") {
                Some(augustus_core::script::ScopeRef::Capital)
            } else {
                scope(key)
            }
        };
        let geography = |key: &str| {
            use augustus_core::script::GeographicTarget;
            geographic_scope(key).map_or_else(
                || GeographicTarget::Name(key.into()),
                GeographicTarget::Scope,
            )
        };
        let term = match k {
            "AND" | "and" => self.conditions(f, &[], false),
            "hidden_trigger" => T::HiddenTrigger(Box::new(self.conditions(f, &[], false))),
            "has_estate" => T::HasEstate(v?.into()),
            "has_any_estates" => boolean(T::HasAnyEstates)?,
            "has_estate_privilege" => T::HasEstatePrivilege(v?.into()),
            "has_any_active_estate_agenda" | "has_estate_agenda" => match v? {
                "yes" | "no" => boolean(T::HasEstateAgenda(None))?,
                id => T::HasEstateAgenda(Some(id.into())),
            },
            "has_estate_agenda_auto_completion" => boolean(T::HasEstateAgendaAutoCompletion)?,
            "has_absolutism_reduction_for_estate_privileges" => {
                boolean(T::HasAbsolutismReductionForEstatePrivileges)?
            }
            "has_government_attribute" | "has_government_attribute_short_desc"
                if scalar_id(f).is_some() =>
            {
                T::HasGovernmentAttribute(scalar_id(f)?.into())
            }
            "has_government_attribute" | "has_government_attribute_short_desc" => {
                self.invalid(f);
                T::Unsupported
            }
            "has_disabled_estate" => T::HasDisabledEstate(f.text("estate")?.into()),
            "has_enabled_estate" | "has_unlocked_estate" => {
                T::HasGovernmentAttribute(format!("{}_{}", k, f.text("estate")?))
            }
            "is_nomad" => boolean(T::HasGovernmentAttribute(k.into()))?,
            "num_free_building_slots" => T::NumFreeBuildingSlots(f.number(1)?),
            "num_of_estate_privileges" => compare(
                f.get("value").or_else(|| f.get("privileges"))?,
                Metric::NumOfEstatePrivileges(f.text("estate")?.into()),
                1,
            )?,
            "estate_loyalty" | "estate_influence" | "estate_territory" => {
                let estate = f.text("estate")?.to_owned();
                let x = f.get(k.strip_prefix("estate_")?)?;
                let value_milli = x.number(1000)?;
                if comparison(x.op)? == CompareOp::Ge {
                    match k {
                        "estate_loyalty" => T::EstateLoyalty {
                            estate,
                            value_milli,
                        },
                        "estate_influence" => T::EstateInfluence {
                            estate,
                            value_milli,
                        },
                        _ => T::EstateTerritory {
                            estate,
                            value_milli,
                        },
                    }
                } else {
                    compare(
                        x,
                        match k {
                            "estate_loyalty" => Metric::EstateLoyaltyMetric(estate),
                            "estate_influence" => Metric::EstateInfluenceMetric(estate),
                            _ => Metric::EstateTerritoryMetric(estate),
                        },
                        1000,
                    )?
                }
            }
            "current_age" => T::CurrentAge(v?.into()),
            "has_disaster" => T::HasDisaster(v?.into()),
            "has_any_disaster" => boolean(T::HasAnyDisaster)?,
            "has_disaster_progress" => T::HasDisasterProgress {
                id: f.text("disaster")?.into(),
                value: f.get("value")?.number(1000)?,
            },
            "empire_of_china_reform_passed" if f.op == Operator::Equal => {
                T::CelestialReformPassed(scalar_id(f)?.into())
            }
            "is_emperor_of_china" => boolean(T::IsEmperorOfChina)?,
            "uses_meritocracy" => boolean(T::UsesMeritocracy)?,
            "is_defender_of_faith" => boolean(T::DefenderOfFaith)?,
            "has_border_with_religious_enemy" => boolean(T::ReligiousBorder)?,
            "has_game_started" => boolean(T::Always(true))?,
            "is_monarch_leader" => boolean(T::MonarchLeader)?,
            "any_known_country" if f.fields.len() == 1 && f.yes("exists") => T::HasKnownCountry,
            "has_owner_culture" => boolean(T::HasOwnerCulture)?,
            "has_owner_accepted_culture" => boolean(T::HasOwnerAcceptedCulture)?,
            "province_is_or_accepts_culture" => boolean(T::ProvinceIsOrAcceptsCulture)?,
            "has_owner_religion" => boolean(T::HasOwnerReligion)?,
            "secondary_religion" if f.op == Operator::Equal => {
                T::SecondaryReligion(scalar_id(f)?.into())
            }
            "is_great_power" => boolean(T::IsGreatPower)?,
            "is_emperor" => boolean(T::IsEmperor)?,
            "is_elector" => boolean(T::IsElector)?,
            "is_part_of_hre" => boolean(T::IsPartOfHre)?,
            "is_free_city" => boolean(T::IsFreeCity)?,
            "hre_religion_locked" => boolean(T::HreReligionLocked)?,
            "hre_religion_treaty" => boolean(T::HreReligionTreaty)?,
            "is_papal_controller" => boolean(T::IsPapalController)?,
            "is_excommunicated" => boolean(T::IsExcommunicated)?,
            "hre_religion" => T::HreReligion(v?.into()),
            "in_league" => T::InLeague(v?.into()),
            "hre_reform_passed" | "has_hre_reform" => T::HreReformPassed(v?.into()),
            "has_active_golden_bull" | "has_golden_bull" => T::HasGoldenBull(v?.into()),
            "any_elector" => T::AnyElector(Box::new(self.conditions(f, &[], false))),
            "is_absolutism_active" => boolean(T::IsAbsolutismActive)?,
            "in_golden_age" | "is_in_golden_age" => boolean(T::InGoldenAge)?,
            "has_had_golden_age" => boolean(T::HasHadGoldenAge)?,
            "is_religion_enabled" => T::IsReligionEnabled(v?.into()),
            "uses_piety" => boolean(T::UsesFaithResource(FaithResourceKind::Piety))?,
            "uses_karma" => boolean(T::UsesFaithResource(FaithResourceKind::Karma))?,
            "uses_church_aspects" => boolean(T::UsesFaithResource(FaithResourceKind::ChurchPower))?,
            "num_of_aspects" => T::AspectCount(f.number(1)?),
            "has_unlocked_church_aspect" if !self.macros.synthetic => return None,
            "has_church_aspect" | "has_unlocked_church_aspect" => T::HasAspect(
                v.or_else(|| f.text("church_aspect"))?.into(),
                k == "has_unlocked_church_aspect",
            ),
            "uses_fervor" => boolean(T::UsesFaithResource(FaithResourceKind::Fervor))?,
            "uses_harmony" => boolean(T::UsesFaithResource(FaithResourceKind::Harmony))?,
            "has_active_fervor" => match scalar_id(f)? {
                "no" | "false" => T::HasActiveFervor(FervorSelector::None),
                "yes" | "true" => T::HasActiveFervor(FervorSelector::Any),
                id if id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') => {
                    T::HasActiveFervor(FervorSelector::Focus(id.into()))
                }
                _ => {
                    self.invalid(f);
                    T::Unsupported
                }
            },
            "is_reformation_center" => boolean(T::IsReformationCenter)?,
            "all_state_province" => T::AllStateProvince(Box::new(self.conditions(f, &[], false))),
            "all_subject_country" => T::AllSubjectCountry(Box::new(self.conditions(f, &[], false))),
            "exclude_from_progress" => self.conditions(f, &[], false),
            "custom_trigger_tooltip" => T::ScriptDescription(
                scalar_id(f.get("tooltip")?)?.into(),
                Box::new(self.conditions(f, &["tooltip"], false)),
            ),
            "OR" | "or" => self.conditions(f, &[], true),
            // Each child is excluded (e.g. mutually exclusive technology groups).
            "NOT" | "not" => T::Not(Box::new(self.conditions(f, &[], true))),
            "has_trader" => T::HasTrader(scope(v?)?),
            "is_node_in_trade_company_region" => boolean(T::IsNodeInTradeCompanyRegion)?,
            "dominant_religion" => scope(v?).map_or_else(
                || T::DominantReligionName(v.unwrap().into()),
                T::DominantReligion,
            ),
            "trading_policy_in_node" | "trading_policy_or_upgraded_policy_in_node" => {
                T::TradingPolicyInNode {
                    node: scope(f.text("node")?)?,
                    policy: scalar_id(f.get("policy")?)?.into(),
                    include_upgrade: k == "trading_policy_or_upgraded_policy_in_node",
                }
            }
            "all_trade_node" => T::AllTradeNode(Box::new(self.conditions(f, &[], false))),
            "any_country_active_in_node" => {
                T::AnyCountryActiveInNode(Box::new(self.conditions(f, &[], false)))
            }
            "any_trade_node_member_province" => {
                T::AnyTradeNodeMemberProvince(Box::new(self.conditions(f, &[], false)))
            }
            "all_trade_node_member_province" => {
                T::AllTradeNodeMemberProvince(Box::new(self.conditions(f, &[], false)))
            }
            "any_known_country" => T::AnyKnownCountry(Box::new(self.conditions(f, &[], false))),
            "any_ally" => T::AnyAlly(Box::new(self.conditions(f, &[], false))),
            "any_province" => T::AnyProvince(Box::new(self.conditions(f, &[], false))),
            "any_country" => T::AnyCountry(Box::new(self.conditions(f, &[], false))),
            "all_country" => T::AllCountry(Box::new(self.conditions(f, &[], false))),
            "any_neighbor_country" => {
                T::AnyNeighborCountry(Box::new(self.conditions(f, &[], false)))
            }
            "all_neighbor_country" => {
                T::AllNeighborCountry(Box::new(self.conditions(f, &[], false)))
            }
            "any_neighbor_province" => {
                T::AnyNeighborProvince(Box::new(self.conditions(f, &[], false)))
            }
            "any_subject_country" => T::AnySubjectCountry(Box::new(self.conditions(f, &[], false))),
            "any_rival_country" => T::AnyRivalCountry(Box::new(self.conditions(f, &[], false))),
            "all_rival_country" => T::AllRivalCountry(Box::new(self.conditions(f, &[], false))),
            "any_enemy_country" => T::AnyEnemyCountry(Box::new(self.conditions(f, &[], false))),
            "any_war_enemy_country" if f.op == Operator::Equal && v.is_none() && !f.non_object => {
                T::AnyWarEnemyCountry(Box::new(self.conditions(f, &[], false)))
            }
            "has_saved_event_target" => T::HasSavedEventTarget(v?.into()),
            "has_saved_global_event_target" => T::HasSavedGlobalEventTarget(v?.into()),
            "any_owned_province" => T::AnyOwnedProvince(Box::new(self.conditions(f, &[], false))),
            "all_owned_province" => T::AllOwnedProvince(Box::new(self.conditions(f, &[], false))),
            "always"
            | "normal_or_historical_nations"
            | "is_force_converted"
            | "is_tutorial_active"
            | "is_playing_custom_nation"
            | "is_random_new_world" => {
                let yes = match v? {
                    "yes" | "true" => true,
                    "no" | "false" => false,
                    _ => return None,
                };
                T::Always(yes == matches!(k, "always" | "normal_or_historical_nations"))
            }
            "has_institution" => T::HasInstitution(v?.into()),
            "is_institution_enabled" => T::IsInstitutionEnabled(v?.into()),
            "technology_group" => T::TechnologyGroup(v?.into()),
            "tech_difference" => {
                return Some(T::Compare(
                    Metric::TechDifference,
                    comparison(f.op)?,
                    scalar_id(f)?.parse::<i32>().ok()?.into(),
                ));
            }
            "development_of_overlord_fraction" => {
                return Some(T::DevelopmentOfOverlordFraction(
                    comparison(f.op)?,
                    strict_scalar_milli(f)?,
                ));
            }
            "trade_range" if f.op == Operator::Equal => {
                T::InTradeRange(country_scope(scalar_id(f)?)?)
            }
            "trust" | "owes_favors"
                if f.op == Operator::Equal && !f.non_object && f.fields.len() == 2 =>
            {
                let who = f.get("who")?;
                if who.op != Operator::Equal {
                    return None;
                }
                let country = country_scope(scalar_id(who)?)?;
                let value = f.get("value")?;
                T::Compare(
                    if k == "trust" {
                        Metric::Trust(country)
                    } else {
                        Metric::OwesFavors(country)
                    },
                    comparison(value.op)?,
                    strict_scalar_milli(value)?,
                )
            }
            "government" => T::Government(v?.into()),
            "has_reform" if scalar_id(f).is_some() => T::HasReform(scalar_id(f)?.into()),
            "has_reform" => {
                self.invalid(f);
                T::Unsupported
            }
            "have_had_reform" if scalar_id(f).is_some() => T::HaveHadReform(scalar_id(f)?.into()),
            "have_had_reform" => {
                self.invalid(f);
                T::Unsupported
            }
            "has_reform_on_level" => {
                match strict_whole(f).and_then(|value| u32::try_from(value).ok()) {
                    Some(level) => T::HasReformOnLevel(level),
                    None => {
                        self.invalid(f);
                        T::Unsupported
                    }
                }
            }
            "has_government_mechanic" if scalar_id(f).is_some() => {
                T::HasGovernmentMechanic(scalar_id(f)?.into())
            }
            "has_government_mechanic" => {
                self.invalid(f);
                T::Unsupported
            }
            "has_government_power" if f.op == Operator::Equal => {
                match strict_power_object(f, true, false) {
                    Some((mechanic_id, power_id, Some(value), _)) => T::HasGovernmentPower {
                        mechanic_id,
                        power_id,
                        at_least_milli: value,
                    },
                    _ => {
                        self.invalid(f);
                        T::Unsupported
                    }
                }
            }
            "has_government_power" => {
                self.invalid(f);
                T::Unsupported
            }
            "government_power_frozen" if f.op == Operator::Equal => {
                match strict_power_object(f, false, false) {
                    Some((mechanic_id, power_id, None, _)) => T::GovernmentPowerFrozen {
                        mechanic_id,
                        power_id,
                    },
                    _ => {
                        self.invalid(f);
                        T::Unsupported
                    }
                }
            }
            "government_power_frozen" => {
                self.invalid(f);
                T::Unsupported
            }
            "local_autonomy_above_min" if f.op == Operator::Equal => match strict_scalar_milli(f) {
                Some(threshold_milli) => T::LocalAutonomyAboveMin(threshold_milli),
                None => {
                    self.invalid(f);
                    T::Unsupported
                }
            },
            "local_autonomy_above_min" => {
                self.invalid(f);
                T::Unsupported
            }
            "has_unlocked_government_reform" => match unlocked_reform(f) {
                Some(id) => T::HasUnlockedGovernmentReform(id),
                None => {
                    self.invalid(f);
                    T::Unsupported
                }
            },
            "had_global_flag" => {
                T::HadGlobalFlag(f.text("flag")?.into(), f.get("days")?.number(1)?)
            }
            "is_center_of_revolution" => boolean(T::IsCenterOfRevolution)?,
            "has_revolution_in_province" => boolean(T::HasRevolutionInProvince)?,
            "is_revolution_target" => boolean(T::IsRevolutionTarget)?,
            "revolution_target_exists" => boolean(T::RevolutionTargetExists)?,
            "uses_revolutionary_zeal" => boolean(T::UsesRevolutionaryZeal)?,
            "is_revolutionary" => boolean(T::IsRevolutionary)?,
            "has_parliament" => boolean(T::HasParliament)?,
            "has_active_debate" if f.op == Operator::Equal => boolean(T::HasActiveDebate)?,
            "current_debate" if f.op == Operator::Equal => T::CurrentDebate(scalar_id(f)?.into()),
            "has_seat_in_parliament" if f.op == Operator::Equal => boolean(T::HasSeatInParliament)?,
            "is_island" => boolean(T::IsIsland)?,
            "has_trade_company_investment_in_area" | "num_investments_in_trade_company_region"
                if f.op == Operator::Equal
                    && f.fields.len() == 2
                    && f.fields.iter().all(|x| x.op == Operator::Equal) =>
            {
                let id = scalar_id(f.get("investment")?)?.into();
                if k == "has_trade_company_investment_in_area" {
                    T::HasTradeCompanyInvestmentInArea(scope(f.text("investor")?)?, id)
                } else {
                    T::NumInvestmentsInTradeCompanyRegion(id, f.text("value")?.parse().ok()?)
                }
            }
            "is_owned_by_trade_company" => {
                boolean(T::HasProvinceModifier("in_trade_company".into()))?
            }
            "is_state" => boolean(T::IsState)?,
            "is_state_core" | "is_territorial_core" | "is_core" => {
                let predicate = match k {
                    "is_state_core" => T::IsStateCore,
                    "is_territorial_core" => T::IsTerritorialCore,
                    _ => T::IsCore,
                };
                boolean(predicate(augustus_core::script::ScopeRef::Owner))
                    .or_else(|| scope(v?).map(predicate))?
            }
            "highest_value_trade_node" => boolean(T::HighestValueTradeNode)?,
            "any_active_trade_node"
                if f.fields.len() == 2
                    && f.text("is_strongest_trade_power") == Some("PREV")
                    && f.yes("highest_value_trade_node") =>
            {
                T::StrongestInHighestNode
            }
            "any_active_trade_node" => {
                T::AnyActiveTradeNode(Box::new(self.conditions(f, &[], false)))
            }
            "province_has_center_of_trade_of_level" => {
                T::ProvinceHasCenterOfTradeOfLevel(f.number(1)?)
            }
            "any_friendly_coast_border_province" => {
                T::AnyFriendlyCoastBorderProvince(Box::new(self.conditions(f, &[], false)))
            }
            "same_continent" => T::SameContinent(geographic_scope(v?)?),
            "potential"
                if self
                    .path
                    .parent()
                    .is_some_and(|p| p.ends_with("institutions")) =>
            {
                self.conditions(f, &[], false)
            }
            _ if k
                .strip_suffix("_origin")
                .is_some_and(|key| self.macros.institutions.contains(key)) =>
            {
                T::InstitutionOrigin(
                    k.strip_suffix("_origin")?.into(),
                    Box::new(self.conditions(f, &[], false)),
                )
            }
            "ai" => boolean(T::Ai)?,
            "area" if v.is_some() => T::Area(geography(v?)),
            "region" if v.is_some() => T::Region(geography(v?)),
            "superregion" if v.is_some() => T::Superregion(geography(v?)),
            "continent" if v.is_some() => T::Continent(geography(v?)),
            "has_terrain" => T::Terrain(v?.into()),
            "is_in_capital_area" => boolean(T::InCapitalArea)?,
            "has_port" => boolean(T::HasPort)?,
            "sea_zone" if v.is_some() => boolean(T::IsSea)?,
            "is_vassal" => boolean(T::SubjectType(augustus_core::SubjectKind::Vassal))?,
            "is_lesser_in_union" => {
                boolean(T::SubjectType(augustus_core::SubjectKind::PersonalUnion))?
            }
            "is_colonial_nation" => boolean(T::IsColonialNation)?,
            "is_colonial_nation_of" => T::IsColonialNationOf(scope(v?)?),
            "has_colonial_parent" => boolean(T::HasColonialParent)?,
            "is_subject_of_type" | "subject_type" => T::IsSubjectOfType(scalar_id(f)?.into()),
            "is_subject_of_type_with_overlord" => {
                T::IsSubjectOfTypeWithOverlord(scope(f.text("who")?)?, f.text("type")?.into())
            }
            "has_subject_of_type" => T::HasSubjectOfType(scalar_id(f)?.into()),
            "can_be_overlord" if f.op == Operator::Equal => T::CanBeOverlord(scalar_id(f)?.into()),
            "num_subjects_of_type_with_liberty_desire" => {
                let desire = f.get("liberty_desire")?;
                return compare(
                    f.get("value")?,
                    Metric::NumSubjectsOfType {
                        type_id: f.text("type")?.into(),
                        liberty_desire: Some((comparison(desire.op)?, desire.number(1)?)),
                    },
                    1,
                );
            }
            "is_tributary" => boolean(T::IsSubjectOfType("tributary_state".into()))?,
            "same_overlord" => T::SameOverlord(scope(v?)?),
            "is_rival" => T::IsRival(scope(v?)?),
            "is_enemy" => T::IsEnemy(scope(v?)?),
            "is_subject_of" => T::SubjectOf(scope(v?)?, None),
            "vassal_of" => T::SubjectOf(scope(v?)?, Some(augustus_core::SubjectKind::Vassal)),
            "junior_union_with" => {
                T::SubjectOf(scope(v?)?, Some(augustus_core::SubjectKind::PersonalUnion))
            }
            "senior_union_with" => T::SeniorUnionWith(scope(scalar_id(f)?)?),
            "overlord_of" => T::OverlordOf(scope(v?)?),
            "variable_arithmetic_trigger" => return exported_comparison(f),
            "check_variable" => {
                let (name, rhs, op) = f.variable()?;
                return Some(T::CheckVariable(
                    name,
                    comparison(if op == Operator::Equal { f.op } else { op })?,
                    rhs,
                ));
            }
            "is_free_or_tributary_trigger" => boolean(T::Or(vec![
                T::Not(Box::new(T::IsSubject)),
                T::IsSubjectOfType("tributary_state".into()),
                T::IsSubjectOfType("cultural_sphere_of_influence_subject".into()),
            ]))?,
            "uses_doom" => boolean(T::UsesDoom)?,
            "is_subject" => boolean(T::IsSubject)?,
            "is_in_war" if f.fields.len() == 1 => match f.fields[0].key.as_str() {
                "attacker_leader" => T::WarLeader(scope(f.text("attacker_leader")?)?, true),
                "defender_leader" => T::WarLeader(scope(f.text("defender_leader")?)?, false),
                "casus_belli" if f.text("casus_belli") == Some("cb_independence_war") => {
                    T::IndependenceWar
                }
                _ => return war_filter(f),
            },
            "is_overseas_subject" if f.op == Operator::Equal => boolean(T::IsOverseasSubject)?,
            "is_at_war" => boolean(T::IsAtWar)?,
            "is_in_war" => return war_filter(f),
            "is_bankrupt" => boolean(T::IsBankrupt)?,
            "is_in_deficit" if f.op == Operator::Equal => boolean(T::IsInDeficit)?,
            "is_primitive" if f.op == Operator::Equal => boolean(T::IsPrimitive)?,
            "is_migratory_tribe" if f.op == Operator::Equal => boolean(T::IsMigratoryTribe)?,
            "dynasty" => {
                let name = scalar_id(f)?;
                scope(name)
                    .map(T::SameDynasty)
                    .unwrap_or_else(|| T::Dynasty(name.into()))
            }
            "is_capital" => boolean(T::IsCapital)?,
            "is_empty" => boolean(T::IsEmpty)?,
            "is_colony" => boolean(T::IsColony)?,
            "colonial_region" => T::ColonialRegion(v?.into()),
            "is_city" => boolean(T::IsCity)?,
            "has_spawned_rebels" => T::HasSpawnedRebels(v?.into()),
            "has_rebel_faction" => T::HasRebelFaction(v?.into()),
            "map_setup" => T::Always(match v? {
                "map_setup_random" => false,
                "map_setup_normal" => true,
                _ => return None,
            }),
            "mission_completed" => T::MissionCompleted(v?.into()),
            "has_mission" => T::HasMission(v?.into()),
            "full_idea_group" => T::FullIdeaGroup(v?.into()),
            "is_permanent_claim" => T::IsPermanentClaim(scope(v?)?),
            "country_or_non_sovereign_subject_holds" => T::CountryOrSubjectHolds(scope(v?)?),
            "owns_or_non_sovereign_subject_of" => T::OwnsOrSubject(scope(v?)?),
            "has_discovered" if matches!(v, Some("yes" | "no")) => {
                boolean(T::HasDiscovered(augustus_core::script::ScopeRef::Root))?
            }
            "has_discovered" => T::HasDiscovered(scope(v?)?),
            "is_strongest_trade_power" => T::StrongestTradePower(scope(v?)?),
            "calc_true_if" => T::CalcTrueIf {
                amount: f.get("amount")?.number(1)?,
                terms: self.condition_terms(f, &["amount", "desc"]),
            },
            "num_of_owned_provinces_with" => T::NumOfOwnedProvincesWith {
                value: f.get("value")?.number(1)?,
                body: Box::new(self.conditions(f, &["value"], false)),
            },
            "num_of_provinces_owned_or_owned_by_non_sovereign_subjects_with" => T::CountOwned {
                value: f.get("value")?.number(1)?,
                include_subjects: true,
                body: Box::new(self.conditions(f, &["value"], false)),
            },
            _ if v.is_none()
                && (k == "region_for_scope_province" || self.macros.geography.contains_key(k)) =>
            {
                let kind = if k == "region_for_scope_province" {
                    if let Some(mode) = f.get("type")
                        && (mode.op != Operator::Equal
                            || !matches!(mode.value.as_deref(), Some("all" | "any")))
                    {
                        return None;
                    }
                    GeoKind::Region
                } else {
                    self.macros.geography[k]
                };
                T::GeoScope {
                    kind,
                    name: k.into(),
                    all: f.text("type") == Some("all"),
                    body: Box::new(self.conditions(f, &["type"], false)),
                }
            }
            "tag" => match v? {
                "ROOT" | "root" => T::TagScope(ScopeRef::Root),
                "FROM" | "from" => T::TagScope(ScopeRef::From),
                "PREV" | "prev" => T::TagScope(ScopeRef::Prev),
                tag => T::Tag(tag.into()),
            },
            "was_tag" => T::WasTag(v?.into()),
            "end_game_tags_blocked" => boolean(T::EndGameTagsBlocked)?,
            "is_former_colonial_nation" => boolean(T::FormerColonialNation)?,
            "has_custom_ideas" => boolean(T::HasCustomIdeas)?,
            "is_tribal" => boolean(T::Government("tribal".into()))?,
            "advisor" | "employed_advisor" | "advisor_exists" => {
                T::Advisor(v?.into(), k != "advisor_exists")
            }
            "consort_culture" => T::ConsortCulture(v?.into()),
            "has_estate_influence_modifier" => {
                T::HasEstateInfluenceModifier(f.text("estate")?.into(), f.text("modifier")?.into())
            }
            "has_consort_regency" => boolean(T::HasConsortRegency)?,
            "primitives" if !self.macros.primitive_groups.is_empty() => boolean(T::Or(
                self.macros
                    .primitive_groups
                    .iter()
                    .cloned()
                    .map(T::TechnologyGroup)
                    .collect(),
            ))?,
            "is_overseas" => boolean(T::IsOverseas)?,
            "is_in_deficit" => boolean(T::InDeficit)?,
            "has_age_ability" => T::HasAgeAbility(v?.into()),
            "was_player" => boolean(T::WasPlayer)?,
            "has_consort" => boolean(T::HasConsort)?,
            "has_ruler" => boolean(T::HasRuler)?,
            _ if self.macros.advisor_types.contains(k) => T::AdvisorSkill(k.into(), f.number(1)?),
            _ if self.macros.idea_groups.contains(k) => T::IdeaGroupLevel(k.into(), f.number(1)?),
            "had_country_flag" => {
                T::HadCountryFlag(f.text("flag")?.into(), f.get("days")?.number(1)?)
            }
            "ruler_has_personality" => {
                T::HasPersonality(augustus_core::court::Role::Ruler, v?.into())
            }
            "heir_has_personality" => {
                T::HasPersonality(augustus_core::court::Role::Heir, v?.into())
            }
            "consort_has_personality" => {
                T::HasPersonality(augustus_core::court::Role::Consort, v?.into())
            }
            "ruler_has_personality_ancestor" => T::AncestorPersonality(f.text("key").or(v)?.into()),
            "has_ruler_flag" => T::HasRulerFlag(v?.into()),
            "has_ruler_modifier" => T::HasRulerModifier(v?.into()),
            "has_regency" => boolean(T::HasRegency)?,
            "has_heir" => boolean(T::HasHeir)?,
            "papacy_active" => boolean(T::PapacyActive)?,
            "is_female" => boolean(T::FemaleRuler)?,
            "has_country_flag" => T::HasCountryFlag(v?.into()),
            "has_global_flag" => T::HasGlobalFlag(v?.into()),
            "has_province_flag" => T::HasProvinceFlag(v?.into()),
            "has_country_modifier" => T::HasCountryModifier(v?.into()),
            "has_global_modifier_value" => return global_modifier_condition(f),
            "has_province_modifier" => T::HasProvinceModifier(v?.into()),
            "has_dlc" => T::HasDlc(v?.into()),
            "has_idea_group" => T::HasIdeaGroup(v?.into()),
            "has_active_policy" => match literal_id(f) {
                Some(id) => T::HasActivePolicy(id.into()),
                None => {
                    self.invalid(f);
                    T::Unsupported
                }
            },
            "has_idea" => T::HasIdea(v?.into()),
            "religion" => T::Religion(v?.into()),
            "religion_group" => T::ReligionGroup(v?.into()),
            "has_religious_school_of" if f.op == Operator::Equal => {
                T::HasReligiousSchoolOf(country_scope(scalar_id(f)?)?)
            }
            "primary_culture" if matches!(v, Some("prev" | "PREV")) && f.op == Operator::Equal => {
                T::SamePrimaryCulture(ScopeRef::Prev)
            }
            "primary_culture" => T::PrimaryCulture(v?.into()),
            "culture_group" => T::CultureGroup(v?.into()),
            "accepted_culture" => T::AcceptedCulture(v?.into()),
            "culture" => T::Culture(v?.into()),
            "trade_goods" => T::TradeGoods(v?.into()),
            "has_building" => T::HasBuilding(v?.into()),
            "exists" if matches!(v, Some("yes" | "no")) => {
                boolean(T::AnyOwnedProvince(Box::new(T::Always(true))))?
            }
            "exists" => T::Exists(scope(v?)?),
            "war_with" => T::WarWith(scope(v?)?),
            "owns" => T::Owns(scope(v?)?),
            "owns_core_province" => T::OwnsCoreProvince(scope(v?)?),
            "controls" => T::Controls(scope(v?)?),
            "capital" => T::Capital(scope(v?)?),
            "trade_embargo_by" => T::TradeEmbargoBy(scope(v?)?),
            "trade_embargoing" => T::TradeEmbargoing(scope(v?)?),
            "alliance_with" => T::AllianceWith(scope(v?)?),
            "has_opinion_modifier" => {
                let (who, id, threshold) = f.opinion_object()?;
                let value = match threshold {
                    Some(field) if field.key == "value" => {
                        Some((comparison(field.op)?, strict_scalar_milli(field)?))
                    }
                    None => None,
                    _ => return None,
                };
                if id == "aggressive_expansion" {
                    T::HasAggressiveExpansion(who, value)
                } else {
                    T::HasNamedOpinion {
                        who,
                        id: id.into(),
                        value,
                    }
                }
            }
            "marriage_with" | "royal_marriage_with" if f.op == Operator::Equal => {
                T::MarriageWith(scope(scalar_id(f)?)?)
            }
            "guaranteed_by" if f.op == Operator::Equal => T::GuaranteedBy(scope(scalar_id(f)?)?),
            "has_guaranteed" if f.op == Operator::Equal => {
                T::HasGuaranteed(country_scope(scalar_id(f)?)?)
            }
            "infantry_in_province"
            | "cavalry_in_province"
            | "artillery_in_province"
            | "transports_in_province" => {
                let unit = match k {
                    "infantry_in_province" => ProvinceUnit::Land(UnitKind::Infantry),
                    "cavalry_in_province" => ProvinceUnit::Land(UnitKind::Cavalry),
                    "artillery_in_province" => ProvinceUnit::Land(UnitKind::Artillery),
                    _ => ProvinceUnit::Ship(ShipKind::Transport),
                };
                if let Some(count) = strict_whole(f) {
                    return Some(T::ProvinceUnitCount(unit, comparison(f.op)?, count));
                }
                let owner = scope(v?)?;
                if matches!(owner, augustus_core::script::ScopeRef::ProvinceId(_)) {
                    return None;
                }
                T::ProvinceUnitOwner(unit, owner)
            }
            "truce_with" => T::TruceWith(scope(v?)?),
            "has_truce" if f.op == Operator::Equal => boolean(T::HasTruce)?,
            "is_neighbor_of" => T::IsNeighborOf(scope(v?)?),
            "owned_by" => T::OwnedBy(scope(v?)?),
            "controlled_by" => T::ControlledBy(scope(v?)?),
            "is_claim" => T::IsClaim(scope(v?)?),
            "province_id" if matches!(v, Some("PREV_PREV" | "prev_prev")) => T::ProvinceIdPrevPrev,
            "province_id" => T::ProvinceId(v?.parse().ok()?),
            _ if self.macros.buildings.contains(k) && f.op == Operator::Equal => {
                T::NumOfOwnedProvincesWith {
                    value: usize::try_from(strict_whole(f)?).ok()?,
                    body: Box::new(T::HasBuilding(k.into())),
                }
            }
            _ if self.macros.subject_types.contains(k) => {
                return Some(T::Compare(
                    Metric::NumSubjectsOfType {
                        type_id: k.into(),
                        liberty_desire: None,
                    },
                    comparison(f.op)?,
                    strict_whole(f)?,
                ));
            }
            _ if v.is_none() && scope(k).is_some() => {
                T::Scope(scope(k)?, Box::new(self.conditions(f, &[], false)))
            }
            _ => {
                self.unknown_in(f, UnknownContext::Trigger);
                return Some(T::Unsupported);
            }
        };
        match f.op {
            Operator::Equal | Operator::Exact => Some(term),
            Operator::NotEqual => Some(T::Not(Box::new(term))),
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/script/triggers.rs"]
mod tests;
