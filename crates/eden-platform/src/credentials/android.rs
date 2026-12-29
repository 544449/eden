//! Android: Eden's credential sealed by a key in the Android Keystore, in
//! one file in the app's no-backup folder.
//!
//! Eden-original; no reference-project provenance.
//!
//! The key is AES-256-GCM, generated inside the Keystore under Eden's own
//! alias (`sealed_file::key_alias`) with no user-authentication requirement,
//! so it never leaves the Keystore (hardware-backed where the phone has it).
//! The sealed (account, password) is one file under
//! `Context.getNoBackupFilesDir()`, which Android never backs up or moves to
//! another device; never under the external data folder Eden uses for its
//! other files. A file that can never open again (the key gone after a restore
//! or reinstall, or a file Eden did not write) is nothing kept, and it is
//! deleted; any other failure is an error and the file stays.
//!
//! Only platform classes are called, through JNI (`crate::jni_env`), on the
//! caller's worker thread. The plaintext goes to Java as a byte array that is
//! filled with zeros after the cipher has run, never as a `String`; Eden's
//! own copies are zeroed too.

use std::path::PathBuf;

use eden_core::Password;
use jni::errors::Error as JniError;
use jni::objects::{JByteArray, JObject, JString, JValue};
use jni::{Env, jni_sig, jni_str};

use super::sealed_file;
use super::{CredentialError, CredentialStore, StoredCredential};
use crate::jni_env::{JavaError, with_context, with_env};

/// The Keystore provider's name.
const KEYSTORE: &str = "AndroidKeyStore";
/// The cipher: AES in GCM mode.
const CIPHER: &str = "AES/GCM/NoPadding";
/// `KeyProperties.PURPOSE_ENCRYPT | PURPOSE_DECRYPT`.
const PURPOSE_SEAL_AND_OPEN: i32 = 1 | 2;
/// `Cipher.ENCRYPT_MODE`.
const ENCRYPT_MODE: i32 = 1;
/// `Cipher.DECRYPT_MODE`.
const DECRYPT_MODE: i32 = 2;
/// The key's size in bits.
const KEY_BITS: i32 = 256;
/// The GCM tag's length in bits.
const TAG_BITS: i32 = 128;

/// The Keystore store under one Eden-owned target.
pub(super) struct AndroidStore {
    alias: String,
    file_name: String,
    /// The no-backup folder, asked of the system once.
    folder: Option<PathBuf>,
}

impl std::fmt::Debug for AndroidStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AndroidStore { .. }")
    }
}

/// A failed call into Java as the store's error: an exception's class only,
/// never its message.
impl From<JavaError> for CredentialError {
    fn from(error: JavaError) -> Self {
        match error {
            JavaError::Absent => Self::NoStorage,
            JavaError::Java(JniError::CaughtJavaException { name, .. }) => Self::Refused(name),
            JavaError::Java(error) => Self::Refused(error.to_string()),
        }
    }
}

/// A Java `String`.
fn string<'local>(env: &mut Env<'local>, text: &str) -> jni::errors::Result<JString<'local>> {
    env.new_string(text)
}

/// The Keystore, loaded.
fn keystore<'local>(env: &mut Env<'local>) -> jni::errors::Result<JObject<'local>> {
    let name = string(env, KEYSTORE)?;
    let store = env
        .call_static_method(
            jni_str!("java/security/KeyStore"),
            jni_str!("getInstance"),
            jni_sig!("(Ljava/lang/String;)Ljava/security/KeyStore;"),
            &[JValue::Object(name.as_ref())],
        )?
        .l()?;
    env.call_method(
        &store,
        jni_str!("load"),
        jni_sig!("(Ljava/security/KeyStore$LoadStoreParameter;)V"),
        &[JValue::Object(&JObject::null())],
    )?;
    Ok(store)
}

/// Eden's key, if the Keystore holds it.
fn key<'local>(env: &mut Env<'local>, alias: &str) -> jni::errors::Result<JObject<'local>> {
    let store = keystore(env)?;
    let alias = string(env, alias)?;
    env.call_method(
        &store,
        jni_str!("getKey"),
        jni_sig!("(Ljava/lang/String;[C)Ljava/security/Key;"),
        &[
            JValue::Object(alias.as_ref()),
            JValue::Object(&JObject::null()),
        ],
    )?
    .l()
}

/// A one-element `String[]`.
fn one_string<'local>(env: &mut Env<'local>, text: &str) -> jni::errors::Result<JObject<'local>> {
    let item = string(env, text)?;
    let array = env.new_object_array(1, jni_str!("java/lang/String"), &JObject::null())?;
    array.set_element(env, 0, &item)?;
    Ok(array.into())
}

