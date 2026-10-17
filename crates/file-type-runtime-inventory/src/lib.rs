//! Strict, path-free identity contract for the immutable file-type runtime.
//!
//! This crate validates inventory bytes only. It neither resolves a bundle location nor reads,
//! executes, downloads, or activates an artifact.

use std::fmt;

use atlas_file_type_core::DetectorDescriptor;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use thiserror::Error;

#[path = "signed-macos.rs"]
mod signed_macos;

pub use signed_macos::SignedMacOsInventory;

const SCHEMA: &str = "infinite-viewer/file-type-runtime-inventory";
const SCHEMA_VERSION: u32 = 1;
const COMPONENT: &str = "infinite-viewer-file-type-sidecar";
const BUILD_PROFILE: &str = "release";
const MAGIKA_VERSION: &str = "1.1.0";
const ONNX_RUNTIME_VERSION: &str = "1.24.2";
const DETECTOR_ID: &str = "magika";
const ADAPTER_BASE_VERSION: &str = env!("CARGO_PKG_VERSION");
const MODEL_NAME: &str = "standard_v3_3";
const MODEL_SHA256: &str = "fe2d2eb49c5f88a9e0a6c048e15d6ffdf86235519c2afc535044de433169ec8c";
const MODE: &str = "high-confidence";
const MAX_MANIFEST_BYTES: usize = 256 * 1024;
const MAX_ARTIFACT_BYTES: u64 = 512 * 1024 * 1024;
const BUILD_ID_DOMAIN: &[u8] = b"infinite-viewer/file-type-runtime-build-v1\0";

/// Supported immutable runtime distributions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuntimeTarget {
    /// Apple Silicon macOS runtime.
    MacOsArm64,
    /// 64-bit Windows MSVC runtime.
    WindowsX64,
    /// 64-bit Linux GNU runtime.
    LinuxX64,
}

impl RuntimeTarget {
    /// Returns the exact Rust target triple used by the inventory contract.
    #[must_use]
    pub const fn triple(self) -> &'static str {
        match self {
            Self::MacOsArm64 => "aarch64-apple-darwin",
            Self::WindowsX64 => "x86_64-pc-windows-msvc",
            Self::LinuxX64 => "x86_64-unknown-linux-gnu",
        }
    }

    /// Returns the supported target for the current build, when one exists.
    #[must_use]
    pub const fn current() -> Option<Self> {
        if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            Some(Self::MacOsArm64)
        } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
            Some(Self::WindowsX64)
        } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            Some(Self::LinuxX64)
        } else {
            None
        }
    }

    /// Returns the exact sidecar leaf name for this target.
    #[must_use]
    pub const fn sidecar_name(self) -> &'static str {
        expected_artifacts(self)[0].name
    }

    /// Returns pinned adjacent ONNX Runtime libraries for this target.
    pub fn pinned_runtime_artifacts(self) -> impl Iterator<Item = (&'static str, Sha256Digest)> {
        expected_artifacts(self).iter().filter_map(|artifact| {
            if artifact.role != RuntimeArtifactRole::Runtime {
                return None;
            }
            let digest = Sha256Digest::from_lower_hex(artifact.pinned_sha256?).ok()?;
            Some((artifact.name, digest))
        })
    }
}

/// Role of one executable runtime artifact.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuntimeArtifactRole {
    /// Dedicated file-type worker executable.
    Sidecar,
    /// Adjacent native inference runtime.
    Runtime,
}

/// Exact SHA-256 digest.
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub struct Sha256Digest([u8; 32]);

impl Sha256Digest {
    /// Parses a lowercase hexadecimal SHA-256 digest.
    ///
    /// # Errors
    ///
    /// Returns a redacted contract error for malformed or non-canonical input.
    pub fn from_lower_hex(value: &str) -> Result<Self, RuntimeInventoryError> {
        if value.len() != 64
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        {
            return Err(RuntimeInventoryError);
        }
        let mut bytes = [0_u8; 32];
        for (index, pair) in value.as_bytes().chunks_exact(2).enumerate() {
            bytes[index] = (hex_nibble(pair[0])? << 4) | hex_nibble(pair[1])?;
        }
        Ok(Self(bytes))
    }

    /// Returns the digest bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Returns canonical lowercase hexadecimal.
    #[must_use]
    pub fn to_lower_hex(self) -> String {
        let mut value = String::with_capacity(64);
        for byte in self.0 {
            use fmt::Write as _;
            let _ = write!(value, "{byte:02x}");
        }
        value
    }

