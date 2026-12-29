//! A figure's files decoded and loaded.

use eden_client::{CharacterCard, CharacterGeometry, PregameLoader};
use eden_render::{RenderError, Scene};

/// Decodes the pregame default character out of Eden's container and
/// `EDEN_GAME_DAT` (either alone), or `None` (with the reason logged) when there
/// is neither or it will not decode.
pub fn decode_character() -> Option<CharacterGeometry> {
    let game_dat = eden_base::profile::game_dat();
    let loader = match PregameLoader::open_container_then_legacy(None, game_dat.as_deref()) {
        Ok(loader) => loader,
        Err(error) => {
            tracing::warn!(%error, "ui viewport: no container and no EDEN_GAME_DAT, or one will not open; the doll is the placeholder");
            return None;
        }
    };
    match loader.character(None) {
        Ok(geometry) if !geometry.is_empty() => Some(geometry),
        Ok(_) => {
            tracing::warn!(
                "ui viewport: the character decoded to no parts; the doll is the placeholder"
            );
            None
        }
        Err(error) => {
            tracing::warn!(%error, "ui viewport: the character did not decode; the doll is the placeholder");
            None
        }
    }
}

/// Decodes an in-world player for the Inventory doll out of `loader` (the
/// doll worker's one open archive, `doll_worker`): its appearance word and
/// the pieces it wears; `None` (logged) for a kind that is no player, or when
/// it will not decode.
pub fn decode_player(
    loader: &PregameLoader,
    kind: &eden_client::agent_model::AgentKind,
) -> Option<CharacterGeometry> {
    // Each refusal also goes to the local `demo.log` (tracing does not).
    let eden_client::agent_model::AgentKind::Player { appearance, worn } = kind else {
        eden_base::report::ui_demo_report(&format_args!(
            "inventory doll: the controlled agent is no player"
        ));
        return None;
    };
    match loader.character_worn(*appearance, worn) {
        Ok(geometry) if !geometry.is_empty() => Some(geometry),
        Ok(_) => {
            eden_base::report::ui_demo_report(&format_args!(
                "inventory doll: appearance {appearance:#x} decoded to no parts"
            ));
            None
        }
        Err(error) => {
            eden_base::report::ui_demo_report(&format_args!(
                "inventory doll: appearance {appearance:#x} did not decode: {error}"
            ));
            None
        }
    }
}

/// Decodes any doll subject out of `loader`: a player as [`decode_player`],
/// an NPC or a composite NPC (a hero) through `PregameLoader::npc_character`,
/// posed at rest. `None` (in `demo.log`) when nothing decodes.
pub fn decode_subject(
    loader: &PregameLoader,
    kind: &eden_client::agent_model::AgentKind,
) -> Option<CharacterGeometry> {
    use eden_client::agent_model::AgentKind;
    let (skeleton, parts): (u32, &[u32]) = match kind {
        AgentKind::Player { .. } => return decode_player(loader, kind),
        // Never an Inventory doll's subject.
        AgentKind::GroundItem(_) => return None,
        AgentKind::Npc { model_file_id } => (*model_file_id, &[]),
        AgentKind::CompositeNpc {
            skeleton_file_id,
            parts,
        } => (*skeleton_file_id, parts),
    };
    let geometry = loader.npc_character(skeleton, parts);
    if geometry.is_empty() {
        eden_base::report::ui_demo_report(&format_args!(
            "npc doll: model {skeleton} ({} parts) decoded to no parts",
            parts.len()
        ));
        return None;
    }
    Some(geometry)
}

/// Loads `character` (or the placeholder prism) into `scene` as
/// `Subject::Character`; `what` names the host in the log line.
pub fn load_character(
    scene: &mut Scene,
    character: Option<&CharacterGeometry>,
    what: &'static str,
) -> Result<(), RenderError> {
    let Some(geometry) = character else {
        scene.load_placeholder()?;
        tracing::info!(what, "ui viewport: the placeholder, not a character");
        return Ok(());
    };
    let (atlases, uploaded) = crate::pregame_scene::upload_character_textures(scene, geometry)?;
    let (textured, posed) =
        crate::pregame_scene::load_character_parts(scene, geometry, &atlases, &uploaded)?;
    tracing::info!(
        what,
        parts = geometry.len(),
        textured,
        posed,
        "ui viewport: a decoded character"
    );
    Ok(())
}

/// Decodes roster card `card` (its appearance word and worn items), or
/// `None` with the reason logged by index (never by name).
pub fn decode_card(
    loader: &PregameLoader,
    index: usize,
    card: Option<&CharacterCard>,
) -> Option<CharacterGeometry> {
    match loader.character(card) {
        Ok(geometry) if !geometry.is_empty() => Some(geometry),
        Ok(geometry) => {
            tracing::warn!(
                card = index,
                skipped = geometry.skipped(),
                "ui viewport: the card decoded no parts"
            );
            None
        }
        Err(error) => {
            // The whole chain names which resolver condition fired; the
            // appearance word is no name or GUID.
            eden_base::report(&format_args!(
                "ui viewport: card {index} did not decode (appearance {:#010x}): {}",
                card.map_or(0, |c| c.appearance_word),
                eden_mapdraw::map_frame::error_chain(&error)
            ));
            None
        }
    }
}
