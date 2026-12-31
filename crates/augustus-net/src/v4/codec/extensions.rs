// SPDX-License-Identifier: GPL-3.0-only

//! Length-delimited, seat-private fields. Never use frame-local string symbols here.
use super::*;

/// Installed public definitions, independent of current ownership and purchases.
#[derive(Default)]
pub struct ExtensionCatalog {
    pub regions: BTreeSet<String>,
    pub areas: BTreeSet<String>,
    pub investments: BTreeSet<String>,
    pub policies: BTreeSet<String>,
}

fn var(r: &mut Reader) -> Result<u64> {
    let bytes = r.bytes;
    let value = r.var()?;
    let used = bytes.len() - r.bytes.len();
    if used > 1 && bytes[used - 1] == 0 {
        return Err(invalid());
    }
    Ok(value)
}

fn count(r: &mut Reader, limit: usize) -> Result<usize> {
    let n = usize::try_from(var(r)?).map_err(|_| invalid())?;
    if n == 0 || n > limit || n > r.bytes.len() {
        return Err(invalid());
    }
    Ok(n)
}

pub(super) fn name(w: &mut Writer, key: &str, domain: &BTreeSet<String>) -> Result<()> {
    if !domain.contains(key) {
        return Err(invalid());
    }
    w.short(*w.dict.index.get(key).ok_or_else(invalid)? as usize)
}

pub(super) fn read_name(r: &mut Reader, domain: &BTreeSet<String>) -> Result<String> {
    let key = r.dictionary_name()?;
    if !domain.contains(&key) {
        return Err(invalid());
    }
    Ok(key)
}

pub(super) trait Value: Sized {
    fn put(&self, w: &mut Writer) -> Result<()>;
    fn get(r: &mut Reader) -> Result<Self>;
}

impl Value for Money {
    fn put(&self, w: &mut Writer) -> Result<()> {
        amount(w, *self);
        Ok(())
    }
    fn get(r: &mut Reader) -> Result<Self> {
        read_amount(r)
    }
}

impl Value for PublicCourt {
    fn put(&self, w: &mut Writer) -> Result<()> {
        self.ruler.put(w)?;
        self.heir.put(w)?;
        self.regency.put(w)?;
        w.var(self.traits.len() as u64);
        for key in &self.traits {
            name(w, key, &w.dict.domains().personalities)?;
        }
        Ok(())
    }
    fn get(r: &mut Reader) -> Result<Self> {
        let ruler = u64::get(r)?;
        let heir = u64::get(r)?;
        let regency = bool::get(r)?;
        let len = var(r)?;
        let mut traits = BTreeSet::new();
        let domain = &r.dict.domains().personalities;
        if len > domain.len() as u64 {
            return Err(invalid());
        }
        for _ in 0..len {
            let key = read_name(r, domain)?;
            if traits.last().is_some_and(|k| k >= &key) {
                return Err(invalid());
            }
            traits.insert(key);
        }
        Ok(Self {
            ruler,
            heir,
            regency,
            traits,
        })
    }
}
impl Value for AuthorityView {
    fn put(&self, w: &mut Writer) -> Result<()> {
        self.zeal.put(w)?;
        self.value.put(w)?;
        self.maximum.put(w)?;
        self.professionalism.put(w)?;
        Ok(())
    }
    fn get(r: &mut Reader) -> Result<Self> {
        Ok(Self {
            zeal: Value::get(r)?,
            value: Value::get(r)?,
            maximum: Value::get(r)?,
            professionalism: Value::get(r)?,
        })
    }
}
impl Value for GuardCapacity {
    fn put(&self, w: &mut Writer) -> Result<()> {
        self.cap.put(w)?;
        self.serving.put(w)?;
        self.queued.put(w)?;
        Ok(())
    }
    fn get(r: &mut Reader) -> Result<Self> {
        Ok(Self {
            cap: Value::get(r)?,
            serving: Value::get(r)?,
            queued: Value::get(r)?,
        })
    }
}
impl Value for ArmyTraining {
    fn put(&self, w: &mut Writer) -> Result<()> {
        self.drilling.put(w)?;
        self.average.put(w)?;
        self.can_toggle.put(w)?;
        Ok(())
    }
    fn get(r: &mut Reader) -> Result<Self> {
        Ok(Self {
            drilling: Value::get(r)?,
            average: Value::get(r)?,
            can_toggle: Value::get(r)?,
        })
    }
}
impl Value for (u32, u32) {
    fn put(&self, w: &mut Writer) -> Result<()> {
        self.0.put(w)?;
        self.1.put(w)
    }
    fn get(r: &mut Reader) -> Result<Self> {
        Ok((u32::get(r)?, u32::get(r)?))
    }
}
impl Value for i64 {
    fn put(&self, w: &mut Writer) -> Result<()> {
        write_signed(w, *self);
        Ok(())
    }
    fn get(r: &mut Reader) -> Result<Self> {
        read_signed(r)
    }
}
impl Value for u64 {
    fn put(&self, w: &mut Writer) -> Result<()> {
        w.var(*self);
        Ok(())
    }
    fn get(r: &mut Reader) -> Result<Self> {
        var(r)
    }
}

