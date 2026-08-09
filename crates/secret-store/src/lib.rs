use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use thiserror::Error;

const MAX_COMPONENT_CHARS: usize = 128;
const MAX_SECRET_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct SecretReference {
    pub namespace: String,
    pub account: String,
    pub name: String,
}

impl SecretReference {
    /// Creates and validates a secret reference.
    ///
    /// # Errors
    ///
    /// Returns an error when any reference component is empty, too long, or
    /// contains a control character or path separator.
    pub fn new(
        namespace: impl Into<String>,
        account: impl Into<String>,
        name: impl Into<String>,
    ) -> Result<Self, SecretStoreError> {
        let reference = Self {
            namespace: namespace.into(),
            account: account.into(),
            name: name.into(),
        };
        reference.validate()?;
        Ok(reference)
    }

    /// Validates every component of this secret reference.
    ///
    /// # Errors
    ///
    /// Returns an error when any component is empty, too long, or contains a
    /// control character or path separator.
    pub fn validate(&self) -> Result<(), SecretStoreError> {
        validate_component("namespace", &self.namespace)?;
        validate_component("account", &self.account)?;
        validate_component("name", &self.name)?;
        Ok(())
    }

    /// Returns the validated, slash-delimited storage key.
    ///
    /// # Errors
    ///
    /// Returns an error when any reference component is invalid.
    pub fn storage_key(&self) -> Result<String, SecretStoreError> {
        self.validate()?;
        Ok(format!("{}/{}/{}", self.namespace, self.account, self.name))
    }
}

pub struct SecretValue {
    bytes: Box<[u8]>,
}

impl SecretValue {
    /// Creates a secret value from owned bytes.
    ///
    /// # Errors
    ///
    /// Returns [`SecretStoreError::EmptySecret`] when `bytes` is empty, or
    /// [`SecretStoreError::SecretTooLarge`] when it exceeds the supported size.
    pub fn from_bytes(bytes: impl Into<Vec<u8>>) -> Result<Self, SecretStoreError> {
        let bytes = bytes.into();
        if bytes.is_empty() {
            return Err(SecretStoreError::EmptySecret);
        }
        if bytes.len() > MAX_SECRET_BYTES {
            return Err(SecretStoreError::SecretTooLarge {
                maximum: MAX_SECRET_BYTES,
                received: bytes.len(),
            });
        }
        Ok(Self {
            bytes: bytes.into_boxed_slice(),
        })
    }

    /// Creates a secret value from UTF-8 text.
    ///
    /// # Errors
    ///
    /// Returns [`SecretStoreError::EmptySecret`] when `value` is empty, or
    /// [`SecretStoreError::SecretTooLarge`] when its UTF-8 representation
    /// exceeds the supported size.
    pub fn from_utf8(value: impl Into<String>) -> Result<Self, SecretStoreError> {
        Self::from_bytes(value.into().into_bytes())
    }

    #[must_use]
    pub fn expose(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    fn duplicate(&self) -> Self {
        Self {
            bytes: self.bytes.to_vec().into_boxed_slice(),
        }
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SecretValue")
            .field("bytes", &"[REDACTED]")
            .field("length", &self.bytes.len())
            .finish()
    }
}

impl Drop for SecretValue {
    fn drop(&mut self) {
        self.bytes.fill(0);
        let _ = std::hint::black_box(&self.bytes);
    }
}

pub trait SecretStore: Send + Sync {
    fn backend_id(&self) -> &'static str;

    /// Stores `secret` under `reference`.
    ///
    /// # Errors
    ///
    /// Returns an error when the reference is invalid or the backend cannot
    /// complete the operation.
    fn put(&self, reference: &SecretReference, secret: SecretValue) -> Result<(), SecretStoreError>;

    /// Retrieves the secret stored under `reference`, if present.
    ///
    /// # Errors
    ///
    /// Returns an error when the reference is invalid or the backend cannot
    /// complete the operation.
    fn get(&self, reference: &SecretReference) -> Result<Option<SecretValue>, SecretStoreError>;

    /// Deletes the secret stored under `reference`.
    ///
    /// # Errors
    ///
    /// Returns an error when the reference is invalid or the backend cannot
    /// complete the operation.
    fn delete(&self, reference: &SecretReference) -> Result<bool, SecretStoreError>;
}

#[derive(Default, Clone)]
pub struct MemorySecretStore {
    secrets: Arc<RwLock<HashMap<SecretReference, SecretValue>>>,
}

impl MemorySecretStore {
    #[must_use]
    pub fn len(&self) -> usize {
        self.secrets.read().len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.secrets.read().is_empty()
    }
}

impl SecretStore for MemorySecretStore {
    fn backend_id(&self) -> &'static str {
        "memory-test"
    }

