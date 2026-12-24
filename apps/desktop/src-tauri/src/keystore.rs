//! The PC's identity key in Windows Credential Manager (D-8), through keyring-core.
//!
//! The PKCS#8 key is stored as a generic credential of the current user. It is read into a
//! zeroizing buffer, handed to rustls, and never logged, written to files or sent over IPC.

use std::sync::Arc;

use keyring_core::{CredentialStore, Entry, Error};
use openlink_core::identity::{IdentityError, KeyStore};
use zeroize::Zeroizing;

const SERVICE: &str = "io.github.hellcatxyz.openlink";
const ACCOUNT: &str = "device-identity-v1";

/// Credential Manager entry holding the identity key.
pub struct CredentialManagerKeyStore {
    entry: Entry,
}

impl CredentialManagerKeyStore {
    /// Opens the entry. Fails if Credential Manager is unavailable.
    pub fn open() -> Result<Self, IdentityError> {
        let store: Arc<CredentialStore> = windows_native_keyring_store::Store::new()
            .map_err(|e| IdentityError::Storage(e.to_string()))?;
        let entry = Entry::new_in_store(&store, SERVICE, ACCOUNT)
            .map_err(|e| IdentityError::Storage(e.to_string()))?;
        Ok(Self { entry })
    }
}

impl KeyStore for CredentialManagerKeyStore {
    fn load(&self) -> Result<Option<Zeroizing<Vec<u8>>>, IdentityError> {
        match self.entry.get_secret() {
            Ok(secret) => Ok(Some(Zeroizing::new(secret))),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(IdentityError::Storage(error.to_string())),
        }
    }

    fn save(&self, pkcs8: &[u8]) -> Result<(), IdentityError> {
        self.entry
            .set_secret(pkcs8)
            .map_err(|e| IdentityError::Storage(e.to_string()))
    }
}
