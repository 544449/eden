//! The district shortcuts control: the district drop list the HUD's `District` window
//! and the world map's info panel hold.
//!
//! | Rule |
//! |---|
//! | The control holds an origin, a selection and what it waits for; origin and selection start unset. Its drop list (max height 150) is enabled while the control is and nothing waits |
//! | A new origin closes the list, repopulates, and while enabled selects the origin |
//! | Set selection `s`: a new selection repopulates and selects its entry |
//! | The list asks to open: status 1 → close, repopulate, open; else close, the update request, wait (bit 0) |
//! | Counts for the origin's `(m, t)` while waiting on bit 0: clear, repopulate, open the list |
//! | A pick: type 0 → `{origin m, t, l, 0}`; type 3 → `{origin m, t, l, d}`; type 1 → `{origin m, t, l, 0}` and the dialog; type 2 → the origin's `{m, t, l}`, district 0, and the dialog. Selected first. Without the dialog: the HUD's list asks "travel?" (box `0x478`, buttons `0x19` / `0x1a`, wait bit 3) unless the pick is the current instance; else the parent is told |
//! | The dialog (wait bit 2): OK travels or tells the parent; Cancel reselects the origin; a change selects |
//! | The confirm: No reselects the origin; Yes travels |
//! | Travel: send `{m, t, l, d'}` and wait bit 1 |
//! | Bit 1 clears on a party error, a redirect state of 0 and a redirection reset, each reselecting the origin |

use super::counts::{CountStatus, DistrictCounts};
use super::{District, Entry, EntryKind, ListContext, find_district, populate, travel_district};

/// The wait bits.
pub mod wait {
    /// 0: counts asked.
    pub const COUNTS: u8 = 1 << 0;
    /// 1: a travel sent.
    pub const REDIRECT: u8 = 1 << 1;
    /// 2: the dialog is open.
    pub const DIALOG: u8 = 1 << 2;
    /// 3: the travel confirm is open.
    pub const CONFIRM: u8 = 1 << 3;
}

/// The confirm box's text.
pub const CONFIRM_TEXT: u32 = 0x478;
/// Its travel button.
pub const CONFIRM_YES: u32 = 0x19;
/// Its other button.
pub const CONFIRM_NO: u32 = 0x1a;

/// What a pick, a dialog result or a confirm asks of the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing more.
    None,
    /// Tell the parent: the info panel keeps `{t, l, d}`.
    Notify(District),
    /// Open the travel confirm for the selection.
    Confirm(District),
    /// Open the dialog on this selection.
    Dialog(District),
    /// Travel: `CtoS 177`.
    Travel(District),
}

/// The list's open request's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    /// Open now (repopulated).
    Now,
    /// Counts asked: `query` is the `CtoA 11` to send, when one is due.
    Wait(Option<super::counts::CountQuery>),
    /// No origin: nothing.
    Never,
}

/// The control's state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shortcuts {
    /// Picks travel (the HUD); else they tell the parent.
    pub travels: bool,
    origin: Option<District>,
    selection: Option<District>,
    waiting: u8,
    entries: Vec<Entry>,
    selected: Option<usize>,
}

/// What the list reads each time it repopulates.
#[derive(Clone, Copy, Debug)]
pub struct Inputs<'a> {
    /// The counts.
    pub counts: &'a DistrictCounts,
    /// Now, on the counts' clock.
    pub now_ms: u64,
    /// The territories and languages.
    pub ctx: &'a ListContext,
}

impl Shortcuts {
    /// A control; `travels` for the HUD's.
    #[must_use]
    pub fn new(travels: bool) -> Self {
        Self {
            travels,
            ..Self::default()
        }
    }

    /// The entries, in list order.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The selected entry's index.
    #[must_use]
    pub const fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// The origin.
    #[must_use]
    pub const fn origin(&self) -> Option<District> {
        self.origin
    }

    /// The selection (what the list shows).
    #[must_use]
    pub const fn selection(&self) -> Option<District> {
        self.selection
    }