impl Value for u32 {
    fn put(&self, w: &mut Writer) -> Result<()> {
        w.var(u64::from(*self));
        Ok(())
    }
    fn get(r: &mut Reader) -> Result<Self> {
        var(r)?.try_into().map_err(|_| invalid())
    }
}

fn write_place(w: &mut Writer, generation: u64, rank: Option<u32>, grace: bool) -> Result<()> {
    if generation == 0 || rank == Some(0) || (rank.is_some() && grace) {
        return Err(invalid());
    }
    w.var(generation);
    w.var(u64::from(rank.unwrap_or_default()));
    Ok(())
}

fn read_place(r: &mut Reader) -> Result<(u64, Option<u32>)> {
    let generation = var(r)?;
    if generation == 0 {
        return Err(invalid());
    }
    let rank = u32::get(r)?;
    Ok((generation, (rank != 0).then_some(rank)))
}

impl Value for ProjectionBadge {
    fn put(&self, w: &mut Writer) -> Result<()> {
        if !self.valid() {
            return Err(invalid());
        }
        // Both thresholds have a single canonical encoding for each displayed value.
        w.bytes.push(self.power);
        Ok(())
    }
    fn get(r: &mut Reader) -> Result<Self> {
        let badge = Self::new(r.byte()?);
        badge.valid().then_some(badge).ok_or_else(invalid)
    }
}

impl Value for GreatPowerBadge {
    fn put(&self, w: &mut Writer) -> Result<()> {
        write_place(w, self.generation, self.rank, self.grace)?;
        write_bool(w, self.grace);
        Ok(())
    }
    fn get(r: &mut Reader) -> Result<Self> {
        let (generation, rank) = read_place(r)?;
        let grace = read_bool(r)?;
        if grace && rank.is_some() {
            return Err(invalid());
        }
        Ok(Self {
            generation,
            rank,
            grace,
        })
    }
}

impl Value for GreatPowerDetail {
    fn put(&self, w: &mut Writer) -> Result<()> {
        write_place(w, self.generation, self.rank, self.expires_on.is_some())?;
        w.bytes.extend(self.score.to_le_bytes());
        write_optional_date(w, self.expires_on);
        Ok(())
    }
    fn get(r: &mut Reader) -> Result<Self> {
        let (generation, rank) = read_place(r)?;
        let score = u128::from_le_bytes(r.array()?);
        let expires_on = read_optional_date(r)?;
        if expires_on.is_some() && rank.is_some() {
            return Err(invalid());
        }
        Ok(Self {
            generation,
            rank,
            score,
            expires_on,
        })
    }
}

