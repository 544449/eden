//! Sweeping superseded index generations.
//!
//! Eden-original; no reference-project provenance.
//!
//! **This is the other half of `checkpoint`, not half of compaction.** That is
//! *segment retirement*: a different object, a different producer (compaction),
//! a different release rule (refcount-free), and a different failure path (the
//! dead-segment list). Superseded *index generations* are the design's, and their
//! producer — [`checkpoint`] — is built and shipping. Every [`checkpoint`]
//! publishes a fresh `NNNNNNNNNN.idx` and an empty `NNNNNNNNNN.log` and leaves
//! the previous generation's pair on disk; without this module `index/` grows by
//! one pair per checkpoint forever.
//!
//! # The clock is GENERATIONS, not seconds
//!
//! Not a duration, for a reason that disposes of a whole family of designs: a
//! wall clock cannot bound the hazard. The window is between a reader's
//! superblock read and its open of the file that superblock names, and a
//! stalled process — page fault, AV scan, suspend — makes that window
//! unbounded. Sixty seconds is a probability, not a guarantee. It bounds
//! nothing about disk either, since checkpoints are driven by
//! [`CHECKPOINT_THRESHOLD_BYTES`] rather than by time.
//!
//! So the rule is a **rank**: keep the generations the superblock names, plus
//! the [`GENERATIONS_KEPT`] highest published generations below them. No timer,
//! no wall clock, nothing to poll, and nothing that a clock step can move.
//!
//! # Why this discards no data
//!
//! **A superseded index generation contains no byte the committed one does
//! not.** [`checkpoint`] writes the whole in-memory index — snapshot plus every
//! replayed delta — as the new `.idx` and syncs it *before* the superblock names
//! it, so generation *A*'s content is strictly contained in generation *B* for
//! every `B > A`. `heap/` is untouched. That containment is what makes the sweep
//! safe at all, and it is what compaction does **not** have: compaction destroys
//! bytes and this destroys a redundant snapshot of an index.
//!
//! It is also why nothing here is journalled and nothing is shown to the user.
//! A correct sweep's effect is a pure function of the superblock, so a record
//! would only restate it; an interrupted sweep leaves a subset deleted, which is
//! indistinguishable from a completed earlier sweep and needs no cleanup.
//!
//! # A held index position cannot dangle
//!
//! The reclamation hazard for a *reader* is holding a physical position while
//! storage moves underneath. It does not reach a held [`crate::format::index`]
//! entry, and the reason is structural rather than lucky: the `.idx` is read
//! **wholly into memory** at open (`read_whole` then `IndexSnapshot::parse`,
//! never mapped — the design forbids `mmap` anywhere in this layer), and the entries it
//! yields name a `segment` and an `offset`, never a position inside the `.idx`.
//! **Segments are never retired**, since nothing produces a dead one without
//! compaction. So a reader holding an `Arc<IndexSnapshot>` across a sweep keeps
//! a consistent view whose every location still resolves.
//!
//! The only window is a reader that is *opening or refreshing* — reading the
//! superblock and then the files it names. That window is real, and it is
//! closed by the retry in [`crate::container`], not by this module.
//!
//! # What is deliberately not swept
//!
//! - **Anything the superblock names.** Including the *other* slot's: see
//!   `sweep_index_generations`, which takes both.
//! - **Anything numbered above them.** That is the debris of a checkpoint that
//!   wrote its files and died before the superblock — unreferenced, but
//!   deleting a file a superblock might yet name is the one mistake with no
//!   recovery. It is also unnecessary: the next checkpoint takes a higher
//!   generation still, which puts the debris below the named line and the next
//!   sweep collects it by the ordinary rule, with no special case.
//! - **Anything whose name is not exactly what this crate writes.** See
//!   `parse_generation_file`.
//! - **Segments.** Segment retirement, with no producer; see
//!   [`crate::container`]'s module docs.
//!
//! [`checkpoint`]: crate::writer::ContainerWriter::checkpoint
//! [`CHECKPOINT_THRESHOLD_BYTES`]: crate::format::log::CHECKPOINT_THRESHOLD_BYTES

