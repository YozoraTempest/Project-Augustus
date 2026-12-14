// SPDX-License-Identifier: GPL-3.0-only

//! v4 field order is part of the wire format. Integers inside compressed
//! records are little endian. Outer frame lengths and cursors are big endian.
mod binary;
mod events;
use super::invalid;
use augustus_core::{GameDate, Money, MonthlyBudget, ShipKind, UnitKind, World, sync::*};
use binary::{Reader, Writer};
use flate2::{Compression, Decompress, FlushDecompress, Status, write::DeflateEncoder};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::{Result, Write},
};

pub const MAX_BASELINE: usize = 256 << 20;
pub const MAX_FRAME: usize = 64 << 20;

pub struct WireDictionary {
    names: Vec<String>,
    index: HashMap<String, u16>,
}
impl WireDictionary {
    pub fn new(w: &World) -> Result<Self> {
        let mut names: Vec<_> = w.country_tags().cloned().collect();
        let mut extra = BTreeSet::new();
        let script = w.script_catalog();
        extra.extend(w.building_definitions().keys());
        extra.extend(w.idea_rules().groups.keys());
        extra.extend(w.rebel_rules().types.keys());
        extra.extend(w.mission_catalog().missions.keys());
        let reserved: Vec<_> = (0..=74).map(|i| format!("C{i:02}")).collect();
        extra.extend(&reserved);
        for age in &w.age_rules().definitions {
            extra.insert(&age.id);
            extra.extend(age.objectives.iter().map(|o| &o.id));
            extra.extend(age.abilities.iter().map(|a| &a.id));
        }
        extra.extend(w.disaster_rules().definitions.iter().map(|d| &d.id));
        extra.extend(script.modifiers.keys());
        extra.extend(script.events.keys());
        extra.extend(script.decisions.keys());
        extra.extend(w.institution_rules().definitions.iter().map(|d| &d.id));
        for (_, p) in w.province_entries() {
            extra.extend(
                [&p.culture, &p.religion, &p.trade_good]
                    .into_iter()
                    .flatten(),
            );
        }
        for tag in &names {
            for k in UnitKind::ALL {
                extra.extend(w.unit_models(tag, k).map(|m| &m.name));
            }
            for k in ShipKind::ALL {
                if let Some(ship) = w.ship_model(tag, k) {
                    extra.insert(&ship.id);
                }
            }
        }
        extra.retain(|s| w.country(s).is_none());
        names.extend(extra.into_iter().cloned());
        if names.len() > u16::MAX as usize {
            return Err(invalid());
        }
        let index = names
            .iter()
            .enumerate()
            .map(|(i, s)| (s.clone(), i as u16))
            .collect();
        Ok(Self { names, index })
    }
}

pub fn compress(data: &[u8], limit: usize) -> Result<Vec<u8>> {
    if data.len() > limit {
        return Err(invalid());
    }
    let mut z = DeflateEncoder::new(Vec::new(), Compression::fast());
    z.write_all(data)?;
    let out = z.finish()?;
    if out.len() > limit {
        return Err(invalid());
    }
    Ok(out)
}
pub fn expand(data: &[u8], limit: usize) -> Result<Vec<u8>> {
    if data.len() > limit {
        return Err(invalid());
    }
    let mut z = Decompress::new(false);
    let mut out = Vec::new();
    let mut buf = [0; 32768];
    loop {
        let (start, prev) = (z.total_in() as usize, z.total_out());
        let status = z
            .decompress(&data[start..], &mut buf, FlushDecompress::None)
            .map_err(|_| invalid())?;
        let n = (z.total_out() - prev) as usize;
        if out.len() + n > limit {
            return Err(invalid());
        }
        out.extend(&buf[..n]);
        if status == Status::StreamEnd && z.total_in() as usize == data.len() {
            return Ok(out);
        }
        if status == Status::StreamEnd || (n == 0 && z.total_in() as usize == start) {
            return Err(invalid());
        }
    }
}

