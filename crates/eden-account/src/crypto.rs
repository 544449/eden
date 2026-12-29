//! The account link's key agreement and stream keying: Diffie–Hellman over the
//! client's embedded 512-bit group, then RC4 in both directions under one key.
//!
//! This lives in this crate as a sibling of [`crate::msg`], so that *"which
//! code can see key material"* is a one-module lookup and so that
//! [`crate::msg`] stays the keyless, serverless state machine that login is
//! tested as. Nothing here is `pub` that does not have to be: the shared secret
//! and the RC4 key are module-private types with no unwrapped form, and they
//! are consumed where they are made.
//!
//! Source: the test module's `sha1_round_reference` is the *other* published formulation of the same
//! transform, transcribed from Headquarter `code/client/network.c` `arc4_hash`; it exists to be
//! disagreed with, not to be trusted. The exchange, the key recipe and the whitening transform are
//! the client's.
//!
//! # The handshake, and which half is here
//!
//! ```text
//! C -> A  connect header, 16 B                 plaintext   crate::msg
//! C -> A  raw frame {0x00, L+2, A[L]}          plaintext   crate::msg  <- A from here
//! A -> C  raw frame {_,    0x16, E[20]}        plaintext   crate::msg  -> E to here
//! ======= MSGCONN_MODE_ENCRYPT — everything below is RC4 =======
//! ```
//!
//! [`KeyExchange::start`] computes both modular powers; [`KeyExchange::client_public`]
//! is the `A` the framer sends; [`KeyExchange::accept_server_mask`] takes the
//! `E` the framer parsed and returns the two keyed ciphers. The two raw frames
//! themselves are **not** built here — see "Framing" below.
//!
//! # Key material is a third redaction category
//!
//! The redaction rule — *bearer tokens and account identifiers,
//! not credentials; redact for impersonation and correlation, not secrecy* —
//! is [`crate::msg`]'s line and is false here. Key material is secret in the
//! ordinary sense; leaking one decrypts the whole session rather than
//! impersonating within it. It is the last row of [`crate`]'s canonical table,
//! which is the one place the categories are stated. This module cites it and
//! does not restate it.
//!
//! What enforces it here, by construction rather than by review:
//!
//! - [`PrivateExponent`] is an `eden_core::redacted_newtype!` — redacting
//!   `Debug` and `Display`, no `Deref`, no accessor, no unwrapped form.
//! - `SharedSecret` and `Rc4Key` are the same, and are additionally **not
//!   `pub`**: neither type can be named outside this file, so neither can be
//!   stored, returned or logged by anything else.
//! - `Rc4` and [`SessionCiphers`] hand-write `Debug` rather than deriving it.
//!   A keyed RC4 S-box is key-equivalent — it *is* the expanded key — so a
//!   derived `Debug` would print the secret in full.
//! - Nothing in this module formats a diagnostic or calls `tracing`. The
//!   errors below carry lengths, version numbers and one OS error code only.
//! - [`PrivateExponent::random`] is the module's only OS call and its only
//!   non-deterministic operation. Its error path converts `getrandom::Error`
//!   into [`EntropyError`] at the boundary, and neither variant has a field a
//!   drawn byte could be placed in.
//!
//! # Two judgements
//!
//! **1. `Opaque<'a>` and the no-`len()` rule.** *Conclusion: the length-oracle
//! argument does not apply, and `Opaque` is the wrong mechanism here — for a
//! different reason than it was the wrong question in [`crate::msg`].*
//! `eden_core::Opaque` exists for *transport vocabulary that is
//! credential-opaque*: `eden-network` is handed bytes it must carry and must
//! not understand, so the type gives it strictly fewer capabilities than a
//! `&str`, and it refuses `len()` because for a login body
//! `len(email) + ceil(4·len(password)/3) + const` recovers the password length
//! by subtraction. Neither premise holds here. Nothing in this module hands
//! key material to a crate that must carry it blindly — the secret is created,
//! used and dropped inside this file — and every width is a compile-time
//! constant of the protocol anyway (`r` 512 bits,
//! `S[0..20]`, `rc4key[20]`), so a length carries no information an attacker
//! does not already have from the protocol. The *rule* `Opaque` embodies — refuse
//! the oracle rather than pad it — is honoured by there being no rendering at
//! all, which is strictly stronger than a refused `len()`.
//! `redacted_newtype!` is the mechanism that matches.
//!
//! **2. The absence of a `Password` / `OtpCode` type.** *Conclusion: it does
//! not travel, and the opposite holds here.* That absence is about
//! `CtoA 56` — the client's password hash is not used on the login path, so no password crosses
//! this channel. Nothing in that argument constrains a key-agreement module. Three values that must
//! never be logged, persisted or fixtured — the RC4 session key, the shared secret `S`, and the
//! private exponent `r` — and this module holds all three. So it declares three secret types where
//! [`crate::msg`] correctly declares none.
//!
//! # Framing
//!
//! The rule is *framing goes in `crypto` if frame boundaries sit inside the
//! encrypted stream, in [`crate::msg`] if they are readable in the clear, and
//! never a third module.* The two halves of the link answer differently — which
//! the rule allows, and which is why it is phrased about boundaries rather than
//! about the channel:
//!
//! - **The connection framing is inside RC4**: RC4 covers the whole connection
//!   byte stream, so a decrypter cannot find message boundaries without first
//!   decrypting. Whoever writes the resumable connection reader writes it here,
//!   against [`SessionCiphers`], because the resumption point of a partial read
//!   *is* the keystream position and that is one piece of mutable state that
//!   cannot be split.
//! - **The two handshake raw frames are readable in the clear** — the client
//!   sends `{0x00, L+2, A}` before any key exists, and parses the server's
//!   `{_, 0x16, E}` in cleartext. They belong in [`crate::msg`], and this
//!   module deliberately neither builds nor parses them: [`KeyExchange`] hands
//!   out `A`'s bytes and takes `E`'s bytes.
//!
//! No connection reader exists yet, so [`SessionCiphers`] is today the cipher
//! pair and nothing more.
//!
//! # The `(N, g, B)` triple is runtime config, not constants
//!
//! It changes every build, which is why Headquarter keeps a per-version
//! `gw_%d.pub.txt`. **No modulus, generator or server public appears in this
//! file outside `#[cfg(test)]`, and the test values are synthetic**, generated
//! for these tests and belonging to no build. [`DhParams::from_client_key_blob`]
//! decodes the 136-byte form the client compiles in; where those 136 bytes come
//! from is the caller's problem, and a build-id-keyed one.
//!
//! ## `from_client_key_blob` as a parser
//!
//! - **Minimum valid input:** exactly 136 bytes. The parameter is
//!   `&[u8; CLIENT_KEY_BLOB_LEN]`, so a short buffer is a compile error rather
//!   than a runtime check — the embedded blob is always `0x88` bytes, so the
//!   length is a constant and nothing is gained by re-deriving it from the
//!   input.
//! - **Maximum allocation:** zero. Every value here is a fixed-width array on
//!   the stack; the module allocates nothing on any path.
//! - **Truncation / unknown version / invalid values:** truncation is
//!   unrepresentable (above); `version != 1` is
//!   [`CryptoError::UnsupportedKeyBlobVersion`], which is the client's own gate
//!   (the client starts encryption only for a 136-byte blob of version 1); and the
//!   arithmetic preconditions are checked as [`CryptoError::EvenModulus`],
//!   [`CryptoError::ModulusTooSmall`], [`CryptoError::GeneratorOutOfRange`] and
//!   [`CryptoError::ServerPublicOutOfRange`]. The last four catch a mistyped triple.
//!
//! # The key whitening
//!
//! `whiten_rc4_key` is the same function as Headquarter's `arc4_hash`. The
//! tests also pin it against a form with the destinations of output words 3
//! and 4 swapped.

