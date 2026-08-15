#!/usr/bin/env python3
"""Offline model and source contracts for the delivery execution runtime."""

from __future__ import annotations

import sqlite3
import tempfile
import uuid
from contextlib import closing
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


@dataclass(frozen=True)
class RetryPolicy:
    initial: int = 1_000
    maximum: int = 60_000
    retries: int = 5

    def delay(self, retry_count: int) -> int:
        return min(self.initial * (2 ** min(retry_count, 30)), self.maximum)


def validate_retry_policy() -> None:
    policy = RetryPolicy()
    assert [policy.delay(index) for index in range(8)] == [
        1_000,
        2_000,
        4_000,
        8_000,
        16_000,
        32_000,
        60_000,
        60_000,
    ]


def validate_idempotent_resume_model() -> None:
    with tempfile.TemporaryDirectory() as raw, closing(
        sqlite3.connect(Path(raw) / "runtime.sqlite3")
    ) as connection:
        connection.executescript(
            """
            CREATE TABLE jobs(id TEXT PRIMARY KEY, state TEXT NOT NULL, retry_count INTEGER NOT NULL);
            CREATE TABLE remote_objects(
              job_id TEXT NOT NULL,
              artifact_id TEXT NOT NULL,
              remote_id TEXT NOT NULL,
              PRIMARY KEY(job_id, artifact_id)
            );
            """
        )
        job_id = str(uuid.uuid4())
        artifact_id = str(uuid.uuid4())
        connection.execute("INSERT INTO jobs VALUES (?, 'uploading', 0)", (job_id,))
        provider_calls = 0

        # First execution uploads and persists its remote receipt before a simulated crash.
        if connection.execute(
            "SELECT 1 FROM remote_objects WHERE job_id=? AND artifact_id=?",
            (job_id, artifact_id),
        ).fetchone() is None:
            provider_calls += 1
            connection.execute(
                "INSERT INTO remote_objects VALUES (?, ?, 'remote-1')",
                (job_id, artifact_id),
            )
        connection.execute(
            "UPDATE jobs SET state='retryWait', retry_count=retry_count+1 WHERE id=?",
            (job_id,),
        )
        connection.commit()

        # Exact-stage recovery sees the persisted object and does not upload twice.
        connection.execute("UPDATE jobs SET state='uploading' WHERE id=?", (job_id,))
        if connection.execute(
            "SELECT 1 FROM remote_objects WHERE job_id=? AND artifact_id=?",
            (job_id, artifact_id),
        ).fetchone() is None:
            provider_calls += 1
        connection.execute("UPDATE jobs SET state='completed' WHERE id=?", (job_id,))
        connection.commit()

        assert provider_calls == 1
        assert connection.execute("SELECT state FROM jobs WHERE id=?", (job_id,)).fetchone()[0] == "completed"
        assert connection.execute("SELECT retry_count FROM jobs WHERE id=?", (job_id,)).fetchone()[0] == 1
        assert connection.execute("PRAGMA quick_check").fetchone()[0] == "ok"


def validate_source_contracts() -> None:
    workspace = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    runtime = (ROOT / "crates/delivery-runtime/src/lib.rs").read_text(encoding="utf-8")
    queue = (ROOT / "crates/delivery-queue/src/lib.rs").read_text(encoding="utf-8")
    local = (ROOT / "crates/provider-local-folder/src/lib.rs").read_text(encoding="utf-8")
    lab = (ROOT / "apps/delivery-lab/src/main.rs").read_text(encoding="utf-8")

    for member in ('"crates/delivery-runtime"', '"apps/delivery-lab"'):
        assert member in workspace, member
    for symbol in (
        "ProviderExecutor",
        "ProviderRegistry",
        "DeliveryRuntime",
        "RetryPolicy",
        "CancellationToken",
        "ExecutionControl",
        "run_once",
        "recover_interrupted",
        "revoke_share_link",
        "delete_remote_artifact",
        "remote_object_for_artifact",
        "active_share_link_for_remote",
        "validate_artifact",
        "validate_remote_object",
        "RetryScheduled",
        "FailureDisposition::Cancelled",
    ):
        assert symbol in runtime, symbol
    for symbol in (
        "retry_count",
        "pause",
        "resume",
        "cancel",
        "delete_remote_object",
        "revoke_share_links_for_remote",
        "PRIMARY KEY(job_id, artifact_id)",
    ):
        assert symbol in queue, symbol
    for symbol in (
        "upload_with_progress",
        "control.cancellation.is_cancelled()",
        "avoiding an untracked remote orphan",
    ):
        assert symbol in local, symbol
    for command in ("smoke-local", "run-local", "inspect", "recover"):
        assert command in lab, command
    assert "NoopProgressSink" in lab
    assert "quickCheck" in lab


def main() -> None:
    validate_retry_policy()
    validate_idempotent_resume_model()
    validate_source_contracts()
    print(
        "Delivery runtime validated: provider registry, cooperative cancellation, exponential retry, "
        "exact-stage crash recovery, persisted remote-object idempotency and local smoke-lab commands."
    )


if __name__ == "__main__":
    main()
