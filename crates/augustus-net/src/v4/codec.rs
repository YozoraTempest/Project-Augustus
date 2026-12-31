// SPDX-License-Identifier: GPL-3.0-only

//! v4 field order is part of the wire format. Integers inside compressed
//! records are little endian. Outer frame lengths and cursors are big endian.
mod binary;
mod events;
mod extensions;
use super::invalid;
use augustus_core::{
    ActiveEstateAgenda, ActivePolicy, AnnexationProgress, CountryEstateSlot, CountryEstateState,
    DietAgendaOffer, DynamicCountryKind, DynamicCountryMeta, FaithBalance, FaithResourceKind,
    FaithResourceState, Fleet, FleetMission, GameDate, GovernmentHistory, GovernmentMechanicState,
    GovernmentPublic, GrantedPrivilege, HreReformTrack, Money, MonthlyBudget, ParliamentPhase,
    ParliamentState, PolicyState, PowerBalance, SeatVote, ShipCondition, ShipKind,
    TimedEstateModifier, TimedTask, UnitKind, Voyage, World, sync::*,
};
use binary::{Reader, Writer};
pub use extensions::ExtensionCatalog;
pub(super) use extensions::{SentExtensions, merge as merge_extensions};
use flate2::{Compression, Decompress, FlushDecompress, Status, write::DeflateEncoder};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::{Result, Write},
};

pub const MAX_BASELINE: usize = 256 << 20;
pub const MAX_FRAME: usize = 64 << 20;

#[derive(Default)]
struct DictionaryDomains {
    personalities: BTreeSet<String>,
    operation_ids: BTreeSet<u64>,
    extensions: ExtensionCatalog,
    countries: BTreeSet<String>,
    nodes: BTreeSet<String>,
    provinces: BTreeSet<u32>,
    issues: BTreeSet<String>,
    bribes: BTreeSet<String>,
}

pub struct WireDictionary {
    parliament: DictionaryDomains,
    names: Vec<String>,
    index: HashMap<String, u16>,
}
impl WireDictionary {
    fn domains(&self) -> &DictionaryDomains {
        &self.parliament
    }

    pub fn new(w: &World) -> Result<Self> {
        Self::with_extensions(
            w,
            ExtensionCatalog {
                regions: w.trade_company_rules().regions.keys().cloned().collect(),
                areas: w
                    .province_entries()
                    .filter_map(|(&id, _)| w.area_of(id).map(str::to_owned))
                    .collect(),
                investments: w
                    .trade_company_rules()
                    .investments
                    .keys()
                    .cloned()
                    .collect(),
                policies: w.trading_policy_rules().policies.keys().cloned().collect(),
            },
        )
    }

    pub fn with_extensions(w: &World, extensions: ExtensionCatalog) -> Result<Self> {
        let mut names: Vec<_> = w.country_tags().cloned().collect();
        let mut extra = BTreeSet::new();
        let script = w.script_catalog();
        extra.extend(script.leader_traits.entries.keys());
        extra.extend(script.ruler_personalities.entries.keys());
        extra.extend(script.mercenaries.templates.keys());
        extra.extend(w.building_definitions().keys());
        extra.extend(w.idea_rules().groups.keys());
        extra.extend(w.rebel_rules().types.keys());
        extra.extend(w.mission_catalog().missions.keys());
        let reserved: Vec<_> = (0..=74).map(|i| format!("C{i:02}")).collect();
        extra.extend(&reserved);
        for region in w.colony_rules().region_defs.values() {
            extra.insert(&region.id);
            extra.extend(region.names.iter().map(|rule| &rule.name_key));
        }
        for age in &w.age_rules().definitions {
            extra.insert(&age.id);
            extra.extend(age.objectives.iter().map(|o| &o.id));
            extra.extend(age.abilities.iter().map(|a| &a.id));
        }
        extra.extend(w.disaster_rules().definitions.iter().map(|d| &d.id));
        let estates = w.estate_rules();
        extra.extend(estates.definitions.iter().map(|d| &d.id));
        extra.extend(estates.privileges.values().map(|p| &p.id));
        extra.extend(estates.agendas.values().map(|a| &a.id));
        extra.extend(estates.crown_land.bonuses.iter().map(|b| &b.key));
        extra.extend(estates.crown_land.interactions.iter().map(|i| &i.id));
        extra.extend(w.trade_graph().nodes().keys());
        extra.extend(&extensions.regions);
        extra.extend(&extensions.areas);
        extra.extend(&extensions.investments);
        extra.extend(&extensions.policies);
        extra.extend(script.modifiers.keys());
        extra.extend(script.events.keys());
        extra.extend(script.decisions.keys());
        extra.extend(w.institution_rules().definitions.iter().map(|d| &d.id));
        let governments = w.government_rules();
        extra.extend(governments.governments.keys());
        for government in governments.governments.values() {
            extra.extend(government.tiers.iter().map(|tier| &tier.name));
            extra.extend(government.legacy_reforms.iter());
        }
        extra.extend(governments.reforms.keys());
        extra.extend(governments.pre_dharma_mapping.keys());
        extra.extend(
            governments
                .pre_dharma_mapping
                .values()
                .flat_map(|mapping| [&mapping.government, &mapping.legacy_government]),
        );
        for mechanic in governments.mechanics.values() {
            extra.insert(&mechanic.id);
            for power in &mechanic.powers {
                extra.insert(&power.id);
            }
            for interaction in &mechanic.interactions {
                extra.insert(&interaction.id);
                if let Some(token) = &interaction.cooldown_token {
                    extra.insert(token);
                }
            }
        }
        let hre = w.hre_rules();
        extra.extend(hre.nodlc_reforms.iter().map(|d| &d.id));
        extra.extend(hre.emperor_reforms.iter().map(|d| &d.id));
        let papacy = w.papacy_rules();
        extra.extend(papacy.actions.iter().map(|a| &a.id));
        extra.extend(papacy.golden_bulls.iter().map(|b| &b.id));
        for (_, p) in w.province_entries() {
            extra.extend(
                [&p.culture, &p.religion, &p.trade_good]
                    .into_iter()
                    .flatten(),
            );
        }
        extra.extend(script.faith_rules.features.keys());
        extra.extend(script.faith_rules.foci.keys());
        extra.extend(script.policy_rules.definitions.keys());
        extra.extend(script.policy_rules.disabled.keys());
        extra.extend(script.parliament_rules.issues.keys());
        extra.extend(script.parliament_rules.bribes.keys());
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
        let parliament = DictionaryDomains {
            personalities: script.ruler_personalities.entries.keys().cloned().collect(),
            operation_ids: BTreeSet::new(),
            extensions,
            countries: w.country_tags().chain(&reserved).cloned().collect(),
            nodes: w.trade_graph().nodes().keys().cloned().collect(),
            provinces: w.provinces().keys().copied().collect(),
            issues: script.parliament_rules.issues.keys().cloned().collect(),
            bribes: script.parliament_rules.bribes.keys().cloned().collect(),
        };
        Ok(Self {
            names,
            index,
            parliament,
        })
    }
}