/// Eden's key, generated in the Keystore when it is not there yet.
fn key_or_new<'local>(env: &mut Env<'local>, alias: &str) -> jni::errors::Result<JObject<'local>> {
    let found = key(env, alias)?;
    if !found.is_null() {
        return Ok(found);
    }
    let name = string(env, alias)?;
    let builder = env.new_object(
        jni_str!("android/security/keystore/KeyGenParameterSpec$Builder"),
        jni_sig!("(Ljava/lang/String;I)V"),
        &[
            JValue::Object(name.as_ref()),
            JValue::Int(PURPOSE_SEAL_AND_OPEN),
        ],
    )?;
    let modes = one_string(env, "GCM")?;
    env.call_method(
        &builder,
        jni_str!("setBlockModes"),
        jni_sig!("([Ljava/lang/String;)Landroid/security/keystore/KeyGenParameterSpec$Builder;"),
        &[JValue::Object(&modes)],
    )?;
    let paddings = one_string(env, "NoPadding")?;
    env.call_method(
        &builder,
        jni_str!("setEncryptionPaddings"),
        jni_sig!("([Ljava/lang/String;)Landroid/security/keystore/KeyGenParameterSpec$Builder;"),
        &[JValue::Object(&paddings)],
    )?;
    env.call_method(
        &builder,
        jni_str!("setKeySize"),
        jni_sig!("(I)Landroid/security/keystore/KeyGenParameterSpec$Builder;"),
        &[JValue::Int(KEY_BITS)],
    )?;
    let spec = env
        .call_method(
            &builder,
            jni_str!("build"),
            jni_sig!("()Landroid/security/keystore/KeyGenParameterSpec;"),
            &[],
        )?
        .l()?;
    let algorithm = string(env, "AES")?;
    let provider = string(env, KEYSTORE)?;
    let generator = env
        .call_static_method(
            jni_str!("javax/crypto/KeyGenerator"),
            jni_str!("getInstance"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Ljavax/crypto/KeyGenerator;"),
            &[
                JValue::Object(algorithm.as_ref()),
                JValue::Object(provider.as_ref()),
            ],
        )?
        .l()?;
    env.call_method(
        &generator,
        jni_str!("init"),
        jni_sig!("(Ljava/security/spec/AlgorithmParameterSpec;)V"),
        &[JValue::Object(&spec)],
    )?;
    env.call_method(
        &generator,
        jni_str!("generateKey"),
        jni_sig!("()Ljavax/crypto/SecretKey;"),
        &[],
    )?
    .l()
}

/// The cipher, not yet set up.
fn cipher<'local>(env: &mut Env<'local>) -> jni::errors::Result<JObject<'local>> {
    let name = string(env, CIPHER)?;
    env.call_static_method(
        jni_str!("javax/crypto/Cipher"),
        jni_str!("getInstance"),
        jni_sig!("(Ljava/lang/String;)Ljavax/crypto/Cipher;"),
        &[JValue::Object(name.as_ref())],
    )?
    .l()
}

/// `bytes` through the set-up `cipher`'s `doFinal`; the Java copy of
/// `bytes` is filled with zeros afterwards, whatever the outcome.
fn run_cipher(
    env: &mut Env<'_>,
    cipher: &JObject<'_>,
    bytes: &[u8],
) -> jni::errors::Result<Vec<u8>> {
    let input = env.byte_array_from_slice(bytes)?;
    let output = env
        .call_method(
            cipher,
            jni_str!("doFinal"),
            jni_sig!("([B)[B"),
            &[JValue::Object(input.as_ref())],
        )
        .and_then(|out| out.l());
    // A refused `doFinal` (a bad tag) leaves its exception pending: caught
    // here, so the input can still be wiped; the error is returned below.
    let output = output.map_err(|error| env.exception_catch().err().unwrap_or(error));
    // The plaintext (or the sealed text) leaves no copy in the Java heap.
    let wiped = env.call_static_method(
        jni_str!("java/util/Arrays"),
        jni_str!("fill"),
        jni_sig!("([BB)V"),
        &[JValue::Object(input.as_ref()), JValue::Byte(0)],
    );
    let output = output?;
    wiped?;
    let output = env.cast_local::<JByteArray<'_>>(output)?;
    let bytes = env.convert_byte_array(&output)?;
    env.call_static_method(
        jni_str!("java/util/Arrays"),
        jni_str!("fill"),
        jni_sig!("([BB)V"),
        &[JValue::Object(output.as_ref()), JValue::Byte(0)],
    )?;
    Ok(bytes)
}

/// `plain` sealed under Eden's key (made if missing): the nonce and the
/// sealed bytes.
fn seal(env: &mut Env<'_>, alias: &str, plain: &[u8]) -> jni::errors::Result<(Vec<u8>, Vec<u8>)> {
    let key = key_or_new(env, alias)?;
    let cipher = cipher(env)?;
    env.call_method(
        &cipher,
        jni_str!("init"),
        jni_sig!("(ILjava/security/Key;)V"),
        &[JValue::Int(ENCRYPT_MODE), JValue::Object(&key)],
    )?;
    let nonce = env
        .call_method(&cipher, jni_str!("getIV"), jni_sig!("()[B"), &[])?
        .l()?;
    let nonce = env.cast_local::<JByteArray<'_>>(nonce)?;
    let nonce = env.convert_byte_array(&nonce)?;
    let sealed = run_cipher(env, &cipher, plain)?;
    Ok((nonce, sealed))
}

