//! The Windows executable's version and icon resources, as the bytes of a
//! compiled resource file (`.res`) the linker takes. `build.rs` includes this file
//! (`#[path]`) and writes them; the executable compiles it in a test build
//! only, for its tests.
//!
//! The formats are the documented `RESOURCEHEADER`, `VS_VERSIONINFO`, and an
//! icon file's `ICONDIR` with its resource form.

/// `RT_VERSION`.
const RT_VERSION: u16 = 16;
/// `RT_ICON`, one picture, and `RT_GROUP_ICON`, the list of them.
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
/// The group's name, as `eden_platform::ICON_RESOURCE` asks for it. Windows
/// shows a program file by its first group.
const ICON_GROUP: u16 = 1;
/// `VS_VERSION_INFO`, the resource's name.
const VERSION_ID: u16 = 1;
/// U.S. English and the UTF-16 code page.
const LANGUAGE: u16 = 0x0409;
const CODE_PAGE: u16 = 0x04b0;
/// `VS_FIXEDFILEINFO`'s signature and structure version.
const SIGNATURE: u32 = 0xfeef_04bd;
const STRUCTURE: u32 = 0x0001_0000;
/// `VOS_NT_WINDOWS32` and `VFT_APP`.
const WINDOWS_NT: u32 = 0x0004_0004;
const APPLICATION: u32 = 1;

fn pad4(out: &mut Vec<u8>) {
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// One node of the version tree: its key, its value (`text`: UTF-16, whose
/// length counts characters) and its children.
fn node(key: &str, value: &[u8], text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let count = if text {
        value.len().div_ceil(2)
    } else {
        value.len()
    };
    let mut out = vec![0, 0];
    out.extend(u16::try_from(count).unwrap_or(u16::MAX).to_le_bytes());
    out.extend(u16::from(text).to_le_bytes());
    out.extend(utf16(key));
    pad4(&mut out);
    out.extend(value);
    for child in children {
        pad4(&mut out);
        out.extend(child);
    }
    let len = u16::try_from(out.len()).unwrap_or(u16::MAX).to_le_bytes();
    out.splice(..2, len);
    out
}

/// A resource entry's header for `size` bytes of data.
fn header(size: usize, kind: u16, name: u16, language: u16) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(u32::try_from(size).unwrap_or(u32::MAX).to_le_bytes());
    // The header's own size.
    out.extend(32_u32.to_le_bytes());
    for id in [kind, name] {
        out.extend(0xffff_u16.to_le_bytes());
        out.extend(id.to_le_bytes());
    }
    // The data version, the memory flags, the language, then the version and
    // the characteristics.
    out.extend([0; 6]);
    out.extend(language.to_le_bytes());
    out.extend([0; 8]);
    out
}

