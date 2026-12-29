use std::num::NonZeroU16;

use eden_assets::model::MeshDesc;

use vulkano::format::Format;

use super::{
    AtlasId, Blend, BlendFactor, IDENTITY_MAT4, PipelineKey, Transform,
    pipeline::vertex_input_state, pipeline_key, validate_mesh,
};
use crate::error::RenderError;

/// A quarter turn about the game's up, a uniform scale of 2, and a translation —
/// the exact shape a prop instance carries.
///
/// `basis` is supplied as **columns**, which is what
/// [`Transform::from_basis_scale_translation`] documents and what
/// `eden-client`'s `bake_instance` applies to a `PropInstance`.
fn quarter_turn() -> Transform {
    Transform::from_basis_scale_translation(
        [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        2.0,
        [10.0, 20.0, 30.0],
    )
}

/// **A TRANSFORM APPLIED TO A KNOWN VERTEX LANDS WHERE IT SHOULD, AND THE
/// COLUMN-MAJOR ARRAY THE SHADER RECEIVES AGREES WITH IT.**
///
/// Two claims, deliberately in one test, because separating them is what
/// lets a transposition pass: `apply` could be right and
/// `to_col_major_array` transposed, and each would have its own green test.
/// The second half re-multiplies the array the way GLSL's `mat4 * vec4`
/// does — column `c` contributes `array[c*4 + r]` to row `r` — and requires
/// the same answer.
///
/// The fixture is chosen against the property under test rather than for
/// convenience: a rotation that is **not** symmetric (a quarter turn maps
/// `+x → +y` and `+y → −x`, so its transpose is a different matrix), a
/// scale that is not 1, and a translation with three distinct components.
/// An identity or a 180° turn would pass under a transpose.
///
/// Fails on a transposed `from_basis_scale_translation` — `(1, 0, 0)` comes
/// back at `(10, 18, 30)` instead of `(10, 22, 30)`. A transposed
/// `to_col_major_array` — the two halves disagree. The translation written into
/// the wrong column — the point lands at the origin plus a rotation. A scale
/// applied to the translation as well as to the basis — every component
/// doubles.
#[test]
fn a_transform_applied_to_a_known_vertex_lands_where_the_shader_will_put_it() {
    let transform = quarter_turn();

    // +x, rotated a quarter turn to +y, scaled by 2, then translated.
    assert_eq!(transform.apply([1.0, 0.0, 0.0]), [10.0, 22.0, 30.0]);
    // +y, rotated to -x.
    assert_eq!(transform.apply([0.0, 1.0, 0.0]), [8.0, 20.0, 30.0]);
    // The origin is the translation, which is what says the translation is
    // not being scaled or rotated with the basis.
    assert_eq!(transform.apply([0.0, 0.0, 0.0]), [10.0, 20.0, 30.0]);
    // A direction takes the basis alone: no translation.
    assert_eq!(transform.apply_direction([1.0, 0.0, 0.0]), [0.0, 2.0, 0.0]);

    let array = transform.to_col_major_array();
    for point in [
        [1.0_f32, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, 0.0],
        [-3.0, 7.0, 11.0],
    ] {
        // `mat4 * vec4(point, 1.0)` as GLSL evaluates it, from the same
        // column-major bytes the push constant carries.
        let mut through_array = [0.0_f32; 3];
        for (row, slot) in through_array.iter_mut().enumerate() {
            let mut total = 0.0_f32;
            for (column, coordinate) in point.iter().chain([1.0].iter()).enumerate() {
                let at = column.saturating_mul(4).saturating_add(row);
                total += array.get(at).copied().unwrap_or_default() * coordinate;
            }
            *slot = total;
        }
        assert_eq!(
            through_array,
            transform.apply(point),
            "the array the shader receives disagrees with `apply` at {point:?}"
        );
    }
}

/// **`Transform::IDENTITY` IS THE IDENTITY, AND ITS ARRAY IS THE IDENTITY
/// MATRIX.**
///
/// Small, and it is the control that makes every `Transform::IDENTITY`
/// written at a call site mean what its author thought. The bottom row is
/// asserted separately because it is the one row `Transform` does not
/// store: `to_col_major_array` synthesises it, and a synthesised `0.0`
/// where a `1.0` belongs collapses every vertex to the origin — which is
/// the exact symptom a forgotten transform produces, arriving from the
/// other direction.
///
/// Fails on a `rows` literal with a misplaced `1.0`; a `to_col_major_array`
/// that leaves `[15]` at zero.
#[test]
fn the_identity_transform_moves_nothing_and_writes_a_full_identity_matrix() {
    for point in [[0.0_f32; 3], [1.0, 2.0, 3.0], [-7.5, 0.25, 1e6]] {
        assert_eq!(Transform::IDENTITY.apply(point), point);
        assert_eq!(Transform::IDENTITY.apply_direction(point), point);
    }
    assert_eq!(Transform::IDENTITY.to_col_major_array(), IDENTITY_MAT4);
    assert_eq!(
        Transform::IDENTITY.to_col_major_array().last(),
        Some(&1.0),
        "the synthesised bottom row must end in 1.0"
    );
}
/// **Texcoord sets 1-3 are keyed AND bound together**: stage programs sample
/// them, so key and vertex input widen together, or two geosets
/// differing only in a set's offset share one pipeline and read the wrong
/// bytes -- the defect class an image cannot show.
///
/// Fails on: Dropping a set from `PipelineKey` (first assertion); binding it at
/// the wrong location or offset, or not aliasing an absent set to the position
/// (the rest).
#[test]
fn the_mesh_pass_keys_and_binds_texcoord_sets_1_to_3_together() {
    let plain = character(3, 3);
    let mut layered = character(3, 3);
    layered.stride = NonZeroU16::new(60).expect("60");
    let mut wider = plain;
    wider.stride = layered.stride;
    layered.texcoord1_offset = NonZeroU16::new(36);
    layered.texcoord2_offset = NonZeroU16::new(44);
    layered.texcoord3_offset = NonZeroU16::new(52);
    assert_ne!(
        pipeline_key(wider),
        pipeline_key(layered),
        "sets 1-3 must reach the key: they reach the vertex input"
    );
    let state = vertex_input_state(pipeline_key(layered));
    assert_eq!(
        state.attributes.len(),
        11,
        "position, normal, uv0, group, uv1-3, tangent, bitangent, uv4-5"
    );
    for (location, offset) in [(4, 36), (5, 44), (6, 52)] {
        assert_eq!(
            state.attributes[&location].offset, offset,
            "location {location}"
        );
    }
    let bare = vertex_input_state(pipeline_key(plain));
    for location in 4..=6 {
        assert_eq!(
            bare.attributes[&location].offset, 0,
            "an absent set aliases the position"
        );
    }
    assert_eq!(bare.attributes[&2].offset, state.attributes[&2].offset);
}

/// **The authored tangent frame is keyed, bound at locations 7-8 as three
/// floats, aliased to the position when absent, and checked against the
/// stride** (the DX9S translator's tangent-space keys, `dx9s.vert`). Dat
/// `0x3017`'s layout: Tangent@28, Bitangent@40, stride 64.
///
/// Fails on the frame left out of the key (two layouts sharing a pipeline whose
/// vertex input differs), tangent and bitangent swapped, an absent frame bound
/// at offset 0's neighbour, a frame past the stride accepted.
#[test]
fn the_tangent_frame_is_keyed_bound_and_checked() {
    let mut framed = character(3, 3);
    framed.stride = NonZeroU16::new(64).expect("64");
    let mut wider = framed;
    framed.tangent_offset = NonZeroU16::new(28);
    framed.bitangent_offset = NonZeroU16::new(40);
    assert_ne!(pipeline_key(wider), pipeline_key(framed));
    let state = vertex_input_state(pipeline_key(framed));
    for (location, offset) in [(7, 28), (8, 40)] {
        assert_eq!(state.attributes[&location].offset, offset);
        assert_eq!(state.attributes[&location].format, Format::R32G32B32_SFLOAT);
    }
    let bare = vertex_input_state(pipeline_key(character(3, 3)));
    for location in [7, 8] {
        assert_eq!(bare.attributes[&location].offset, 0, "aliases the position");
    }
    wider.bitangent_offset = NonZeroU16::new(56);
    assert!(matches!(
        validate_mesh(wider, &bytes(128), &bytes(6)),
        Err(RenderError::AttributePastStride {
            offset: 56,
            stride: 64
        })
    ));
}

/// **The group index is bound AND keyed, and neither half is safe without
/// the other** — the same pairing the texcoord test above locks, applied
/// to the group index.
///
/// Bind it without keying it and two geosets differing only in their group
/// offset share one pipeline: the second reads the first one's offset,
/// which is a draw that is still placed, still shaded, and selecting every
/// vertex's bone matrix from the wrong four bytes. Key it without binding
/// it and the cache grows a dimension that changes nothing.
///
/// Fails on: Dropping `group_offset` from `PipelineKey` — the first assertion.
/// Dropping attribute 3 from `vertex_input_state`, or binding it at anything
/// but `group_offset` — the second and third. Binding it as a float format —
/// the fourth; a group index is an integer and `R32G32B32_SFLOAT` here would
/// hand the shader a denormal reinterpretation of a small integer.
#[test]
fn the_group_index_is_bound_and_keyed_together() {
    let a = character(3, 3);
    let mut b = character(3, 3);
    b.group_offset = NonZeroU16::new(20);

    assert_ne!(
        pipeline_key(a),
        pipeline_key(b),
        "two geosets whose group index sits at different offsets must not \
         share a pipeline"
    );

    let state = vertex_input_state(pipeline_key(a));
    assert!(
        state.attributes.contains_key(&3),
        "the group index is bound"
    );
    assert_eq!(state.attributes[&3].offset, 12, "at `group_offset`");
    assert_eq!(
        state.attributes[&3].format,
        Format::R32_UINT,
        "one unsigned integer, not a float: `gr_fvf`'s GROUP field is a \
         u32 index into the transform palette"
    );
}

/// **A geoset with no group attribute aliases the position, and that is
/// sound rather than merely in-bounds** — which is worth a test because
/// the in-bounds half is obvious and the soundness half is not.
///
/// The client requires the group FVF bit whenever there is more than one group,
/// so a geoset with no group attribute has **exactly one group**. Whatever
/// the aliased position bytes read as, the palette has one entry and the
/// clamp against the uploaded count sends every vertex to group 0. So no
/// second shader variant and no second pipeline path is needed — which is
/// the same `map_or` argument attributes 1 and 2 already make, resting on
/// a client invariant rather than on luck.
///
/// Fails on: Emitting three attributes when the group is absent — Vulkan then
/// rejects any shader declaring location 3. Binding attribute 3 somewhere other
/// than the position when the group is absent — it would read past the stride
/// on a 12-byte layout.
#[test]
fn a_geoset_with_no_group_attribute_aliases_the_position() {
    let mut desc = character(3, 3);
    desc.group_offset = None;

    let state = vertex_input_state(pipeline_key(desc));
    // 7 with texcoord sets 1-3 (at 4-6), 9 with the tangent
    // frame (7-8, `dx9s.vert`), 11 with the authored vertex programs' sets
    // 4-5 (9-10, `dx9s::vs`).
    assert_eq!(state.attributes.len(), 11, "location 3 must still exist");
    assert_eq!(
        state.attributes[&3].offset,
        u32::from(desc.position_offset),
        "an absent group aliases the position, as the normal and texcoord \
         already do"
    );
}

/// **An attribute past the stride is refused, at its own width**: the group's
/// four bytes, the position's and normal's twelve, a texcoord's eight. Sets 4
/// and 5 are bound too (attributes 9-10), so they are checked like the others.
///
/// Fails on a `validate_mesh` that omits an attribute from its width loop or
/// checks the group at `VEC3_BYTES` (which would refuse a legal layout whose
/// group ends exactly at the stride); without the check the GPU reads past a
/// vertex and needs `vertexAttributeAccessBeyondStride`, which the capability
/// floor does not grant.
#[test]
fn an_attribute_past_the_stride_is_refused() {
    type Set = fn(&mut MeshDesc, u16);
    let cases: [(&str, Set, u16, bool); 7] = [
        (
            "group",
            |d, at| d.group_offset = NonZeroU16::new(at),
            34,
            false,
        ),
        // 32 + 4 == 36 ends exactly at the stride and is legal.
        (
            "group",
            |d, at| d.group_offset = NonZeroU16::new(at),
            32,
            true,
        ),
        ("position", |d, at| d.position_offset = at, 30, false),
        (
            "normal",
            |d, at| d.normal_offset = NonZeroU16::new(at),
            28,
            false,
        ),
        (
            "texcoord 0",
            |d, at| d.texcoord0_offset = NonZeroU16::new(at),
            30,
            false,
        ),
        (
            "texcoord 4",
            |d, at| d.texcoord4_offset = NonZeroU16::new(at),
            32,
            false,
        ),
        (
            "texcoord 5",
            |d, at| d.texcoord5_offset = NonZeroU16::new(at),
            32,
            false,
        ),
    ];
    for (name, set, at, accepted) in cases {
        let mut desc = character(3, 3);
        set(&mut desc, at);
        let got = validate_mesh(desc, &bytes(3 * 36), &indices(&[0, 1, 2]));
        if accepted {
            assert!(got.is_ok(), "{name} at {at}");
        } else {
            assert!(
                matches!(
                    got,
                    Err(RenderError::AttributePastStride { offset, stride: 36 })
                        if offset == at
                ),
                "{name} at {at}"
            );
        }
    }
}

/// **A handle only resolves inside the pass that minted it.**
///
/// The negative control is the whole test: two passes are built here as
/// plain tags, both hand out index `0`, and index `0` is a perfectly good
/// atlas in each. Without the tag the second `assert` below is
/// unfalsifiable — `atlas_views.get(0)` succeeds for either pass — and the
/// picture that came back would be a fully drawn, correctly shaded
/// character wearing another pass's texels.
///
/// Fails on an `AtlasId` whose tag is dropped or defaulted, a pass tag minted
/// from a per-pass counter that restarts, or an `index_in` that compares the
/// index instead of the tag.
#[test]
fn an_atlas_handle_is_refused_by_the_pass_that_did_not_mint_it() {
    let mine = AtlasId {
        pass: 7,
        index: 0,
        generation: 0,
    };

    assert_eq!(
        mine.index_in(7),
        Some(0),
        "its own pass must resolve it, or nothing is ever textured"
    );
    assert_eq!(
        mine.index_in(8),
        None,
        "another pass holds its own atlas at index 0; resolving there is \
         the wrong-texels defect one level up from the slot mapping"
    );
}

/// The real character layout: `gr_fvf 0x0107`, stride 36, position at 0,
/// **group at 12**, normal at 16, texcoord set 0 at 28.
fn character(vertex_count: u32, index_count: u32) -> MeshDesc {
    MeshDesc {
        group_offset: NonZeroU16::new(12),
        normal_offset: NonZeroU16::new(16),
        texcoord0_offset: NonZeroU16::new(28),
        ..MeshDesc::bare(
            vertex_count,
            NonZeroU16::new(36).expect("36 is not zero"),
            index_count,
        )
    }
}

fn bytes(count: usize) -> Vec<u8> {
    vec![0u8; count]
}

fn indices(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// Fails on: Removing the bounds check, which re-introduces the `draw_indexed`
/// unsoundness: the GPU dereferences an index with no check of its own, so an
/// out-of-range index is undefined behaviour rather than a wrong picture.
#[test]
fn an_out_of_range_index_is_refused() {
    let desc = character(3, 3);
    let error = validate_mesh(desc, &bytes(3 * 36), &indices(&[0, 1, 3]));
    assert!(matches!(
        error,
        Err(RenderError::MeshIndexOutOfRange {
            index: 3,
            vertex_count: 3
        })
    ));
    // And the in-range case is accepted, so the check is not refusing
    // everything.
    assert_eq!(
        validate_mesh(desc, &bytes(3 * 36), &indices(&[0, 1, 2])).expect("valid"),
        vec![0, 1, 2]
    );
}

/// Fails on: Handing a descriptor with nothing to draw straight to vulkano,
/// which **panics** on a zero-length buffer rather than returning an error —
/// `new_unsized`'s own documented behaviour. Reachable from the format through
/// an empty `lod_range`, which is why it is refused rather than assumed away.
#[test]
fn a_mesh_with_nothing_to_draw_is_refused_rather_than_panicking() {
    let empty_indices = character(3, 0);
    assert!(matches!(
        validate_mesh(empty_indices, &bytes(3 * 36), &[]),
        Err(RenderError::EmptyMesh { what: "indices" })
    ));
    let empty_vertices = character(0, 3);
    assert!(matches!(
        validate_mesh(empty_vertices, &[], &indices(&[0, 1, 2])),
        Err(RenderError::EmptyMesh { what: "vertices" })
    ));
}

/// Fails on: Adapting an unsupported index width instead of refusing it — the
/// pass binds `u16` and inventing a `u32` path for a value the format cannot
/// produce is speculative.
#[test]
fn an_index_width_other_than_two_is_refused() {
    let mut desc = character(3, 3);
    desc.index_width = 4;
    assert!(matches!(
        validate_mesh(desc, &bytes(3 * 36), &indices(&[0, 1, 2])),
        Err(RenderError::UnsupportedIndexWidth { width: 4 })
    ));
}

/// Fails on: Trusting `vertex_count` against a shorter block — the other half
/// of the `draw_indexed` soundness argument, and the one a bounds-checked index
/// alone does not give.
#[test]
fn a_vertex_block_shorter_than_the_descriptor_claims_is_refused() {
    let desc = character(3, 3);
    assert!(matches!(
        validate_mesh(desc, &bytes(3 * 36 - 1), &indices(&[0, 1, 2])),
        Err(RenderError::MeshBufferTooSmall {
            what: "vertices",
            ..
        })
    ));
    assert!(matches!(
        validate_mesh(desc, &bytes(3 * 36), &indices(&[0, 1])),
        Err(RenderError::MeshBufferTooSmall {
            what: "indices",
            ..
        })
    ));
}

/// The aliasing rule, asserted on the state itself rather than on a picture:
/// no normal and no texcoord each read the position.
///
/// Fails on a vertex input that leaves attribute 1 or 2 absent (invalid, the
/// shader declares both locations), or binds it at another offset, which would
/// read the position as a normal *silently* rather than by the documented alias.
#[test]
fn the_vertex_input_aliases_the_position_when_there_is_no_normal_or_texcoord() {
    let with = vertex_input_state(pipeline_key(character(3, 3)));
    let mut no_normal = character(3, 3);
    no_normal.normal_offset = None;
    let without = vertex_input_state(pipeline_key(no_normal));

    assert_eq!(with.attributes[&0].offset, 0);
    assert_eq!(with.attributes[&1].offset, 16);
    assert_eq!(with.attributes[&2].offset, 28, "the real texcoord is at 28");
    assert_eq!(without.attributes[&0].offset, 0);
    assert_eq!(
        without.attributes[&1].offset, 0,
        "attribute 1 must alias the position when the geoset has no normal"
    );
    assert_eq!(without.bindings[&0].stride, 36);

    let mut no_texcoord = character(3, 3);
    no_texcoord.texcoord0_offset = None;
    let state = vertex_input_state(pipeline_key(no_texcoord));
    assert_eq!(
        state.attributes[&2].offset, 0,
        "attribute 2 must alias the position, which is at 0"
    );
    assert_eq!(state.attributes[&2].format, Format::R32G32_SFLOAT);
}

#[test]
fn the_pipeline_key_separates_layouts_that_share_a_stride() {
    let mut a = character(3, 3);
    let mut b = character(3, 3);
    b.normal_offset = None;
    assert_ne!(pipeline_key(a), pipeline_key(b));
    a.position_offset = 4;
    assert_ne!(
        pipeline_key(a),
        pipeline_key(character(3, 3)),
        "the position offset is part of the key"
    );
    assert_eq!(
        pipeline_key(character(9, 9)),
        PipelineKey {
            stride: 36,
            position_offset: 0,
            group_offset: 12,
            normal_offset: 16,
            texcoord0_offset: 28,
            texcoord_sets: [0; 5],
            tangent_frame: [0; 2],
            blend: None,
            depth: super::DepthRule::OPAQUE,
            cull: crate::FaceCull::None,
            leaf: false,
            air: true,
        },
        "the vertex and index counts are NOT part of the key"
    );
}

/// The blend equation must be part of the cache key.
///
/// **Delete `blend` from `PipelineKey` and this test fails**, which is the
/// point: without it two draws with different equations collide in the cache,
/// the second silently gets the first one's pipeline, and `MeshDraw::blend`
/// becomes a field that does nothing. The failure would be invisible to every
/// other assertion here, because the key's layout half would still be right.
///
/// **Could a correct input make this fail?** No. It compares one
/// descriptor against itself at three settings, so it holds for every
/// vertex layout and every mesh; no decode is involved.
#[test]
fn the_blend_equation_is_part_of_the_pipeline_key() {
    let desc = character(9, 9);
    let opaque = pipeline_key(desc).with_blend(None);
    let alpha = pipeline_key(desc).with_blend(Some(Blend {
        src: BlendFactor::SrcAlpha,
        dst: BlendFactor::InvSrcAlpha,
    }));
    let additive = pipeline_key(desc).with_blend(Some(Blend {
        src: BlendFactor::SrcAlpha,
        dst: BlendFactor::One,
    }));

    assert_ne!(
        opaque, alpha,
        "blended and unblended draws must not share a cache entry"
    );
    assert_ne!(
        alpha, additive,
        "two different equations must not share a cache entry: the campfire is SRCALPHA/ONE and the banners are SRCALPHA/INVSRCALPHA, and they differ only in the destination factor"
    );
    // The blend must be the ONLY difference. If `with_blend` touched the
    // layout half, one mesh drawn under two materials would build two
    // pipelines for no reason and the cache would grow without bound.
    assert_eq!(
        alpha,
        PipelineKey {
            blend: alpha.blend,
            ..opaque
        }
    );
    // `pipeline_key` alone yields the unblended case, so a caller that
    // never sets a blend keeps exactly the behaviour it had before the
    // field existed.
    assert_eq!(pipeline_key(desc), opaque);
}

/// A key survives the key log's bytes, every field
/// with it; bytes no key writes read as nothing.
#[test]
fn a_pipeline_key_round_trips_through_the_key_log() {
    use super::{Blend, DepthFunc, DepthRule, PipelineKey};
    let key = PipelineKey {
        stride: 44,
        position_offset: 0,
        group_offset: 12,
        normal_offset: 16,
        texcoord0_offset: 28,
        texcoord_sets: [36, 0, 0, 0, 0],
        tangent_frame: [0, 40],
        blend: Blend::from_d3d(5, 6),
        depth: DepthRule {
            test: true,
            write: false,
            func: DepthFunc::Equal,
        },
        cull: crate::FaceCull::Cw,
        leaf: false,
        air: true,
    };
    let bytes = key.to_log();
    assert_eq!(PipelineKey::from_log(&bytes), Some(key));
    for (write, leaf) in [(true, false), (false, true), (true, true)] {
        let mut other = PipelineKey { leaf, ..key };
        other.depth.write = write;
        assert_ne!(other.to_log(), bytes, "write {write}, leaf {leaf}");
        assert_eq!(PipelineKey::from_log(&other.to_log()), Some(other));
    }
    let plain = PipelineKey { blend: None, ..key };
    assert_eq!(PipelineKey::from_log(&plain.to_log()), Some(plain));
    let before_the_fog = PipelineKey { air: false, ..key };
    assert_ne!(before_the_fog.to_log(), bytes);
    let read = PipelineKey::from_log(&before_the_fog.to_log());
    assert_eq!(read, Some(before_the_fog));
    let mut bad = bytes;
    bad[29] = 9;
    assert_eq!(PipelineKey::from_log(&bad), None);
    assert_eq!(PipelineKey::from_log(&bytes[..10]), None);
}

/// Every program survives its key-log
/// byte (the surface twins and the OIT pair included); others read as none.
#[test]
fn a_program_round_trips_through_its_log_byte() {
    use super::registry::Program;
    use crate::shadow::surface::Surfaces;
    let twins = [Surfaces::Weather, Surfaces::Lights, Surfaces::Both]
        .map(|surfaces| [Program::Bindless, Program::BindlessOit].map(|p| p.with(surfaces)));
    for program in [Program::Bindless, Program::BindlessOit]
        .into_iter()
        .chain(twins.into_iter().flatten())
    {
        assert_eq!(Program::from_log_byte(program.log_byte()), Some(program));
    }
    assert_eq!(Program::from_log_byte(2), None, "the retired front layer");
    assert_eq!(Program::from_log_byte(9), None);
}

/// A released atlas slot is reused by the next upload, and the old handle
/// does not reach it: it resolves to nothing while the new one resolves to
/// the slot and its view. **Fails if** a released slot is reachable through
/// its old handle (the stale handle would draw another texture's texels).
#[test]
fn a_released_and_reused_atlas_slot_is_not_reachable_by_the_old_handle() {
    const TEXEL: [u8; 4] = [255, 255, 255, 255];
    let Some(device) = crate::gpu_tests::device_or_skip("a released atlas slot") else {
        return;
    };
    let target = crate::OffscreenTarget::with_depth(&device, [8, 8]).expect("a target");
    let mut pass = crate::MeshPass::new(&device, target.subpass()).expect("a mesh pass");
    let kept = pass.upload_atlas_now(1, 1, &TEXEL).expect("kept");
    let old = pass.upload_atlas_now(1, 1, &TEXEL).expect("old");
    assert_eq!(pass.atlas_count(), 2);
    assert_eq!(pass.release_atlases([old]), 1);
    assert_eq!(pass.atlas_count(), 1, "the released slot is not counted");
    assert_eq!(pass.atlas_index(old), None, "released: nothing");
    assert_eq!(
        pass.release_atlases([old]),
        0,
        "a second release is skipped"
    );
    let new = pass.upload_atlas_now(1, 1, &TEXEL).expect("new");
    assert_eq!(new.index, old.index, "the free slot is reused");
    assert_ne!(new, old, "under a new generation");
    assert_eq!(
        pass.atlas_index(old),
        None,
        "the old handle still names nothing"
    );
    assert!(pass.atlas_view(old).is_none());
    assert_eq!(pass.atlas_index(new), Some(new.index));
    assert!(pass.atlas_view(new).is_some());
    assert!(
        pass.atlas_index(kept).is_some(),
        "the other atlas is untouched"
    );
    assert_eq!(pass.atlas_count(), 2);
}

/// **A replaced or released atlas's image outlives the frame in flight**:
/// with a frame held and the writes deferred (the window), the old view is
/// still alive after the replacement and after the release, and goes once the
/// gate has waited that frame. **Fails if** either drops the view at once: a
/// settled view has no holder in the frame's descriptor sets, so the GPU
/// would read a destroyed image.
#[test]
fn a_replaced_or_released_atlas_outlives_the_frame_in_flight() {
    const TEXEL: [u8; 4] = [255, 255, 255, 255];
    let Some(device) = crate::gpu_tests::device_or_skip("an atlas replaced in flight") else {
        return;
    };
    let target = crate::OffscreenTarget::with_depth(&device, [8, 8]).expect("a target");
    let mut pass = crate::MeshPass::new(&device, target.subpass()).expect("a mesh pass");
    let gate = device.frame_gate();
    gate.set_deferred(true).expect("deferred");
    let atlas = pass.upload_atlas_now(1, 1, &TEXEL).expect("an atlas");
    for replace in [true, false] {
        let old = std::sync::Arc::downgrade(pass.atlas_view(atlas).expect("held").0);
        gate.hold(Box::new(|| Ok(()))).expect("a frame in flight");
        if replace {
            pass.replace_atlas_now(atlas, 1, 1, &TEXEL)
                .expect("replaced");
        } else {
            assert_eq!(pass.release_atlases([atlas]), 1);
        }
        assert!(gate.holds(), "the frame is still in flight");
        assert!(old.upgrade().is_some(), "replace {replace}: kept for it");
        gate.apply().expect("the frame finished");
        assert!(old.upgrade().is_none(), "replace {replace}: then freed");
    }
}

/// Releasing an atlas still waiting for its upload drops it from the queued
/// list, and one already submitted from the submitted list, so no later
/// frame copies into or settles a freed (or reused) slot. **Fails if** a
/// release leaves its in-flight entries behind.
#[test]
fn a_release_clears_the_atlas_uploads_in_flight() {
    const TEXEL: [u8; 4] = [255, 255, 255, 255];
    let Some(device) = crate::gpu_tests::device_or_skip("in-flight atlas uploads") else {
        return;
    };
    let target = crate::OffscreenTarget::with_depth(&device, [8, 8]).expect("a target");
    let mut pass = crate::MeshPass::new(&device, target.subpass()).expect("a mesh pass");
    let submitted = pass.queue_atlas(1, 1, &TEXEL).expect("queued");
    let _ = pass.submit_queued().expect("submitted");
    assert_eq!(pass.submitted_atlases, [submitted]);
    let queued = pass.queue_atlas(1, 1, &TEXEL).expect("queued");
    let prepared = pass.upload_atlas_now(1, 1, &TEXEL).expect("uploaded");
    pass.prepare_atlas_now(prepared, 1, 1, &TEXEL)
        .expect("prepared");
    assert_eq!(pass.queued_atlas_count(), 1);
    assert_eq!(pass.prepared_atlases.len(), 1);
    assert_eq!(pass.release_atlases([submitted, queued, prepared]), 3);
    assert_eq!(pass.queued_atlas_count(), 0, "the queued copy is dropped");
    assert!(pass.submitted_atlases.is_empty(), "the submitted one too");
    assert!(pass.prepared_atlases.is_empty(), "and the prepared image");
    assert_eq!(pass.atlas_count(), 0);
}