// This module is a byte-oriented stream cipher and a key derivation over
// 32-bit words. Every `+` and `*` below is deliberate wrapping arithmetic on a
// 32-bit word -- that *is* the operation, not an overflow hazard -- and the
// casts are RC4's S-box index narrowing to the byte it indexes with. Every
// index is into a fixed-width array whose length is a compile-time constant;
// the only variable-length buffer in the module (`SessionCiphers`'s payload)
// is walked by iterator and never indexed. Silenced once here with the reason,
// matching the precedent in `eden-compat`'s `client_random.rs` and `table_math.rs`.
//
// All three lints fire without this block on the RC4 and whitening code
// alone.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::indexing_slicing
)]

use core::fmt;

use crypto_bigint::modular::{FixedMontyForm, FixedMontyParams};
use crypto_bigint::{Odd, U512};
use eden_core::redacted_newtype;

use crate::msg::Guid;

/// Length of the client's embedded key blob, `0x88`.
pub const CLIENT_KEY_BLOB_LEN: usize = 136;

/// Length of the DH modulus, the server public and the client public, in
/// bytes — a 512-bit group.
pub const DH_VALUE_LEN: usize = 64;

/// Length of the server's masked-key payload `E`, and of the RC4 key derived
/// from it.
///
/// The server's raw frame is `0x16` bytes in total, and the client's RC4 takes
/// keys of at most 20 bytes.
pub const SERVER_MASK_LEN: usize = 20;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// Why a set of Diffie–Hellman parameters was rejected.
///
/// Every variant rejects *configuration*, not wire data: the only wire input
/// this module takes is the 20-byte server mask, and every 20-byte value is a
/// valid mask. Allocation-free and `Copy`, and carrying no key material — the
/// values named below are the public triple, and even those are reported as
/// predicates rather than as bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CryptoError {
    /// The blob's leading version word is not 1.
    ///
    /// The client's own gate: it starts encryption only for a 136-byte blob of
    /// version 1.
    #[error("client key blob declares version {version}, expected 1")]
    UnsupportedKeyBlobVersion {
        /// The version word as read, little-endian.
        version: u32,
    },

    /// The modulus is even, so it has no inverse mod 2⁶⁴ and the Montgomery
    /// reduction below is undefined.
    #[error("DH modulus is even")]
    EvenModulus,

    /// The modulus is 0, 1 or 2. The first two make the group trivial, and
    /// `1` also makes `R mod N` unrepresentable.
    #[error("DH modulus is less than 3")]
    ModulusTooSmall,

    /// The generator is 0, 1, or not less than the modulus.
    ///
    /// `g` is *read* out of the blob rather than assumed, so it is checked.
    #[error("DH generator is out of range for the modulus")]
    GeneratorOutOfRange,

    /// The server public `B` is 0 or not less than the modulus.
    ///
    /// `0 < B < N` is checked because a limb-order mistake can fail it.
    #[error("DH server public is out of range for the modulus")]
    ServerPublicOutOfRange,
}

