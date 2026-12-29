//! The asset chain held open ([`MapLoader`]), and what one map's chunks are
//! loaded from it.

use super::{
    GeometryError, MapGeometry, MapProps, Path, PropPolicy, load_map, load_props_with, props_load,
};

/// The read-only asset chain, held open, for loading maps out of.
///
/// [`crate::PregameLoader`]'s sibling and deliberately the same shape: the
/// three constructors are the three chains a developer can be sitting in front
/// of, and [`MapLoader::source_name`] is what says which one answered. It is
/// separate rather than a method on `PregameLoader` because a map view opens
/// no character and reads no chapter, and a loader that could do both would
/// have to be handed a chapter it does not use.
///
/// **Must be constructed inside the composition root's tokio runtime, and must
/// not outlive it** — `bootstrap_read_only_or_network` binds the game servers' file
/// transport to the current runtime. The same statement `PregameLoader`'s docs
/// make, for the same reason.
#[derive(Debug)]
pub struct MapLoader {
    pub(super) provisioning: eden_store::ReadOnlyProvisioning,
    /// The map file the last call read, so one load decompresses it once.
    memo: crate::map_content::memo::MapFileMemo,
}

impl MapLoader {
    /// The asset chain, for the Cartographer's bake
    /// thread (`maps::cartography::bake::bake_source`).
    #[must_use]
    pub fn asset_source(&self) -> std::sync::Arc<dyn eden_store::AssetSource> {
        std::sync::Arc::clone(self.provisioning.source())
    }

