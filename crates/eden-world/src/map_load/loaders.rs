//! The asset chains a map load reads through: the map archive, the terrain
//! surfaces and the foliage.

use eden_link::net::{LiveDial, LiveSelection, NetworkError};

use eden_base::run_env::GAME_DAT_ENV;

use eden_base::report;

use eden_base::report_causes;

/// The user's permit for a live selection (`ui_flow::live::live_permit`,
/// the tree's one mint), handed in by the caller.
pub type Permit = fn(LiveSelection) -> Result<LiveDial, NetworkError>;

/// The asset chain the map is read out of.
///
/// An archive the user **named** wins and never falls through: substituting a
/// source the user did not name would report the wrong thing about which one
/// answered.
pub fn map_loader() -> Option<eden_client::map_content::geometry::MapLoader> {
    if let Some(path) = eden_base::profile::game_dat() {
        // The explore chain (a developer switch; unset, `None`).
        if let Some(explore) = eden_client::map_content::memo::explore_provisioning(&path) {
            return explore
                .map(eden_client::map_content::geometry::MapLoader::from_provisioning)
                .map_err(|error| report(&format_args!("EDEN_EXPLORE_CONTAINER: {error}")))
                .ok();
        }
        return match eden_client::map_content::geometry::MapLoader::open_legacy_archive(&path) {
            Ok(loader) => Some(loader),
            Err(error) => {
                report(&format_args!(
                    "{GAME_DAT_ENV} names an archive that will not open: {error}"
                ));
                report_causes(&error);
                None
            }
        };
    }
    match eden_client::map_content::geometry::MapLoader::open_or_network(None) {
        Ok(loader) => {
            if loader.is_network_only() {
                report(&format_args!(
                    "no container on this machine: the map is downloaded from the file \
                     service and NOTHING is kept. Run -image to build a container, or \
                     set {GAME_DAT_ENV}"
                ));
            }
            Some(loader)
        }
        Err(error) => {
            report(&format_args!("no asset chain: {error}"));
            report_causes(&error);
            None
        }
    }
}

/// The chain for files no map names (the weather's textures, an environment
/// read again) while a map is up: the archive, when one is named, as
/// [`map_loader`]; else Eden's container as the session reads it, which
/// fetches a file it does not hold yet when it is served on demand
/// (`eden_store::serve_on_demand`). [`map_loader`] alone would not: its own
/// file service is refused to a session.
pub fn session_map_loader() -> Option<eden_client::map_content::geometry::MapLoader> {
    if eden_base::profile::game_dat().is_none()
        && let Some(loader) = served_map_loader(None)
    {
        return Some(loader);
    }
    map_loader()
}

/// The container at `root` (else the resolved one) as a session reads it;
/// `None` when there is none it can use.
fn served_map_loader(
    root: Option<&std::path::Path>,
) -> Option<eden_client::map_content::geometry::MapLoader> {
    eden_client::map_content::geometry::MapLoader::open_container_then_legacy(root, None).ok()
}

/// The texture chain the map's ground is read out of.
///
/// [`map_loader`]'s sibling and deliberately a second loader rather than a
/// method on the first: geometry and textures fail independently — a map whose
/// tile textures will not decode still has a heightfield — and one loader
/// returning both would have to say which half it managed.
pub fn surface_loader() -> Option<eden_client::map_content::textures::SurfaceLoader> {
    if let Some(path) = eden_base::profile::game_dat() {
        if let Some(explore) = eden_client::map_content::memo::explore_provisioning(&path) {
            return explore
                .map(eden_client::map_content::textures::SurfaceLoader::from_provisioning)
                .map_err(|error| report(&format_args!("EDEN_EXPLORE_CONTAINER: {error}")))
                .ok();
        }
        return match eden_client::map_content::textures::SurfaceLoader::open_legacy_archive(&path) {
            Ok(loader) => Some(loader),
            Err(error) => {
                report(&format_args!(
                    "{GAME_DAT_ENV} names an archive the texture chain will not open: {error}"
                ));
                None
            }
        };
    }
    eden_client::map_content::textures::SurfaceLoader::open_or_network(None)
        .map_err(|error| report(&format_args!("no texture chain: {error}")))
        .ok()
}