    /// The drop list's enable: nothing waits (the frame's own enable is the
    /// host's).
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.waiting == 0
    }

    /// The wait bits.
    #[must_use]
    pub const fn waiting(&self) -> u8 {
        self.waiting
    }

    fn set_wait(&mut self, bit: u8, on: bool) {
        if on {
            self.waiting |= bit;
        } else {
            self.waiting &= !bit;
        }
    }

    /// Repopulate: the entries again, the selected entry kept by
    /// value, else the origin's.
    fn populate(&mut self, inputs: &Inputs<'_>) {
        let Some(origin) = self.origin else {
            self.entries.clear();
            self.selected = None;
            return;
        };
        let kept = self.selected.and_then(|i| self.entries.get(i)).copied();
        self.entries = populate(
            &origin,
            self.selection.as_ref(),
            inputs.counts,
            inputs.now_ms,
            inputs.ctx,
        );
        self.selected = kept
            .and_then(|e| super::find(&self.entries, e.kind, e.territory, e.language, e.district))
            .or_else(|| find_district(&self.entries, &origin));
    }

    /// Set selection `s`.
    pub fn set_selection(&mut self, s: District, inputs: &Inputs<'_>) {
        if self.selection == Some(s) {
            return;
        }
        self.selection = Some(s);
        self.populate(inputs);
        if let Some(i) = find_district(&self.entries, &s) {
            self.selected = Some(i);
        }
    }

    /// Sets the origin; `enabled` is whether the drop list is enabled. `true` when the list is to
    /// close (a new origin).
    pub fn set_origin(&mut self, origin: District, enabled: bool, inputs: &Inputs<'_>) -> bool {
        if self.origin == Some(origin) {
            return false;
        }
        self.origin = Some(origin);
        self.populate(inputs);
        if enabled {
            self.set_selection(origin, inputs);
        }
        true
    }

    /// The list asks to open.
    pub fn on_open(
        &mut self,
        counts: &mut DistrictCounts,
        inputs_now: u64,
        ctx: &ListContext,
    ) -> Open {
        let Some(origin) = self.origin else {
            return Open::Never;
        };
        if counts.status(origin.mission, origin.territory, inputs_now) == CountStatus::Current {
            self.populate(&Inputs {
                counts,
                now_ms: inputs_now,
                ctx,
            });
            return Open::Now;
        }
        let query = counts.request(origin.mission, origin.territory, inputs_now);
        self.set_wait(wait::COUNTS, true);
        Open::Wait(query)
    }

    /// The counts arrived: `true` when the list opens now.
    pub fn on_counts(&mut self, mission: u32, territory: i32, inputs: &Inputs<'_>) -> bool {
        let Some(origin) = self.origin else {
            return false;
        };
        if origin.mission != mission
            || origin.territory != territory
            || self.waiting & wait::COUNTS == 0
        {
            return false;
        }
        self.set_wait(wait::COUNTS, false);
        self.populate(inputs);
        true
    }

    /// OURS: the origin's counts will not come (`DistrictCounts::lapse`):
    /// the wait clears without opening the list; the next open asks again.
    /// `true` when it cleared.
    pub fn on_unanswered(&mut self, mission: u32, territory: i32, inputs: &Inputs<'_>) -> bool {
        self.on_counts(mission, territory, inputs)
    }

    /// A pick of entry `index`. `current` is the instance the player is in (its mission, current
    /// territory, language and instance).
    pub fn pick(&mut self, index: usize, current: &District, inputs: &Inputs<'_>) -> Outcome {
        let (Some(origin), Some(&entry)) = (self.origin, self.entries.get(index)) else {
            return Outcome::None;
        };
        let (s, dialog) = match entry.kind {
            EntryKind::RegionLanguage => (
                District {
                    mission: origin.mission,
                    territory: entry.territory,
                    language: entry.language,
                    district: 0,
                },
                false,
            ),
            EntryKind::DialogRegion => (
                District {
                    mission: origin.mission,
                    territory: entry.territory,
                    language: entry.language,
                    district: 0,
                },
                true,
            ),
            EntryKind::Other => (
                District {
                    district: 0,
                    ..origin
                },
                true,
            ),
            EntryKind::District => (
                District {
                    mission: origin.mission,
                    territory: entry.territory,
                    language: entry.language,
                    district: entry.district,
                },
                false,
            ),
        };
        self.selected = Some(index);
        self.set_selection(s, inputs);
        if dialog {
            self.set_wait(wait::DIALOG, true);
            return Outcome::Dialog(s);
        }
        if !self.travels {
            return Outcome::Notify(travel_district(inputs.counts, inputs.now_ms, &s));
        }
        if s == *current {
            return Outcome::None;
        }
        self.set_wait(wait::CONFIRM, true);
        Outcome::Confirm(s)
    }

    /// The travel confirm's answer.
    pub fn confirm(&mut self, yes: bool, inputs: &Inputs<'_>) -> Outcome {
        self.set_wait(wait::CONFIRM, false);
        if !yes {
            if let Some(o) = self.origin {
                self.set_selection(o, inputs);
            }
            return Outcome::None;
        }
        match self.selection {
            Some(s) => self.travel(s, inputs),
            None => Outcome::None,
        }
    }

    /// Travel to the district.
    fn travel(&mut self, s: District, inputs: &Inputs<'_>) -> Outcome {
        self.set_wait(wait::REDIRECT, true);
        Outcome::Travel(travel_district(inputs.counts, inputs.now_ms, &s))
    }

    /// The dialog's OK, with its choice.
    pub fn dialog_ok(&mut self, chosen: District, inputs: &Inputs<'_>) -> Outcome {
        self.set_wait(wait::DIALOG, false);
        if self.travels {
            self.travel(chosen, inputs)
        } else {
            Outcome::Notify(travel_district(inputs.counts, inputs.now_ms, &chosen))
        }
    }

    /// The dialog's Cancel.
    pub fn dialog_cancel(&mut self, inputs: &Inputs<'_>) {
        self.set_wait(wait::DIALOG, false);
        if let Some(o) = self.origin {
            self.set_selection(o, inputs);
        }
    }

    /// The dialog's change.
    pub fn dialog_changed(&mut self, chosen: District, inputs: &Inputs<'_>) {
        self.set_selection(chosen, inputs);
    }

    /// A party error, a redirect state of 0 or a redirection reset: the
    /// travel wait ends and the origin is shown again.
    pub fn travel_ended(&mut self, inputs: &Inputs<'_>) {
        self.set_wait(wait::REDIRECT, false);
        if let Some(o) = self.origin {
            self.set_selection(o, inputs);
        }
    }
}
