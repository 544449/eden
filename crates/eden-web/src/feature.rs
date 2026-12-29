//! A feature's switch and its reconnect policy.
//! [`Backoff`] and [`RateLimiter`] are sans-IO: time is the caller's.

use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::watch;

use crate::policy::Gate;

/// A feature's on/off switch, shared by its settings row and its tasks.
/// Off: every call through it fails with `Error::Off`, and every task
/// spawned under it is dropped at once (its socket closes).
#[derive(Clone, Debug)]
pub struct FeatureSwitch {
    tx: Arc<watch::Sender<bool>>,
}

impl FeatureSwitch {
    /// A switch, initially `on`.
    #[must_use]
    pub fn new(on: bool) -> Self {
        Self {
            tx: Arc::new(watch::Sender::new(on)),
        }
    }

    /// Turns it on or off.
    pub fn set(&self, on: bool) {
        self.tx.send_replace(on);
    }

    /// Whether it is on.
    #[must_use]
    pub fn is_on(&self) -> bool {
        *self.tx.borrow()
    }

    /// Its state as a call's gate.
    #[must_use]
    pub fn gate(&self) -> Gate {
        Gate::new(self.is_on())
    }

    /// Resolves once the switch is off (at once if it already is).
    pub async fn turned_off(&self) {
        let mut rx = self.tx.subscribe();
        let _ = rx.wait_for(|on| !*on).await;
    }
}

/// Exponential reconnect delays from `base`, doubling, never above `max`;
/// [`Self::reset`] after a connection that worked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backoff {
    base: Duration,
    max: Duration,
    next: Duration,
}

impl Backoff {
    /// Starting at `base`, bounded by `max` (`max` at least `base`).
    #[must_use]
    pub fn new(base: Duration, max: Duration) -> Self {
        Self {
            base,
            max: max.max(base),
            next: base,
        }
    }

    /// The delay before the next attempt; the one after doubles, up to the
    /// bound.
    pub fn delay(&mut self) -> Duration {
        let now = self.next;
        self.next = self.next.saturating_mul(2).min(self.max);
        now
    }

    /// Back to `base`.
    pub fn reset(&mut self) {
        self.next = self.base;
    }
}

/// GWToolbox's `RateLimiter` (`Utils/RateLimiter.cpp`, "transaction rate
/// limiting"): each connection costs `cost`; one is refused when the debt
/// it would leave reaches `max`. GWToolbox's feeds use 30 s / 60 s
/// (`TradeWindow.cpp` 59–60, `PartySearchWindow.cpp` 35–36,
/// `PartyBroadcastModule.cpp` 139).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateLimiter {
    time: Instant,
    cost: Duration,
    max: Duration,
}

/// GWToolbox's feed connection cost.
pub const FEED_CONNECTION_COST: Duration = Duration::from_secs(30);
/// GWToolbox's feed connection debt bound.
pub const FEED_CONNECTION_MAX: Duration = Duration::from_secs(60);

impl RateLimiter {
    /// A limiter at `now` (GWToolbox's constructor takes the clock).
    #[must_use]
    pub const fn new(now: Instant, cost: Duration, max: Duration) -> Self {
        Self {
            time: now,
            cost,
            max,
        }
    }

    /// `AddTime(cost, max)`: whether a connection may start at `now`; when
    /// it may, its cost is added.
    pub fn try_take(&mut self, now: Instant) -> bool {
        if now > self.time {
            self.time = now;
        }
        let Some(new_time) = self.time.checked_add(self.cost) else {
            return false;
        };
        if now >= new_time || new_time.saturating_duration_since(now) >= self.max {
            return false;
        }
        self.time = new_time;
        true
    }

    /// How long until [`Self::try_take`] can succeed (zero: now).
    #[must_use]
    pub fn wait(&self, now: Instant) -> Duration {
        let base = self.time.max(now);
        let due = base
            .checked_add(self.cost)
            .and_then(|t| t.checked_sub(self.max));
        due.map_or(Duration::ZERO, |due| due.saturating_duration_since(now))
            .saturating_add(Duration::from_millis(1))
    }
}