pub fn compress(data: &[u8], limit: usize) -> Result<Vec<u8>> {
    if data.len() > limit {
        return Err(invalid());
    }
    let mut z = DeflateEncoder::new(Vec::new(), Compression::default());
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

fn write_date(w: &mut Writer, date: GameDate) {
    w.bytes.extend(date.year().to_le_bytes());
    w.bytes.extend([date.month(), date.day()]);
}

fn read_date(r: &mut Reader) -> Result<GameDate> {
    let year = i16::from_le_bytes(r.array()?);
    let month = r.byte()?;
    let day = r.byte()?;
    GameDate::new(year, month, day).ok_or_else(invalid)
}

fn write_signed(w: &mut Writer, value: i64) {
    let zigzag = ((value as u64) << 1) ^ ((value >> 63) as u64);
    w.var(zigzag);
}

fn read_signed(r: &mut Reader) -> Result<i64> {
    let zigzag = r.var()?;
    Ok(((zigzag >> 1) as i64) ^ -((zigzag & 1) as i64))
}

fn read_u32(r: &mut Reader) -> Result<u32> {
    u32::try_from(r.var()?).map_err(|_| invalid())
}

const MAX_ESTATE_SLOTS: usize = 64;
const MAX_ESTATE_PRIVILEGES: usize = 32;
const MAX_ESTATE_TIMED_MODIFIERS: usize = 256;
const MAX_ESTATE_OFFERS: usize = 32;
const MAX_ESTATE_COOLDOWNS: usize = 256;
const MAX_SYNC_COLLECTION: usize = 4096;
const MAX_GOVERNMENT_SLOTS: usize = 64;

fn bounded_count(r: &mut Reader, max: usize) -> Result<usize> {
    let count = r.count()?;
    if count > max {
        return Err(invalid());
    }
    Ok(count)
}

fn write_bool(w: &mut Writer, value: bool) {
    w.bytes.push(u8::from(value));
}

fn read_bool(r: &mut Reader) -> Result<bool> {
    match r.byte()? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(invalid()),
    }
}

fn write_optional_name(w: &mut Writer, value: &Option<String>) {
    match value {
        Some(name) => {
            write_bool(w, true);
            w.name(name);
        }
        None => write_bool(w, false),
    }
}

fn read_optional_name(r: &mut Reader) -> Result<Option<String>> {
    Ok(if read_bool(r)? { Some(r.name()?) } else { None })
}

fn write_optional_date(w: &mut Writer, value: Option<GameDate>) {
    match value {
        Some(date) => {
            write_bool(w, true);
            write_date(w, date);
        }
        None => write_bool(w, false),
    }
}

fn read_optional_date(r: &mut Reader) -> Result<Option<GameDate>> {
    Ok(if read_bool(r)? {
        Some(read_date(r)?)
    } else {
        None
    })
}

fn write_optional_government(w: &mut Writer, value: &Option<GovernmentPublic>) -> Result<()> {
    match value {
        Some(government) => {
            write_bool(w, true);
            government.encode(w)?;
        }
        None => write_bool(w, false),
    }
    Ok(())
}

fn read_optional_government(r: &mut Reader) -> Result<Option<GovernmentPublic>> {
    Ok(if read_bool(r)? {
        Some(GovernmentPublic::decode(r)?)
    } else {
        None
    })
}

fn write_name_set(w: &mut Writer, set: &BTreeSet<String>) -> Result<()> {
    if set.len() > MAX_SYNC_COLLECTION {
        return Err(invalid());
    }
    w.var(set.len() as u64);
    for name in set {
        w.name(name);
    }
    Ok(())
}

fn read_name_set(r: &mut Reader) -> Result<BTreeSet<String>> {
    let mut set = BTreeSet::new();
    for _ in 0..bounded_count(r, MAX_SYNC_COLLECTION)? {
        if !set.insert(r.name()?) {
            return Err(invalid());
        }
    }
    Ok(set)
}

impl Record for GovernmentPublic {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        if self.slots.len() > MAX_GOVERNMENT_SLOTS {
            return Err(invalid());
        }
        w.name(&self.kind);
        w.bytes.push(self.base_rank);
        let occupied = self.slots.iter().filter(|slot| slot.is_some()).count();
        w.var(self.slots.len() as u64);
        w.var(occupied as u64);
        for (index, slot) in self.slots.iter().enumerate() {
            if let Some(id) = slot {
                w.var(index as u64);
                w.name(id);
            }
        }
        write_optional_name(w, &self.legacy);
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        let kind = r.name()?;
        let base_rank = r.byte()?;
        let slots_len = bounded_count(r, MAX_GOVERNMENT_SLOTS)?;
        let occupied = bounded_count(r, MAX_GOVERNMENT_SLOTS)?;
        if occupied > slots_len {
            return Err(invalid());
        }
        let mut slots = vec![None; slots_len];
        let mut previous = None;
        for _ in 0..occupied {
            let index = usize::try_from(r.var()?).map_err(|_| invalid())?;
            if index >= slots_len || previous.is_some_and(|prior| index <= prior) {
                return Err(invalid());
            }
            previous = Some(index);
            slots[index] = Some(r.name()?);
        }
        let legacy = read_optional_name(r)?;
        Ok(Self {
            kind,
            base_rank,
            slots,
            legacy,
        })
    }
}

impl Record for GovernmentHistory {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        write_name_set(w, &self.ever)?;
        write_name_set(w, &self.unlocked)?;
        write_name_set(w, &self.opened)?;
        write_signed(w, self.remainder);
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        Ok(Self {
            ever: read_name_set(r)?,
            unlocked: read_name_set(r)?,
            opened: read_name_set(r)?,
            remainder: read_signed(r)?,
        })
    }
}

impl Record for PowerBalance {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        write_signed(w, self.value_milli);
        write_signed(w, i64::from(self.remainder_micro));
        write_bool(w, self.frozen);
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        Ok(Self {
            value_milli: read_signed(r)?,
            remainder_micro: i16::try_from(read_signed(r)?).map_err(|_| invalid())?,
            frozen: read_bool(r)?,
        })
    }
}

impl Record for GovernmentMechanicState {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        if self.powers.len() > MAX_SYNC_COLLECTION || self.cooldowns.len() > MAX_SYNC_COLLECTION {
            return Err(invalid());
        }
        w.var(self.interaction_serial);
        w.var(self.powers.len() as u64);
        for (mechanic, powers) in &self.powers {
            if powers.is_empty() || powers.len() > MAX_SYNC_COLLECTION {
                return Err(invalid());
            }
            w.name(mechanic);
            w.var(powers.len() as u64);
            for (power, balance) in powers {
                w.name(power);
                balance.encode(w)?;
            }
        }
        w.var(self.cooldowns.len() as u64);
        for (token, ready_on) in &self.cooldowns {
            w.name(token);
            write_date(w, *ready_on);
        }
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        let interaction_serial = r.var()?;
        let mut powers = BTreeMap::new();
        for _ in 0..bounded_count(r, MAX_SYNC_COLLECTION)? {
            let mechanic = r.name()?;
            let count = bounded_count(r, MAX_SYNC_COLLECTION)?;
            if count == 0 {
                return Err(invalid());
            }
            let mut rows = BTreeMap::new();
            for _ in 0..count {
                let power = r.name()?;
                let balance = PowerBalance::decode(r)?;
                if rows.insert(power, balance).is_some() {
                    return Err(invalid());
                }
            }
            if powers.insert(mechanic, rows).is_some() {
                return Err(invalid());
            }
        }
        let mut cooldowns = BTreeMap::new();
        for _ in 0..bounded_count(r, MAX_SYNC_COLLECTION)? {
            let token = r.name()?;
            let ready_on = read_date(r)?;
            if cooldowns.insert(token, ready_on).is_some() {
                return Err(invalid());
            }
        }
        Ok(Self {
            powers,
            cooldowns,
            interaction_serial,
        })
    }
}