impl Value for AdministrationSummary {
    fn put(&self, w: &mut Writer) -> Result<()> {
        w.var(self.capacity_milli);
        w.var(self.used_milli);
        amount(w, self.state_maintenance);
        Ok(())
    }
    fn get(r: &mut Reader) -> Result<Self> {
        Ok(Self {
            capacity_milli: var(r)?,
            used_milli: var(r)?,
            state_maintenance: read_amount(r)?,
        })
    }
}

impl Value for VisibleCoreLevel {
    fn put(&self, w: &mut Writer) -> Result<()> {
        w.bytes.push(match self {
            Self::Territorial => 0,
            Self::Full => 1,
        });
        Ok(())
    }
    fn get(r: &mut Reader) -> Result<Self> {
        match r.byte()? {
            0 => Ok(Self::Territorial),
            1 => Ok(Self::Full),
            _ => Err(invalid()),
        }
    }
}

impl Value for GameDate {
    fn put(&self, w: &mut Writer) -> Result<()> {
        write_date(w, *self);
        Ok(())
    }
    fn get(r: &mut Reader) -> Result<Self> {
        read_date(r)
    }
}
impl Value for bool {
    fn put(&self, w: &mut Writer) -> Result<()> {
        write_bool(w, *self);
        Ok(())
    }
    fn get(r: &mut Reader) -> Result<Self> {
        read_bool(r)
    }
}

// Policy IDs and investment IDs must not be interchangeable, even if both are
// present in the same public dictionary.
impl Value for Vec<String> {
    fn put(&self, w: &mut Writer) -> Result<()> {
        if self.is_empty() || self.windows(2).any(|p| p[0] >= p[1]) {
            return Err(invalid());
        }
        w.var(self.len() as u64);
        for t in self {
            name(w, t, &w.dict.domains().countries)?;
        }
        Ok(())
    }
    fn get(r: &mut Reader) -> Result<Self> {
        let domain = &r.dict.domains().countries;
        let mut row = vec![];
        for _ in 0..count(r, domain.len())? {
            let t = read_name(r, domain)?;
            if row.last().is_some_and(|last| last >= &t) {
                return Err(invalid());
            }
            row.push(t);
        }
        if row.is_empty() {
            return Err(invalid());
        }
        Ok(row)
    }
}
impl Value for String {
    fn put(&self, w: &mut Writer) -> Result<()> {
        name(w, self, &w.dict.domains().extensions.policies)
    }
    fn get(r: &mut Reader) -> Result<Self> {
        read_name(r, &r.dict.domains().extensions.policies)
    }
}

impl Value for BTreeSet<String> {
    fn put(&self, w: &mut Writer) -> Result<()> {
        if self.is_empty() {
            return Err(invalid());
        }
        w.var(self.len() as u64);
        for id in self {
            name(w, id, &w.dict.domains().extensions.investments)?;
        }
        Ok(())
    }
    fn get(r: &mut Reader) -> Result<Self> {
        let domain = &r.dict.domains().extensions.investments;
        let mut ids = Self::new();
        for _ in 0..count(r, domain.len())? {
            let id = read_name(r, domain)?;
            if ids.last().is_some_and(|last| last >= &id) {
                return Err(invalid());
            }
            ids.insert(id);
        }
        Ok(ids)
    }
}

trait Key: Clone + Ord {
    fn limit(domain: &BTreeSet<Self>) -> usize {
        domain.len()
    }
    fn put_key(&self, w: &mut Writer, domain: &BTreeSet<Self>) -> Result<()>;
    fn get_key(r: &mut Reader, domain: &BTreeSet<Self>) -> Result<Self>;
}

