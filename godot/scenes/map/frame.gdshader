// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode ambient_light_disabled, cull_disabled;
stencil_mode write, 1;
#define MAP_RIM
uniform bool rim_wood = false;
instance uniform vec3 rim_hsv = vec3(0.,1.,1.);
instance uniform vec3 rim_balance = vec3(1.);
instance uniform float rim_snow = 0.;
#include "res://scenes/map/settlement_surface.gdshaderinc"
