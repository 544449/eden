#![allow(clippy::expect_used, reason = "test assertions")]

use std::sync::{Arc, Mutex};

use super::*;

/// What a recording backend was asked: `(title, body)`.
type Shown = Arc<Mutex<Vec<(String, String)>>>;

/// A backend that records what it was asked, never the OS.
#[derive(Debug)]
struct Recording {
    capability: Capability,
    shown: Shown,
}

impl NotifyBackend for Recording {
    fn capability(&self) -> Capability {
        self.capability
    }

    fn show(&mut self, title: &str, body: &str) -> Result<(), NotifyError> {
        self.shown
            .lock()
            .expect("the record")
            .push((title.to_owned(), body.to_owned()));
        Ok(())
    }
}

fn notifier(capability: Capability) -> (Notifier, Shown) {
    let shown = Arc::default();
    let backend = Recording {
        capability,
        shown: Arc::clone(&shown),
    };
    (Notifier::new(Box::new(backend)), shown)
}

/// A supported backend shows the title and body, each cut to the balloon's
/// limits without splitting a character; an unsupported one is never asked
/// and says why. Catches an unsupported backend called, or a cut inside a
/// surrogate pair.
#[test]
fn the_notifier_cuts_and_asks_only_a_supported_backend() {
    let (mut n, shown) = notifier(Capability::Supported);
    n.show("Party Ready", "Everyone is ready", false)
        .expect("shown");
    let long = "😀".repeat(40);
    n.show(&long, "x", false).expect("shown");
    {
        let shown = shown.lock().expect("the record");
        assert_eq!(
            shown[0],
            ("Party Ready".to_owned(), "Everyone is ready".to_owned())
        );
        let title = &shown[1].0;
        assert_eq!(title.encode_utf16().count(), 62, "31 pairs fit in 63 units");
    }
    let (mut n, shown) = notifier(Capability::Unsupported(Unsupported::NoBackend));
    assert!(matches!(
        n.show("t", "b", false),
        Err(NotifyError::Unsupported(Unsupported::NoBackend))
    ));
    assert!(shown.lock().expect("the record").is_empty());
    assert_eq!(
        Unavailable.capability(),
        Capability::Unsupported(Unsupported::NoBackend)
    );
}

/// A body's markup characters are escaped, an `&` once. Catches a whisper shown
/// as a link, or `&` replaced after the others.
#[test]
fn a_body_is_plain_text_to_a_daemon_that_reads_markup() {
    assert_eq!(
        escape_markup("<a href=\"x\">a & b</a> &lt;"),
        "&lt;a href=\"x\"&gt;a &amp; b&lt;/a&gt; &amp;lt;"
    );
}

/// The `PATH` search finds a file by name in a listed directory and nothing
/// elsewhere. Catches a tool reported present when it is not.
#[test]
fn the_path_search_finds_only_a_listed_tool() {
    let dir = std::env::temp_dir().join(format!("eden-notify-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temp dir");
    std::fs::write(dir.join("notify-send"), b"").expect("a file");
    let path = std::env::join_paths([dir.clone()]).expect("a PATH");
    assert_eq!(
        find_in_path("notify-send", &path),
        Some(dir.join("notify-send"))
    );
    assert_eq!(find_in_path("absent-tool", &path), None);
    let _ = std::fs::remove_dir_all(&dir);
}
