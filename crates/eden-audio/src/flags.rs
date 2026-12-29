//! Sound play flag bits (the flag map).

/// The sound-type nibble.
pub const TYPE_MASK: u32 = 0x0000_000F;
/// Loop forever.
pub const LOOPING: u32 = 0x0000_0010;
/// The caller gets no handle.
pub const NO_HANDLE: u32 = 0x0000_0040;
/// The per-sound volume was set and survives `Init`.
pub const VOLUME_SET: u32 = 0x0000_0080;
/// Pan valid.
pub const PAN_SET: u32 = 0x0000_0100;
/// Pitch valid.
pub const PITCH_SET: u32 = 0x0000_0200;
/// 3-D positional.
pub const POSITIONAL: u32 = 0x0000_0400;
/// Position updatable.
pub const MOVABLE: u32 = 0x0000_0800;
/// Use the per-sound radius.
pub const RADIUS: u32 = 0x0000_1000;
/// Priority bump for types 0/1 (UI plays set it).
pub const LOCAL_PLAYER: u32 = 0x0000_2000;
/// Loop for the given time, ms.
pub const TIMED_LOOP: u32 = 0x0000_4000;
/// On a music head: do not pre-empt.
pub const NO_PREEMPT: u32 = 0x0000_8000;
/// The category id is valid.
pub const CATEGORY_VALID: u32 = 0x0004_0000;
/// Volume envelope active.
pub const VOLUME_ENVELOPE: u32 = 0x0008_0000;
/// Pitch envelope active.
pub const PITCH_ENVELOPE: u32 = 0x0010_0000;
/// Pan envelope active.
pub const PAN_ENVELOPE: u32 = 0x0020_0000;
/// Streaming (GWToolbox's `SND_FLAG_STREAMING`).
pub const STREAMING: u32 = 0x4000_0000;
/// Set by the client's play on the no-handle path.
pub const NO_HANDLE_PLAYED: u32 = 0x8000_0000;

/// Bits the public 2-D sound play refuses.
pub const SND_PLAY_NOT_ALLOWED: u32 = 0xF000_1F80;
/// Bits the public 3-D sound play refuses.
pub const SND_PLAY_3D_NOT_ALLOWED: u32 = 0xF000_0380;
/// The flags of the UI's local-player sound effect: type 2, no handle, `0x2000`.
/// The client's UI sounds all pass these.
pub const UI_EFFECT: u32 = 0x2042;