    /// The chain, with `file_id` (the map) served out of the memo.
    fn source(&self, file_id: u32) -> crate::map_content::memo::MemoSource<'_> {
        self.memo
            .source(self.provisioning.source().as_ref(), file_id)
    }

    /// Opens the local container, falling back to the file service when there
    /// is no container at all.
    ///
    /// **Only an absent container falls back**; one that exists and will not
    /// open is still an error. `eden_store::bootstrap_read_only_or_network`
    /// owns that distinction and lists the four inputs its `SUPERBLOCK` test
    /// cannot tell apart.
    ///
    /// **Neither arm draws a map's terrain, props or foliage today**: both
    /// serve stream 0, which Eden cannot expand for a map. See
    /// [`MapLoader::open_legacy_archive`].
    ///
    /// # Errors
    ///
    /// [`GeometryError::Source`] if the container location cannot be resolved,
    /// or a container that is there will not open.
    pub fn open_or_network(root: Option<&Path>) -> Result<Self, GeometryError> {
        let provisioning = eden_store::bootstrap_read_only_or_network(root)
            .map_err(|error| GeometryError::Source { error })?;
        Ok(Self::from_provisioning(provisioning))
    }

    /// Opens a chain over a retail archive: no container, no network.
    ///
    /// **For a map this is the chain that draws.** A
    /// map's MFT stream 0, which is what the file service sends and what an
    /// `-image` container holds, is a form Eden's readers cannot draw terrain,
    /// props or foliage from (sky, water and lights do decode). A model's
    /// stream 0 Eden does expand (`geometry::fetch_runtime_form`), which is why
    /// the pregame does not need the archive. For the session's loaders, every
    /// write from the service stores the map bloated
    /// (`setup::download::ServiceForm`), so a container draws.
    ///
    /// # Errors
    ///
    /// [`GeometryError::Source`] if the archive will not open or parse,
    /// including the retail client holding it open (Windows error 32).
    pub fn open_legacy_archive(path: &Path) -> Result<Self, GeometryError> {
        let provisioning = eden_store::bootstrap_legacy_archive(path)
            .map_err(|error| GeometryError::Source { error })?;
        Ok(Self::from_provisioning(provisioning))
    }

    /// Eden's container (`root`, else the resolved one)
    /// first and `game_dat` behind it, either alone
    /// (`eden_store::bootstrap_container_then_legacy`, the pregame's chain).
    /// An ingested container holds each map in its head (runtime) form, and
    /// so does one filled from the service (bloated at
    /// the write); readers never bloat.
    ///
    /// # Errors
    ///
    /// [`GeometryError::Source`] if neither the container nor `game_dat`
    /// opens.
    pub fn open_container_then_legacy(
        root: Option<&Path>,
        game_dat: Option<&Path>,
    ) -> Result<Self, GeometryError> {
        let provisioning = eden_store::bootstrap_container_then_legacy(root, game_dat)
            .map_err(|error| GeometryError::Source { error })?;
        Ok(Self::from_provisioning(provisioning))
    }

    /// Over a chain already provisioned
    /// (`eden_store::bootstrap_source`, a test's recording wrapper).
    #[must_use]
    pub fn from_provisioning(provisioning: eden_store::ReadOnlyProvisioning) -> Self {
        Self {
            provisioning,
            memo: crate::map_content::memo::MapFileMemo::default(),
        }
    }

    /// Whether this loader has no container behind it.
    ///
    /// **"No container", not "from the network"** — a retail-archive chain
    /// answers `true` too. [`MapLoader::source_name`] distinguishes them.
    #[must_use]
    pub fn is_network_only(&self) -> bool {
        self.provisioning.is_network_only()
    }

    /// The head source's own name: `composite`, `arenanet`, or `gw-dat`.
    #[must_use]
    pub fn source_name(&self) -> &'static str {
        self.provisioning.source_name()
    }

    /// A guild team's emblem ([`crate::tabard::team_emblem`]), its
    /// images from this loader's source.
    #[must_use]
    pub fn team_emblem(
        &self,
        colour: u32,
        tabard: &crate::tabard::GuildTabard,
    ) -> Option<crate::tabard::EmblemImage> {
        crate::tabard::team_emblem(self.provisioning.source().as_ref(), colour, tabard)
    }

    /// Decodes `ids` (ATEX `.dat` files) as RGBA8 level 0,
    /// in order; an id that will not decode is left out (logged by the
    /// decoder), so match by
    /// [`SceneTexture::file_id`](crate::scene::geometry::SceneTexture::file_id).
    #[must_use]
    pub fn textures(&self, ids: Vec<u32>) -> Vec<crate::scene::geometry::SceneTexture> {
        crate::scene::geometry::decode_base_textures(self.provisioning.source().as_ref(), ids).0
    }

    /// Loads one map out of the open chain.
    ///
    /// Total, exactly as [`load_map`] is.
    #[must_use]
    pub fn map(&self, file_id: u32) -> MapGeometry {
        load_map(&self.source(file_id), file_id)
    }

    /// Loads one map's props out of the open chain, under the default policy.
    ///
    /// Total, exactly as `load_props` is. Separate from [`MapLoader::map`]
    /// because the two fail independently: a map with no props still has a
    /// ground, and a few maps carry an instance array with no path table.
    #[must_use]
    pub fn props(&self, file_id: u32) -> MapProps {
        self.props_with(file_id, &crate::load_progress::LoadProgress::new())
    }

    /// [`MapLoader::props`], reporting into `progress` and stopping early if it
    /// is cancelled (the result is then partial and meant to be dropped).
    #[must_use]
    pub fn props_with(
        &self,
        file_id: u32,
        progress: &crate::load_progress::LoadProgress,
    ) -> MapProps {
        load_props_with(
            &self.source(file_id),
            file_id,
            PropPolicy::default(),
            progress,
        )
    }

    /// Loads one map's sky out of the open chain, or `None` if it has none.
    ///
    /// Total, exactly as [`crate::map_content::sky::load_map_sky`] is, and separate
    /// from [`MapLoader::map`] for [`MapLoader::props`]'s reason: an interior
    /// has a ground and no sky, and that is ordinary rather than a failure.
    #[must_use]
    pub fn sky(&self, file_id: u32) -> Option<crate::map_content::sky::MapSky> {
        crate::map_content::sky::load_map_sky(&self.source(file_id), file_id)
    }

    /// Loads one map's water out of the open chain, or `None` if it has none.
    ///
    /// [`MapLoader::sky`]'s sibling, total in the same way and `None` for the
    /// same kind of reason: many maps author no water, and
    /// [`crate::map_content::water::is_drawn`] refuses the ones whose record draws
    /// nothing. Neither is a failure.
    #[must_use]
    pub fn water(&self, file_id: u32) -> Option<crate::map_content::water::MapWater> {
        crate::map_content::water::load_map_water(&self.source(file_id), file_id)
    }

    /// Loads one map's terrain light — the five scalars its `Environment`
    /// chunk authors for the sun and the ambient.
    ///
    /// [`MapLoader::sky`]'s sibling and **not part of it**: an interior has a
    /// light record and no sky record, so a caller taking the light off
    /// [`crate::map_content::sky::MapSky`] would leave every interior unlit. `None`
    /// means the environment would not decode, not that the map has no sun.
    #[must_use]
    pub fn terrain_light(&self, file_id: u32) -> Option<crate::map_content::sky::MapTerrainLight> {
        crate::map_content::sky::load_map_terrain_light(&self.source(file_id), file_id)
    }

    /// [`MapLoader::terrain_light`] as the environment volumes blend it at
    /// world `at` (x, y) (`crate::map_content::sky::zone_light_at`); `None` is the
    /// defaults'.
    #[must_use]
    pub fn terrain_light_at(
        &self,
        file_id: u32,
        at: Option<[f32; 2]>,
    ) -> Option<crate::map_content::sky::MapTerrainLight> {
        crate::map_content::sky::load_map_terrain_light_at(&self.source(file_id), file_id, at)
    }

    /// The map's light volumes, blended per frame
    /// ([`crate::map_content::sky::LightZones`]); `None` when its environment will not
    /// decode.
    #[must_use]
    pub fn light_zones(&self, file_id: u32) -> Option<crate::map_content::sky::LightZones> {
        crate::map_content::sky::load_map_light_zones(&self.source(file_id), file_id)
    }

    /// Loads one map's post block — the bloom its `Environment` chunk's
    /// defaults select, and the full-frame grey for it.
    ///
    /// [`MapLoader::terrain_light`]'s sibling, for its reason: an interior has
    /// an effect record and no sky. `None` means the environment would not
    /// decode.
    #[must_use]
    pub fn post(&self, file_id: u32) -> Option<crate::map_content::sky::MapPost> {
        crate::map_content::sky::load_map_post(&self.source(file_id), file_id)
    }

    /// Loads one map's placed `LITE` point lights, file order.
    #[must_use]
    pub fn point_lights(&self, file_id: u32) -> Vec<crate::map_content::lights::MapPointLight> {
        crate::map_content::lights::load_map_point_lights(&self.source(file_id), file_id)
    }

    /// Loads one map's authored start points (`crate::map_content::starts`), or
    /// `None` when its `Mission` chunk will not decode.
    #[must_use]
    pub fn mission(&self, file_id: u32) -> Option<eden_assets::map::Mission> {
        crate::map_content::starts::load_map_mission(&self.source(file_id), file_id)
    }

    /// Loads one map's navmesh out of the open chain (`crate::map_content::path`).
    ///
    /// # Errors
    ///
    /// [`crate::map_content::path::MapPathError`]: the caller falls back to the
    /// straight line.
    pub fn path_map(
        &self,
        file_id: u32,
    ) -> Result<eden_pathing::PathMap, crate::map_content::path::MapPathError> {
        crate::map_content::path::load_path_map(&self.source(file_id), file_id)
    }

    /// Map `file_id`'s navmesh and game rect, for the quest path's
    /// planner (a map not loaded this session).
    ///
    /// # Errors
    ///
    /// [`crate::map_content::path::MapPathError`].
    pub fn path_map_and_rect(
        &self,
        file_id: u32,
    ) -> Result<(eden_pathing::PathMap, Option<[f32; 4]>), crate::map_content::path::MapPathError>
    {
        crate::map_content::path::load_path_map_and_rect(&self.source(file_id), file_id)
    }

    /// Starts the all-maps prop index over `maps` on this loader's chain
    /// ([`crate::props::index::PropIndexBuild::start`]): background workers,
    /// a handle polled per frame.
    #[must_use]
    pub fn prop_index(&self, maps: Vec<u32>) -> crate::props::index::PropIndexBuild {
        let source = std::sync::Arc::clone(self.provisioning.source());
        crate::props::index::PropIndexBuild::start(source, maps)
    }

    /// Map `file_id`'s physical data ([`crate::props::physics::MapPhysics::load`]):
    /// reads every prop model, so call it from a worker.
    ///
    /// # Errors
    ///
    /// The map's props will not read.
    pub fn map_physics(
        &self,
        file_id: u32,
    ) -> Result<crate::props::physics::MapPhysics, &'static str> {
        crate::props::physics::MapPhysics::load(self.provisioning.source().as_ref(), file_id)
    }

    /// The map's section-4 prop tags, `(tag, prop index)` in file order: the
    /// quest path's blocked planes (`eden_pathing::blocked`). Empty when the
    /// props will not load.
    #[must_use]
    pub fn prop_tags(&self, file_id: u32) -> Vec<(u16, usize)> {
        props_load::props_table_and_lightmaps(&self.source(file_id), file_id)
            .map_or_default(|(.., tags)| tags)
    }
}