/// The resource file: file and product version `numbers` in the fields and
/// `version` as the text people read.
pub(crate) fn resource(version: &str, numbers: [u16; 4]) -> Vec<u8> {
    let [a, b, c, d] = numbers.map(u32::from);
    let (high, low) = (a << 16 | b, c << 16 | d);
    let fixed: Vec<u8> = [
        SIGNATURE,
        STRUCTURE,
        high,
        low,
        high,
        low,
        // The flags' mask and the flags.
        0x3f,
        0,
        WINDOWS_NT,
        APPLICATION,
        // The subtype and the date.
        0,
        0,
        0,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    let strings: Vec<Vec<u8>> = [
        ("FileDescription", "Eden"),
        ("FileVersion", version),
        ("InternalName", "eden"),
        ("OriginalFilename", "eden.exe"),
        ("ProductName", "Eden"),
        ("ProductVersion", version),
    ]
    .into_iter()
    .map(|(key, value)| node(key, &utf16(value), true, &[]))
    .collect();
    let table = node(
        &format!("{LANGUAGE:04x}{CODE_PAGE:04x}"),
        &[],
        true,
        &strings,
    );
    let translation: Vec<u8> = [LANGUAGE, CODE_PAGE]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect();
    let info = node(
        "VS_VERSION_INFO",
        &fixed,
        false,
        &[
            node("StringFileInfo", &[], true, &[table]),
            node(
                "VarFileInfo",
                &[],
                true,
                &[node("Translation", &translation, false, &[])],
            ),
        ],
    );
    // A resource file starts with an empty entry.
    let mut out = header(0, 0, 0, 0);
    out.extend(header(info.len(), RT_VERSION, VERSION_ID, LANGUAGE));
    out.extend(info);
    pad4(&mut out);
    out
}

/// The icon file `ico` as resource entries: each picture under its number from
/// 1, then the group that lists them. They follow [`resource`]'s. `None` when
/// it is not an icon file.
pub(crate) fn icons(ico: &[u8]) -> Option<Vec<u8>> {
    /// `ICONDIR`: a zero, the type 1 (icon), the count.
    const DIR: usize = 6;
    /// `ICONDIRENTRY`, and its part that a group's entry keeps.
    const ENTRY: usize = 16;
    const KEPT: usize = 12;
    let (dir, rest) = ico.split_at_checked(DIR)?;
    let &[0, 0, 1, 0, low, high] = dir else {
        return None;
    };
    let count = u16::from_le_bytes([low, high]);
    let entries = rest.get(..usize::from(count).checked_mul(ENTRY)?)?;
    let mut out = Vec::new();
    let mut group = dir.to_vec();
    for (entry, id) in entries.as_chunks::<ENTRY>().0.iter().zip(1_u16..) {
        // The colours and the size in bytes, then where the picture lies.
        let (kept, at) = entry.split_at_checked(KEPT)?;
        let number = |bytes: &[u8]| {
            let bytes = bytes.try_into().ok()?;
            usize::try_from(u32::from_le_bytes(bytes)).ok()
        };
        let (size, at) = (number(kept.get(8..)?)?, number(at)?);
        let picture = ico.get(at..at.checked_add(size)?)?;
        out.extend(header(size, RT_ICON, id, LANGUAGE));
        out.extend(picture);
        pad4(&mut out);
        group.extend(kept);
        group.extend(id.to_le_bytes());
    }
    out.extend(header(group.len(), RT_GROUP_ICON, ICON_GROUP, LANGUAGE));
    out.extend(group);
    pad4(&mut out);
    (count > 0).then_some(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{ICON_GROUP, RT_GROUP_ICON, RT_ICON, RT_VERSION, SIGNATURE};
    use super::{icons, resource, utf16};

    const ICO: &[u8] = include_bytes!("../assets/eden.ico");

    /// The file built for the executable reads back as an empty entry, the
    /// version, nine pictures and one group, whose lines name each picture's
    /// number, side and size. The group's number is the one the windows ask
    /// for.
    /// Catches a picture under another's number, one out of place in the file,
    /// and a group nothing finds.
    #[test]
    fn the_resources_hold_every_icon() {
        const SIDES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];
        let file = [
            resource("0.261227.3", [0, 26, 1227, 3]),
            icons(ICO).unwrap(),
        ]
        .concat();
        let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        let half = |b: &[u8], at: usize| u16::from_le_bytes(b[at..at + 2].try_into().unwrap());
        // Each entry's type, name and data.
        let mut entries = Vec::new();
        let mut rest = file.as_slice();
        while !rest.is_empty() {
            let size = usize::try_from(word(rest, 0)).unwrap();
            assert_eq!(word(rest, 4), 32);
            assert_eq!([half(rest, 8), half(rest, 12)], [0xffff; 2]);
            entries.push((half(rest, 10), half(rest, 14), &rest[32..32 + size]));
            rest = &rest[32 + size.next_multiple_of(4)..];
        }
        let kinds: Vec<u16> = entries.iter().map(|e| e.0).collect();
        let expected = [&[0, RT_VERSION][..], &[RT_ICON; 9], &[RT_GROUP_ICON]].concat();
        assert_eq!(kinds, expected);
        let &(_, name, group) = entries.last().unwrap();
        assert_eq!([name, ICON_GROUP], [eden_platform::ICON_RESOURCE; 2]);
        assert_eq!(group.len(), 6 + 9 * 14);
        assert_eq!([half(group, 0), half(group, 2), half(group, 4)], [0, 1, 9]);
        for (line, side) in group[6..].as_chunks::<14>().0.iter().zip(SIDES) {
            let id = half(line, 12);
            let &(_, _, picture) = entries
                .iter()
                .find(|e| (e.0, e.1) == (RT_ICON, id))
                .unwrap();
            // A side of 256 is written 0.
            let short = u8::try_from(side % 256).unwrap();
            assert_eq!([line[0], line[1]], [short; 2]);
            assert_eq!(usize::try_from(word(line, 8)).unwrap(), picture.len());
            assert_eq!(picture[..8], *b"\x89PNG\r\n\x1a\n");
            assert_eq!(
                picture[16..24],
                [side.to_be_bytes(), side.to_be_bytes()].concat()
            );
        }
    }

    /// A cut file, one of another type and an empty list are refused.
    /// Catches a build that goes on with half an icon.
    #[test]
    fn a_damaged_icon_file_is_refused() {
        assert!(icons(&ICO[..ICO.len() - 1]).is_none(), "the last picture");
        assert!(icons(&ICO[..40]).is_none(), "the list");
        let mut cursor = ICO.to_vec();
        cursor[2] = 2;
        assert!(icons(&cursor).is_none(), "a cursor");
        assert!(icons(&[0, 0, 1, 0, 0, 0]).is_none(), "no picture");
    }

    /// The file is an empty entry, then the version entry whose sizes add up;
    /// the fixed part holds the four numbers twice and the text is there in
    /// UTF-16. Windows' own reading is checked on a built executable.
    ///
    /// Fails on a key without its padding or on swapped numbers.
    #[test]
    fn the_resource_holds_the_version() {
        let res = resource("0.261227.3", [0, 26, 1227, 3]);
        let word = |at: usize| u32::from_le_bytes(res.get(at..at + 4).unwrap().try_into().unwrap());
        assert_eq!(res.len() % 4, 0);
        assert_eq!([word(0), word(4)], [0, 32], "the empty entry");
        let size = usize::try_from(word(32)).unwrap();
        assert_eq!(word(36), 32);
        assert_eq!(size.next_multiple_of(4), res.len() - 64);
        assert_eq!(usize::try_from(word(64) & 0xffff).unwrap(), size);
        // Six bytes and the 16 characters of the key, padded.
        let fixed = 64 + 40;
        assert_eq!(word(fixed), SIGNATURE);
        let numbers = [26, 1227 << 16 | 3];
        assert_eq!([word(fixed + 8), word(fixed + 12)], numbers);
        assert_eq!([word(fixed + 16), word(fixed + 20)], numbers);
        let text = utf16("0.261227.3");
        let found = res.windows(text.len()).filter(|w| *w == text).count();
        assert_eq!(found, 2, "the file's and the product's");
    }
}