// Runtime operation IDs are private and never enter the shared name dictionary.
impl Key for u64 {
    fn limit(_: &BTreeSet<Self>) -> usize {
        65536
    }
    fn put_key(&self, w: &mut Writer, _: &BTreeSet<Self>) -> Result<()> {
        if *self == 0 {
            return Err(invalid());
        }
        self.put(w)
    }
    fn get_key(r: &mut Reader, _: &BTreeSet<Self>) -> Result<Self> {
        let id = var(r)?;
        if id == 0 {
            return Err(invalid());
        }
        Ok(id)
    }
}
impl Key for String {
    fn put_key(&self, w: &mut Writer, domain: &BTreeSet<Self>) -> Result<()> {
        name(w, self, domain)
    }
    fn get_key(r: &mut Reader, domain: &BTreeSet<Self>) -> Result<Self> {
        read_name(r, domain)
    }
}

impl Key for u32 {
    fn put_key(&self, w: &mut Writer, domain: &BTreeSet<Self>) -> Result<()> {
        if !domain.contains(self) {
            return Err(invalid());
        }
        self.put(w)
    }
    fn get_key(r: &mut Reader, domain: &BTreeSet<Self>) -> Result<Self> {
        let id = Self::get(r)?;
        domain.contains(&id).then_some(id).ok_or_else(invalid)
    }
}

trait Field: Sized {
    type Domain;
    type Sent: Default;
    fn present(&self) -> bool;
    fn write(&self, w: &mut Writer, domain: &Self::Domain) -> Result<()>;
    fn read(r: &mut Reader, domain: &Self::Domain) -> Result<Self>;
    fn merge(&mut self, next: Self, sent: Option<&Self::Sent>);
    fn remember(&self, _sent: &mut Self::Sent) {}
}

impl<V: Value> Field for Option<V> {
    type Domain = ();
    type Sent = ();
    fn present(&self) -> bool {
        self.is_some()
    }
    fn write(&self, w: &mut Writer, _: &()) -> Result<()> {
        self.as_ref().ok_or_else(invalid)?.put(w)
    }
    fn read(r: &mut Reader, _: &()) -> Result<Self> {
        V::get(r).map(Some)
    }
    fn merge(&mut self, next: Self, _: Option<&()>) {
        if next.is_some() {
            *self = next;
        }
    }
}

impl Field for BTreeSet<u32> {
    type Domain = Self;
    type Sent = ();
    fn present(&self) -> bool {
        !self.is_empty()
    }
    fn write(&self, w: &mut Writer, domain: &Self) -> Result<()> {
        w.var(self.len() as u64);
        for id in self {
            id.put_key(w, domain)?;
        }
        Ok(())
    }
    fn read(r: &mut Reader, domain: &Self) -> Result<Self> {
        let mut ids = Self::new();
        for _ in 0..count(r, domain.len())? {
            let id = u32::get_key(r, domain)?;
            if ids.last().is_some_and(|last| *last >= id) {
                return Err(invalid());
            }
            ids.insert(id);
        }
        Ok(ids)
    }
    fn merge(&mut self, next: Self, _: Option<&()>) {
        self.extend(next);
    }
}

impl<K: Key, V: Value> Field for Rows<K, V> {
    type Domain = BTreeSet<K>;
    type Sent = BTreeSet<K>;
    fn present(&self) -> bool {
        !self.is_empty()
    }
    fn write(&self, w: &mut Writer, domain: &Self::Domain) -> Result<()> {
        w.var(self.len() as u64);
        for (key, value) in self {
            key.put_key(w, domain)?;
            write_bool(w, value.is_some());
            if let Some(value) = value {
                value.put(w)?;
            }
        }
        Ok(())
    }
    fn read(r: &mut Reader, domain: &Self::Domain) -> Result<Self> {
        let mut rows = Self::new();
        for _ in 0..count(r, K::limit(domain))? {
            let key = K::get_key(r, domain)?;
            if rows.last_key_value().is_some_and(|(last, _)| last >= &key) {
                return Err(invalid());
            }
            let value = read_bool(r)?.then(|| V::get(r)).transpose()?;
            rows.insert(key, value);
        }
        Ok(rows)
    }
    fn merge(&mut self, next: Self, sent: Option<&Self::Sent>) {
        for (key, value) in next {
            // Standalone batches have no previous view. Cancel pending inserts
            // but preserve explicit standalone deletes. The queue knows exactly
            // which rows reached the ordered TCP stream, including its baseline.
            let unseen = sent.map_or_else(
                || self.get(&key).is_some_and(Option::is_some),
                |keys| !keys.contains(&key),
            );
            if value.is_none() && unseen {
                self.remove(&key);
            } else {
                self.insert(key, value);
            }
        }
    }
    fn remember(&self, sent: &mut Self::Sent) {
        for (key, value) in self {
            if value.is_some() {
                sent.insert(key.clone());
            } else {
                sent.remove(key);
            }
        }
    }
}

