// SPDX-License-Identifier: GPL-3.0-only

use std::{
    borrow::Borrow,
    collections::BTreeMap,
    hash::Hash,
    iter::{FlatMap, Zip},
    ops::{Deref, DerefMut, Index},
    slice,
    sync::{Arc, OnceLock, Weak},
};

use crate::script::state::{LiveScript, ScriptState};
use indexmap::IndexSet;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// 共享规则或子系统数据；只在开始修改时分离仍被快照引用的值。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shared<T>(Arc<T>);

impl<T> Shared<T> {
    pub(super) fn downgrade(&self) -> Weak<T> {
        Arc::downgrade(&self.0)
    }
}

impl<T> From<T> for Shared<T> {
    fn from(value: T) -> Self {
        Self(Arc::new(value))
    }
}

impl<T> Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Clone> DerefMut for Shared<T> {
    fn deref_mut(&mut self) -> &mut T {
        Arc::make_mut(&mut self.0)
    }
}

impl<K: Ord + Clone, V: Clone> Shared<BTreeMap<K, V>> {
    pub(crate) fn get_mut<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
    {
        if Arc::get_mut(&mut self.0).is_none() && !self.contains_key(key) {
            return None;
        }
        Arc::make_mut(&mut self.0).get_mut(key)
    }
}

impl<'a, T> IntoIterator for &'a Shared<T>
where
    &'a T: IntoIterator,
{
    type Item = <&'a T as IntoIterator>::Item;
    type IntoIter = <&'a T as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        (&*self.0).into_iter()
    }
}

impl<'a, T: Clone> IntoIterator for &'a mut Shared<T>
where
    &'a mut T: IntoIterator,
{
    type Item = <&'a mut T as IntoIterator>::Item;
    type IntoIter = <&'a mut T as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        Arc::make_mut(&mut self.0).into_iter()
    }
}

impl<T: Serialize> Serialize for Shared<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.as_ref().serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Shared<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Self::from)
    }
}

type PageIterMut<'a, V> = FlatMap<
    slice::IterMut<'a, Arc<[V]>>,
    slice::IterMut<'a, V>,
    fn(&'a mut Arc<[V]>) -> slice::IterMut<'a, V>,
>;

/// 只有整数键可以用连续区间直接定位。字符串保留完整的借用查询。
pub(crate) trait RowKey: Ord + Hash {
    fn number(&self) -> Option<u32> {
        None
    }
}
impl RowKey for str {}
impl RowKey for String {}
impl RowKey for u32 {
    fn number(&self) -> Option<u32> {
        Some(*self)
    }
}

#[derive(Debug)]
struct RowIndex<K> {
    // 仅按输入 BTreeMap 的键序构造，插入顺序就是页内外统一使用的行号。
    // 不在集合中直接删键或换序，键集变化时与数据页一起重建。
    rows: IndexSet<K>,
    first: Option<u32>,
}

impl<K: RowKey> RowIndex<K> {
    fn new<V>(map: &BTreeMap<K, V>) -> Self {
        // 有序且键唯一，首尾距离等于行数减一就没有空洞。空表不取首尾。
        let first = map.first_key_value().and_then(|(key, _)| {
            let start = key.number()?;
            let end = map.last_key_value()?.0.number()?;
            (usize::try_from(end.checked_sub(start)?).ok()? == map.len() - 1).then_some(start)
        });
        Self {
            rows: IndexSet::with_capacity(map.len()),
            first,
        }
    }
}

/// 按键排序的省份/国家表。版本共享索引和数据页，写入只复制涉及的页。
#[derive(Debug, Clone)]
pub(crate) struct SnapshotTable<K, V, const PAGE_SIZE: usize = 4> {
    index: Arc<RowIndex<K>>,
    pages: Arc<Vec<Arc<[V]>>>,
    // 兼容需直接借用 BTreeMap 的公共调用者；模拟不使用此视图。
    map: OnceLock<Arc<BTreeMap<K, V>>>,
}

impl<K: RowKey, V, const PAGE_SIZE: usize> From<BTreeMap<K, V>> for SnapshotTable<K, V, PAGE_SIZE> {
    fn from(map: BTreeMap<K, V>) -> Self {
        let mut index = RowIndex::new(&map);
        let mut pages = Vec::with_capacity(map.len().div_ceil(PAGE_SIZE));
        let mut values = map.into_iter().map(|(key, value)| {
            index.rows.insert(key);
            value
        });
        loop {
            let page: Vec<_> = values.by_ref().take(PAGE_SIZE).collect();
            if page.is_empty() {
                break;
            }
            pages.push(Arc::from(page));
        }
        Self {
            index: Arc::new(index),
            pages: Arc::new(pages),
            map: OnceLock::new(),
        }
    }
}

/// 增删键必定重建整张页表，写值时 make_mut 分离弱引用。页表相同即行号和值均未变。
#[derive(Debug)]
pub(super) struct TableVersion<V> {
    pages: Weak<Vec<Arc<[V]>>>,
}

impl<K: RowKey, V, const PAGE_SIZE: usize> SnapshotTable<K, V, PAGE_SIZE> {
    pub(super) fn version(&self) -> TableVersion<V> {
        TableVersion {
            pages: Arc::downgrade(&self.pages),
        }
    }

    pub(super) fn matches_version(&self, version: &TableVersion<V>) -> bool {
        version.pages.ptr_eq(&Arc::downgrade(&self.pages))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.index.rows.is_empty()
    }

    pub(crate) fn get<Q: RowKey + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.offset(key).map(|i| self.at(i))
    }

    /// 返回有序表中的行号。新增或删除键后须重建依赖该行号的临时索引。
    pub(super) fn offset<Q: RowKey + ?Sized>(&self, key: &Q) -> Option<usize>
    where
        K: Borrow<Q>,
    {
        if let (Some(first), Some(id)) = (self.index.first, key.number()) {
            let row = usize::try_from(id.checked_sub(first)?).ok()?;
            return (row < self.index.rows.len()).then_some(row);
        }
        self.index.rows.get_index_of(key)
    }

    /// 读取本表现有行号对应的数据，行号来自同一索引的 `offset`。
    pub(super) fn at(&self, offset: usize) -> &V {
        &self.pages[offset / PAGE_SIZE][offset % PAGE_SIZE]
    }

    pub(super) fn contains_key<Q: RowKey + ?Sized>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.offset(key).is_some()
    }

    pub(super) fn keys(&self) -> indexmap::set::Iter<'_, K> {
        self.index.rows.iter()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.keys().zip(self.values())
    }

    pub(super) fn values(&self) -> impl Iterator<Item = &V> {
        self.pages.iter().flat_map(|page| page.iter())
    }
}