pub(super) trait Merge {
    fn merge(&mut self, next: Self);
}
trait Record: Sized {
    fn encode(&self, w: &mut Writer) -> Result<()>;
    fn decode(r: &mut Reader) -> Result<Self>;
}
// Each mask definition drives both directions and field-wise coalescing.
// Encode the inner T of Option<T> so a present null still clears a field.
macro_rules! fields {
    ($ty:ident, $($bit:literal => $key:ident),*) => {
        impl Record for $ty {
            fn encode(&self, w: &mut Writer) -> Result<()> {
                let mask = 0u32 $(| (u32::from(self.$key.is_some()) << $bit))*;
                w.bytes.extend(mask.to_le_bytes());
                $(if let Some(v) = &self.$key { w.field(v)?; })*
                Ok(())
            }

            fn decode(r: &mut Reader) -> Result<Self> {
                let mask = u32::from_le_bytes(r.array()?);
                if mask & !(0u32 $(| 1 << $bit)*) != 0 {
                    return Err(invalid());
                }
                Ok(Self {
                    $($key: if mask & (1 << $bit) != 0 { Some(r.field()?) } else { None },)*
                })
            }
        }

        impl Merge for $ty {
            fn merge(&mut self, next: Self) {
                $(if next.$key.is_some() { self.$key = next.$key; })*
            }
        }
    }
}

fields!(ProvinceSyncPatch,
    0 => owner,
    1 => controller,
    2 => city_name,
    3 => culture,
    4 => religion,
    5 => trade_good,
    6 => development,
    7 => buildings,
    8 => cores,
    9 => garrison,
    10 => siege,
    11 => occupation,
    12 => fort_mothballed,
    13 => construction,
    14 => construction_order_id,
    15 => coring,
    16 => conversion,
    17 => culture_conversion,
    18 => local_autonomy_milli,
    19 => autonomy_changed_until,
    20 => autonomy_action
);

fields!(CountryPublicPatch,
    0 => capital,
    1 => merchants,
    2 => accepted_cultures,
    3 => primary_culture,
    4 => religion,
    5 => secondary_religion,
    6 => adm_tech,
    7 => dip_tech,
    8 => mil_tech,
    9 => monarch,
    10 => heir,
    11 => consort,
    12 => idea_groups,
    13 => stability,
    14 => prestige_milli,
    15 => legitimacy_milli,
    16 => war_exhaustion_milli,
    17 => military,
    18 => absolutism_milli
);

fields!(CountryOwnPatch,
    0 => finances,
    1 => monarch_power,
    2 => manpower
);

fields!(ListPatch,
    0 => alliances,
    1 => military_access,
    2 => historical_friends,
    3 => historical_rivals,
    4 => truces,
    5 => naval_battles,
    6 => naval_reports,
    7 => global_flags,
    8 => pending_events,
    9 => diplomats,
    10 => sailors,
    11 => expedition,
    12 => colonists,
    13 => tolerance_penalty_until,
    14 => country_flags,
    15 => country_variables,
    16 => enacted_decisions,
    17 => current_age,
    18 => age_transition_started_on,
    19 => enabled_religions,
    20 => own_age_splendor,
    21 => own_age_objectives,
    22 => own_had_golden_age,
    23 => own_disaster_progress
);

macro_rules! tables {
    ($($key:ident),*) => {
        impl Record for TablePatch {
            fn encode(&self, w: &mut Writer) -> Result<()> {
                $(
                    w.var(self.$key.len() as u64);
                    for (k,v) in &self.$key {
                        w.field(k)?;
                        w.field(v)?;
                    }
                )*
                Ok(())
            }

            fn decode(r: &mut Reader) -> Result<Self> {
                let mut t = Self::default();
                $(for _ in 0..r.count()? {
                    t.$key.insert(r.field()?, r.field()?);
                })*
                Ok(t)
            }
        }

        impl Merge for TablePatch {
            fn merge(&mut self, next: Self) {
                $(self.$key.extend(next.$key);)*
            }
        }
    }
}
tables!(
    armies,
    generals,
    battles,
    reports,
    recruitments,
    fleets,
    cargo,
    orders,
    wars,
    subjects,
    coalitions,
    claims,
    permanent_claims,
    opinions,
    insult_cbs,
    alliance_cooldowns,
    insult_opinion_expirations,
    origins,
    country_embraced,
    active_colonies,
    native_populations,
    factions,
    army_factions,
    province_occupiers,
    besiegers,
    occupied_since,
    separatism_milli,
    completed,
    country_modifiers,
    province_modifiers,
    global_event_targets,
    age_abilities,
    golden_age_until,
    active_disasters
);