/// The chain the map's generated foliage is read out of.
///
/// [`map_loader`]'s and [`surface_loader`]'s sibling, and a third chain for the
/// reason `FoliageLoader`'s own docs give: `MapLoader` holds its provisioning
/// privately, and geometry, texturing and foliage fail independently — a map
/// whose zones will not decode still has a ground.
pub fn foliage_loader(
    permit: Permit,
) -> Option<eden_client::map_content::foliage::draw::FoliageLoader> {
    use eden_client::map_content::foliage::draw::FoliageLoader;
    if let Some(path) = eden_base::profile::game_dat() {
        if let Some(explore) = eden_client::map_content::memo::explore_provisioning(&path) {
            return explore
                .map(|chain| FoliageLoader::from_provisioning(chain, Some(&path)))
                .map_err(|error| report(&format_args!("EDEN_EXPLORE_CONTAINER: {error}")))
                .ok();
        }
        return match FoliageLoader::open_legacy_archive(&path) {
            Ok(loader) => Some(loader),
            Err(error) => {
                report(&format_args!(
                    "{GAME_DAT_ENV} names an archive the foliage chain will not open: {error}"
                ));
                None
            }
        };
    }
    fetch_recorded_exe(permit);
    FoliageLoader::open_or_network(None)
        .map_err(|error| report(&format_args!("no foliage chain: {error}")))
        .ok()
}

/// With no archive, the foliage tables come from the executable Eden's container
/// recorded (`map_content::foliage::tables_in_container`). When the container names
/// one it does not hold, it is fetched once into the container by `-image`'s own path
/// (`image::image` with `Updates::Explicit`, no second fetch path) under the live
/// permit, before the foliage chain opens. **Only a run that selected live gets the
/// permit** (`EDEN_FLOW=live`); any other run dials nothing and says so, and the
/// scatter stays off. No container: nothing here.
fn fetch_recorded_exe(permit: Permit) {
    let Some(exe) = eden_client::map_content::foliage::recorded_exe_not_held(None) else {
        return;
    };
    let permit = match permit(LiveSelection::LiveFlow) {
        Ok(permit) => permit,
        Err(error) => {
            report(&format_args!(
                "the container's recorded Gw.exe ({exe}) is not held and is not fetched: no user                  permit ({error}); the foliage scatter is off"
            ));
            return;
        }
    };
    let ids = vec![eden_core::AssetId::from_raw(u64::from(exe))];
    let outcome = eden_client::image::image(
        None,
        eden_client::Updates::Explicit(ids),
        &mut eden_client::Progress::silent(),
        &eden_client::Cancel::new(),
        Some(&permit),
    );
    match outcome {
        Ok(outcome) if outcome.report.complete => report(&format_args!(
            "fetched the container's recorded Gw.exe ({exe}) for the foliage tables"
        )),
        Ok(_) => report(&format_args!(
            "fetching the container's recorded Gw.exe ({exe}) did not complete"
        )),
        Err(error) => report(&format_args!(
            "fetching the container's recorded Gw.exe ({exe}) failed: {error}"
        )),
    }
}

/// The map, its surfaces and its foliage out of Eden's container with
/// the archive behind it, either alone (the pregame's
/// chain; a map's download form is bloated at load,
/// `geometry::fetch_runtime_form`). **Never the file service**: `map_load`'s
/// loaders fall through to `open_or_network` without an archive, and
/// a flow must not reach the network implicitly.
pub fn world_loaders() -> Option<(
    eden_client::map_content::geometry::MapLoader,
    eden_client::map_content::textures::SurfaceLoader,
    eden_client::map_content::foliage::draw::FoliageLoader,
)> {
    world_loaders_from(None, eden_base::profile::game_dat().as_deref())
}

