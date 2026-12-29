//! The asset chain agent models load from ([`AgentLoader`]).

use super::{
    AgentKind, AgentModel, AgentWarmup, LoadCacheStats, LoadPhases, ModelKey, Path, PoisonError,
    SharedDecodes, effects, load_cache, model, sequences,
};

/// Why an agent model will not load.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AgentModelError {
    /// The asset chain would not open.
    #[error("the asset chain would not open")]
    Source {
        /// The store's account.
        #[source]
        error: eden_store::StoreError,
    },
    /// An NPC's model file decoded nothing.
    #[error("model file {file_id}: {reason}")]
    Model {
        /// The `.dat` file id.
        file_id: u32,
        /// Why, as `load_model_parts` puts it.
        reason: &'static str,
    },
    /// A player's composite would not resolve.
    #[error("{0}")]
    Composite(&'static str),
    /// Every part was refused.
    #[error("no part of the model decoded")]
    Empty,
}

/// The read-only asset chain agent models are loaded from.
///
/// **Eden's own container first** (`%LOCALAPPDATA%\Eden\eden.container`),
/// through `eden_store::bootstrap_container_then_legacy`:
/// read-only, baseId to fileId converted, no socket, no
/// runtime. **Never `bootstrap_read_only*`**: it falls through to the live file
/// service on a miss and skips the conversion.
#[derive(Debug)]
pub struct AgentLoader {
    provisioning: eden_store::ReadOnlyProvisioning,
    /// The animation tables (the client's unless set); empty: no state
    /// resolves.
    tables: sequences::AnimationTables,
    /// The decoded files the models share ([`load_cache`]). A `Mutex` for
    /// [`AgentLoader::load`]'s `&self`: the window's model worker and the
    /// frame thread (effect models) both load, one at a time.
    cache: SharedDecodes,
}

impl AgentLoader {
    fn over(provisioning: eden_store::ReadOnlyProvisioning) -> Self {
        Self {
            provisioning,
            tables: sequences::AnimationTables::client(),
            cache: SharedDecodes::default(),
        }
    }

    fn cache(&self) -> std::sync::MutexGuard<'_, load_cache::LoadCache> {
        self.cache.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Opens the container at `root` (`None`: the platform default), with
    /// `game_dat` as the fallback for what it cannot serve (`None`: none, and
    /// the container is required).
    ///
    /// # Errors
    ///
    /// [`AgentModelError::Source`] with the store's own account.
    pub fn open_container_then_legacy(
        root: Option<&Path>,
        game_dat: Option<&Path>,
    ) -> Result<Self, AgentModelError> {
        let provisioning = eden_store::bootstrap_container_then_legacy(root, game_dat)
            .map_err(|error| AgentModelError::Source { error })?;
        Ok(Self::over(provisioning))
    }

    /// Opens `path`, an archive, alone: the retail-archive measurements.
    ///
    /// # Errors
    ///
    /// [`AgentModelError::Source`] if it will not open.
    pub fn open_legacy_archive(path: &Path) -> Result<Self, AgentModelError> {
        let provisioning = eden_store::bootstrap_legacy_archive(path)
            .map_err(|error| AgentModelError::Source { error })?;
        Ok(Self::over(provisioning))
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

    /// The head source's name (`composite`, `gw-dat`, ...), for a log line.
    #[must_use]
    pub fn source_name(&self) -> &'static str {
        self.provisioning.source_name()
    }

    /// Loads one model.
    ///
    /// # Errors
    ///
    /// As [`AgentModel::load`].
    pub fn load(&self, kind: &AgentKind) -> Result<AgentModel, AgentModelError> {
        self.load_key(&ModelKey::from(kind.clone()))
    }

    /// Loads one model, a player with its cape ([`ModelKey`]).
    ///
    /// # Errors
    ///
    /// As [`AgentModel::load`].
    pub fn load_key(&self, key: &ModelKey) -> Result<AgentModel, AgentModelError> {
        let began = std::time::Instant::now();
        let mut cache = self.cache();
        cache.follow_mods(crate::texmod_hook::generation());
        let mut model = AgentModel::load_with(
            self.provisioning.source().as_ref(),
            &key.kind,
            key.cape.as_ref(),
            &mut cache,
        )?;
        drop(cache);
        let mut animations = std::time::Duration::ZERO;
        LoadPhases::time(&mut animations, || model.resolve_animations(&self.tables));
        model.finish_phases(animations, began.elapsed());
        Ok(model)
    }

    /// Keeps its decoded files in `decodes` from now on, and finds there what
    /// the loaders before it kept: a session's next map decodes its party's
    /// files no second time. Before [`AgentLoader::subscribe`], whose feed
    /// goes to the cache held then.
    pub fn share_decodes(&mut self, decodes: &SharedDecodes) {
        self.cache = decodes.clone();
    }

    /// Takes `warmup`'s finished skeletons from now on, those already
    /// finished first (`warmup`): each load drains them into the cache before
    /// it looks, and never waits for one still in flight.
    pub fn subscribe(&self, warmup: &AgentWarmup) {
        if let Some(feed) = warmup.subscribe() {
            self.cache().set_warm_feed(feed);
        }
    }

    /// The shared caches' sizes and use ([`load_cache`]).
    #[must_use]
    pub fn cache_stats(&self) -> LoadCacheStats {
        self.cache().stats()
    }

    /// The model-effect table (hover, damage flash).
    ///
    /// # Errors
    ///
    /// As [`effects::ModelEffects::load`].
    pub fn load_effects(&self) -> Result<effects::ModelEffects, effects::ModelEffectsError> {
        effects::ModelEffects::load(self.provisioning.source().as_ref())
    }

    /// A binary model effect's replacement technique ([`effects::load_passes`]).
    #[must_use]
    pub fn load_effect_passes(
        &self,
        amat: u32,
    ) -> Option<std::sync::Arc<[crate::dx9s_material::Dx9sPass]>> {
        effects::load_passes(self.provisioning.source().as_ref(), amat)
    }

    /// Map `map_file_id`'s environment cube, the one a player's
    /// blit slot 4 takes ([`crate::map_content::shiny::environment_cube`]); `None`
    /// when the map has none.
    #[must_use]
    pub fn map_environment_cube(&self, map_file_id: u32) -> Option<model::CubeTexture> {
        crate::map_content::shiny::environment_cube(
            self.provisioning.source().as_ref(),
            map_file_id,
        )
    }

    /// Decodes one ATEX `.dat` file as RGBA8 level 0 (an agent-view overlay's
    /// image: the selection ring's 9089 and 9091). `None` when the id does
    /// not resolve to a decodable texture (logged by the decoder).
    #[must_use]
    pub fn load_texture(&self, file_id: u32) -> Option<crate::scene::geometry::SceneTexture> {
        let (mut textures, _) = crate::scene::geometry::decode_base_textures(
            self.provisioning.source().as_ref(),
            vec![file_id],
        );
        textures.pop()
    }
}