fn faith_balance_tag(kind: FaithResourceKind) -> u8 {
    match kind {
        FaithResourceKind::Piety => 1,
        FaithResourceKind::Karma => 2,
        FaithResourceKind::Harmony => 3,
        FaithResourceKind::Fervor => 4,
        FaithResourceKind::ChurchPower => 5,
    }
}

impl Record for FaithResourceState {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        w.var(self.revision());
        if let Some(level) = self.isolation_level() {
            if self.revision() == 0
                || self.doom_twelfths().is_some()
                || self.balance().is_some()
                || !self.active_foci().is_empty()
            {
                return Err(invalid());
            }
            w.bytes.push(7);
            w.var(level.into());
        } else if let Some(value) = self.doom_twelfths() {
            if self.balance().is_some()
                || !self.active_foci().is_empty()
                || Self::new_doom(self.revision(), value).is_none()
            {
                return Err(invalid());
            }
            w.bytes.push(6);
            w.var(value as u64);
        } else {
            match self.balance() {
                Some(balance) => {
                    w.bytes.push(faith_balance_tag(balance.kind()));
                    write_signed(w, balance.micro());
                }
                None => w.bytes.push(0),
            }
        }
        if self.active_foci().len() > MAX_SYNC_COLLECTION {
            return Err(invalid());
        }
        w.var(self.active_foci().len() as u64);
        for id in self.active_foci() {
            w.name(id);
        }
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        let revision = r.var()?;
        let balance = match r.byte()? {
            7 => {
                let level = read_canonical_var(r)?.try_into().map_err(|_| invalid())?;
                if read_canonical_var(r)? != 0 {
                    return Err(invalid());
                }
                return Self::new_isolation(revision, level).ok_or_else(invalid);
            }
            6 => {
                let value = read_canonical_var(r)?.try_into().map_err(|_| invalid())?;
                if read_canonical_var(r)? != 0 {
                    return Err(invalid());
                }
                return Self::new_doom(revision, value).ok_or_else(invalid);
            }
            0 => None,
            tag @ 1..=5 => {
                let kind = FaithResourceKind::ALL[(tag as usize) - 1];
                Some(FaithBalance::new(kind, read_signed(r)?))
            }
            _ => return Err(invalid()),
        };
        let mut active_foci = BTreeSet::new();
        let mut previous: Option<String> = None;
        for _ in 0..bounded_count(r, MAX_SYNC_COLLECTION)? {
            let id = r.name()?;
            if let Some(previous) = &previous
                && id <= *previous
            {
                return Err(invalid());
            }
            previous = Some(id.clone());
            active_foci.insert(id);
        }
        Ok(Self::new(revision, balance, active_foci))
    }
}

/// 政策记录使用规范 varint：拒绝过长编码、截断与 64 位溢出。
fn read_canonical_var(r: &mut Reader) -> Result<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = r.byte()?;
        if shift == 63 && byte > 1 {
            return Err(invalid());
        }
        value |= u64::from(byte & 127) << shift;
        if byte < 128 {
            if shift > 0 && byte == 0 {
                return Err(invalid());
            }
            return Ok(value);
        }
    }
    Err(invalid())
}

impl Record for ParliamentState {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        use ParliamentPhase::*;
        let domain = &w.dict.parliament;
        if self.seats.len() > MAX_SYNC_COLLECTION || !self.seats.is_subset(&domain.provinces) {
            return Err(invalid());
        }
        w.var(self.revision);
        w.var(self.seats.len() as u64);
        for id in &self.seats {
            w.var((*id).into())
        }
        let name = |w: &mut Writer, id: &str, allowed: &BTreeSet<String>| {
            if !allowed.contains(id) {
                return Err(invalid());
            }
            w.name(id);
            Ok(())
        };
        match &self.phase {
            Idle => w.bytes.push(0),
            Offered { drawn_on, issues } => {
                if issues.is_empty()
                    || issues.len() > MAX_SYNC_COLLECTION
                    || issues.iter().collect::<BTreeSet<_>>().len() != issues.len()
                {
                    return Err(invalid());
                }
                w.bytes.push(1);
                write_date(w, *drawn_on);
                w.var(issues.len() as u64);
                for id in issues {
                    name(w, id, &domain.issues)?;
                }
            }
            Debating {
                issue_id,
                started_on,
                votes,
            } => {
                if !votes.keys().eq(self.seats.iter()) {
                    return Err(invalid());
                }
                w.bytes.push(2);
                name(w, issue_id, &domain.issues)?;
                write_date(w, *started_on);
                for vote in votes.values() {
                    match vote {
                        SeatVote::Opposed { bribe_id: None } => w.bytes.push(0),
                        SeatVote::Backing => w.bytes.push(1),
                        SeatVote::Opposed { bribe_id: Some(id) } => {
                            w.bytes.push(2);
                            name(w, id, &domain.bribes)?;
                        }
                    }
                }
            }
            Enacted {
                issue_id,
                passed_on,
                until,
            } => {
                w.bytes.push(3);
                name(w, issue_id, &domain.issues)?;
                write_date(w, *passed_on);
                write_date(w, *until);
            }
        }
        Ok(())
    }
    fn decode(r: &mut Reader) -> Result<Self> {
        use ParliamentPhase::*;
        let domain = &r.dict.parliament;
        let name = |r: &mut Reader, allowed: &BTreeSet<String>| {
            let id = r.dictionary_name()?;
            if !allowed.contains(&id) {
                return Err(invalid());
            }
            Ok(id)
        };
        let revision = read_canonical_var(r)?;
        let count = usize::try_from(read_canonical_var(r)?).map_err(|_| invalid())?;
        if count > MAX_SYNC_COLLECTION || count > r.bytes.len() || count > domain.provinces.len() {
            return Err(invalid());
        }
        let mut seats = BTreeSet::new();
        for _ in 0..count {
            let id = u32::try_from(read_canonical_var(r)?).map_err(|_| invalid())?;
            if seats.last().is_some_and(|prev| *prev >= id) || !domain.provinces.contains(&id) {
                return Err(invalid());
            }
            seats.insert(id);
        }
        let phase = match r.byte()? {
            0 => Idle,
            1 => {
                let drawn_on = read_date(r)?;
                let n = usize::try_from(read_canonical_var(r)?).map_err(|_| invalid())?;
                if n == 0
                    || n > MAX_SYNC_COLLECTION
                    || n > domain.issues.len()
                    || n > r.bytes.len() / 2
                {
                    return Err(invalid());
                }
                let mut issues = Vec::with_capacity(n);
                let mut seen = BTreeSet::new();
                for _ in 0..n {
                    let id = name(r, &domain.issues)?;
                    if !seen.insert(id.clone()) {
                        return Err(invalid());
                    }
                    issues.push(id);
                }
                Offered { drawn_on, issues }
            }
            2 => {
                let issue_id = name(r, &domain.issues)?;
                let started_on = read_date(r)?;
                if seats.len() > r.bytes.len() {
                    return Err(invalid());
                }
                let mut votes = BTreeMap::new();
                for &id in &seats {
                    let vote = match r.byte()? {
                        0 => SeatVote::Opposed { bribe_id: None },
                        1 => SeatVote::Backing,
                        2 => SeatVote::Opposed {
                            bribe_id: Some(name(r, &domain.bribes)?),
                        },
                        _ => return Err(invalid()),
                    };
                    votes.insert(id, vote);
                }
                Debating {
                    issue_id,
                    started_on,
                    votes,
                }
            }
            3 => Enacted {
                issue_id: name(r, &domain.issues)?,
                passed_on: read_date(r)?,
                until: read_date(r)?,
            },
            _ => return Err(invalid()),
        };
        Ok(Self {
            revision,
            seats,
            phase,
        })
    }
}