// Preserve the decimal scale without rounding trade or maintenance. A normal
// amount fits in one signed word (59-bit mantissa + 5-bit scale).
fn amount(w: &mut Writer, v: Money) {
    let n = v.mantissa();
    if (-(1i128 << 58)..(1i128 << 58)).contains(&n) {
        w.bytes
            .extend(((n as i64) << 5 | i64::from(v.scale())).to_le_bytes())
    } else {
        w.bytes.extend(31i64.to_le_bytes());
        w.bytes.extend(v.serialize());
    }
}
fn read_amount(r: &mut Reader) -> Result<Money> {
    let n = i64::from_le_bytes(r.array()?);
    if n == 31 {
        return Ok(Money::deserialize(r.array()?));
    }
    if n & 31 > 28 {
        return Err(invalid());
    }
    Ok(Money::new(n >> 5, (n & 31) as u32))
}
macro_rules! budget {
    ($($key:ident),*) => {
        impl Record for MonthlyBudget {
            fn encode(&self, w: &mut Writer) -> Result<()> {
                $(amount(w, self.$key);)*
                Ok(())
            }

            fn decode(r: &mut Reader) -> Result<Self> {
                Ok(Self { $($key: read_amount(r)?,)* })
            }
        }
    }
}
budget!(
    naval_maintenance,
    tax,
    production,
    trade,
    colony_maintenance,
    fort_maintenance,
    loan_interest,
    army_maintenance,
    base_army_maintenance,
    excess_army_maintenance,
    army_reinforcement,
    vassal_income,
    vassal_fee
);

/// Share common public changes across already-pruned seats. A record is
/// reusable only if every field matches and no local symbol index is involved.
/// E.g. two seats may know the same province but see different siege details.
#[derive(Default)]
pub struct PublicTickDelta {
    countries: HashMap<String, (CountryPublicPatch, Vec<u8>)>,
    provinces: HashMap<u32, (ProvinceSyncPatch, Vec<u8>)>,
}

fn shared_record<K: Eq + std::hash::Hash + Clone, P: Record + Clone + Eq>(
    w: &mut Writer,
    key: &K,
    patch: &P,
    table: impl Fn(&mut PublicTickDelta) -> &mut HashMap<K, (P, Vec<u8>)>,
) -> Result<()> {
    let Some(shared) = w.shared.take() else {
        return patch.encode(w);
    };
    let cache = table(shared);
    if let Some((first, bytes)) = cache.get(key) {
        if first == patch {
            w.bytes.extend_from_slice(bytes);
        } else {
            patch.encode(w)?;
        }
    } else {
        let start = w.bytes.len();
        let names = w.dynamic_names;
        patch.encode(w)?;
        if names == w.dynamic_names {
            cache.insert(key.clone(), (patch.clone(), w.bytes[start..].to_vec()));
        }
    }
    w.shared = Some(shared);
    Ok(())
}

