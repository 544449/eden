//! The login links' URL launch, which hands the URL to the OS. The URLs are the
//! client's (`eden_ui::game::screens::login::link_urls`).
//!
//! The launch is the [`UrlLaunch`] seam. [`OsBrowser`] hands the URL to the OS
//! ([`eden_platform::open_url`]); [`launch_login_link`] passes it only a URL in
//! `link_urls::ALL`. **A test build never launches anything**: it refuses.

use eden_ui::game::screens::login::link_urls;

/// Opens a URL outside Eden.
pub(crate) trait UrlLaunch {
    /// Hands `url` over; an error when it could not be.
    fn launch(&mut self, url: &str) -> std::io::Result<()>;
}

/// The user's browser, through the OS's URL handler.
#[derive(Debug, Default)]
pub(crate) struct OsBrowser;

impl UrlLaunch for OsBrowser {
    #[cfg(not(test))]
    fn launch(&mut self, url: &str) -> std::io::Result<()> {
        eden_platform::open_url(url)
    }

    #[cfg(test)]
    fn launch(&mut self, url: &str) -> std::io::Result<()> {
        Err(std::io::Error::other(format!(
            "a test build never opens a browser ({url})"
        )))
    }
}

/// Launches `url` through `opener` when it is one of the login links'; any
/// other URL is refused and logged. Returns whether it was handed over.
pub(crate) fn launch_login_link(opener: &mut dyn UrlLaunch, url: &str) -> bool {
    if !link_urls::ALL.contains(&url) {
        tracing::warn!(url, "login link: not one of the client's URLs; refused");
        return false;
    }
    match opener.launch(url) {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(url, %error, "login link: the browser did not start");
            false
        }
    }
}

/// Edit Account's account-site link through `opener`: the portal's link, a
/// sign-in credential. It is handed over and nothing else: no log names it
/// (nor the opener's error, which might), and the caller drops it. Returns
/// whether it was handed over.
pub(crate) fn launch_account_link(
    opener: &mut dyn UrlLaunch,
    link: &eden_client::session::flow::AccountLinkUrl,
) -> bool {
    if opener.launch(link.as_str_for_opener()).is_ok() {
        true
    } else {
        tracing::warn!("account-site link: the browser did not start");
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{OsBrowser, UrlLaunch, launch_account_link, launch_login_link};
    use eden_ui::game::screens::login::link_urls;

    #[derive(Default)]
    struct Seen(Vec<String>);

    impl UrlLaunch for Seen {
        fn launch(&mut self, url: &str) -> std::io::Result<()> {
            self.0.push(url.to_owned());
            Ok(())
        }
    }

    /// Each login link hands the client's URL to the opener, and nothing else
    /// is opened. Fails if a link opens nothing or an arbitrary URL passes.
    #[test]
    fn the_login_links_hand_the_clients_urls_to_the_opener() {
        let mut seen = Seen::default();
        for url in link_urls::ALL {
            assert!(launch_login_link(&mut seen, url), "{url}");
        }
        assert!(!launch_login_link(&mut seen, "https://example.invalid/"));
        assert_eq!(
            seen.0,
            [
                "https://account.arena.net/password-reset",
                "https://help.guildwars.com/hc",
                "https://account.arena.net",
                "http://store.guildwars.com",
            ]
        );
    }

    /// The account-site link reaches a fake opener whole and once (no real
    /// host: an invented link); the real opener in a test build refuses it.
    #[test]
    fn the_account_link_goes_to_the_opener_only() {
        use eden_client::session::flow::AccountLinkUrl;
        const FAKE: &str = "https://example.invalid/login?token=fake&client_id=gw1_game";
        let link = AccountLinkUrl::new(FAKE.to_owned()).with_delete_redirect();
        let mut seen = Seen::default();
        assert!(launch_account_link(&mut seen, &link));
        assert_eq!(
            seen.0,
            [format!("{FAKE}&redirect_uri=/settings#delete-account")]
        );
        assert!(!launch_account_link(&mut OsBrowser, &link));
        assert_eq!(format!("{link:?}"), "[redacted account link url]");
    }
}
