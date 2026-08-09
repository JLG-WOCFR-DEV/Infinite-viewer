use std::path::{Component, Path, PathBuf};

use atlas_delivery_core::{
    ConflictPolicy, DeliveryProvider, ProviderCapabilities, RemoteObject, ShareLink, ShareOptions,
    UploadRequest,
};
use atlas_secret_store::SecretReference;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

const US_API_HOST: &str = "api.pcloud.com";
const EUROPE_API_HOST: &str = "eapi.pcloud.com";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PCloudApiHost {
    UnitedStates,
    Europe,
}

impl PCloudApiHost {
    /// Resolves the pCloud API region returned by an OAuth redirect.
    ///
    /// # Errors
    ///
    /// Returns [`PCloudError::UntrustedApiHostname`] when `hostname` is not one
    /// of pCloud's allowlisted API hosts.
    pub fn from_oauth_hostname(hostname: &str) -> Result<Self, PCloudError> {
        match hostname.trim().to_ascii_lowercase().as_str() {
            US_API_HOST => Ok(Self::UnitedStates),
            EUROPE_API_HOST => Ok(Self::Europe),
            _ => Err(PCloudError::UntrustedApiHostname(hostname.to_owned())),
        }
    }

    #[must_use]
    pub const fn hostname(self) -> &'static str {
        match self {
            Self::UnitedStates => US_API_HOST,
            Self::Europe => EUROPE_API_HOST,
        }
    }

    #[must_use]
    pub fn method_url(self, method: &str) -> String {
        format!("https://{}/{method}", self.hostname())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PCloudAccount {
    pub account_id: String,
    pub user_id: u64,
    pub api_host: PCloudApiHost,
    pub oauth_token_reference: SecretReference,
}

impl PCloudAccount {
    /// Creates an account from the validated values returned by OAuth.
    ///
    /// # Errors
    ///
    /// Returns an error when the account identifier is empty, the OAuth host is
    /// not allowlisted, or the token reference is invalid.
    pub fn from_oauth_redirect(
        account_id: impl Into<String>,
        user_id: u64,
        hostname: &str,
        oauth_token_reference: SecretReference,
    ) -> Result<Self, PCloudError> {
        let account_id = account_id.into();
        if account_id.trim().is_empty() {
            return Err(PCloudError::EmptyAccountId);
        }
        oauth_token_reference.validate()?;
        Ok(Self {
            account_id,
            user_id,
            api_host: PCloudApiHost::from_oauth_hostname(hostname)?,
            oauth_token_reference,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum PCloudFolderTarget {
    Root,
    FolderId { folder_id: u64 },
    ResolvePath { absolute_path: String },
}

impl PCloudFolderTarget {
    /// Converts a delivery folder into a pCloud folder target.
    ///
    /// # Errors
    ///
    /// Returns [`PCloudError::InvalidRemoteFolder`] when `folder` contains an
    /// absolute path, parent traversal, control character, or backslash.
    pub fn from_delivery_folder(folder: &str) -> Result<Self, PCloudError> {
        let relative = validate_relative_folder(folder)?;
        if relative.as_os_str().is_empty() {
            return Ok(Self::Root);
        }
        let portable = relative
            .components()
            .filter_map(|component| match component {
                Component::Normal(segment) => Some(segment.to_string_lossy()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("/");
        Ok(Self::ResolvePath {
            absolute_path: format!("/{portable}"),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PCloudUploadPlan {
    pub endpoint: String,
    pub bearer_token_reference: SecretReference,
    pub folder: PCloudFolderTarget,
    pub local_path: PathBuf,
    pub file_name: String,
    pub content_length: u64,
    pub progress_hash: String,
    pub no_partial: bool,
    pub rename_if_exists: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PCloudPublicLinkPlan {
    pub endpoint: String,
    pub bearer_token_reference: SecretReference,
    pub file_id: u64,
    pub expires_at_ms: Option<i64>,
    pub password_reference: Option<SecretReference>,
    pub maximum_downloads: Option<u64>,
    pub request_short_link: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PCloudDeletePublicLinkPlan {
    pub endpoint: String,
    pub bearer_token_reference: SecretReference,
    pub link_id: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PCloudDeleteFilePlan {
    pub endpoint: String,
    pub bearer_token_reference: SecretReference,
    pub file_id: u64,
}

#[derive(Debug, Clone)]
pub struct PCloudProvider {
    account: PCloudAccount,
}

impl PCloudProvider {
    #[must_use]
    pub const fn account(&self) -> &PCloudAccount {
        &self.account
    }

    /// Creates a provider from a validated pCloud account.
    ///
    /// # Errors
    ///
    /// Returns an error when the account identifier is empty or its OAuth token
    /// reference is invalid.
    pub fn new(account: PCloudAccount) -> Result<Self, PCloudError> {
        account.oauth_token_reference.validate()?;
        if account.account_id.trim().is_empty() {
            return Err(PCloudError::EmptyAccountId);
        }
        Ok(Self { account })
    }

    /// Builds an upload request plan for a delivery artifact.
    ///
    /// # Errors
    ///
    /// Returns an error when the file name, size, conflict policy, or remote
    /// folder is unsupported or invalid.
    pub fn plan_upload(&self, request: &UploadRequest) -> Result<PCloudUploadPlan, PCloudError> {
        validate_file_name(&request.artifact.file_name)?;
        if request.artifact.size_bytes == 0 {
            return Err(PCloudError::EmptyArtifact);
        }
        if request.conflict_policy == ConflictPolicy::Fail {
            return Err(PCloudError::UnsupportedConflictPolicy(ConflictPolicy::Fail));
        }
        let progress_hash = format!(
            "atlas-{}-{}",
            request.artifact.id.as_simple(),
            Uuid::new_v4().as_simple()
        );
        Ok(PCloudUploadPlan {
            endpoint: self.account.api_host.method_url("uploadfile"),
            bearer_token_reference: self.account.oauth_token_reference.clone(),
            folder: PCloudFolderTarget::from_delivery_folder(&request.remote_folder)?,
            local_path: request.artifact.local_path.clone(),
            file_name: request.artifact.file_name.clone(),
            content_length: request.artifact.size_bytes,
            progress_hash,
            no_partial: true,
            rename_if_exists: request.conflict_policy == ConflictPolicy::Rename,
        })
    }

    /// Parses a successful pCloud upload response into remote objects.
    ///
    /// # Errors
    ///
    /// Returns an error when the JSON is malformed, the API reports a failure,
    /// or file identifiers and metadata are inconsistent.
    pub fn parse_upload_response(&self, response: &str) -> Result<Vec<RemoteObject>, PCloudError> {
        let response: UploadResponse = serde_json::from_str(response)?;
        ensure_success(response.result, response.error)?;
        if response.fileids.len() != response.metadata.len() {
            return Err(PCloudError::MalformedResponse(
                "fileids and metadata lengths differ".to_owned(),
            ));
        }
        response
            .fileids
            .into_iter()
            .zip(response.metadata)
            .map(|(file_id, metadata)| {
                if metadata.fileid != file_id {
                    return Err(PCloudError::MalformedResponse(
                        "file id differs from metadata file id".to_owned(),
                    ));
                }
                Ok(RemoteObject {
                    provider_id: self.id().to_owned(),
                    remote_id: file_id.to_string(),
                    remote_path: metadata.path.unwrap_or(metadata.name),
                    size_bytes: metadata.size,
                })
            })
            .collect()
    }

    /// Builds a public-link request plan for a remote object.
    ///
    /// # Errors
    ///
    /// Returns an error when the object belongs to another provider, its remote
    /// identifier is invalid, or the share options contain invalid values or a
    /// malformed password reference.
    pub fn plan_public_link(
        &self,
        object: &RemoteObject,
        options: &ShareOptions,
    ) -> Result<PCloudPublicLinkPlan, PCloudError> {
        ensure_provider(object, self.id())?;
        let file_id = parse_remote_id(&object.remote_id)?;
        if options.expires_at_ms.is_some_and(|value| value <= 0) {
            return Err(PCloudError::InvalidExpiration);
        }
        if options.maximum_downloads == Some(0) {
            return Err(PCloudError::ZeroMaximumDownloads);
        }
        if let Some(reference) = &options.password_reference {
            reference.validate()?;
        }
        Ok(PCloudPublicLinkPlan {
            endpoint: self.account.api_host.method_url("getfilepublink"),
            bearer_token_reference: self.account.oauth_token_reference.clone(),
            file_id,
            expires_at_ms: options.expires_at_ms,
            password_reference: options.password_reference.clone(),
            maximum_downloads: options.maximum_downloads,
            request_short_link: false,
        })
    }

    /// Parses a successful pCloud public-link response.
    ///
    /// This remains an instance method as part of the provider-scoped response
    /// completion API, even though the current response format is account
    /// independent.
    ///
    /// # Errors
    ///
    /// Returns an error when the JSON is malformed, the API reports a failure,
    /// or the response omits the public URL or provider link identifier.
    #[allow(
        clippy::unused_self,
        reason = "response completion is intentionally provider-scoped"
    )]
    pub fn parse_public_link_response(&self, response: &str) -> Result<ShareLink, PCloudError> {
        let response: PublicLinkResponse = serde_json::from_str(response)?;
        ensure_success(response.result, response.error)?;
        let link = response
            .link
            .ok_or_else(|| PCloudError::MalformedResponse("public link is missing".to_owned()))?;
        Ok(ShareLink {
            url: link,
            expires_at_ms: None,
            remote_link_id: Some(
                response
                    .linkid
                    .ok_or_else(|| PCloudError::MalformedResponse("public link id is missing".to_owned()))?
                    .to_string(),
            ),
        })
    }

    /// Builds a request plan for deleting a pCloud public link.
    ///
    /// # Errors
    ///
    /// Returns an error when the share link has no provider link identifier or
    /// that identifier is not an unsigned integer.
    pub fn plan_delete_public_link(
        &self,
        link: &ShareLink,
    ) -> Result<PCloudDeletePublicLinkPlan, PCloudError> {
        let link_id = link
            .remote_link_id
            .as_deref()
            .ok_or(PCloudError::MissingRemoteLinkId)?
            .parse::<u64>()
            .map_err(|_| PCloudError::InvalidRemoteLinkId)?;
        Ok(PCloudDeletePublicLinkPlan {
            endpoint: self.account.api_host.method_url("deletepublink"),
            bearer_token_reference: self.account.oauth_token_reference.clone(),
            link_id,
        })
    }

    /// Builds a request plan for deleting a remote pCloud file.
    ///
    /// # Errors
    ///
    /// Returns an error when the object belongs to another provider or its
    /// remote identifier is invalid.
    pub fn plan_delete_remote(&self, object: &RemoteObject) -> Result<PCloudDeleteFilePlan, PCloudError> {
        ensure_provider(object, self.id())?;
        Ok(PCloudDeleteFilePlan {
            endpoint: self.account.api_host.method_url("deletefile"),
            bearer_token_reference: self.account.oauth_token_reference.clone(),
            file_id: parse_remote_id(&object.remote_id)?,
        })
    }

    #[must_use]
    pub const fn classify_api_error(code: i64) -> PCloudApiErrorClass {
        match code {
            1000 | 2000 => PCloudApiErrorClass::Authentication,
            2014 => PCloudApiErrorClass::EmailVerificationRequired,
            2026 => PCloudApiErrorClass::ObjectNotOwned,
            2009 => PCloudApiErrorClass::NotFound,
            4000 => PCloudApiErrorClass::RateLimited,
            5000 | 5002 => PCloudApiErrorClass::RetryableServer,
            _ => PCloudApiErrorClass::Permanent,
        }
    }
}

impl DeliveryProvider for PCloudProvider {
    fn id(&self) -> &'static str {
        "pcloud"
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            upload: true,
            delete_remote: true,
            share_link: true,
            direct_file_url: false,
            password_link: true,
            expiring_link: true,
            maximum_downloads: true,
            client_side_encryption: false,
            remote_folders: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PCloudApiErrorClass {
    Authentication,
    EmailVerificationRequired,
    ObjectNotOwned,
    NotFound,
    RateLimited,
    RetryableServer,
    Permanent,
}

#[derive(Debug, Deserialize)]
struct UploadResponse {
    result: i64,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    fileids: Vec<u64>,
    #[serde(default)]
    metadata: Vec<UploadMetadata>,
}

#[derive(Debug, Deserialize)]
struct UploadMetadata {
    fileid: u64,
    name: String,
    #[serde(default)]
    path: Option<String>,
    size: u64,
}

#[derive(Debug, Deserialize)]
struct PublicLinkResponse {
    result: i64,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    linkid: Option<u64>,
    #[serde(default)]
    link: Option<String>,
}

fn ensure_success(result: i64, error: Option<String>) -> Result<(), PCloudError> {
    if result == 0 {
        Ok(())
    } else {
        Err(PCloudError::Api {
            code: result,
            class: PCloudProvider::classify_api_error(result),
            message: error.unwrap_or_else(|| "pCloud API request failed".to_owned()),
        })
    }
}

fn parse_remote_id(remote_id: &str) -> Result<u64, PCloudError> {
    remote_id
        .parse::<u64>()
        .map_err(|_| PCloudError::InvalidRemoteId(remote_id.to_owned()))
}

fn ensure_provider(object: &RemoteObject, provider_id: &str) -> Result<(), PCloudError> {
    if object.provider_id == provider_id {
        Ok(())
    } else {
        Err(PCloudError::WrongProvider {
            expected: provider_id.to_owned(),
            actual: object.provider_id.clone(),
        })
    }
}

fn validate_relative_folder(value: &str) -> Result<PathBuf, PCloudError> {
    if value.chars().any(char::is_control) || value.contains('\\') {
        return Err(PCloudError::InvalidRemoteFolder(value.to_owned()));
    }
    let path = Path::new(value);
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(segment) => clean.push(segment),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(PCloudError::InvalidRemoteFolder(value.to_owned()));
            }
        }
    }
    Ok(clean)
}

fn validate_file_name(value: &str) -> Result<(), PCloudError> {
    let path = Path::new(value);
    if value.trim().is_empty()
        || value.chars().any(char::is_control)
        || value.contains('/')
        || value.contains('\\')
        || path.components().count() != 1
        || !matches!(path.components().next(), Some(Component::Normal(_)))
    {
        return Err(PCloudError::InvalidFileName(value.to_owned()));
    }
    Ok(())
}

#[derive(Debug, Error)]
pub enum PCloudError {
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    SecretStore(#[from] atlas_secret_store::SecretStoreError),
    #[error("pCloud account id must not be empty")]
    EmptyAccountId,
    #[error("pCloud OAuth redirect returned an untrusted API hostname: {0}")]
    UntrustedApiHostname(String),
    #[error("invalid pCloud artifact file name: {0}")]
    InvalidFileName(String),
    #[error("zero-byte artifacts are not uploaded")]
    EmptyArtifact,
    #[error("pCloud cannot guarantee conflict policy {0:?} atomically")]
    UnsupportedConflictPolicy(ConflictPolicy),
    #[error("invalid pCloud remote folder: {0}")]
    InvalidRemoteFolder(String),
    #[error("invalid pCloud remote object id: {0}")]
    InvalidRemoteId(String),
    #[error("pCloud remote object belongs to {actual}, expected {expected}")]
    WrongProvider { expected: String, actual: String },
    #[error("share expiration must be a positive timestamp")]
    InvalidExpiration,
    #[error("maximum downloads must be greater than zero")]
    ZeroMaximumDownloads,
    #[error("share link has no provider link id")]
    MissingRemoteLinkId,
    #[error("share link provider id is invalid")]
    InvalidRemoteLinkId,
    #[error("malformed pCloud response: {0}")]
    MalformedResponse(String),
    #[error("pCloud API error {code} ({class:?}): {message}")]
    Api {
        code: i64,
        class: PCloudApiErrorClass,
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use atlas_delivery_core::{
        ArtifactKind, ConflictPolicy, DeliveryArtifact, DeliveryProvider, ShareOptions, UploadRequest,
    };
    use atlas_secret_store::SecretReference;
    use uuid::Uuid;

    use super::{
        PCloudAccount, PCloudApiErrorClass, PCloudApiHost, PCloudError, PCloudFolderTarget, PCloudProvider,
    };

    fn provider() -> Result<PCloudProvider, PCloudError> {
        PCloudProvider::new(PCloudAccount::from_oauth_redirect(
            "test-account",
            42,
            "eapi.pcloud.com",
            SecretReference::new("atlas", "test-account", "oauth-token")?,
        )?)
    }

    fn upload_request(policy: ConflictPolicy) -> UploadRequest {
        UploadRequest {
            artifact: DeliveryArtifact {
                id: Uuid::new_v4(),
                kind: ArtifactKind::PreviewSdr,
                local_path: PathBuf::from("capture.png"),
                file_name: "capture.png".to_owned(),
                content_type: "image/png".to_owned(),
                size_bytes: 1_024,
            },
            remote_folder: "Screenshots/2026".to_owned(),
            conflict_policy: policy,
        }
    }

    #[test]
    fn oauth_hostname_is_allowlisted() {
        assert!(matches!(
            PCloudApiHost::from_oauth_hostname("eapi.pcloud.com"),
            Ok(PCloudApiHost::Europe)
        ));
        assert!(matches!(
            PCloudApiHost::from_oauth_hostname("attacker.invalid"),
            Err(PCloudError::UntrustedApiHostname(_))
        ));
    }

    #[test]
    fn upload_plan_keeps_token_opaque_and_uses_long_lived_progress_id() -> Result<(), PCloudError> {
        let provider = provider()?;
        let plan = provider.plan_upload(&upload_request(ConflictPolicy::Rename))?;
        assert_eq!(plan.endpoint, "https://eapi.pcloud.com/uploadfile");
        assert!(plan.rename_if_exists);
        assert!(plan.no_partial);
        assert!(plan.progress_hash.starts_with("atlas-"));
        assert!(matches!(plan.folder, PCloudFolderTarget::ResolvePath { .. }));
        Ok(())
    }

    #[test]
    fn fail_conflict_policy_is_rejected_instead_of_racing() -> Result<(), PCloudError> {
        assert!(matches!(
            provider()?.plan_upload(&upload_request(ConflictPolicy::Fail)),
            Err(PCloudError::UnsupportedConflictPolicy(ConflictPolicy::Fail))
        ));
        Ok(())
    }

    #[test]
    fn upload_response_requires_consistent_file_ids() -> Result<(), PCloudError> {
        let objects = provider()?.parse_upload_response(
            r#"{"result":0,"fileids":[123],"metadata":[{"fileid":123,"name":"capture.png","path":"/Screenshots/capture.png","size":1024}]}"#,
        )?;
        assert_eq!(objects[0].remote_id, "123");
        assert_eq!(objects[0].remote_path, "/Screenshots/capture.png");
        Ok(())
    }

    #[test]
    fn public_links_never_request_insecure_short_codes() -> Result<(), PCloudError> {
        let provider = provider()?;
        let object = provider.parse_upload_response(
            r#"{"result":0,"fileids":[123],"metadata":[{"fileid":123,"name":"capture.png","size":1024}]}"#,
        )?.remove(0);
        let plan = provider.plan_public_link(&object, &ShareOptions::default())?;
        assert!(!plan.request_short_link);
        assert_eq!(plan.endpoint, "https://eapi.pcloud.com/getfilepublink");
        let link = provider.parse_public_link_response(
            r#"{"result":0,"linkid":77,"link":"https://my.pcloud.com/#page=publink&code=long-code","code":"long-code"}"#,
        )?;
        assert_eq!(link.remote_link_id.as_deref(), Some("77"));
        Ok(())
    }

    #[test]
    fn capabilities_do_not_claim_direct_hotlinks() -> Result<(), PCloudError> {
        let capabilities = provider()?.capabilities();
        assert!(capabilities.upload);
        assert!(capabilities.share_link);
        assert!(!capabilities.direct_file_url);
        Ok(())
    }

    #[test]
    fn server_errors_are_classified_for_retry_policy() {
        assert_eq!(
            PCloudProvider::classify_api_error(5000),
            PCloudApiErrorClass::RetryableServer
        );
        assert_eq!(
            PCloudProvider::classify_api_error(2014),
            PCloudApiErrorClass::EmailVerificationRequired
        );
    }
}