impl Record for PolicyState {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        if self.active().len() > MAX_SYNC_COLLECTION {
            return Err(invalid());
        }
        w.var(self.revision());
        w.var(self.active().len() as u64);
        for (id, active) in self.active() {
            w.name(id);
            write_date(w, active.started_on());
        }
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        let revision = read_canonical_var(r)?;
        let count = usize::try_from(read_canonical_var(r)?).map_err(|_| invalid())?;
        if count > MAX_SYNC_COLLECTION || count > r.bytes.len() {
            return Err(invalid());
        }
        let mut active = BTreeMap::new();
        let mut previous: Option<String> = None;
        for _ in 0..count {
            let id = r.name()?;
            if let Some(previous) = &previous
                && id <= *previous
            {
                return Err(invalid());
            }
            let started_on = read_date(r)?;
            previous = Some(id.clone());
            active.insert(id, ActivePolicy::new(started_on));
        }
        Ok(Self::new(revision, active))
    }
}

fn write_optional_government_history(
    w: &mut Writer,
    value: &Option<GovernmentHistory>,
) -> Result<()> {
    match value {
        Some(history) => {
            write_bool(w, true);
            history.encode(w)?;
        }
        None => write_bool(w, false),
    }
    Ok(())
}

fn read_optional_government_history(r: &mut Reader) -> Result<Option<GovernmentHistory>> {
    Ok(if read_bool(r)? {
        Some(GovernmentHistory::decode(r)?)
    } else {
        None
    })
}

impl Record for OwnPapacySync {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        w.var(u64::from(self.influence_milli));
        write_optional_date(w, self.bought_indulgence_until);
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        Ok(Self {
            influence_milli: read_u32(r)?,
            bought_indulgence_until: read_optional_date(r)?,
        })
    }
}

impl Record for HreSyncState {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        write_bool(w, self.dissolved);
        write_optional_name(w, &self.emperor);
        write_signed(w, i64::from(self.authority_milli));
        w.bytes.push(match self.reform_track {
            HreReformTrack::Standard => 0,
            HreReformTrack::Emperor => 1,
        });
        w.var(self.enacted_reforms.len() as u64);
        for reform in &self.enacted_reforms {
            w.name(reform);
        }
        w.var(self.electors.len() as u64);
        for tag in &self.electors {
            w.name(tag);
        }
        w.var(self.elector_votes.len() as u64);
        for (elector, candidate) in &self.elector_votes {
            w.name(elector);
            w.name(candidate);
        }
        w.var(self.vote_cooldowns.len() as u64);
        for (tag, until) in &self.vote_cooldowns {
            w.name(tag);
            write_date(w, *until);
        }
        w.var(self.free_cities.len() as u64);
        for tag in &self.free_cities {
            w.name(tag);
        }
        w.name(&self.dominant_religion);
        write_bool(w, self.religion_locked);
        write_bool(w, self.religion_treaty);
        write_bool(w, self.internal_peace);
        write_bool(w, self.inheritable);
        w.var(self.catholic_league.len() as u64);
        for tag in &self.catholic_league {
            w.name(tag);
        }
        w.var(self.protestant_league.len() as u64);
        for tag in &self.protestant_league {
            w.name(tag);
        }
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        let dissolved = read_bool(r)?;
        let emperor = read_optional_name(r)?;
        let authority_milli = i32::try_from(read_signed(r)?).map_err(|_| invalid())?;
        let reform_track = match r.byte()? {
            0 => HreReformTrack::Standard,
            1 => HreReformTrack::Emperor,
            _ => return Err(invalid()),
        };
        let mut enacted_reforms = Vec::new();
        for _ in 0..bounded_count(r, MAX_SYNC_COLLECTION)? {
            enacted_reforms.push(r.name()?);
        }
        let mut electors = BTreeSet::new();
        for _ in 0..bounded_count(r, MAX_SYNC_COLLECTION)? {
            electors.insert(r.name()?);
        }
        let mut elector_votes = BTreeMap::new();
        for _ in 0..bounded_count(r, MAX_SYNC_COLLECTION)? {
            elector_votes.insert(r.name()?, r.name()?);
        }
        let mut vote_cooldowns = BTreeMap::new();
        for _ in 0..bounded_count(r, MAX_SYNC_COLLECTION)? {
            vote_cooldowns.insert(r.name()?, read_date(r)?);
        }
        let mut free_cities = BTreeSet::new();
        for _ in 0..bounded_count(r, MAX_SYNC_COLLECTION)? {
            free_cities.insert(r.name()?);
        }
        let dominant_religion = r.name()?;
        let religion_locked = read_bool(r)?;
        let religion_treaty = read_bool(r)?;
        let internal_peace = read_bool(r)?;
        let inheritable = read_bool(r)?;
        let mut catholic_league = BTreeSet::new();
        for _ in 0..bounded_count(r, MAX_SYNC_COLLECTION)? {
            catholic_league.insert(r.name()?);
        }
        let mut protestant_league = BTreeSet::new();
        for _ in 0..bounded_count(r, MAX_SYNC_COLLECTION)? {
            protestant_league.insert(r.name()?);
        }
        Ok(Self {
            dissolved,
            emperor,
            authority_milli,
            reform_track,
            enacted_reforms,
            electors,
            elector_votes,
            vote_cooldowns,
            free_cities,
            dominant_religion,
            religion_locked,
            religion_treaty,
            internal_peace,
            inheritable,
            catholic_league,
            protestant_league,
        })
    }
}

