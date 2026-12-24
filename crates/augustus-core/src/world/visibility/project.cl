// SPDX-License-Identifier: GPL-3.0-only
// One bit per country. Contacts are symmetric; gather to avoid atomic writes.
__kernel void project(__global const uint *input, __global uint *output) {
    const size_t i = get_global_id(0);
    const uint width = input[0];
    const uint province = i % width;
    const __global uint *offset = input + 1;
    const __global uint *sources = input + offset[width] + (i - province);
    uint visible = sources[province];
    for (uint j = offset[province]; j < offset[province + 1]; ++j)
        visible |= sources[input[j]];
    output[i] = visible;
}
