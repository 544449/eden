//! From `maps_hud/wiki.rs`.

use std::cell::RefCell;
use std::rc::Rc;

use crate::maps_hud::wiki::{UrlOpener, Wiki};

/// Records what it is asked to open.
#[derive(Debug, Default)]
struct Seen(Rc<RefCell<Vec<String>>>);

impl UrlOpener for Seen {
    fn open(&mut self, url: &str) -> std::io::Result<()> {
        self.0.borrow_mut().push(url.to_owned());
        Ok(())
    }
}

/// Twitch's sign-in page reaches the opener from the world's Twitch event; a
/// look-alike host, plain `http` and another site do not. **Fails if** the
/// page is queued where the opener refuses it, or the host goes unchecked.
#[test]
fn only_twitchs_own_page_opens_for_a_twitch_sign_in() {
    use crate::web_feeds::twitch::TwEvent;
    let seen = Rc::new(RefCell::new(Vec::new()));
    let mut hud = crate::maps_hud::MapsHud::default();
    hud.wiki = Wiki::with(Box::new(Seen(Rc::clone(&seen))));
    let mut ui = crate::world_ui::WorldUi::default();
    let page = "https://www.twitch.tv/activate?public=true&device-code=ABCD";
    for url in [
        page,
        "https://twitch.tv/activate",
        "https://twitch.tv.example.invalid/activate",
        "https://nottwitch.tv/activate",
        "http://www.twitch.tv/activate",
    ] {
        ui.twitch_event(None, TwEvent::Open(url.to_owned()));
    }
    hud.open_web(ui.take_web_urls());
    hud.open_links(ui.take_link_urls());
    assert_eq!(*seen.borrow(), [page, "https://twitch.tv/activate"]);
}