/// Why a fresh [`PrivateExponent`] could not be drawn from the OS.
///
/// **A separate type from [`CryptoError`], not a variant of it**, and the
/// reason is that type's own first line: every `CryptoError` variant rejects
/// *configuration*. Nothing is rejected here — the OS refused to produce
/// bytes — and one error type per format is the same argument in the crate's
/// vocabulary.
///
/// Allocation-free and `Copy`, and it **cannot carry key material**: no variant has a field wider than an OS
/// error code, so there is nowhere a drawn byte could be put. That is the
/// module docs' by-construction argument for the three secret types, applied
/// to the one error path that runs while a secret is being made.
///
/// **`getrandom::Error` is deliberately not the payload:** it would put
/// `getrandom` in every consumer's ABI. The conversion is lossy in one
/// direction and it is stated rather than hidden: `getrandom` publishes
/// `raw_os_error()` and no accessor for its internal codes, so `UNSUPPORTED`
/// and `UNEXPECTED` both land in [`Self::Unavailable`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum EntropyError {
    /// The OS entropy source failed and the OS gave an error code.
    #[error("the OS entropy source failed with OS error {code}")]
    OsFailed {
        /// `getrandom::Error::raw_os_error()`, in the positive form the OS
        /// reports it.
        code: i32,
    },

    /// The call failed without an OS error code: no supported backend on this
    /// target, or the backend failed internally.
    #[error("the OS entropy source is unavailable or failed without an OS error code")]
    Unavailable,
}

impl EntropyError {
    /// Converts at the boundary, so `getrandom::Error` stops in this module.
    fn from_os(error: getrandom::Error) -> Self {
        match error.raw_os_error() {
            Some(code) => Self::OsFailed { code },
            None => Self::Unavailable,
        }
    }
}

// ---------------------------------------------------------------------------
// Public parameters
// ---------------------------------------------------------------------------

/// The `(N, g, B)` triple: the DH group and the server's public value.
///
/// **Public data.** The embedded blob is public and safe to record — it is compiled into every
/// client — so this type derives `Debug` where every other type in this module
/// refuses it.
///
/// Build-coupled: each build ships a different `N` and `B`.
/// Construct it per build id at runtime; do not cache one across builds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DhParams {
    /// `Odd` rather than [`Limbs`]: `mod_exp`'s Montgomery reduction is
    /// undefined for an even modulus, and this is the one place that can
    /// establish it. The `modulus[0] & 1 == 0` check is this field's
    /// constructor.
    modulus: Odd<Limbs>,
    generator: Limbs,
    server_public: Limbs,
    generator_word: u32,
}

