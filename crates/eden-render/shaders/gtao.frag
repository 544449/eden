#version 450

// GTAO (Logan Keenan's ambient-occlusion, after Activision's GTAO via
// XeGTAO; MIT, see NOTICE): the visibility bitmask (Therrien et al. 2023) on
// the camera depth prepass. OURS (beyond the client; default ON).
// `shadow::contact` carries the numbers.
//
// The normal is the prepass's vertex normal (`prepass_nrm.frag`: world
// normal * 0.5 + 0.5, a = coverage), turned into the view frame and facing the
// eye; the DEPTH's is kept where the two disagree past
// `ao.n.y`, where no caster wrote one, and everywhere with `EDEN_PREPASS_
// NORMALS=0` (`ao.n.x` = 0). Difference: the view frame is
// built from the camera matrix's rows (screen right, screen up, back), so the
// source's right-handed view space (-Z forward) holds unchanged.
//
// Output (ambient visibility, view depth); depth 0 marks no prepass surface.

layout(set = 0, binding = 0) uniform Gtao {
    mat4 inv_view_proj; // clip -> camera-relative world
    vec4 right;         // xyz screen right (unit), w px per world unit at view depth 1
    vec4 up;            // xyz screen up (unit), w view x per ndc x at view depth 1
    vec4 fwd;           // xyz the view's forward axis, w view y per ndc y (down) at depth 1
    vec4 size;          // xy the prepass extent, zw its reciprocal
    vec4 p;             // x radius (world units), y power, z slices, w steps
    vec4 q;             // x max screen radius (px), y min (px), z slab depth (world units), w blur threshold
    vec4 n;             // x prepass normals on (1/0), y least vertex . depth agreement kept,
                        // z/w the far fade's full / open screen radius (px)
    vec4 m;             // x the least sample offset (px; 0 = off)
} ao;

layout(set = 0, binding = 1) uniform sampler2D depth_map;
layout(set = 0, binding = 2) uniform sampler2D normal_map;

layout(location = 0) out vec2 out_ao;

const float PI = 3.14159265358979;
// The 32 sectors.
const float SECTORS = 32.0;

// The RIGHT-HANDED view position (-Z forward) of the texel under `px`.
vec3 view_pos(vec2 px) {
    ivec2 ip = clamp(ivec2(floor(px)), ivec2(0), ivec2(ao.size.xy) - 1);
    float d = texelFetch(depth_map, ip, 0).r;
    vec2 ndc = (vec2(ip) + 0.5) * ao.size.zw * 2.0 - 1.0;
    // The view depth from the depth alone (the inverse's last row).
    float z = 1.0 / (ao.inv_view_proj[2][3] * d + ao.inv_view_proj[3][3]);
    return vec3(ndc.x * z * ao.up.w, -ndc.y * z * ao.fwd.w, -z);
}

// The depth's normal: the nearer neighbour per axis (a silhouette does not tilt
// it), facing the eye. Pixel y runs down, view y up: `u` is the row above.
vec3 depth_normal(vec2 pc, vec3 c) {
    vec3 l = view_pos(pc - vec2(1.0, 0.0)) - c;
    vec3 r = view_pos(pc + vec2(1.0, 0.0)) - c;
    vec3 u = view_pos(pc - vec2(0.0, 1.0)) - c;
    vec3 d = view_pos(pc + vec2(0.0, 1.0)) - c;
    // At the frame's edge the outer neighbour is the centre itself: take the inner.
    bvec2 first = lessThan(pc, vec2(1.0));
    bvec2 last = greaterThan(pc, ao.size.xy - 1.0);
    vec3 dx = first.x || (!last.x && abs(r.z) < abs(l.z)) ? r : -l;
    vec3 dy = first.y || (!last.y && abs(d.z) < abs(u.z)) ? d : -u;
    vec3 gn = normalize(cross(dx, dy));
    return dot(gn, c) > 0.0 ? -gn : gn;
}

// A direction's cosine-weighted share of the slice, [0, 1]: (sin(a - n) + 1) / 2,
// with `a` its angle from the view vector on `side` (+1 / -1) and `n` the
// normal's (`cs` its cosine and sine). `along` is the direction's part along the
// view vector, `len2` its squared length. Past a quarter turn from the normal the
// share is all or nothing.
float ao_cos_u(float along, float len2, float side, vec2 cs) {
    float c = clamp(along * inversesqrt(max(len2, 1e-8)), -1.0, 1.0);
    float s = side * sqrt(1.0 - c * c);
    float turn = c * cs.x + s * cs.y < 0.0 ? side : s * cs.x - c * cs.y;
    return turn * 0.5 + 0.5;
}

// Sectors [u0, u1) of 32, both ends rounded.
uint ao_sectors(float u0, float u1) {
    uint a = uint(round(clamp(u0, 0.0, 1.0) * SECTORS));
    uint b = uint(round(clamp(u1, 0.0, 1.0) * SECTORS));
    if (b <= a) {
        return 0u;
    }
    uint m = (b - a >= 32u) ? 0xFFFFFFFFu : ((1u << (b - a)) - 1u);
    return m << a;
}

