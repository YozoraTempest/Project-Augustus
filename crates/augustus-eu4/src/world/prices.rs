// SPDX-License-Identifier: GPL-3.0-only

use crate::encoding::Eu4Tape;
use std::{collections::BTreeMap, io::ErrorKind};

use augustus_core::Money;

use super::colonial_goods::{Catalog, Rule};
use crate::{Error, content::ContentRoot, script};

/// 读取商品权重，图集按定义顺序从第 1 帧起排列。
pub(super) fn goods(content: &ContentRoot) -> Result<Catalog, Error> {
    let files = match content.text_files("common/tradegoods") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
            return Ok(Catalog::default());
        }
        Err(error) => return Err(error),
    };
    let mut catalog = Catalog::default();
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, _, value) in tape.eu4_reader().fields() {
            if let Ok(body) = value.read_object() {
                let id = key.read_string();
                let index = catalog.frames.len() as u32 + 1;
                catalog.frames.entry(id.clone()).or_insert(index);
                catalog.rules.remove(&id);
                if body.fields().any(|(key, _, value)| {
                    key.read_str() == "is_latent" && value.read_str().is_ok_and(|s| s == "yes")
                }) {
                    continue;
                }
                if let Some((_, op, value)) =
                    body.fields().find(|(key, _, _)| key.read_str() == "chance")
                {
                    script::equal(&file, op, "chance")?;
                    catalog.rules.insert(id, Rule::read(&file, &value)?);
                }
            }
        }
    }
    Ok(catalog)
}

pub(super) fn load(content: &ContentRoot) -> Result<BTreeMap<String, Money>, Error> {
    let files = match content.text_files("common/prices") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
            return Ok(BTreeMap::new());
        }
        Err(error) => return Err(error),
    };
    let mut prices = BTreeMap::new();
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let good = key.read_str();
            script::equal(&file, operator, &good)?;
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            for (key, operator, value) in object.fields() {
                if key.read_str() != "base_price" {
                    continue;
                }
                script::equal(&file, operator, "base_price")?;
                let price = value
                    .read_str()
                    .ok()
                    .and_then(|value| value.parse::<Money>().ok())
                    .filter(|price| *price >= Money::ZERO)
                    .ok_or_else(|| {
                        Error::invalid(&file.path, format!("{good}: invalid base_price"))
                    })?;
                prices.insert(good.to_string(), price);
            }
        }
    }
    Ok(prices)
}