impl DhParams {
    /// Builds the triple from its three parts, little-endian as the client
    /// stores them.
    ///
    /// The client's big number loads LSB-first 32-bit limbs and returns
    /// them the same way, so the blob's bytes are
    /// already in the order this expects.
    ///
    /// # Errors
    ///
    /// [`CryptoError::EvenModulus`], [`CryptoError::ModulusTooSmall`],
    /// [`CryptoError::GeneratorOutOfRange`] or
    /// [`CryptoError::ServerPublicOutOfRange`] if the triple cannot form a
    /// group this module can compute in. See the module docs' parser section
    /// for why these are checked rather than assumed.
    pub fn new(
        modulus_le: &[u8; DH_VALUE_LEN],
        generator: u32,
        server_public_le: &[u8; DH_VALUE_LEN],
    ) -> Result<Self, CryptoError> {
        let Some(modulus): Option<Odd<Limbs>> = Option::from(Odd::new(limbs_from_le(modulus_le)))
        else {
            return Err(CryptoError::EvenModulus);
        };
        // Odd and >= 3. The oddness check above already excludes 0 and 2, so
        // this one is really "not 1" -- written as the general bound because
        // that is the precondition Montgomery reduction needs.
        if modulus.as_ref() < &U512::from_u8(3) {
            return Err(CryptoError::ModulusTooSmall);
        }

        let generator_limbs = U512::from_u64(u64::from(generator));
        if generator < 2 || &generator_limbs >= modulus.as_ref() {
            return Err(CryptoError::GeneratorOutOfRange);
        }

        let server_public = limbs_from_le(server_public_le);
        if server_public == U512::ZERO || &server_public >= modulus.as_ref() {
            return Err(CryptoError::ServerPublicOutOfRange);
        }

        Ok(Self {
            modulus,
            generator: generator_limbs,
            server_public,
            generator_word: generator,
        })
    }

    /// Decodes the client's embedded 136-byte key blob:
    /// `{u32 version, u32 g, u8 modulus[64], u8 serverPublic[64]}`, all
    /// little-endian.
    ///
    /// The blob is *embedded, not server-sent* — its `0x88` length is not a
    /// wire field — so this decodes data the caller extracted from a client
    /// image, not data off a socket.
    ///
    /// # Errors
    ///
    /// [`CryptoError::UnsupportedKeyBlobVersion`] if the version word is not
    /// 1, and anything [`DhParams::new`] returns.
    pub fn from_client_key_blob(blob: &[u8; CLIENT_KEY_BLOB_LEN]) -> Result<Self, CryptoError> {
        let mut word = [0u8; 4];
        word.copy_from_slice(&blob[0..4]);
        let version = u32::from_le_bytes(word);
        if version != 1 {
            return Err(CryptoError::UnsupportedKeyBlobVersion { version });
        }
        word.copy_from_slice(&blob[4..8]);
        let generator = u32::from_le_bytes(word);

        let mut modulus = [0u8; DH_VALUE_LEN];
        modulus.copy_from_slice(&blob[8..72]);
        let mut server_public = [0u8; DH_VALUE_LEN];
        server_public.copy_from_slice(&blob[72..136]);

        Self::new(&modulus, generator, &server_public)
    }

    /// The generator `g`, as the blob's second word.
    pub const fn generator(&self) -> u32 {
        self.generator_word
    }
}

/// The client's ephemeral public value `A = g^r mod N`, little-endian.
///
/// **Public data**, and the one value this module is *meant* to hand out: it
/// goes on the wire in the clear, in the raw frame [`crate::msg`] builds.
/// A full handshake
/// capture is key-*adjacent* — it deanonymises a stream when combined with one
/// of the three secrets — but `A` alone is not secret, and deriving `r` from
/// it is the discrete-log problem.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ClientPublic([u8; DH_VALUE_LEN]);

impl ClientPublic {
    /// The 64 little-endian bytes to put in the raw frame's payload.
    ///
    /// The client sends `{0x00, L+2, A[L]}`, where `L` is the byte length of `A`: 64
    /// unless `A`'s top limbs are zero. Eden sends 64.
    pub const fn as_le_bytes(&self) -> &[u8; DH_VALUE_LEN] {
        &self.0
    }
}

// ---------------------------------------------------------------------------
// Secret material
// ---------------------------------------------------------------------------

