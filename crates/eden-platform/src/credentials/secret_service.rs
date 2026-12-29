//! Linux: Eden's credential in the desktop keyring (GNOME Keyring, KDE
//! Wallet, `KeePassXC`...) through the freedesktop Secret Service on the
//! session bus (`secret-service`, its blocking API, over the `zbus` Eden
//! already speaks for notifications).
//!
//! Eden-original; no reference-project provenance.
//!
//! ONE item, labelled with the target (`Eden`), in the default collection,
//! found by Eden's own attributes (`secret_item`): never another program's
//! items. Its secret is the password as UTF-8; the account is an attribute.
//!
//! Every call runs on the caller's worker thread (`CredentialStore`): the
//! probe connects to the session bus and asks whether the keyring's name
//! has an owner or can be started (a locked keyring is storage), with the
//! bus timeout `notify::dbus` uses. A read or write on a locked keyring
//! makes the daemon show its unlock dialog, which waits on the user with no
//! time limit; the canceller closes Eden's bus connection, so the waiting
//! call ends as `Cancelled` (whether the daemon also closes its dialog then
//! is the daemon's) and the next call connects again.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use eden_core::Password;
use secret_service::EncryptionType;
use secret_service::blocking::{Collection, Item, SecretService};

use super::secret_item::{self, Failure};
use super::{Cancel, CredentialError, CredentialStore, StoredCredential};

/// How long a connect and each bus call (not a prompt) may take.
const BUS_WAIT: Duration = Duration::from_secs(2);
/// The secret's content type: the password as UTF-8.
const CONTENT_TYPE: &str = "text/plain";

/// The keyring under one Eden-owned target.
pub(super) struct SecretServiceStore {
    target: String,
    /// The session bus connection, made by the probe or the first call;
    /// shared with the canceller, which closes it.
    bus: Arc<Mutex<Option<zbus::Connection>>>,
}

impl std::fmt::Debug for SecretServiceStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretServiceStore { .. }")
    }
}

/// A `secret-service` error as Eden's failure.
fn failure(error: &secret_service::Error) -> Failure {
    use secret_service::Error as E;
    match error {
        E::Unavailable => Failure::Unavailable,
        E::Prompt | E::PromptDisconnected => Failure::Dismissed,
        E::NoResult => Failure::NoResult,
        _ => Failure::Other,
    }
}

/// A `secret-service` error as the store's error.
fn refused(error: &secret_service::Error) -> CredentialError {
    secret_item::error(failure(error), error.to_string())
}

impl SecretServiceStore {
    /// The store under `target` ([`super::TARGET`], or a test's own).
    pub(super) fn new(target: &str) -> Self {
        Self {
            target: target.to_owned(),
            bus: Arc::new(Mutex::new(None)),
        }
    }

    /// The session bus, connected now if it is not (or was closed).
    fn connection(&self) -> Result<zbus::Connection, CredentialError> {
        let mut bus = self.bus.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(connection) = bus.as_ref().filter(|c| !c.is_closed()) {
            return Ok(connection.clone());
        }
        let connection = zbus::block_on(
            zbus::connection::Builder::session()
                .method_timeout(BUS_WAIT)
                .build(),
        )
        .map_err(|_| CredentialError::NoStorage)?;
        *bus = Some(connection.clone());
        Ok(connection)
    }

    /// The keyring over Eden's connection, encrypted transfer.
    fn service<'a>(&self) -> Result<SecretService<'a>, CredentialError> {
        let connection = self.connection()?;
        SecretService::connect_with_existing(EncryptionType::Dh, connection)
            .map_err(|e| refused(&e))
    }

    /// Eden's items under the target.
    fn items<'a>(&self, collection: &'a Collection<'a>) -> Result<Vec<Item<'a>>, CredentialError> {
        let search: HashMap<&str, &str> = secret_item::search_attributes(&self.target)
            .into_iter()
            .collect();
        collection.search_items(search).map_err(|e| refused(&e))
    }
}

/// The collection Eden keeps its item in: the default one, else any.
fn collection<'a>(service: &'a SecretService<'a>) -> Result<Collection<'a>, secret_service::Error> {
    service
        .get_default_collection()
        .or_else(|_| service.get_any_collection())
}

