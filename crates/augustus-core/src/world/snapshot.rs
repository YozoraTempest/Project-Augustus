// SPDX-License-Identifier: GPL-3.0-only

use std::{
    borrow::Borrow,
    collections::{BTreeMap, btree_map::Keys},
    iter::{FlatMap, Zip},
    ops::{Deref, DerefMut, Index},
    slice,
    sync::{Arc, OnceLock},
};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// 共享规则或子系统数据；只在开始修改时分离仍被快照引用的值。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Shared<T>(Arc<T>);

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

/// 按键排序的省份/国家表。版本共享索引和数据页，写入只复制涉及的页。
#[derive(Debug, Clone)]
pub(crate) struct SnapshotTable<K, V, const PAGE_SIZE: usize = 4> {
    index: Arc<BTreeMap<K, usize>>,
    pages: Arc<Vec<Arc<[V]>>>,
    // 兼容需直接借用 BTreeMap 的公共调用者；模拟不使用此视图。
    map: OnceLock<Arc<BTreeMap<K, V>>>,
}

impl<K: Ord, V, const PAGE_SIZE: usize> From<BTreeMap<K, V>> for SnapshotTable<K, V, PAGE_SIZE> {
    fn from(map: BTreeMap<K, V>) -> Self {
        let mut index = BTreeMap::new();
        let mut pages = Vec::with_capacity(map.len().div_ceil(PAGE_SIZE));
        let mut values = map.into_iter().enumerate().map(|(offset, (key, value))| {
            index.insert(key, offset);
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

impl<K: Ord, V, const PAGE_SIZE: usize> SnapshotTable<K, V, PAGE_SIZE> {
    pub(super) fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub(crate) fn get<Q: Ord + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.offset(key).map(|i| self.at(i))
    }

    /// 返回有序表中的行号。新增或删除键后须重建依赖该行号的临时索引。
    pub(super) fn offset<Q: Ord + ?Sized>(&self, key: &Q) -> Option<usize>
    where
        K: Borrow<Q>,
    {
        self.index.get(key).copied()
    }

    /// 读取本表现有行号对应的数据，行号来自同一索引的 `offset`。
    pub(super) fn at(&self, offset: usize) -> &V {
        &self.pages[offset / PAGE_SIZE][offset % PAGE_SIZE]
    }

    pub(super) fn contains_key<Q: Ord + ?Sized>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.index.contains_key(key)
    }

    pub(super) fn keys(&self) -> Keys<'_, K, usize> {
        self.index.keys()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.keys().zip(self.values())
    }

    pub(super) fn values(&self) -> impl Iterator<Item = &V> {
        self.pages.iter().flat_map(|page| page.iter())
    }
}

impl<K: Ord + Clone, V: Clone, const PAGE_SIZE: usize> SnapshotTable<K, V, PAGE_SIZE> {
    pub(crate) fn get_mut<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
    {
        let offset = *self.index.get(key)?;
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

    pub(super) fn remove<Q: Ord + ?Sized>(&mut self, key: &Q)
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

impl<K: Ord + Borrow<Q>, Q: Ord + ?Sized, V, const N: usize> Index<&Q> for SnapshotTable<K, V, N> {
    type Output = V;

    fn index(&self, key: &Q) -> &V {
        self.get(key).expect("no entry found for key")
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
    type IntoIter = Zip<Keys<'a, K, usize>, PageIterMut<'a, V>>;

    fn into_iter(self) -> Self::IntoIter {
        self.map.take();
        let page_values: fn(&'a mut Arc<[V]>) -> slice::IterMut<'a, V> =
            |page| Arc::make_mut(page).iter_mut();
        self.index.keys().zip(
            Arc::make_mut(&mut self.pages)
                .iter_mut()
                .flat_map(page_values),
        )
    }
}
