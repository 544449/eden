//! A part's draw state: onto the renderer, and in words.

/// A part's blend equation as `eden-render`'s, from the plain `D3DBLEND` pair
/// `eden_client` resolved.
pub fn part_blend(
    state: eden_client::map_content::geometry::PartDrawState,
) -> Option<eden_render::Blend> {
    state
        .blend
        .and_then(|(src, dst)| eden_render::Blend::from_d3d(src, dst))
}

/// Applies a part's depth-write rule, its render-queue band, its cull mode
/// and what its half alpha is.
/// A band outside `1..=16` cannot come out of `eden_client` and would draw in
/// the opaque bucket.
pub fn apply_draw_state(
    scene: &mut eden_render::Scene,
    id: eden_render::PartId,
    state: eden_client::map_content::geometry::PartDrawState,
) {
    let _live = scene.set_draw_state(
        id,
        eden_render::DepthRule {
            write: state.depth_write,
            ..eden_render::DepthRule::OPAQUE
        },
        eden_render::DrawBand::new(state.band).unwrap_or(eden_render::DrawBand::OPAQUE),
    );
    let _live = scene.set_cull(
        id,
        match state.cull {
            eden_client::cull_mode::Cull::None => eden_render::FaceCull::None,
            eden_client::cull_mode::Cull::Ccw => eden_render::FaceCull::Ccw,
            eden_client::cull_mode::Cull::Cw => eden_render::FaceCull::Cw,
        },
    );
    let _live = scene.set_soft_alpha(
        id,
        if state.see_through {
            eden_render::SoftAlpha::Whole
        } else {
            eden_render::SoftAlpha::Rim
        },
    );
}

/// A part's draw state in the report's words (`material:` line).
pub fn draw_state_words(state: &eden_client::map_content::geometry::PartDrawState) -> String {
    let blend = state.blend.map_or_else(
        || "none (opaque)".to_owned(),
        |(src, dst)| format!("{}/{} ({src}/{dst})", blend_name(src), blend_name(dst)),
    );
    format!(
        "blend {blend}; depth write {}; band {}",
        if state.depth_write { "on" } else { "off" },
        state.band
    )
}

/// `D3DBLEND` names, 1..=11.
pub fn blend_name(value: u32) -> String {
    let name = match value {
        1 => "ZERO",
        2 => "ONE",
        3 => "SRCCOLOR",
        4 => "INVSRCCOLOR",
        5 => "SRCALPHA",
        6 => "INVSRCALPHA",
        7 => "DESTALPHA",
        8 => "INVDESTALPHA",
        9 => "DESTCOLOR",
        10 => "INVDESTCOLOR",
        11 => "SRCALPHASAT",
        other => return format!("D3DBLEND({other})"),
    };
    name.to_owned()
}