macro_rules! domain {
    ($dict:expr) => { &() };
    ($dict:expr, $($part:ident).+) => { &$dict.$($part).+ };
}

// The registry defines group and bit order, payloads, and per-stream key tracking.
macro_rules! registry {
    ($($group:literal { $($bit:literal => $key:ident: $ty:ty $(, $($part:ident).+)?;)+ })+) => {
        #[derive(Default)]
        pub(in crate::v4) struct SentExtensions {
            $($( $key: <$ty as Field>::Sent, )+)+
        }

        impl SentExtensions {
            pub(in crate::v4) fn remember(&mut self, e: &DeltaExtensions) {
                $($( e.$key.remember(&mut self.$key); )+)+
            }
        }

        pub(super) fn is_empty(e: &DeltaExtensions) -> bool {
            !($($(e.$key.present())||+)||+)
        }

        pub(in crate::v4) fn merge(
            current: &mut Option<Box<DeltaExtensions>>,
            next: Option<Box<DeltaExtensions>>,
            sent: Option<&SentExtensions>,
        ) {
            if let Some(next) = next {
                let e = current.get_or_insert_default();
                $($( Field::merge(&mut e.$key, next.$key, sent.map(|s| &s.$key)); )+)+
            }
            if current.as_deref().is_some_and(is_empty) {
                *current = None;
            }
        }

        impl Record for DeltaExtensions {
            fn encode(&self, w: &mut Writer) -> Result<()> {
                let masks = [$(0u32 $(| (u32::from(self.$key.present()) << $bit))+),+];
                w.var(masks.iter().filter(|m| **m != 0).count() as u64);
                let mut masks = masks.into_iter();
                let mut payload = Writer::new(w.dict);
                $(
                    let mask = masks.next().unwrap();
                    if mask != 0 {
                        w.var($group);
                        w.bytes.extend(mask.to_le_bytes());
                        $(if mask & (1 << $bit) != 0 {
                            payload.bytes.clear();
                            self.$key.write(&mut payload, domain!(w.dict.domains() $(, $($part).+)?))?;
                            w.var(payload.bytes.len() as u64);
                            w.bytes.extend_from_slice(&payload.bytes);
                        })+
                    }
                )+
                Ok(())
            }

            fn decode(r: &mut Reader) -> Result<Self> {
                let mut e = Self::default();
                let mut previous = 0;
                for _ in 0..count(r, [$($group),+].len())? {
                    let group = var(r)?;
                    let mask = u32::from_le_bytes(r.array()?);
                    if group <= previous || mask == 0 {
                        return Err(invalid());
                    }
                    previous = group;
                    match group {
                        $($group => {
                            let allowed = 0u32 $(| (1 << $bit))+;
                            if mask & !allowed != 0 {
                                return Err(invalid());
                            }
                            $(if mask & (1 << $bit) != 0 {
                                let len = count(r, MAX_FRAME)?;
                                let mut payload = Reader::new(r.dict, r.take(len)?);
                                e.$key = <$ty as Field>::read(&mut payload, domain!(r.dict.domains() $(, $($part).+)?))?;
                                if !payload.bytes.is_empty() {
                                    return Err(invalid());
                                }
                            })+
                        })+
                        _ => return Err(invalid()),
                    }
                }
                Ok(e)
            }
        }
    }
}