impl<K: RowKey + Clone, V: Clone, const PAGE_SIZE: usize> SnapshotTable<K, V, PAGE_SIZE> {
    pub(crate) fn get_mut<Q: RowKey + ?Sized>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
    {
        let offset = self.offset(key)?;
        self.map.take();
        let pages = Arc::make_mut(&mut self.pages);
        Some(&mut Arc::make_mut(&mut pages[offset / PAGE_SIZE])[offset % PAGE_SIZE])
    }

    /// 新键会改变排序偏移，重建页表并丢弃旧映射。常规更新仍走 get_mut。
    pub(super) fn insert(&mut self, key: K, value: V) {
        if let Some(slot) = self.get_mut(&key) {
            *slot = value;
            return;
        }
        let mut entries: BTreeMap<_, _> =
            self.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        entries.insert(key, value);
        *self = entries.into();
    }

    pub(super) fn remove<Q: RowKey + ?Sized>(&mut self, key: &Q)
    where
        K: Borrow<Q>,
    {
        if self.contains_key(key) {
            let entries: BTreeMap<_, _> = self
                .iter()
                .filter(|(k, _)| K::borrow(*k) != key)
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            *self = entries.into();
        }
    }

    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.into_iter().map(|(_, value)| value)
    }

    pub(super) fn as_map(&self) -> &BTreeMap<K, V> {
        self.map
            .get_or_init(|| Arc::new(self.iter().map(|(k, v)| (k.clone(), v.clone())).collect()))
    }
}

impl<K: RowKey + Borrow<Q>, Q: RowKey + ?Sized, V, const N: usize> Index<&Q>
    for SnapshotTable<K, V, N>
{
    type Output = V;

    fn index(&self, key: &Q) -> &V {
        self.get(key).expect("no entry found for key")
    }
}

/// 完整公开值只在调用者借用时生成。分支共享同一版本，首次写入后各自物化。
#[derive(Clone, Serialize)]
#[serde(transparent)]
pub(crate) struct ScriptSnapshot(Shared<ScriptVersion>);

#[derive(Serialize)]
#[serde(transparent)]
struct ScriptVersion {
    live: LiveScript,
    #[serde(skip)]
    view: OnceLock<Box<ScriptState>>,
}

impl Clone for ScriptVersion {
    fn clone(&self) -> Self {
        Self {
            live: self.live.clone(),
            view: OnceLock::new(),
        }
    }
}

impl From<ScriptState> for ScriptSnapshot {
    fn from(state: ScriptState) -> Self {
        Self(
            ScriptVersion {
                live: state.into(),
                view: OnceLock::new(),
            }
            .into(),
        )
    }
}

impl Default for ScriptSnapshot {
    fn default() -> Self {
        ScriptState::default().into()
    }
}

impl std::fmt::Debug for ScriptSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Shared").field(self.public()).finish()
    }
}

impl Deref for ScriptSnapshot {
    type Target = LiveScript;

    fn deref(&self) -> &LiveScript {
        &self.0.live
    }
}

impl DerefMut for ScriptSnapshot {
    fn deref_mut(&mut self) -> &mut LiveScript {
        let version = &mut *self.0;
        version.view.take();
        &mut version.live
    }
}

impl ScriptSnapshot {
    pub(super) fn public(&self) -> &ScriptState {
        self.0.view.get_or_init(|| Box::new(self.capture()))
    }

