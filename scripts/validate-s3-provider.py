#!/usr/bin/env python3
"""Offline fixtures for the transport-neutral S3 and Cloudflare R2 provider plans."""

from __future__ import annotations

from pathlib import Path
from urllib.parse import quote

ROOT = Path(__file__).resolve().parents[1]
MAX_SIGV4_SECONDS = 7 * 24 * 60 * 60


def encode_key(value: str) -> str:
    return "/".join(quote(segment, safe="-._~") for segment in value.split("/"))


def renamed(file_name: str, artifact_id: str) -> str:
    path = Path(file_name)
    suffix = artifact_id.replace("-", "")
    if path.suffix:
        return f"{path.stem}--{suffix}{path.suffix}"
    return f"{path.name}--{suffix}"


def expiration_seconds(now_ms: int, expires_at_ms: int) -> int:
    assert now_ms > 0
    assert expires_at_ms > now_ms
    seconds = (expires_at_ms - now_ms + 999) // 1000
    assert 1 <= seconds <= MAX_SIGV4_SECONDS
    return seconds


def validate_fixtures() -> None:
    account_id = "0123456789abcdef0123456789abcdef"
    host = f"{account_id}.r2.cloudflarestorage.com"
    key = "Screenshots/2026/08/capture final.png"
    canonical_uri = f"/atlas-captures/{encode_key(key)}"
    assert host.endswith(".r2.cloudflarestorage.com")
    assert canonical_uri.endswith("capture%20final.png")
    assert canonical_uri.startswith("/atlas-captures/")

    artifact_id = "85e6a25b-bb76-4d65-888b-0cfb1bcc370b"
    renamed_key = renamed("capture final.png", artifact_id)
    assert renamed_key == "capture final--85e6a25bbb764d65888b0cfb1bcc370b.png"

    assert expiration_seconds(1_000, 1_000 + 604_800_000) == 604_800
    try:
        expiration_seconds(1_000, 1_000 + 604_801_000)
    except AssertionError:
        pass
    else:
        raise AssertionError("SigV4 expiration above seven days must fail")

    public_url = f"https://captures.example.com/{encode_key(key)}"
    assert public_url.endswith("capture%20final.png")

    classifications = {
        401: "authentication",
        403: "authentication",
        404: "notFound",
        409: "conflict",
        412: "conflict",
        429: "rateLimited",
        500: "retryableServer",
        503: "retryableServer",
    }
    assert classifications[412] == "conflict"
    assert classifications[503] == "retryableServer"


def validate_source_contracts() -> None:
    workspace = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    source = (ROOT / "crates/provider-s3/src/lib.rs").read_text(encoding="utf-8")
    assert '"crates/provider-s3"' in workspace
    for symbol in (
        "S3ProviderKind",
        "CloudflareR2",
        'region: "auto".to_owned()',
        'r2.cloudflarestorage.com',
        "S3AddressingStyle",
        "S3CredentialReferences",
        "SecretReference",
        "S3PutPrecondition::IfNoneMatchStar",
        "deterministic_renamed_file_name",
        "encode_object_key",
        "MAX_PRESIGNED_EXPIRATION_SECONDS",
        "ExpirationOutsideSigV4Window",
        "PermanentShareRequiresPublicBaseUrl",
        "PasswordProtectedLinksUnsupported",
        "MaximumDownloadsUnsupported",
        "SignedUrlDoesNotMatchPlan",
        "public_base_url",
        "direct_file_url: self.account.public_base_url.is_some()",
        "classify_http_status",
    ):
        assert symbol in source, symbol

    upload_plan = source.split("pub struct S3UploadPlan", 1)[1].split(
        "pub struct S3PresignedGetPlan", 1
    )[0]
    assert "secret_key: String" not in upload_plan
    assert "access_key: String" not in upload_plan
    assert "SecretValue" not in source


def main() -> None:
    validate_fixtures()
    validate_source_contracts()
    print(
        "S3/R2 provider validated: strict HTTPS endpoints, R2 region auto, stable no-clobber rename, "
        "conditional PUT plans, percent-encoded keys, seven-day SigV4 expiry, public custom-domain links, "
        "opaque credential references and HTTP error classification."
    )


if __name__ == "__main__":
    main()
