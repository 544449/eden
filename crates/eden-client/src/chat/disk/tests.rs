//! The chat file's round trip and its untrusted-input rules.

#![allow(clippy::unwrap_used, reason = "test fixtures")]

use super::*;
use crate::chat::{ChatModel, ChatUnits, Incoming, Sender, WireSink};
use crate::ui_strings::{WireHandle, WireText};

/// A sink that keeps nothing.
#[derive(Default)]
struct Nowhere(u64);

impl WireSink for Nowhere {
    fn submit(&mut self, _text: WireText) -> WireHandle {
        self.0 = self.0.saturating_add(1);
        WireHandle(self.0)
    }
    fn release(&mut self, _handle: WireHandle) {}
}

fn rows() -> Vec<KeptLine> {
    let mut model = ChatModel::new();
    let mut sink = Nowhere::default();
    for channel in [3, 12] {
        let incoming = Incoming {
            channel,
            sender: Sender::System,
            text: ChatUnits::from_wire(vec![0x108, 0x107, 0x41, 0x1]),
        };
        model.receive(&incoming, &mut sink).unwrap();
    }
    model.kept()
}

#[test]
fn a_keep_round_trips() {
    let lines = rows();
    assert_eq!(lines.len(), 2);
    let sent = SentLog::from_entries([vec![0x61], vec![0x62, 0x63]]);
    let text = encode(&lines, &sent, &[0x68, 0x69]);
    assert!(text.starts_with(HEADER));
    let back = decode(&text).unwrap();
    assert_eq!(back.lines, lines);
    assert_eq!(back.sent, sent);
    assert_eq!(back.draft, vec![0x68, 0x69]);
    assert_eq!(back.skipped, 0);
}

#[test]
fn bad_lines_are_skipped_and_other_versions_refused() {
    assert_eq!(decode("eden-chat 2\n"), Err(DiskError::Version));
    assert_eq!(decode(""), Err(DiskError::Version));
    let big = "x".repeat(MAX_FILE_BYTES + 1);
    assert_eq!(decode(&big), Err(DiskError::TooLarge));
    let text = format!("{HEADER}\nL 99 0 0041\nL 3 0 004\nL 3 0 0041\nS zz\nQ 1\nS 0061\n\n");
    let back = decode(&text).unwrap();
    assert!(
        back.lines.is_empty(),
        "bad channel, odd hex, invalid coded string"
    );
    assert_eq!(back.sent.entries().len(), 1);
    assert_eq!(back.skipped, 5);
    let long = format!("{HEADER}\nS {}\n", "0061".repeat(MAX_UNITS + 1));
    assert_eq!(decode(&long).unwrap().sent.entries().len(), 0);
}
