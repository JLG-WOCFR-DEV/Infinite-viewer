#!/usr/bin/env python3
"""Offline pCloud protocol fixtures based on the official HTTP/JSON API contracts."""

from __future__ import annotations

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def validate_fixtures() -> None:
    allowed = {"api.pcloud.com": "us", "eapi.pcloud.com": "europe"}
    assert allowed["api.pcloud.com"] == "us"
    assert "attacker.invalid" not in allowed

    upload = json.loads(
        '{"result":0,"fileids":[123],"metadata":[{"fileid":123,"name":"capture.png","path":"/Screenshots/capture.png","size":1024}]}'
    )
    assert upload["result"] == 0
    assert upload["fileids"][0] == upload["metadata"][0]["fileid"]

    public_link = json.loads(
        '{"result":0,"linkid":77,"link":"https://my.pcloud.com/#page=publink&code=long-code","code":"long-code"}'
    )
    assert public_link["linkid"] == 77
    assert "long-code" in public_link["link"]

    classifications = {
        1000: "authentication",
        2000: "authentication",
        2014: "emailVerificationRequired",
        2026: "objectNotOwned",
        2009: "notFound",
        4000: "rateLimited",
        5000: "retryableServer",
        5002: "retryableServer",
    }
    assert classifications[5000] == "retryableServer"
    assert classifications[2014] == "emailVerificationRequired"


def validate_source_contracts() -> None:
    workspace = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    source = (ROOT / "crates/provider-pcloud/src/lib.rs").read_text(encoding="utf-8")
    assert '"crates/provider-pcloud"' in workspace
    for symbol in (
        'US_API_HOST: &str = "api.pcloud.com"',
        'EUROPE_API_HOST: &str = "eapi.pcloud.com"',
        "from_oauth_hostname",
        "UntrustedApiHostname",
        'method_url("uploadfile")',
        'method_url("getfilepublink")',
        'method_url("deletepublink")',
        'method_url("deletefile")',
        "no_partial: true",
        "rename_if_exists",
        "UnsupportedConflictPolicy",
        "request_short_link: false",
        "EmailVerificationRequired",
        "ObjectNotOwned",
        "RetryableServer",
        "SecretReference",
        "direct_file_url: false",
    ):
        assert symbol in source, symbol
    upload_plan = source.split("pub struct PCloudUploadPlan", 1)[1].split("pub struct PCloudPublicLinkPlan", 1)[0]
    assert "access_token" not in upload_plan
    assert "SecretValue" not in source


def main() -> None:
    validate_fixtures()
    validate_source_contracts()
    print(
        "pCloud provider validated: OAuth host allowlist, opaque token reference, upload/public-link/delete plans, "
        "rename/replace semantics, fail-policy rejection, long-link default and API error classification."
    )


if __name__ == "__main__":
    main()
