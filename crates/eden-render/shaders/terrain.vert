#version 450
#extension GL_GOOGLE_include_directive : require

// The terrain pass. Positions arrive in the game's own world space, exactly as
// stored -- no basis change, no Y flip, no unit scaling, the same rule
// `mesh.vert` states and for the same reason.
//
// SIX ATTRIBUTES, AND THE THREE LAYERS ARE NOT OPTIONAL HERE. A terrain vertex
// built by `terrain::build_textured` always carries all three layers: per layer
// the coordinate inside its tile (0..1, the corner of the cell's quarter) and
// a slice word (the texture array slice plus one; 0 = the cell has no such
// layer, which draws nothing). So unlike `mesh.vert` there is no aliasing
// case to handle: every location has real data.

layout(location = 0) in vec3 position;
layout(location = 1) in vec3 normal;
layout(location = 2) in vec2 uv0;
layout(location = 3) in vec2 uv1;
layout(location = 4) in vec2 uv2;
// x, y, z: layers 0 to 2; w unused.
layout(location = 5) in uvec4 slices;

layout(location = 0) out vec3 v_normal;
layout(location = 1) out vec2 v_uv0;
layout(location = 2) out vec2 v_uv1;
layout(location = 3) out vec2 v_uv2;
// The same for all four corners of a cell, so flat.
layout(location = 12) flat out uvec3 v_slices;
// The fog factor, UNCLAMPED. 1 = clear, 0 = fully fogged. The fragment stage
// clamps; see `main` for why the clamp is deliberately not done here.
layout(location = 4) out float v_fog;
// The vertex's game world position, for the lightmap lookup. Passed whole rather
// than as a pre-computed UV because the slice index needs the integer part and
// the UV the fraction, and doing the multiply-add here would interpolate
// ACROSS a chunk boundary -- the integer part would ramp between two slices
// and select neither.
layout(location = 5) out vec3 v_world;
// THE SUN TERM: `saturate(sunColour * max(N.L, 0))`.
//
// PER VERTEX, AND THAT IS THE POINT OF THIS OUTPUT. The client computes N.L per
// vertex and interpolates the colour. A dot PER PIXEL would be smoother than
// the client on a 96-unit grid, so the dot is here.
layout(location = 6) out vec3 v_sun;
// Terrain shiny (`terrain/shiny.rs`): the pass-1 texcoords and ramp.
layout(location = 7) out vec4 v_shiny_t1;
layout(location = 8) out vec4 v_shiny_t2;
layout(location = 9) out vec4 v_shiny_t3;
layout(location = 10) out float v_shiny_d0;
// `saturate(ambient + the chunk's point terms)`, clamped per vertex like any
// D3D9 vertex colour.
layout(location = 11) out vec3 v_v1;

// x = -1/(2h) of the height ramp, y the strength, z = 1/scale, w the bump's x/y
// scale; opt: x armed, y bump program pair, z bump plate bound.
layout(set = 0, binding = 8) uniform TerrainShiny {
    vec4 params;
    vec4 opt;
} shiny;
// The client's fixed ramp constants.
const vec4 SHINY_STEP = vec4(-0.472, 17.857141, -2.0, 3.0);

// `projection * view`, WITH THE CAMERA AT THE ORIGIN. The terrain mesh is
// already in world space -- there is no model matrix, which is why this is a
// push constant and not a set.
// The SAME block the fragment stage declares, field for field. Vulkan takes
// the union across stages, and two stages disagreeing about a push block is a
// validation error that only fires on some drivers.
//
// CAMERA-RELATIVE (OURS), AND IT IS EXACT RATHER THAN AN APPROXIMATION.
// A game map reaches +-36,864 world units. Folding the camera's translation into
// the matrix makes `pos * view_proj` subtract two large, nearly equal numbers
// AFTER they have been multiplied, so the cancellation happens in the low bits
// of a product and the result moves as the camera slides -- which is why the
// picture wobbles while the camera moves and sits still when it does not. The
// vertices themselves are exact: grid coordinates are multiples of 96, and
// every such integer is exactly representable in f32 far beyond the largest
// map.
//
// Subtracting first is EXACT FOR THE VERTICES THAT MATTER, by Sterbenz's
// lemma: for floats x and y with y/2 <= x <= 2y, x - y is computed with zero
// rounding error. A vertex and a camera near it satisfy that comfortably.
// It is NOT exact for every vertex -- with the eye 33,000 units out, a third of
// all `position - camera_pos` components round -- but those are the far ones,
// whose w grows with them, so the residue stays far beneath a pixel. Measured
// worst-case screen error over every on-screen vertex: 0.0000 px here against
// 0.9760 px with the translation folded into the matrix.
layout(push_constant) uniform Push {
    mat4 view_proj;
    vec4 options;
    // The eye in game world space, xyz; w unused. SUBTRACTED FROM EVERY POSITION
    // BEFORE PROJECTION, and `view_proj` is built with the camera already at
    // the origin, so the two together are exactly the old product and are
    // numerically far better. See `terrain.vert`.
    vec4 camera_pos;
    // The patch's lamp word (`DrawLights::pack` of `select_chunk_lights`).
    uvec4 lamps;
} push;

