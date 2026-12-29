//! The redacted-newtype pattern for credential-equivalent data.
//!
//! Credential-equivalence belongs on the type, not on a wrapper.
//! Eden-original; no reference-project provenance.
//!
//! A generic `eden_core::Secret<T>` wrapper for general-purpose types that
//! hold a secret *in one particular place* is deliberately not built:
//! this module provides the *other* mechanism instead — the one for data that
//! is *always* credential-bearing, where the type itself has no unwrapped form.
//! `eden-portal` will define SHA-1 digest, `GameToken`, `RefreshToken` and the
//! rest of the credential types on this pattern later; this module is the
//! foundation, not that set.
//!
//! [`redacted_newtype!`](crate::redacted_newtype) generates the boilerplate
//! once. It is worth a macro rather than ten hand-written copies: on the
//! order of ten distinct types need it, and matching
//! `Debug`/`Display` impls copy-pasted ten times is exactly the kind of
//! repetition a reviewer cannot verify by eye.

/// Declares a newtype with no unwrapped form: its `Debug` and `Display`
/// always render a redaction marker, never the wrapped value, and it gets no
/// `Deref`, `AsRef`, or `Into<Inner>` an author could reach for instead.
///
/// The mechanism: "a newtype that exists solely to
/// carry credential material implements redacting `Debug`, `Display` ... and
/// has no `Deref`. It is never used bare." The macro only supplies the
/// mechanism — it does not decide *which* fields need it. That is
/// an enumerated list's job; no type
/// system can make that call for you.
///
/// # Why there is no `tracing::field::Value` impl, and why none is needed
///
/// The logging rules also ask for a redacting `tracing::field::Value`. There isn't
/// one here, and there cannot be one anywhere: `tracing::field::Value` is
/// `pub trait Value: sealed::Sealed`, and `Sealed` is private to
/// `tracing-core`. No type outside `tracing`/`tracing-core` itself can
/// implement `Value` — not this macro, not a hand-written impl, nothing.
/// Verified by compiling `impl tracing::field::Value for SomeType` against
/// this workspace's exact `tracing 0.1.44` / `tracing-core 0.1.36`: rustc
/// rejects it, `the trait bound SomeType: tracing_core::sealed::Sealed is
/// not satisfied`.
///
/// That sealing is what makes the coverage here complete rather than
/// partial. A custom type has exactly two routes into a tracing field: the
/// `%value` and `?value` macro sigils, which expand to `field::display(&v)`
/// and `field::debug(&v)` — and `tracing` itself supplies the blanket `Value`
/// impls for `DisplayValue<T: Display>` and `DebugValue<T: Debug>` that make
/// those work. There is no third, bare route (`field = value`) for a custom
/// type to go around them: that form requires `value: Value` directly, which
/// sealing makes unreachable for every custom type in the ecosystem, redacted
/// or not. So redacting `Debug` and `Display` on the type generated here does
/// not leave `Value` as a gap — it is the whole surface a custom type has,
/// closed by the same mechanism that stops anyone from opening a third one.
///
/// # Example
///
/// ```
/// eden_core::redacted_newtype!(
///     /// A password verifier that is itself replayable -- as sensitive as
///     /// the password it was derived from.
///     pub struct DemoDigest([u8; 4]) as "digest"
/// );
///
/// let d = DemoDigest::new([1, 2, 3, 4]);
/// assert_eq!(format!("{d:?}"), "[redacted digest]");
/// assert_eq!(d.to_string(), "[redacted]");
/// ```
#[macro_export]
macro_rules! redacted_newtype {
    ($(#[$meta:meta])* $vis:vis struct $name:ident($inner:ty) as $label:literal) => {
        $(#[$meta])*
        // The whole point of this macro is a type with no unwrapped form, so
        // a use site that never adds its own accessor legitimately never
        // reads this field -- that is the guarantee working, not dead code.
        // Real credential types add narrowly-scoped readers (e.g. an
        // `as_bytes` used only at the wire boundary) as they need them, which
        // silences this the ordinary way.
        #[allow(dead_code, reason = "a type with no unwrapped form may never read its field")]
        $vis struct $name($inner);

        impl $name {
            /// Wraps `value`. There is deliberately no accessor that returns
            /// it back out: a type built with this macro has no unwrapped
            /// form to reach for.
            #[must_use]
            $vis const fn new(value: $inner) -> Self {
                Self(value)
            }
        }

        impl ::core::fmt::Debug for $name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                write!(f, concat!("[redacted ", $label, "]"))
            }
        }

        impl ::core::fmt::Display for $name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.write_str("[redacted]")
            }
        }
    };
}

