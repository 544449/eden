// The game's world fog factor, UNCLAMPED: 1 = clear, 0 = fully fogged. The
// terrain's formula (`terrain.vert`, which keeps its own copy until it
// includes this file): a MAD on view-space depth and, when `fog_params.z > 0`,
// the height haze. `view_depth` is `clip.w` (camera.rs's perspective row is (0,
// 0, 1, 0)); `world_z` is raw game world z (up is -Z). Clamp in the fragment
// stage, never per vertex.
float world_fog(float view_depth, float world_z, vec4 fog_params) {
    float fog = view_depth * fog_params.x + fog_params.y;
    if (fog_params.z > 0.0) {
        float height = fog_params.w - world_z * fog_params.z;
        float near_ramp = 1.0 - view_depth * 0.5 * fog_params.z;
        fog = max(min(fog, height), near_ramp);
    }
    return fog;
}
