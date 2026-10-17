use serde_json::{Value, json};

use super::*;
use crate::{RuntimeArtifactRole, RuntimeInventory};

const SOURCE: &str = "0123456789abcdef0123456789abcdef01234567";
// Computed independently with Python hashlib and big-endian u64 encoding; see the contract doc.
const GOLDEN_BUILD: &str = "2e601065e1bba8b0334b3339ad8d5c2c23ee8b1662cca84dc7523f92a4592c4a";

fn fixture() -> Value {
    json!({
        "schema": SCHEMA,
        "schemaVersion": 2,
        "component": COMPONENT,
        "target": "aarch64-apple-darwin",
        "sourceGitSha": SOURCE,
        "buildProfile": "release",
        "buildIdentity": GOLDEN_BUILD,
        "magikaVersion": "1.1.0",
        "onnxRuntimeVersion": "1.24.2",
        "upstreamOnnxRuntimeSha256": MACOS_ARTIFACTS[1].pinned_sha256,
        "descriptor": {
            "detectorId": "magika",
            "protocolAdapterVersion": "0.0.1",
            "protocolModelVersion": "standard_v3_3",
            "cacheAdapterVersion": format!("0.0.1+signed-build.sha256.{GOLDEN_BUILD}"),
            "cacheModelVersion": format!("standard_v3_3+sha256.{MODEL_SHA256}"),
            "mode": "high-confidence",
            "binarySha256": "a".repeat(64),
            "modelSha256": MODEL_SHA256,
        },
        "artifacts": [
            { "name": "atlas-file-type-worker", "role": "sidecar", "bytes": 1_000_000, "sha256": "a".repeat(64) },
            { "name": "libonnxruntime.dylib", "role": "runtime", "bytes": 35_000_000, "sha256": "b".repeat(64) },
        ],
    })
}

fn encode(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_else(|error| unreachable!("fixture must serialize: {error}"))
}

fn anchor(bytes: &[u8]) -> ExpectedManifestIdentity {
    ExpectedManifestIdentity(Sha256Digest(Sha256::digest(bytes).into()))
}

fn parse(value: &Value) -> Result<SignedMacOsInventory, RuntimeInventoryError> {
    let bytes = encode(value);
    SignedMacOsInventory::parse(&bytes, anchor(&bytes))
}

fn accepted(value: &Value) -> SignedMacOsInventory {
    parse(value).unwrap_or_else(|error| unreachable!("fixture must validate: {error}"))
}

fn rebind(value: &mut Value) {
    let wire: SignedInventoryWire = serde_json::from_value(value.clone())
        .unwrap_or_else(|error| unreachable!("fixture must decode: {error}"));
    let artifacts = validate_artifacts(wire.artifacts)
        .unwrap_or_else(|error| unreachable!("fixture artifacts must validate: {error}"));
    let upstream = nonzero_digest(&wire.upstream_onnx_runtime_sha256)
        .unwrap_or_else(|error| unreachable!("fixture upstream must validate: {error}"));
    let model = nonzero_digest(MODEL_SHA256)
        .unwrap_or_else(|error| unreachable!("fixture model must validate: {error}"));
    let build = derive_build_identity(&wire.source_git_sha, upstream, model, &artifacts).to_lower_hex();
    value["buildIdentity"] = json!(build);
    value["descriptor"]["cacheAdapterVersion"] = json!(format!("0.0.1+signed-build.sha256.{build}"));
    value["descriptor"]["binarySha256"] = json!(artifacts[0].sha256.to_lower_hex());
}