// The sectors the sample at `f` from the centre covers: a slab `q.z` deep
// behind its front face, between its front and back angles.
uint ao_sample(vec3 f, vec3 v, float side, vec2 cs) {
    float len2 = dot(f, f);
    if (len2 >= ao.p.x * ao.p.x) {
        return 0u;
    }
    float along = dot(f, v);
    float back = along - ao.q.z;
    float uf = ao_cos_u(along, len2, side, cs);
    float ub = ao_cos_u(back, len2 + (back - along) * (back + along), side, cs);
    return ao_sectors(min(uf, ub), max(uf, ub));
}

void main() {
    ivec2 hi = ivec2(ao.size.xy) - 1;
    // At downscale s (`m.y`, 1 or 2) each AO texel is the
    // prepass texel at s times its own; every length below stays in
    // prepass pixels.
    int s = max(int(ao.m.y + 0.5), 1);
    ivec2 ip = min(ivec2(gl_FragCoord.xy) * s, hi);
    float d = texelFetch(depth_map, ip, 0).r;
    if (d >= 1.0) {
        out_ao = vec2(1.0, 0.0);
        return;
    }
    vec2 pc = vec2(ip) + 0.5;
    vec3 c = view_pos(pc);
    float lin_z = -c.z;
    vec3 view_vec = normalize(-c);
    vec3 normal = depth_normal(pc, c);
    vec4 nr = texelFetch(normal_map, ip, 0);
    if (ao.n.x > 0.5 && nr.a >= 0.5) {
        vec3 w = nr.xyz * 2.0 - 1.0;
        // The world normal into the same view frame `view_pos` builds.
        vec3 nv = vec3(dot(w, ao.right.xyz), dot(w, ao.up.xyz), -dot(w, ao.fwd.xyz));
        if (dot(nv, nv) > 1e-8) {
            nv = normalize(nv);
            // Facing the eye: two-sided terrain and back faces carry the far
            // side's normal.
            if (dot(nv, view_vec) < 0.0) {
                nv = -nv;
            }
            if (dot(nv, normal) >= ao.n.y) {
                normal = nv;
            }
        }
    }
    // A FIXED 4x4 pattern (R2 sequence), so two pictures of one scene compare.
    // Per AO texel: at s = 2 the pattern steps with the half-size grid.
    ivec2 np = ip / s;
    float nk = float((np.x & 3) + 4 * (np.y & 3));
    float noise_slice = fract(0.5 + nk * 0.7548776662);
    float noise_step = fract(0.5 + nk * 0.5698402910);
    float radius = ao.p.x;
    float ssr = ao.right.w * radius / max(lin_z, 0.001);
    if (ssr < ao.q.y) {
        out_ao = vec2(1.0, lin_z);
        return;
    }
    ssr = min(ssr, ao.q.x);
    int slices = max(int(ao.p.z + 0.5), 1);
    int steps = max(int(ao.p.w + 0.5), 1);
    // OURS (XeGTAO `XeGTAO_MainPass`'s `minS`):
    // every tap starts `m.x` px out. Without it a tap under half a pixel
    // reads the centre texel: a zero offset, angle 90 degrees from the view,
    // up to half the hemisphere marked on flat ground. Which pixels do that
    // follows the radius in px, so it crawls with the camera.
    float min_t = ao.m.x / ssr;
    float visibility = 0.0;
    for (int slice = 0; slice < slices; ++slice) {
        float phi = (float(slice) + noise_slice) / float(slices) * PI;
        float cos_phi = cos(phi);
        float sin_phi = sin(phi);
        // A SCREEN offset (y down) beside a VIEW direction (y up).
        vec2 omega = vec2(cos_phi, -sin_phi) * ssr;
        vec3 direction = vec3(cos_phi, sin_phi, 0.0);
        vec3 ortho = direction - dot(direction, view_vec) * view_vec;
        vec3 axis = normalize(cross(ortho, view_vec));
        vec3 projected = normal - axis * dot(normal, axis);
        float projected_len = length(projected);
        float sign_norm = sign(dot(ortho, projected));
        float cos_norm = clamp(dot(projected, view_vec) / max(projected_len, 1e-4), -1.0, 1.0);
        vec2 cs = vec2(cos_norm, sign_norm * sqrt(1.0 - cos_norm * cos_norm));
        uint occ = 0u;
        for (int s = 0; s < steps; ++s) {
            float t = (float(s) + fract(noise_step + float(s) * 0.6180339887)) / float(steps) + min_t;
            vec2 off = t * omega;
            occ |= ao_sample(view_pos(pc + off) - c, view_vec, 1.0, cs);
            occ |= ao_sample(view_pos(pc - off) - c, view_vec, -1.0, cs);
        }
        visibility += 1.0 - float(bitCount(occ)) / SECTORS;
    }
    visibility /= float(slices);
    float visible = pow(clamp(visibility, 0.0, 1.0), ao.p.y);
    // Eden choice: fade to open as the screen radius shrinks
    // from `n.z` to `n.w` px, where the few integer-pixel taps re-roll with
    // every sub-pixel camera move (the distant wiggle). Uses the unclamped
    // radius: the max clamp only binds near the eye.
    float full = ao.right.w * radius / max(lin_z, 0.001);
    visible = mix(1.0, visible, smoothstep(ao.n.w, ao.n.z, full));
    out_ao = vec2(visible, lin_z);
}