// The map's environment: its two light constants and its fog. SET 0 BINDING 1,
// shared with the fragment stage, and a uniform rather than a push constant
// because the block does not fit -- `eden_render::light::TerrainEnv` carries
// that arithmetic and the two packings it refuses.
layout(set = 0, binding = 1) uniform TerrainEnv {
    vec4 light_ambient;
    vec4 light_diffuse_plus_ambient;
    // x, y: the fog MAD operands. z, w: the height haze, 1/d and top/d; z == 0
    // when it is not armed. See `main`.
    vec4 fog_params;
    vec4 fog_colour;
    // The fragment stage's; declared here only because the two must agree.
    vec4 lightmap_placement;
    vec4 lightmap_grid;
    // The sun: rgb = colour x intensity, w = the mod2x scale. THIS STAGE reads
    // the rgb, for `v_sun`; the fragment stage reads the `w`.
    vec4 sun_colour;
    // The sun's direction, xyz; w unused. Read HERE and nowhere else -- the dot
    // is per vertex.
    vec4 sun_direction;
} env;

// The map's lamps, read per vertex for `v1` (`game_vertex_lamps`).
#define GAME_MAP_LIGHTS_SET 0
#define GAME_MAP_LIGHTS_BINDING 20
#include "map_light.glsl"

