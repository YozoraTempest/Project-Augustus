// SPDX-License-Identifier: GPL-3.0-only
use crate::encoding::Eu4Tape;
use std::{collections::BTreeMap, io::ErrorKind};

use crate::{Error, content::ContentRoot, script};
use augustus_core::{TradeGraph, TradeNode};

pub(super) fn load(content: &ContentRoot) -> Result<TradeGraph, Error> {
    let files = match content.text_files("common/tradenodes") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
            return Ok(TradeGraph::default());
        }
        Err(error) => return Err(error),
    };
    let mut nodes = BTreeMap::new();
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, _, value) in tape.eu4_reader().fields() {
            let id = key.read_string();
            let bad = || Error::invalid(&file.path, format!("invalid trade node {id}"));
            let mut node = TradeNode::default();
            for (key, _, value) in value.read_object().map_err(|_| bad())?.fields() {
                match key.read_str().as_ref() {
                    "members" => {
                        for province in value.read_array().map_err(|_| bad())?.values() {
                            node.members.insert(
                                province
                                    .read_str()
                                    .map_err(|_| bad())?
                                    .parse()
                                    .map_err(|_| bad())?,
                            );
                        }
                    }
                    "outgoing" => {
                        let target = value
                            .read_object()
                            .map_err(|_| bad())?
                            .fields()
                            .find(|(key, _, _)| key.read_str() == "name")
                            .ok_or_else(&bad)?
                            .2;
                        node.outgoing
                            .insert(target.read_str().map_err(|_| bad())?.into_owned());
                    }
                    _ => {}
                }
            }
            nodes.insert(id, node);
        }
    }
    TradeGraph::new(nodes).map_err(|error| Error::invalid(content.path(), error))
}
