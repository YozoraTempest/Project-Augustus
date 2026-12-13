// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, thiserror::Error)]
#[error("{code} {fields:?}")]
pub struct Reject {
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<u64>,
    pub fields: Vec<String>,
}

impl Reject {
    pub fn new(code: &str, fields: Vec<String>) -> Self {
        Self {
            code: code.into(),
            request_id: None,
            fields,
        }
    }
}
