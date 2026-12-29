// OURS: what `dx9s.vert` tells the linked fragment libraries of a pass: to
// `dx9s_surface.frag` the bits of `v_surface_world.w`.

// The pass takes the weather.
const int GAME_PASS_WEATHER = 1;
// The sun's shadow holds the sun's change since the constants too.
const int GAME_PASS_SUN_FOLLOWS = 2;
// oD0 is light; oD1 is, and what the lamps give is in it.
const int GAME_PASS_LIGHT_0 = 4;
const int GAME_PASS_LIGHT_1 = 8;
// The light is in the textures, times the rig's painted light.
const int GAME_PASS_PAINTED = 16;
// oD0 and oD1 hold half of the light.
const int GAME_PASS_HALVED = 32;
// The sun is in the light the pass takes.
const int GAME_PASS_SUN = 64;
// The pixel program lights with the sun by itself.
const int GAME_PASS_READS_SUN = 128;
// The part's passes are multiplied with each other.
const int GAME_PASS_LAYERED = 256;

// And to `dx9s_light.frag` the bits of `v_lit`.

// oD0 / oD1 is light, and no stage wrote over it.
const uint GAME_LIT_HOLDS_0 = 1u;
const uint GAME_LIT_HOLDS_1 = 2u;
// The lights are split: the sun alone in oD0, the rest in oD1.
const uint GAME_LIT_DUAL = 4u;
// oD0 and oD1 hold half of the light.
const uint GAME_LIT_HALVED = 8u;
// The mesh has no normal: its light is 1.
const uint GAME_LIT_NO_NORMAL = 16u;
// No directional reaches the pass.
const uint GAME_LIT_SUNLESS = 32u;
// The character zone's lights, not the scene's.
const uint GAME_LIT_ZONE = 64u;
// The pass takes the screen AO.
const uint GAME_LIT_AO = 128u;
// The draw reads the screen masks.
const uint GAME_LIT_MASKS = 256u;
// The program or the weather lights with the sun by itself.
const uint GAME_LIT_SEES_SUN = 512u;
// The sun has changed since the program's constants were filled.
const uint GAME_LIT_SUN_FOLLOWS = 1024u;
