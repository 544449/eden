//! GWToolbox's Completion window hero portraits
//! (`Windows/CompletionWindow.cpp` 1057–1070, `HeroUnlock::GetLoadedIcons`):
//! a hero row's icon is `img/heros/hero_<id>.jpg` under the toolbox's folder,
//! downloaded first from GWToolbox's repository when it is missing
//! (`Resources::LoadTexture(local, remote)`). Sans-IO: the URL, the cache
//! path, the redirect rule and the runtime image id; the composition root
//! fetches and decodes.
//!
//! - **Switch**: `EdenCompletionHeroPortraits` (**OURS**, default off: a
//!   third-party host; nothing connects while off).
//! - **The host**: [`PORTRAIT_HOST`]; GitHub answers a `raw` path with a
//!   redirect to [`RAW_HOST`] (GWToolbox's downloader follows it). Eden's
//!   client follows none, so the driver follows ONE redirect itself, and only
//!   to an `https` URL on [`RAW_HOST`] ([`redirect_target`]).
//!
//! Source: the URL and the cache layout from GWToolbox++ (MIT).

use std::path::{Path, PathBuf};

/// `github.com`, the remote's host (1066).
pub const PORTRAIT_HOST: &str = "github.com";
/// The host GitHub's `raw` path redirects to.
pub const RAW_HOST: &str = "raw.githubusercontent.com";
/// The cache folder under the storage root (`Resources::GetPath(L"img/heros")`).
pub const CACHE_DIR: [&str; 2] = ["img", "heros"];
/// The runtime image ids Eden gives the portraits (`eden_ui::game::jpeg::decode`'s
/// `file_id`, **OURS**): `PORTRAIT_IMAGE_BASE | hero`, past every archive id
/// and apart from Eden's other runtime images: the guild emblems and the
/// greyed cards from `0xE000_0000`, the guild swatches from `0xE100_0000`,
/// the main window's sheets from `0xE200_0000`, the tabards from
/// `0xF000_0000`.
pub const PORTRAIT_IMAGE_BASE: u32 = 0xE300_0000;
/// The largest portrait accepted, bytes (**OURS**: GWToolbox's are a few KiB).
pub const MAX_PORTRAIT: usize = 512 * 1024;

/// GWToolbox's remote for `hero` (1066).
#[must_use]
pub fn portrait_url(hero: u32) -> String {
    format!(
        "https://{PORTRAIT_HOST}/gwdevhub/GWToolboxpp/raw/master/resources/heros/hero_{hero}.jpg"
    )
}

/// The cached file for `hero` under `root` (1061–1065).
#[must_use]
pub fn cache_path(root: &Path, hero: u32) -> PathBuf {
    CACHE_DIR
        .iter()
        .fold(root.to_path_buf(), |p, d| p.join(d))
        .join(format!("hero_{hero}.jpg"))
}

/// The image id of `hero`'s portrait.
#[must_use]
pub const fn image_id(hero: u32) -> u32 {
    PORTRAIT_IMAGE_BASE | (hero & 0x00FF_FFFF)
}

/// The URL to follow from a redirect's `Location`: only an `https` URL on
/// [`RAW_HOST`] whose path ends in this hero's file name; anything else is
/// not followed.
#[must_use]
pub fn redirect_target(location: &str, hero: u32) -> Option<&str> {
    let rest = location.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/')?;
    (host.eq_ignore_ascii_case(RAW_HOST) && path.ends_with(&format!("/hero_{hero}.jpg")))
        .then_some(location)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The remote, the cache path, the image id, and the one redirect
    /// followed: GitHub's raw host only, for the same file.
    #[test]
    fn the_portrait_is_gwtoolbox_s_file_and_only_its_raw_redirect_is_followed() {
        assert_eq!(
            portrait_url(25),
            "https://github.com/gwdevhub/GWToolboxpp/raw/master/resources/heros/hero_25.jpg"
        );
        assert_eq!(
            cache_path(Path::new("root"), 25),
            Path::new("root")
                .join("img")
                .join("heros")
                .join("hero_25.jpg")
        );
        assert_eq!(image_id(25), 0xE300_0019);
        let raw = "https://raw.githubusercontent.com/gwdevhub/GWToolboxpp/master/resources/heros/hero_25.jpg";
        assert_eq!(redirect_target(raw, 25), Some(raw));
        assert_eq!(redirect_target(raw, 26), None, "another file");
        assert_eq!(
            redirect_target("http://raw.githubusercontent.com/x/hero_25.jpg", 25),
            None
        );
        assert_eq!(
            redirect_target("https://example.invalid/x/hero_25.jpg", 25),
            None
        );
    }
}