use crate::format::log::{index_log_name, index_snapshot_name};
use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// How many superseded index generations are kept below the named ones.
///
/// **This is the only copy of that number**, with the configuration it was
/// derived in recorded beside it so
/// it can be re-derived rather than re-guessed: 150k entries x 32 B = 4.8 MB per
/// `.idx`, and a `.log` capped at 8 MiB by
/// [`CHECKPOINT_THRESHOLD_BYTES`](crate::format::log::CHECKPOINT_THRESHOLD_BYTES),
/// so each generation costs ~12.8 MB.
///
/// **The resident bound is 4 x ~12.8 MB = ~51 MB worst case**: the window is
/// `named.len() + GENERATIONS_KEPT`:
/// [`checkpoint`](crate::writer::ContainerWriter::checkpoint) reads the
/// superblock's valid slots *after* publishing, when the two slots always name
/// two **different** index generations, and `keep_set` then keeps
/// [`GENERATIONS_KEPT`] more strictly below the lower of them. Four.
///
/// **The constant's name is right**: these are the generations kept *below
/// the named ones*, disjoint from `named`. Counting one named generation would
/// break it, by spending one of the two rank slots on the fallback slot's own
/// generation.
///
/// Two is what makes a reader have to be stalled across **four** checkpoints
/// inside its own read window to lose the race — and each retry races a fresh
/// window.
pub const GENERATIONS_KEPT: usize = 2;

/// Which of an index generation's two files a name denotes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum GenerationFile {
    /// `NNNNNNNNNN.idx`
    Snapshot,
    /// `NNNNNNNNNN.log`
    Log,
}

/// What a sweep removed.
///
/// Every field counts a thing that **happened**, so two sweeps' reports add
/// (`Swept::absorb`). Counts of what was *retained* are deliberately not
/// fields: they describe a moment rather than an event, and they would
/// double-count the same file across successive sweeps.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Swept {
    /// Index generations removed **in full**.
    ///
    /// A generation that lost only one of its two files is not counted, so a
    /// retry across two sweeps reports one generation rather than two.
    pub generations: u64,
    /// Files removed.
    pub files: u64,
    /// Bytes reclaimed, counted only for files that were actually removed.
    pub bytes: u64,
    /// Deletes that failed. The file stays superseded and the next checkpoint's
    /// sweep tries again.
    pub failed: u64,
}

impl Swept {
    /// Adds another sweep's counts to this one.
    pub(crate) fn absorb(&mut self, other: Self) {
        self.generations = self.generations.saturating_add(other.generations);
        self.files = self.files.saturating_add(other.files);
        self.bytes = self.bytes.saturating_add(other.bytes);
        self.failed = self.failed.saturating_add(other.failed);
    }
}

/// One superseded generation and the files it owns.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Victim {
    generation: u64,
    /// Each file to remove and its length. Both of a generation's files go
    /// together: `read_published` reads the `.idx` **and** the `.log`, so a
    /// swept `.log` beside a kept `.idx` is the same race with a subtler
    /// symptom.
    files: Vec<(PathBuf, u64)>,
}