redacted_newtype!(
    /// The client's private exponent `r`: 512 bits, fresh per connection,
    /// never transmitted.
    ///
    /// **[`PrivateExponent::random`] is the only correct way to make one for a
    /// live link.** [`PrivateExponent::new`] takes caller-supplied bytes and
    /// stays for the fixed vectors the tests pin the exchange against —
    /// determinism is the property that makes those tests worth having — but
    /// bytes that did not come from a CSPRNG make the whole session
    /// decryptable.
    ///
    /// # The entropy source
    ///
    /// `getrandom`, and only `getrandom`; `rand` and `rand_core` are refused
    /// everywhere. It costs **zero new packages** on all three platforms
    /// (Windows, Linux, macOS): it is already compiled and linked into every
    /// Eden binary through `graviola <- rustls-graviola <- eden-network`, so
    /// the direct edge is a manifest line rather than a package.
    ///
    /// **The seam is at this type, rather than one call deeper**, so the
    /// entropy source is a constructor and an error type, not a redesign.
    ///
    /// The edge is here rather than at the composition root that drives the
    /// link: `eden-cli`'s library exposes only the entry functions, so it
    /// cannot hold the test proving a live draw works. The `rustls` source
    /// (`rustls::crypto::CryptoProvider::get_default().secure_random`)
    /// cannot be carried across: it needs `rustls` + `graviola`, which live in
    /// `eden-network`, an edge this crate's manifest explicitly refuses. Hence
    /// `getrandom` directly.
    ///
    /// [`Self::random`] and [`random_v4_guid`] are this module's only sources
    /// of randomness and its only OS calls (one `getrandom::fill` each); the
    /// module reads no clock and opens no socket, and
    /// every test that asserts a *value* supplies a fixed exponent
    /// through `new`. The client draws a 512-bit random. `r` never crosses the
    /// wire, and any 512-bit exponent yields a working exchange.
    ///
    /// `r` being secret is the single fact that makes a passive capture
    /// undecryptable.
    pub struct PrivateExponent([u8; DH_VALUE_LEN]) as "DH private exponent"
);

impl PrivateExponent {
    /// Draws a fresh `r` — 512 bits — from the OS CSPRNG.
    ///
    /// **This is the constructor a live link uses**: `getrandom::fill` over the
    /// same 64 bytes [`KeyExchange::start`] raises `g` and `B` to. `r` is fresh
    /// per connection and never leaves this process.
    ///
    /// No zeroization, consistently with the rest of the module: the drawn
    /// bytes are a stack `[u8; 64]` moved into the newtype, and an attacker
    /// who can read this process's memory can already decrypt its traffic, so
    /// scrubbing here would buy a guarantee nothing else in the module makes.
    ///
    /// # Errors
    ///
    /// [`EntropyError`] if the OS entropy source fails. It is not
    /// retried here and it is not a panic: on the platforms Eden supports
    /// this does not fail in practice, but "does not fail in practice" is not
    /// a reason to `unwrap` a syscall on the one path that decides whether a
    /// session is decryptable.
    pub fn random() -> Result<Self, EntropyError> {
        let mut bytes = [0u8; DH_VALUE_LEN];
        getrandom::fill(&mut bytes).map_err(EntropyError::from_os)?;
        Ok(Self::new(bytes))
    }
}

/// `Data3`'s high byte in a `GUID`'s memory layout (`Data1` u32, `Data2` u16,
/// `Data3` u16, all little-endian, then `Data4[8]`): its high nibble is the
/// RFC 4122 version.
const GUID_VERSION_BYTE: usize = 7;
/// `Data4[0]`: its top two bits are the RFC 4122 variant.
const GUID_VARIANT_BYTE: usize = 8;
/// Version 4 (random) in the version nibble.
const GUID_VERSION_4: u8 = 0x40;
/// The RFC 4122 variant, `10xx`.
const GUID_VARIANT_RFC4122: u8 = 0x80;

/// A fresh version-4 `Guid` from the OS CSPRNG, in the memory layout
/// `CoCreateGuid` writes and the client copies to the wire unchanged.
///
/// The client's system `Guid` (`CtoA 2`) is the OS GUID generator →
/// `CoCreateGuid`: 122 random bits with the version
/// and variant set. This is the same draw over [`PrivateExponent::random`]'s
/// one source.
///
/// # Errors
///
/// [`EntropyError`] if the OS entropy source fails.
pub fn random_v4_guid() -> Result<Guid, EntropyError> {
    let mut bytes = [0u8; Guid::LEN];
    getrandom::fill(&mut bytes).map_err(EntropyError::from_os)?;
    if let Some(byte) = bytes.get_mut(GUID_VERSION_BYTE) {
        *byte = (*byte & 0x0F) | GUID_VERSION_4;
    }
    if let Some(byte) = bytes.get_mut(GUID_VARIANT_BYTE) {
        *byte = (*byte & 0x3F) | GUID_VARIANT_RFC4122;
    }
    Ok(Guid::new(bytes))
}

redacted_newtype!(
    /// `S = B^r mod N`, truncated to the 20 least-significant bytes the client
    /// keeps.
    ///
    /// Not `pub`: it cannot be named, stored or returned outside this file.
    /// It is created by [`KeyExchange::start`] and consumed by
    /// [`KeyExchange::accept_server_mask`], and there is no third reader.
    struct SharedSecret([u8; SERVER_MASK_LEN]) as "DH shared secret"
);

