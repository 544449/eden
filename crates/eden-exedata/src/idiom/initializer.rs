//! Tables the program computes when it starts.
//!
//! Some of the client's compiled-in data is all zeros in the file and filled by a startup
//! function. This module finds the function that first stores to a given address ([`find`]) and
//! runs it over the file's bytes ([`run`]), handing back every 4-byte store to a fixed address.
//! It knows nothing about what the values mean: no vertex, no stride, no type. A typed reader
//! lives in another crate (`eden_client::ui_card_mesh`).
//!
//! # What runs
//!
//! Only a small set of loads and stores of numbers, with nothing that branches. Anything else is
//! a fault. The loaded values are exact `f32`s, and no arithmetic touches them, so no rounding
//! question arises.
//!
//! # Parser questions
//!
//! - Minimum valid input: the start of a function, instructions of the supported set, and a
//!   return, within [`MAX_STEPS`] instructions.
//! - Maximum allocation: the stores (`writes`) and the local values, at most [`MAX_STEPS`]
//!   entries each (one per instruction), and a number stack of 8.
//! - Truncation, an unknown or invalid instruction, a stack over- or underflow, a load the caller
//!   cannot serve, a local read before it is written, or the step limit: [`InitializerError`],
//!   never a panic. Nothing jumps and every step moves forward, so a run ends.
//!   `fuzz/fuzz_targets/initializer.rs` is the standing check.

use std::collections::HashMap;

use crate::pe::PeImage;

/// A run longer than this many instructions is refused.
pub const MAX_STEPS: usize = 20_000;
/// How far before the first store the function's start may be, bytes.
pub const PROLOGUE_WINDOW: usize = 0x2_0000;

/// The absolute stores of a run: address to the 4 bytes last stored there.
pub type Writes = HashMap<u32, [u8; 4]>;

/// Why an initializer could not be found or run. Offsets are into the code
/// slice the caller passed; nothing carries bytes from the image.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum InitializerError {
    /// Nothing in the code stores to the address, or no function start precedes the first store
    /// within [`PROLOGUE_WINDOW`].
    #[error("no initializer stores to {va:#010x}")]
    NotFound {
        /// The address searched for.
        va: u32,
    },
    /// An unsupported instruction, a stack fault, an unserved load or truncation, at this offset.
    #[error("the initializer faulted at code offset {at:#x}")]
    Fault {
        /// Offset of the instruction.
        at: usize,
    },
    /// No return within [`MAX_STEPS`] instructions.
    #[error("the initializer ran past {MAX_STEPS} instructions")]
    StepLimit,
}

/// The offset in `code` of the function that first stores to `va`: the nearest function start
/// before that store.
///
/// # Errors
///
/// [`InitializerError::NotFound`].
pub fn find(code: &[u8], va: u32) -> Result<usize, InitializerError> {
    let at = va.to_le_bytes();
    let stores: [&[u8]; 4] = [&[0xA3], &[0xD9, 0x1D], &[0xD9, 0x15], &[0xC7, 0x05]];
    let not_found = InitializerError::NotFound { va };
    let first = stores
        .iter()
        .filter_map(|op| {
            let needle: Vec<u8> = op.iter().chain(&at).copied().collect();
            code.windows(needle.len())
                .position(|w| w == needle.as_slice())
        })
        .min()
        .ok_or(not_found.clone())?;
    let floor = first.saturating_sub(PROLOGUE_WINDOW);
    (floor..first)
        .rev()
        .find(|&at| code.get(at..at.saturating_add(3)) == Some(&[0x55, 0x8B, 0xEC][..]))
        .ok_or(not_found)
}

/// Runs the function starting at `code[start]` to its return and returns its stores to fixed
/// addresses. `read` serves 4 bytes at an address the run loads without having stored there;
/// `None` is a fault.
///
/// # Errors
///
/// [`InitializerError::Fault`] or [`InitializerError::StepLimit`].
pub fn run(
    code: &[u8],
    start: usize,
    read: &dyn Fn(u32) -> Option<[u8; 4]>,
) -> Result<Writes, InitializerError> {
    let fault = |at: usize| InitializerError::Fault { at };
    let mut m = Machine {
        fpu: Vec::with_capacity(8),
        eax: [0; 4],
        frame: HashMap::new(),
        writes: HashMap::new(),
        read,
    };
    if code.get(start..start.saturating_add(3)) != Some(&[0x55, 0x8B, 0xEC][..]) {
        return Err(fault(start));
    }
    let mut at = start.checked_add(3).ok_or(fault(start))?;
    match code.get(at..at.saturating_add(2)) {
        Some(&[0x83, 0xEC]) => at = at.checked_add(3).ok_or(fault(at))?,
        Some(&[0x81, 0xEC]) => at = at.checked_add(6).ok_or(fault(at))?,
        _ => {}
    }
    for _ in 0..MAX_STEPS {
        match m.step(code, at).ok_or(fault(at))? {
            Step::Next(next) => at = next,
            Step::Done => return Ok(m.writes),
        }
    }
    Err(InitializerError::StepLimit)
}

