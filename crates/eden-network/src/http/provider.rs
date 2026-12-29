//! Which crypto backs TLS and [`crate::digest::sha256`]: graviola, or on a
//! CPU graviola cannot run on, `ring` (rustls's own `ring` provider).
//!
//! graviola needs CPU features (on x86-64 among others AES-NI, ADX and AVX2;
//! on aarch64 the crypto extensions) and stops the process on a CPU without
//! them at its first use. [`backend`] asks graviola itself
//! (`graviola::util::is_cpu_supported`) once, before any TLS or hash, on every
//! architecture, and logs its pick at info. `ring` runs on any CPU.
//!
//! Eden-original.

use std::sync::OnceLock;

/// The crypto behind TLS and SHA-256.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// graviola.
    Graviola,
    /// `ring`.
    Ring,
}

impl Backend {
    /// The backend for a CPU graviola does (`true`) or does not run on.
    #[must_use]
    pub const fn for_cpu(graviola_runs: bool) -> Self {
        if graviola_runs {
            Self::Graviola
        } else {
            Self::Ring
        }
    }

    /// Its rustls provider. Both offer TLS 1.2 and 1.3.
    #[must_use]
    #[allow(
        deprecated,
        reason = "rustls marks its ring provider deprecated for lacking post-quantum key \
                  exchange; it is the fallback for CPUs graviola cannot run on"
    )]
    pub fn tls(self) -> rustls::crypto::CryptoProvider {
        match self {
            Self::Graviola => rustls_graviola::default_provider(),
            Self::Ring => rustls::crypto::ring::default_provider(),
        }
    }
}

static BACKEND: OnceLock<Backend> = OnceLock::new();

/// This process's backend, chosen once by graviola's own CPU check and
/// logged at info.
pub fn backend() -> Backend {
    *BACKEND.get_or_init(|| {
        let backend = Backend::for_cpu(graviola::util::is_cpu_supported());
        match backend {
            Backend::Graviola => tracing::info!("crypto: graviola (the CPU has its features)"),
            Backend::Ring => {
                tracing::info!("crypto: the fallback (ring): this CPU lacks what graviola needs");
            }
        }
        backend
    })
}

#[cfg(test)]
mod tests;
