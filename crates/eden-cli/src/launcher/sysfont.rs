//! The launcher's text face: the file Windows maps the
//! client's `"MS Shell Dlg"` to (its text control fonts),
//! read here because `eden-ui` has no OS access
//! (`eden_ui::canvas::text` module docs).
//!
//! The lookup is GDI's own: `FontSubstitutes` names the face (Microsoft Sans
//! Serif on a normal install), `Fonts` names its file (`"<face> (TrueType)"`,
//! and `"<face> Bold (TrueType)"` when the face has a bold file), relative
//! to `%WINDIR%\Fonts` unless absolute. Sizes above 20 px take
//! [`LARGE_FACE`]'s files the same way. Anything missing: `None`, and the painter keeps
//! `epaint`'s default fonts. A file larger than [`MAX_FONT_BYTES`] is not read.

use std::path::{Path, PathBuf};

use eden_ui::canvas::text::{SystemFace, TextPainter};

/// The face the client's text control fonts name for sizes up to 20 px.
const DIALOG_FACE: &str = "MS Shell Dlg";
/// The face GDI gives the client's NULL face name for sizes above 20 px
/// (`VARIABLE_PITCH | FF_SWISS`, `OUT_TT_ONLY_PRECIS`; assumed: Arial).
const LARGE_FACE: &str = "Arial";
/// `HKLM` subkeys GDI reads.
const SUBSTITUTES: &str = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\FontSubstitutes";
const FONTS: &str = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Fonts";
/// The largest font file read (system faces are a few MB).
const MAX_FONT_BYTES: u64 = 32 * 1024 * 1024;

/// The dialog face's regular and bold files, looked up through `reg`
/// (`(subkey, value) -> REG_SZ text`), relative names under `fonts_dir`.
pub(crate) fn face_files(
    reg: impl Fn(&str, &str) -> Option<String>,
    fonts_dir: &Path,
) -> Option<(PathBuf, Option<PathBuf>)> {
    let substitute = reg(SUBSTITUTES, DIALOG_FACE)?;
    // A substitute may carry a charset: `"Tahoma,0"`.
    let face = substitute.split(',').next().unwrap_or_default().trim();
    if face.is_empty() {
        return None;
    }
    named_files(&reg, face, fonts_dir)
}

/// `face`'s regular and bold files from `Fonts` (`"<face> (TrueType)"`,
/// `"<face> Bold (TrueType)"`), relative names under `fonts_dir`.
fn named_files(
    reg: &impl Fn(&str, &str) -> Option<String>,
    face: &str,
    fonts_dir: &Path,
) -> Option<(PathBuf, Option<PathBuf>)> {
    let file = |value: String| {
        reg(FONTS, &value)
            .filter(|f| !f.is_empty())
            .map(|f| fonts_dir.join(f))
    };
    let regular = file(format!("{face} (TrueType)"))?;
    Some((regular, file(format!("{face} Bold (TrueType)"))))
}

/// The launcher's painter: the system dialog face (and [`LARGE_FACE`] for
/// the big sizes) first when it resolves, else `epaint`'s default fonts
/// alone.
pub(crate) fn painter() -> TextPainter {
    let Some(fonts_dir) = super::profile::process_env("WINDIR")
        .filter(|w| !w.is_empty())
        .map(|w| PathBuf::from(w).join("Fonts"))
    else {
        return TextPainter::new();
    };
    let large = named_files(&registry_text, LARGE_FACE, &fonts_dir).and_then(read_face);
    match face_files(registry_text, &fonts_dir).and_then(read_face) {
        Some(dialog) => TextPainter::with_faces(dialog, large),
        None => TextPainter::new(),
    }
}

fn read_face((regular, bold): (PathBuf, Option<PathBuf>)) -> Option<SystemFace> {
    Some(SystemFace {
        regular: read_font(&regular)?,
        bold: bold.as_deref().and_then(read_font),
    })
}

fn read_font(path: &Path) -> Option<Vec<u8>> {
    let len = std::fs::metadata(path).ok()?.len();
    (len <= MAX_FONT_BYTES).then(|| std::fs::read(path).ok())?
}

/// `HKLM\<subkey>`'s `REG_SZ` `value`.
#[cfg(windows)]
fn registry_text(subkey: &str, value: &str) -> Option<String> {
    use winsafe::{HKEY, RegistryValue, co};
    match HKEY::LOCAL_MACHINE.RegGetValue(Some(subkey), Some(value), co::RRF::RT_REG_SZ) {
        Ok(RegistryValue::Sz(text)) => Some(text),
        _ => None,
    }
}

/// No registry off Windows.
#[cfg(not(windows))]
fn registry_text(_subkey: &str, _value: &str) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dialog_face_resolves_through_substitutes_and_fonts() {
        let fonts = Path::new("X:\\Win\\Fonts");
        let reg = |key: &str, value: &str| -> Option<String> {
            match (key, value) {
                (SUBSTITUTES, "MS Shell Dlg") => Some("Face Sans,0".to_owned()),
                (FONTS, "Face Sans (TrueType)") => Some("face.ttf".to_owned()),
                (FONTS, "Face Sans Bold (TrueType)") => Some("Y:\\own\\faceb.ttf".to_owned()),
                _ => None,
            }
        };
        let (regular, bold) = face_files(reg, fonts).expect("resolves");
        assert_eq!(regular, fonts.join("face.ttf"));
        // An absolute file name stays as it is (`Path::join`).
        assert_eq!(bold, Some(fonts.join("Y:\\own\\faceb.ttf")));
        // No bold file: regular only. No substitute or no file: none.
        let no_bold = |k: &str, v: &str| reg(k, v).filter(|f| f != "Y:\\own\\faceb.ttf");
        assert_eq!(face_files(no_bold, fonts), Some((regular, None)));
        assert_eq!(face_files(|_: &str, _: &str| None, fonts), None);
        let no_file = |k: &str, v: &str| (k == SUBSTITUTES).then(|| reg(k, v)).flatten();
        assert_eq!(face_files(no_file, fonts), None);
        // An empty substitute does not look up `" (TrueType)"`.
        let empty = |k: &str, v: &str| {
            if k == SUBSTITUTES {
                Some(String::new())
            } else {
                reg(k, v)
            }
        };
        assert_eq!(face_files(empty, fonts), None);
    }
}