#[test]
fn accepts_independent_golden_vector_and_keeps_upstream_distinct_from_signed_runtime() {
    let value = fixture();
    let bytes = encode(&value);
    let inventory = accepted(&value);
    assert_eq!(inventory.build_identity().to_lower_hex(), GOLDEN_BUILD);
    assert_eq!(inventory.manifest_identity(), anchor(&bytes).0);
    assert_eq!(inventory.source_git_sha(), SOURCE);
    assert_eq!(SignedMacOsInventory::target(), RuntimeTarget::MacOsArm64);
    assert_eq!(inventory.artifacts()[0].name(), "atlas-file-type-worker");
    assert_eq!(inventory.artifacts()[0].role(), RuntimeArtifactRole::Sidecar);
    assert_eq!(inventory.artifacts()[0].bytes(), 1_000_000);
    assert_eq!(inventory.artifacts()[1].name(), "libonnxruntime.dylib");
    assert_eq!(inventory.artifacts()[1].role(), RuntimeArtifactRole::Runtime);
    assert_eq!(inventory.artifacts()[1].sha256().to_lower_hex(), "b".repeat(64));
    assert_eq!(
        Some(inventory.upstream_onnx_runtime_sha256().to_lower_hex().as_str()),
        MACOS_ARTIFACTS[1].pinned_sha256
    );
    assert_ne!(
        inventory.upstream_onnx_runtime_sha256(),
        inventory.artifacts()[1].sha256()
    );
    let protocol = inventory
        .descriptor()
        .protocol_descriptor()
        .unwrap_or_else(|error| unreachable!("protocol must validate: {error}"));
    assert_eq!(protocol.adapter_version(), "0.0.1");
    assert_eq!(protocol.model_version(), "standard_v3_3");
    let cache = inventory
        .descriptor()
        .cache_descriptor()
        .unwrap_or_else(|error| unreachable!("cache must validate: {error}"));
    assert_eq!(
        cache.adapter_version(),
        format!("0.0.1+signed-build.sha256.{GOLDEN_BUILD}")
    );
    assert_eq!(
        inventory.descriptor().binary_sha256(),
        inventory.artifacts()[0].sha256()
    );
}

#[test]
fn refuses_an_implicitly_upgraded_or_downgraded_inventory() {
    let bytes = encode(&fixture());
    assert!(RuntimeInventory::parse(&bytes, RuntimeTarget::MacOsArm64, anchor(&bytes)).is_err());
    let mut legacy = fixture();
    legacy
        .as_object_mut()
        .unwrap_or_else(|| unreachable!("fixture object exists"))
        .remove("upstreamOnnxRuntimeSha256");
    legacy["schemaVersion"] = json!(1);
    legacy["artifacts"][1]["sha256"] = json!(MACOS_ARTIFACTS[1].pinned_sha256);
    let binary = nonzero_digest(&"a".repeat(64))
        .unwrap_or_else(|error| unreachable!("fixture hash is valid: {error}"));
    let model =
        nonzero_digest(MODEL_SHA256).unwrap_or_else(|error| unreachable!("fixture hash is valid: {error}"));
    legacy["buildIdentity"] =
        json!(crate::derive_build_identity(RuntimeTarget::MacOsArm64, SOURCE, binary, model).to_lower_hex());
    legacy["descriptor"]["cacheAdapterVersion"] =
        json!(RuntimeDescriptorIdentity::from_binary_and_model(binary, model).cache_adapter_version);
    let legacy_bytes = encode(&legacy);
    assert!(RuntimeInventory::parse(&legacy_bytes, RuntimeTarget::MacOsArm64, anchor(&legacy_bytes)).is_ok());
    assert!(SignedMacOsInventory::parse(&legacy_bytes, anchor(&legacy_bytes)).is_err());
    let mut disguised = fixture();
    disguised["schemaVersion"] = json!(1);
    assert!(parse(&disguised).is_err());
}

#[test]
fn refuses_wrong_fixed_identities_and_unpinned_provenance() {
    for (field, replacement) in [
        ("schema", "unexpected"),
        ("component", "unexpected"),
        ("target", "x86_64-pc-windows-msvc"),
        ("target", "x86_64-unknown-linux-gnu"),
        ("target", "x86_64-apple-darwin"),
        ("buildProfile", "debug"),
        ("magikaVersion", "2.0.0"),
        ("onnxRuntimeVersion", "1.24.3"),
        ("upstreamOnnxRuntimeSha256", &"c".repeat(64)),
        ("sourceGitSha", &"0".repeat(40)),
        ("sourceGitSha", &"A".repeat(40)),
        ("sourceGitSha", "main"),
        ("sourceGitSha", "https://example.invalid/commit"),
    ] {
        let mut value = fixture();
        value[field] = json!(replacement);
        assert!(parse(&value).is_err(), "must reject {field}");
    }
    for field in [
        "detectorId",
        "protocolAdapterVersion",
        "protocolModelVersion",
        "mode",
        "modelSha256",
    ] {
        let mut value = fixture();
        value["descriptor"][field] = json!("unexpected");
        assert!(parse(&value).is_err(), "must reject {field}");
    }
}

#[test]
fn rejects_noncanonical_and_zero_artifact_hashes() {
    for field in [
        "/buildIdentity",
        "/descriptor/binarySha256",
        "/artifacts/0/sha256",
        "/artifacts/1/sha256",
    ] {
        for replacement in [
            "0".repeat(64),
            "A".repeat(64),
            "a".repeat(63),
            "a".repeat(65),
            "z".repeat(64),
        ] {
            let mut value = fixture();
            *value
                .pointer_mut(field)
                .unwrap_or_else(|| unreachable!("fixture field exists")) = json!(replacement);
            assert!(parse(&value).is_err(), "must reject {field}");
        }
    }
}

