#version 450

// SCREEN-SPACE CONTACT SHADOWS, the march: per pixel
// of the camera depth prepass, rebuild the point, march toward the sun a short distance with an
// interleaved-gradient jitter, and call it occluded where the ray passes BEHIND the prepass depth by
// less than a thickness. Faded with camera distance and at the screen edge. OURS (beyond the client;
// default ON at the tuned values). `shadow::contact` carries the numbers.
//
// Output (lit, view depth); depth 0 marks "no prepass surface here" for the receivers.
// Points are clip `xyw`: the ray is a line there too, and `w` is the view depth.

layout(set = 0, binding = 0) uniform ContactMarch {
    mat4 view_proj;     // camera-relative world -> clip
    mat4 inv_view_proj; // clip -> camera-relative world
    vec4 sun;           // xyz toward the sun (unit), w the ray length (world units)
    vec4 ray;           // x steps, y thickness (world units), z strength
    vec4 fade;          // x fade start (view depth), y 1 / fade span, z screen-edge fade (uv)
    vec4 bias;          // x relative depth bias, y absolute (world units), z near depth
    vec4 size;          // xy the prepass extent, zw its reciprocal
} cm;

layout(set = 0, binding = 1) uniform sampler2D depth_map;

layout(location = 0) out vec2 out_mask;

// The view depth of depth `d` (the inverse's last row: x and y do not enter).
float view_depth(float d) {
    return 1.0 / (cm.inv_view_proj[2][3] * d + cm.inv_view_proj[3][3]);
}

// The point of texel `ip`, relative to the eye.
vec3 world_at(ivec2 ip) {
    vec2 ndc = (vec2(ip) + 0.5) * cm.size.zw * 2.0 - 1.0;
    vec4 p = cm.inv_view_proj * vec4(ndc, texelFetch(depth_map, ip, 0).r, 1.0);
    return p.xyz / p.w;
}

// The surface's normal at texel `ip` from the depth: the nearer neighbour per
// axis, so an edge does not tilt it; facing the eye.
vec3 seen_normal(ivec2 ip, ivec2 hi, vec3 at) {
    vec3 l = world_at(max(ip - ivec2(1, 0), ivec2(0))) - at;
    vec3 r = world_at(min(ip + ivec2(1, 0), hi)) - at;
    vec3 u = world_at(max(ip - ivec2(0, 1), ivec2(0))) - at;
    vec3 d = world_at(min(ip + ivec2(0, 1), hi)) - at;
    // At the frame's edge the outer neighbour is the texel itself: take the inner.
    vec3 dx = ip.x == 0 || (ip.x != hi.x && dot(r, r) < dot(l, l)) ? r : -l;
    vec3 dy = ip.y == 0 || (ip.y != hi.y && dot(d, d) < dot(u, u)) ? d : -u;
    vec3 n = cross(dx, dy);
    return dot(n, at) > 0.0 ? -n : n;
}

void main() {
    ivec2 hi = ivec2(cm.size.xy) - 1;
    ivec2 ip = min(ivec2(gl_FragCoord.xy), hi);
    float d = texelFetch(depth_map, ip, 0).r;
    if (d >= 1.0) {
        out_mask = vec2(1.0, 0.0);
        return;
    }
    float z = view_depth(d);
    vec3 c = vec3(((vec2(ip) + 0.5) * cm.size.zw * 2.0 - 1.0) * z, z);
    float fade_cam = clamp((z - cm.fade.x) * cm.fade.y, 0.0, 1.0);
    if (fade_cam >= 1.0) {
        out_mask = vec2(1.0, z);
        return;
    }
    // The side seen is turned away from the sun: the ray starts behind the surface
    // itself. A leaf lit from behind was dark but for its edges, where the ray soon
    // leaves it.
    if (dot(seen_normal(ip, hi, world_at(ip)), cm.sun.xyz) <= 0.0) {
        out_mask = vec2(1.0, z);
        return;
    }
    // Interleaved gradient noise (Jimenez 2014): a fixed start per pixel.
    float jitter = fract(52.9829189 * fract(dot(vec2(ip), vec2(0.06711056, 0.00583715))));
    int steps = max(int(cm.ray.x + 0.5), 1);
    vec3 ray = (cm.view_proj * vec4(cm.sun.xyz * cm.sun.w, 0.0)).xyw;
    float occ = 0.0;
    for (int s = 0; s < steps; ++s) {
        vec3 p = c + ray * ((float(s) + jitter) / float(steps));
        if (p.z <= cm.bias.z) {
            break;
        }
        vec2 uv = p.xy / p.z * 0.5 + 0.5;
        if (uv.x <= 0.0 || uv.y <= 0.0 || uv.x >= 1.0 || uv.y >= 1.0) {
            break; // off screen: unknown = lit
        }
        ivec2 sp = min(ivec2(uv * cm.size.xy), hi);
        if (sp == ip) {
            continue;
        }
        float sd = texelFetch(depth_map, sp, 0).r;
        if (sd >= 1.0) {
            continue;
        }
        float gap = p.z - view_depth(sd);
        if (gap > cm.bias.x * p.z + cm.bias.y && gap < cm.ray.y) {
            vec2 e = min(uv, 1.0 - uv);
            occ = clamp(min(e.x, e.y) / max(cm.fade.z, 1e-4), 0.0, 1.0);
            break;
        }
    }
    out_mask = vec2(1.0 - occ * cm.ray.z * (1.0 - fade_cam), z);
}
