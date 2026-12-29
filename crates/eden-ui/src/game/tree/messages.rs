//! Message subscriptions: subscribe, unsubscribe, subscribed, broadcast.

use std::any::{Any, TypeId};

use super::{FrameId, Tree, input::Notify};

impl Tree {
    /// Subscribes `id` to messages of type `M` ([`Self::broadcast`]).
    /// Subscription is a SET: a second subscribe is a no-op and returns
    /// `false`. `false` for an unknown frame.
    pub fn subscribe<M: Any>(&mut self, id: FrameId) -> bool {
        if self.node(id).is_none() {
            return false;
        }
        self.subs.entry(TypeId::of::<M>()).or_default().insert(id)
    }

    /// Ends `id`'s subscription to `M`. Returns whether it was subscribed.
    /// Removing a frame ends all of its subscriptions.
    pub fn unsubscribe<M: Any>(&mut self, id: FrameId) -> bool {
        self.subs
            .get_mut(&TypeId::of::<M>())
            .is_some_and(|s| s.remove(&id))
    }

    /// Whether `id` is subscribed to `M`.
    pub fn subscribed<M: Any>(&self, id: FrameId) -> bool {
        self.subs
            .get(&TypeId::of::<M>())
            .is_some_and(|s| s.contains(&id))
    }

    /// Delivers `msg` to every frame subscribed to `M`
    /// ([`Control::message`](super::control::Control::message)), hidden and disabled frames
    /// included, oldest frame first (the order is not a contract). The dispatch
    /// properties:
    ///
    /// - Synchronous. Each recipient's notify is handed to `on_notify`
    ///   with the tree at once, before the next recipient runs.
    /// - The recipients are snapshotted at the call; a frame subscribed
    ///   during the dispatch does not get this message.
    /// - A recipient unsubscribed (or removed) during the dispatch, by an
    ///   earlier `on_notify`, does not get it.
    pub fn broadcast<M: Any>(&mut self, msg: &M, mut on_notify: impl FnMut(&mut Tree, Notify)) {
        let ty = TypeId::of::<M>();
        let snapshot: Vec<FrameId> = self
            .subs
            .get(&ty)
            .map_or_default(|s| s.iter().copied().collect());
        for id in snapshot {
            if !self.subs.get(&ty).is_some_and(|s| s.contains(&id)) {
                continue;
            }
            if let Some(Some(n)) = self.call_raw(id, |c, v| c.message(v, msg))
                && !matches!(n, Notify::Activated(a) if !self.gate_open(a))
            {
                on_notify(self, n);
            }
        }
    }
}
