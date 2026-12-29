//! The `Props` chunk's **section stream**, and the section the renderer needs
//! from it: **section 6, each prop's baked lightmap**.
//!
//! # The stream
//!
//! The client reads the payload as a `u32` signature
//! ([`super::props::PROPS_MAGIC`]), a `u8` version (`0x11` or `0x12`), then a
//! run of sections, each framed by `u8 tag + u32 size + size bytes`, in this
//! order:
//!
//! | tag | section | |
//! |---|---|---|
//! | 0 | the instances | the instance array [`super::props::PropsChunk`] decodes |
//! | 1 | the path points | |
//! | 2 | the map indices | |
//! | 3 | the portal points | |
//! | 4 | the tags | the server's names for props ([`tags`]) |
//! | **6** | **the light maps** | **optional** |
//! | `0xFF` | the terminator | the end |
//!
//! [`super::props::PropsChunk`] reads the same header (`u8` version, section
//! 0's tag and `u32` size) and section 0 itself.
//!
//! # Section 6
//!
//! Section 6 is a `u8` `0`, then a `u16` count, then `count` records of `u16
//! prop` (an index into the instance array, below the instance count) and `u16
//! name` (an index into the SAME path table that names the models). The client
//! takes `table[name]`, or none when `name` is past the table, and loads that
//! file into the model's **blit slot 3**; a prop with no record keeps the
//! model's own texture there, which Eden already samples.
//!
//! # The parser questions
//!
//! 1. **Minimum input**: 5 bytes (signature and version) and a `0xFF`
//!    terminator header, 10 bytes.
//! 2. **Maximum allocation**: one [`PropSection`] per 5 bytes of payload and
//!    one [`PropLightmap`] per 4 bytes of section 6, each bounded against the
//!    bytes actually present before anything is reserved.
//! 3. **Truncation**: every read is a [`Cursor`] read; a short payload is
//!    [`PropSectionError::Cursor`]. A section whose size runs past the payload
//!    is refused, as the client refuses it.
//! 4. **Unknown version**: a version byte other than `0x11`/`0x12` is
//!    [`PropSectionError::UnsupportedVersion`], the client's own test.
//! 5. **Invalid offset**: none; every length is relative to the cursor.
//!    Section 6's `prop` and `name` are carried raw and range-checked by the
//!    caller, who holds the instance array and the table.

use eden_core::{Cursor, CursorError};

use super::props::PROPS_MAGIC;

/// Section 0, the instance array.
pub const SECTION_PROPS: u8 = 0;
/// Section 4, the props' tags.
pub const SECTION_TAGS: u8 = 4;
/// Bytes of one section-4 record: `u16 tag + u16 prop`.
pub const TAG_RECORD_LEN: usize = 4;
/// Section 6, the props' baked lightmaps.
pub const SECTION_LIGHTMAPS: u8 = 6;
/// The terminator's tag.
pub const SECTION_END: u8 = 0xFF;
/// Bytes of one section header: `u8 tag + u32 size`.
pub const SECTION_HEADER_LEN: usize = 5;
/// Bytes of one section-6 record: `u16 prop + u16 name`.
pub const LIGHTMAP_RECORD_LEN: usize = 4;
/// Bytes before section 6's records: the `u8` lead and the `u16` count.
pub const LIGHTMAP_HEADER_LEN: usize = 3;
/// The `u8` section 6 must open with.
pub const LIGHTMAP_LEAD: u8 = 0;
/// The lowest version byte the client accepts.
pub const VERSION_MIN: u8 = 0x11;
/// The highest version byte the client accepts.
pub const VERSION_MAX: u8 = 0x12;

/// One section of the stream: its tag and its payload.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PropSection<'a> {
    /// The section's tag (see the module table).
    pub tag: u8,
    /// Offset of the payload in the chunk.
    pub offset: usize,
    /// The payload, `size` bytes.
    pub bytes: &'a [u8],
}

/// One section-6 record: prop `prop` takes the lightmap the path table's entry
/// `name` names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PropLightmap {
    /// Index into [`super::props::PropsChunk::props`].
    pub prop: u16,
    /// Index into the map's props path table.
    pub name: u16,
}

/// One section-4 record: the server names prop `prop` by `tag` (`270`,
/// `271`, `273`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PropTag {
    /// The tag the wire carries.
    pub tag: u16,
    /// Index into [`super::props::PropsChunk::props`].
    pub prop: u16,
}