    /// Creates a digest from exactly 32 nonzero bytes.
    ///
    /// # Errors
    ///
    /// Returns a redacted contract error for an all-zero digest.
    pub fn from_bytes(bytes: [u8; 32]) -> Result<Self, RuntimeInventoryError> {
        if bytes.iter().all(|byte| *byte == 0) {
            return Err(RuntimeInventoryError);
        }
        Ok(Self(bytes))
    }
}

impl fmt::Debug for Sha256Digest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Sha256Digest([redacted])")
    }
}

/// Externally supplied trust anchor for exact inventory bytes.
///
/// A caller must obtain this value from immutable build or bundle metadata, never from the
/// inventory being validated.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct ExpectedManifestIdentity(Sha256Digest);

impl ExpectedManifestIdentity {
    /// Parses an externally provisioned lowercase hexadecimal SHA-256 trust anchor.
    ///
    /// # Errors
    ///
    /// Returns a redacted contract error for malformed or non-canonical input.
    pub fn from_lower_hex(value: &str) -> Result<Self, RuntimeInventoryError> {
        Sha256Digest::from_lower_hex(value).map(Self)
    }
}

impl fmt::Debug for ExpectedManifestIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ExpectedManifestIdentity([redacted])")
    }
}

/// One validated executable artifact, identified without a filesystem path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimeArtifact {
    name: &'static str,
    role: RuntimeArtifactRole,
    bytes: u64,
    sha256: Sha256Digest,
}

impl RuntimeArtifact {
    /// Returns the exact allowlisted leaf name.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// Returns the artifact role.
    #[must_use]
    pub const fn role(&self) -> RuntimeArtifactRole {
        self.role
    }

    /// Returns the exact expected byte length.
    #[must_use]
    pub const fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Returns the exact expected SHA-256 digest.
    #[must_use]
    pub const fn sha256(&self) -> Sha256Digest {
        self.sha256
    }
}

/// Exact detector identity bound to the worker binary and embedded model.
#[derive(Clone, Eq, PartialEq)]
pub struct RuntimeDescriptorIdentity {
    detector_id: &'static str,
    cache_adapter_version: String,
    cache_model_version: String,
    mode: &'static str,
    binary_sha256: Sha256Digest,
    model_sha256: Sha256Digest,
}

impl fmt::Debug for RuntimeDescriptorIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RuntimeDescriptorIdentity")
            .field("detector_id", &self.detector_id)
            .field("protocol", &"[identity-redacted]")
            .field("effective", &"[identity-redacted]")
            .field("mode", &self.mode)
            .field("binary_sha256", &self.binary_sha256)
            .field("model_sha256", &self.model_sha256)
            .finish_non_exhaustive()
    }
}

impl RuntimeDescriptorIdentity {
    /// Builds Magika cache and protocol identity from the worker binary and embedded model hashes.
    #[must_use]
    pub fn from_binary_and_model(binary_sha256: Sha256Digest, model_sha256: Sha256Digest) -> Self {
        Self {
            detector_id: DETECTOR_ID,
            cache_adapter_version: format!(
                "{ADAPTER_BASE_VERSION}+binary.sha256.{}",
                binary_sha256.to_lower_hex()
            ),
            cache_model_version: format!("{MODEL_NAME}+sha256.{}", model_sha256.to_lower_hex()),
            mode: MODE,
            binary_sha256,
            model_sha256,
        }
    }

    /// Builds the descriptor emitted by and expected from the current worker protocol.
    ///
    /// # Errors
    ///
    /// Returns a redacted contract error if the pinned protocol descriptor becomes invalid.
    pub fn protocol_descriptor(&self) -> Result<DetectorDescriptor, RuntimeInventoryError> {
        DetectorDescriptor::new(self.detector_id, ADAPTER_BASE_VERSION, MODEL_NAME, self.mode)
            .map_err(|_| RuntimeInventoryError)
    }

    /// Builds the SHA-enriched descriptor that must key scheduler and catalogue caches.
    ///
    /// This value is intentionally distinct from [`Self::protocol_descriptor`]: the worker emits
    /// the stable protocol version while cache identity must change with either binary or model.
    ///
    /// # Errors
    ///
    /// Returns a redacted contract error if the canonical cache descriptor becomes invalid.
    pub fn cache_descriptor(&self) -> Result<DetectorDescriptor, RuntimeInventoryError> {
        DetectorDescriptor::new(
            self.detector_id,
            self.cache_adapter_version.clone(),
            self.cache_model_version.clone(),
            self.mode,
        )
        .map_err(|_| RuntimeInventoryError)
    }

    /// Returns the worker binary digest bound to this descriptor.
    #[must_use]
    pub const fn binary_sha256(&self) -> Sha256Digest {
        self.binary_sha256
    }