// --- The two human-typed credentials -----------------------------------------
//
// These live here and nowhere else, and the line is not arbitrary: **a type
// moves to `eden-core` only if its value is typed by a human and carries no
// protocol.** Everything that is *portal* -- `Base64Password` (Base64-of-UTF-8
// is a portal wire fact), `LoginName`, `SessionId`, `GameToken`, `UserId`,
// `RefreshToken`, `AccountAlias`, `XmlBody`, `CreationFlags` -- stays in
// `eden-portal`, which re-exports these two so its public surface is unchanged.
//
// The reason they are here at all is a graph fact, not a taxonomy preference:
// `eden-cli` (L6) may depend on `eden-core` and `eden-client`, and
// it has **no `eden-portal` edge**. With the declarations
// in `eden-portal`, no crate could both read a terminal and construct the
// value, so the credential would have to cross as a bare `String` -- exactly
// the unwrapped form these newtypes exist to prevent. Declaring them here is
// what makes "moved into the redacted newtype at
// the point of read" literally satisfiable rather than aspirational.

crate::redacted_newtype!(
    /// The plaintext password, UTF-8.
    pub struct Password(String) as "password"
);

impl Password {
    /// The single wire escape, for the Base64 encoder at the transport seam.
    ///
    /// Returns [`Opaque`](crate::Opaque) rather than `&str` or `&[u8]`
    /// deliberately: `[u8]` implements `tracing::field::Value` and
    /// renders as hex -- so an accessor returning the raw form would reopen the
    /// bare-log route on its *return* value. `Opaque` is not `Value`, has no
    /// `Display`, and has no `len()`, so the residue is closed by typing rather
    /// than by review.
    #[must_use]
    pub const fn opaque_on_wire(&self) -> crate::Opaque<'_> {
        crate::Opaque::new(self.0.as_bytes(), "password")
    }
}

/// A dropped password leaves zeros behind, not its text.
impl Drop for Password {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

/// Zeroes `text`'s buffer, spare capacity included, and leaves it empty
/// (also for account data kept as plain text a moment, as an access key).
pub fn wipe(text: &mut String) {
    let mut bytes = std::mem::take(text).into_bytes();
    bytes.fill(0);
    bytes.resize(bytes.capacity(), 0);
    std::hint::black_box(&bytes);
}

crate::redacted_newtype!(
    /// The one-time code the user supplies — the `<Otp>` of the second-factor
    /// login.
    ///
    /// Short-lived, and **still must not be logged**. Its brevity is not a
    /// mitigation: it is the second factor for exactly as long as it is valid.
    pub struct OtpCode(String) as "otp"
);

impl OtpCode {
    /// The single wire escape, for the `<Otp>` element at the transport seam.
    ///
    /// [`Opaque`](crate::Opaque) for the same reason as
    /// [`Password::opaque_on_wire`].
    #[must_use]
    pub const fn opaque_on_wire(&self) -> crate::Opaque<'_> {
        crate::Opaque::new(self.0.as_bytes(), "otp")
    }
}

#[cfg(test)]
mod tests {
    use super::{OtpCode, Password, wipe};

    #[test]
    fn a_wiped_password_buffer_is_left_empty() {
        let mut text = String::with_capacity(32);
        text.push_str("hunter2-not-in-any-log");
        wipe(&mut text);
        assert_eq!(text, "");
        drop(Password::new("dropped".to_owned()));
    }