/// What can go wrong walking the stream.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PropSectionError {
    /// A read ran past the payload, or a count could not fit in it.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The payload does not begin with [`PROPS_MAGIC`].
    #[error("bad props magic {found:#010x}")]
    BadMagic {
        /// The `u32` present.
        found: u32,
    },
    /// The version byte is neither `0x11` nor `0x12`.
    #[error("unsupported props version byte {found:#04x}")]
    UnsupportedVersion {
        /// The byte present.
        found: u8,
    },
    /// A section's tag is not above the previous one: the client reads them in
    /// one fixed order and would not find it.
    #[error("section tag {tag} after tag {after}: out of order")]
    OutOfOrder {
        /// The tag read.
        tag: u8,
        /// The tag before it.
        after: u8,
    },
    /// Section 6 does not open with the `u8 0` the client requires.
    #[error("lightmap section opens with {found}, not 0")]
    LightmapLead {
        /// The byte present.
        found: u8,
    },
}

/// Walks the section stream up to and including the terminator. The
/// terminator is not returned.
///
/// # Errors
///
/// [`PropSectionError`] for a bad header, a section past the payload, a tag out
/// of order, or no terminator before the payload ends.
pub fn sections(payload: &[u8]) -> Result<Vec<PropSection<'_>>, PropSectionError> {
    let mut cur = Cursor::new(payload);
    let magic = cur.u32_le()?;
    if magic != PROPS_MAGIC {
        return Err(PropSectionError::BadMagic { found: magic });
    }
    let version = cur.u8()?;
    if !(VERSION_MIN..=VERSION_MAX).contains(&version) {
        return Err(PropSectionError::UnsupportedVersion { found: version });
    }
    let mut out = Vec::new();
    let mut last: Option<u8> = None;
    loop {
        let tag = cur.u8()?;
        let size = usize::try_from(cur.u32_le()?).unwrap_or(usize::MAX);
        let offset = cur.position();
        let bytes = cur.take(size)?;
        if tag == SECTION_END {
            return Ok(out);
        }
        if let Some(after) = last.filter(|&after| tag <= after) {
            return Err(PropSectionError::OutOfOrder { tag, after });
        }
        last = Some(tag);
        out.push(PropSection { tag, offset, bytes });
    }
}

/// Section 6's records, or none when the chunk has no section 6 (the client
/// then has no lightmap for any prop).
///
/// # Errors
///
/// As [`sections`], plus [`PropSectionError::LightmapLead`] and a cursor error
/// for a record count the section cannot hold.
pub fn lightmaps(payload: &[u8]) -> Result<Vec<PropLightmap>, PropSectionError> {
    let Some(section) = sections(payload)?
        .into_iter()
        .find(|section| section.tag == SECTION_LIGHTMAPS)
    else {
        return Ok(Vec::new());
    };
    let mut cur = Cursor::new(section.bytes);
    let lead = cur.u8()?;
    if lead != LIGHTMAP_LEAD {
        return Err(PropSectionError::LightmapLead { found: lead });
    }
    let count = usize::from(cur.u16_le()?);
    let capacity = cur.bounded_count(count, LIGHTMAP_RECORD_LEN)?;
    let mut out = Vec::with_capacity(capacity);
    for _ in 0..count {
        let prop = cur.u16_le()?;
        let name = cur.u16_le()?;
        out.push(PropLightmap { prop, name });
    }
    Ok(out)
}

/// Section 4's records, in file order, or none when the chunk has no section
/// 4 (the client then has no tags): `u16 count`, then `count` × `{u16 tag, u16
/// prop}`. The client hashes each tag to its record and sets `0x10` in the
/// prop's flags.
///
/// # Errors
///
/// As [`sections`], plus a cursor error for a count the section cannot hold.
pub fn tags(payload: &[u8]) -> Result<Vec<PropTag>, PropSectionError> {
    let Some(section) = sections(payload)?
        .into_iter()
        .find(|section| section.tag == SECTION_TAGS)
    else {
        return Ok(Vec::new());
    };
    let mut cur = Cursor::new(section.bytes);
    let count = usize::from(cur.u16_le()?);
    let capacity = cur.bounded_count(count, TAG_RECORD_LEN)?;
    let mut out = Vec::with_capacity(capacity);
    for _ in 0..count {
        let tag = cur.u16_le()?;
        let prop = cur.u16_le()?;
        out.push(PropTag { tag, prop });
    }
    Ok(out)
}

// The raw tags (0, 1, 2, 4, 6), version `0x13` and lead `1` in these tests
// spell the client's values on purpose: they pin the stream's order and the
// client's refusals.
#[cfg(test)]
mod tests {
    use eden_core::CursorErrorKind;

    use super::*;