/// The sealed bytes opened with Eden's key; `Ok(None)` when the key is gone.
fn open(
    env: &mut Env<'_>,
    alias: &str,
    nonce: &[u8],
    sealed: &[u8],
) -> jni::errors::Result<Option<Vec<u8>>> {
    let key = key(env, alias)?;
    if key.is_null() {
        return Ok(None);
    }
    let cipher = cipher(env)?;
    let nonce = env.byte_array_from_slice(nonce)?;
    let spec = env.new_object(
        jni_str!("javax/crypto/spec/GCMParameterSpec"),
        jni_sig!("(I[B)V"),
        &[JValue::Int(TAG_BITS), JValue::Object(nonce.as_ref())],
    )?;
    env.call_method(
        &cipher,
        jni_str!("init"),
        jni_sig!("(ILjava/security/Key;Ljava/security/spec/AlgorithmParameterSpec;)V"),
        &[
            JValue::Int(DECRYPT_MODE),
            JValue::Object(&key),
            JValue::Object(&spec),
        ],
    )?;
    run_cipher(env, &cipher, sealed).map(Some)
}

impl AndroidStore {
    /// The store under `target` ([`super::TARGET`], or a test's own).
    pub(super) fn new(target: &str) -> Self {
        Self {
            alias: sealed_file::key_alias(target),
            file_name: sealed_file::file_name(target),
            folder: None,
        }
    }

    /// The credential file's path: the app's no-backup folder.
    fn path(&mut self) -> Result<PathBuf, CredentialError> {
        if let Some(folder) = self.folder.as_ref() {
            return Ok(folder.join(&self.file_name));
        }
        let folder: String = with_context(|env, context| {
            let dir = env
                .call_method(
                    context,
                    jni_str!("getNoBackupFilesDir"),
                    jni_sig!("()Ljava/io/File;"),
                    &[],
                )?
                .l()?;
            let path = env
                .call_method(
                    &dir,
                    jni_str!("getAbsolutePath"),
                    jni_sig!("()Ljava/lang/String;"),
                    &[],
                )?
                .l()?;
            let path = env.cast_local::<JString<'_>>(path)?;
            Ok(String::from(path.mutf8_chars(env)?))
        })?;
        let folder = PathBuf::from(folder);
        let path = folder.join(&self.file_name);
        self.folder = Some(folder);
        Ok(path)
    }

    /// Deletes the file, best effort (a file that does not open).
    fn drop_file(&mut self) {
        if let Ok(path) = self.path() {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl CredentialStore for AndroidStore {
    fn has_storage(&self) -> bool {
        with_env(|env| keystore(env).map(|_| ())).is_ok()
    }

    fn read(&mut self) -> Result<Option<StoredCredential>, CredentialError> {
        let path = self.path()?;
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(CredentialError::Refused(error.kind().to_string())),
        };
        let Some((nonce, sealed)) = sealed_file::split_file(&bytes) else {
            self.drop_file();
            return Ok(None);
        };
        let alias = self.alias.clone();
        // Nothing is kept once the key is gone or the tag is refused; after
        // any other failure the file stays for the next read.
        let opened = match with_env(|env| open(env, &alias, nonce, sealed)) {
            Err(JavaError::Java(JniError::CaughtJavaException { name, .. }))
                if sealed_file::refused_for_good(&name) =>
            {
                None
            }
            opened => opened?,
        };
        let Some(mut plain) = opened else {
            self.drop_file();
            return Ok(None);
        };
        let read = sealed_file::credential(&mut plain);
        if read.is_none() {
            self.drop_file();
        }
        Ok(read)
    }

    fn write(&mut self, account: &str, password: &Password) -> Result<(), CredentialError> {
        let path = self.path()?;
        let Some(mut plain) = sealed_file::plaintext(account, password) else {
            return Err(CredentialError::Refused(
                "not a credential to keep".to_owned(),
            ));
        };
        let alias = self.alias.clone();
        let sealed = with_env(|env| seal(env, &alias, &plain));
        plain.fill(0);
        std::hint::black_box(&plain);
        let (nonce, sealed) = sealed?;
        let bytes = sealed_file::file_bytes(&nonce, &sealed)
            .ok_or_else(|| CredentialError::Refused("nonce too long".to_owned()))?;
        // Written whole beside it, then moved over it.
        let partial = path.with_extension("partial");
        std::fs::write(&partial, &bytes)
            .and_then(|()| std::fs::rename(&partial, &path))
            .map_err(|error| CredentialError::Refused(error.kind().to_string()))
    }

    fn delete(&mut self) -> Result<(), CredentialError> {
        let path = self.path()?;
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(CredentialError::Refused(error.kind().to_string())),
        }
        let alias = self.alias.clone();
        with_env(|env| {
            let store = keystore(env)?;
            let alias = string(env, &alias)?;
            env.call_method(
                &store,
                jni_str!("deleteEntry"),
                jni_sig!("(Ljava/lang/String;)V"),
                &[JValue::Object(alias.as_ref())],
            )
            .map(drop)
        })
        .map_err(CredentialError::from)
    }
}
