//! The session world's map (geometry, props, surfaces,
//! foliage, navmesh) from an ingested container with no archive behind it,
//! through [`super::world_loaders_from`] and the [`super::world_feed`]'s
//! navmesh. `#[ignore]`: needs `EDEN_GAME_DAT`.
//!
//! The map is read over the archive through a recording source; exactly the
//! files it read go into a fresh container (as an ingest stores them); the
//! session's loaders open that container alone and must read the same.
//!
//! Eden-original; no reference-project provenance.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use eden_assets::map::MapChunks;
use eden_assets::map::bloat::{
    BloatLimits, IntensityRounding, MAP_CONTAINER_TYPE, MapDetail, ModelCollision, bloat_map_as,
};
use eden_assets::texture::attx_bloat::bloat_attx_as;
use eden_assets::texture::bloat::bloat_atex_as;
use eden_client::map_content::foliage::draw::FoliageLoader;
use eden_client::map_content::foliage::installed_tables;
use eden_client::map_content::geometry::MapLoader;
use eden_client::map_content::textures::{MapSurface, SurfaceLoader, TileTexture};
use eden_store::{AssetSource, LegacyArchiveSource};

use crate::ui_demo::container_pages::{Recording, ingest_subset};

/// The world feed's demo map (`world_feed` tests' `DEMO_MAP`).
const MAP: u32 = 214_476;

/// A hash of `value`'s `Debug` text: the whole decoded value, compared.
fn digest(value: &impl std::fmt::Debug) -> u64 {
    let mut hasher = DefaultHasher::new();
    format!("{value:?}").hash(&mut hasher);
    hasher.finish()
}

/// The props, part by part: their `Debug` text whole carries the
/// animation's `HashMap`, whose order moves run to run (the archive twice).
fn props(props: &eden_client::map_content::geometry::MapProps) -> u64 {
    let parts: Vec<_> = (0..props.len())
        .map(|i| format!("{:?} {:?}", props.part(i), props.part_origin(i)))
        .collect();
    digest(&(props.outcome(), parts, props.textures(), props.cubes()))
}

/// A surface without its tiles' smaller mip levels, which the client makes
/// from level 0 when it stores a tile.
fn surface_near(surface: &MapSurface) -> u64 {
    let tiles: Vec<_> = surface
        .textures()
        .iter()
        .map(|tile| {
            tile.as_ref()
                .map(|t| (t.file_id(), t.levels().len(), t.levels().first()))
        })
        .collect();
    digest(&(
        (surface.cells_x(), surface.cells_y()),
        surface.tiles(),
        surface.variations(),
        surface.texture_ids(),
        surface.priorities(),
        surface.outcome(),
        surface.shiny_plate(),
        tiles,
    ))
}

