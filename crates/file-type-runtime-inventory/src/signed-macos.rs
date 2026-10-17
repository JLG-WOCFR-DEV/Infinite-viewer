//! Explicit version 2 contract for the macOS Developer ID distribution recipe.

use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::{
    ADAPTER_BASE_VERSION, ArtifactWire, BUILD_PROFILE, COMPONENT, DETECTOR_ID, DescriptorWire,
    ExpectedManifestIdentity, MACOS_ARTIFACTS, MAGIKA_VERSION, MAX_ARTIFACT_BYTES, MAX_MANIFEST_BYTES, MODE,
    MODEL_NAME, MODEL_SHA256, ONNX_RUNTIME_VERSION, RuntimeArtifact, RuntimeDescriptorIdentity,
    RuntimeInventoryError, RuntimeTarget, SCHEMA, Sha256Digest, parse_role, valid_git_sha,
};

const BUILD_ID_DOMAIN: &[u8] = b"infinite-viewer/file-type-runtime-signed-macos-build-v2\0";

/// Validated inventory bytes for the signed macOS Apple Silicon recipe.
///
/// Parsing does not inspect files or authenticate signatures. The caller must separately verify
/// the application and each component against compiled Developer ID requirements, then verify
/// the exact artifact bytes before every launch. The manifest cannot choose those requirements.
/// This type cannot be parsed through or converted into the version 1 development inventory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignedMacOsInventory {
    source_git_sha: String,
    build_identity: Sha256Digest,
    manifest_identity: Sha256Digest,
    upstream_onnx_runtime_sha256: Sha256Digest,
    descriptor: RuntimeDescriptorIdentity,
    artifacts: [RuntimeArtifact; 2],
}

impl SignedMacOsInventory {
    /// Validates a version 2 manifest against an independently supplied build anchor.
    ///
    /// The anchor must come from the authentic main executable's build, never from this input.
    /// The signed artifact hashes may differ from the upstream runtime hash; its provenance pin
    /// remains mandatory and distinct. Successful parsing is not proof of a signature or file.
    ///
    /// # Errors
    ///
    /// Returns a redacted contract error for a wrong anchor, size, schema, fixed identity, artifact
    /// list, upstream pin, or derived build/cache identity. Version 1 and other targets are refused.
    pub fn parse(
        bytes: &[u8],
        expected_manifest: ExpectedManifestIdentity,
    ) -> Result<Self, RuntimeInventoryError> {
        if bytes.is_empty() || bytes.len() > MAX_MANIFEST_BYTES {
            return Err(RuntimeInventoryError);
        }
        let manifest_identity = Sha256Digest(Sha256::digest(bytes).into());
        if manifest_identity != expected_manifest.0 {
            return Err(RuntimeInventoryError);
        }
        let wire: SignedInventoryWire = serde_json::from_slice(bytes).map_err(|_| RuntimeInventoryError)?;
        validate_header(&wire)?;
        let upstream_onnx_runtime_sha256 = nonzero_digest(&wire.upstream_onnx_runtime_sha256)?;
        let artifacts = validate_artifacts(wire.artifacts)?;
        let model_sha256 = nonzero_digest(&wire.descriptor.model_sha256)?;
        let build_identity = derive_build_identity(
            &wire.source_git_sha,
            upstream_onnx_runtime_sha256,
            model_sha256,
            &artifacts,
        );
        if nonzero_digest(&wire.build_identity)? != build_identity
            || nonzero_digest(&wire.descriptor.binary_sha256)? != artifacts[0].sha256
        {
            return Err(RuntimeInventoryError);
        }
        let descriptor = RuntimeDescriptorIdentity {
            detector_id: DETECTOR_ID,
            cache_adapter_version: format!(
                "{ADAPTER_BASE_VERSION}+signed-build.sha256.{}",
                build_identity.to_lower_hex()
            ),
            cache_model_version: format!("{MODEL_NAME}+sha256.{}", model_sha256.to_lower_hex()),
            mode: MODE,
            binary_sha256: artifacts[0].sha256,
            model_sha256,
        };
        if wire.descriptor.cache_adapter_version != descriptor.cache_adapter_version
            || wire.descriptor.cache_model_version != descriptor.cache_model_version
        {
            return Err(RuntimeInventoryError);
        }
        Ok(Self {
            source_git_sha: wire.source_git_sha,
            build_identity,
            manifest_identity,
            upstream_onnx_runtime_sha256,
            descriptor,
            artifacts,
        })
    }

    /// Returns the only supported signed distribution target.
    #[must_use]
    pub const fn target() -> RuntimeTarget {
        RuntimeTarget::MacOsArm64
    }

    /// Returns the source commit recorded by the recipe.
    #[must_use]
    pub fn source_git_sha(&self) -> &str {
        &self.source_git_sha
    }

    /// Returns the domain-separated identity covering all signed artifacts and detector versions.
    #[must_use]
    pub const fn build_identity(&self) -> Sha256Digest {
        self.build_identity
    }