registry! {
    1 {
        0 => company_regions: Rows<String, u32>, extensions.regions;
        1 => investments: Rows<String, BTreeSet<String>>, extensions.areas;
        2 => node_policies: Rows<String, String>, nodes;
        3 => invalidated_provinces: BTreeSet<u32>, provinces;
    }
    2 {
        0 => administration: Option<AdministrationSummary>;
        1 => core_levels: Rows<u32, VisibleCoreLevel>, provinces;
        2 => administration_version: Option<u64>;
        3 => state_land: Rows<u32, bool>, provinces;
    }
    3 {
        0 => army_tradition_milli: Option<u32>;
        1 => navy_tradition_milli: Option<u32>;
        2 => action_version: Option<u64>;
        3 => propagation: Rows<String, bool>, nodes;
        4 => military_intel: Rows<u32,u32>, provinces;
        5 => covert_effects: Rows<u64,GameDate>, operation_ids;
    }
    4 {
        0 => revolution_target: Rows<String,u64>, countries;
        1 => authority: Rows<String,AuthorityView>, countries;
        2 => revolution_progress: Rows<u32,u32>, provinces;
        4 => guard_capacity: Rows<String,GuardCapacity>, countries;
        5 => army_training: Rows<u64,ArmyTraining>, operation_ids;
        6 => french_events: Rows<u64,bool>, operation_ids;
        3 => revolution_version: Option<u64>;
    }
    5 {
        0 => great_powers: Rows<String, GreatPowerBadge>, countries;
        1 => own_great_power: Rows<String, GreatPowerDetail>, countries;
        2 => great_powers_version: Option<u64>;
    }
    6 {
        0 => rivals: Rows<String,Vec<String>>, countries;
        1 => embargoes: Rows<String,Vec<String>>, countries;
        2 => power_projection: Rows<String,ProjectionBadge>, countries;
        3 => rivalry_quote_version: Rows<String,u64>, countries;
        4 => projection_version: Rows<String,u64>, countries;
        5 => trade_centers: Rows<u32,u32>, provinces;
        6 => independent_ports: Rows<String,u32>, countries;
    }
    7 {
        0 => mercenary_units: Rows<u64,u32>, operation_ids;
        1 => commanders: Rows<u64,(u32,u32)>, operation_ids;
        2 => blockade_coverage: Rows<u32,u32>, provinces;
        3 => mercenary_reserves: Rows<u64,u64>, operation_ids;
        4 => mercenary_quote_version: Rows<String,u64>, countries;
        5 => assignment_version: Rows<String,u64>, countries;
        6 => port_devastation: Rows<u32,u32>, provinces;
        7 => devastation_goods: Rows<u32,i64>, provinces;
        8 => prosperous_goods: Rows<u32,bool>, provinces;
        9 => devastation_units: Rows<u32,Money>, provinces;

    }
8 {
0 => marriages:Rows<String,Vec<String>>, countries;
1 => throne_claims:Rows<String,Vec<String>>, countries;
2 => public_courts:Rows<String,PublicCourt>, countries;
3 => court_version:Rows<String,u64>, countries;
4 => succession_version:Rows<String,u64>, countries;
}
9 {
0 => reformation_progress:Rows<u32,(u32,u32)>, provinces;
1 => church_version:Rows<String,u64>, countries;
2 => interaction_version:Rows<String,u64>, countries;
}
10 {
0 => identity_generations:Rows<String,u64>, countries;
1 => identity_links:Rows<String,(String,u64)>, countries;
2 => idea_version:Rows<String,u64>, countries;
3 => formation_version:Rows<String,u64>, countries;
}
}

impl SentExtensions {
    pub(in crate::v4) fn has_state_land(&self, id: u32) -> bool {
        self.state_land.contains(&id)
    }
    pub(in crate::v4) fn has_core(&self, id: u32) -> bool {
        self.core_levels.contains(&id)
    }
}
