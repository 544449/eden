//! The client party's membership, as the viewpoint checks ask it.

/// The client party's membership, as the two checks ask it.
pub trait ClientParty {
    /// Whether `player` is one of the party's players.
    fn has_player(&self, player: u32) -> bool;
    /// Whether `agent` is one of the party's henchmen or heroes.
    fn has_ally(&self, agent: u32) -> bool;
}