    // Test-only stand-in for a credential-bearing type. The two human-typed
    // credentials (`Password`, `OtpCode`) are declared above; the protocol
    // ones (`GameToken`, `SessionId`, ...) belong to `eden-portal`.
    crate::redacted_newtype!(
        /// Demo type exercising the pattern.
        struct DemoSecret([u8; 8]) as "demo"
    );

    #[test]
    fn debug_and_display_never_contain_the_payload() {
        let payload = *b"hunter12"; // stands in for a real secret's bytes
        let secret = DemoSecret::new(payload);

        let debug = format!("{secret:?}");
        let display = secret.to_string();

        assert_eq!(debug, "[redacted demo]");
        assert_eq!(display, "[redacted]");

        // No rendering of the type contains the wrapped payload, checked both
        // as text and as hex -- whichever form the payload might otherwise leak
        // in.
        let payload_as_text = String::from_utf8_lossy(&payload).into_owned();
        assert!(!debug.contains(&payload_as_text));
        assert!(!display.contains(&payload_as_text));
        for byte in payload {
            let hex = format!("{byte:02x}");
            assert!(!debug.contains(&hex));
            assert!(!display.contains(&hex));
        }
    }

    #[test]
    fn a_struct_deriving_debug_around_it_is_safe_without_extra_effort() {
        // The load-bearing composition property: a
        // #[derive(Debug)] struct containing the type is safe without its
        // author thinking about it.
        #[derive(Debug)]
        struct Wrapper {
            // Read only through the `Debug` impl below, which rustc's
            // dead-code analysis does not count as a read.
            #[allow(dead_code, reason = "read only through the Debug impl")]
            token: DemoSecret,
        }

        let w = Wrapper {
            token: DemoSecret::new(*b"secret!!"),
        };
        let debug = format!("{w:?}");
        assert!(debug.contains("[redacted demo]"));
        assert!(!debug.contains("secret!!"));
    }

    // The two human-typed credentials are tested here because this is where
    // they are declared; `eden-portal`'s own tests cover the wire bodies they
    // feed.

    #[test]
    fn the_human_typed_credentials_never_render_their_payload() {
        let password = Password::new("hunter2-not-in-any-log".to_owned());
        let otp = OtpCode::new("314159".to_owned());

        assert_eq!(format!("{password:?}"), "[redacted password]");
        assert_eq!(password.to_string(), "[redacted]");
        assert_eq!(format!("{otp:?}"), "[redacted otp]");
        assert_eq!(otp.to_string(), "[redacted]");

        for rendering in [
            format!("{password:?}"),
            password.to_string(),
            format!("{otp:?}"),
            otp.to_string(),
        ] {
            assert!(!rendering.contains("hunter2-not-in-any-log"));
            // The OTP's brevity is not a mitigation, so it is checked the same
            // way rather than treated as low-value.
            assert!(!rendering.contains("314159"));
        }
    }

    #[test]
    fn the_wire_escape_returns_the_payload_and_still_redacts() {
        // The accessor exists so the transport seam can encode the value. It
        // must hand over the real bytes -- otherwise it is useless -- while the
        // Opaque wrapper it returns stays unrenderable. Both halves matter:
        // a reader that redacted the bytes would be silently wrong, and one
        // that returned `&[u8]` would reopen the bare-log route.
        let password = Password::new("p4ss".to_owned());
        let otp = OtpCode::new("000000".to_owned());

        assert_eq!(password.opaque_on_wire().as_bytes_on_wire(), b"p4ss");
        assert_eq!(otp.opaque_on_wire().as_bytes_on_wire(), b"000000");

        assert_eq!(
            format!("{:?}", password.opaque_on_wire()),
            "[redacted password]"
        );
        assert_eq!(format!("{:?}", otp.opaque_on_wire()), "[redacted otp]");
    }
}