redacted_newtype!(
    /// The 20-byte RC4 session key, *after* the whitening transform.
    ///
    /// Not `pub`, for the same reason as `SharedSecret`. Both directions are
    /// keyed from this one value; they differ only in
    /// keystream position.
    struct Rc4Key([u8; SERVER_MASK_LEN]) as "RC4 session key"
);

// ---------------------------------------------------------------------------
// The exchange
// ---------------------------------------------------------------------------

/// A key agreement in progress: the client public to send, and the shared
/// secret to key with once the server's mask arrives.
///
/// `Debug` is hand-written. A derived one would print the shared secret, which
/// together with the mask `E` — plaintext on the wire — *is* the session key.
pub struct KeyExchange {
    client_public: ClientPublic,
    shared_secret: SharedSecret,
}

impl fmt::Debug for KeyExchange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("KeyExchange { client_public: .., shared_secret: [redacted] }")
    }
}

impl KeyExchange {
    /// Runs the client half of the crypt start: the two modular powers that
    /// share the exponent `r`.
    ///
    /// `A = g^r mod N` is kept to be sent; `S = B^r mod N` is kept to be keyed
    /// from. **`S`, never `A`, keys the cipher**: the
    /// sent public is a *public* value, and keying from it would hand the
    /// session to anyone holding a packet capture. That is enforced
    /// structurally rather than by care — [`Self::accept_server_mask`] takes
    /// `self` by value and reads only `shared_secret`, and `ClientPublic`'s
    /// bytes are not reachable from it.
    pub fn start(params: &DhParams, exponent: &PrivateExponent) -> Self {
        let public = mod_exp(&params.generator, &exponent.0, &params.modulus);
        let secret = mod_exp(&params.server_public, &exponent.0, &params.modulus);

        // The client keeps the *first* 20 bytes of `S` -- the
        // least-significant ones, little-endian. A secret shorter than 20
        // bytes leaves the tail zero, which the fixed-width serialisation
        // reproduces exactly.
        let secret_le = limbs_to_le(&secret);
        let mut low = [0u8; SERVER_MASK_LEN];
        low.copy_from_slice(&secret_le[..SERVER_MASK_LEN]);

        Self {
            client_public: ClientPublic(limbs_to_le(&public)),
            shared_secret: SharedSecret::new(low),
        }
    }

    /// The client public `A` to put on the wire.
    pub const fn client_public(&self) -> &ClientPublic {
        &self.client_public
    }

    /// Consumes the exchange: derives the RC4 key from the server's 20-byte
    /// mask `E` and returns the two keyed ciphers.
    ///
    /// `rc4key = whiten(E XOR S[0..20])` (see
    /// [`crate::crypto`] for which of the two published whitenings is right).
    /// Taking `self` by value is the point: the exchange — and with it the
    /// shared secret — cannot be used twice or kept alongside the ciphers.
    pub fn accept_server_mask(self, mask: &[u8; SERVER_MASK_LEN]) -> SessionCiphers {
        let mut mixed = [0u8; SERVER_MASK_LEN];
        for (out, (mask_byte, secret_byte)) in mixed
            .iter_mut()
            .zip(mask.iter().zip(self.shared_secret.0.iter()))
        {
            *out = mask_byte ^ secret_byte;
        }
        SessionCiphers::new(&mixed)
    }
}

/// The link's two RC4 keystreams: one key, two independent states.
///
/// Both directions start from the *same* freshly-keyed state and diverge only
/// as each consumes keystream. From the server's key frame on, **every** byte
/// in either direction is enciphered, framing included.
///
/// `Debug` is hand-written: a keyed S-box is the expanded key.
pub struct SessionCiphers {
    send: Rc4,
    recv: Rc4,
}

impl fmt::Debug for SessionCiphers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionCiphers { send: [redacted], recv: [redacted] }")
    }
}

impl SessionCiphers {
    /// **The whitening happens here, inside the constructor**, over the
    /// `E XOR S[0..20]` material — never outside it.
    ///
    /// No unwhitened value can key a cipher. Headquarter factors
    /// `arc4_hash` out and calls it before a plain KSA — which leaves a
    /// constructor that takes any key and does not whiten, and a second caller
    /// who uses it gets a keystream wrong from byte 0 with no diagnostic.
    /// That is a trap not to
    /// inherit, and this signature is how it is not inherited: the only way to
    /// key a session is to hand over the pre-whitening material.
    fn new(mixed: &[u8; SERVER_MASK_LEN]) -> Self {
        let keyed = Rc4::new(&Rc4Key::new(whiten_rc4_key(mixed)));
        Self {
            send: keyed.clone(),
            recv: keyed,
        }
    }