impl Record for PapacySyncState {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        w.name(&self.papal_tag);
        write_optional_name(w, &self.controller);
        amount(w, self.curia_treasury);
        w.var(u64::from(self.reform_desire_milli));
        w.var(u64::from(self.reform_desire_scale_permille));
        write_optional_date(w, self.protestant_enabled_on);
        write_optional_name(w, &self.active_golden_bull);
        write_optional_name(w, &self.crusade_target);
        write_optional_date(w, self.crusade_until);
        w.var(self.excommunicated.len() as u64);
        for (tag, until) in &self.excommunicated {
            w.name(tag);
            write_date(w, *until);
        }
        w.var(self.cardinal_provinces.len() as u64);
        for &id in &self.cardinal_provinces {
            w.var(u64::from(id));
        }
        w.var(self.reformation_centers.len() as u64);
        for (&id, religion) in &self.reformation_centers {
            w.var(u64::from(id));
            w.name(religion);
        }
        w.var(self.invested_by_country.len() as u64);
        for (tag, invested) in &self.invested_by_country {
            w.name(tag);
            w.var(u64::from(*invested));
        }
        write_bool(w, self.own.is_some());
        if let Some(own) = &self.own {
            own.encode(w)?;
        }
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        let papal_tag = r.name()?;
        let controller = read_optional_name(r)?;
        let curia_treasury = read_amount(r)?;
        let reform_desire_milli = read_u32(r)?;
        let reform_desire_scale_permille = read_u32(r)?;
        let protestant_enabled_on = read_optional_date(r)?;
        let active_golden_bull = read_optional_name(r)?;
        let crusade_target = read_optional_name(r)?;
        let crusade_until = read_optional_date(r)?;
        let mut excommunicated = BTreeMap::new();
        for _ in 0..bounded_count(r, MAX_SYNC_COLLECTION)? {
            excommunicated.insert(r.name()?, read_date(r)?);
        }
        let mut cardinal_provinces = BTreeSet::new();
        for _ in 0..bounded_count(r, MAX_SYNC_COLLECTION)? {
            cardinal_provinces.insert(read_u32(r)?);
        }
        let mut reformation_centers = BTreeMap::new();
        for _ in 0..bounded_count(r, MAX_SYNC_COLLECTION)? {
            reformation_centers.insert(read_u32(r)?, r.name()?);
        }
        let mut invested_by_country = BTreeMap::new();
        for _ in 0..bounded_count(r, MAX_SYNC_COLLECTION)? {
            invested_by_country.insert(r.name()?, read_u32(r)?);
        }
        let own = if read_bool(r)? {
            Some(OwnPapacySync::decode(r)?)
        } else {
            None
        };
        Ok(Self {
            papal_tag,
            controller,
            curia_treasury,
            reform_desire_milli,
            reform_desire_scale_permille,
            protestant_enabled_on,
            active_golden_bull,
            crusade_target,
            crusade_until,
            excommunicated,
            cardinal_provinces,
            reformation_centers,
            invested_by_country,
            own,
        })
    }
}

impl Record for GrantedPrivilege {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        w.name(&self.id);
        write_date(w, self.granted_on);
        match self.cooldown_until {
            Some(until) => {
                w.bytes.push(1);
                write_date(w, until);
            }
            None => w.bytes.push(0),
        }
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        let id = r.name()?;
        let granted_on = read_date(r)?;
        let cooldown_until = match r.byte()? {
            0 => None,
            1 => Some(read_date(r)?),
            _ => return Err(invalid()),
        };
        Ok(Self {
            id,
            granted_on,
            cooldown_until,
        })
    }
}

impl Record for TimedEstateModifier {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        w.name(&self.desc_key);
        write_signed(w, i64::from(self.value_milli));
        write_date(w, self.expires_on);
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        let desc_key = r.name()?;
        let value_milli = i32::try_from(read_signed(r)?).map_err(|_| invalid())?;
        let expires_on = read_date(r)?;
        Ok(Self {
            desc_key,
            value_milli,
            expires_on,
        })
    }
}

impl Record for ActiveEstateAgenda {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        w.name(&self.estate_id);
        w.name(&self.agenda_id);
        write_date(w, self.started_on);
        write_date(w, self.expires_on);
        match self.target_province {
            Some(id) => {
                w.bytes.push(1);
                w.var(u64::from(id));
            }
            None => w.bytes.push(0),
        }
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        let estate_id = r.name()?;
        let agenda_id = r.name()?;
        let started_on = read_date(r)?;
        let expires_on = read_date(r)?;
        let target_province = match r.byte()? {
            0 => None,
            1 => Some(read_u32(r)?),
            _ => return Err(invalid()),
        };
        Ok(Self {
            estate_id,
            agenda_id,
            started_on,
            expires_on,
            target_province,
        })
    }
}

impl Record for DietAgendaOffer {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        w.name(&self.estate_id);
        w.name(&self.agenda_id);
        match self.target_province {
            Some(id) => {
                w.bytes.push(1);
                w.var(u64::from(id));
            }
            None => w.bytes.push(0),
        }
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        let estate_id = r.name()?;
        let agenda_id = r.name()?;
        let target_province = match r.byte()? {
            0 => None,
            1 => Some(read_u32(r)?),
            _ => return Err(invalid()),
        };
        Ok(Self {
            estate_id,
            agenda_id,
            target_province,
        })
    }
}

impl Record for CountryEstateSlot {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        w.var(u64::from(self.loyalty_milli));
        w.var(u64::from(self.land_share_milli));
        w.var(self.privileges.len() as u64);
        for privilege in &self.privileges {
            privilege.encode(w)?;
        }
        w.var(self.influence_modifiers.len() as u64);
        for modifier in &self.influence_modifiers {
            modifier.encode(w)?;
        }
        w.var(self.loyalty_modifiers.len() as u64);
        for modifier in &self.loyalty_modifiers {
            modifier.encode(w)?;
        }
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        let loyalty_milli = read_u32(r)?;
        let land_share_milli = read_u32(r)?;
        let mut privileges = Vec::new();
        for _ in 0..bounded_count(r, MAX_ESTATE_PRIVILEGES)? {
            privileges.push(GrantedPrivilege::decode(r)?);
        }
        let mut influence_modifiers = Vec::new();
        for _ in 0..bounded_count(r, MAX_ESTATE_TIMED_MODIFIERS)? {
            influence_modifiers.push(TimedEstateModifier::decode(r)?);
        }
        let mut loyalty_modifiers = Vec::new();
        for _ in 0..bounded_count(r, MAX_ESTATE_TIMED_MODIFIERS)? {
            loyalty_modifiers.push(TimedEstateModifier::decode(r)?);
        }
        Ok(Self {
            loyalty_milli,
            land_share_milli,
            privileges,
            influence_modifiers,
            loyalty_modifiers,
        })
    }
}

impl Record for CountryEstateState {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        w.var(u64::from(self.crown_land_milli));
        w.var(self.slots.len() as u64);
        for (estate_id, slot) in &self.slots {
            w.name(estate_id);
            slot.encode(w)?;
        }
        match &self.active_agenda {
            Some(agenda) => {
                w.bytes.push(1);
                agenda.encode(w)?;
            }
            None => w.bytes.push(0),
        }
        w.var(self.pending_diet_offers.len() as u64);
        for offer in &self.pending_diet_offers {
            offer.encode(w)?;
        }
        w.var(self.interaction_cooldowns.len() as u64);
        for (id, ready) in &self.interaction_cooldowns {
            w.name(id);
            write_date(w, *ready);
        }
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        let crown_land_milli = read_u32(r)?;
        let mut slots = BTreeMap::new();
        for _ in 0..bounded_count(r, MAX_ESTATE_SLOTS)? {
            let estate_id = r.name()?;
            slots.insert(estate_id, CountryEstateSlot::decode(r)?);
        }
        let active_agenda = match r.byte()? {
            0 => None,
            1 => Some(ActiveEstateAgenda::decode(r)?),
            _ => return Err(invalid()),
        };
        let mut pending_diet_offers = Vec::new();
        for _ in 0..bounded_count(r, MAX_ESTATE_OFFERS)? {
            pending_diet_offers.push(DietAgendaOffer::decode(r)?);
        }
        let mut interaction_cooldowns = BTreeMap::new();
        for _ in 0..bounded_count(r, MAX_ESTATE_COOLDOWNS)? {
            let id = r.name()?;
            interaction_cooldowns.insert(id, read_date(r)?);
        }
        Ok(Self {
            crown_land_milli,
            slots,
            active_agenda,
            pending_diet_offers,
            interaction_cooldowns,
        })
    }
}

