//! The bounded queue between the session worker and the UI
//! thread, one copy for the effect, item and skill feeds (each names its
//! message type and the link's bound).
//!
//! Eden-original.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// Messages of `T`, at most `MAX` held; the session side extends, the UI side
/// takes.
#[derive(Debug)]
pub struct Inbox<T, const MAX: usize>(Arc<Mutex<VecDeque<T>>>);

impl<T, const MAX: usize> Clone for Inbox<T, MAX> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T, const MAX: usize> Default for Inbox<T, MAX> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<T, const MAX: usize> Inbox<T, MAX> {
    /// Appends messages (the session side); past `MAX` the oldest go.
    pub fn extend(&self, messages: impl IntoIterator<Item = T>) {
        let Ok(mut queue) = self.0.lock() else {
            return;
        };
        for message in messages {
            if queue.len() >= MAX {
                queue.pop_front();
            }
            queue.push_back(message);
        }
    }

    /// Takes everything queued (the UI side).
    pub fn take(&self) -> Vec<T> {
        self.0.lock().map_or_default(|mut q| q.drain(..).collect())
    }
}