    /// Enciphers `buf` in place with the `CtoA` keystream, and advances it.
    ///
    /// Not idempotent and not reorderable: RC4 is a stream cipher, so the
    /// caller must present outbound bytes exactly once, in wire order.
    pub fn encrypt_outbound(&mut self, buf: &mut [u8]) {
        self.send.apply(buf);
    }

    /// Deciphers `buf` in place with the `AtoC` keystream, and advances it.
    ///
    /// Same contract as [`Self::encrypt_outbound`], and the reason a resumable
    /// connection reader has to live in this module: its resumption point is
    /// this keystream position.
    pub fn decrypt_inbound(&mut self, buf: &mut [u8]) {
        self.recv.apply(buf);
    }
}

/// The **server's** half of the exchange, for `crate::mock` and nothing
/// else: `S = A^b mod N`, truncated to the 20 bytes both sides key from.
///
/// Compiled only under `cfg(test)` or the `mock-server` feature. The client
/// never computes this — it holds `r`, not `b` — so a production build has no
/// reason to contain it. It returns bare bytes rather than a `SharedSecret`
/// because the mock keys its RC4 with an **independent** implementation
/// (Headquarter's SHA-1-round `arc4_hash` form and its own textbook RC4), so
/// that a loopback round trip compares two keyings instead of running one
/// derivation twice.
///
/// `None` if `A` is 0 or not below `N`: a server would refuse such a public.
#[cfg(any(test, feature = "mock-server"))]
pub(crate) fn server_shared_secret(
    params: &DhParams,
    server_private_le: &[u8; DH_VALUE_LEN],
    client_public_le: &[u8; DH_VALUE_LEN],
) -> Option<[u8; SERVER_MASK_LEN]> {
    let client_public = limbs_from_le(client_public_le);
    if client_public == U512::ZERO || &client_public >= params.modulus.as_ref() {
        return None;
    }
    let secret = limbs_to_le(&mod_exp(&client_public, server_private_le, &params.modulus));
    let mut low = [0u8; SERVER_MASK_LEN];
    low.copy_from_slice(&secret[..SERVER_MASK_LEN]);
    Some(low)
}

// ---------------------------------------------------------------------------
// RC4
// ---------------------------------------------------------------------------

/// Textbook RC4, as the client uses it.
///
/// The KSA is `S[i] = i`,
/// `j += S[i] + key[i mod 20]`, swap; the PRGA is `i += 1`, `j += S[i]`, swap,
/// `out = in ^ S[(S[i] + S[j]) & 0xff]`. The key length in the KSA is **always
/// 20**, not the caller's: a shorter key is padded with zeros to 20 bytes. Eden
/// always passes 20 bytes.
///
/// Private, and `SessionCiphers` is the only constructor: an RC4 instance is
/// key-equivalent state, and there is no reason for one to exist outside a
/// keyed session.
#[derive(Clone)]
struct Rc4 {
    state: [u8; 256],
    i: u8,
    j: u8,
}

impl Rc4 {
    fn new(key: &Rc4Key) -> Self {
        let mut state = [0u8; 256];
        for (index, cell) in state.iter_mut().enumerate() {
            *cell = index as u8;
        }
        let mut j: u8 = 0;
        for index in 0..256usize {
            j = j
                .wrapping_add(state[index])
                .wrapping_add(key.0[index % SERVER_MASK_LEN]);
            state.swap(index, j as usize);
        }
        Self { state, i: 0, j: 0 }
    }

    fn apply(&mut self, buf: &mut [u8]) {
        for byte in buf.iter_mut() {
            self.i = self.i.wrapping_add(1);
            self.j = self.j.wrapping_add(self.state[self.i as usize]);
            self.state.swap(self.i as usize, self.j as usize);
            let index = self.state[self.i as usize].wrapping_add(self.state[self.j as usize]);
            *byte ^= self.state[index as usize];
        }
    }
}

