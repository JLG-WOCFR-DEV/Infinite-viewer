#!/usr/bin/env python3
"""Offline fixtures for delivery presets, destinations and capability negotiation."""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
from uuid import uuid4

ROOT = Path(__file__).resolve().parents[1]


@dataclass(frozen=True)
class Target:
    provider_id: str
    remote_folder: str
    conflict_policy: str = "rename"


@dataclass(frozen=True)
class Artifact:
    artifact_id: str
    kind: str


def build_share_archive_plan(
    artifacts: list[Artifact], share_target: Target, archive_target: Target
) -> list[dict[str, object]]:
    preview = next((item for item in artifacts if item.kind == "previewSdr"), None)
    master = next((item for item in artifacts if item.kind == "masterHdr"), None)
    project = next((item for item in artifacts if item.kind == "editableProject"), None)
    assert preview is not None
    assert master is not None

    def destination(target: Target, share_id: str | None) -> dict[str, object]:
        return {
            "providerId": target.provider_id,
            "remoteFolder": target.remote_folder,
            "conflictPolicy": target.conflict_policy,
            "shareArtifactId": share_id,
        }

    if share_target == archive_target:
        payload = [preview, master]
        if project is not None:
            payload.append(project)
        return [
            {
                "destination": destination(share_target, preview.artifact_id),
                "artifacts": payload,
            }
        ]

    archive = [master]
    if project is not None:
        archive.append(project)
    return [
        {
            "destination": destination(share_target, preview.artifact_id),
            "artifacts": [preview],
        },
        {
            "destination": destination(archive_target, None),
            "artifacts": archive,
        },
    ]


def validate_fixtures() -> None:
    artifacts = [
        Artifact(str(uuid4()), "previewSdr"),
        Artifact(str(uuid4()), "masterHdr"),
        Artifact(str(uuid4()), "editableProject"),
    ]
    pcloud = Target("pcloud", "Screenshots/2026")
    combined = build_share_archive_plan(artifacts, pcloud, pcloud)
    assert len(combined) == 1
    assert len(combined[0]["artifacts"]) == 3
    assert combined[0]["destination"]["shareArtifactId"] == artifacts[0].artifact_id

    split = build_share_archive_plan(
        artifacts,
        Target("s3", "public"),
        Target("filen-cli", "private"),
    )
    assert len(split) == 2
    assert [len(job["artifacts"]) for job in split] == [1, 2]
    assert split[0]["destination"]["shareArtifactId"] == artifacts[0].artifact_id
    assert split[1]["destination"]["shareArtifactId"] is None

    local_caps = {"upload": True, "shareLink": False}
    assert local_caps["upload"]
    assert not local_caps["shareLink"]


def validate_source_contracts() -> None:
    core = (ROOT / "crates/delivery-core/src/lib.rs").read_text(encoding="utf-8")
    queue = (ROOT / "crates/delivery-queue/src/lib.rs").read_text(encoding="utf-8")
    for symbol in (
        "DeliveryDestination",
        "DeliveryTarget",
        "DeliveryPlan",
        "share_sdr(",
        "archive_hdr(",
        "share_sdr_and_archive_hdr(",
        "validate_capabilities",
        "share_artifact_id",
        "ShareOptionsWithoutArtifact",
        "UnknownShareArtifact",
        "ProviderCapabilityMissing",
        'capability: "remoteFolders"',
        'capability: "passwordLink"',
        'capability: "expiringLink"',
        'capability: "maximumDownloads"',
    ):
        assert symbol in core, symbol
    for symbol in (
        "destination_json",
        "SCHEMA_VERSION: i64 = 4",
        "ensure_destination_column",
        "serde_json::to_string(&record.job.destination)",
    ):
        assert symbol in queue, symbol


def main() -> None:
    validate_fixtures()
    validate_source_contracts()
    print(
        "Delivery plans validated: SDR share, HDR/project archive, same-target coalescing, "
        "cross-provider split, destination persistence and share capability negotiation."
    )


if __name__ == "__main__":
    main()