/// What the session reads of [`MAP`], as digests.
fn read(
    maps: &MapLoader,
    surfaces: &SurfaceLoader,
    foliage: &FoliageLoader,
) -> [(&'static str, u64); 7] {
    read_map(MAP, maps, surfaces, foliage)
}

/// What the session reads of `map`, as digests.
fn read_map(
    map: u32,
    maps: &MapLoader,
    surfaces: &SurfaceLoader,
    foliage: &FoliageLoader,
) -> [(&'static str, u64); 7] {
    [
        ("geometry", digest(&maps.map(map))),
        ("props", props(&maps.props(map))),
        ("prop tags", digest(&maps.prop_tags(map))),
        (
            "navmesh",
            digest(&maps.path_map(map).map_err(|e| e.to_string())),
        ),
        ("surfaces", digest(&surfaces.surface(map))),
        ("surfaces, near", surface_near(&surfaces.surface(map))),
        ("foliage", digest(&foliage.foliage(map))),
    ]
}

#[test]
#[ignore = "requires the real Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_session_world_reads_the_same_from_an_ingested_container_alone() {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let Some(dat) = std::env::var_os("EDEN_GAME_DAT").map(std::path::PathBuf::from) else {
        assert!(!required, "EDEN_REQUIRE_GAME_DAT=1 but no EDEN_GAME_DAT");
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT is not set");
        return;
    };
    let legacy: Arc<dyn AssetSource> = Arc::new(LegacyArchiveSource::open(&dat).expect("archive"));
    let recording = Arc::new(Recording {
        inner: Arc::clone(&legacy),
        ids: Mutex::default(),
    });
    let chain = || eden_store::bootstrap_source(Arc::<Recording>::clone(&recording));
    let from_dat = read(
        &MapLoader::from_provisioning(chain()),
        &SurfaceLoader::from_provisioning(chain()),
        &FoliageLoader::from_provisioning(chain(), Some(&dat)),
    );
    let ids = std::mem::take(&mut *recording.ids.lock().expect("ids"));
    let dir = std::env::temp_dir().join(format!("eden-world-subset-{}", std::process::id()));
    let root = dir.join("eden.container");
    let held = ingest_subset(&dat, &legacy, &ids, &root);
    println!(
        "map {MAP} read {} ids, {held} records in the container",
        ids.len()
    );

    // The session's own opening, the container alone (no archive).
    let (maps, surfaces, foliage) =
        super::world_loaders_from(Some(&root), None).expect("the session's loaders");
    let from_container = read(&maps, &surfaces, &foliage);
    // The world feed's navmesh, as `WorldFeed::navmesh_of` opens it.
    let navmesh = MapLoader::open_container_then_legacy(Some(&root), None)
        .expect("the feed's loader")
        .path_map(MAP)
        .is_ok();
    drop(std::fs::remove_dir_all(&dir));
    println!("{from_dat:?}");
    assert!(navmesh, "map {MAP}'s navmesh from the container");
    assert!(
        from_dat.iter().all(|&(_, d)| d != 0) && ids.len() > 10,
        "{ids:?}"
    );
    assert_eq!(from_container, from_dat, "the same reads, no Gw.dat");
}

/// The file service, scripted over the archive: each file in
/// the form the service sends (stream 0, `read_download_form`; the head where
/// a file has none), by fileId = baseId under an identity table, and every id
/// it was asked for.
#[derive(Debug)]
struct Service {
    legacy: Arc<LegacyArchiveSource>,
    asked: Mutex<Vec<u64>>,
}

/// The scripted dependency table's id (no archive file has it).
const TABLE: u64 = 0xFFFF_FF00;

impl AssetSource for Service {
    fn name(&self) -> &'static str {
        "scripted-service"
    }

    fn fetch(
        &self,
        req: eden_store::FetchRequest,
    ) -> eden_store::BoxFuture<'_, Result<eden_store::Asset, eden_store::StoreError>> {
        self.asked.lock().expect("asked").push(req.id.raw());
        if req.id.raw() == TABLE {
            // A zero header and one record converting to itself: no conversions.
            let bytes: Vec<u8> = [0u32, 1, 1, 0]
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .collect();
            let asset = eden_store::Asset {
                id: req.id,
                bytes: Arc::from(bytes.into_boxed_slice()),
                provenance: eden_store::Provenance::Fixture,
                verification: eden_store::Verification::Unchecked,
            };
            return Box::pin(async move { Ok(asset) });
        }
        match self.legacy.read_download_form(req.id) {
            Ok(asset) => Box::pin(async move { Ok(asset) }),
            Err(_) => self.legacy.fetch(req),
        }
    }

    fn probe(&self, _id: eden_core::AssetId) -> eden_store::Presence {
        eden_store::Presence::Unknown
    }

    fn fetch_many(
        &self,
        _ids: Vec<eden_core::AssetId>,
        _out: std::sync::mpsc::SyncSender<eden_store::Completion>,
    ) -> eden_store::BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// The archive's download forms, each in the form a client rounding as
/// `rounding` stores it.
#[derive(Debug)]
struct StoredAs {
    legacy: Arc<LegacyArchiveSource>,
    rounding: IntensityRounding,
}

impl StoredAs {
    /// The stored form of `served`; `None` for a file stored as served.
    fn stored(&self, served: &[u8]) -> Option<Vec<u8>> {
        if served.starts_with(b"ATEX") {
            return Some(bloat_atex_as(served, self.rounding).expect("a texture's stored form"));
        }
        if served.starts_with(b"ATTX") {
            return bloat_attx_as(served, self.rounding);
        }
        let kind = MapChunks::parse(served).ok()?.container_type;
        if kind != MAP_CONTAINER_TYPE {
            return None;
        }
        let mut models = |model: u32| {
            let id = eden_core::AssetId::from_raw(u64::from(model));
            let model = self.legacy.read_download_form(id).ok()?;
            Some(ModelCollision::from_download_form(&model.bytes))
        };
        let map = bloat_map_as(
            served,
            &mut models,
            &BloatLimits::default(),
            self.rounding,
            MapDetail::default(),
            installed_tables(None),
        );
        Some(map.expect("the map's stored form").bytes)
    }
}

