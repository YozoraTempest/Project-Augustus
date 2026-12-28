// SPDX-License-Identifier: GPL-3.0-only
use super::AugustusSession;
use augustus_core::{World, WorldEvent};

/// Only the local driver follows the authoritative event. Network seats
/// follow the server's seat update, including when only one side is visible.
pub(super) fn follow_local_player(world: &mut World, player: &mut Option<String>) {
    for WorldEvent::IdentityChanged(edge) in world.take_identity_events() {
        if player.as_ref() == Some(&edge.old_instance.tag) {
            *player = Some(edge.new_instance.tag);
        }
    }
}
impl AugustusSession {
    pub(super) fn invalidate_identity(&mut self) {
        self.reset_political_palette();
        self.map_colors_changed = true;
        self.runtime_control_changed = true;
        self.runtime_territory_changed = true;
        self.ink_groups.clear();
        self.opening_ink = None;
        self.bookmark_ink.clear();
        if let Some(world) = &self.world {
            self.ink_owners = super::label_owners(world, &self.country_render_ids, &[]);
        }
        self.army_marker_fp.clear();
        self.army_counter_view.get_mut().invalidate();
        self.ui_read_version.reset();
    }
}
