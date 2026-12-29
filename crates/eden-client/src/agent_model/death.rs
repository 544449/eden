//! The model half of death and resurrection, played by [`super::AgentAnimator::death`] /
//! [`super::AgentAnimator::resurrect`].
//!
//! - On death (`240` / `241` setting the dead status bit `0x10`): the health fields are
//!   cleared, the selection, links and weapons go, and the death fall plays; when it ends its
//!   last frame holds, and the shadow fades over 5 s. A corpse keeps the corpse pose whatever
//!   the motion.
//! - An agent that is already dead when it appears lies as a corpse at once.
//! - On resurrection the weapons return and the get-up plays, then the default animation.
//!
//! **Not here**: the weapon unequip / re-equip on the corpse, the shadow fade, the consider
//! colour, the name and selection updates, the ground items made visible.

use crate::world::CharAnimation;

/// The dead status bit.
pub const STATUS_DEAD: u32 = crate::agent_stats::STATUS_DEAD;
/// `0x3e`: the death fall.
pub const DEATH_STATE: CharAnimation = 0x3e;
/// `0x3d`: the corpse pose, the default animation of a corpse.
pub const CORPSE_STATE: CharAnimation = 0x3d;
/// `0x22`: the resurrection's get-up.
pub const RESURRECT_STATE: CharAnimation = 0x22;
