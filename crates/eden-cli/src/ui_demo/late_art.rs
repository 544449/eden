//! A window's images and item icons while their files are on their way (a
//! player without `Gw.dat`), over a scripted source: no archive, no network.

use std::collections::BTreeMap;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use eden_client::ui_art::{ItemDye, UiArt};
use eden_core::AssetId;
use eden_store::{
    Asset, AssetSource, BoxFuture, Completion, FetchRequest, Presence, Provenance, StoreError,
    Verification,
};
use eden_ui::game::{Resources, test_support};

/// The files that have arrived, `None` for "there is no such file"; a fetch
/// of any other blocks until it has. Files below 100 are on this machine.
#[derive(Debug)]
pub(crate) struct Late {
    here: Mutex<BTreeMap<u64, Option<Vec<u8>>>>,
    landed: Condvar,
    window: ThreadId,
}

const fn local(id: AssetId) -> bool {
    id.raw() < 100
}

impl Late {
    /// Nothing has arrived; the calling thread is the window's.
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            here: Mutex::default(),
            landed: Condvar::new(),
            window: std::thread::current().id(),
        })
    }

    pub(crate) fn land(&self, file: u64, bytes: Option<Vec<u8>>) {
        self.here.lock().expect("here").insert(file, bytes);
        self.landed.notify_all();
    }
}

impl AssetSource for Late {
    fn name(&self) -> &'static str {
        "late"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        // Fails the test at once where a wait would hang it.
        assert!(
            local(req.id) || std::thread::current().id() != self.window,
            "the window waits for a download"
        );
        Box::pin(async move {
            let here = self.here.lock().expect("here");
            let here = self
                .landed
                .wait_while(here, |here| !here.contains_key(&req.id.raw()))
                .expect("here");
            match here.get(&req.id.raw()).cloned().flatten() {
                Some(bytes) => Ok(Asset {
                    id: req.id,
                    bytes: Arc::from(bytes),
                    provenance: Provenance::Fixture,
                    verification: Verification::Unchecked,
                }),
                None => Err(StoreError::NotFound {
                    id: req.id,
                    origin: "late",
                }),
            }
        })
    }

    fn probe(&self, id: AssetId) -> Presence {
        if local(id) {
            Presence::Present
        } else {
            Presence::Unknown
        }
    }

    fn fetch_many(&self, _: Vec<AssetId>, _: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// One white texel as an uncompressed `DDS `.
pub(crate) fn texel() -> Vec<u8> {
    let mut words = [0_u32; 31];
    for (at, word) in [
        (0, 0x7c),
        (1, 0x1007),
        (2, 1),
        (3, 1),
        (18, 32),
        (19, 0x41),
        (21, 32),
        (22, 0x00ff_0000),
        (23, 0x0000_ff00),
        (24, 0x0000_00ff),
        (25, 0xff00_0000),
        (26, 0x1000),
    ] {
        words[at] = word;
    }
    let mut dds = b"DDS ".to_vec();
    dds.extend(words.iter().flat_map(|w| w.to_le_bytes()));
    dds.extend([u8::MAX; 4]);
    dds
}

/// Frames (5 s at most) until `shows`, then one more.
fn until(res: &mut Resources, what: &str, mut shows: impl FnMut(&mut Resources) -> bool) {
    let began = Instant::now();
    while !shows(res) {
        assert!(began.elapsed() < Duration::from_secs(5), "never: {what}");
        let _ = test_support::tree([64, 64]).frame(res);
        std::thread::sleep(Duration::from_millis(2));
    }
    let _ = test_support::tree([64, 64]).frame(res);
}

/// A window's image or item icon whose file is on its way is blank for now
/// and not failed: the frame goes on, the window draws again, the images
/// after it still get the frame's reads, and it shows once its file is here.
/// One whose file does not exist is failed for good. Catches a window that
/// waits for a download, art left out for the session, or a download that uses
/// up the reads of the art that is here.
#[test]
fn a_windows_art_shows_once_its_file_is_here() {
    const FAR: u32 = 200;
    const MODEL: u32 = 201;
    const TINTED: u32 = 202;
    const MISSING: u32 = 203;
    let source = Late::new();
    source.land(7, Some(texel()));
    let shared: Arc<dyn AssetSource> = Arc::<Late>::clone(&source);
    let mut res = Resources::new(UiArt::open_source(shared).expect("the art"));
    res.set_decode_budget(Some(1));

    let icon = |res: &mut Resources| res.item_icon(MODEL, ItemDye::default());
    assert_eq!(res.image(FAR), None);
    assert_eq!(icon(&mut res), None);
    assert_eq!(res.image_colour_shifted(TINTED, 1), None);
    assert_eq!(res.image(MISSING), None);
    assert!(res.image(7).is_some(), "the one read is still to spend");
    let _ = test_support::tree([64, 64]).frame(&mut res);
    assert!(res.images_waiting(), "the window draws again");
    assert!(!res.image_registered(FAR), "not failed");

    source.land(FAR.into(), Some(texel()));
    source.land(TINTED.into(), Some(texel()));
    until(&mut res, "the image", |res| res.image(FAR).is_some());
    until(&mut res, "the recoloured image", |res| {
        res.image_colour_shifted(TINTED, 1).is_some()
    });
    source.land(MISSING.into(), None);
    until(&mut res, "the missing image", |res| {
        res.image(MISSING).is_none() && res.image_registered(MISSING)
    });

    // The model has no icon of its own: the client's two fallbacks.
    source.land(MODEL.into(), Some(b"no model".to_vec()));
    for file in [
        eden_client::ui_art::ICON_FALLBACK,
        eden_client::ui_art::ICON_FALLBACK_MASK,
    ] {
        source.land(file.into(), Some(texel()));
    }
    until(&mut res, "the icon", |res| icon(res).is_some());
    assert!(res.image(FAR).is_some() && icon(&mut res).is_some());
    assert!(res.image(MISSING).is_none());
    let _ = test_support::tree([64, 64]).frame(&mut res);
    assert!(!res.images_waiting(), "nothing is on its way any more");
}
