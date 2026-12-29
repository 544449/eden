//! The translated programs still in use, one per program and [`Options`]: a
//! map's parts share a few materials' programs among over a thousand, and each
//! asked for its own translation of the linked shadow code.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use super::{Options, Program, TranslateError, Translated, emit::Emitter};

/// How many modules are kept before the unused ones are first dropped.
const FIRST_SWEEP: usize = 256;

static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(|| Mutex::new(Kept::new()));

struct Kept {
    /// By program; a program has few options, compared one by one.
    modules: HashMap<Arc<Program>, Vec<Translated>>,
    count: usize,
    /// The count at which the unused modules are dropped.
    sweep_at: usize,
}

impl Kept {
    fn new() -> Self {
        Self {
            modules: HashMap::new(),
            count: 0,
            sweep_at: FIRST_SWEEP,
        }
    }

    fn get(&self, program: &Program, options: &Options) -> Option<Translated> {
        let of_program = self.modules.get(program)?;
        of_program.iter().find(|m| m.source.1 == *options).cloned()
    }

    /// Keeps `made`, or gives the one another thread kept meanwhile.
    fn keep(&mut self, made: Translated) -> Translated {
        if let Some(kept) = self.get(&made.source.0, &made.source.1) {
            return kept;
        }
        if self.count >= self.sweep_at {
            self.sweep();
        }
        let program = Arc::clone(&made.source.0);
        self.modules.entry(program).or_default().push(made.clone());
        self.count = self.count.saturating_add(1);
        made
    }

    /// Drops the modules nothing outside holds (a map left behind).
    fn sweep(&mut self) {
        self.modules.retain(|_, of_program| {
            of_program.retain(|m| m.words.shared());
            !of_program.is_empty()
        });
        self.count = self.modules.values().map(Vec::len).sum();
        self.sweep_at = self.count.saturating_mul(2).max(FIRST_SWEEP);
    }
}

/// `program` under `options`, translated once while anything uses it. A
/// refusal is not kept.
pub(super) fn translated(
    program: &Program,
    options: &Options,
) -> Result<Translated, TranslateError> {
    let held = KEPT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(program, options);
    if let Some(held) = held {
        return Ok(held);
    }
    // Outside the lock: a translation takes long beside a question.
    let made = Emitter::run(program, options)?;
    Ok(KEPT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .keep(made))
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a panic is the failure report")]
mod tests {
    use super::super::tests::{PS_1_1, options};
    use super::{FIRST_SWEEP, Kept, Options, Program, translated};
    use crate::dx9s::{Dialect, emit::Emitter};

    /// A program told apart by its `def`'s bits.
    fn program(bits: u32) -> Program {
        Program {
            version: PS_1_1,
            instructions: Vec::new(),
            defs: vec![(0, [bits; 4])],
            samplers: Vec::new(),
        }
    }

    #[test]
    fn parts_with_one_program_share_its_module() {
        let plain = options(Dialect::D3d9);
        let lit = Options { ao: true, ..plain };
        let first = translated(&program(0x51), &plain).expect("translates");
        let again = translated(&program(0x51), &plain).expect("translates");
        assert_eq!(first.words().as_ptr(), again.words().as_ptr());
        let other = translated(&program(0x51), &lit).expect("translates");
        assert_ne!(first.words().as_ptr(), other.words().as_ptr());
        assert_eq!(other.source.1, lit);
    }

    #[test]
    fn a_module_nothing_uses_is_dropped() {
        let plain = options(Dialect::D3d9);
        let make = |bits| Emitter::run(&program(bits), &plain).expect("translates");
        let mut kept = Kept::new();
        let used = kept.keep(make(0));
        for bits in 1..=u32::try_from(FIRST_SWEEP).expect("small") {
            drop(kept.keep(make(bits)));
        }
        assert_eq!(kept.count, 2, "the used one and the last");
        assert!(kept.get(&used.source.0, &plain).is_some());
        assert!(kept.get(&program(1), &plain).is_none());
    }
}
