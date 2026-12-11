// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode ambient_light_disabled, cull_disabled;
stencil_mode write, 1;
#define MAP_RIM
instance uniform vec3 rim_hsv = vec3(0.,1.,1.);
instance uniform vec3 rim_balance = vec3(1.);
instance uniform bool rim_scene_restore = false;
#include "res://scenes/map/settlement_surface.gdshaderinc"