    /// Returns the embedded model digest bound to this descriptor.
    #[must_use]
    pub const fn model_sha256(&self) -> Sha256Digest {
        self.model_sha256
    }
}

/// Fully validated, path-free immutable runtime inventory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimeInventory {
    target: RuntimeTarget,
    source_git_sha: String,
    build_identity: Sha256Digest,
    manifest_identity: Sha256Digest,
    descriptor: RuntimeDescriptorIdentity,
    artifacts: Vec<RuntimeArtifact>,
}

impl RuntimeInventory {
    /// Parses and validates an inventory for an explicitly expected target.
    ///
    /// The SHA-256 of the exact input bytes must match an externally provisioned identity before
    /// JSON decoding. The input is strictly bounded and unknown fields are rejected at every level.
    ///
    /// # Errors
    ///
    /// Returns a redacted error for malformed input, target mismatch, unsupported names, duplicate
    /// artifacts, invalid sizes or hashes, or inconsistent source/build/descriptor identities.
    pub fn parse(
        bytes: &[u8],
        expected_target: RuntimeTarget,
        expected_manifest: ExpectedManifestIdentity,
    ) -> Result<Self, RuntimeInventoryError> {
        if bytes.is_empty() || bytes.len() > MAX_MANIFEST_BYTES {
            return Err(RuntimeInventoryError);
        }
        let manifest_identity = Sha256Digest(Sha256::digest(bytes).into());
        if manifest_identity != expected_manifest.0 {
            return Err(RuntimeInventoryError);
        }
        let wire: InventoryWire = serde_json::from_slice(bytes).map_err(|_| RuntimeInventoryError)?;
        validate_wire(wire, expected_target, manifest_identity)
    }

    /// Returns the target distribution.
    #[must_use]
    pub const fn target(&self) -> RuntimeTarget {
        self.target
    }

    /// Returns the immutable source Git identity.
    #[must_use]
    pub fn source_git_sha(&self) -> &str {
        &self.source_git_sha
    }

    /// Returns the derived build identity.
    #[must_use]
    pub const fn build_identity(&self) -> Sha256Digest {
        self.build_identity
    }

    /// Returns the identity of the exact manifest bytes.
    #[must_use]
    pub const fn manifest_identity(&self) -> Sha256Digest {
        self.manifest_identity
    }

    /// Returns the exact detector identity.
    #[must_use]
    pub const fn descriptor(&self) -> &RuntimeDescriptorIdentity {
        &self.descriptor
    }

    /// Returns the exact ordered runtime artifact inventory.
    #[must_use]
    pub fn artifacts(&self) -> &[RuntimeArtifact] {
        &self.artifacts
    }
}