impl AssetSource for StoredAs {
    fn name(&self) -> &'static str {
        "stored-as"
    }

    fn fetch(
        &self,
        req: eden_store::FetchRequest,
    ) -> eden_store::BoxFuture<'_, Result<eden_store::Asset, eden_store::StoreError>> {
        let Ok(mut asset) = self.legacy.read_download_form(req.id) else {
            return self.legacy.fetch(req);
        };
        if let Some(bytes) = self.stored(&asset.bytes) {
            asset.bytes = Arc::from(bytes.into_boxed_slice());
        }
        Box::pin(async move { Ok(asset) })
    }

    fn probe(&self, _id: eden_core::AssetId) -> eden_store::Presence {
        eden_store::Presence::Unknown
    }

    fn fetch_many(
        &self,
        _ids: Vec<eden_core::AssetId>,
        _out: std::sync::mpsc::SyncSender<eden_store::Completion>,
    ) -> eden_store::BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// [`read`]'s digests of the map, and its surface whole.
type Reads = ([(&'static str, u64); 7], MapSurface);

/// [`MAP`] read over `dat`'s files as a client rounding as `rounding` stores
/// them.
fn read_stored_as(dat: &std::path::Path, rounding: IntensityRounding) -> Reads {
    let source: Arc<dyn AssetSource> = Arc::new(StoredAs {
        legacy: Arc::new(LegacyArchiveSource::open(dat).expect("archive")),
        rounding,
    });
    let chain = || eden_store::bootstrap_source(Arc::clone(&source));
    let surfaces = SurfaceLoader::from_provisioning(chain());
    let reads = read(
        &MapLoader::from_provisioning(chain()),
        &surfaces,
        &FoliageLoader::from_provisioning(chain(), Some(dat)),
    );
    (reads, surfaces.surface(MAP))
}

/// **Play while it downloads:** the session's loaders over an EMPTY
/// container served on demand (`eden_store::serve_on_demand`; the real
/// container, writer and write-through, only the file service scripted, over
/// the archive's download forms, stored bloated at the write) read the demo map
/// as today's client stores it ([`StoredAs`], half away); every file is asked
/// for once, and a second session reads it all from the container.
///
/// Each of the archive's own files is an older or a newer client's: its
/// navmesh and each ground tile must be exactly one of the two roundings'
/// ([`IntensityRounding`]). All else reads as the archive does.
///
/// `#[ignore]`: needs `EDEN_GAME_DAT`.
#[test]
#[ignore = "requires the real Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_session_world_reads_the_same_on_demand_over_an_empty_container() {
    use eden_store::{
        AssetStore, CompositeSource, IoPool, LocalContainerSource, LocalContainerStore,
        WriteThroughSource,
    };
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let Some(dat) = std::env::var_os("EDEN_GAME_DAT").map(std::path::PathBuf::from) else {
        assert!(!required, "EDEN_REQUIRE_GAME_DAT=1 but no EDEN_GAME_DAT");
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT is not set");
        return;
    };
    let legacy: Arc<dyn AssetSource> = Arc::new(LegacyArchiveSource::open(&dat).expect("archive"));
    let chain = || eden_store::bootstrap_source(Arc::clone(&legacy));
    let from_dat = read(
        &MapLoader::from_provisioning(chain()),
        &SurfaceLoader::from_provisioning(chain()),
        &FoliageLoader::from_provisioning(chain(), Some(&dat)),
    );

    let (away, away_surface) = read_stored_as(&dat, IntensityRounding::HalfAway);
    let (even, even_surface) = read_stored_as(&dat, IntensityRounding::HalfEven);

    let dir = std::env::temp_dir().join(format!("eden-world-rounding-{}", std::process::id()));
    let root = dir.join("eden.container");
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).expect("temp dir");
    eden_container::Container::create(&root, eden_container::ContainerOptions::default())
        .expect("an empty container");
    let container = eden_container::Container::open(&root).expect("open");
    let pool = Arc::new(IoPool::default_for_reads());
    let local: Arc<dyn AssetSource> = Arc::new(LocalContainerSource::new(
        Arc::clone(&container),
        Arc::clone(&pool),
    ));
    let store = Arc::new(LocalContainerStore::new(&container, pool).expect("the writer"));
    let service = Arc::new(Service {
        legacy: Arc::new(LegacyArchiveSource::open(&dat).expect("archive")),
        asked: Mutex::default(),
    });
    let writer: Arc<dyn AssetStore> = Arc::<LocalContainerStore>::clone(&store);
    let source: Arc<dyn AssetSource> = Arc::new(CompositeSource::new(vec![
        local,
        // Stored as the client stores it (bloated at the
        // write); the loaders read what is stored and bloat nothing.
        Arc::new(
            WriteThroughSource::new(Arc::<Service>::clone(&service), writer).with_stored_form(
                Some(Arc::new(
                    eden_client::setup::download::ServiceForm::default(),
                )),
            ),
        ),
    ]));
    let serving =
        eden_store::serve_on_demand(Some(&root), eden_core::AssetId::from_raw(TABLE), source)
            .expect("served on demand");

    let session = || {
        let (maps, surfaces, foliage) =
            super::world_loaders_from(Some(&root), None).expect("the session's loaders");
        read(&maps, &surfaces, &foliage)
    };
    let first = session();
    let asked = std::mem::take(&mut *service.asked.lock().expect("asked"));
    let second = session();
    let again = std::mem::take(&mut *service.asked.lock().expect("asked"));
    // The weather's, which no map names: fetched, stored and decoded.
    let weather = MapLoader::open_container_then_legacy(Some(&root), None)
        .expect("the session's loader")
        .textures(crate::map_weather::precip_draw::TEXTURES.to_vec());
    drop(serving);
    store.close().expect("close");
    drop(store);
    drop(container);
    drop(std::fs::remove_dir_all(&dir));

    // A file two loaders ask for at once may be fetched twice in flight
    // (write-through dedups nothing in flight); once kept, never again.
    let unique: std::collections::BTreeSet<u64> = asked.iter().copied().collect();
    println!(
        "map {MAP} on demand: {} requests for {} files, {} asked again",
        asked.len(),
        unique.len(),
        again.len()
    );
    assert!(unique.len() > 10, "{asked:?}");
    assert!(
        again.is_empty(),
        "the second session reads the container: {again:?}"
    );
    assert_eq!(first, away, "the stored forms, from an empty container");
    assert_eq!(second, away);
    assert_eq!(
        weather
            .iter()
            .map(eden_client::SceneTexture::file_id)
            .collect::<Vec<_>>(),
        crate::map_weather::precip_draw::TEXTURES
    );
    let dat_surface = SurfaceLoader::from_provisioning(chain()).surface(MAP);
    assert_one_of_two_roundings(
        &(from_dat, dat_surface),
        &(away, away_surface),
        &(even, even_surface),
    );
}

/// The archive's reads are the stored forms': its navmesh and each ground tile
/// one of the two roundings' exactly, all else equal.
fn assert_one_of_two_roundings(dat: &Reads, away: &Reads, even: &Reads) {
    for (((part, dat), (_, away)), (_, even)) in dat.0.iter().zip(&away.0).zip(&even.0) {
        match *part {
            "navmesh" => assert!(
                dat == away || dat == even,
                "Gw.dat's {part} is neither rounding's"
            ),
            // Tile by tile below.
            "surfaces" => {}
            _ => assert_eq!(dat, away, "Gw.dat's {part}"),
        }
    }
    let tiles = dat.1.textures();
    assert!(!tiles.is_empty(), "no ground tile read");
    for ((dat, away), even) in tiles.iter().zip(away.1.textures()).zip(even.1.textures()) {
        let id = dat.as_ref().map(TileTexture::file_id);
        assert!(
            dat == away || dat == even,
            "Gw.dat's tile {id:?} is neither rounding's"
        );
    }
}

/// A REAL `-image` container's records, served by fileId as the file service
/// served them (the container holds stream 0, nothing bloated), and every id
/// asked for.
#[derive(Debug)]
struct Served {
    container: Arc<eden_container::Container>,
}

impl AssetSource for Served {
    fn name(&self) -> &'static str {
        "served-container"
    }

    fn fetch(
        &self,
        req: eden_store::FetchRequest,
    ) -> eden_store::BoxFuture<'_, Result<eden_store::Asset, eden_store::StoreError>> {
        let read = self.container.read(req.id).map(|bytes| eden_store::Asset {
            id: req.id,
            bytes: Arc::from(bytes.into_boxed_slice()),
            provenance: eden_store::Provenance::Fixture,
            verification: eden_store::Verification::Unchecked,
        });
        let id = req.id;
        Box::pin(async move {
            read.map_err(|_| eden_store::StoreError::NotFound {
                id,
                origin: "served-container",
            })
        })
    }

    fn probe(&self, _id: eden_core::AssetId) -> eden_store::Presence {
        eden_store::Presence::Unknown
    }

    fn fetch_many(
        &self,
        _ids: Vec<eden_core::AssetId>,
        _out: std::sync::mpsc::SyncSender<eden_store::Completion>,
    ) -> eden_store::BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// **the real service forms, through the