    fn put(&self, reference: &SecretReference, secret: SecretValue) -> Result<(), SecretStoreError> {
        reference.validate()?;
        self.secrets.write().insert(reference.clone(), secret);
        Ok(())
    }

    fn get(&self, reference: &SecretReference) -> Result<Option<SecretValue>, SecretStoreError> {
        reference.validate()?;
        Ok(self.secrets.read().get(reference).map(SecretValue::duplicate))
    }

    fn delete(&self, reference: &SecretReference) -> Result<bool, SecretStoreError> {
        reference.validate()?;
        Ok(self.secrets.write().remove(reference).is_some())
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct UnavailableSecretStore;

impl SecretStore for UnavailableSecretStore {
    fn backend_id(&self) -> &'static str {
        "unavailable"
    }

    fn put(&self, _reference: &SecretReference, _secret: SecretValue) -> Result<(), SecretStoreError> {
        Err(SecretStoreError::BackendUnavailable)
    }

    fn get(&self, _reference: &SecretReference) -> Result<Option<SecretValue>, SecretStoreError> {
        Err(SecretStoreError::BackendUnavailable)
    }

    fn delete(&self, _reference: &SecretReference) -> Result<bool, SecretStoreError> {
        Err(SecretStoreError::BackendUnavailable)
    }
}

fn validate_component(field: &'static str, value: &str) -> Result<(), SecretStoreError> {
    if value.trim().is_empty() {
        return Err(SecretStoreError::EmptyReferenceComponent(field));
    }
    let count = value.chars().count();
    if count > MAX_COMPONENT_CHARS {
        return Err(SecretStoreError::ReferenceComponentTooLong {
            field,
            maximum: MAX_COMPONENT_CHARS,
            received: count,
        });
    }
    if value.chars().any(char::is_control) || value.contains('/') || value.contains('\\') {
        return Err(SecretStoreError::InvalidReferenceComponent(field));
    }
    Ok(())
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SecretStoreError {
    #[error("secret reference {0} must not be empty")]
    EmptyReferenceComponent(&'static str),
    #[error("secret reference {field} is too long: maximum {maximum}, received {received}")]
    ReferenceComponentTooLong {
        field: &'static str,
        maximum: usize,
        received: usize,
    },
    #[error("secret reference {0} contains a control character or path separator")]
    InvalidReferenceComponent(&'static str),
    #[error("secret value must not be empty")]
    EmptySecret,
    #[error("secret value is too large: maximum {maximum} bytes, received {received}")]
    SecretTooLarge { maximum: usize, received: usize },
    #[error("the operating-system secret backend is unavailable")]
    BackendUnavailable,
    #[error("secret backend operation failed: {0}")]
    Backend(String),
}

#[cfg(test)]
mod tests {
    use super::{
        MemorySecretStore, SecretReference, SecretStore, SecretStoreError, SecretValue,
        UnavailableSecretStore,
    };

    #[test]
    fn reference_rejects_path_like_components() {
        assert!(matches!(
            SecretReference::new("atlas", "pcloud", "../token"),
            Err(SecretStoreError::InvalidReferenceComponent("name"))
        ));
    }

    #[test]
    fn storage_key_revalidates_deserialized_references() {
        let invalid = SecretReference {
            namespace: "atlas".to_owned(),
            account: "pcloud".to_owned(),
            name: "../token".to_owned(),
        };
        assert!(matches!(
            invalid.storage_key(),
            Err(SecretStoreError::InvalidReferenceComponent("name"))
        ));
    }

    #[test]
    fn debug_output_never_contains_secret_bytes() -> Result<(), SecretStoreError> {
        let secret = SecretValue::from_utf8("super-secret-token")?;
        let debug = format!("{secret:?}");
        assert!(!debug.contains("super-secret-token"));
        assert!(debug.contains("REDACTED"));
        Ok(())
    }

    #[test]
    fn memory_store_round_trips_and_deletes() -> Result<(), SecretStoreError> {
        let store = MemorySecretStore::default();
        let reference = SecretReference::new("atlas", "pcloud-user", "oauth-token")?;
        store.put(&reference, SecretValue::from_utf8("token")?)?;
        assert_eq!(
            store.get(&reference)?.map(|secret| secret.expose().to_vec()),
            Some(b"token".to_vec())
        );
        assert_eq!(store.len(), 1);
        assert!(store.delete(&reference)?);
        assert!(store.get(&reference)?.is_none());
        assert!(!store.delete(&reference)?);
        Ok(())
    }

    #[test]
    fn unavailable_backend_fails_closed() -> Result<(), SecretStoreError> {
        let store = UnavailableSecretStore;
        let reference = SecretReference::new("atlas", "pcloud-user", "oauth-token")?;
        assert!(matches!(
            store.get(&reference),
            Err(SecretStoreError::BackendUnavailable)
        ));
        Ok(())
    }
}