/// Redacted invalid runtime inventory error.
#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
#[error("file type runtime inventory is invalid")]
pub struct RuntimeInventoryError;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct InventoryWire {
    schema: String,
    schema_version: u32,
    component: String,
    target: String,
    source_git_sha: String,
    build_profile: String,
    build_identity: String,
    magika_version: String,
    onnx_runtime_version: String,
    descriptor: DescriptorWire,
    artifacts: Vec<ArtifactWire>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DescriptorWire {
    detector_id: String,
    protocol_adapter_version: String,
    protocol_model_version: String,
    cache_adapter_version: String,
    cache_model_version: String,
    mode: String,
    binary_sha256: String,
    model_sha256: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ArtifactWire {
    name: String,
    role: String,
    bytes: u64,
    sha256: String,
}

#[derive(Clone, Copy)]
struct ExpectedArtifact {
    name: &'static str,
    role: RuntimeArtifactRole,
    pinned_sha256: Option<&'static str>,
}

const MACOS_ARTIFACTS: [ExpectedArtifact; 2] = [
    ExpectedArtifact {
        name: "atlas-file-type-worker",
        role: RuntimeArtifactRole::Sidecar,
        pinned_sha256: None,
    },
    ExpectedArtifact {
        name: "libonnxruntime.dylib",
        role: RuntimeArtifactRole::Runtime,
        pinned_sha256: Some("87df6f94dd559ea958748adc80fd4c46d91c52bc025771f513291d155539590a"),
    },
];

const WINDOWS_ARTIFACTS: [ExpectedArtifact; 3] = [
    ExpectedArtifact {
        name: "atlas-file-type-worker.exe",
        role: RuntimeArtifactRole::Sidecar,
        pinned_sha256: None,
    },
    ExpectedArtifact {
        name: "onnxruntime.dll",
        role: RuntimeArtifactRole::Runtime,
        pinned_sha256: Some("114947d633e6844ce3c4b51ef6678f776628571d08a5763859c61642c8dcca9c"),
    },
    ExpectedArtifact {
        name: "onnxruntime_providers_shared.dll",
        role: RuntimeArtifactRole::Runtime,
        pinned_sha256: Some("c10763a3764f5c292072533560c341565be64f38fd2807ed5035cd177d3bbb26"),
    },
];

const LINUX_ARTIFACTS: [ExpectedArtifact; 2] = [
    ExpectedArtifact {
        name: "atlas-file-type-worker",
        role: RuntimeArtifactRole::Sidecar,
        pinned_sha256: None,
    },
    ExpectedArtifact {
        name: "libonnxruntime.so",
        role: RuntimeArtifactRole::Runtime,
        pinned_sha256: Some("ffc84d48e845cf0b562ba4ea5ca32aaafc0d4069019fef4f63095b307d0270ad"),
    },
];

fn validate_wire(
    wire: InventoryWire,
    target: RuntimeTarget,
    manifest_identity: Sha256Digest,
) -> Result<RuntimeInventory, RuntimeInventoryError> {
    if wire.schema != SCHEMA
        || wire.schema_version != SCHEMA_VERSION
        || wire.component != COMPONENT
        || wire.target != target.triple()
        || wire.build_profile != BUILD_PROFILE
        || wire.magika_version != MAGIKA_VERSION
        || wire.onnx_runtime_version != ONNX_RUNTIME_VERSION
        || !valid_git_sha(&wire.source_git_sha)
        || wire.descriptor.detector_id != DETECTOR_ID
        || wire.descriptor.protocol_adapter_version != ADAPTER_BASE_VERSION
        || wire.descriptor.protocol_model_version != MODEL_NAME
        || wire.descriptor.mode != MODE
        || wire.descriptor.model_sha256 != MODEL_SHA256
    {
        return Err(RuntimeInventoryError);
    }
    let binary_sha256 = Sha256Digest::from_lower_hex(&wire.descriptor.binary_sha256)?;
    let model_sha256 = Sha256Digest::from_lower_hex(&wire.descriptor.model_sha256)?;
    let descriptor = descriptor_identity(binary_sha256, model_sha256);
    if wire.descriptor.cache_adapter_version != descriptor.cache_adapter_version
        || wire.descriptor.cache_model_version != descriptor.cache_model_version
    {
        return Err(RuntimeInventoryError);
    }
    let expected = expected_artifacts(target);
    if wire.artifacts.len() != expected.len() {
        return Err(RuntimeInventoryError);
    }
    let mut artifacts = Vec::with_capacity(expected.len());
    for (artifact, expected) in wire.artifacts.into_iter().zip(expected) {
        let role = parse_role(&artifact.role)?;
        let sha256 = Sha256Digest::from_lower_hex(&artifact.sha256)?;
        if artifact.name != expected.name
            || role != expected.role
            || artifact.bytes == 0
            || artifact.bytes > MAX_ARTIFACT_BYTES
            || expected
                .pinned_sha256
                .is_some_and(|value| value != artifact.sha256)
            || (role == RuntimeArtifactRole::Sidecar && sha256 != binary_sha256)
        {
            return Err(RuntimeInventoryError);
        }
        artifacts.push(RuntimeArtifact {
            name: expected.name,
            role,
            bytes: artifact.bytes,
            sha256,
        });
    }
    let build_identity = Sha256Digest::from_lower_hex(&wire.build_identity)?;
    if build_identity != derive_build_identity(target, &wire.source_git_sha, binary_sha256, model_sha256) {
        return Err(RuntimeInventoryError);
    }
    Ok(RuntimeInventory {
        target,
        source_git_sha: wire.source_git_sha,
        build_identity,
        manifest_identity,
        descriptor,
        artifacts,
    })
}

const fn expected_artifacts(target: RuntimeTarget) -> &'static [ExpectedArtifact] {
    match target {
        RuntimeTarget::MacOsArm64 => &MACOS_ARTIFACTS,
        RuntimeTarget::WindowsX64 => &WINDOWS_ARTIFACTS,
        RuntimeTarget::LinuxX64 => &LINUX_ARTIFACTS,
    }
}

fn parse_role(value: &str) -> Result<RuntimeArtifactRole, RuntimeInventoryError> {
    match value {
        "sidecar" => Ok(RuntimeArtifactRole::Sidecar),
        "runtime" => Ok(RuntimeArtifactRole::Runtime),
        _ => Err(RuntimeInventoryError),
    }
}

fn derive_build_identity(
    target: RuntimeTarget,
    source_git_sha: &str,
    binary_sha256: Sha256Digest,
    model_sha256: Sha256Digest,
) -> Sha256Digest {
    let mut digest = Sha256::new();
    digest.update(BUILD_ID_DOMAIN);
    digest.update(target.triple().as_bytes());
    digest.update([0]);
    digest.update(source_git_sha.as_bytes());
    digest.update([0]);
    digest.update(ADAPTER_BASE_VERSION.as_bytes());
    digest.update([0]);
    digest.update(binary_sha256.as_bytes());
    digest.update(model_sha256.as_bytes());
    Sha256Digest(digest.finalize().into())
}

fn descriptor_identity(binary_sha256: Sha256Digest, model_sha256: Sha256Digest) -> RuntimeDescriptorIdentity {
    RuntimeDescriptorIdentity::from_binary_and_model(binary_sha256, model_sha256)
}

/// Returns the pinned SHA-256 of the embedded Magika `standard_v3_3` model.
///
/// # Errors
///
/// Returns a redacted contract error if the compile-time model pin is not canonical.
pub fn pinned_model_sha256() -> Result<Sha256Digest, RuntimeInventoryError> {
    Sha256Digest::from_lower_hex(MODEL_SHA256)
}

fn valid_git_sha(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}

const fn hex_nibble(value: u8) -> Result<u8, RuntimeInventoryError> {
    match value {
        b'0'..=b'9' => Ok(value - b'0'),
        b'a'..=b'f' => Ok(value - b'a' + 10),
        _ => Err(RuntimeInventoryError),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const SOURCE_GIT_SHA: &str = "0123456789abcdef0123456789abcdef01234567";
    const BINARY_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn manifest(target: RuntimeTarget) -> Value {
        let binary = Sha256Digest::from_lower_hex(BINARY_SHA256)
            .unwrap_or_else(|error| unreachable!("fixture digest must be valid: {error}"));
        let model = Sha256Digest::from_lower_hex(MODEL_SHA256)
            .unwrap_or_else(|error| unreachable!("model digest must be valid: {error}"));
        let descriptor = descriptor_identity(binary, model);
        let artifacts = expected_artifacts(target)
            .iter()
            .map(|artifact| {
                json!({
                    "name": artifact.name,
                    "role": match artifact.role {
                        RuntimeArtifactRole::Sidecar => "sidecar",
                        RuntimeArtifactRole::Runtime => "runtime",
                    },
                    "bytes": 42,
                    "sha256": artifact.pinned_sha256.unwrap_or(BINARY_SHA256),
                })
            })
            .collect::<Vec<_>>();
        json!({
            "schema": SCHEMA,
            "schemaVersion": SCHEMA_VERSION,
            "component": COMPONENT,
            "target": target.triple(),
            "sourceGitSha": SOURCE_GIT_SHA,
            "buildProfile": BUILD_PROFILE,
            "buildIdentity": derive_build_identity(target, SOURCE_GIT_SHA, binary, model).to_lower_hex(),
            "magikaVersion": MAGIKA_VERSION,
            "onnxRuntimeVersion": ONNX_RUNTIME_VERSION,
            "descriptor": {
                "detectorId": DETECTOR_ID,
                "protocolAdapterVersion": ADAPTER_BASE_VERSION,
                "protocolModelVersion": MODEL_NAME,
                "cacheAdapterVersion": descriptor.cache_adapter_version,
                "cacheModelVersion": descriptor.cache_model_version,
                "mode": MODE,
                "binarySha256": BINARY_SHA256,
                "modelSha256": MODEL_SHA256,
            },
            "artifacts": artifacts,
        })
    }

    fn parse(value: &Value, target: RuntimeTarget) -> Result<RuntimeInventory, RuntimeInventoryError> {
        let bytes =
            serde_json::to_vec(value).unwrap_or_else(|error| unreachable!("fixture must serialize: {error}"));
        RuntimeInventory::parse(&bytes, target, anchor(&bytes))
    }

    fn anchor(bytes: &[u8]) -> ExpectedManifestIdentity {
        ExpectedManifestIdentity(Sha256Digest(Sha256::digest(bytes).into()))
    }

    #[test]
    fn parses_exact_inventories_for_supported_targets() {
        for target in [
            RuntimeTarget::MacOsArm64,
            RuntimeTarget::WindowsX64,
            RuntimeTarget::LinuxX64,
        ] {
            let value = manifest(target);
            let bytes = serde_json::to_vec(&value)
                .unwrap_or_else(|error| unreachable!("fixture must serialize: {error}"));
            let inventory = RuntimeInventory::parse(&bytes, target, anchor(&bytes))
                .unwrap_or_else(|error| unreachable!("inventory must validate: {error}"));
            assert_eq!(inventory.target(), target);
            assert_eq!(inventory.source_git_sha(), SOURCE_GIT_SHA);
            assert_eq!(inventory.artifacts().len(), expected_artifacts(target).len());
            assert_eq!(
                inventory.manifest_identity(),
                Sha256Digest(Sha256::digest(&bytes).into())
            );
            let protocol_descriptor = inventory
                .descriptor()
                .protocol_descriptor()
                .unwrap_or_else(|error| unreachable!("descriptor must validate: {error}"));
            assert_eq!(protocol_descriptor.detector_id(), DETECTOR_ID);
            assert_eq!(protocol_descriptor.adapter_version(), ADAPTER_BASE_VERSION);
            assert_eq!(protocol_descriptor.model_version(), MODEL_NAME);
            assert_eq!(protocol_descriptor.mode(), MODE);
            let cache_descriptor = inventory
                .descriptor()
                .cache_descriptor()
                .unwrap_or_else(|error| unreachable!("descriptor must validate: {error}"));
            assert_eq!(
                cache_descriptor.adapter_version(),
                format!("{ADAPTER_BASE_VERSION}+binary.sha256.{BINARY_SHA256}")
            );
            assert_eq!(
                cache_descriptor.model_version(),
                format!("{MODEL_NAME}+sha256.{MODEL_SHA256}")
            );
            assert_eq!(cache_descriptor.mode(), MODE);
        }
    }

    #[test]
    fn linux_x64_pins_the_shared_object_and_is_current_on_this_host() {
        let artifacts = expected_artifacts(RuntimeTarget::LinuxX64);
        assert_eq!(artifacts[1].name, "libonnxruntime.so");
        assert_eq!(
            artifacts[1].pinned_sha256,
            Some("ffc84d48e845cf0b562ba4ea5ca32aaafc0d4069019fef4f63095b307d0270ad")
        );
        assert_eq!(RuntimeTarget::LinuxX64.triple(), "x86_64-unknown-linux-gnu");
        assert_eq!(RuntimeTarget::LinuxX64.sidecar_name(), "atlas-file-type-worker");
        let runtimes: Vec<_> = RuntimeTarget::LinuxX64.pinned_runtime_artifacts().collect();
        assert_eq!(runtimes.len(), 1);
        assert_eq!(runtimes[0].0, "libonnxruntime.so");
        assert_eq!(
            runtimes[0].1.to_lower_hex(),
            "ffc84d48e845cf0b562ba4ea5ca32aaafc0d4069019fef4f63095b307d0270ad"
        );
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        assert_eq!(RuntimeTarget::current(), Some(RuntimeTarget::LinuxX64));
    }

    #[test]
    fn digest_from_bytes_rejects_all_zero_and_round_trips() {
        assert!(Sha256Digest::from_bytes([0; 32]).is_err());
        let digest = Sha256Digest::from_bytes([7; 32])
            .unwrap_or_else(|error| unreachable!("nonzero digest must parse: {error}"));
        assert_eq!(digest.as_bytes(), &[7; 32]);
        let model = pinned_model_sha256()
            .unwrap_or_else(|error| unreachable!("pinned model digest must parse: {error}"));
        assert_eq!(model.to_lower_hex(), MODEL_SHA256);
    }

    #[test]
    fn effective_descriptor_changes_with_binary_or_model_identity() {
        let binary_a = Sha256Digest::from_lower_hex(BINARY_SHA256)
            .unwrap_or_else(|error| unreachable!("fixture digest must be valid: {error}"));
        let binary_b_hex = "b".repeat(64);
        let binary_b = Sha256Digest::from_lower_hex(&binary_b_hex)
            .unwrap_or_else(|error| unreachable!("fixture digest must be valid: {error}"));
        let model_a = Sha256Digest::from_lower_hex(MODEL_SHA256)
            .unwrap_or_else(|error| unreachable!("model digest must be valid: {error}"));
        let model_b = Sha256Digest::from_lower_hex(&"c".repeat(64))
            .unwrap_or_else(|error| unreachable!("fixture digest must be valid: {error}"));
        let cached = descriptor_identity(binary_a, model_a)
            .cache_descriptor()
            .unwrap_or_else(|error| unreachable!("descriptor must validate: {error}"));
        let changed_binary = descriptor_identity(binary_b, model_a)
            .cache_descriptor()
            .unwrap_or_else(|error| unreachable!("descriptor must validate: {error}"));
        let changed_model = descriptor_identity(binary_a, model_b)
            .cache_descriptor()
            .unwrap_or_else(|error| unreachable!("descriptor must validate: {error}"));
        assert_ne!(cached, changed_binary);
        assert_ne!(cached, changed_model);
        let conceptual_cache = [(cached, "old-result")];
        assert!(
            conceptual_cache
                .iter()
                .all(|(descriptor, _)| descriptor != &changed_binary)
        );
        assert!(
            conceptual_cache
                .iter()
                .all(|(descriptor, _)| descriptor != &changed_model)
        );

        let old_inventory = parse(&manifest(RuntimeTarget::MacOsArm64), RuntimeTarget::MacOsArm64)
            .unwrap_or_else(|error| unreachable!("fixture must validate: {error}"));
        let mut changed_manifest = manifest(RuntimeTarget::MacOsArm64);
        changed_manifest["descriptor"]["cacheAdapterVersion"] =
            json!(descriptor_identity(binary_b, model_a).cache_adapter_version);
        changed_manifest["descriptor"]["binarySha256"] = json!(binary_b_hex);
        changed_manifest["artifacts"][0]["sha256"] = json!(binary_b_hex);
        changed_manifest["buildIdentity"] = json!(
            derive_build_identity(RuntimeTarget::MacOsArm64, SOURCE_GIT_SHA, binary_b, model_a)
                .to_lower_hex()
        );
        let changed_inventory = parse(&changed_manifest, RuntimeTarget::MacOsArm64)
            .unwrap_or_else(|error| unreachable!("changed binary inventory must validate: {error}"));
        assert_ne!(
            old_inventory
                .descriptor()
                .cache_descriptor()
                .unwrap_or_else(|error| unreachable!("descriptor must validate: {error}")),
            changed_inventory
                .descriptor()
                .cache_descriptor()
                .unwrap_or_else(|error| unreachable!("descriptor must validate: {error}"))
        );
        assert_eq!(
            old_inventory
                .descriptor()
                .protocol_descriptor()
                .unwrap_or_else(|error| unreachable!("descriptor must validate: {error}")),
            changed_inventory
                .descriptor()
                .protocol_descriptor()
                .unwrap_or_else(|error| unreachable!("descriptor must validate: {error}"))
        );
    }

    #[test]
    fn rejects_malformed_unknown_and_oversized_input() {
        assert!(
            RuntimeInventory::parse(b"not-json", RuntimeTarget::MacOsArm64, anchor(b"not-json")).is_err()
        );
        let mut value = manifest(RuntimeTarget::MacOsArm64);
        value["cwd"] = json!("/private/secret");
        assert!(parse(&value, RuntimeTarget::MacOsArm64).is_err());
        let oversized = vec![b' '; MAX_MANIFEST_BYTES + 1];
        assert!(RuntimeInventory::parse(&oversized, RuntimeTarget::MacOsArm64, anchor(&oversized)).is_err());
    }

    #[test]
    fn rejects_duplicate_and_traversing_artifact_names() {
        let mut duplicate = manifest(RuntimeTarget::MacOsArm64);
        duplicate["artifacts"][1] = duplicate["artifacts"][0].clone();
        assert!(parse(&duplicate, RuntimeTarget::MacOsArm64).is_err());

        let mut traversal = manifest(RuntimeTarget::MacOsArm64);
        traversal["artifacts"][0]["name"] = json!("../atlas-file-type-worker");
        assert!(parse(&traversal, RuntimeTarget::MacOsArm64).is_err());
    }

    #[test]
    fn rejects_wrong_or_unknown_target() {
        let value = manifest(RuntimeTarget::MacOsArm64);
        assert!(parse(&value, RuntimeTarget::WindowsX64).is_err());
        let mut unknown = value;
        unknown["target"] = json!("aarch64-unknown-linux-gnu");
        assert!(parse(&unknown, RuntimeTarget::MacOsArm64).is_err());
    }

    #[test]
    fn rejects_pinned_runtime_and_descriptor_hash_mismatches() {
        let mut runtime = manifest(RuntimeTarget::MacOsArm64);
        runtime["artifacts"][1]["sha256"] = json!(BINARY_SHA256);
        assert!(parse(&runtime, RuntimeTarget::MacOsArm64).is_err());

        let mut binary = manifest(RuntimeTarget::MacOsArm64);
        binary["descriptor"]["binarySha256"] = json!("b".repeat(64));
        assert!(parse(&binary, RuntimeTarget::MacOsArm64).is_err());

        let mut model = manifest(RuntimeTarget::MacOsArm64);
        model["descriptor"]["modelSha256"] = json!("b".repeat(64));
        assert!(parse(&model, RuntimeTarget::MacOsArm64).is_err());
    }

    #[test]
    fn externally_anchored_manifest_rejects_a_self_consistent_replacement() {
        let original_bytes = serde_json::to_vec(&manifest(RuntimeTarget::MacOsArm64))
            .unwrap_or_else(|error| unreachable!("fixture must serialize: {error}"));
        let original_anchor = anchor(&original_bytes);
        let binary_hex = "b".repeat(64);
        let binary = Sha256Digest::from_lower_hex(&binary_hex)
            .unwrap_or_else(|error| unreachable!("fixture digest must be valid: {error}"));
        let model = Sha256Digest::from_lower_hex(MODEL_SHA256)
            .unwrap_or_else(|error| unreachable!("model digest must be valid: {error}"));
        let mut replacement = manifest(RuntimeTarget::MacOsArm64);
        replacement["descriptor"]["cacheAdapterVersion"] =
            json!(descriptor_identity(binary, model).cache_adapter_version);
        replacement["descriptor"]["binarySha256"] = json!(binary_hex);
        replacement["artifacts"][0]["sha256"] = json!(binary_hex);
        replacement["buildIdentity"] = json!(
            derive_build_identity(RuntimeTarget::MacOsArm64, SOURCE_GIT_SHA, binary, model).to_lower_hex()
        );
        let replacement_bytes = serde_json::to_vec(&replacement)
            .unwrap_or_else(|error| unreachable!("replacement must serialize: {error}"));
        RuntimeInventory::parse(
            &replacement_bytes,
            RuntimeTarget::MacOsArm64,
            anchor(&replacement_bytes),
        )
        .unwrap_or_else(|error| unreachable!("replacement is internally consistent: {error}"));
        let error = RuntimeInventory::parse(&replacement_bytes, RuntimeTarget::MacOsArm64, original_anchor)
            .err()
            .unwrap_or_else(|| unreachable!("old trust anchor must reject replacement"));
        let rendered = format!("{error:?} {error} {original_anchor:?}");
        assert!(!rendered.contains(&binary_hex));
        assert!(!rendered.contains(&Sha256Digest(Sha256::digest(&original_bytes).into()).to_lower_hex()));
        assert!(ExpectedManifestIdentity::from_lower_hex(&"A".repeat(64)).is_err());
    }

    #[test]
    fn rejects_wrong_descriptor_and_build_identity() {
        for field in [
            "detectorId",
            "protocolAdapterVersion",
            "protocolModelVersion",
            "cacheAdapterVersion",
            "cacheModelVersion",
            "mode",
        ] {
            let mut value = manifest(RuntimeTarget::MacOsArm64);
            value["descriptor"][field] = json!("wrong");
            assert!(parse(&value, RuntimeTarget::MacOsArm64).is_err());
        }
        let mut value = manifest(RuntimeTarget::MacOsArm64);
        value["buildIdentity"] = json!("b".repeat(64));
        assert!(parse(&value, RuntimeTarget::MacOsArm64).is_err());

        let mut stale_binary_descriptor = manifest(RuntimeTarget::MacOsArm64);
        let binary = Sha256Digest::from_lower_hex(&"b".repeat(64))
            .unwrap_or_else(|error| unreachable!("fixture digest must be valid: {error}"));
        let model = Sha256Digest::from_lower_hex(MODEL_SHA256)
            .unwrap_or_else(|error| unreachable!("model digest must be valid: {error}"));
        stale_binary_descriptor["descriptor"]["binarySha256"] = json!("b".repeat(64));
        stale_binary_descriptor["artifacts"][0]["sha256"] = json!("b".repeat(64));
        stale_binary_descriptor["buildIdentity"] = json!(
            derive_build_identity(RuntimeTarget::MacOsArm64, SOURCE_GIT_SHA, binary, model).to_lower_hex()
        );
        assert!(parse(&stale_binary_descriptor, RuntimeTarget::MacOsArm64).is_err());
    }

    #[test]
    fn debug_and_errors_never_retain_injected_paths() {
        let secret = "/Users/private/source/cache/runtime.dll";
        let mut value = manifest(RuntimeTarget::MacOsArm64);
        value["descriptor"]["path"] = json!(secret);
        let error = parse(&value, RuntimeTarget::MacOsArm64)
            .err()
            .unwrap_or_else(|| unreachable!("unknown path must be rejected"));
        let rendered = format!("{error:?} {error}");
        assert!(!rendered.contains(secret));

        let inventory = parse(&manifest(RuntimeTarget::MacOsArm64), RuntimeTarget::MacOsArm64)
            .unwrap_or_else(|error| unreachable!("fixture must validate: {error}"));
        let rendered = format!("{inventory:?}");
        assert!(!rendered.contains("/Users/"));
        assert!(!rendered.contains("cache"));
        assert!(!rendered.contains(BINARY_SHA256));
    }
}