impl CredentialStore for SecretServiceStore {
    fn has_storage(&self) -> bool {
        let Ok(connection) = self.connection() else {
            return false;
        };
        let Ok(name) = zbus::names::BusName::try_from(secret_item::SERVICE) else {
            return false;
        };
        zbus::block_on(async {
            let Ok(bus) = zbus::fdo::DBusProxy::new(&connection).await else {
                return false;
            };
            let owned = bus.name_has_owner(name).await.unwrap_or(false);
            let startable = if owned {
                Vec::new()
            } else {
                bus.list_activatable_names().await.unwrap_or_default()
            };
            secret_item::service_present(owned, startable.iter().map(|n| n.as_str()))
        })
    }

    fn canceller(&self) -> Option<Cancel> {
        let bus = Arc::clone(&self.bus);
        Some(Cancel::new(move || {
            let taken = bus.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(connection) = taken {
                // Off the caller's thread: closing waits for the socket.
                let _ = std::thread::Builder::new()
                    .name("credentials-cancel".to_owned())
                    .spawn(move || {
                        let _ = zbus::block_on(connection.close());
                    });
            }
        }))
    }

    fn read(&mut self) -> Result<Option<StoredCredential>, CredentialError> {
        let service = self.service()?;
        let collection = match collection(&service) {
            Ok(collection) => collection,
            Err(secret_service::Error::NoResult) => return Ok(None),
            Err(error) => return Err(refused(&error)),
        };
        let mut items = self.items(&collection)?;
        // Eden keeps one, the newest; any more are left-overs of a write that
        // stored its item and did not get to delete the old one.
        if items.len() > 1 {
            items.sort_by_cached_key(|i| std::cmp::Reverse(i.get_modified().unwrap_or(0)));
        }
        let Some((item, extra)) = items.split_first() else {
            return Ok(None);
        };
        for item in extra {
            let _ = item.delete();
        }
        item.ensure_unlocked().map_err(|e| refused(&e))?;
        let attributes = item.get_attributes().map_err(|e| refused(&e))?;
        let mut secret = item.get_secret().map_err(|e| refused(&e))?;
        let account = attributes.get(secret_item::ACCOUNT_KEY).map(String::as_str);
        let read = secret_item::decode(account, &mut secret);
        if read.is_none() {
            let _ = item.delete();
        }
        Ok(read)
    }

    fn write(&mut self, account: &str, password: &Password) -> Result<(), CredentialError> {
        let service = self.service()?;
        let collection = collection(&service).map_err(|e| refused(&e))?;
        collection.ensure_unlocked().map_err(|e| refused(&e))?;
        let old = self.items(&collection)?;
        let attributes: HashMap<&str, &str> = secret_item::item_attributes(&self.target, account)
            .into_iter()
            .collect();
        let new = collection
            .create_item(
                &self.target,
                attributes,
                password.opaque_on_wire().as_bytes_on_wire(),
                true,
                CONTENT_TYPE,
            )
            .map_err(|e| refused(&e))?;
        // One item: the old one goes whatever account it was for, but only
        // now that the new one is stored. The same account's item was
        // replaced in place. One that will not go is the next read's.
        for item in old.iter().filter(|item| **item != new) {
            let _ = item.delete();
        }
        Ok(())
    }

    fn delete(&mut self) -> Result<(), CredentialError> {
        let service = self.service()?;
        let collection = match collection(&service) {
            Ok(collection) => collection,
            Err(secret_service::Error::NoResult) => return Ok(()),
            Err(error) => return Err(refused(&error)),
        };
        for item in self.items(&collection)? {
            item.delete().map_err(|e| refused(&e))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::SecretServiceStore;
    use crate::credentials::CredentialStore;
    use eden_core::Password;

    #[test]
    #[ignore = "writes to this user's desktop keyring (may show its unlock dialog); run by hand"]
    fn the_keyring_store_round_trips_under_its_own_target() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let target = format!("Eden test {}-{nanos}", std::process::id());
        let mut store = SecretServiceStore::new(&target);
        assert!(store.has_storage(), "no keyring service on the session bus");
        store
            .write("a@example.invalid", &Password::new("pw-test".to_owned()))
            .expect("kept");
        let read = store.read().expect("read").expect("an entry");
        assert_eq!(read.account, "a@example.invalid");
        assert_eq!(
            read.password.opaque_on_wire().as_str_on_wire().ok(),
            Some("pw-test")
        );
        store.delete().expect("forgotten");
        assert!(store.read().expect("read").is_none());
    }
}