void main() {
    // The subtraction is the whole fix, and it must happen BEFORE the
    // multiply: `view_proj * (position - camera)` is exact where
    // `view_proj * position` is not.
    vec4 clip = push.view_proj * vec4(position - push.camera_pos.xyz, 1.0);
    gl_Position = clip;
    v_normal = normal;
    v_uv0 = uv0;
    v_uv1 = uv1;
    v_uv2 = uv2;
    v_slices = slices.xyz;
    v_world = position;

    // THE GAME'S FOG, IN THE VERTEX STAGE, AS ONE MAD ON VIEW-SPACE DEPTH.
    // The client's depth haze is one `MAD` on the view-space Z -- so the factor is linear in
    // VIEW-SPACE Z, not in distance from the eye, and it is computed per vertex and
    // interpolated. Using the true radial distance instead would be range fog, which the
    // client does not do: it differs by 1/cos of the angle off the view axis, so it would
    // thicken toward the screen corners.
    //
    // `clip.w` IS that depth here and this is not an assumption: `camera.rs`
    // records the perspective row as `(0, 0, 1, 0)`, so `clip.w = +z_view`.
    // Reading `clip.z` instead would be the post-projection depth, which is
    // non-linear and would bunch all the fog against the near plane.
    //
    // NOT CLAMPED HERE. `clamp` on a varying is applied before interpolation,
    // which clamps the ENDPOINTS and then interpolates -- a different function
    // from clamping the interpolated value, and visibly so across a large
    // terrain patch with one vertex behind the fog end. The client clamps the
    // factor in the fragment stage, and `terrain.frag` does the same.
    float fog = clip.w * env.fog_params.x + env.fog_params.y;

    // THE GAME'S HEIGHT HAZE. `position` is raw game world. height = (top -
    // W.z) / d fully hazed below `height_1` near = 1 - Zv / (2d) keeps it off
    // anything within 2d f = max(min(depth, height), near) `z == 0` is no
    // height haze, where the client runs a different shader rather than this
    // one with neutral operands -- no pair of `zw` makes the formula an
    // identity, because `near` is 1 at Zv = 0.
    if (env.fog_params.z > 0.0) {
        float height = env.fog_params.w - position.z * env.fog_params.z;
        float near_ramp = 1.0 - clip.w * 0.5 * env.fog_params.z;
        fog = max(min(fog, height), near_ramp);
    }
    v_fog = fog;

    // THE SUN. `env.sun_direction.xyz` is the sun's direction of TRAVEL -- the
    // client's `(cos a, 0, sin a)` -- so the vector TOWARD the sun is its
    // negation, and dropping that minus makes every sun above the horizon light
    // nothing at all (`max` clamps the whole surface to 0 and the ground falls
    // back to its ambient).
    vec3 to_sun = -normalize(env.sun_direction.xyz);
    // **THE `max` IS THE CLIENT'S FORM AND IT IS REDUNDANT HERE.** Removing it
    // changes nothing, because the `clamp` below already floors the product at 0
    // and `sun_colour` is non-negative for every reachable input -- both the
    // colour bytes and the intensity (the light's intensity byte, decoded `b /
    // 256`) are unsigned.
    //
    // It is KEPT because it is the client's expression, `sun * max(N.L, 0)`; it
    // is NOT kept as a live guard, and no test can distinguish its presence.
    // `tests/terrain_n_dot_l_lighting.rs`'s
    // `a_sun_below_the_horizon_leaves_the_ambient_floor_alone` pins the BEHAVIOUR
    // -- night-side ground stays at its ambient floor rather than going darker --
    // which is what the two together produce.
    float ndl = max(dot(normalize(normal), to_sun), 0.0);
    // CLAMPED HERE, IN THE VERTEX STAGE, AND THAT IS NOT THE MISTAKE `v_fog`
    // AVOIDS. Clamping a varying clamps the endpoints and then interpolates,
    // which is a different function from clamping the interpolated value -- and
    // here the different function is the CORRECT one: the client's term is a
    // D3D9 vertex colour, and D3D9 clamps it to `[0, 1]` before it
    // interpolates. `v_fog` is the opposite case -- the client clamps the fog
    // in the FRAGMENT stage -- so the two stages disagree about where to clamp
    // because the client does.
    v_sun = clamp(env.sun_colour.rgb * ndl, 0.0, 1.0);

    // The ambient plus the map's point lights whose range overlaps this chunk
    // (the patch's word, up to 7; a chunk that gathers 8 takes none), each
    // `max(N.l, 0) * (far / 32) / d * [d < far]` times its colour -- the props'
    // per-vertex lamp term -- summed BEFORE the saturate. No lamps:
    // `saturate(ambient)`, the constant it was before.
    v_v1 = clamp(env.light_ambient.rgb
        + game_vertex_lamps(normalize(normal), position, push.lamps), 0.0, 1.0);

    // TERRAIN SHINY, the client's pass 1: a height ramp, 1 - smoothstep (clamped), and the eye/bump frame or R.
    v_shiny_t1 = vec4(0.0);
    v_shiny_t2 = vec4(0.0);
    v_shiny_t3 = vec4(0.0);
    v_shiny_d0 = 0.0;
    if (shiny.opt.x > 0.5) {
        float t = clamp((position.z * shiny.params.x + SHINY_STEP.x) * SHINY_STEP.y, 0.0, 1.0);
        v_shiny_d0 = clamp((1.0 - (t * SHINY_STEP.z + SHINY_STEP.w) * t * t) * shiny.params.y, 0.0, 1.0);
        vec3 n = normal;
        vec3 e = normalize(push.camera_pos.xyz - position);
        if (shiny.opt.y > 0.5) {
            // T = normalize(-N.z, N.y, 0), B the game's own swizzled product.
            vec3 tg = vec3(-n.z, n.y, 0.0) * inversesqrt(max(n.z * n.z + n.y * n.y, 1e-12));
            vec3 bn = n.yzx * tg.yzx - tg * n.zxy;
            float ns = shiny.params.w;
            v_shiny_t1 = vec4(bn.x * ns, bn.y * ns, bn.z, e.x);
            v_shiny_t2 = vec4(tg.z * ns, tg.x * ns, tg.y, e.y);
            v_shiny_t3 = vec4(n.x * ns, n.y * ns, n.z, e.z);
        } else {
            // Per-vertex program: R = 2(E.N)N - E with N renormalised.
            vec3 nn = normalize(n);
            v_shiny_t1 = vec4(2.0 * dot(e, nn) * nn - e, 0.0);
        }
    }
}
