// SPDX-License-Identifier: GPL-3.0-only

use super::test_fixtures as common;
use crate as augustus_core;

include!("../../common/mod.rs");

pub mod coast {
    use crate as augustus_core;
    include!("../../common/coast.rs");
}