/// Removes superseded index generations from `index_dir`.
///
/// `named` is the `index_generation` of **every live superblock slot**, not just
/// the winning one, and that is a correctness requirement rather than caution.
/// [`checkpoint`](crate::writer::ContainerWriter::checkpoint) writes two
/// superblocks — a commit at generation `G` still naming the old index, then
/// `G + 1` naming the new one — so immediately afterwards the two slots name
/// **two different index generations**. A sweep keyed on the winner alone
/// deletes the index the fallback slot names, and the design's whole guarantee
/// (*"at least one slot is intact"*) is gone until the next superblock write,
/// which may never come if the writer idles.
///
/// Everything strictly below `min(named)` except the [`GENERATIONS_KEPT`]
/// highest is removed — see `keep_set` for why the floor is
/// the lower slot. Selection is by **rank in the sorted set**, never by
/// `named - K` arithmetic: generation numbers are not consecutive, because a
/// stem is `superblock.generation` at the moment of its checkpoint and ordinary
/// commits advance that number without writing a stem.
///
/// **So the steady-state window is `named.len() + GENERATIONS_KEPT` = four
/// generations**, because the two slots name two different index generations at
/// the moment a checkpoint sweeps. The budget that follows lives at
/// [`GENERATIONS_KEPT`] and is not restated here.
///
/// **This is a budget, never a correctness question.** The invariant — the
/// fallback slot's generation survives — is bought by keeping every element of
/// `named`, which holds under either floor. A floor of `max(named)` and a floor
/// of `min(named)` differ *only* in how much extra history is retained.
///
/// **Never fails.** A container that cannot be tidied is still a container that
/// works, so every error is a retained file and a count, not a `Result`.
pub(crate) fn sweep_index_generations(index_dir: &Path, named: &[u64]) -> Swept {
    let present = present_generations(index_dir);
    let keep = keep_set(&present, named);
    let victims = plan(index_dir, &keep);
    if victims.is_empty() {
        // A sweep that finds nothing logs nothing.
        return Swept::default();
    }
    // `keep` is sorted, so the first element is the lowest generation that
    // survives. It cannot be empty here: a victim exists only when something
    // was below the named line, which requires a named line.
    let oldest_kept = keep.first().copied().unwrap_or_default();

    // No full filesystem path above DEBUG, and this whole line is
    // DEBUG. One aggregate event per sweep, never one per file.
    tracing::debug!(
        gen.swept = victims.len(),
        gen.oldest_kept = oldest_kept,
        "sweeping superseded index generations"
    );

    let mut swept = Swept::default();
    // **One event per sweep, never one per file**: the failures are accumulated
    // here and reported once, after the loop. What blocks these deletes is an
    // antivirus or a backup agent walking `index/`, and that blocks them in
    // bulk.
    let mut first_kind: Option<Cow<'static, str>> = None;
    for victim in victims {
        let mut left_behind = 0u64;
        for (path, len) in victim.files {
            match std::fs::remove_file(&path) {
                Ok(()) => {
                    swept.files = swept.files.saturating_add(1);
                    swept.bytes = swept.bytes.saturating_add(len);
                }
                Err(e) => {
                    left_behind = left_behind.saturating_add(1);
                    swept.failed = swept.failed.saturating_add(1);
                    // One representative kind, not one per file. A bulk
                    // blocker fails every delete the same way, so the first is
                    // the diagnosis; `failed` carries how far it spread.
                    if first_kind.is_none() {
                        first_kind = Some(io_error_kind(&e));
                    }
                }
            }
        }
        // Counted only when the generation is GONE, not when it was planned and
        // not when part of it went. A generation whose `.idx` was held open is
        // still superseded, so the next sweep plans it again -- and a counter
        // that incremented on the partial pass would report two generations
        // removed where one was.
        if left_behind == 0 {
            swept.generations = swept.generations.saturating_add(1);
        }
    }

    // A swallowed-and-retried error is the one case that must be
    // logged. It is not an error in the diagnostics sense --
    // no category, no string, no user action implied -- so it stops here.
    if let Some(kind) = first_kind {
        tracing::warn!(
            failed = swept.failed,
            io.error_kind = %kind,
            "superseded index files could not be removed; the next checkpoint's sweep retries them"
        );
    }
    swept
}

/// The **total** classifier for an `io::Error`.
///
/// `raw_os_error` is consulted **first**, and that order is a measurement rather
/// than a preference. Measured on Windows 11 Pro 10.0.26200, NTFS,
/// rustc 1.97.1: a delete blocked by a handle opened without
/// `FILE_SHARE_DELETE` returns `ERROR_SHARING_VIOLATION` (32) and
/// **`ErrorKind::Uncategorized`**. So a classifier keyed on `kind()` would fold
/// the single likeliest failure here into the least informative bucket.
///
/// Anything unmatched renders as its `raw_os_error` **number**, so a std upgrade
/// that adds an `ErrorKind` variant cannot silently change a field's vocabulary.
fn io_error_kind(error: &std::io::Error) -> Cow<'static, str> {
    match error.raw_os_error() {
        Some(32) => return Cow::Borrowed("sharing_violation"),
        Some(33) => return Cow::Borrowed("lock_violation"),
        Some(5) => return Cow::Borrowed("access_denied"),
        _ => {}
    }
    match error.kind() {
        std::io::ErrorKind::NotFound => Cow::Borrowed("not_found"),
        std::io::ErrorKind::PermissionDenied => Cow::Borrowed("permission_denied"),
        _ => error
            .raw_os_error()
            .map_or(Cow::Borrowed("unclassified"), |code| {
                Cow::Owned(code.to_string())
            }),
    }
}