/// [`find`] and [`run`] for the initializer that stores to `va`, with every
/// load served by [`const_bytes`]: only constant sections are trusted.
///
/// # Errors
///
/// As [`find`] and [`run`].
pub fn writes_to(image: &PeImage<'_>, code: &[u8], va: u32) -> Result<Writes, InitializerError> {
    let start = find(code, va)?;
    let read = |at: u32| const_bytes(image, at, 4).and_then(|b| b.first_chunk::<4>().copied());
    run(code, start, &read)
}

/// `len` bytes at `va` from an initialized, **not writable** section: a
/// writable section's file bytes are its values before startup code runs.
pub fn const_bytes<'a>(image: &PeImage<'a>, va: u32, len: u32) -> Option<&'a [u8]> {
    let section = image.section_for_va(u64::from(va), len)?;
    let rva = u32::try_from(u64::from(va).checked_sub(image.image_base())?).ok()?;
    let constant = section.initialized_data && !section.writable;
    (constant && section.has_raw_bytes(rva, len))
        .then(|| image.read_va(u64::from(va), len).ok())
        .flatten()
}

/// A memory operand: a fixed address, or a local.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operand {
    Abs(u32),
    Frame(i32),
}

/// The memory operand at `code[at]` and its length. Only the two supported kinds are accepted.
fn operand(code: &[u8], at: usize) -> Option<(Operand, usize)> {
    let modrm = *code.get(at)?;
    let disp = |n: usize| code.get(at.checked_add(1)?..at.checked_add(1)?.checked_add(n)?);
    match (modrm >> 6, modrm & 7) {
        (0, 5) => {
            let b = disp(4)?.first_chunk::<4>()?;
            Some((Operand::Abs(u32::from_le_bytes(*b)), 5))
        }
        (1, 5) => {
            let b = disp(1)?.first_chunk::<1>()?;
            Some((Operand::Frame(i32::from(i8::from_le_bytes(*b))), 2))
        }
        (2, 5) => {
            let b = disp(4)?.first_chunk::<4>()?;
            Some((Operand::Frame(i32::from_le_bytes(*b)), 5))
        }
        _ => None,
    }
}

/// Whether the run goes on after one instruction.
enum Step {
    /// Go on at this offset.
    Next(usize),
    /// The return: the run is done.
    Done,
}

/// The run's state: the number stack, one scratch value, the locals and the fixed-address stores.
struct Machine<'r> {
    fpu: Vec<f32>,
    eax: [u8; 4],
    frame: HashMap<i32, [u8; 4]>,
    writes: Writes,
    read: &'r dyn Fn(u32) -> Option<[u8; 4]>,
}