/// [`world_loaders`] over the container at `root` (else the resolved one)
/// and `dat`.
pub fn world_loaders_from(
    root: Option<&std::path::Path>,
    dat: Option<&std::path::Path>,
) -> Option<(
    eden_client::map_content::geometry::MapLoader,
    eden_client::map_content::textures::SurfaceLoader,
    eden_client::map_content::foliage::draw::FoliageLoader,
)> {
    let opened = (
        eden_client::map_content::geometry::MapLoader::open_container_then_legacy(root, dat),
        eden_client::map_content::textures::SurfaceLoader::open_container_then_legacy(root, dat),
        eden_client::map_content::foliage::draw::FoliageLoader::open_container_then_legacy(
            root, dat,
        ),
    );
    match opened {
        (Ok(map), Ok(surfaces), Ok(foliage)) => Some((map, surfaces, foliage)),
        (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => {
            report(&format_args!(
                "session flow: the world viewer has no maps: neither Eden's container nor \
                 {GAME_DAT_ENV} opens ({error}; the file service is never used)"
            ));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use eden_core::AssetId;
    use eden_store::{
        Asset, AssetSource, AssetStore, BoxFuture, Completion, CompositeSource, FetchRequest,
        IoPool, LocalContainerSource, LocalContainerStore, Presence, Provenance, StoreError,
        Verification, WriteThroughSource,
    };

    const TABLE: u64 = 0xFFFF_FF00;

    /// A session's file service: it has every file, and keeps what it was
    /// asked for.
    #[derive(Debug, Default)]
    struct Service {
        asked: Mutex<Vec<u64>>,
    }

    impl AssetSource for Service {
        fn name(&self) -> &'static str {
            "scripted-service"
        }

        fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
            self.asked.lock().expect("asked").push(req.id.raw());
            // The table: a zero header and one record converting to itself.
            let words: &[u32] = if req.id.raw() == TABLE {
                &[0, 1, 1, 0]
            } else {
                &[7]
            };
            let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            let asset = Asset {
                id: req.id,
                bytes: Arc::from(bytes.into_boxed_slice()),
                provenance: Provenance::Fixture,
                verification: Verification::Unchecked,
            };
            Box::pin(async move { Ok(asset) })
        }

        fn probe(&self, _id: AssetId) -> Presence {
            Presence::Unknown
        }

        fn fetch_many(
            &self,
            _ids: Vec<AssetId>,
            _out: std::sync::mpsc::SyncSender<Completion>,
        ) -> BoxFuture<'_, ()> {
            Box::pin(async {})
        }
    }

    /// While a session downloads what it needs, the weather's textures come
    /// into a container that lacks them, and are read out of it from then on.
    ///
    /// Fails with `served_map_loader` through `MapLoader::open_or_network`, as
    /// [`super::map_loader`] opens it.
    #[test]
    fn a_container_without_the_weathers_textures_gets_them_on_demand() {
        let dir = std::env::temp_dir().join(format!("eden-served-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let root = dir.join("eden.container");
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
        let service = Arc::new(Service::default());
        let source = Arc::new(CompositeSource::new(vec![
            local,
            Arc::new(WriteThroughSource::new(
                Arc::<Service>::clone(&service),
                writer,
            )),
        ]));
        let serving = eden_store::serve_on_demand(Some(&root), AssetId::from_raw(TABLE), source)
            .expect("served on demand");

        let wanted = crate::map_weather::precip_draw::TEXTURES.map(u64::from);
        let read = || {
            let loader = super::served_map_loader(Some(&root)).expect("the session's chain");
            for id in wanted.map(AssetId::from_raw) {
                let source = loader.asset_source();
                let asset = eden_store::block_on(source.fetch(FetchRequest::one_off(id)));
                assert_eq!(asset.expect("fetched").id, id);
            }
            std::mem::take(&mut *service.asked.lock().expect("asked"))
        };
        let (first, second) = (read(), read());
        drop(serving);
        store.close().expect("close");
        drop((store, container));
        drop(std::fs::remove_dir_all(&dir));

        assert!(wanted.iter().all(|id| first.contains(id)), "{first:?}");
        assert!(second.is_empty(), "the container has them: {second:?}");
    }
}
