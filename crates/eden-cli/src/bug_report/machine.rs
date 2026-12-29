//! The report's section on which Eden ran on what: Eden's version, the game
//! build, the system, the graphics card with its driver, the tier the graphics
//! defaults came from, the processor and the memory. No user, computer or
//! folder name, no serial number and no id.
//!
//! Eden-original; no reference-project provenance.

use std::fmt::Write as _;
use std::sync::{Mutex, PoisonError};

use eden_client::options::{HwTier, hw_tier::TIER_NAMES};
use eden_platform::machine::Machine;
use eden_render::card_memory::{CardFacts, CardProbe, CardUse};

/// The section's heading.
pub(crate) const MACHINE_HEADING: &str = "=== machine ===";
const MIB: u64 = 1 << 20;

/// The card of the last renderer built.
static CARD: Mutex<Option<CardProbe>> = Mutex::new(None);

/// A renderer was built on `card`.
pub(crate) fn note_card(card: CardProbe) {
    *CARD.lock().unwrap_or_else(PoisonError::into_inner) = Some(card);
}

/// What Eden uses of that card now, where its driver tells.
pub(crate) fn card_use() -> Option<CardUse> {
    let card = CARD.lock().unwrap_or_else(PoisonError::into_inner).clone();
    card?.usage()
}

/// This run's section.
pub(crate) fn section() -> String {
    let card = CARD.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let card = card.map(|probe| (probe.facts(), probe.usage()));
    let mut out = format!(
        "{MACHINE_HEADING}\nversion  {}\nclient   {}\ndata     {}\nsystem   {} {}\n",
        crate::version::eden_version(),
        crate::version::client_line(crate::options::client_build()),
        data_kind(
            crate::launcher::profile::game_dat().is_some(),
            eden_client::setup::download::served_whole(),
        ),
        std::env::consts::OS,
        std::env::consts::ARCH,
    );
    out.push_str(&parts(
        card.as_ref(),
        crate::options::hw_tier(),
        &Machine::read(),
    ));
    out
}

/// Where the game data comes from, its kind alone: `own` a `Gw.dat` is set,
/// `whole` the served container's state.
const fn data_kind(own: bool, whole: Option<bool>) -> &'static str {
    match (own, whole) {
        (true, _) => "the game's own Gw.dat",
        (false, Some(true)) => "Eden's container, whole",
        (false, Some(false)) => "Eden's container on demand, not yet whole",
        (false, None) => "no Gw.dat and no file service",
    }
}

/// Eden's part of the card's memory in words, for the report and the log.
pub(crate) fn use_text(usage: CardUse) -> String {
    format!(
        "{} MiB of a budget of {} MiB{}",
        usage.used.div_ceil(MIB),
        usage.budget.div_ceil(MIB),
        if usage.is_over() { ", OVER it" } else { "" }
    )
}

/// The lines of the hardware.
fn parts(
    card: Option<&(CardFacts, Option<CardUse>)>,
    tier: Option<HwTier>,
    machine: &Machine,
) -> String {
    let mut out = String::new();
    let _ = match card {
        Some((card, usage)) => writeln!(
            out,
            "card     {}, {:?}, {} MiB of memory, driver {}\ncard use {}",
            card.name,
            card.class,
            card.memory.div_ceil(MIB),
            card.driver,
            usage.map_or_else(|| "not told".to_owned(), use_text)
        ),
        None => writeln!(out, "card     none used yet"),
    };
    let tier = TIER_NAMES
        .iter()
        .find(|(_, named)| *named == tier)
        .map_or("reference", |(name, _)| name);
    let _ = writeln!(out, "defaults the graphics defaults of the tier {tier}");
    let cores = machine
        .cores
        .map_or_else(|| "?".to_owned(), |n| n.to_string());
    let _ = writeln!(
        out,
        "cpu      {}, {cores} logical cores",
        machine.processor.as_deref().unwrap_or("not told")
    );
    let memory = machine.memory.map_or_else(
        || "not told".to_owned(),
        |bytes| format!("{} MiB", bytes.div_ceil(MIB)),
    );
    let _ = writeln!(out, "memory   {memory}");
    out
}

#[cfg(test)]
mod tests {
    use super::{
        CardFacts, CardUse, HwTier, MACHINE_HEADING, MIB, Machine, data_kind, parts, section,
    };
    use eden_render::device::HwClass;

    /// The three sources are told apart; an own archive wins, since nothing is
    /// served beside it.
    #[test]
    fn the_data_line_tells_the_kind() {
        assert!(data_kind(true, None).contains("own Gw.dat"));
        assert!(data_kind(false, Some(true)).ends_with("whole"));
        assert!(data_kind(false, Some(false)).contains("on demand"));
        assert!(data_kind(false, None).starts_with("no Gw.dat"));
    }

    /// Every part has its line, and a part nobody told says so.
    #[test]
    fn the_parts_have_their_lines() {
        let card = CardFacts {
            name: "Some Card 5".to_owned(),
            class: HwClass::SmallCard,
            driver: "Some Driver 1.2 (0x10)".to_owned(),
            memory: 2 << 30,
        };
        let over = CardUse {
            used: 2900 * MIB,
            budget: 1800 * MIB,
        };
        let machine = Machine {
            processor: Some("Some CPU".to_owned()),
            cores: Some(8),
            memory: Some(16 << 30),
        };
        assert_eq!(
            parts(
                Some(&(card.clone(), Some(over))),
                Some(HwTier::SmallCard),
                &machine
            ),
            "card     Some Card 5, SmallCard, 2048 MiB of memory, driver Some Driver 1.2 (0x10)\n\
             card use 2900 MiB of a budget of 1800 MiB, OVER it\n\
             defaults the graphics defaults of the tier small\n\
             cpu      Some CPU, 8 logical cores\n\
             memory   16384 MiB\n"
        );
        let untold = parts(Some(&(card, None)), None, &machine);
        assert!(untold.contains("\ncard use not told\n"), "{untold}");
        assert_eq!(
            parts(None, None, &Machine::default()),
            "card     none used yet\n\
             defaults the graphics defaults of the tier reference\n\
             cpu      not told, ? logical cores\n\
             memory   not told\n"
        );
    }

    /// This computer's section names Eden's version, and neither the user,
    /// the computer nor a folder.
    ///
    /// Fails when the profile's folder line is added to the section.
    #[test]
    fn this_computers_section_holds_nothing_private() {
        let text = section();
        assert!(text.starts_with(MACHINE_HEADING), "{text}");
        assert!(text.contains(&crate::version::eden_version()), "{text}");
        let keys: Vec<&str> = text
            .lines()
            .skip(1)
            .filter_map(|line| line.split_whitespace().next())
            .collect();
        assert_eq!(
            keys,
            [
                "version", "client", "data", "system", "card", "defaults", "cpu", "memory"
            ]
        );
        assert!(!text.contains(['\\', '/']), "a path: {text}");
        let words: Vec<String> = text
            .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
            .map(str::to_lowercase)
            .collect();
        for var in ["USERNAME", "USER", "COMPUTERNAME", "HOSTNAME"] {
            if let Ok(name) = std::env::var(var) {
                assert!(!words.contains(&name.to_lowercase()), "{var} is in it");
            }
        }
    }
}
