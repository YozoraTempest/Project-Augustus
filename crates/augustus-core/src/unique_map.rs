// SPDX-License-Identifier: GPL-3.0-only

//! 同一标识的重复行是冲突，不能用后一个值静默覆盖。
use serde::{
    Deserialize, Deserializer,
    de::{self, MapAccess, Visitor},
};
use std::{collections::BTreeMap, fmt};

pub(crate) struct UniqueMap<T, K = String>(pub(crate) BTreeMap<K, T>);

impl<'de, T: Deserialize<'de>, K: Deserialize<'de> + Ord + fmt::Display> Deserialize<'de>
    for UniqueMap<T, K>
{
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct UniqueMapVisitor<T, K>(std::marker::PhantomData<(T, K)>);

        impl<'de, T: Deserialize<'de>, K: Deserialize<'de> + Ord + fmt::Display> Visitor<'de>
            for UniqueMapVisitor<T, K>
        {
            type Value = UniqueMap<T, K>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a map with unique keys")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut map = BTreeMap::new();
                while let Some(key) = access.next_key::<K>()? {
                    let value = access.next_value::<T>()?;
                    match map.entry(key) {
                        std::collections::btree_map::Entry::Vacant(entry) => {
                            entry.insert(value);
                        }
                        std::collections::btree_map::Entry::Occupied(entry) => {
                            return Err(de::Error::custom(format!(
                                "duplicate map key `{}`",
                                entry.key()
                            )));
                        }
                    }
                }
                Ok(UniqueMap(map))
            }
        }

        deserializer.deserialize_map(UniqueMapVisitor(std::marker::PhantomData))
    }
}

pub(crate) fn deserialize<
    'de,
    D: Deserializer<'de>,
    T: Deserialize<'de>,
    K: Deserialize<'de> + Ord + fmt::Display,
>(
    d: D,
) -> Result<BTreeMap<K, T>, D::Error> {
    UniqueMap::deserialize(d).map(|m| m.0)
}