impl Record for FleetMission {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        match self {
            Self::Privateer { node_id } => {
                w.bytes.push(1);
                w.name(node_id);
            }
            Self::ProtectTrade { node_id } => {
                w.bytes.push(0);
                w.name(node_id);
            }
        }
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        match r.byte()? {
            1 => Ok(Self::Privateer { node_id: r.name()? }),
            0 => Ok(Self::ProtectTrade { node_id: r.name()? }),
            _ => Err(invalid()),
        }
    }
}

fn write_optional_estate_state(w: &mut Writer, state: &Option<CountryEstateState>) -> Result<()> {
    match state {
        Some(state) => {
            w.bytes.push(1);
            state.encode(w)
        }
        None => {
            w.bytes.push(0);
            Ok(())
        }
    }
}

fn read_optional_estate_state(r: &mut Reader) -> Result<Option<CountryEstateState>> {
    match r.byte()? {
        0 => Ok(None),
        1 => Ok(Some(CountryEstateState::decode(r)?)),
        _ => Err(invalid()),
    }
}

fn write_optional_fleet(w: &mut Writer, fleet: &Option<Fleet>) -> Result<()> {
    match fleet {
        Some(fleet) => {
            w.bytes.push(1);
            fleet.encode(w)
        }
        None => {
            w.bytes.push(0);
            Ok(())
        }
    }
}

fn read_optional_fleet(r: &mut Reader) -> Result<Option<Fleet>> {
    match r.byte()? {
        0 => Ok(None),
        1 => Ok(Some(Fleet::decode(r)?)),
        _ => Err(invalid()),
    }
}

impl Record for Voyage {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        w.var(self.path.len() as u64);
        for &id in &self.path {
            w.var(u64::from(id));
        }
        write_date(w, self.leg.started_on);
        write_date(w, self.leg.completes_on);
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        let mut path = Vec::new();
        for _ in 0..r.count()? {
            path.push(read_u32(r)?);
        }
        let started_on = read_date(r)?;
        let completes_on = read_date(r)?;
        Ok(Self {
            path,
            leg: TimedTask {
                started_on,
                completes_on,
            },
        })
    }
}

impl Record for Fleet {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        match &self.mission {
            Some(mission) => {
                w.bytes.push(1);
                mission.encode(w)?;
            }
            None => w.bytes.push(0),
        }
        w.name(&self.country);
        w.var(u64::from(self.province));
        w.var(self.ships.len() as u64);
        for (&id, model) in &self.ships {
            w.var(u64::from(id));
            w.name(model);
        }
        match &self.movement {
            Some(voyage) => {
                w.bytes.push(1);
                voyage.encode(w)?;
            }
            None => w.bytes.push(0),
        }
        w.var(self.condition.len() as u64);
        for (&id, condition) in &self.condition {
            w.var(u64::from(id));
            w.var(u64::from(condition.hull));
            w.var(u64::from(condition.morale));
        }
        w.bytes.push(
            u8::from(self.retreating)
                | (u8::from(self.explorer) << 1)
                | (u8::from(self.admiral.is_some()) << 2)
                | (u8::from(!self.flagships.is_empty()) << 3),
        );
        if let Some(id) = self.admiral {
            if id == 0 {
                return Err(invalid());
            }
            w.var(u64::from(id));
        }
        if !self.flagships.is_empty() {
            w.var(self.flagships.len() as u64);
            for (&key, origin) in &self.flagships {
                w.var(u64::from(key));
                w.name(origin);
            }
        }
        Ok(())
    }
    fn decode(r: &mut Reader) -> Result<Self> {
        let mission = match r.byte()? {
            0 => None,
            1 => Some(FleetMission::decode(r)?),
            _ => return Err(invalid()),
        };
        let country = r.name()?;
        let province = read_u32(r)?;
        let mut ships = BTreeMap::new();
        for _ in 0..r.count()? {
            let id = read_u32(r)?;
            ships.insert(id, r.name()?);
        }
        let movement = match r.byte()? {
            0 => None,
            1 => Some(Voyage::decode(r)?),
            _ => return Err(invalid()),
        };
        let mut condition = BTreeMap::new();
        for _ in 0..r.count()? {
            let id = read_u32(r)?;
            let hull = read_u32(r)?;
            let morale = read_u32(r)?;
            condition.insert(id, ShipCondition { hull, morale });
        }
        let state = r.byte()?;
        if state & !0b1111 != 0 {
            return Err(invalid());
        }
        let admiral = if state & 4 != 0 {
            let id = u32::try_from(read_canonical_var(r)?).map_err(|_| invalid())?;
            if id == 0 {
                return Err(invalid());
            }
            Some(id)
        } else {
            None
        };
        let mut flagships = BTreeMap::new();
        if state & 8 != 0 {
            let n = r.count()?;
            if n == 0 || n > ships.len() {
                return Err(invalid());
            }
            for _ in 0..n {
                let key = read_u32(r)?;
                let origin = r.name()?;
                if !ships.contains_key(&key)
                    || origin.is_empty()
                    || flagships.insert(key, origin).is_some()
                {
                    return Err(invalid());
                }
            }
        }
        Ok(Self {
            flagships,
            mission,
            country,
            province,
            ships,
            movement,
            condition,
            retreating: state & 1 != 0,
            admiral,
            explorer: state & 2 != 0,
        })
    }
}

impl Record for DynamicCountryMeta {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        let DynamicCountryKind::ColonialNation = self.kind;
        w.name(&self.parent_tag);
        w.name(&self.colonial_region);
        w.bytes.extend(self.color_rgb);
        w.name(&self.name_key);
        write_date(w, self.founded_on);
        Ok(())
    }
    fn decode(r: &mut Reader) -> Result<Self> {
        Ok(Self {
            kind: DynamicCountryKind::ColonialNation,
            parent_tag: r.name()?,
            colonial_region: r.name()?,
            color_rgb: r.array()?,
            name_key: r.name()?,
            founded_on: read_date(r)?,
        })
    }
}

impl Record for AnnexationProgress {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        w.name(&self.overlord);
        write_date(w, self.started_on);
        w.var(self.progress_dip_milli.into());
        w.var(self.total_dip_milli.into());
        write_bool(w, self.paused);
        Ok(())
    }
    fn decode(r: &mut Reader) -> Result<Self> {
        Ok(Self {
            overlord: r.name()?,
            started_on: read_date(r)?,
            progress_dip_milli: read_u32(r)?,
            total_dip_milli: read_u32(r)?,
            paused: read_bool(r)?,
        })
    }
}