/// The fixed whitening the client runs over the 20-byte key before the KSA.
///
/// Five 32-bit words, little-endian, transformed in place. This is one
/// unrolled SHA-1 compression round with SHA-1's constants folded in, which is
/// why the alternative published form (see the module docs) is written as five
/// SHA-1 rounds and computes the same five values.
///
/// `k[4] += d`, and `k[3]` takes the long expression; a test pins this.
fn whiten_rc4_key(key: &[u8; SERVER_MASK_LEN]) -> [u8; SERVER_MASK_LEN] {
    let mut words = [0u32; 5];
    for (word, chunk) in words.iter_mut().zip(key.as_chunks::<4>().0.iter()) {
        let mut buf = [0u8; 4];
        buf.copy_from_slice(chunk);
        *word = u32::from_le_bytes(buf);
    }
    let [k0, k1, k2, k3, k4] = words;

    let a = k0.wrapping_add(0x9FB4_98B3);
    let b = k1.wrapping_add(a.rotate_left(5)).wrapping_add(0x66B0_CD0D);
    let c = k2
        .wrapping_add((a & 0x2222_2222) ^ 0x7BF3_6AE2)
        .wrapping_add(b.rotate_left(5))
        .wrapping_add(0xF33D_5697);
    let d = a
        .rotate_right(2)
        .wrapping_add(k3)
        .wrapping_add(b ^ c ^ 0x7BF3_6AE2)
        .wrapping_add(0xA903_03AC);

    words[0] = k0.wrapping_add(0x1674_5230);
    words[1] = k1.wrapping_sub(0x6103_2548);
    words[2] = k2.wrapping_add(c);
    words[3] = k3
        .wrapping_add(k4)
        .wrapping_add(b)
        .wrapping_add(c ^ 0xC72D_9278)
        .wrapping_add(d.rotate_left(5))
        .wrapping_add(0x6ED9_EBA1);
    words[4] = k4.wrapping_add(d);

    let mut out = [0u8; SERVER_MASK_LEN];
    for (chunk, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(words.iter()) {
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    out
}

// ---------------------------------------------------------------------------
// 512-bit modular arithmetic
// ---------------------------------------------------------------------------
//
// The modexp is `crypto-bigint`'s: a primitive comes from a crate, while the
// protocol wiring (the DH parameters, the key derivation order, how the 20-byte
// key is formed) is Eden's.
//
// RC4 stays in-tree: ~30 lines, textbook, fully pinned by the protocol, and a
// deprecated-cipher crate would fight `cargo-deny`'s advisory gate. A
// hand-rolled modexp is where bugs bite: a wrong one passes every round-trip
// test.

/// 512 bits, fixed-width.
///
/// The group is fixed-width by construction — the blob's `modulus[64]` is not
/// a variable-length integer — so nothing here is generic over size, and
/// `U512` rather than `BoxedUint` is the type that says so.
type Limbs = U512;

fn limbs_from_le(bytes: &[u8; DH_VALUE_LEN]) -> Limbs {
    U512::from_le_slice(bytes)
}

fn limbs_to_le(value: &Limbs) -> [u8; DH_VALUE_LEN] {
    // `crypto-bigint 0.7` returns `EncodedUint<8>` here where 0.6 returned the
    // array directly. `Into` is the documented conversion and is a memcpy.
    value.to_le_bytes().into()
}

/// `base^exponent mod modulus`, for `base < modulus` and a 512-bit
/// little-endian exponent.
///
/// The modulus arrives as `Odd` rather than as a bare [`Limbs`] because
/// Montgomery reduction is undefined for an even one, and that precondition is
/// better carried by the type than by a doc comment somebody has to obey.
/// [`DhParams::new`] checks it, on the client's blob.
///
/// `MontyParams::new_vartime` is the variable-time constructor, chosen
/// deliberately: `N` is compiled into every client and is public, so there is
/// nothing to
/// protect in reducing modulo it. The exponent is the secret, and
/// `MontyForm::pow` is the operation that consumes it — a 4-bit-window ladder
/// whose table lookups go through `ConstChoice`. `pow` leaks its
/// `exponent_bits`, which the crate documents; it passes `U512::BITS`, a
/// constant, so what leaks is the width and not the value.
///
/// It is not a claim that Eden is hardened against a local timing observer, and
/// does not need to be: an attacker who can time this process can read `r` out
/// of its memory.
fn mod_exp(base: &Limbs, exponent: &[u8; DH_VALUE_LEN], modulus: &Odd<Limbs>) -> Limbs {
    let params = FixedMontyParams::new_vartime(*modulus);
    FixedMontyForm::new(base, &params)
        .pow(&U512::from_le_slice(exponent))
        .retrieve()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
//
// Everything below runs with **no server and no network**, which is the
// property that is load-bearing for the login path and which this
// module has to keep even though it is the one place a key exists.
//
// Three tests call `PrivateExponent::random`, which is a local syscall for OS
// entropy and not a dial-out. Nothing else here is
// non-deterministic: every asserted *value* comes from a fixed exponent.

#[cfg(test)]
mod tests;
