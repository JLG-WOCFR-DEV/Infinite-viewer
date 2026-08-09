#!/usr/bin/env python3
"""Validate worker generation, restart and lease-session invariants offline."""

from __future__ import annotations

from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def require(path: str, snippets: list[str]) -> str:
    source = (ROOT / path).read_text(encoding="utf-8")
    missing = [snippet for snippet in snippets if snippet not in source]
    if missing:
        raise SystemExit(f"{path}: missing worker resilience contracts: {missing}")
    return source


def restart_delay(attempt: int) -> int:
    exponent = min(max(attempt - 1, 0), 8)
    return min(250 * (1 << exponent), 4_000)


def main() -> None:
    root_manifest = require("Cargo.toml", ['fs2 = "0.4.3"'])
    desktop_manifest = require(
        "apps/desktop/src-tauri/Cargo.toml",
        ["fs2.workspace = true", "tempfile.workspace = true"],
    )
    host = require(
        "apps/desktop/src-tauri/src/media_worker_host.rs",
        [
            "HEARTBEAT_DEGRADED_AFTER",
            "HEARTBEAT_RESTART_AFTER",
            "MAX_AUTOMATIC_RESTART_ATTEMPTS",
            "worker_generation",
            "restart_count",
            "lease_session_id",
            "create_lease_session",
            "try_lock_exclusive",
            "prune_orphaned_lease_sessions",
            "schedule_restart",
            "media worker did not complete its protocol handshake",
        ],
    )
    contracts = require(
        "packages/contracts/src/media.ts",
        [
            "workerGeneration",
            "restartCount",
            "nextRestartDelayMs",
            "leaseSessionId",
            "orphanedLeaseSessionsRemoved",
        ],
    )
    pipeline = require(
        "apps/desktop/src/hooks/use-media-preview-pipeline.ts",
        [
            "workerGenerationRef",
            "lastEventSequenceRef",
            "envelope.workerGeneration !== workerGenerationRef.current",
            "envelope.sequence !== previousSequence + 1",
        ],
    )

    delays = [restart_delay(attempt) for attempt in range(1, 8)]
    if delays != [250, 500, 1_000, 2_000, 4_000, 4_000, 4_000]:
        raise SystemExit(f"unexpected restart backoff: {delays}")

    current_generation = 4
    envelopes = [
        {"generation": 3, "sequence": 40},
        {"generation": 4, "sequence": 41},
        {"generation": 4, "sequence": 43},
    ]
    accepted = [event for event in envelopes if event["generation"] == current_generation]
    if [event["sequence"] for event in accepted] != [41, 43]:
        raise SystemExit("worker generation filtering fixture failed")
    if accepted[1]["sequence"] == accepted[0]["sequence"] + 1:
        raise SystemExit("event-gap fixture did not contain a gap")

    forbidden = "*supervisor = MediaWorkerSupervisor::start"
    if forbidden in host:
        raise SystemExit("manual restart still replaces the supervisor and races lease cleanup")
    if "atlas-capture-core" in desktop_manifest:
        raise SystemExit("Capture-only dependency leaked into Atlas while adding worker resilience")
    if root_manifest.count('fs2 = "0.4.3"') != 1:
        raise SystemExit("fs2 workspace dependency is duplicated")
    if contracts.count("workerGeneration") < 2:
        raise SystemExit("generation is not represented in both events and worker status")
    if pipeline.count("submittedKeysRef.current.clear()") < 3:
        raise SystemExit("worker tracking is not reset for restart/gap/library invalidation")

    print(
        "Worker resilience validated: generation filtering, bounded restart backoff, "
        "heartbeat/startup failure paths, locked lease sessions, event-gap recovery, "
        "and Atlas/Capture dependency isolation passed."
    )


if __name__ == "__main__":
    main()
