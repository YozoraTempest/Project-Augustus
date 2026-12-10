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

const PAGE_SIZE: usize = 32;

type PageIterMut<'a, V> = FlatMap<
    slice::IterMut<'a, Arc<[V]>>,
    slice::IterMut<'a, V>,
    fn(&'a mut Arc<[V]>) -> slice::IterMut<'a, V>,
>;

/// 开局固定键的省份/国家表。版本共享索引和数据页，写入只复制涉及的页。
#[derive(Debug, Clone)]
pub(super) struct SnapshotTable<K, V> {
    index: Arc<BTreeMap<K, usize>>,
    pages: Arc<Vec<Arc<[V]>>>,
    // 兼容需直接借用 BTreeMap 的公共调用者；模拟不使用此视图。
    map: OnceLock<Arc<BTreeMap<K, V>>>,
}

impl<K: Ord, V> From<BTreeMap<K, V>> for SnapshotTable<K, V> {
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

impl<K: Ord, V> SnapshotTable<K, V> {
    pub(super) fn get<Q: Ord + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        let offset = *self.index.get(key)?;
        Some(&self.pages[offset / PAGE_SIZE][offset % PAGE_SIZE])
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

impl<K: Ord + Clone, V: Clone> SnapshotTable<K, V> {
    pub(super) fn get_mut<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
    {
        let offset = *self.index.get(key)?;
        self.map.take();
        let pages = Arc::make_mut(&mut self.pages);
        Some(&mut Arc::make_mut(&mut pages[offset / PAGE_SIZE])[offset % PAGE_SIZE])
    }

    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.into_iter().map(|(_, value)| value)
    }

    pub(super) fn as_map(&self) -> &BTreeMap<K, V> {
        self.map
            .get_or_init(|| Arc::new(self.iter().map(|(k, v)| (k.clone(), v.clone())).collect()))
    }
}

impl<K: Ord + Borrow<Q>, Q: Ord + ?Sized, V> Index<&Q> for SnapshotTable<K, V> {
    type Output = V;

    fn index(&self, key: &Q) -> &V {
        self.get(key).expect("no entry found for key")
    }
}

impl<'a, K: Ord, V: Clone> IntoIterator for &'a mut SnapshotTable<K, V> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn snapshot_clones_entities_only_on_the_written_page() {
        struct Counted(Arc<AtomicUsize>);

        impl Clone for Counted {
            fn clone(&self) -> Self {
                self.0.fetch_add(1, Ordering::Relaxed);
                Self(self.0.clone())
            }
        }

        let clones = Arc::new(AtomicUsize::new(0));
        let mut table = SnapshotTable::from(
            (0..8_192)
                .map(|id| (id, Counted(clones.clone())))
                .collect::<BTreeMap<_, _>>(),
        );
        let published = table.clone();
        assert!(table.get_mut(&8_192).is_none());
        assert!(Arc::ptr_eq(&table.pages, &published.pages));
        assert_eq!(clones.load(Ordering::Relaxed), 0);

        let _ = table.get_mut(&1).unwrap();
        let _ = table.get_mut(&2).unwrap();
        assert_eq!(clones.load(Ordering::Relaxed), PAGE_SIZE);
        assert!(std::ptr::eq(&table[&8_191], &published[&8_191]));

        let mut map = Shared::from(BTreeMap::from([(1, Counted(clones.clone()))]));
        let shared = map.clone();
        assert!(map.get_mut(&0).is_none());
        assert!(Arc::ptr_eq(&map.0, &shared.0));
    }

    #[test]
    fn world_snapshot_isolated_across_days_and_save_restore() {
        use crate::{
            Command, SavedGame, Simulation, UnitKind,
            debug::tests::{date, world},
        };

        let content = world();
        let mut simulation = Simulation::new(date());
        let mut current = content.clone();
        current.track_player_visibility(Some("AAA"));
        let published = current.clone();
        simulation.advance_days(&mut current, 1, None);
        assert!(std::ptr::eq(
            current.province(1).unwrap(),
            published.province(1).unwrap()
        ));
        assert!(std::ptr::eq(
            current.country("AAA").unwrap(),
            published.country("AAA").unwrap()
        ));
        assert!(std::ptr::eq(
            current.player_visibility().as_ptr(),
            published.player_visibility().as_ptr()
        ));

        // 保留已经建好的借用视图，再确认真实变动只出现在新版本。
        let _ = published.provinces();
        current.set_province_controller(3, "AAA");
        current.refresh_player_visibility();
        current
            .execute(
                Command::StartRecruitment {
                    country: "AAA".into(),
                    province: 1,
                    kind: UnitKind::Infantry,
                },
                simulation.clock().date(),
            )
            .unwrap();
        assert_eq!(published.provinces()[&3].controller.as_deref(), Some("BBB"));
        assert_eq!(current.provinces()[&3].controller.as_deref(), Some("AAA"));
        assert_eq!(published.player_visibility()[3], 0);
        assert_eq!(current.player_visibility()[3], 2);
        assert!(published.recruitment_queue(1).is_empty());
        assert_eq!(current.recruitment_queue(1).len(), 1);

        let save = SavedGame::capture(&current, &simulation, "AAA");
        let serialized = serde_json::to_string(&save).unwrap();
        let restored = serde_json::from_str::<SavedGame>(&serialized)
            .unwrap()
            .restore(&content)
            .unwrap();
        assert_eq!(
            serialized,
            serde_json::to_string(&SavedGame::capture(
                &restored.world,
                &restored.simulation,
                "AAA"
            ))
            .unwrap()
        );
    }
}