    /// Returns the identity of the exact manifest bytes, including serialization and whitespace.
    #[must_use]
    pub const fn manifest_identity(&self) -> Sha256Digest {
        self.manifest_identity
    }

    /// Returns the upstream ONNX provenance pin, distinct from the distributed file digest.
    ///
    /// The recipe must prove the transformation from this upstream file to the signed artifact.
    #[must_use]
    pub const fn upstream_onnx_runtime_sha256(&self) -> Sha256Digest {
        self.upstream_onnx_runtime_sha256
    }

    /// Returns the stable worker protocol descriptor and the full-build cache descriptor.
    #[must_use]
    pub const fn descriptor(&self) -> &RuntimeDescriptorIdentity {
        &self.descriptor
    }

    /// Returns the exact ordered worker and runtime identities after signing.
    #[must_use]
    pub const fn artifacts(&self) -> &[RuntimeArtifact; 2] {
        &self.artifacts
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SignedInventoryWire {
    schema: String,
    schema_version: u32,
    component: String,
    target: String,
    source_git_sha: String,
    build_profile: String,
    build_identity: String,
    magika_version: String,
    onnx_runtime_version: String,
    upstream_onnx_runtime_sha256: String,
    descriptor: DescriptorWire,
    artifacts: Vec<ArtifactWire>,
}

fn validate_header(wire: &SignedInventoryWire) -> Result<(), RuntimeInventoryError> {
    if wire.schema != SCHEMA
        || wire.schema_version != 2
        || wire.component != COMPONENT
        || wire.target != RuntimeTarget::MacOsArm64.triple()
        || wire.build_profile != BUILD_PROFILE
        || wire.magika_version != MAGIKA_VERSION
        || wire.onnx_runtime_version != ONNX_RUNTIME_VERSION
        || !valid_git_sha(&wire.source_git_sha)
        || wire.source_git_sha.bytes().all(|byte| byte == b'0')
        || Some(wire.upstream_onnx_runtime_sha256.as_str()) != MACOS_ARTIFACTS[1].pinned_sha256
        || wire.descriptor.detector_id != DETECTOR_ID
        || wire.descriptor.protocol_adapter_version != ADAPTER_BASE_VERSION
        || wire.descriptor.protocol_model_version != MODEL_NAME
        || wire.descriptor.mode != MODE
        || wire.descriptor.model_sha256 != MODEL_SHA256
    {
        return Err(RuntimeInventoryError);
    }
    Ok(())
}

fn validate_artifacts(wire: Vec<ArtifactWire>) -> Result<[RuntimeArtifact; 2], RuntimeInventoryError> {
    if wire.len() != MACOS_ARTIFACTS.len() {
        return Err(RuntimeInventoryError);
    }
    wire.into_iter()
        .zip(MACOS_ARTIFACTS)
        .map(|(artifact, expected)| {
            let role = parse_role(&artifact.role)?;
            if artifact.name != expected.name
                || role != expected.role
                || artifact.bytes == 0
                || artifact.bytes > MAX_ARTIFACT_BYTES
            {
                return Err(RuntimeInventoryError);
            }
            Ok(RuntimeArtifact {
                name: expected.name,
                role,
                bytes: artifact.bytes,
                sha256: nonzero_digest(&artifact.sha256)?,
            })
        })
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .map_err(|_| RuntimeInventoryError)
}

fn nonzero_digest(value: &str) -> Result<Sha256Digest, RuntimeInventoryError> {
    Sha256Digest::from_bytes(*Sha256Digest::from_lower_hex(value)?.as_bytes())
}

fn derive_build_identity(
    source_git_sha: &str,
    upstream_onnx_runtime_sha256: Sha256Digest,
    model_sha256: Sha256Digest,
    artifacts: &[RuntimeArtifact; 2],
) -> Sha256Digest {
    let mut digest = Sha256::new();
    digest.update(BUILD_ID_DOMAIN);
    for value in [
        SCHEMA,
        COMPONENT,
        RuntimeTarget::MacOsArm64.triple(),
        BUILD_PROFILE,
        source_git_sha,
        MAGIKA_VERSION,
        ONNX_RUNTIME_VERSION,
        DETECTOR_ID,
        ADAPTER_BASE_VERSION,
        MODEL_NAME,
        MODE,
    ] {
        digest.update(value.as_bytes());
        digest.update([0]);
    }
    digest.update(upstream_onnx_runtime_sha256.as_bytes());
    digest.update(model_sha256.as_bytes());
    for artifact in artifacts {
        digest.update(artifact.name.as_bytes());
        digest.update([0]);
        digest.update(match artifact.role {
            super::RuntimeArtifactRole::Sidecar => b"sidecar".as_slice(),
            super::RuntimeArtifactRole::Runtime => b"runtime".as_slice(),
        });
        digest.update([0]);
        digest.update(artifact.bytes.to_be_bytes());
        digest.update(artifact.sha256.as_bytes());
    }
    Sha256Digest(digest.finalize().into())
}

#[cfg(test)]
#[path = "signed-macos-tests.rs"]
mod tests;
