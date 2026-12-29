//! The readers over an ingested container with no
//! archive behind it. `#[ignore]`: needs the game executable beside `EDEN_GAME_DAT`.

use std::collections::BTreeSet;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};

use eden_core::AssetId;
use eden_store::{
    Asset, AssetSource, BoxFuture, Completion, FetchRequest, LegacyArchiveSource, Presence,
    StoreError,
};

use super::game_source;
use crate::armory::{Catalog, CostumeSets};
use crate::sound_files::SoundFiles;
use crate::ui_art::{ItemDye, UiArt};
use crate::ui_forms::{FORMS_FILE_ID, UiForms};
use crate::ui_strings::{Language, StringKey, StringService};

/// The caption-button sheet (`eden_ui::game::widgets::caption_buttons::SHEET`).
const SHEET: u32 = 143_762;
/// An item model whose head form lacks its UI impostor chunks
/// (`LegacyArchiveSource::read_download_form`'s docs).
const IMPOSTOR_MODEL: u32 = 9380;
/// The chooser's OK and Cancel (`crate::choose_account::text`).
const STRINGS: [u32; 2] = [0xad, 0x18];

/// A source that names every id it was asked for.
#[derive(Debug)]
struct Recording {
    inner: Arc<dyn AssetSource>,
    ids: Mutex<BTreeSet<AssetId>>,
}

impl Recording {
    fn note(&self, id: AssetId) {
        self.ids.lock().expect("ids").insert(id);
    }
}

impl AssetSource for Recording {
    fn name(&self) -> &'static str {
        "recording"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        self.note(req.id);
        self.inner.fetch(req)
    }

    fn probe(&self, id: AssetId) -> Presence {
        self.inner.probe(id)
    }

    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        for &id in &ids {
            self.note(id);
        }
        self.inner.fetch_many(ids, out)
    }
}

/// What each reader gives over `source`.
#[derive(Debug, PartialEq)]
struct Readout {
    forms: UiForms,
    pieces: usize,
    sound: Option<Arc<[u8]>>,
    sheet: (u32, u32, Arc<[u8]>),
    strings: Vec<String>,
}

fn read_all(source: &Arc<dyn AssetSource>, exe: &std::path::Path) -> Readout {
    let forms = UiForms::open_source(&**source).expect("forms");
    let pieces = Catalog::default()
        .with_source(&**source, &CostumeSets::default())
        .expect("the armory catalogue")
        .pieces()
        .len();
    let sound = SoundFiles::open_source(Arc::clone(source)).read(FORMS_FILE_ID);
    let mut art = UiArt::open_source(Arc::clone(source)).expect("art");
    let image = art.image(SHEET).expect("the caption sheet");
    let sheet = (image.width, image.height, Arc::clone(&image.rgba));
    let mut service =
        StringService::open_source(Arc::clone(source), exe, Language::ENGLISH).expect("strings");
    let strings = STRINGS
        .iter()
        .map(|&id| {
            let key = StringKey::Id(id);
            service.request(key);
            let start = std::time::Instant::now();
            loop {
                if let Some(landed) = service.poll().into_iter().find(|l| l.key == key) {
                    break landed
                        .result
                        .map_or_else(|e| format!("<{e}>"), |t| format!("{t:?}"));
                }
                assert!(
                    start.elapsed() < std::time::Duration::from_secs(20),
                    "string {id}"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        })
        .collect();
    Readout {
        forms,
        pieces,
        sound,
        sheet,
        strings,
    }
}

/// The readers ask an archive for their files; exactly those files go into
/// a fresh container in their head form (what ingest writes); the readers
/// then open from that container alone and read the same. Then the item
/// icon whose impostor only the download form carries: the container with
/// the archive behind it (`UiArt::open_game`) draws it as `UiArt::open` does.
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_readers_serve_from_an_ingested_container_with_no_game_dat() {
    use eden_container::{Container, ContainerOptions};
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let legacy: Arc<dyn AssetSource> = Arc::new(LegacyArchiveSource::open(&dat).expect("archive"));
    let recording = Arc::new(Recording {
        inner: Arc::clone(&legacy),
        ids: Mutex::default(),
    });
    let recorded: Arc<dyn AssetSource> = Arc::<Recording>::clone(&recording);
    let from_dat = read_all(&recorded, &exe);
    let ids = std::mem::take(&mut *recording.ids.lock().expect("ids"));

    let dir = std::env::temp_dir().join(format!("eden-retail-read-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    let root = dir.join("eden.container");
    std::fs::create_dir_all(&root).expect("root");
    Container::create(&root, ContainerOptions::default()).expect("create");
    let container = Container::open(&root).expect("open");
    let mut writer = container.open_writer().expect("writer");
    // As an ingest does: each asked file under every id hard-linked to its
    // MFT slot (a baseId and its fileId share one, `depend_source.rs`), plus
    // the depend table (the largest id hard-linked with kind `0x1001`, as
    // `eden_store::port_legacy_archive` picks it) the record names.
    let archive = eden_container::legacy::LegacyArchive::open_path(&dat).expect("archive");
    let group = |id: u32| -> Vec<u32> {
        archive.find_mft_index(id).map_or_else(Vec::new, |slot| {
            archive
                .directory_records()
                .filter(|record| record.mft_index == slot)
                .map(|record| record.file_id)
                .collect()
        })
    };
    let depend_table = group(0x1001).into_iter().max().expect("a depend table");
    let mut held = 0usize;
    let asked = ids
        .iter()
        .map(|id| u32::try_from(id.raw()).expect("a file id"));
    for file in asked.chain([depend_table]) {
        let Ok(bytes) = crate::geometry::fetch(&*legacy, file) else {
            continue;
        };
        for linked in group(file) {
            writer
                .put_and_commit(AssetId::from_raw(u64::from(linked)), &bytes)
                .expect("put");
            held += 1;
        }
    }
    drop(archive);
    let record = super::ProvisioningRecord {
        depend_table,
        latest_exe: 0,
    };
    writer
        .put_and_commit(super::PROVISIONING_RECORD_ID, &record.to_bytes())
        .expect("record");
    writer.close().expect("close");
    drop(container);
    println!("asked {} ids, {held} records in the container", ids.len());
    assert!(
        held >= 5,
        "forms, catalogue, sheet, a strings file and the table at least"
    );

    let alone = game_source(Some(&root), None).expect("the container alone");
    let from_container = read_all(&alone, &exe);
    assert_eq!(from_container, from_dat, "the same reads, no Gw.dat");
    assert!(from_dat.pieces > 0 && from_dat.strings.iter().all(|s| !s.starts_with('<')));

    let mut retail = UiArt::open(&dat).expect("art over Gw.dat");
    let want = retail
        .item_icon(IMPOSTOR_MODEL, ItemDye::default())
        .expect("icon");
    let mut chained = UiArt::open_game(Some(&root), Some(&dat)).expect("art over the chain");
    let got = chained
        .item_icon(IMPOSTOR_MODEL, ItemDye::default())
        .expect("icon");
    assert_eq!(
        (got.width, got.height, &got.rgba),
        (want.width, want.height, &want.rgba),
        "the download form from Gw.dat behind the container"
    );
    drop(std::fs::remove_dir_all(&dir));
}
