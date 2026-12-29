//! Lists joined at compile time: a list made of other lists names each part
//! once instead of re-listing it (`EdenPref::ALL` from its sub-lists, the HUD's
//! shot pages in eden-cli's).

/// The total length of `parts`.
#[must_use]
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "a const loop bounded by the slice's length"
)]
pub const fn joined_len<T>(parts: &[&[T]]) -> usize {
    let (mut i, mut n) = (0, 0);
    while i < parts.len() {
        n += parts[i].len();
        i += 1;
    }
    n
}

/// `parts` one after another, `N` = [`joined_len`] (`fill` only seeds the
/// array; a wrong `N` fails the build).
///
/// # Panics
///
/// When `N` is not the parts' total length (at compile time in a const).
#[must_use]
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "const loops bounded by the slices' lengths and N"
)]
pub const fn joined<T: Copy, const N: usize>(parts: &[&[T]], fill: T) -> [T; N] {
    let mut out = [fill; N];
    let (mut i, mut k) = (0, 0);
    while i < parts.len() {
        let mut j = 0;
        while j < parts[i].len() {
            out[k] = parts[i][j];
            k += 1;
            j += 1;
        }
        i += 1;
    }
    assert!(k == N, "joined: N is not the parts' length");
    out
}
