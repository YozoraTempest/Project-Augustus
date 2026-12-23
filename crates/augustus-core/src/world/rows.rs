// SPDX-License-Identifier: GPL-3.0-only

use super::snapshot::Shared;
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeMap};
use std::{borrow::Borrow, collections::BTreeMap, ops::Index, sync::OnceLock};

const PAGE_SIZE: usize = 8;
type Page<K, V> = Shared<Vec<(K, V)>>;

/// 适用于会增删行的有序快照，如军团和国家脚本状态。各版本共享页目录，
/// 一次写入只分离目录和命中的数据页。存档与查询按键升序遍历。
pub struct PagedRows<K, V> {
    pages: Shared<Vec<Page<K, V>>>,
    len: usize,
    // 仅显式要求 BTreeMap 的外部接口会使用物化视图。
    map: OnceLock<BTreeMap<K, V>>,
}

impl<K: std::fmt::Debug, V: std::fmt::Debug> std::fmt::Debug for PagedRows<K, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<K, V> Default for PagedRows<K, V> {
    fn default() -> Self {
        Self {
            pages: Shared::default(),
            len: 0,
            map: OnceLock::new(),
        }
    }
}

impl<K: Clone, V: Clone> Clone for PagedRows<K, V> {
    fn clone(&self) -> Self {
        Self {
            pages: self.pages.clone(),
            len: self.len,
            map: OnceLock::new(),
        }
    }
}

impl<K: Ord, V> From<BTreeMap<K, V>> for PagedRows<K, V> {
    fn from(rows: BTreeMap<K, V>) -> Self {
        let len = rows.len();
        let mut pages = Vec::with_capacity(len.div_ceil(PAGE_SIZE));
        let mut rows = rows.into_iter();
        while rows.len() != 0 {
            let page: Vec<_> = rows.by_ref().take(PAGE_SIZE).collect();
            pages.push(page.into());
        }
        Self {
            pages: pages.into(),
            len,
            map: OnceLock::new(),
        }
    }
}

impl<K, V> PagedRows<K, V> {
    /// 先找首个末键不小于目标的页，再在页内二分。空表的插入位置是第 0 页第 0 行。
    fn position<Q: Ord + ?Sized>(&self, key: &Q) -> (usize, Result<usize, usize>)
    where
        K: Borrow<Q>,
    {
        let earlier = &self.pages[..self.pages.len().saturating_sub(1)];
        let page = earlier.partition_point(|rows| rows.last().unwrap().0.borrow() < key);
        let row = self.pages.get(page).map_or(Err(0), |rows| {
            rows.binary_search_by(|(k, _)| k.borrow().cmp(key))
        });
        (page, row)
    }

    pub fn get<Q: Ord + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        let (page, row) = self.position(key);
        let row = row.ok()?;
        Some(&self.pages[page][row].1)
    }

    pub fn contains_key<Q: Ord + ?Sized>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.position(key).1.is_ok()
    }

    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &K> + Clone {
        self.iter().map(|(key, _)| key)
    }

    pub fn values(&self) -> impl DoubleEndedIterator<Item = &V> + Clone {
        self.iter().map(|(_, value)| value)
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&K, &V)> + Clone {
        self.pages
            .iter()
            .flat_map(|page| page.iter().map(|(key, value)| (key, value)))
    }
}

impl<K: Clone + Ord, V: Clone> PagedRows<K, V> {
    pub(super) fn as_map(&self) -> &BTreeMap<K, V> {
        self.map
            .get_or_init(|| self.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
    }

    pub(crate) fn get_mut<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
    {
        let (page, row) = self.position(key);
        let row = row.ok()?;
        self.map.take();
        Some(&mut self.pages[page][row].1)
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.map.take();
        self.pages
            .iter_mut()
            .flat_map(|page| page.iter_mut().map(|(_, value)| value))
    }

    pub(crate) fn insert(&mut self, key: K, value: V) {
        let (page, row) = self.position(&key);
        self.map.take();
        match row {
            Ok(row) => self.pages[page][row].1 = value,
            Err(row) => {
                self.insert_at(page, row, key, value);
            }
        }
    }

    pub(crate) fn remove<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        let (page, row) = self.position(key);
        let row = row.ok()?;
        self.map.take();
        self.len -= 1;
        let (_, value) = self.pages[page].remove(row);
        if self.pages[page].is_empty() {
            self.pages.remove(page);
        }
        Some(value)
    }

    /// 在已定位的空位写入新行。末尾顺序追加时开新页，中间插入时只拆分满页。
    fn insert_at(&mut self, mut page: usize, mut row: usize, key: K, value: V) -> &mut V {
        self.len += 1;
        let pages = &mut *self.pages;
        if pages.is_empty() || row == PAGE_SIZE {
            page = pages.len();
            pages.push(vec![(key, value)].into());
            row = 0;
        } else {
            if pages[page].len() == PAGE_SIZE {
                let middle = PAGE_SIZE / 2;
                let right = pages[page].split_off(middle);
                pages.insert(page + 1, right.into());
                if row >= middle {
                    page += 1;
                    row -= middle;
                }
            }
            pages[page].insert(row, (key, value));
        }
        &mut pages[page][row].1
    }
}

impl<T: Clone + Default> PagedRows<String, T> {
    pub(crate) fn row(&mut self, tag: &str) -> &mut T {
        let (page, row) = self.position(tag);
        self.map.take();
        match row {
            Ok(row) => &mut self.pages[page][row].1,
            Err(row) => self.insert_at(page, row, tag.to_owned(), T::default()),
        }
    }
}

impl<K: Borrow<Q>, Q: Ord + ?Sized, V> Index<&Q> for PagedRows<K, V> {
    type Output = V;

    fn index(&self, key: &Q) -> &V {
        self.get(key).expect("no entry found for key")
    }
}

impl<K: Serialize, V: Serialize> Serialize for PagedRows<K, V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len))?;
        for (key, value) in self.iter() {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

impl<'de, K: Ord + Deserialize<'de>, V: Deserialize<'de>> Deserialize<'de> for PagedRows<K, V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        BTreeMap::deserialize(deserializer).map(Self::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn army_rows_invalidate_views_and_keep_snapshot_order() {
        let mut expected = BTreeMap::new();
        let mut rows = PagedRows::default();
        for id in (0u32..40).step_by(2) {
            rows.insert(id, id);
            expected.insert(id, id);
        }
        assert_eq!(rows.as_map(), &expected);
        let snapshot = rows.clone();
        rows.insert(7, 24);
        rows.remove(&18);
        assert_eq!(snapshot.as_map(), &expected);
        expected.insert(7, 24);
        expected.remove(&18);
        assert_eq!(rows.as_map(), &expected);
        *rows.get_mut(&7).unwrap() = 12;
        assert_eq!(rows.as_map()[&7], 12);
        for value in rows.values_mut() {
            *value += 1;
        }
        assert_eq!(rows.as_map()[&7], 13);
        assert_eq!(snapshot[&18], 18);
        let bytes = serde_json::to_vec(&rows).unwrap();
        assert_eq!(bytes, serde_json::to_vec(rows.as_map()).unwrap());
        let restored: PagedRows<u32, u32> = serde_json::from_slice(&bytes).unwrap();
        assert!(restored.iter().eq(rows.iter()));
    }
}