#[test]
fn requires_the_exact_ordered_component_list() {
    let mut reversed = fixture();
    reversed["artifacts"]
        .as_array_mut()
        .unwrap_or_else(|| unreachable!("fixture array exists"))
        .swap(0, 1);
    assert!(parse(&reversed).is_err());
    let mut duplicate = fixture();
    duplicate["artifacts"][1] = duplicate["artifacts"][0].clone();
    assert!(parse(&duplicate).is_err());
    for count in [0, 1, 3] {
        let mut value = fixture();
        value["artifacts"] = json!(vec![value["artifacts"][0].clone(); count]);
        assert!(parse(&value).is_err());
    }
    for name in [
        "../atlas-file-type-worker",
        "/atlas-file-type-worker",
        "file:///worker",
        "https://example.invalid/worker",
        "other-worker",
    ] {
        let mut value = fixture();
        value["artifacts"][0]["name"] = json!(name);
        assert!(parse(&value).is_err());
    }
    for role in ["runtime", "notice", "signed", ""] {
        let mut value = fixture();
        value["artifacts"][0]["role"] = json!(role);
        assert!(parse(&value).is_err());
    }
}

#[test]
fn bounds_both_artifact_sizes_and_rejects_non_integer_sizes() {
    for index in 0..2 {
        for size in [
            json!(0),
            json!(MAX_ARTIFACT_BYTES + 1),
            json!(-1),
            json!(1.5),
            json!("42"),
            Value::Null,
        ] {
            let mut value = fixture();
            value["artifacts"][index]["bytes"] = size;
            assert!(parse(&value).is_err());
        }
        for size in [1, MAX_ARTIFACT_BYTES] {
            let mut value = fixture();
            value["artifacts"][index]["bytes"] = json!(size);
            rebind(&mut value);
            assert!(parse(&value).is_ok());
        }
    }
}

#[test]
fn does_not_take_publisher_requirements_paths_or_urls_from_input() {
    for (container, field) in [
        ("", "expectedTeamId"),
        ("", "expectedManifestSha256"),
        ("", "signatureValid"),
        ("/descriptor", "path"),
        ("/artifacts/0", "url"),
        ("/artifacts/1", "signingIdentifier"),
    ] {
        let mut value = fixture();
        value
            .pointer_mut(container)
            .unwrap_or_else(|| unreachable!("fixture object exists"))[field] = json!("untrusted");
        assert!(parse(&value).is_err());
    }
}

#[test]
fn rejects_duplicate_json_keys_at_every_level() {
    let raw = String::from_utf8(encode(&fixture()))
        .unwrap_or_else(|error| unreachable!("fixture is utf8: {error}"));
    for (needle, replacement) in [
        ("\"schemaVersion\":2", "\"schemaVersion\":2,\"schemaVersion\":2"),
        (
            "\"detectorId\":\"magika\"",
            "\"detectorId\":\"magika\",\"detectorId\":\"magika\"",
        ),
        ("\"bytes\":1000000", "\"bytes\":1000000,\"bytes\":1000000"),
    ] {
        assert!(raw.contains(needle));
        let malformed = raw.replacen(needle, replacement, 1).into_bytes();
        assert!(SignedMacOsInventory::parse(&malformed, anchor(&malformed)).is_err());
    }
}

#[test]
fn checks_manifest_bounds_and_json_structure() {
    for bytes in [Vec::new(), b"not-json".to_vec(), b"null".to_vec(), b"[]".to_vec()] {
        assert!(SignedMacOsInventory::parse(&bytes, anchor(&bytes)).is_err());
    }
    let mut padded = encode(&fixture());
    padded.resize(MAX_MANIFEST_BYTES, b' ');
    assert!(SignedMacOsInventory::parse(&padded, anchor(&padded)).is_ok());
    padded.push(b' ');
    assert!(SignedMacOsInventory::parse(&padded, anchor(&padded)).is_err());
    let mut trailing = encode(&fixture());
    trailing.extend_from_slice(b"{}");
    assert!(SignedMacOsInventory::parse(&trailing, anchor(&trailing)).is_err());
}

