//! Windows: Credential Manager. One generic credential, persisted for this
//! user on this machine; the password is its blob as UTF-16 without a
//! terminator.

use eden_core::Password;
use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
use windows_sys::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};

use super::{CredentialError, CredentialStore, StoredCredential};

/// The longest user name read back, in UTF-16 units (the store's own limit
/// is 513 with the terminator).
const MAX_USER_UNITS: usize = 513;

/// `s` as UTF-16 with a terminator.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Zeroes `bytes`; `black_box` keeps the writes from being elided.
fn wipe(bytes: &mut [u8]) {
    bytes.fill(0);
    std::hint::black_box(bytes);
}

/// The credential named `target` in Credential Manager.
pub(super) struct WindowsStore {
    target: Vec<u16>,
}

impl WindowsStore {
    pub(super) fn new(target: &str) -> Self {
        Self {
            target: wide(target),
        }
    }
}

impl CredentialStore for WindowsStore {
    fn has_storage(&self) -> bool {
        true
    }

    fn read(&mut self) -> Result<Option<StoredCredential>, CredentialError> {
        let mut found: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `target` is NUL-terminated; `found` receives an allocation
        // the store owns, freed below with `CredFree`.
        let ok = unsafe { CredReadW(self.target.as_ptr(), CRED_TYPE_GENERIC, 0, &raw mut found) };
        if ok == 0 || found.is_null() {
            // SAFETY: no precondition.
            let error = unsafe { GetLastError() };
            return if error == ERROR_NOT_FOUND {
                Ok(None)
            } else {
                Err(CredentialError::Refused(format!("read error {error}")))
            };
        }
        // SAFETY: `found` points at a valid `CREDENTIALW` until `CredFree`.
        let cred = unsafe { &*found };
        let size = usize::try_from(cred.CredentialBlobSize).unwrap_or(0);
        let password = if size == 0 || !size.is_multiple_of(2) || cred.CredentialBlob.is_null() {
            None
        } else {
            // SAFETY: the blob holds `CredentialBlobSize` bytes until `CredFree`.
            let blob = unsafe { std::slice::from_raw_parts_mut(cred.CredentialBlob, size) };
            let units: Vec<u16> = blob
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&pair| u16::from_le_bytes(pair))
                .collect();
            wipe(blob);
            let text = String::from_utf16(&units).ok();
            let mut units = units;
            units.fill(0);
            std::hint::black_box(&units);
            text
        };
        let mut user = Vec::new();
        if !cred.UserName.is_null() {
            for i in 0..MAX_USER_UNITS {
                // SAFETY: `UserName` is NUL-terminated within the store's limit.
                let unit = unsafe { *cred.UserName.add(i) };
                if unit == 0 {
                    break;
                }
                user.push(unit);
            }
        }
        // SAFETY: `found` came from `CredReadW` and is freed once.
        unsafe { CredFree(found.cast_const().cast()) };
        let read = password
            .zip(String::from_utf16(&user).ok())
            .map(|(password, account)| StoredCredential {
                account,
                password: Password::new(password),
            });
        // An entry that does not decode is nothing kept; it goes (best effort).
        if read.is_none() {
            let _ = self.delete();
        }
        Ok(read)
    }

    fn write(&mut self, account: &str, password: &Password) -> Result<(), CredentialError> {
        let text = password
            .opaque_on_wire()
            .as_str_on_wire()
            .map_err(|_| CredentialError::Refused("not UTF-8".to_owned()))?;
        let mut blob: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut target = self.target.clone();
        let mut user = wide(account);
        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            UserName: user.as_mut_ptr(),
            CredentialBlobSize: u32::try_from(blob.len()).unwrap_or(u32::MAX),
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..CREDENTIALW::default()
        };
        // SAFETY: every pointer in `cred` is valid for the call.
        let ok = unsafe { CredWriteW(&raw const cred, 0) };
        // SAFETY: no precondition.
        let error = (ok == 0).then(|| unsafe { GetLastError() });
        wipe(&mut blob);
        match error {
            None => Ok(()),
            Some(error) => Err(CredentialError::Refused(format!("write error {error}"))),
        }
    }

    fn delete(&mut self) -> Result<(), CredentialError> {
        // SAFETY: `target` is NUL-terminated.
        let ok = unsafe { CredDeleteW(self.target.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok != 0 {
            return Ok(());
        }
        // SAFETY: no precondition.
        let error = unsafe { GetLastError() };
        if error == ERROR_NOT_FOUND {
            Ok(())
        } else {
            Err(CredentialError::Refused(format!("delete error {error}")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::WindowsStore;
    use crate::credentials::CredentialStore;
    use eden_core::Password;

    /// The real store: a write reads back (account and password), and a
    /// delete forgets it. Its own target name, deleted at the end.
    #[test]
    #[ignore = "writes to this user's Windows Credential Manager; run by hand"]
    fn the_windows_store_round_trips_under_its_own_target() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let target = format!("Eden test {}-{nanos}", std::process::id());
        let mut store = WindowsStore::new(&target);
        store
            .write(
                "tester@example.invalid",
                &Password::new("round-trip".to_owned()),
            )
            .expect("written");
        let read = store.read().expect("read").expect("kept");
        let same = read
            .password
            .opaque_on_wire()
            .as_str_on_wire()
            .is_ok_and(|p| p == "round-trip");
        store.delete().expect("deleted");
        assert!(same, "the password reads back");
        assert_eq!(read.account, "tester@example.invalid");
        assert!(store.read().expect("read").is_none(), "gone");
    }
}
