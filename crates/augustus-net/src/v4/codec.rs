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
        match self.balance() {
            Some(balance) => {
                w.bytes.push(faith_balance_tag(balance.kind()));
                write_signed(w, balance.micro());
            }
            None => w.bytes.push(0),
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
            Self::ProtectTrade { node_id } => {
                w.bytes.push(0);
                w.name(node_id);
            }
        }
        Ok(())
    }

    fn decode(r: &mut Reader) -> Result<Self> {
        match r.byte()? {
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
        w.bytes.push(u8::from(self.retreating));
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
        let retreating = match r.byte()? {
            0 => false,
            1 => true,
            _ => return Err(invalid()),
        };
        Ok(Self {
            admiral: None,
            mission,
            country,
            province,
            ships,
            movement,
            condition,
            retreating,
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
    ($ty:ident, $($bit:literal => $key:ident),*) => {
        impl Record for $ty {
            fn encode(&self, w: &mut Writer) -> Result<()> {
                let mask = 0u32 $(| (u32::from(self.$key.is_some()) << $bit))*;
                w.bytes.extend(mask.to_le_bytes());
                $(if let Some(v) = &self.$key { field_value_write!($key, w, v); })*
                Ok(())
            }

            fn decode(r: &mut Reader) -> Result<Self> {
                let mask = u32::from_le_bytes(r.array()?);
                let allowed = 0u32 $(| 1 << $bit)*;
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
    20 => autonomy_action,
    21 => hre,
    22 => trade_company_member,
    23 => revolution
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
    18 => absolutism_milli,
    19 => mercantilism_milli,
    20 => government
);

fields!(CountryOwnPatch,
    0 => finances,
    1 => monarch_power,
    2 => manpower,
    3 => reform_progress_milli,
    4 => government_mechanics,
    5 => faith_resources,
    6 => policies,
    7 => parliament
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
    23 => own_disaster_progress,
    24 => own_estates,
    25 => hre_state,
    26 => papacy_state,
    27 => dynamic_countries,
    28 => own_annexations,
    29 => country_flag_dates,
    30 => own_government_history,
    31 => celestial_state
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
    estate_privileges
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

impl Record for AuthoritativeDelta {
    fn encode(&self, w: &mut Writer) -> Result<()> {
        let extensions = self.extensions().filter(|e| !extensions::is_empty(e));
        if extensions.is_some_and(|e| !e.permits_target(&self.target)) {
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
        if flags & !(7 | EARLY_LISTS | MONTHLY_POWER | CLEAR_POWER | EXTENSIONS) != 0 {
            return Err(invalid());
        }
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
            lists: match early {
                Some(lists) if lists.dynamic_countries.is_some() => lists,
                Some(_) => return Err(invalid()),
                None => {
                    let lists = ListPatch::decode(r)?;
                    if lists.dynamic_countries.is_some() {
                        return Err(invalid());
                    }
                    lists
                }
            },
            events: Vec::new(),
        };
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
        && truces.iter().any(|truce| {
            truce.trade_obligation().is_some_and(|t| {
                !truce.countries().contains(&t.recipient)
                    || t.share_permille > 1000
                    || (!t.steer && t.share_permille == 0)
            })
        })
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
mod tests {
    use super::*;
    use augustus_core::{GovernmentMechanicDef, GovernmentRules};

    fn test_dict() -> WireDictionary {
        let names = vec![
            "mech".to_owned(),
            "power".to_owned(),
            "other_power".to_owned(),
            "token".to_owned(),
        ];
        let index = names
            .iter()
            .enumerate()
            .map(|(index, name)| (name.clone(), index as u16))
            .collect();
        WireDictionary {
            names,
            index,
            parliament: Default::default(),
        }
    }

    fn state(serial: u64) -> GovernmentMechanicState {
        GovernmentMechanicState {
            powers: BTreeMap::from([(
                "mech".to_owned(),
                BTreeMap::from([
                    ("power".to_owned(), PowerBalance::new(-500, -750, true)),
                    (
                        "other_power".to_owned(),
                        PowerBalance::new(150_000, 999, false),
                    ),
                ]),
            )]),
            cooldowns: BTreeMap::from([("token".to_owned(), GameDate::new(1449, 11, 11).unwrap())]),
            interaction_serial: serial,
        }
    }

    fn encode_state(dict: &WireDictionary, state: &GovernmentMechanicState) -> Vec<u8> {
        let mut w = Writer::new(dict);
        state.encode(&mut w).unwrap();
        w.bytes
    }

    fn decode_state(dict: &WireDictionary, bytes: &[u8]) -> Result<GovernmentMechanicState> {
        let mut r = Reader::new(dict, bytes);
        let state = GovernmentMechanicState::decode(&mut r)?;
        if !r.bytes.is_empty() {
            return Err(invalid());
        }
        Ok(state)
    }

    fn faith_dict() -> WireDictionary {
        let names = vec![
            "fervor_trade".to_owned(),
            "fervor_stability".to_owned(),
            "dynamic_focus".to_owned(),
        ];
        let index = names
            .iter()
            .enumerate()
            .map(|(index, name)| (name.clone(), index as u16))
            .collect();
        WireDictionary {
            names,
            index,
            parliament: Default::default(),
        }
    }

    fn faith_state(
        revision: u64,
        balance: Option<(FaithResourceKind, i64)>,
        foci: &[&str],
    ) -> FaithResourceState {
        FaithResourceState::new(
            revision,
            balance.map(|(kind, micro)| FaithBalance::new(kind, micro)),
            foci.iter().map(|id| (*id).to_owned()).collect(),
        )
    }

    fn encode_faith_state(dict: &WireDictionary, state: &FaithResourceState) -> Vec<u8> {
        let mut w = Writer::new(dict);
        state.encode(&mut w).unwrap();
        w.bytes
    }

    fn decode_faith_state(dict: &WireDictionary, bytes: &[u8]) -> Result<FaithResourceState> {
        let mut r = Reader::new(dict, bytes);
        let state = FaithResourceState::decode(&mut r)?;
        if !r.bytes.is_empty() {
            return Err(invalid());
        }
        Ok(state)
    }

    #[test]
    fn mechanic_state_record_roundtrips_signed_values_and_dates() {
        let dict = test_dict();
        let empty = GovernmentMechanicState::default();
        assert_eq!(
            decode_state(&dict, &encode_state(&dict, &empty)).unwrap(),
            empty
        );
        for serial in [0, 7, u64::MAX] {
            let original = state(serial);
            let mut w = Writer::new(&dict);
            original.encode(&mut w).unwrap();
            assert_eq!(w.dynamic_names, 0, "content names come from dictionary");
            assert_eq!(
                decode_state(&dict, &w.bytes).unwrap(),
                original,
                "serial {serial}"
            );
        }
        // 字典之外的名称走帧内动态符号，解码后保持原样。
        let mut original = state(3);
        original
            .cooldowns
            .insert("dynamic_token".into(), GameDate::new(1450, 1, 1).unwrap());
        assert_eq!(
            decode_state(&dict, &encode_state(&dict, &original)).unwrap(),
            original
        );
    }

    #[test]
    fn mechanic_state_record_rejects_corrupt_encodings() {
        let dict = test_dict();
        let valid = encode_state(&dict, &state(7));

        // 尾字节在调用方的记录边界被拒绝。
        let mut trailing = valid.clone();
        trailing.push(0);
        assert!(decode_state(&dict, &trailing).is_err());

        // 截断、非法计数与非法 bool。
        assert!(decode_state(&dict, &valid[..valid.len() - 1]).is_err());
        let mut count = Writer::new(&dict);
        count.var(0);
        count.var(1_000_000);
        assert!(decode_state(&dict, &count.bytes).is_err());
        let mut count = Writer::new(&dict);
        count.var(0);
        count.var(1);
        count.name("mech");
        count.var(MAX_SYNC_COLLECTION as u64 + 1);
        assert!(decode_state(&dict, &count.bytes).is_err());

        let mut bad_bool = Writer::new(&dict);
        bad_bool.var(0);
        bad_bool.var(1);
        bad_bool.name("mech");
        bad_bool.var(1);
        bad_bool.name("power");
        write_signed(&mut bad_bool, 1);
        write_signed(&mut bad_bool, 0);
        bad_bool.bytes.push(2);
        bad_bool.var(0);
        assert!(decode_state(&dict, &bad_bool.bytes).is_err());

        // 空资源子表。
        let mut empty_group = Writer::new(&dict);
        empty_group.var(0);
        empty_group.var(1);
        empty_group.name("mech");
        empty_group.var(0);
        empty_group.var(0);
        assert!(decode_state(&dict, &empty_group.bytes).is_err());

        // 重复机制、重复资源与重复冷却键。
        let mut duplicate_mechanic = Writer::new(&dict);
        duplicate_mechanic.var(0);
        duplicate_mechanic.var(2);
        for value in [1, 2] {
            duplicate_mechanic.name("mech");
            duplicate_mechanic.var(1);
            duplicate_mechanic.name("power");
            write_signed(&mut duplicate_mechanic, value);
            write_signed(&mut duplicate_mechanic, 0);
            write_bool(&mut duplicate_mechanic, false);
        }
        duplicate_mechanic.var(0);
        assert!(decode_state(&dict, &duplicate_mechanic.bytes).is_err());

        let mut duplicate_power = Writer::new(&dict);
        duplicate_power.var(0);
        duplicate_power.var(1);
        duplicate_power.name("mech");
        duplicate_power.var(2);
        for value in [1, 2] {
            duplicate_power.name("power");
            write_signed(&mut duplicate_power, value);
            write_signed(&mut duplicate_power, 0);
            write_bool(&mut duplicate_power, false);
        }
        duplicate_power.var(0);
        assert!(decode_state(&dict, &duplicate_power.bytes).is_err());

        let mut duplicate_token = Writer::new(&dict);
        duplicate_token.var(0);
        duplicate_token.var(0);
        duplicate_token.var(2);
        for _ in 0..2 {
            duplicate_token.name("token");
            write_date(&mut duplicate_token, GameDate::new(1449, 1, 1).unwrap());
        }
        assert!(decode_state(&dict, &duplicate_token.bytes).is_err());

        // 未知名称索引、非法日期与溢出的余数。
        let mut unknown_name = Writer::new(&dict);
        unknown_name.var(0);
        unknown_name.var(1);
        unknown_name.bytes.extend(99u16.to_le_bytes());
        assert!(decode_state(&dict, &unknown_name.bytes).is_err());

        let mut bad_date = Writer::new(&dict);
        bad_date.var(0);
        bad_date.var(0);
        bad_date.var(1);
        bad_date.name("token");
        bad_date.bytes.extend(1449i16.to_le_bytes());
        bad_date.bytes.extend([13, 1]);
        assert!(decode_state(&dict, &bad_date.bytes).is_err());

        let mut bad_remainder = Writer::new(&dict);
        bad_remainder.var(0);
        bad_remainder.var(1);
        bad_remainder.name("mech");
        bad_remainder.var(1);
        bad_remainder.name("power");
        write_signed(&mut bad_remainder, 1);
        write_signed(&mut bad_remainder, 40_000);
        write_bool(&mut bad_remainder, false);
        bad_remainder.var(0);
        assert!(decode_state(&dict, &bad_remainder.bytes).is_err());
    }

    #[test]
    fn country_own_patch_uses_bit_four_and_rejects_unknown_bits() {
        let dict = test_dict();
        let original = CountryOwnPatch {
            government_mechanics: Some(state(5)),
            ..Default::default()
        };
        let mut w = Writer::new(&dict);
        original.encode(&mut w).unwrap();
        let mask = u32::from_le_bytes(w.bytes[..4].try_into().unwrap());
        assert_eq!(mask, 1 << 4);
        let encoded = w.bytes;
        let mut r = Reader::new(&dict, &encoded);
        let decoded = CountryOwnPatch::decode(&mut r).unwrap();
        assert!(r.bytes.is_empty());
        assert_eq!(decoded, original);

        let mut unknown_bit = encoded.clone();
        unknown_bit[..4].copy_from_slice(&(1u32 << 8).to_le_bytes());
        assert!(CountryOwnPatch::decode(&mut Reader::new(&dict, &unknown_bit)).is_err());
        assert!(CountryOwnPatch::decode(&mut Reader::new(&dict, &encoded[..4])).is_err());

        let mut base = original.clone();
        let next = CountryOwnPatch {
            government_mechanics: Some(GovernmentMechanicState::default()),
            ..Default::default()
        };
        Merge::merge(&mut base, next.clone());
        assert_eq!(base, next);
    }

    #[test]
    fn faith_state_record_roundtrips_signed_values_kinds_and_foci() {
        let dict = faith_dict();
        let empty = FaithResourceState::default();
        assert_eq!(
            decode_faith_state(&dict, &encode_faith_state(&dict, &empty)).unwrap(),
            empty
        );
        for (revision, balance, foci) in [
            (0, Some((FaithResourceKind::Piety, -1_000_000)), &[][..]),
            (
                7,
                Some((FaithResourceKind::Karma, -25_000_000)),
                &["fervor_trade"][..],
            ),
            (
                u64::MAX,
                Some((FaithResourceKind::Harmony, 0)),
                &["fervor_stability", "fervor_trade"][..],
            ),
            (3, None, &["fervor_trade"][..]),
            (4, Some((FaithResourceKind::Fervor, -1)), &[][..]),
            (
                5,
                Some((FaithResourceKind::ChurchPower, 100_000_000)),
                &[][..],
            ),
        ] {
            let original = faith_state(revision, balance, foci);
            let mut w = Writer::new(&dict);
            original.encode(&mut w).unwrap();
            assert_eq!(
                w.dynamic_names, 0,
                "content focus names come from the dictionary"
            );
            assert_eq!(decode_faith_state(&dict, &w.bytes).unwrap(), original);
        }
        let mut original = faith_state(9, None, &["unlisted_focus"]);
        let mut w = Writer::new(&dict);
        original.encode(&mut w).unwrap();
        assert_eq!(w.dynamic_names, 1);
        assert_eq!(decode_faith_state(&dict, &w.bytes).unwrap(), original);
        original = faith_state(9, None, &[]);
        assert_eq!(
            decode_faith_state(&dict, &encode_faith_state(&dict, &original)).unwrap(),
            original
        );
    }

    #[test]
    fn faith_state_record_rejects_corrupt_encodings() {
        let dict = faith_dict();
        let valid = encode_faith_state(
            &dict,
            &faith_state(
                7,
                Some((FaithResourceKind::Fervor, 4_000_000)),
                &["fervor_stability", "fervor_trade"],
            ),
        );
        let mut trailing = valid.clone();
        trailing.push(0);
        assert!(decode_faith_state(&dict, &trailing).is_err());
        assert!(decode_faith_state(&dict, &valid[..valid.len() - 1]).is_err());

        // 非法余额标签。
        let mut bad_tag = Writer::new(&dict);
        bad_tag.var(1);
        bad_tag.bytes.push(6);
        assert!(decode_faith_state(&dict, &bad_tag.bytes).is_err());

        // 重复焦点、非稳定排序、未知名称索引与超限数量。
        let mut duplicate = Writer::new(&dict);
        duplicate.var(1);
        duplicate.bytes.push(0);
        duplicate.var(2);
        duplicate.name("fervor_trade");
        duplicate.name("fervor_trade");
        assert!(decode_faith_state(&dict, &duplicate.bytes).is_err());

        let mut unsorted = Writer::new(&dict);
        unsorted.var(1);
        unsorted.bytes.push(0);
        unsorted.var(2);
        unsorted.name("fervor_trade");
        unsorted.name("fervor_stability");
        assert!(decode_faith_state(&dict, &unsorted.bytes).is_err());

        let mut unknown_name = Writer::new(&dict);
        unknown_name.var(1);
        unknown_name.bytes.push(0);
        unknown_name.var(1);
        unknown_name.bytes.extend(99u16.to_le_bytes());
        assert!(decode_faith_state(&dict, &unknown_name.bytes).is_err());

        let mut count = Writer::new(&dict);
        count.var(0);
        count.bytes.push(0);
        count.var(MAX_SYNC_COLLECTION as u64 + 1);
        assert!(decode_faith_state(&dict, &count.bytes).is_err());
    }

    #[test]
    fn country_own_patch_uses_bit_five_for_faith_whole_row_replacement() {
        let dict = faith_dict();
        let first = faith_state(
            1,
            Some((FaithResourceKind::Fervor, 3_000_000)),
            &["fervor_trade"],
        );
        let original = CountryOwnPatch {
            government_mechanics: Some(state(5)),
            faith_resources: Some(first.clone()),
            ..Default::default()
        };
        let mut w = Writer::new(&dict);
        original.encode(&mut w).unwrap();
        let mask = u32::from_le_bytes(w.bytes[..4].try_into().unwrap());
        assert_eq!(mask, (1 << 4) | (1 << 5));
        let mut r = Reader::new(&dict, &w.bytes);
        assert_eq!(CountryOwnPatch::decode(&mut r).unwrap(), original);
        assert!(r.bytes.is_empty());
        // 仅信仰行时 own 位图严格为 bit5，不牵连 B 的 bit4。
        let faith_only = CountryOwnPatch {
            faith_resources: Some(first.clone()),
            ..Default::default()
        };
        let mut w_only = Writer::new(&dict);
        faith_only.encode(&mut w_only).unwrap();
        let only_mask = u32::from_le_bytes(w_only.bytes[..4].try_into().unwrap());
        assert_eq!(only_mask, 1 << 5);
        assert_eq!(
            CountryOwnPatch::decode(&mut Reader::new(&dict, &w_only.bytes)).unwrap(),
            faith_only
        );

        // 尾随未知位 6 拒绝。
        let mut unknown = w.bytes.clone();
        unknown[..4].copy_from_slice(&(1u32 << 8).to_le_bytes());
        assert!(CountryOwnPatch::decode(&mut Reader::new(&dict, &unknown)).is_err());
        // bit5 置位但行载荷截断必须拒绝。
        assert!(CountryOwnPatch::decode(&mut Reader::new(&dict, &w_only.bytes[..5])).is_err());

        // 整行替换：清空余额与焦点仍保留修订号，且不保留旧焦点。
        let cleared = faith_state(2, None, &[]);
        let mut merged = original.clone();
        Merge::merge(
            &mut merged,
            CountryOwnPatch {
                faith_resources: Some(cleared.clone()),
                ..Default::default()
            },
        );
        assert_eq!(merged.faith_resources, Some(cleared));
        assert_eq!(merged.government_mechanics, original.government_mechanics);
        // 仅 B 行更新不覆盖信仰行。
        let mut kept = original.clone();
        Merge::merge(
            &mut kept,
            CountryOwnPatch {
                government_mechanics: Some(state(6)),
                ..Default::default()
            },
        );
        assert_eq!(kept.faith_resources, Some(first));
        assert_eq!(kept.government_mechanics, Some(state(6)));
    }

    #[test]
    fn faith_state_record_preserves_signed_and_varint_boundaries() {
        let dict = faith_dict();
        for (revision, kind, micro, foci) in [
            (0, FaithResourceKind::Piety, i64::MIN, &[][..]),
            (
                u64::MAX,
                FaithResourceKind::Karma,
                i64::MAX,
                &["fervor_trade"][..],
            ),
            (7, FaithResourceKind::Harmony, -1, &[][..]),
            (7, FaithResourceKind::Fervor, 0, &[][..]),
            (1, FaithResourceKind::Fervor, 1, &["fervor_stability"][..]),
        ] {
            let original = faith_state(revision, Some((kind, micro)), foci);
            let mut w = Writer::new(&dict);
            original.encode(&mut w).unwrap();
            assert_eq!(w.dynamic_names, 0);
            let decoded = decode_faith_state(&dict, &w.bytes).unwrap();
            assert_eq!(decoded, original, "{kind:?} {micro} {revision}");
        }
        // 变长整数第 10 字节超过 1 视为溢出，不得回绕。
        let mut overflow = Writer::new(&dict);
        overflow.bytes.extend([0x80; 9]);
        overflow.bytes.push(0x02);
        overflow.bytes.extend([0, 0]);
        assert!(decode_faith_state(&dict, &overflow.bytes).is_err());
        // 负余额 zigzag 边界编码后长度有限且可逆。
        let min = faith_state(0, Some((FaithResourceKind::Piety, i64::MIN)), &[]);
        let wire = encode_faith_state(&dict, &min);
        assert!(wire.len() <= 16);
        assert_eq!(decode_faith_state(&dict, &wire).unwrap(), min);
        // 压缩/展开边界拒绝超限与截断输入（与帧载荷共用）。
        let small = compress(&[1, 2, 3, 4], 64).unwrap();
        assert_eq!(expand(&small, 64).unwrap(), vec![1, 2, 3, 4]);
        assert!(compress(&[0; 128], 8).is_err());
        assert!(expand(&small[..small.len() - 1], 64).is_err());
        assert!(expand(&small, 2).is_err());
    }

    #[test]
    fn dictionary_includes_all_content_mechanic_names_deterministically() {
        let opening = augustus_eu4::world::OpeningWorld::load(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/mini_eu4"
        ))
        .unwrap();
        let rules = GovernmentRules {
            mechanics: BTreeMap::from([(
                "mech_x".to_owned(),
                serde_json::from_value::<GovernmentMechanicDef>(serde_json::json!({
                    "id": "mech_x",
                    "powers": [{"id": "power_x", "max": 1000}],
                    "interactions": [
                        {"id": "action_x", "cooldown_years": 5, "cooldown_token": "token_x"},
                        {"id": "action_y", "cooldown_years": 0}
                    ]
                }))
                .unwrap(),
            )]),
            ..GovernmentRules::default()
        };
        let world = opening.state().clone().with_government_rules(rules);
        let first = WireDictionary::new(&world).unwrap();
        let second = WireDictionary::new(&world).unwrap();
        assert_eq!(first.names, second.names);
        for name in ["mech_x", "power_x", "action_x", "token_x", "action_y"] {
            assert!(first.index.contains_key(name), "missing {name}");
        }
    }

    #[test]
    fn dictionary_includes_all_declared_faith_names_beyond_current_state() {
        use augustus_core::script::{ScriptCatalog, TriggerExpr, WeightSpec};
        use augustus_core::{
            FaithFeatures, FaithResourceRules, FaithSupport, FaithSupportScope, FervorFocusDef,
        };
        let opening = augustus_eu4::world::OpeningWorld::load(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/mini_eu4"
        ))
        .unwrap();
        let focus = |id: &str| FervorFocusDef {
            id: id.to_owned(),
            cost_micro: Some(3_000_000),
            cost_declared: true,
            potential: TriggerExpr::Always(true),
            potential_declared: true,
            trigger: TriggerExpr::Always(true),
            trigger_declared: true,
            trigger_empty: true,
            effect_modifiers: vec![],
            effect_declared: true,
            effect_empty: false,
            unsupported_effect_keys: vec![],
            invalid_effect_keys: vec![],
            ai_will_do: WeightSpec::default(),
            ai_will_do_declared: false,
            unsupported_keys: vec![],
            unknown_keys: vec![],
            potential_false: false,
            support: FaithSupport::new(FaithSupportScope::Action),
            blocking: vec![],
        };
        let mut rules = FaithResourceRules::default();
        rules.features.insert(
            "unused_religion".to_owned(),
            FaithFeatures {
                religion: "unused_religion".to_owned(),
                group: "unused_group".to_owned(),
                ..FaithFeatures::default()
            },
        );
        rules
            .foci
            .insert("unused_focus_a".to_owned(), focus("unused_focus_a"));
        rules
            .foci
            .insert("unused_focus_b".to_owned(), focus("unused_focus_b"));
        let catalog = ScriptCatalog {
            faith_rules: rules,
            ..ScriptCatalog::default()
        };
        let world = opening.state().clone().with_script_catalog(catalog);
        let first = WireDictionary::new(&world).unwrap();
        let second = WireDictionary::new(&world).unwrap();
        assert_eq!(first.names, second.names);
        let unique: BTreeSet<_> = first.names.iter().collect();
        assert_eq!(unique.len(), first.names.len());
        for name in ["unused_religion", "unused_focus_a", "unused_focus_b"] {
            assert!(first.index.contains_key(name), "missing {name}");
        }
        // 未活跃或未持有也不影响字典内容。
        assert!(
            world
                .country_entries()
                .all(|(_, c)| c.faith_resources().is_empty())
        );
    }

    #[test]
    fn parliament_own_row_preserves_order_and_rejects_noncanonical_seats_and_wrong_domains() {
        let mut dict = policy_dict();
        dict.parliament = DictionaryDomains {
            provinces: [1, 3, 7].into(),
            issues: ["adm_a".into(), "adm_b".into()].into(),
            bribes: ["adm_b".into(), "dip_a".into()].into(),
            ..Default::default()
        };
        let day = GameDate::new(1450, 1, 1).unwrap();
        let mut last = CountryOwnPatch::default();
        for phase in [
            ParliamentPhase::Idle,
            ParliamentPhase::Offered {
                drawn_on: day,
                issues: vec!["adm_b".into(), "adm_a".into()],
            },
            ParliamentPhase::Enacted {
                issue_id: "adm_b".into(),
                passed_on: day,
                until: day.checked_add_months(12).unwrap(),
            },
            ParliamentPhase::Debating {
                issue_id: "adm_a".into(),
                started_on: day,
                votes: [
                    (1, SeatVote::Backing),
                    (3, SeatVote::Opposed { bribe_id: None }),
                    (
                        7,
                        SeatVote::Opposed {
                            bribe_id: Some("dip_a".into()),
                        },
                    ),
                ]
                .into(),
            },
        ] {
            let row = CountryOwnPatch {
                parliament: Some(ParliamentState {
                    revision: 8,
                    seats: [1, 3, 7].into(),
                    phase,
                }),
                ..Default::default()
            };
            let mut writer = Writer::new(&dict);
            row.encode(&mut writer).unwrap();
            let bytes = writer.bytes;
            assert_eq!(&bytes[..4], &(1u32 << 7).to_le_bytes());
            let decode = |data: &[u8]| CountryOwnPatch::decode(&mut Reader::new(&dict, data));
            assert_eq!(decode(&bytes).unwrap(), row);
            for end in 4..bytes.len() {
                assert!(decode(&bytes[..end]).is_err())
            }
            for (index, value) in [(7, 1), (7, 9), (9, 4)] {
                let mut bad = bytes.clone();
                bad[index] = value;
                assert!(decode(&bad).is_err());
            }
            if bytes[9] == 2 {
                let mut bad = bytes.clone();
                bad[10..12].copy_from_slice(&dict.index["dip_a"].to_le_bytes());
                assert!(decode(&bad).is_err());
            }
            last.merge(row);
        }
        let cleared = ParliamentState {
            revision: 9,
            ..Default::default()
        };
        last.merge(CountryOwnPatch {
            parliament: Some(cleared.clone()),
            ..Default::default()
        });
        assert_eq!(last.parliament, Some(cleared));
        assert!(serde_json::from_str::<CountryOwnPatch>(r#"{"parliament":null}"#).is_err());
    }

    fn policy_dict() -> WireDictionary {
        let names = vec![
            "FRA".to_owned(),
            "adm_a".to_owned(),
            "adm_b".to_owned(),
            "dip_a".to_owned(),
        ];
        let index = names
            .iter()
            .enumerate()
            .map(|(index, name)| (name.clone(), index as u16))
            .collect();
        WireDictionary {
            names,
            index,
            parliament: Default::default(),
        }
    }

    fn policy_state(revision: u64, entries: &[(&str, (i16, u8, u8))]) -> PolicyState {
        PolicyState::new(
            revision,
            entries
                .iter()
                .map(|(id, (year, month, day))| {
                    (
                        (*id).to_owned(),
                        ActivePolicy::new(GameDate::new(*year, *month, *day).unwrap()),
                    )
                })
                .collect(),
        )
    }

    fn encode_policy_state(dict: &WireDictionary, state: &PolicyState) -> Vec<u8> {
        let mut w = Writer::new(dict);
        state.encode(&mut w).unwrap();
        w.bytes
    }

    fn decode_policy_state(dict: &WireDictionary, bytes: &[u8]) -> Result<PolicyState> {
        let mut r = Reader::new(dict, bytes);
        let state = PolicyState::decode(&mut r)?;
        if !r.bytes.is_empty() {
            return Err(invalid());
        }
        Ok(state)
    }

    #[test]
    fn policy_state_record_roundtrips_revisions_and_rejects_corrupt_rows() {
        let dict = policy_dict();
        for (revision, entries) in [
            (0, &[][..]),
            (7, &[][..]),
            (u64::MAX, &[("adm_a", (1444, 11, 11))][..]),
            (
                300,
                &[("adm_a", (1444, 11, 11)), ("adm_b", (1450, 1, 1))][..],
            ),
            (1, &[("dip_a", (1444, 11, 11))][..]),
        ] {
            let original = policy_state(revision, entries);
            let mut w = Writer::new(&dict);
            original.encode(&mut w).unwrap();
            assert_eq!(w.dynamic_names, 0);
            assert_eq!(
                decode_policy_state(&dict, &w.bytes).unwrap(),
                original,
                "revision {revision}"
            );
        }

        let valid = encode_policy_state(&dict, &policy_state(7, &[("adm_a", (1444, 11, 11))]));
        // 截断、尾随字节、非法计数与越界字典名称。
        assert!(decode_policy_state(&dict, &valid[..valid.len() - 1]).is_err());
        let mut trailing = valid.clone();
        trailing.push(0);
        assert!(decode_policy_state(&dict, &trailing).is_err());
        let mut count = Writer::new(&dict);
        count.var(0);
        count.var(MAX_SYNC_COLLECTION as u64 + 1);
        assert!(decode_policy_state(&dict, &count.bytes).is_err());
        let mut unknown_name = Writer::new(&dict);
        unknown_name.var(0);
        unknown_name.var(1);
        unknown_name.bytes.extend(99u16.to_le_bytes());
        assert!(decode_policy_state(&dict, &unknown_name.bytes).is_err());
        let mut bad_date = Writer::new(&dict);
        bad_date.var(0);
        bad_date.var(1);
        bad_date.name("adm_a");
        bad_date.bytes.extend(1444i16.to_le_bytes());
        bad_date.bytes.extend([13, 1]);
        assert!(decode_policy_state(&dict, &bad_date.bytes).is_err());
        // 非规范 varint（过长编码与第 10 字节溢出）拒绝。
        assert!(decode_policy_state(&dict, &[0x80, 0x00, 0x00]).is_err());
        assert!(decode_policy_state(&dict, &[0x00, 0x80, 0x00]).is_err());
        let mut overflow = vec![0x80; 9];
        overflow.push(0x02);
        overflow.extend([0, 0]);
        assert!(decode_policy_state(&dict, &overflow).is_err());
        // 重复与乱序 ID 拒绝。
        let mut duplicate = Writer::new(&dict);
        duplicate.var(1);
        duplicate.var(2);
        for _ in 0..2 {
            duplicate.name("adm_a");
            write_date(&mut duplicate, GameDate::new(1444, 11, 11).unwrap());
        }
        assert!(decode_policy_state(&dict, &duplicate.bytes).is_err());
        let mut unsorted = Writer::new(&dict);
        unsorted.var(1);
        unsorted.var(2);
        unsorted.name("adm_b");
        write_date(&mut unsorted, GameDate::new(1444, 11, 11).unwrap());
        unsorted.name("adm_a");
        write_date(&mut unsorted, GameDate::new(1444, 11, 11).unwrap());
        assert!(decode_policy_state(&dict, &unsorted.bytes).is_err());
    }

    #[test]
    fn country_own_patch_uses_bit_six_for_policy_whole_row_replacement() {
        let dict = policy_dict();
        let first = policy_state(1, &[("adm_a", (1444, 11, 11))]);
        let original = CountryOwnPatch {
            policies: Some(first.clone()),
            ..Default::default()
        };
        let mut w = Writer::new(&dict);
        original.encode(&mut w).unwrap();
        let mask = u32::from_le_bytes(w.bytes[..4].try_into().unwrap());
        assert_eq!(mask, 1 << 6);
        let encoded = w.bytes;
        let mut r = Reader::new(&dict, &encoded);
        assert_eq!(CountryOwnPatch::decode(&mut r).unwrap(), original);
        assert!(r.bytes.is_empty());

        let mut unknown_bit = encoded.clone();
        unknown_bit[..4].copy_from_slice(&(1u32 << 8).to_le_bytes());
        assert!(CountryOwnPatch::decode(&mut Reader::new(&dict, &unknown_bit)).is_err());
        assert!(CountryOwnPatch::decode(&mut Reader::new(&dict, &encoded[..5])).is_err());
        assert!(CountryOwnPatch::decode(&mut Reader::new(&dict, &encoded[..4])).is_err());

        // Other private rows do not carry bit 6; null is not a valid row value.
        let other = CountryOwnPatch {
            faith_resources: Some(FaithResourceState::default()),
            ..Default::default()
        };
        let mut w_other = Writer::new(&dict);
        other.encode(&mut w_other).unwrap();
        assert_eq!(
            u32::from_le_bytes(w_other.bytes[..4].try_into().unwrap()),
            1 << 5
        );
        assert!(serde_json::from_str::<CountryOwnPatch>(r#"{"policies":null}"#).is_err());
        let absent: CountryOwnPatch = serde_json::from_str("{}").unwrap();
        assert!(absent.policies.is_none());
        let present: CountryOwnPatch = serde_json::from_str(
            r#"{"policies":{"revision":1,"active":{"adm_a":{"started_on":"1444.11.11"}}}}"#,
        )
        .unwrap();
        assert_eq!(present.policies, Some(first.clone()));

        // Whole-row replacement: clear keeps a new revision and does not union.
        let cleared = policy_state(2, &[]);
        let mut merged = original.clone();
        Merge::merge(
            &mut merged,
            CountryOwnPatch {
                policies: Some(cleared.clone()),
                ..Default::default()
            },
        );
        assert_eq!(merged.policies, Some(cleared));
        let mut kept = original;
        Merge::merge(
            &mut kept,
            CountryOwnPatch {
                faith_resources: Some(FaithResourceState::default()),
                ..Default::default()
            },
        );
        assert_eq!(kept.policies, Some(first));
    }

    #[test]
    fn policy_wire_payload_rejects_unknown_dictionary_targets_and_keeps_own_roundtrip() {
        let dict = policy_dict();
        let delta = |policies: PolicyState| AuthoritativeDelta {
            target: SeatSyncTarget::Country("FRA".into()),
            date: GameDate::new(1444, 11, 11).unwrap(),
            month_ticked: false,
            visibility: vec![],
            provinces: Default::default(),
            province_progress: Default::default(),
            countries: Default::default(),
            forgotten: Default::default(),
            bankrupt_until: Default::default(),
            own: Some(CountryOwnPatch {
                policies: Some(policies),
                ..Default::default()
            }),
            budget: None,
            monthly_power: None,
            tables: Default::default(),
            lists: Default::default(),
            events: vec![],
        };
        let state = policy_state(3, &[("adm_a", (1444, 11, 11))]);
        let wire = encode_delta(&dict, &delta(state.clone())).unwrap();
        let decoded = decode_delta(&dict, &wire).unwrap();
        assert_eq!(decoded.own.unwrap().policies, Some(state));

        // 未列入字典的未知政策 ID 在编码期拒绝。
        let ghost = policy_state(4, &[("ghost_act", (1444, 11, 11))]);
        assert!(encode_delta(&dict, &delta(ghost)).is_err());
        // 解码侧越界字典索引拒绝：用含 ghost 的字典编码，再用缺少该名的字典解码。
        let mut extended = policy_dict();
        extended.index.insert("ghost_act".into(), 4);
        extended.names.push("ghost_act".into());
        let ghost = policy_state(4, &[("ghost_act", (1444, 11, 11))]);
        let ghost_wire = encode_delta(&extended, &delta(ghost)).unwrap();
        assert!(decode_delta(&dict, &ghost_wire).is_err());
    }

    #[test]
    fn dictionary_includes_all_declared_policy_names_beyond_current_state() {
        use augustus_core::script::{ScriptCatalog, TriggerExpr};
        use augustus_core::{
            MonarchPowerKind, PolicyClass, PolicyDef, PolicyDisabledDef, PolicyParams, PolicyRules,
            PolicySupport,
        };
        let opening = augustus_eu4::world::OpeningWorld::load(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/mini_eu4"
        ))
        .unwrap();
        let def = |id: &str| PolicyDef {
            id: id.to_owned(),
            power: MonarchPowerKind::Adm,
            potential: TriggerExpr::Always(true),
            allow: TriggerExpr::Always(true),
            modifiers: vec![],
            effect: vec![],
            removed_effect: vec![],
            effect_declared: true,
            removed_effect_declared: true,
            class: PolicyClass::FirstBatch,
            support: PolicySupport::new(),
        };
        let rules = PolicyRules {
            params: PolicyParams::default(),
            definitions: BTreeMap::from([
                ("unused_policy_a".to_owned(), def("unused_policy_a")),
                ("unused_policy_b".to_owned(), def("unused_policy_b")),
                ("FRA".to_owned(), def("FRA")),
            ]),
            disabled: BTreeMap::from([(
                "disabled_policy".to_owned(),
                PolicyDisabledDef {
                    id: "disabled_policy".to_owned(),
                    power: None,
                    missing_fields: BTreeSet::new(),
                    support: PolicySupport::new(),
                },
            )]),
            slot_value_issues: vec![],
        };
        let catalog = ScriptCatalog {
            policy_rules: rules,
            ..ScriptCatalog::default()
        };
        let world = opening.state().clone().with_script_catalog(catalog);
        let first = WireDictionary::new(&world).unwrap();
        let second = WireDictionary::new(&world).unwrap();
        assert_eq!(first.names, second.names);
        let unique: BTreeSet<_> = first.names.iter().collect();
        assert_eq!(unique.len(), first.names.len());
        for name in [
            "unused_policy_a",
            "unused_policy_b",
            "disabled_policy",
            "FRA",
        ] {
            assert!(first.index.contains_key(name), "missing {name}");
        }
        assert_eq!(
            first.names.iter().filter(|name| *name == "FRA").count(),
            1,
            "cross-domain duplicate string shares one code"
        );
        assert!(world.country("FRA").is_some());
    }
}