#[test]
fn changing_only_the_signed_runtime_invalidates_cache_but_not_protocol() {
    let before = accepted(&fixture());
    let mut changed = fixture();
    changed["artifacts"][1]["sha256"] = json!("c".repeat(64));
    rebind(&mut changed);
    let after = accepted(&changed);
    assert_eq!(before.artifacts()[0], after.artifacts()[0]);
    assert_eq!(
        before.upstream_onnx_runtime_sha256(),
        after.upstream_onnx_runtime_sha256()
    );
    assert_ne!(before.build_identity(), after.build_identity());
    assert_ne!(
        before.descriptor().cache_descriptor(),
        after.descriptor().cache_descriptor()
    );
    assert_eq!(
        before.descriptor().protocol_descriptor(),
        after.descriptor().protocol_descriptor()
    );
}

#[test]
fn binds_worker_sizes_and_source_commit_into_the_build() {
    let before = accepted(&fixture());
    for pointer in [
        "/artifacts/0/sha256",
        "/artifacts/0/bytes",
        "/artifacts/1/bytes",
        "/sourceGitSha",
    ] {
        let mut changed = fixture();
        *changed
            .pointer_mut(pointer)
            .unwrap_or_else(|| unreachable!("fixture field exists")) = if pointer.ends_with("/bytes") {
            json!(42)
        } else if pointer == "/sourceGitSha" {
            json!("c".repeat(40))
        } else {
            json!("c".repeat(64))
        };
        rebind(&mut changed);
        let after = accepted(&changed);
        assert_ne!(
            before.build_identity(),
            after.build_identity(),
            "must bind {pointer}"
        );
        assert_ne!(
            before.descriptor().cache_descriptor(),
            after.descriptor().cache_descriptor()
        );
        assert_eq!(
            before.descriptor().protocol_descriptor(),
            after.descriptor().protocol_descriptor()
        );
    }
}

#[test]
fn rejects_stale_build_cache_or_worker_identities() {
    for pointer in [
        "/artifacts/0/sha256",
        "/artifacts/1/sha256",
        "/descriptor/binarySha256",
        "/buildIdentity",
        "/descriptor/cacheAdapterVersion",
        "/descriptor/cacheModelVersion",
    ] {
        let mut value = fixture();
        *value
            .pointer_mut(pointer)
            .unwrap_or_else(|| unreachable!("fixture field exists")) = json!("c".repeat(64));
        assert!(parse(&value).is_err(), "must reject stale {pointer}");
    }
}

#[test]
fn external_anchor_rejects_a_fully_recomputed_replacement() {
    let original = encode(&fixture());
    let original_anchor = anchor(&original);
    let mut replacement = fixture();
    replacement["artifacts"][1]["sha256"] = json!("c".repeat(64));
    rebind(&mut replacement);
    let replacement = encode(&replacement);
    assert!(SignedMacOsInventory::parse(&replacement, anchor(&replacement)).is_ok());
    assert!(SignedMacOsInventory::parse(&replacement, original_anchor).is_err());
    let absent = ExpectedManifestIdentity::from_lower_hex(&"0".repeat(64))
        .unwrap_or_else(|error| unreachable!("legacy anchor type accepts canonical hex: {error}"));
    assert!(SignedMacOsInventory::parse(&original, absent).is_err());
}

#[test]
fn external_anchor_binds_exact_serialization_without_changing_build_identity() {
    let original = encode(&fixture());
    let mut whitespace = original.clone();
    whitespace.push(b'\n');
    assert!(SignedMacOsInventory::parse(&whitespace, anchor(&original)).is_err());
    let reparsed = SignedMacOsInventory::parse(&whitespace, anchor(&whitespace))
        .unwrap_or_else(|error| unreachable!("new external anchor matches: {error}"));
    assert_eq!(reparsed.build_identity().to_lower_hex(), GOLDEN_BUILD);
    assert_ne!(reparsed.manifest_identity(), anchor(&original).0);
}

#[test]
fn errors_and_debug_do_not_echo_injected_paths_or_hashes() {
    let mut value = fixture();
    let private = "/Users/private/library/runtime.dylib";
    value["artifacts"][0]["name"] = json!(private);
    let error = parse(&value)
        .err()
        .unwrap_or_else(|| unreachable!("path is not allowlisted"));
    assert!(!format!("{error:?} {error}").contains(private));
    let debug = format!("{:?}", accepted(&fixture()));
    assert!(!debug.contains(GOLDEN_BUILD));
    assert!(!debug.contains(&"a".repeat(64)));
    assert!(!debug.contains(&"b".repeat(64)));
    assert!(!debug.contains(MODEL_SHA256));
}