    /// 流亡规则接收完整公开值。结果即使为空，也要先保留规则已经执行的写入。
    pub(super) fn with_public_mut<R>(&mut self, apply: impl FnOnce(&mut ScriptState) -> R) -> R {
        let mut state = self.capture();
        let result = apply(&mut state);
        *self = state.into();
        result
    }
}

/// 与外交状态共享一次写时分离。索引只保留原表的标签顺序，不持有状态引用。
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct DiplomacySnapshot(Shared<DiplomacyRows>);

#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
struct DiplomacyRows {
    state: crate::DiplomacyState,
    #[serde(skip)]
    by_owner: OnceLock<BTreeMap<String, Subjects>>,
}

#[derive(Default)]
pub(super) struct Subjects {
    pub(super) ordinary: Vec<String>,
    pub(super) tributaries: Vec<String>,
}

impl std::fmt::Debug for DiplomacySnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Shared").field(&self.0.state).finish()
    }
}

impl PartialEq for DiplomacySnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.0.state == other.0.state
    }
}

impl Eq for DiplomacySnapshot {}

impl Clone for DiplomacyRows {
    fn clone(&self) -> Self {
        Self::new(self.state.clone())
    }
}

impl DiplomacyRows {
    fn new(state: crate::DiplomacyState) -> Self {
        Self {
            state,
            by_owner: OnceLock::new(),
        }
    }
}

impl From<crate::DiplomacyState> for DiplomacySnapshot {
    fn from(state: crate::DiplomacyState) -> Self {
        Self(DiplomacyRows::new(state).into())
    }
}

impl Deref for DiplomacySnapshot {
    type Target = crate::DiplomacyState;

    fn deref(&self) -> &Self::Target {
        &self.0.state
    }
}

impl DerefMut for DiplomacySnapshot {
    fn deref_mut(&mut self) -> &mut Self::Target {
        let rows = &mut *self.0;
        rows.by_owner.take();
        &mut rows.state
    }
}

impl DiplomacySnapshot {
    pub(super) fn subjects_of(&self, owner: &str) -> Option<&Subjects> {
        if self.subjects.is_empty() && self.tributary_overlords.is_empty() {
            return None;
        }
        let index = self.0.by_owner.get_or_init(|| {
            let mut owners = BTreeMap::<String, Subjects>::new();
            for (subject, tie) in &self.subjects {
                owners
                    .entry(tie.overlord.clone())
                    .or_default()
                    .ordinary
                    .push(subject.clone());
            }
            for (subject, owner) in &self.tributary_overlords {
                owners
                    .entry(owner.clone())
                    .or_default()
                    .tributaries
                    .push(subject.clone());
            }
            owners
        });
        index.get(owner)
    }
}

/// Script transactions write one country's privileges at a time. Share untouched
/// pages with the rollback snapshot and flatten only for public reads and saves.
#[derive(Debug, Clone)]
pub(crate) struct EstateSnapshot {
    pages: EstatePages,
    view: OnceLock<Arc<crate::EstateState>>,
}

#[derive(Debug, Clone)]
pub(crate) struct EstatePages {
    pub(crate) countries: SnapshotTable<String, crate::CountryEstateState>,
    pub(super) rng: augustus_engine::rng::RandomStream,
}

impl Default for EstateSnapshot {
    fn default() -> Self {
        crate::EstateState::default().into()
    }
}

impl From<crate::EstateState> for EstateSnapshot {
    fn from(state: crate::EstateState) -> Self {
        Self {
            pages: EstatePages {
                countries: state.countries.into(),
                rng: state.rng,
            },
            view: OnceLock::new(),
        }
    }
}

impl Deref for EstateSnapshot {
    type Target = EstatePages;

    fn deref(&self) -> &EstatePages {
        &self.pages
    }
}

impl DerefMut for EstateSnapshot {
    fn deref_mut(&mut self) -> &mut EstatePages {
        self.view.take();
        &mut self.pages
    }
}

impl EstateSnapshot {
    pub(super) fn view(&self) -> &crate::EstateState {
        self.view.get_or_init(|| {
            Arc::new(crate::EstateState {
                countries: self
                    .countries
                    .iter()
                    .map(|(tag, state)| (tag.clone(), state.clone()))
                    .collect(),
                rng: self.rng.clone(),
            })
        })
    }
}

impl<'a, K: Ord, V: Clone, const N: usize> IntoIterator for &'a mut SnapshotTable<K, V, N> {
    type Item = (&'a K, &'a mut V);
    type IntoIter = Zip<indexmap::set::Iter<'a, K>, PageIterMut<'a, V>>;

    fn into_iter(self) -> Self::IntoIter {
        self.map.take();
        let page_values: fn(&'a mut Arc<[V]>) -> slice::IterMut<'a, V> =
            |page| Arc::make_mut(page).iter_mut();
        self.index.rows.iter().zip(
            Arc::make_mut(&mut self.pages)
                .iter_mut()
                .flat_map(page_values),
        )
    }
}

#[cfg(test)]
#[path = "../../tests/unit/world/snapshot.rs"]
mod tests;