/// The generations present in `index_dir`, sorted ascending, deduplicated.
fn present_generations(index_dir: &Path) -> Vec<u64> {
    let Ok(entries) = std::fs::read_dir(index_dir) else {
        // The directory the superblock's own files live in is unreadable. The
        // next open will say so far better than a sweep can.
        return Vec::new();
    };
    let mut generations: Vec<u64> = entries
        .flatten()
        .filter(|entry| entry.metadata().is_ok_and(|m| m.is_file()))
        .filter_map(|entry| {
            entry
                .file_name()
                .to_str()
                .and_then(parse_generation_file)
                .map(|(generation, _)| generation)
        })
        .collect();
    generations.sort_unstable();
    generations.dedup();
    generations
}

/// Which generations survive: everything at or above the floor, plus the
/// [`GENERATIONS_KEPT`] highest below it.
///
/// **The floor is the LOWER of the named generations, not the published one.**
/// It is the one correctness invariant rather than a budget: taking the floor
/// from the lower slot makes the [`GENERATIONS_KEPT`] enumeration stop being
/// load-bearing. With `max` the rank window has to be *shown* to cover the
/// fallback slot's generation in every reachable interleaving; with `min`
/// nothing between the two slots can be selected at all, and the argument is
/// structural.
fn keep_set(present: &[u64], named: &[u64]) -> Vec<u64> {
    let Some(&floor) = named.iter().min() else {
        // No superblock slot named an index generation, which cannot happen
        // through `ContainerWriter`. Keep everything: a sweep with no idea what
        // is live must remove nothing rather than read "no floor" as "the floor
        // is zero".
        return present.to_vec();
    };
    // At or above the floor: both named generations, and any debris an
    // interrupted checkpoint left above them. Never ours.
    let mut keep: Vec<u64> = present.iter().copied().filter(|&g| g >= floor).collect();
    keep.extend(named.iter().copied());
    // By RANK, never by `floor - GENERATIONS_KEPT`: stems are not consecutive,
    // because a stem is `superblock.generation` at its checkpoint and ordinary
    // commits advance that number without writing one.
    keep.extend(
        present
            .iter()
            .copied()
            .filter(|&g| g < floor)
            .rev()
            .take(GENERATIONS_KEPT),
    );
    keep.sort_unstable();
    keep.dedup();
    keep
}

/// Groups the files to remove by generation, reading only metadata.
fn plan(index_dir: &Path, keep: &[u64]) -> Vec<Victim> {
    let Ok(entries) = std::fs::read_dir(index_dir) else {
        return Vec::new();
    };

    let mut victims: Vec<Victim> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        // A non-UTF-8 name cannot equal a name this crate formatted, so it is
        // foreign by construction rather than by a lossy comparison.
        let Some((generation, _kind)) = name.to_str().and_then(parse_generation_file) else {
            continue;
        };
        if keep.contains(&generation) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            // A *directory* named `0000000001.idx` is not this crate's file,
            // whatever it is called.
            continue;
        }
        let file = (entry.path(), meta.len());
        match victims.iter_mut().find(|v| v.generation == generation) {
            Some(victim) => victim.files.push(file),
            None => victims.push(Victim {
                generation,
                files: vec![file],
            }),
        }
    }
    victims.sort_by_key(|v| v.generation);
    victims
}

/// Parses `NNNNNNNNNN.idx` / `NNNNNNNNNN.log`, and nothing else.
///
/// The test is a **round trip against the two functions that write these
/// names**: a name is recognised only if re-formatting the number it parses to
/// reproduces the name byte for byte. That cannot drift from the writer the way
/// a hand-written length-and-charset check can, and it disposes of `+42.idx`,
/// `42.idx`, `00000000042.idx` and a trailing space in one rule rather than
/// four. It also follows `{:010}` past ten digits instead of capping at a width
/// the formatter does not enforce.
///
/// It is *a filename is never a key* in the form that matters to a **delete**:
/// the comparison is exact ASCII, so `.IDX` is foreign even on a filesystem that
/// would open it. Refusing to fold is what keeps the sweep from removing a file
/// it did not write.
fn parse_generation_file(name: &str) -> Option<(u64, GenerationFile)> {
    let (digits, kind) = match name.strip_suffix(".idx") {
        Some(digits) => (digits, GenerationFile::Snapshot),
        None => (name.strip_suffix(".log")?, GenerationFile::Log),
    };
    let generation: u64 = digits.parse().ok()?;
    let canonical = match kind {
        GenerationFile::Snapshot => index_snapshot_name(generation),
        GenerationFile::Log => index_log_name(generation),
    };
    (canonical == name).then_some((generation, kind))
}

#[cfg(test)]
mod tests;