    fn section(tag: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        out.extend_from_slice(&u32::try_from(body.len()).unwrap_or(0).to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    fn chunk(sections: &[Vec<u8>]) -> Vec<u8> {
        let mut out = PROPS_MAGIC.to_le_bytes().to_vec();
        out.push(VERSION_MIN);
        for s in sections {
            out.extend_from_slice(s);
        }
        out.extend_from_slice(&section(SECTION_END, &[]));
        out
    }

    fn lightmap_body(records: &[(u16, u16)]) -> Vec<u8> {
        let mut out = vec![LIGHTMAP_LEAD];
        out.extend_from_slice(&u16::try_from(records.len()).unwrap_or(0).to_le_bytes());
        for (prop, name) in records {
            out.extend_from_slice(&prop.to_le_bytes());
            out.extend_from_slice(&name.to_le_bytes());
        }
        out
    }

    /// Section 6 after the others: its records, in file order. Fails on a walk
    /// that stops at section 0, or reads the record fields swapped.
    #[test]
    fn section_six_names_a_lightmap_per_prop() {
        let payload = chunk(&[
            section(0, &[0, 0]),
            section(1, &[9, 9, 9]),
            section(4, &[]),
            section(6, &lightmap_body(&[(3, 7), (0, 1)])),
        ]);
        let tags: Vec<u8> = sections(&payload)
            .expect("walks")
            .iter()
            .map(|s| s.tag)
            .collect();
        assert_eq!(tags, [0, 1, 4, 6]);
        assert_eq!(
            lightmaps(&payload).expect("parses"),
            [
                PropLightmap { prop: 3, name: 7 },
                PropLightmap { prop: 0, name: 1 }
            ]
        );
    }

    /// Section 4: `u16 count`, then `{u16 tag, u16 prop}` records in file
    /// order; no section 4, no tags. Fails on a walk that reads the record
    /// fields swapped, skips the count, or refuses a chunk without section 4.
    #[test]
    fn section_four_names_the_tagged_props() {
        let mut body = 2_u16.to_le_bytes().to_vec();
        for (tag, prop) in [(0x3167_u16, 5_u16), (12, 0)] {
            body.extend_from_slice(&tag.to_le_bytes());
            body.extend_from_slice(&prop.to_le_bytes());
        }
        let payload = chunk(&[section(0, &[0, 0]), section(4, &body)]);
        assert_eq!(
            tags(&payload).expect("parses"),
            [
                PropTag {
                    tag: 0x3167,
                    prop: 5
                },
                PropTag { tag: 12, prop: 0 }
            ]
        );
        let none = chunk(&[section(0, &[0, 0])]);
        assert_eq!(tags(&none).expect("parses"), []);
    }

    /// No section 6 means no lightmaps, not an error.
    #[test]
    fn a_chunk_without_section_six_has_no_lightmaps() {
        let payload = chunk(&[section(0, &[0, 0])]);
        assert_eq!(lightmaps(&payload), Ok(Vec::new()));
    }

    /// The client's own refusals: bad signature, version byte, the lead byte.
    #[test]
    fn the_clients_refusals_are_refused() {
        let mut bad = chunk(&[]);
        bad[0] ^= 1;
        assert!(matches!(
            sections(&bad),
            Err(PropSectionError::BadMagic { .. })
        ));
        // Both ends of `0x11..=0x12` are taken, the bytes either side refused.
        let mut version = chunk(&[]);
        for (byte, taken) in [(0x10, false), (0x11, true), (0x12, true), (0x13, false)] {
            version[4] = byte;
            let found = sections(&version);
            if taken {
                assert_eq!(found, Ok(Vec::new()), "version {byte:#x}");
            } else {
                assert_eq!(
                    found,
                    Err(PropSectionError::UnsupportedVersion { found: byte })
                );
            }
        }
        let mut lead = lightmap_body(&[(1, 1)]);
        lead[0] = 1;
        assert_eq!(
            lightmaps(&chunk(&[section(6, &lead)])),
            Err(PropSectionError::LightmapLead { found: 1 })
        );
        assert_eq!(
            sections(&chunk(&[section(4, &[]), section(2, &[])])),
            Err(PropSectionError::OutOfOrder { tag: 2, after: 4 })
        );
    }

    /// Every truncation is a cursor error, never a panic or a short list: no
    /// terminator, a section past the end, a count the section cannot hold.
    #[test]
    fn truncation_is_an_error_at_every_length() {
        let payload = chunk(&[section(6, &lightmap_body(&[(1, 2), (3, 4)]))]);
        for len in 0..payload.len() {
            assert!(
                lightmaps(payload.get(..len).unwrap_or_default()).is_err(),
                "a {len}-byte prefix parsed"
            );
        }
        let mut short = lightmap_body(&[(1, 2)]);
        short[1] = 200;
        let error = lightmaps(&chunk(&[section(6, &short)]));
        assert!(
            matches!(
                error,
                Err(PropSectionError::Cursor(e))
                    if matches!(e.kind, CursorErrorKind::ImplausibleCount { .. })
            ),
            "{error:?}"
        );
    }

    mod properties {
        use super::super::lightmaps;

        quickcheck::quickcheck! {
            /// No byte sequence makes the walk panic.
            fn qc_never_panics(bytes: Vec<u8>) -> bool {
                let _ = lightmaps(&bytes);
                true
            }
        }
    }
}