impl Machine<'_> {
    fn load(&self, at: Operand) -> Option<[u8; 4]> {
        match at {
            // A local never written is a fault, not a zero.
            Operand::Frame(d) => self.frame.get(&d).copied(),
            Operand::Abs(va) => self.writes.get(&va).copied().or_else(|| (self.read)(va)),
        }
    }

    fn store(&mut self, at: Operand, value: [u8; 4]) {
        match at {
            Operand::Frame(d) => {
                self.frame.insert(d, value);
            }
            Operand::Abs(va) => {
                self.writes.insert(va, value);
            }
        }
    }

    /// The `i`th value from the top of the stack.
    fn st(&mut self, i: u8) -> Option<&mut f32> {
        let at = self.fpu.len().checked_sub(1)?.checked_sub(usize::from(i))?;
        self.fpu.get_mut(at)
    }

    fn push(&mut self, v: f32) -> Option<()> {
        // The stack holds eight values.
        (self.fpu.len() < 8).then(|| self.fpu.push(v))
    }

    /// One instruction at `code[at]`; `None` on a fault.
    fn step(&mut self, code: &[u8], at: usize) -> Option<Step> {
        let op = *code.get(at)?;
        let modrm_at = at.checked_add(1)?;
        let modrm = code.get(modrm_at).copied();
        let next = match op {
            0xD9 => self.fpu_d9(code, modrm_at)?,
            0xDD => self.fpu_dd(modrm?)?,
            0xA1 | 0xA3 => {
                let b = code
                    .get(modrm_at..modrm_at.checked_add(4)?)?
                    .first_chunk::<4>()?;
                let place = Operand::Abs(u32::from_le_bytes(*b));
                if op == 0xA1 {
                    self.eax = self.load(place)?;
                } else {
                    self.store(place, self.eax);
                }
                5
            }
            0x8B if modrm == Some(0xE5) => 2,
            0x8B | 0x89 if modrm.is_some_and(|m| m & 0x38 == 0) => {
                let (place, len) = operand(code, modrm_at)?;
                if op == 0x8B {
                    self.eax = self.load(place)?;
                } else {
                    self.store(place, self.eax);
                }
                len.checked_add(1)?
            }
            // A constant store; any other variant is refused.
            0xC7 if modrm.is_some_and(|m| m & 0x38 == 0) => {
                let (place, len) = operand(code, modrm_at)?;
                let imm_at = modrm_at.checked_add(len)?;
                let b = code
                    .get(imm_at..imm_at.checked_add(4)?)?
                    .first_chunk::<4>()?;
                self.store(place, *b);
                len.checked_add(5)?
            }
            0x5D => 1,
            0xC3 => return Some(Step::Done),
            _ => return None,
        };
        Some(Step::Next(at.checked_add(next)?))
    }

    /// Loads, stores, pushes of 0 and 1, copies and exchanges. The instruction's length.
    fn fpu_d9(&mut self, code: &[u8], modrm_at: usize) -> Option<usize> {
        let modrm = *code.get(modrm_at)?;
        match modrm {
            0xEE => self.push(0.0).map(|()| 2),
            0xE8 => self.push(1.0).map(|()| 2),
            0xC0..=0xC7 => {
                let v = *self.st(modrm.checked_sub(0xC0)?)?;
                self.push(v).map(|()| 2)
            }
            0xC8..=0xCF => {
                let top = *self.st(0)?;
                let swapped = std::mem::replace(self.st(modrm.checked_sub(0xC8)?)?, top);
                *self.st(0)? = swapped;
                Some(2)
            }
            _ => {
                let (place, len) = operand(code, modrm_at)?;
                match (modrm >> 3) & 7 {
                    0 => {
                        let v = f32::from_le_bytes(self.load(place)?);
                        self.push(v)?;
                    }
                    2 => {
                        let v = *self.st(0)?;
                        self.store(place, v.to_le_bytes());
                    }
                    3 => {
                        let v = self.fpu.pop()?;
                        self.store(place, v.to_le_bytes());
                    }
                    _ => return None,
                }
                len.checked_add(1)
            }
        }
    }

    /// Copy the top into another slot, with or without removing it. The instruction's length.
    fn fpu_dd(&mut self, modrm: u8) -> Option<usize> {
        let top = *self.st(0)?;
        match modrm {
            0xD0..=0xD7 => *self.st(modrm.checked_sub(0xD0)?)? = top,
            0xD8..=0xDF => {
                *self.st(modrm.checked_sub(0xD8)?)? = top;
                self.fpu.pop()?;
            }
            _ => return None,
        }
        Some(2)
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects,
        clippy::float_cmp,
        clippy::integer_division,
        reason = "test fixtures"
    )]

    use super::*;

    /// Constants at 0x1000.. (1.5, -2.25); the program copies them in every supported way.
    fn program() -> (Vec<u8>, impl Fn(u32) -> Option<[u8; 4]>) {
        let code = vec![
            0x55, 0x8B, 0xEC, 0x83, 0xEC, 0x20, // the start, with room for locals
            0xD9, 0x05, 0x00, 0x10, 0, 0, // 1.5 is read
            0xD9, 0x5D, 0xF8, // and kept in a local
            0xD9, 0x05, 0x04, 0x10, 0, 0, // -2.25 is read
            0xD9, 0xEE, // a zero
            0xD9, 0xC9, // the top two change places
            0xD9, 0x15, 0x00, 0x20, 0, 0, // -2.25 goes to 0x2000
            0xDD, 0xD8, // the top is dropped
            0xD9, 0x1D, 0x04, 0x20, 0, 0, // 0.0 goes to 0x2004
            0x8B, 0x45, 0xF8, // the local is read
            0xA3, 0x08, 0x20, 0, 0, // 1.5 goes to 0x2008
            0xD9, 0xE8, // a one
            0xD9, 0x1D, 0x0C, 0x20, 0, 0, // 1.0 goes to 0x200c
            0xC7, 0x05, 0x10, 0x20, 0, 0, 0x78, 0x56, 0x34, 0x12, // a constant goes to 0x2010
            0xA1, 0x00, 0x10, 0, 0, // 1.5 is read again
            0x89, 0x45, 0xF4, // and kept in a second local
            0x8B, 0xE5, 0x5D, 0xC3, // the return
        ];
        let read = |va: u32| match va {
            0x1000 => Some(1.5_f32.to_le_bytes()),
            0x1004 => Some((-2.25_f32).to_le_bytes()),
            _ => None,
        };
        (code, read)
    }

    #[test]
    fn a_run_loads_stores_exchanges_and_moves() {
        let (code, read) = program();
        let w = run(&code, 0, &read).unwrap();
        let f = |va: u32| f32::from_le_bytes(w[&va]);
        assert_eq!(f(0x2000), -2.25, "the exchange put the constant on top");
        assert_eq!(f(0x2004), 0.0);
        assert_eq!(f(0x2008), 1.5, "through EAX and the frame");
        assert_eq!(f(0x200c), 1.0);
        assert_eq!(w[&0x2010], [0x78, 0x56, 0x34, 0x12]);
        assert_eq!(w.len(), 5, "frame stores are not absolute writes");
    }

    #[test]
    fn a_run_refuses_faults_instead_of_guessing() {
        let (code, read) = program();
        let fault = |at| Err(InitializerError::Fault { at });
        // An unknown instruction where the first store was.
        let mut bad = code.clone();
        bad[12] = 0xD8;
        bad[13] = 0x4D;
        assert_eq!(run(&bad, 0, &read), fault(12));
        // An unreadable constant.
        let none = |_: u32| None;
        assert_eq!(run(&code, 0, &none), fault(6));
        // Truncated before the return.
        assert_eq!(
            run(&code[..code.len() - 1], 0, &read),
            fault(code.len() - 1)
        );
        // A stack underflow: a store with nothing loaded.
        let under = [0x55, 0x8B, 0xEC, 0xD9, 0x1D, 0, 0x20, 0, 0, 0xC3];
        assert_eq!(run(&under, 0, &read), fault(3));
        // A stack overflow: nine values pushed.
        let mut over = vec![0x55, 0x8B, 0xEC];
        for _ in 0..9 {
            over.extend([0xD9, 0xEE]);
        }
        over.push(0xC3);
        assert_eq!(run(&over, 0, &read), fault(19));
        // Not at a function start.
        assert_eq!(run(&code, 1, &read), fault(1));
        // A load of a local with nothing stored there.
        let unwritten = [0x55, 0x8B, 0xEC, 0x8B, 0x45, 0xF8, 0xC3];
        assert_eq!(run(&unwritten, 0, &read), fault(3));
        // The second byte decides whether this is a store.
        let mut c7 = [
            0x55, 0x8B, 0xEC, 0xC7, 0x0D, 0, 0x20, 0, 0, 1, 2, 3, 4, 0xC3,
        ];
        assert_eq!(run(&c7, 0, &read), fault(3));
        c7[4] = 0x05;
        assert_eq!(run(&c7, 0, &read).unwrap()[&0x2000], [1, 2, 3, 4]);
    }

    #[test]
    fn a_run_stops_at_the_step_limit() {
        // Push then pop: two instructions that leave the stack as it was.
        let body = |pairs: usize| {
            let mut code = vec![0x55, 0x8B, 0xEC];
            for _ in 0..pairs {
                code.extend([0xD9, 0xEE, 0xDD, 0xD8]);
            }
            code.push(0xC3);
            code
        };
        let read = |_: u32| None;
        // The documented 20 000 (literal, so a changed bound shows here):
        // 20 000 instructions then the return is one too many.
        assert_eq!(
            run(&body(10_000), 0, &read),
            Err(InitializerError::StepLimit)
        );
        // One pair fewer: the return is the last step allowed.
        assert!(run(&body(9_999), 0, &read).is_ok());
    }

    #[test]
    fn find_takes_the_prologue_before_the_first_store() {
        let va = 0x0012_3450_u32;
        let store = |op: &[u8]| [op, &va.to_le_bytes()[..]].concat();
        // No store at all.
        let code = [0x55, 0x8B, 0xEC, 0x90, 0xC3];
        assert_eq!(find(&code, va), Err(InitializerError::NotFound { va }));
        // A store, but no function start before it.
        let bare = [vec![0x90; 4], store(&[0xD9, 0x1D])].concat();
        assert_eq!(find(&bare, va), Err(InitializerError::NotFound { va }));
        // A start, filler, the store: the start's offset. A later start after the store does not
        // count.
        let code = [
            vec![0xCC; 5],
            vec![0x55, 0x8B, 0xEC],
            vec![0x90; 7],
            store(&[0xA3]),
            vec![0x55, 0x8B, 0xEC],
            store(&[0xC7, 0x05]),
        ]
        .concat();
        assert_eq!(find(&code, va), Ok(5));
        // A start further back than the 0x2_0000-byte window (literal, so a changed window shows
        // here) does not count.
        let far = [
            vec![0x55, 0x8B, 0xEC],
            vec![0x90; 0x2_0000],
            store(&[0xD9, 0x15]),
        ]
        .concat();
        assert_eq!(find(&far, va), Err(InitializerError::NotFound { va }));
        let near = [
            vec![0x55, 0x8B, 0xEC],
            vec![0x90; 0x2_0000 - 3],
            store(&[0xD9, 0x15]),
        ]
        .concat();
        assert_eq!(find(&near, va), Ok(0));
    }
}
