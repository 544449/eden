//! The report's line on the last Play or creation the server refused this run:
//! the request, its map and the net error, so that a report without the log
//! names them. No `Guid` and no name.
//!
//! Eden-original; no reference-project provenance.

use std::sync::{Mutex, PoisonError};

use eden_client::session::flow::PlayRefusal;

/// The last refusal, as [`line()`] has it.
static LAST: Mutex<Option<String>> = Mutex::new(None);

/// The server refused `refused` with the net error `error`.
pub(crate) fn note(error: u32, refused: PlayRefusal) {
    *LAST.lock().unwrap_or_else(PoisonError::into_inner) = Some(told(error, refused));
}

/// The line, with its end; empty when nothing was refused.
pub(crate) fn line() -> String {
    LAST.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
        .unwrap_or_default()
}

fn told(error: u32, refused: PlayRefusal) -> String {
    match refused {
        PlayRefusal::Select => format!("refused  CtoA 10, net error {error}\n"),
        PlayRefusal::Instance(ask) => format!(
            "refused  CtoA {}, {}map {}, net error {error}{}\n",
            ask.opcode,
            if ask.guild_hall() { "guild hall, " } else { "" },
            ask.map_id,
            if ask.asked_again {
                " (asked again for map 0 after net error 20)"
            } else {
                ""
            }
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::told;
    use eden_client::session::flow::PlayRefusal;
    use eden_client::session::play::InstanceAsk;

    /// The line names the request, its map and the error.
    #[test]
    fn the_line_names_the_request() {
        let ask = InstanceAsk {
            opcode: 37,
            map_id: 4,
            district: 0,
            asked_again: false,
        };
        assert_eq!(
            told(9, PlayRefusal::Select),
            "refused  CtoA 10, net error 9\n"
        );
        assert_eq!(
            told(5, PlayRefusal::Instance(ask)),
            "refused  CtoA 37, guild hall, map 4, net error 5\n"
        );
        let again = InstanceAsk {
            asked_again: true,
            ..ask
        };
        assert_eq!(
            told(7, PlayRefusal::Instance(again)),
            "refused  CtoA 37, guild hall, map 4, net error 7 (asked again for map 0 after net error 20)\n"
        );
    }
}
