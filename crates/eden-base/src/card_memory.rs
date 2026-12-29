//! OURS: the warning that other programs leave the graphics card too little
//! memory for a map (`eden_render::card_memory`). A map's load has it asked on
//! a thread beside its own, which waits for no answer; the loading screen shows
//! the warning while the map loads, and the chat says it once until there is
//! room again.
//! Nothing else changes by itself.

use std::sync::atomic::{AtomicBool, Ordering};

use eden_client::eden_text::EdenText;
use eden_render::card_memory::{CardMemory, CardProbe, CardUse};

/// The warning, on the loading screen and in the chat.
pub const WARNING: EdenText = EdenText::CardMemoryShort;

/// What the last map load found, for the frame thread.
pub static CARD: Watch = Watch::new();

/// The last answer, and whether the chat said it.
#[derive(Debug)]
pub struct Watch {
    short: AtomicBool,
    said: AtomicBool,
    /// Eden was over its budget at the last look ([`Self::went_over`]).
    over: AtomicBool,
}

impl Watch {
    const fn new() -> Self {
        Self {
            short: AtomicBool::new(false),
            said: AtomicBool::new(false),
            over: AtomicBool::new(false),
        }
    }

    /// A map load begins: asks `probe`, `None` without a renderer, on a thread
    /// of its own, for the first answer can take a while.
    pub fn ask(&'static self, probe: Option<CardProbe>) {
        self.ask_beside(move || probe.as_ref().and_then(CardProbe::ask));
    }

    /// [`Self::ask`] with the question itself. Without a thread it is not
    /// asked, and the last answer stands.
    fn ask_beside(&'static self, question: impl FnOnce() -> Option<CardMemory> + Send + 'static) {
        let asked = std::thread::Builder::new()
            .name("card-memory".into())
            .spawn(move || self.answer(question));
        if let Err(error) = asked {
            tracing::warn!(%error, "map: the card's memory was not asked");
        }
    }

    /// Asks, and says in the log how long the answer took.
    fn answer(&self, question: impl FnOnce() -> Option<CardMemory>) {
        let began = std::time::Instant::now();
        let memory = question();
        crate::load_clock::report_since("map: the card's memory was asked", began);
        tracing::info!(?memory, "map: the card's memory");
        if self.found(memory) {
            crate::report(&format_args!(
                "the graphics card is short of memory: {memory:?}"
            ));
        }
    }

    /// Notes the answer; whether it is too little.
    fn found(&self, memory: Option<CardMemory>) -> bool {
        let short = memory.is_some_and(CardMemory::is_short);
        self.short.store(short, Ordering::Release);
        if !short {
            self.said.store(false, Ordering::Release);
        }
        short
    }

    /// Whether the log owes a line on `usage`: Eden has gone over its budget
    /// since the last answer. Then the driver moves its pictures off the card
    /// and back, which costs far more than drawing them.
    pub fn went_over(&self, usage: Option<CardUse>) -> bool {
        let over = usage.is_some_and(CardUse::is_over);
        !self.over.swap(over, Ordering::AcqRel) && over
    }

    /// Whether the card is short: the loading screen's line.
    pub fn is_short(&self) -> bool {
        self.short.load(Ordering::Acquire)
    }

    /// Whether the chat owes the warning.
    pub fn owes_line(&self) -> bool {
        self.is_short() && !self.said.load(Ordering::Acquire)
    }

    /// The chat said it.
    pub fn said(&self) {
        self.said.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::arithmetic_side_effects)]

    use std::time::{Duration, Instant};

    use super::Watch;
    use eden_render::card_memory::{CardMemory, CardUse};

    /// The log names the budget passed once, and again after Eden was within
    /// it; a driver that tells nothing is no budget passed.
    ///
    /// Fails when the last answer is not kept.
    #[test]
    fn the_log_names_a_budget_passed_once() {
        let of = |used| Some(CardUse { used, budget: 100 });
        let watch = Watch::new();
        assert!(!watch.went_over(None) && !watch.went_over(of(100)));
        assert!(watch.went_over(of(101)) && !watch.went_over(of(150)));
        assert!(!watch.went_over(of(99)) && watch.went_over(of(101)));
    }

    /// A map's load does not wait for the answer; the loading screen has it as
    /// soon as it comes.
    ///
    /// Fails when asked on the caller's thread.
    #[test]
    fn a_load_does_not_wait_for_the_card_s_answer() {
        static WATCH: Watch = Watch::new();
        let (go, gate) = std::sync::mpsc::channel::<()>();
        WATCH.ask_beside(move || {
            let let_go = gate.recv_timeout(Duration::from_secs(5)).is_ok();
            let left = if let_go { 0 } else { 16 << 30 };
            Some(CardMemory {
                size: 16 << 30,
                left,
            })
        });
        assert!(!WATCH.is_short(), "nothing has answered yet");
        go.send(()).expect("the question still waits");
        let until = Instant::now() + Duration::from_secs(10);
        while !WATCH.is_short() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(WATCH.is_short());
    }

    /// The chat says it once, and again after there was room.
    ///
    /// Fails when `said` is kept while there is room.
    #[test]
    fn the_chat_warns_once_until_there_is_room() {
        let size = 16 << 30;
        let full = Some(CardMemory { size, left: 0 });
        let room = Some(CardMemory { size, left: size });
        let watch = Watch::new();
        assert!(!watch.found(None) && !watch.owes_line());
        assert!(watch.found(full) && watch.is_short() && watch.owes_line());
        watch.said();
        assert!(watch.found(full) && watch.is_short() && !watch.owes_line());
        assert!(!watch.found(room) && !watch.is_short() && !watch.owes_line());
        assert!(watch.found(full) && watch.owes_line());
    }
}