fn write_tagged<T: Record>(w: &mut Writer, entries: &BTreeMap<String, T>) -> Result<()> {
    w.var(entries.len() as u64);
    for (tag, value) in entries {
        w.name(tag);
        value.encode(w)?;
    }
    Ok(())
}
fn read_tagged<T: Record>(r: &mut Reader) -> Result<BTreeMap<String, T>> {
    (0..bounded_count(r, MAX_SYNC_COLLECTION)?)
        .map(|_| Ok((r.name()?, T::decode(r)?)))
        .collect()
}
macro_rules! field_value_write {
    (dynamic_countries,$w:expr,$v:expr) => {
        write_tagged($w, $v)?
    };
    (own_annexations,$w:expr,$v:expr) => {
        write_tagged($w, $v)?
    };
    (own_estates, $w:expr, $v:expr) => {
        write_optional_estate_state($w, $v)?
    };
    (hre_state, $w:expr, $v:expr) => {
        $v.encode($w)?
    };
    (papacy_state, $w:expr, $v:expr) => {
        $v.encode($w)?
    };
    (government, $w:expr, $v:expr) => {
        write_optional_government($w, $v)?
    };
    (own_government_history, $w:expr, $v:expr) => {
        write_optional_government_history($w, $v)?
    };
    (government_mechanics, $w:expr, $v:expr) => {
        $v.encode($w)?
    };
    (faith_resources, $w:expr, $v:expr) => {
        $v.encode($w)?
    };
    (parliament, $w:expr, $v:expr) => {
        $v.encode($w)?
    };
    (policies, $w:expr, $v:expr) => {
        $v.encode($w)?
    };
    ($key:ident, $w:expr, $v:expr) => {
        $w.field($v)?
    };
}

macro_rules! field_value_read {
    (dynamic_countries,$r:expr) => {
        read_tagged($r)?
    };
    (own_annexations,$r:expr) => {
        read_tagged($r)?
    };
    (own_estates, $r:expr) => {
        read_optional_estate_state($r)?
    };
    (hre_state, $r:expr) => {
        HreSyncState::decode($r)?
    };
    (papacy_state, $r:expr) => {
        PapacySyncState::decode($r)?
    };
    (government, $r:expr) => {
        read_optional_government($r)?
    };
    (own_government_history, $r:expr) => {
        read_optional_government_history($r)?
    };
    (government_mechanics, $r:expr) => {
        GovernmentMechanicState::decode($r)?
    };
    (faith_resources, $r:expr) => {
        FaithResourceState::decode($r)?
    };
    (parliament, $r:expr) => {
        ParliamentState::decode($r)?
    };
    (policies, $r:expr) => {
        PolicyState::decode($r)?
    };
    ($key:ident, $r:expr) => {
        $r.field()?
    };
}

macro_rules! table_value_write {
    (fleets, $w:expr, $v:expr) => {
        write_optional_fleet($w, $v)?
    };
    ($key:ident, $w:expr, $v:expr) => {
        $w.field($v)?
    };
}

macro_rules! table_value_read {
    (fleets, $r:expr) => {
        read_optional_fleet($r)?
    };
    ($key:ident, $r:expr) => {
        $r.field()?
    };
}