/// write path.** A `-image` container holding the files as served
/// (`EDEN_SERVED_CONTAINER`, read only) plays the file service: each file it
/// holds is served as it was received, stored through the write (`ServiceForm`,
/// bloated at the write) into an EMPTY container served on demand, and the
/// session's loaders read maps 13565 and 287493 there. Each read is compared
/// with the archive's; a difference is printed per part (the report), and the
/// test fails on any. `#[ignore]`: needs `EDEN_GAME_DAT` and
/// `EDEN_SERVED_CONTAINER`.
#[test]
#[ignore = "requires EDEN_GAME_DAT and EDEN_SERVED_CONTAINER (a live -image container)"]
#[allow(
    clippy::too_many_lines,
    clippy::many_single_char_names,
    reason = "one retail triage: the reads and their per-part comparison print as one report"
)]
fn real_service_forms_read_the_same_through_the_write() {
    use eden_store::{
        AssetStore, CompositeSource, IoPool, LocalContainerSource, LocalContainerStore,
        WriteThroughSource,
    };
    let (Some(dat), Some(served)) = (
        std::env::var_os("EDEN_GAME_DAT").map(std::path::PathBuf::from),
        std::env::var_os("EDEN_SERVED_CONTAINER").map(std::path::PathBuf::from),
    ) else {
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT or EDEN_SERVED_CONTAINER is not set");
        return;
    };
    let served = eden_container::Container::open(&served).expect("the served container");
    let record = served
        .read(eden_store::PROVISIONING_RECORD_ID)
        .ok()
        .and_then(|bytes| eden_store::ProvisioningRecord::parse(&bytes).ok())
        .expect("its provisioning record");
    let legacy: Arc<dyn AssetSource> = Arc::new(LegacyArchiveSource::open(&dat).expect("archive"));
    let chain = || eden_store::bootstrap_source(Arc::clone(&legacy));

    let dir = std::env::temp_dir().join(format!("eden-real-{}", std::process::id()));
    let root = dir.join("eden.container");
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).expect("temp dir");
    eden_container::Container::create(&root, eden_container::ContainerOptions::default())
        .expect("an empty container");
    let container = eden_container::Container::open(&root).expect("open");
    let pool = Arc::new(IoPool::default_for_reads());
    let local: Arc<dyn AssetSource> = Arc::new(LocalContainerSource::new(
        Arc::clone(&container),
        Arc::clone(&pool),
    ));
    let store = Arc::new(LocalContainerStore::new(&container, pool).expect("the writer"));
    let writer: Arc<dyn AssetStore> = Arc::<LocalContainerStore>::clone(&store);
    let upstream: Arc<dyn AssetSource> = Arc::new(Served { container: served });
    // The announced table, as the live chain's `record_announcement` tells it.
    let form = Arc::new(eden_client::setup::download::ServiceForm::default());
    form.announced(record.depend_table, record.latest_exe);
    let source: Arc<dyn AssetSource> = Arc::new(CompositeSource::new(vec![
        local,
        Arc::new(WriteThroughSource::new(upstream, writer).with_stored_form(Some(form))),
    ]));
    let serving = eden_store::serve_on_demand(
        Some(&root),
        eden_core::AssetId::from_raw(u64::from(record.depend_table)),
        source,
    )
    .expect("served on demand");

    let mut differ = Vec::new();
    for map in [13_565_u32, 287_493] {
        let want = read_map(
            map,
            &MapLoader::from_provisioning(chain()),
            &SurfaceLoader::from_provisioning(chain()),
            &FoliageLoader::from_provisioning(chain(), Some(&dat)),
        );
        let (maps, surfaces, foliage) =
            super::world_loaders_from(Some(&root), None).expect("the session's loaders");
        let got = read_map(map, &maps, &surfaces, &foliage);
        for ((part, w), (_, g)) in want.iter().zip(got.iter()) {
            let same = w == g;
            println!(
                "map {map} {part}: {}",
                if same { "same" } else { "DIFFERS" }
            );
            if !same {
                differ.push(format!("{map} {part}"));
            }
        }
        let (dat_map, real_map) = (
            MapLoader::from_provisioning(chain()).map(map),
            maps.map(map),
        );
        println!("map {map} Gw.dat: {:?}", dat_map.outcome());
        println!("map {map} real:   {:?}", real_map.outcome());
        // Triage detail: the stored map against the archive's head, chunk by chunk;
        // the served bytes against the archive's own stream 0; the surfaces' textures.
        let reader = eden_store::bootstrap_container_then_legacy(Some(&root), None).expect("chain");
        let fetch = |s: &dyn AssetSource, id: u32| {
            eden_store::block_on(s.fetch(eden_store::FetchRequest::one_off(
                eden_core::AssetId::from_raw(u64::from(id)),
            )))
            .map(|a| a.bytes.to_vec())
        };
        let stored = fetch(reader.source().as_ref(), map).expect("stored");
        let head = fetch(legacy.as_ref(), map).expect("head");
        let chunks = |bytes: &[u8]| -> Vec<(String, Vec<u8>)> {
            eden_assets::map::MapChunks::parse(bytes).map_or_else(
                |_| Vec::new(),
                |c| {
                    c.iter()
                        .map(|k| (format!("{:?}", k.id.base), k.bytes.to_vec()))
                        .collect()
                },
            )
        };
        let (s, h) = (chunks(&stored), chunks(&head));
        let differing: Vec<String> = s
            .iter()
            .zip(h.iter())
            .filter(|(a, b)| a != b)
            .map(|(a, b)| format!("{}({}B vs {} {}B)", a.0, a.1.len(), b.0, b.1.len()))
            .collect();
        println!(
            "map {map} stored {} B / {} chunks vs head {} B / {} chunks; differing: {differing:?}",
            stored.len(),
            s.len(),
            head.len(),
            h.len()
        );
        let served_s0 = LegacyArchiveSource::open(&dat)
            .ok()
            .and_then(|l| {
                l.read_download_form(eden_core::AssetId::from_raw(u64::from(map)))
                    .ok()
            })
            .map(|a| a.bytes.to_vec());
        println!(
            "map {map} Gw.dat stream 0 {} B",
            served_s0.as_ref().map_or(0, Vec::len)
        );
        let (ds, rs) = (
            SurfaceLoader::from_provisioning(chain()).surface(map),
            surfaces.surface(map),
        );
        println!("map {map} surfaces Gw.dat {:?}", ds.outcome());
        println!("map {map} surfaces real   {:?}", rs.outcome());
        for &t in ds.texture_ids() {
            let (a, b) = (
                fetch(legacy.as_ref(), t),
                fetch(reader.source().as_ref(), t),
            );
            let same = matches!((&a, &b), (Ok(x), Ok(y)) if x == y);
            if !same {
                println!(
                    "map {map} texture {t}: Gw.dat {:?} vs stored {:?}",
                    a.as_ref().map(|v| (
                        v.len(),
                        String::from_utf8_lossy(&v[..4.min(v.len())]).into_owned()
                    )),
                    b.as_ref().map(|v| (
                        v.len(),
                        String::from_utf8_lossy(&v[..4.min(v.len())]).into_owned()
                    )),
                );
            }
        }
    }
    drop(serving);
    store.close().expect("close");
    drop(store);
    drop(container);
    drop(std::fs::remove_dir_all(&dir));
    assert!(differ.is_empty(), "differs: {differ:?}");
}
