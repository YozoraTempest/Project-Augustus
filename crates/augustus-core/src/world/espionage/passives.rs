// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    MonarchPowerKind, World,
    espionage::{CovertCapabilities, MAX_NETWORK_MILLI, NetworkKey},
};

impl World {
    pub fn with_covert_capabilities(mut self, capabilities: CovertCapabilities) -> Self {
        self.espionage.capabilities = capabilities;
        self
    }

    pub fn covert_unlocked(&self, actor: &str, key: &str) -> bool {
        self.espionage
            .capabilities
            .0
            .get(key)
            .is_some_and(|&(branch, level)| {
                self.country(actor)
                    .and_then(|c| c.technology_level(branch))
                    .is_some_and(|l| l >= level)
            })
    }

    fn directed_balance(&self, actor: &str, host: &str) -> i64 {
        if self.espionage.networks.is_empty() {
            return 0;
        }
        i64::from(
            self.spy_network(&NetworkKey::new(actor, host))
                .balance_milli,
        )
    }

    pub(in crate::world) fn spy_siege_bonus(&self, actor: &str, host: &str) -> i64 {
        self.directed_balance(actor, host) * i64::from(self.espionage.rules.siege_permille)
            / i64::from(MAX_NETWORK_MILLI)
    }

    /// Keep the full numerator until the final per-province AE division.
    pub(in crate::world) fn spy_ae_factor(&self, actor: &str, observer: &str) -> i128 {
        100_000_000
            - i128::from(self.directed_balance(actor, observer))
                * i128::from(self.espionage.rules.ae_discount_permille.min(1000))
    }

    /// Best source and positive discount in permille. Equal discounts keep the first host.
    pub fn study_technology(&self, actor: &str, branch: MonarchPowerKind) -> Option<(&str, i64)> {
        if !self.covert_unlocked(actor, "may_study_technology") {
            return None;
        }
        let current = self.country(actor)?.technology_level(branch)?;
        let rules = self.espionage.rules;
        let mut best = None;
        for (key, network) in self
            .espionage
            .networks
            .range(NetworkKey::new(actor, "")..)
            .take_while(|(key, _)| key.actor == actor)
        {
            let Some(level) = self
                .country(&key.host)
                .and_then(|c| c.technology_level(branch))
            else {
                continue;
            };
            let discount = (i128::from(level.saturating_sub(current))
                * i128::from(rules.study_per_level_permille)
                * i128::from(network.balance_milli)
                / i128::from(MAX_NETWORK_MILLI))
            .min(i128::from(rules.study_cap_permille)) as i64;
            if discount > 0 && best.is_none_or(|(_, prev)| discount > prev) {
                best = Some((key.host.as_str(), discount));
            }
        }
        best
    }
}