// Each mask definition drives both directions and field-wise coalescing.
// Encode the inner T of Option<T> so a present null still clears a field.
macro_rules! fields {
    ($ty:ident, $width:ty, $($bit:literal => $key:ident),*) => {
        impl Record for $ty {
            fn encode(&self, w: &mut Writer) -> Result<()> {
                let mask = 0 as $width $(| (<$width>::from(self.$key.is_some()) << $bit))*;
                w.bytes.extend(mask.to_le_bytes());
                $(if let Some(v) = &self.$key { field_value_write!($key, w, v); })*
                Ok(())
            }

            fn decode(r: &mut Reader) -> Result<Self> {
                let mask = <$width>::from_le_bytes(r.array()?);
                let allowed = 0 as $width $(| 1 << $bit)*;
                if mask & allowed != mask {
                    return Err(invalid());
                }
                Ok(Self {
                    $($key: if mask & (1 << $bit) != 0 { Some(field_value_read!($key, r)) } else { None },)*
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

fields!(ProvinceSyncPatch, u32,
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
    20 => autonomy_action,
    21 => hre,
    22 => trade_company_member,
    23 => revolution,
    24 => great_projects,
    25 => infrastructure
);

fields!(CountryPublicPatch, u32,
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
    18 => absolutism_milli,
    19 => mercantilism_milli,
    20 => government,
    21 => religious_school,
    22 => override_name,
    23 => override_color
);

fields!(CountryOwnPatch, u32,
    0 => finances,
    1 => monarch_power,
    2 => manpower,
    3 => reform_progress_milli,
    4 => government_mechanics,
    5 => faith_resources,
    6 => policies,
    7 => parliament,
    8 => national_focus,
    9 => merchant_journeys,
    10 => government_balances,
    11 => automatic_missionaries
);

fields!(ListPatch, u64,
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
    23 => own_disaster_progress,
    24 => own_estates,
    25 => hre_state,
    26 => papacy_state,
    27 => dynamic_countries,
    28 => own_annexations,
    29 => country_flag_dates,
    30 => own_government_history,
    31 => celestial_state,
    33 => guarantees,
    34 => own_spy_slots
);

macro_rules! tables {
    ($($key:ident),*) => {
        impl Record for TablePatch {
            fn encode(&self, w: &mut Writer) -> Result<()> {
                $(
                    w.var(self.$key.len() as u64);
                    for (k,v) in &self.$key {
                        w.field(k)?;
                        table_value_write!($key, w, v);
                    }
                )*
                Ok(())
            }

            fn decode(r: &mut Reader) -> Result<Self> {
                let mut t = Self::default();
                $(for _ in 0..r.count()? {
                    let k = r.field()?;
                    let v = table_value_read!($key, r);
                    t.$key.insert(k, v);
                })*
                Ok(t)
            }
        }

        impl Merge for TablePatch {
            fn merge(&mut self, next: Self) {
                $(self.$key.extend(next.$key);)*
                self.knowledge_sharing.extend(next.knowledge_sharing);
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
    tributary_overlords,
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
    active_disasters,
    estate_privileges,
    trade_center_levels,
    peace_offers,
    rivals,
    rival_bans,
    diplomatic_offers,
    trade_league_leaders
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
                Ok(Self { $($key: read_amount(r)?,)* knowledge_sharing_income:Money::ZERO,knowledge_sharing_fee:Money::ZERO })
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
    missionary_maintenance,
    fort_maintenance,
    loan_interest,
    army_maintenance,
    base_army_maintenance,
    excess_army_maintenance,
    army_reinforcement,
    vassal_income,
    vassal_fee,
    advisor_salaries,
    state_maintenance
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

// Keep the original v4 field order on ordinary ticks. When a dynamic
// registry is present the complete list block precedes referencing rows.
const EARLY_LISTS: u8 = 1 << 3;
const MONTHLY_POWER: u8 = 1 << 4;
const CLEAR_POWER: u8 = 1 << 5;
const EXTENSIONS: u8 = 1 << 6;
// 仅席位可见的关系变化（含删除）或非零收支需要扩展。旧读取端在 flags 处拒绝。
const KNOWLEDGE_SHARING: u8 = 1 << 7;

fn has_sharing(delta: &AuthoritativeDelta) -> bool {
    !delta.tables.knowledge_sharing.is_empty()
        || delta
            .own
            .as_ref()
            .and_then(|p| p.finances.as_ref())
            .and_then(|f| f.last_settlement())
            .is_some_and(|s| {
                !s.knowledge_sharing_income.is_zero() || !s.knowledge_sharing_fee.is_zero()
            })
        || delta.budget.as_ref().is_some_and(|b| {
            !b.knowledge_sharing_fee.is_zero() || !b.knowledge_sharing_income.is_zero()
        })
}

impl Record for AuthoritativeDelta {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        let extensions = self.extensions().filter(|e| !extensions::is_empty(e));
        if !self.valid_spy_slots() || extensions.is_some_and(|e| !e.permits_target(&self.target)) {
            return Err(invalid());
        }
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
                | if has_sharing(self) {
                    KNOWLEDGE_SHARING
                } else {
                    0
                }
                | if extensions.is_some() { EXTENSIONS } else { 0 }
                | ((self.own.is_some() as u8) << 1)
                | ((self.budget.is_some() as u8) << 2)
                | match self.monthly_power {
                    Some(MonthlyPowerChange::Set(_)) => MONTHLY_POWER,
                    Some(MonthlyPowerChange::Clear) => CLEAR_POWER,
                    None => 0,
                }
                | if self.lists.dynamic_countries.is_some() {
                    EARLY_LISTS
                } else {
                    0
                },
        ]);
        w.short(self.visibility.len())?;
        for &(id, state) in &self.visibility {
            w.short(id as usize)?;
            w.bytes.push(state);
        }
        if self.lists.dynamic_countries.is_some() {
            self.lists.encode(w)?;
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
        if let Some(MonthlyPowerChange::Set(values)) = &self.monthly_power {
            for &value in values {
                write_signed(w, value);
            }
        }
        self.tables.encode(w)?;
        if has_sharing(self) {
            w.var(self.tables.knowledge_sharing.len() as u64);
            for (to, row) in &self.tables.knowledge_sharing {
                w.name(to);
                w.field(row)?;
            }
            if let Some(b) = &self.budget {
                amount(w, b.knowledge_sharing_income);
                amount(w, b.knowledge_sharing_fee);
            }
        }
        if self.lists.dynamic_countries.is_none() {
            self.lists.encode(w)?;
        }
        if let Some(extensions) = extensions {
            extensions.encode(w)?;
        }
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
        let early = (flags & EARLY_LISTS != 0)
            .then(|| ListPatch::decode(r))
            .transpose()?;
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
        let mut delta = Self {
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
            monthly_power: match flags & (MONTHLY_POWER | CLEAR_POWER) {
                0 => None,
                MONTHLY_POWER => Some(MonthlyPowerChange::Set([
                    read_signed(r)?,
                    read_signed(r)?,
                    read_signed(r)?,
                ])),
                CLEAR_POWER => Some(MonthlyPowerChange::Clear),
                _ => return Err(invalid()),
            },
            tables: TablePatch::decode(r)?,
            lists: ListPatch::default(),
            events: Vec::new(),
        };
        if flags & KNOWLEDGE_SHARING != 0 {
            for _ in 0..r.count()? {
                if delta
                    .tables
                    .knowledge_sharing
                    .insert(r.name()?, r.field()?)
                    .is_some()
                {
                    return Err(invalid());
                }
            }
            if let Some(b) = &mut delta.budget {
                b.knowledge_sharing_income = read_amount(r)?;
                b.knowledge_sharing_fee = read_amount(r)?;
                if b.knowledge_sharing_income < Money::ZERO || b.knowledge_sharing_fee < Money::ZERO
                {
                    return Err(invalid());
                }
            }
            if !has_sharing(&delta) {
                return Err(invalid());
            }
        }
        delta.lists = match early {
            Some(lists) if lists.dynamic_countries.is_some() => lists,
            Some(_) => return Err(invalid()),
            None => {
                let lists = ListPatch::decode(r)?;
                if lists.dynamic_countries.is_some() {
                    return Err(invalid());
                }
                lists
            }
        };
        if !delta.valid_spy_slots() {
            return Err(invalid());
        }
        if flags & EXTENSIONS != 0 {
            let e = DeltaExtensions::decode(r)?;
            if !e.permits_target(&delta.target) {
                return Err(invalid());
            }
            *delta.extensions_mut() = e;
        }
        delta.events = (0..r.count()?)
            .map(|_| {
                Ok(SyncEvent {
                    seq: r.var()?,
                    date: GameDate::new(i16::from_le_bytes(r.array()?), r.byte()?, r.byte()?)
                        .ok_or_else(invalid)?,
                    kind: augustus_core::EventKind::decode(r)?,
                })
            })
            .collect::<Result<_>>()?;
        if !r.bytes.is_empty() {
            return Err(invalid());
        }
        Ok(delta)
    }
}
fn validate_policy_dictionary(dict: &WireDictionary, d: &AuthoritativeDelta) -> Result<()> {
    // Truces use the existing bit 4 serde field. Validate both directions before applying.
    if let Some(truces) = &d.lists.truces
        && truces.iter().any(|truce| !truce.valid_terms())
    {
        return Err(invalid());
    }
    if let Some(state) = d.own.as_ref().and_then(|own| own.policies.as_ref())
        && state.active().keys().any(|id| !dict.index.contains_key(id))
    {
        return Err(invalid());
    }
    Ok(())
}

pub(super) fn raw_delta(
    dict: &WireDictionary,
    d: &AuthoritativeDelta,
    shared: Option<&mut PublicTickDelta>,
) -> Result<Vec<u8>> {
    validate_policy_dictionary(dict, d)?;
    let mut w = Writer::new(dict);
    w.shared = shared;
    d.encode(&mut w)?;
    Ok(w.bytes)
}
pub fn encode_delta(dict: &WireDictionary, d: &AuthoritativeDelta) -> Result<Vec<u8>> {
    compress(&raw_delta(dict, d, None)?, MAX_FRAME)
}
pub fn decode_delta(dict: &WireDictionary, data: &[u8]) -> Result<AuthoritativeDelta> {
    let delta = AuthoritativeDelta::decode(&mut Reader::new(dict, &expand(data, MAX_FRAME)?))?;
    validate_policy_dictionary(dict, &delta)?;
    Ok(delta)
}
pub fn encode_baseline(dict: &WireDictionary, b: &AuthoritativeBaseline) -> Result<Vec<u8>> {
    validate_policy_dictionary(dict, &b.initial)?;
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
    let baseline = AuthoritativeBaseline {
        states,
        initial: AuthoritativeDelta::decode(&mut r)?,
    };
    validate_policy_dictionary(dict, &baseline.initial)?;
    Ok(baseline)
}

#[cfg(test)]
#[path = "../../tests/unit/v4/codec.rs"]
mod tests;
