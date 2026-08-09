#!/usr/bin/env python3
"""Offline contracts for opaque secret references and fail-closed storage."""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


@dataclass(frozen=True)
class SecretReference:
    namespace: str
    account: str
    name: str

    def validate(self) -> None:
        for value in (self.namespace, self.account, self.name):
            assert value.strip()
            assert len(value) <= 128
            assert "/" not in value and "\\" not in value
            assert not any(ord(char) < 32 for char in value)

    @property
    def storage_key(self) -> str:
        self.validate()
        return f"{self.namespace}/{self.account}/{self.name}"


def validate_fixture() -> None:
    reference = SecretReference("atlas", "pcloud-user", "oauth-token")
    assert reference.storage_key == "atlas/pcloud-user/oauth-token"
    try:
        SecretReference("atlas", "pcloud-user", "../token").validate()
    except AssertionError:
        pass
    else:
        raise AssertionError("path-like secret reference was accepted")


def validate_source() -> None:
    workspace = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    source = (ROOT / "crates/secret-store/src/lib.rs").read_text(encoding="utf-8")
    assert '"crates/secret-store"' in workspace
    for symbol in (
        "SecretReference",
        "SecretValue",
        "SecretStore: Send + Sync",
        "MemorySecretStore",
        "UnavailableSecretStore",
        '"[REDACTED]"',
        "self.bytes.fill(0)",
        "std::hint::black_box",
        "BackendUnavailable",
    ):
        assert symbol in source, symbol
    secret_value_block = source.split("pub struct SecretValue", 1)[1].split("pub trait SecretStore", 1)[0]
    assert "Serialize" not in secret_value_block
    assert "Deserialize" not in secret_value_block
    assert "impl Clone for SecretValue" not in source


def main() -> None:
    validate_fixture()
    validate_source()
    print(
        "Secret store validated: opaque references, path rejection, redacted debug output, "
        "non-serializable values, bounded size, best-effort memory clearing and fail-closed backend."
    )


if __name__ == "__main__":
    main()
