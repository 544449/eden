//! From `maps_hud/tiles.rs`.

#![allow(clippy::expect_used, reason = "a test")]

use std::sync::{Arc, mpsc};
use std::time::Duration;

use eden_client::ui_art::UiArt;
use eden_store::AssetSource;

use crate::maps_hud::tiles::serve;
use crate::ui_demo::late_art::{Late, texel};

/// A tile whose file is still downloading holds up no other and is there
/// once it lands; one with no such file has failed. Catches one slow tile that
/// keeps the whole map blank, or a tile given up on before its download ends.
#[test]
fn a_tile_on_its_way_holds_up_no_other() {
    let source = Late::new();
    source.land(7, Some(texel()));
    let shared: Arc<dyn AssetSource> = Arc::<Late>::clone(&source);
    let art = UiArt::open_source(shared).expect("the art");
    let (jobs, queue) = mpsc::channel();
    let (finished, done) = mpsc::channel();
    let thread = std::thread::spawn(move || serve(art, &queue, &finished));
    for file in [200, 201, 7] {
        jobs.send(file).expect("the thread listens");
    }
    let next = || {
        let (file, tile) = done
            .recv_timeout(Duration::from_secs(5))
            .expect("a tile within five seconds");
        (file, tile.is_some())
    };
    assert_eq!(next(), (7, true));
    source.land(201, None);
    assert_eq!(next(), (201, false));
    source.land(200, Some(texel()));
    assert_eq!(next(), (200, true));
    drop(jobs);
    thread.join().expect("it ends with its host");
}