impl Record for AuthoritativeDelta {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        match &self.target {
            SeatSyncTarget::Country(s) => {
                w.bytes.push(0);
                w.name(s)
            }
            SeatSyncTarget::Observer { focus: None } => w.bytes.push(1),
            SeatSyncTarget::Observer { focus: Some(s) } => {
                w.bytes.push(2);
                w.name(s)
            }
        }
        w.bytes.extend(self.date.year().to_le_bytes());
        w.bytes.extend([
            self.date.month(),
            self.date.day(),
            self.month_ticked as u8
                | ((self.own.is_some() as u8) << 1)
                | ((self.budget.is_some() as u8) << 2),
        ]);
        w.short(self.visibility.len())?;
        for &(id, state) in &self.visibility {
            w.short(id as usize)?;
            w.bytes.push(state);
        }
        w.short(self.provinces.len())?;
        for (&id, p) in &self.provinces {
            w.short(id as usize)?;
            shared_record(w, &id, p, |s| &mut s.provinces)?;
        }
        w.short(self.province_progress.len())?;
        for (&id, p) in &self.province_progress {
            w.short(id as usize)?;
            w.field(p)?;
        }
        w.short(self.countries.len())?;
        for (tag, c) in &self.countries {
            w.name(tag);
            shared_record(w, tag, c, |s| &mut s.countries)?;
        }
        w.field(&self.forgotten)?;
        w.field(&self.bankrupt_until)?;
        if let Some(p) = &self.own {
            p.encode(w)?;
        }
        if let Some(b) = &self.budget {
            b.encode(w)?;
        }
        self.tables.encode(w)?;
        self.lists.encode(w)?;
        w.var(self.events.len() as u64);
        for event in &self.events {
            w.var(event.seq);
            w.bytes.extend(event.date.year().to_le_bytes());
            w.bytes.extend([event.date.month(), event.date.day()]);
            event.kind.encode(w)?;
        }
        Ok(())
    }
    fn decode(r: &mut Reader) -> Result<Self> {
        let target = match r.byte()? {
            0 => SeatSyncTarget::Country(r.name()?),
            1 => SeatSyncTarget::Observer { focus: None },
            2 => SeatSyncTarget::Observer {
                focus: Some(r.name()?),
            },
            _ => return Err(invalid()),
        };
        let date = GameDate::new(i16::from_le_bytes(r.array()?), r.byte()?, r.byte()?)
            .ok_or_else(invalid)?;
        let flags = r.byte()?;
        let mut visibility = vec![];
        for _ in 0..r.short()? {
            visibility.push((r.short()?.into(), r.byte()?));
        }
        let mut provinces = BTreeMap::new();
        for _ in 0..r.short()? {
            provinces.insert(r.short()?.into(), ProvinceSyncPatch::decode(r)?);
        }
        let mut province_progress = BTreeMap::new();
        for _ in 0..r.short()? {
            province_progress.insert(r.short()?.into(), r.field()?);
        }
        let mut countries = BTreeMap::new();
        for _ in 0..r.short()? {
            countries.insert(r.name()?, CountryPublicPatch::decode(r)?);
        }
        let delta = Self {
            target,
            date,
            month_ticked: flags & 1 != 0,
            visibility,
            provinces,
            province_progress,
            countries,
            forgotten: r.field()?,
            bankrupt_until: r.field()?,
            own: (flags & 2 != 0)
                .then(|| CountryOwnPatch::decode(r))
                .transpose()?,
            budget: (flags & 4 != 0)
                .then(|| MonthlyBudget::decode(r))
                .transpose()?,
            tables: TablePatch::decode(r)?,
            lists: ListPatch::decode(r)?,
            events: (0..r.count()?)
                .map(|_| {
                    Ok(SyncEvent {
                        seq: r.var()?,
                        date: GameDate::new(i16::from_le_bytes(r.array()?), r.byte()?, r.byte()?)
                            .ok_or_else(invalid)?,
                        kind: augustus_core::EventKind::decode(r)?,
                    })
                })
                .collect::<Result<_>>()?,
        };
        if !r.bytes.is_empty() || flags > 7 {
            return Err(invalid());
        }
        Ok(delta)
    }
}
pub(super) fn raw_delta(
    dict: &WireDictionary,
    d: &AuthoritativeDelta,
    shared: Option<&mut PublicTickDelta>,
) -> Result<Vec<u8>> {
    let mut w = Writer::new(dict);
    w.shared = shared;
    d.encode(&mut w)?;
    Ok(w.bytes)
}
pub fn encode_delta(dict: &WireDictionary, d: &AuthoritativeDelta) -> Result<Vec<u8>> {
    compress(&raw_delta(dict, d, None)?, MAX_FRAME)
}
pub fn decode_delta(dict: &WireDictionary, data: &[u8]) -> Result<AuthoritativeDelta> {
    AuthoritativeDelta::decode(&mut Reader::new(dict, &expand(data, MAX_FRAME)?))
}
pub fn encode_baseline(dict: &WireDictionary, b: &AuthoritativeBaseline) -> Result<Vec<u8>> {
    let mut w = Writer::new(dict);
    w.bytes.extend((b.states.len() as u32).to_le_bytes());
    for row in b.states.chunks(4) {
        if row.iter().any(|&s| s > 2) {
            return Err(invalid());
        }
        w.bytes.push(row.iter().rev().fold(0, |a, s| a << 2 | s));
    }
    b.initial.encode(&mut w)?;
    compress(&w.bytes, MAX_BASELINE)
}
pub fn decode_baseline(dict: &WireDictionary, data: &[u8]) -> Result<AuthoritativeBaseline> {
    let raw = expand(data, MAX_BASELINE)?;
    let mut r = Reader::new(dict, &raw);
    let len = u32::from_le_bytes(r.array()?) as usize;
    if len > 65536 {
        return Err(invalid());
    }
    let states = r
        .take(len.div_ceil(4))?
        .iter()
        .flat_map(|b| (0..4).map(move |i| b >> (2 * i) & 3))
        .take(len)
        .collect();
    Ok(AuthoritativeBaseline {
        states,
        initial: AuthoritativeDelta::decode(&mut r)?,
    })
}
