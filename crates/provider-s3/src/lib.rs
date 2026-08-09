use std::path::{Path, PathBuf};

use atlas_delivery_core::{
    ConflictPolicy, DeliveryProvider, ProviderCapabilities, RemoteObject, ShareLink, ShareOptions,
    UploadRequest,
};
use atlas_secret_store::SecretReference;
use serde::{Deserialize, Serialize};
use thiserror::Error;

const MAX_PRESIGNED_EXPIRATION_SECONDS: u64 = 7 * 24 * 60 * 60;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum S3ProviderKind {
    AmazonWebServices,
    CloudflareR2,
    Compatible,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum S3AddressingStyle {
    Path,
    VirtualHost,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct S3CredentialReferences {
    pub access_key: SecretReference,
    pub secret_key: SecretReference,
    pub session_token: Option<SecretReference>,
}

impl S3CredentialReferences {
    /// Validates every secret reference used by the S3 account.
    ///
    /// # Errors
    ///
    /// Returns [`S3Error::SecretStore`] when a credential reference is invalid.
    pub fn validate(&self) -> Result<(), S3Error> {
        self.access_key.validate()?;
        self.secret_key.validate()?;
        if let Some(reference) = &self.session_token {
            reference.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct S3Endpoint {
    pub kind: S3ProviderKind,
    pub host: String,
    pub region: String,
    pub addressing_style: S3AddressingStyle,
}

impl S3Endpoint {
    /// Creates the canonical endpoint for a Cloudflare R2 account.
    ///
    /// # Errors
    ///
    /// Returns [`S3Error::InvalidCloudflareAccountId`] when `account_id` is not
    /// exactly 32 hexadecimal characters.
    pub fn cloudflare_r2(account_id: &str) -> Result<Self, S3Error> {
        if account_id.len() != 32 || !account_id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(S3Error::InvalidCloudflareAccountId(account_id.to_owned()));
        }
        Ok(Self {
            kind: S3ProviderKind::CloudflareR2,
            host: format!("{}.r2.cloudflarestorage.com", account_id.to_ascii_lowercase()),
            region: "auto".to_owned(),
            addressing_style: S3AddressingStyle::Path,
        })
    }

    /// Creates the canonical AWS S3 endpoint for `region`.
    ///
    /// # Errors
    ///
    /// Returns [`S3Error::InvalidRegion`] when `region` is not a valid signing
    /// region.
    pub fn aws(region: &str) -> Result<Self, S3Error> {
        validate_region(region)?;
        Ok(Self {
            kind: S3ProviderKind::AmazonWebServices,
            host: format!("s3.{region}.amazonaws.com"),
            region: region.to_owned(),
            addressing_style: S3AddressingStyle::VirtualHost,
        })
    }

    /// Creates an endpoint for an S3-compatible service.
    ///
    /// # Errors
    ///
    /// Returns an error when `host` is not a valid HTTPS host or `region` is
    /// not a valid signing region.
    pub fn compatible(
        host: impl Into<String>,
        region: impl Into<String>,
        addressing_style: S3AddressingStyle,
    ) -> Result<Self, S3Error> {
        let host = host.into();
        let region = region.into();
        validate_https_host(&host)?;
        validate_region(&region)?;
        Ok(Self {
            kind: S3ProviderKind::Compatible,
            host: host.to_ascii_lowercase(),
            region,
            addressing_style,
        })
    }

    /// Validates and enforces the canonical form of this endpoint.
    ///
    /// # Errors
    ///
    /// Returns an error when the host or region is invalid, the host is not
    /// lowercase, or a Cloudflare R2 endpoint does not use the `auto` region.
    pub fn validate(&self) -> Result<(), S3Error> {
        validate_https_host(&self.host)?;
        if self.host != self.host.to_ascii_lowercase() {
            return Err(S3Error::NonCanonicalEndpointHost(self.host.clone()));
        }
        validate_region(&self.region)?;
        if self.kind == S3ProviderKind::CloudflareR2 && self.region != "auto" {
            return Err(S3Error::CloudflareRegionMustBeAuto);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct S3Account {
    pub account_id: String,
    pub endpoint: S3Endpoint,
    pub bucket: String,
    pub credentials: S3CredentialReferences,
    pub public_base_url: Option<String>,
}

impl S3Account {
    /// Creates and validates an S3 account configuration.
    ///
    /// # Errors
    ///
    /// Returns an error when the account, endpoint, bucket, credential
    /// references, or optional public base URL is invalid.
    pub fn new(
        account_id: impl Into<String>,
        endpoint: S3Endpoint,
        bucket: impl Into<String>,
        credentials: S3CredentialReferences,
        public_base_url: Option<String>,
    ) -> Result<Self, S3Error> {
        let account = Self {
            account_id: account_id.into(),
            endpoint,
            bucket: bucket.into(),
            credentials,
            public_base_url: public_base_url
                .map(|value| normalize_public_base_url(&value))
                .transpose()?,
        };
        account.validate()?;
        Ok(account)
    }

    /// Validates and enforces the canonical form of this account.
    ///
    /// # Errors
    ///
    /// Returns an error when the account identifier, endpoint, bucket,
    /// credential references, or public base URL is invalid.
    pub fn validate(&self) -> Result<(), S3Error> {
        if self.account_id.trim().is_empty() {
            return Err(S3Error::EmptyAccountId);
        }
        self.endpoint.validate()?;
        validate_bucket(&self.bucket)?;
        self.credentials.validate()?;
        if let Some(base_url) = &self.public_base_url {
            let normalized = normalize_public_base_url(base_url)?;
            if normalized != *base_url {
                return Err(S3Error::NonCanonicalPublicBaseUrl(base_url.clone()));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum S3PutPrecondition {
    IfNoneMatchStar,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct S3UploadPlan {
    pub request_url: String,
    pub request_host: String,
    pub canonical_uri: String,
    pub region: String,
    pub bucket: String,
    pub object_key: String,
    pub credentials: S3CredentialReferences,
    pub local_path: PathBuf,
    pub content_type: String,
    pub content_length: u64,
    pub precondition: Option<S3PutPrecondition>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct S3PresignedGetPlan {
    pub request_host: String,
    pub canonical_uri: String,
    pub region: String,
    pub credentials: S3CredentialReferences,
    pub expires_in_seconds: u64,
    pub expires_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "type", content = "payload")]
#[allow(
    clippy::large_enum_variant,
    reason = "share plans are short-lived serialized API values; retaining the allocation-free public variant shape avoids API indirection"
)]
pub enum S3SharePlan {
    PresignedGet(S3PresignedGetPlan),
    PublicDirect { url: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct S3DeletePlan {
    pub request_url: String,
    pub request_host: String,
    pub canonical_uri: String,
    pub region: String,
    pub credentials: S3CredentialReferences,
}

#[derive(Debug, Clone)]
pub struct S3Provider {
    account: S3Account,
}

impl S3Provider {
    /// Creates a provider from a validated S3 account.
    ///
    /// # Errors
    ///
    /// Returns an error when `account` is invalid or not canonical.
    pub fn new(account: S3Account) -> Result<Self, S3Error> {
        account.validate()?;
        Ok(Self { account })
    }

    #[must_use]
    pub const fn account(&self) -> &S3Account {
        &self.account
    }

    /// Builds an upload request plan for a delivery artifact.
    ///
    /// # Errors
    ///
    /// Returns an error when the artifact metadata or remote folder is invalid,
    /// or when a deterministic renamed file name cannot be produced.
    pub fn plan_upload(&self, request: &UploadRequest) -> Result<S3UploadPlan, S3Error> {
        validate_file_name(&request.artifact.file_name)?;
        if request.artifact.size_bytes == 0 {
            return Err(S3Error::EmptyArtifact);
        }
        if request.artifact.content_type.trim().is_empty() {
            return Err(S3Error::EmptyContentType);
        }

        let folder = portable_relative_folder(&request.remote_folder)?;
        let file_name = match request.conflict_policy {
            ConflictPolicy::Rename => deterministic_renamed_file_name(
                &request.artifact.file_name,
                &request.artifact.id.to_string(),
            )?,
            ConflictPolicy::Replace | ConflictPolicy::Fail => request.artifact.file_name.clone(),
        };
        let object_key = join_object_key(&folder, &file_name);
        let (request_host, canonical_uri) = self.request_target(&object_key);
        let request_url = format!("https://{request_host}{canonical_uri}");
        let precondition = match request.conflict_policy {
            ConflictPolicy::Replace => None,
            ConflictPolicy::Rename | ConflictPolicy::Fail => Some(S3PutPrecondition::IfNoneMatchStar),
        };

        Ok(S3UploadPlan {
            request_url,
            request_host,
            canonical_uri,
            region: self.account.endpoint.region.clone(),
            bucket: self.account.bucket.clone(),
            object_key,
            credentials: self.account.credentials.clone(),
            local_path: request.artifact.local_path.clone(),
            content_type: request.artifact.content_type.clone(),
            content_length: request.artifact.size_bytes,
            precondition,
        })
    }

    /// Converts a completed upload plan into a remote object.
    ///
    /// # Errors
    ///
    /// Returns [`S3Error::PlanDoesNotBelongToAccount`] when the plan targets a
    /// different S3 account.
    pub fn complete_upload(&self, plan: &S3UploadPlan) -> Result<RemoteObject, S3Error> {
        self.ensure_plan_target(plan)?;
        Ok(RemoteObject {
            provider_id: self.id().to_owned(),
            remote_id: plan.object_key.clone(),
            remote_path: plan.object_key.clone(),
            size_bytes: plan.content_length,
        })
    }

    /// Builds either a presigned or public direct share plan.
    ///
    /// # Errors
    ///
    /// Returns an error when the object belongs to another provider, its key or
    /// share options are invalid, the expiration is outside the `SigV4` window,
    /// or permanent sharing has no configured public base URL.
    pub fn plan_share_link(
        &self,
        object: &RemoteObject,
        options: &ShareOptions,
        now_ms: i64,
    ) -> Result<S3SharePlan, S3Error> {
        ensure_provider(object, self.id())?;
        reject_unsupported_share_options(options)?;
        let object_key = validate_object_key(&object.remote_path)?;

        if let Some(expires_at_ms) = options.expires_at_ms {
            let expires_in_seconds = expiration_seconds(now_ms, expires_at_ms)?;
            let (request_host, canonical_uri) = self.request_target(&object_key);
            return Ok(S3SharePlan::PresignedGet(S3PresignedGetPlan {
                request_host,
                canonical_uri,
                region: self.account.endpoint.region.clone(),
                credentials: self.account.credentials.clone(),
                expires_in_seconds,
                expires_at_ms,
            }));
        }

        let base_url = self
            .account
            .public_base_url
            .as_deref()
            .ok_or(S3Error::PermanentShareRequiresPublicBaseUrl)?;
        Ok(S3SharePlan::PublicDirect {
            url: format!("{base_url}/{}", encode_object_key(&object_key)),
        })
    }

    /// Completes a share plan with an optional externally signed URL.
    ///
    /// # Errors
    ///
    /// Returns an error when the plan targets another account, the signed URL
    /// is missing or unexpected, or the resulting URL does not match the plan.
    pub fn complete_share_link(
        &self,
        plan: &S3SharePlan,
        signed_url: Option<String>,
    ) -> Result<ShareLink, S3Error> {
        self.ensure_share_plan_target(plan)?;
        let (url, expires_at_ms) = match plan {
            S3SharePlan::PublicDirect { url } => {
                if signed_url.is_some() {
                    return Err(S3Error::UnexpectedSignedUrl);
                }
                (url.clone(), None)
            }
            S3SharePlan::PresignedGet(plan) => (
                signed_url.ok_or(S3Error::MissingSignedUrl)?,
                Some(plan.expires_at_ms),
            ),
        };
        match plan {
            S3SharePlan::PublicDirect { .. } => validate_public_https_url(&url)?,
            S3SharePlan::PresignedGet(plan) => validate_signed_url(plan, &url)?,
        }
        Ok(ShareLink {
            url,
            expires_at_ms,
            remote_link_id: None,
        })
    }

    /// Builds a request plan for deleting a remote object.
    ///
    /// # Errors
    ///
    /// Returns an error when the object belongs to another provider or its
    /// object key is invalid.
    pub fn plan_delete_remote(&self, object: &RemoteObject) -> Result<S3DeletePlan, S3Error> {
        ensure_provider(object, self.id())?;
        let object_key = validate_object_key(&object.remote_path)?;
        let (request_host, canonical_uri) = self.request_target(&object_key);
        Ok(S3DeletePlan {
            request_url: format!("https://{request_host}{canonical_uri}"),
            request_host,
            canonical_uri,
            region: self.account.endpoint.region.clone(),
            credentials: self.account.credentials.clone(),
        })
    }

    #[must_use]
    pub const fn classify_http_status(status: u16) -> S3HttpErrorClass {
        match status {
            401 | 403 => S3HttpErrorClass::Authentication,
            404 => S3HttpErrorClass::NotFound,
            409 | 412 => S3HttpErrorClass::Conflict,
            429 => S3HttpErrorClass::RateLimited,
            500..=599 => S3HttpErrorClass::RetryableServer,
            _ => S3HttpErrorClass::Permanent,
        }
    }

    fn request_target(&self, object_key: &str) -> (String, String) {
        let encoded_key = encode_object_key(object_key);
        match self.account.endpoint.addressing_style {
            S3AddressingStyle::Path => (
                self.account.endpoint.host.clone(),
                format!("/{}/{encoded_key}", encode_path_segment(&self.account.bucket)),
            ),
            S3AddressingStyle::VirtualHost => (
                format!("{}.{}", self.account.bucket, self.account.endpoint.host),
                format!("/{encoded_key}"),
            ),
        }
    }

    fn ensure_plan_target(&self, plan: &S3UploadPlan) -> Result<(), S3Error> {
        if plan.region != self.account.endpoint.region || plan.bucket != self.account.bucket {
            return Err(S3Error::PlanDoesNotBelongToAccount);
        }
        let (request_host, canonical_uri) = self.request_target(&plan.object_key);
        if plan.request_host != request_host || plan.canonical_uri != canonical_uri {
            return Err(S3Error::PlanDoesNotBelongToAccount);
        }
        Ok(())
    }

    fn ensure_share_plan_target(&self, plan: &S3SharePlan) -> Result<(), S3Error> {
        match plan {
            S3SharePlan::PresignedGet(plan) => {
                if plan.region != self.account.endpoint.region || plan.credentials != self.account.credentials
                {
                    return Err(S3Error::PlanDoesNotBelongToAccount);
                }
                match self.account.endpoint.addressing_style {
                    S3AddressingStyle::Path => {
                        let prefix = format!("/{}/", encode_path_segment(&self.account.bucket));
                        if plan.request_host != self.account.endpoint.host
                            || !plan.canonical_uri.starts_with(&prefix)
                        {
                            return Err(S3Error::PlanDoesNotBelongToAccount);
                        }
                    }
                    S3AddressingStyle::VirtualHost => {
                        let host = format!("{}.{}", self.account.bucket, self.account.endpoint.host);
                        if plan.request_host != host || !plan.canonical_uri.starts_with('/') {
                            return Err(S3Error::PlanDoesNotBelongToAccount);
                        }
                    }
                }
                Ok(())
            }
            S3SharePlan::PublicDirect { url } => {
                let base_url = self
                    .account
                    .public_base_url
                    .as_deref()
                    .ok_or(S3Error::PlanDoesNotBelongToAccount)?;
                let prefix = format!("{base_url}/");
                if url.starts_with(&prefix) {
                    Ok(())
                } else {
                    Err(S3Error::PlanDoesNotBelongToAccount)
                }
            }
        }
    }
}

impl DeliveryProvider for S3Provider {
    fn id(&self) -> &'static str {
        "s3"
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            upload: true,
            delete_remote: true,
            share_link: true,
            direct_file_url: self.account.public_base_url.is_some(),
            password_link: false,
            expiring_link: true,
            maximum_downloads: false,
            client_side_encryption: false,
            remote_folders: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum S3HttpErrorClass {
    Authentication,
    NotFound,
    Conflict,
    RateLimited,
    RetryableServer,
    Permanent,
}

const fn reject_unsupported_share_options(options: &ShareOptions) -> Result<(), S3Error> {
    if options.password_reference.is_some() {
        return Err(S3Error::PasswordProtectedLinksUnsupported);
    }
    if options.maximum_downloads.is_some() {
        return Err(S3Error::MaximumDownloadsUnsupported);
    }
    Ok(())
}

fn expiration_seconds(now_ms: i64, expires_at_ms: i64) -> Result<u64, S3Error> {
    if now_ms <= 0 || expires_at_ms <= now_ms {
        return Err(S3Error::InvalidExpiration);
    }
    let delta_ms = expires_at_ms
        .checked_sub(now_ms)
        .ok_or(S3Error::InvalidExpiration)?;
    let rounded_seconds = delta_ms.checked_add(999).ok_or(S3Error::InvalidExpiration)? / 1_000;
    let seconds = u64::try_from(rounded_seconds).map_err(|_| S3Error::InvalidExpiration)?;
    if seconds == 0 || seconds > MAX_PRESIGNED_EXPIRATION_SECONDS {
        return Err(S3Error::ExpirationOutsideSigV4Window {
            maximum_seconds: MAX_PRESIGNED_EXPIRATION_SECONDS,
        });
    }
    Ok(seconds)
}

fn deterministic_renamed_file_name(file_name: &str, stable_id: &str) -> Result<String, S3Error> {
    validate_file_name(file_name)?;
    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .ok_or_else(|| S3Error::InvalidFileName(file_name.to_owned()))?;
    let stable_suffix = stable_id.replace('-', "");
    let extension = path.extension().and_then(|value| value.to_str());
    Ok(extension.map_or_else(
        || format!("{stem}--{stable_suffix}"),
        |extension| format!("{stem}--{stable_suffix}.{extension}"),
    ))
}

fn portable_relative_folder(value: &str) -> Result<String, S3Error> {
    if value.starts_with('/')
        || value.ends_with('/')
        || value.chars().any(char::is_control)
        || value.contains('\\')
    {
        return Err(S3Error::InvalidRemoteFolder(value.to_owned()));
    }
    if value.is_empty() {
        return Ok(String::new());
    }
    let mut segments = Vec::new();
    for segment in value.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(S3Error::InvalidRemoteFolder(value.to_owned()));
        }
        segments.push(segment);
    }
    Ok(segments.join("/"))
}

fn join_object_key(folder: &str, file_name: &str) -> String {
    if folder.is_empty() {
        file_name.to_owned()
    } else {
        format!("{folder}/{file_name}")
    }
}

fn validate_object_key(value: &str) -> Result<String, S3Error> {
    if value.trim().is_empty()
        || value.starts_with('/')
        || value.ends_with('/')
        || value.contains('\\')
        || value.chars().any(char::is_control)
    {
        return Err(S3Error::InvalidObjectKey(value.to_owned()));
    }
    for segment in value.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(S3Error::InvalidObjectKey(value.to_owned()));
        }
    }
    Ok(value.to_owned())
}

fn validate_file_name(value: &str) -> Result<(), S3Error> {
    if value.trim().is_empty()
        || value == "."
        || value == ".."
        || value.contains('/')
        || value.contains('\\')
        || value.chars().any(char::is_control)
    {
        return Err(S3Error::InvalidFileName(value.to_owned()));
    }
    Ok(())
}

fn validate_bucket(value: &str) -> Result<(), S3Error> {
    let bytes = value.as_bytes();
    if bytes.len() < 3
        || bytes.len() > 63
        || !bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'.' || *byte == b'-')
        || !bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        || !bytes.last().is_some_and(u8::is_ascii_alphanumeric)
        || value.contains("..")
        || value.contains(".-")
        || value.contains("-.")
        || looks_like_ipv4(value)
    {
        return Err(S3Error::InvalidBucket(value.to_owned()));
    }
    Ok(())
}

fn looks_like_ipv4(value: &str) -> bool {
    let segments = value.split('.').collect::<Vec<_>>();
    segments.len() == 4
        && segments.iter().all(|segment| {
            !segment.is_empty()
                && segment.bytes().all(|byte| byte.is_ascii_digit())
                && segment.parse::<u8>().is_ok()
        })
}

fn validate_region(value: &str) -> Result<(), S3Error> {
    if value.trim().is_empty()
        || value.len() > 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(S3Error::InvalidRegion(value.to_owned()));
    }
    Ok(())
}

fn validate_https_host(value: &str) -> Result<(), S3Error> {
    if value.trim().is_empty()
        || value.len() > 253
        || value.contains("://")
        || value.contains('/')
        || value.contains('@')
        || value.contains('?')
        || value.contains('#')
        || value.chars().any(char::is_whitespace)
        || value.chars().any(char::is_control)
    {
        return Err(S3Error::InvalidEndpointHost(value.to_owned()));
    }
    let (host, port) = value.rsplit_once(':').map_or((value, None), |(host, port)| {
        if port.bytes().all(|byte| byte.is_ascii_digit()) {
            (host, Some(port))
        } else {
            (value, None)
        }
    });
    if let Some(port) = port {
        let port = port
            .parse::<u16>()
            .map_err(|_| S3Error::InvalidEndpointHost(value.to_owned()))?;
        if port == 0 {
            return Err(S3Error::InvalidEndpointHost(value.to_owned()));
        }
    }
    if host.is_empty()
        || host.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
    {
        return Err(S3Error::InvalidEndpointHost(value.to_owned()));
    }
    Ok(())
}

fn normalize_public_base_url(value: &str) -> Result<String, S3Error> {
    validate_public_https_url(value)?;
    Ok(value.trim_end_matches('/').to_owned())
}

fn validate_public_https_url(value: &str) -> Result<(), S3Error> {
    let parsed = parse_https_url(value, false)?;
    validate_https_host(parsed.host).map_err(|_| S3Error::InvalidHttpsUrl(value.to_owned()))
}

fn validate_signed_url(plan: &S3PresignedGetPlan, value: &str) -> Result<(), S3Error> {
    let parsed = parse_https_url(value, true)?;
    if parsed.host != plan.request_host
        || parsed.path != plan.canonical_uri
        || parsed.query.is_none_or(str::is_empty)
    {
        return Err(S3Error::SignedUrlDoesNotMatchPlan);
    }
    Ok(())
}

struct ParsedHttpsUrl<'a> {
    host: &'a str,
    path: &'a str,
    query: Option<&'a str>,
}

fn parse_https_url(value: &str, allow_query: bool) -> Result<ParsedHttpsUrl<'_>, S3Error> {
    let rest = value
        .strip_prefix("https://")
        .ok_or_else(|| S3Error::InvalidHttpsUrl(value.to_owned()))?;
    if rest.is_empty()
        || rest.contains('@')
        || rest.contains('#')
        || rest.chars().any(char::is_control)
        || rest.chars().any(char::is_whitespace)
        || (!allow_query && rest.contains('?'))
    {
        return Err(S3Error::InvalidHttpsUrl(value.to_owned()));
    }
    let path_start = rest.find('/').unwrap_or(rest.len());
    let host = &rest[..path_start];
    validate_https_host(host).map_err(|_| S3Error::InvalidHttpsUrl(value.to_owned()))?;
    let path_and_query = if path_start == rest.len() {
        "/"
    } else {
        &rest[path_start..]
    };
    let (path, query) = path_and_query
        .split_once('?')
        .map_or((path_and_query, None), |(path, query)| (path, Some(query)));
    if path.is_empty() || !path.starts_with('/') {
        return Err(S3Error::InvalidHttpsUrl(value.to_owned()));
    }
    Ok(ParsedHttpsUrl { host, path, query })
}

fn encode_object_key(value: &str) -> String {
    value
        .split('/')
        .map(encode_path_segment)
        .collect::<Vec<_>>()
        .join("/")
}

fn encode_path_segment(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            encoded.push(hex_digit(byte >> 4));
            encoded.push(hex_digit(byte & 0x0f));
        }
    }
    encoded
}

fn hex_digit(value: u8) -> char {
    match value {
        0..=9 => char::from(b'0' + value),
        _ => char::from(b'A' + (value - 10)),
    }
}

fn ensure_provider(object: &RemoteObject, provider_id: &str) -> Result<(), S3Error> {
    if object.provider_id == provider_id {
        Ok(())
    } else {
        Err(S3Error::WrongProvider {
            expected: provider_id.to_owned(),
            actual: object.provider_id.clone(),
        })
    }
}

#[derive(Debug, Error)]
pub enum S3Error {
    #[error(transparent)]
    SecretStore(#[from] atlas_secret_store::SecretStoreError),
    #[error("S3 account id must not be empty")]
    EmptyAccountId,
    #[error("Cloudflare account id must be exactly 32 hexadecimal characters: {0}")]
    InvalidCloudflareAccountId(String),
    #[error("Cloudflare R2 SigV4 region must be auto")]
    CloudflareRegionMustBeAuto,
    #[error("invalid HTTPS endpoint host: {0}")]
    InvalidEndpointHost(String),
    #[error("S3 endpoint host is not normalized to lowercase: {0}")]
    NonCanonicalEndpointHost(String),
    #[error("invalid S3 signing region: {0}")]
    InvalidRegion(String),
    #[error("invalid S3 bucket name: {0}")]
    InvalidBucket(String),
    #[error("invalid public HTTPS URL: {0}")]
    InvalidHttpsUrl(String),
    #[error("public base URL is not normalized: {0}")]
    NonCanonicalPublicBaseUrl(String),
    #[error("invalid S3 artifact file name: {0}")]
    InvalidFileName(String),
    #[error("invalid S3 remote folder: {0}")]
    InvalidRemoteFolder(String),
    #[error("invalid S3 object key: {0}")]
    InvalidObjectKey(String),
    #[error("zero-byte artifacts are not uploaded")]
    EmptyArtifact,
    #[error("artifact content type must not be empty")]
    EmptyContentType,
    #[error("permanent direct sharing requires a configured public base URL")]
    PermanentShareRequiresPublicBaseUrl,
    #[error("password-protected links are not supported by the S3 provider")]
    PasswordProtectedLinksUnsupported,
    #[error("maximum-download links are not supported by the S3 provider")]
    MaximumDownloadsUnsupported,
    #[error("share expiration must be later than the current time")]
    InvalidExpiration,
    #[error("presigned URL expiration exceeds the SigV4 maximum of {maximum_seconds} seconds")]
    ExpirationOutsideSigV4Window { maximum_seconds: u64 },
    #[error("S3 remote object belongs to {actual}, expected {expected}")]
    WrongProvider { expected: String, actual: String },
    #[error("upload plan does not belong to this S3 account")]
    PlanDoesNotBelongToAccount,
    #[error("a signed URL is required to complete this share plan")]
    MissingSignedUrl,
    #[error("a public direct share plan must not be completed with a signed URL")]
    UnexpectedSignedUrl,
    #[error("signed URL host, path, or query does not match the share plan")]
    SignedUrlDoesNotMatchPlan,
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use atlas_delivery_core::{
        ArtifactKind, ConflictPolicy, DeliveryArtifact, DeliveryProvider, RemoteObject, ShareOptions,
        UploadRequest,
    };
    use atlas_secret_store::SecretReference;
    use uuid::Uuid;

    use super::{
        S3Account, S3AddressingStyle, S3CredentialReferences, S3Endpoint, S3Error, S3Provider, S3SharePlan,
    };

    fn credentials() -> Result<S3CredentialReferences, S3Error> {
        Ok(S3CredentialReferences {
            access_key: SecretReference::new("atlas", "r2-main", "access-key")?,
            secret_key: SecretReference::new("atlas", "r2-main", "secret-key")?,
            session_token: None,
        })
    }

    fn provider(public: bool) -> Result<S3Provider, S3Error> {
        S3Provider::new(S3Account::new(
            "r2-main",
            S3Endpoint::cloudflare_r2("0123456789abcdef0123456789abcdef")?,
            "atlas-captures",
            credentials()?,
            public.then(|| "https://captures.example.com".to_owned()),
        )?)
    }

    fn upload_request(policy: ConflictPolicy) -> UploadRequest {
        UploadRequest {
            artifact: DeliveryArtifact {
                id: Uuid::from_u128(0x85e6_a25b_bb76_4d65_888b_0cfb_1bcc_370b),
                kind: ArtifactKind::PreviewSdr,
                local_path: PathBuf::from("capture.png"),
                file_name: "capture final.png".to_owned(),
                content_type: "image/png".to_owned(),
                size_bytes: 4_096,
            },
            remote_folder: "Screenshots/2026/08".to_owned(),
            conflict_policy: policy,
        }
    }

    #[test]
    fn r2_upload_uses_path_addressing_and_percent_encoded_key() -> Result<(), S3Error> {
        let provider = provider(false)?;
        let plan = provider.plan_upload(&upload_request(ConflictPolicy::Fail))?;
        assert_eq!(plan.region, "auto");
        assert_eq!(
            plan.request_host,
            "0123456789abcdef0123456789abcdef.r2.cloudflarestorage.com"
        );
        assert!(plan.canonical_uri.starts_with("/atlas-captures/"));
        assert!(plan.canonical_uri.ends_with("capture%20final.png"));
        assert!(plan.precondition.is_some());
        Ok(())
    }

    #[test]
    fn rename_is_stable_and_no_clobber() -> Result<(), S3Error> {
        let provider = provider(false)?;
        let first = provider.plan_upload(&upload_request(ConflictPolicy::Rename))?;
        let second = provider.plan_upload(&upload_request(ConflictPolicy::Rename))?;
        assert_eq!(first.object_key, second.object_key);
        assert!(first.object_key.contains("85e6a25bbb764d65888b0cfb1bcc370b"));
        assert!(first.precondition.is_some());
        Ok(())
    }

    #[test]
    fn permanent_share_requires_public_domain() -> Result<(), S3Error> {
        let provider = provider(false)?;
        let object = RemoteObject {
            provider_id: "s3".to_owned(),
            remote_id: "Screenshots/capture.png".to_owned(),
            remote_path: "Screenshots/capture.png".to_owned(),
            size_bytes: 1,
        };
        assert!(matches!(
            provider.plan_share_link(&object, &ShareOptions::default(), 1_000),
            Err(S3Error::PermanentShareRequiresPublicBaseUrl)
        ));
        Ok(())
    }

    #[test]
    fn public_domain_yields_direct_url() -> Result<(), S3Error> {
        let provider = provider(true)?;
        let object = RemoteObject {
            provider_id: "s3".to_owned(),
            remote_id: "Screenshots/capture final.png".to_owned(),
            remote_path: "Screenshots/capture final.png".to_owned(),
            size_bytes: 1,
        };
        let plan = provider.plan_share_link(&object, &ShareOptions::default(), 1_000)?;
        assert_eq!(
            plan,
            S3SharePlan::PublicDirect {
                url: "https://captures.example.com/Screenshots/capture%20final.png".to_owned(),
            }
        );
        assert!(provider.capabilities().direct_file_url);
        Ok(())
    }

    #[test]
    fn presigned_expiration_is_bounded_to_seven_days() -> Result<(), S3Error> {
        let provider = provider(false)?;
        let object = RemoteObject {
            provider_id: "s3".to_owned(),
            remote_id: "Screenshots/capture.png".to_owned(),
            remote_path: "Screenshots/capture.png".to_owned(),
            size_bytes: 1,
        };
        let plan = provider.plan_share_link(
            &object,
            &ShareOptions {
                expires_at_ms: Some(1_000 + 604_800_000),
                ..ShareOptions::default()
            },
            1_000,
        )?;
        assert!(matches!(plan, S3SharePlan::PresignedGet(_)));
        assert!(matches!(
            provider.plan_share_link(
                &object,
                &ShareOptions {
                    expires_at_ms: Some(1_000 + 604_801_000),
                    ..ShareOptions::default()
                },
                1_000,
            ),
            Err(S3Error::ExpirationOutsideSigV4Window { .. })
        ));
        Ok(())
    }

    #[test]
    fn signed_url_must_match_private_endpoint_and_canonical_path() -> Result<(), S3Error> {
        let provider = provider(false)?;
        let object = RemoteObject {
            provider_id: "s3".to_owned(),
            remote_id: "Screenshots/capture.png".to_owned(),
            remote_path: "Screenshots/capture.png".to_owned(),
            size_bytes: 1,
        };
        let plan = provider.plan_share_link(
            &object,
            &ShareOptions {
                expires_at_ms: Some(61_000),
                ..ShareOptions::default()
            },
            1_000,
        )?;
        let signed = "https://0123456789abcdef0123456789abcdef.r2.cloudflarestorage.com/atlas-captures/Screenshots/capture.png?X-Amz-Algorithm=AWS4-HMAC-SHA256";
        let link = provider.complete_share_link(&plan, Some(signed.to_owned()))?;
        assert_eq!(link.expires_at_ms, Some(61_000));
        assert!(matches!(
            provider.complete_share_link(
                &plan,
                Some("https://captures.example.com/Screenshots/capture.png?signature=bad".to_owned()),
            ),
            Err(S3Error::SignedUrlDoesNotMatchPlan)
        ));
        Ok(())
    }

    #[test]
    fn compatible_endpoint_rejects_embedded_scheme() {
        assert!(
            S3Endpoint::compatible("https://storage.example.com", "auto", S3AddressingStyle::Path,).is_err()
        );
    }
}
