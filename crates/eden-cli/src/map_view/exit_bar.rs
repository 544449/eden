//! The explorer's exit (OURS): a button at the top centre of the explorer,
//! and Esc doing the same when no text box has the keyboard.
//!
//! - In a session's detached view (`/explore`): **Back to game** ends the
//!   detached view at once (as `/explore` typed again does).
//! - In the launcher's explorer: **Exit explorer** ends the explorer's
//!   window, as its title bar's close does (Eden ends; the launcher has no
//!   way back in yet). Esc asks first: a second Esc within
//!   [`ARM_SECONDS`] exits, the bar says so meanwhile. A held Esc is one.
//! - The phone's Back comes as Esc, and the bar names the key the player has.

/// The seconds a first Esc in the launcher's explorer waits for the second.
pub(crate) const ARM_SECONDS: f64 = 3.0;

/// Which exit the explorer offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExitKind {
    /// A session's detached view: back to the character.
    BackToGame,
    /// The launcher's explorer: its window ends.
    ExitExplorer,
}

impl ExitKind {
    /// The button's words.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::BackToGame => "Back to game",
            Self::ExitExplorer => "Exit explorer",
        }
    }

    /// The button's hover.
    const fn hover(self) -> &'static str {
        match self {
            Self::BackToGame => "leave the explorer view and return to your character (Esc)",
            Self::ExitExplorer => "close the explorer (Esc twice)",
        }
    }
}

/// The line beside the button, on the `phone` or the PC. `armed`: a first
/// press waits for its second.
const fn key_line(armed: bool, phone: bool) -> &'static str {
    match (armed, phone) {
        (true, true) => "press Back again to exit",
        (true, false) => "press Esc again to exit",
        (false, true) => "or Back",
        (false, false) => "or Esc",
    }
}

/// The exit on offer: a session's view only while detached; the launcher's
/// explorer always; none otherwise (a session's own view, a single map).
pub(crate) const fn kind(session: bool, detached: bool, explorer: bool) -> Option<ExitKind> {
    match (session, detached, explorer) {
        (true, true, _) => Some(ExitKind::BackToGame),
        (false, _, true) => Some(ExitKind::ExitExplorer),
        _ => None,
    }
}

/// What an Esc does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EscapeVerdict {
    /// Exit now.
    Exit,
    /// Ask for a second Esc (the launcher's explorer).
    Arm,
}

/// Whether Esc went down this frame; the repeats of a held one are no press.
pub(crate) fn escape_pressed(input: &egui::InputState) -> bool {
    input.events.iter().any(|event| {
        matches!(
            event,
            egui::Event::Key {
                key: egui::Key::Escape,
                pressed: true,
                repeat: false,
                ..
            }
        )
    })
}

/// An Esc at `now` (seconds) with the last one at `armed`.
pub(crate) fn on_escape(kind: ExitKind, armed: Option<f64>, now: f64) -> EscapeVerdict {
    match kind {
        ExitKind::BackToGame => EscapeVerdict::Exit,
        ExitKind::ExitExplorer if armed.is_some_and(|at| now - at <= ARM_SECONDS) => {
            EscapeVerdict::Exit
        }
        ExitKind::ExitExplorer => EscapeVerdict::Arm,
    }
}

/// Draws the bar at the top centre; whether the button was pressed. `armed`:
/// a first Esc waits for its second.
pub(crate) fn show(ctx: &egui::Context, kind: ExitKind, armed: bool) -> bool {
    let mut pressed = false;
    egui::Area::new(egui::Id::unique("explorer-exit"))
        .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 6.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let text = egui::RichText::new(kind.label()).strong().size(16.0);
                    let button = egui::Button::new(text).min_size(egui::vec2(140.0, 28.0));
                    pressed = ui.add(button).on_hover_text(kind.hover()).clicked();
                    let line = key_line(armed, cfg!(target_os = "android"));
                    if armed {
                        ui.label(line);
                    } else {
                        ui.weak(line);
                    }
                });
            });
        });
    pressed
}

#[cfg(test)]
mod tests {
    use super::key_line;

    /// The phone has no Esc: its bar speaks of Back only, the PC's of Esc.
    #[test]
    fn the_bar_names_the_key_the_player_has() {
        for armed in [false, true] {
            let (phone, pc) = (key_line(armed, true), key_line(armed, false));
            assert!(phone.contains("Back") && !phone.contains("Esc"), "{phone}");
            assert!(pc.contains("Esc") && !pc.contains("Back"), "{pc}");
        }
    }
}
