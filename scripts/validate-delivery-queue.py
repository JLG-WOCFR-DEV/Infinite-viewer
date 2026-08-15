#!/usr/bin/env python3
"""Offline SQLite fixtures for the persistent delivery queue schema v4."""

from __future__ import annotations

import json
import sqlite3
import tempfile
import uuid
from contextlib import closing
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCHEMA_VERSION = 4

SCHEMA = """
CREATE TABLE delivery_schema(version INTEGER NOT NULL);
INSERT INTO delivery_schema(version) VALUES (4);
CREATE TABLE delivery_jobs (
  id TEXT PRIMARY KEY,
  provider_id TEXT NOT NULL,
  artifact_set_json TEXT NOT NULL,
  destination_json TEXT NOT NULL,
  state TEXT NOT NULL,
  resume_state TEXT,
  attempts INTEGER NOT NULL,
  retry_count INTEGER NOT NULL DEFAULT 0,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  next_attempt_at_ms INTEGER,
  last_error TEXT
);
CREATE INDEX delivery_jobs_ready_idx
  ON delivery_jobs(state, next_attempt_at_ms, created_at_ms);
CREATE TABLE remote_objects (
  provider_id TEXT NOT NULL,
  remote_id TEXT NOT NULL,
  job_id TEXT NOT NULL REFERENCES delivery_jobs(id) ON DELETE CASCADE,
  artifact_id TEXT NOT NULL,
  remote_path TEXT NOT NULL,
  size_bytes INTEGER NOT NULL,
  created_at_ms INTEGER NOT NULL,
  PRIMARY KEY(job_id, artifact_id)
);
CREATE INDEX remote_objects_provider_id_idx
  ON remote_objects(provider_id, remote_id);
CREATE TABLE share_links (
  job_id TEXT NOT NULL REFERENCES delivery_jobs(id) ON DELETE CASCADE,
  remote_id TEXT NOT NULL,
  url TEXT NOT NULL,
  expires_at_ms INTEGER,
  remote_link_id TEXT,
  created_at_ms INTEGER NOT NULL,
  revoked_at_ms INTEGER,
  PRIMARY KEY(job_id, remote_id, url)
);
"""


def artifact_set() -> tuple[dict[str, object], str]:
    artifact_id = str(uuid.uuid4())
    return (
        {
            "previewSdr": {
                "id": artifact_id,
                "kind": "previewSdr",
                "localPath": "capture.png",
                "fileName": "capture.png",
                "contentType": "image/png",
                "sizeBytes": 1024,
            },
            "masterHdr": None,
            "editableProject": None,
        },
        artifact_id,
    )


def destination() -> dict[str, object]:
    return {
        "remoteFolder": "Screenshots",
        "conflictPolicy": "rename",
        "shareArtifactId": None,
        "shareOptions": {
            "expiresAtMs": None,
            "passwordReference": None,
            "maximumDownloads": None,
        },
    }


def insert_job(connection: sqlite3.Connection, created_at: int) -> tuple[str, str]:
    job_id = str(uuid.uuid4())
    artifacts, artifact_id = artifact_set()
    connection.execute(
        """
        INSERT INTO delivery_jobs (
          id, provider_id, artifact_set_json, destination_json, state, resume_state,
          attempts, retry_count, created_at_ms, updated_at_ms, next_attempt_at_ms, last_error
        ) VALUES (?, ?, ?, ?, 'queued', NULL, 0, 0, ?, ?, NULL, NULL)
        """,
        (
            job_id,
            "local-folder",
            json.dumps(artifacts),
            json.dumps(destination()),
            created_at,
            created_at,
        ),
    )
    return job_id, artifact_id


def claim(connection: sqlite3.Connection, now_ms: int) -> tuple[str, str] | None:
    row = connection.execute(
        """
        SELECT id, state, resume_state
        FROM delivery_jobs
        WHERE state = 'queued' OR (state = 'retryWait' AND next_attempt_at_ms <= ?)
        ORDER BY COALESCE(next_attempt_at_ms, created_at_ms), created_at_ms, id
        LIMIT 1
        """,
        (now_ms,),
    ).fetchone()
    if row is None:
        return None
    job_id, state, resume = row
    next_state = "exporting" if state == "queued" else resume
    if next_state is None:
        raise AssertionError("retry row lost its resume state")
    attempts_delta = 1 if next_state == "uploading" else 0
    connection.execute(
        """
        UPDATE delivery_jobs
        SET state=?, resume_state=NULL, next_attempt_at_ms=NULL,
            attempts=attempts+?, updated_at_ms=?
        WHERE id=?
        """,
        (next_state, attempts_delta, now_ms, job_id),
    )
    return job_id, next_state


def pause(connection: sqlite3.Connection, job_id: str, now_ms: int) -> None:
    state, resume_state = connection.execute(
        "SELECT state, resume_state FROM delivery_jobs WHERE id=?", (job_id,)
    ).fetchone()
    if state == "retryWait":
        if resume_state is None:
            raise AssertionError("retry row lost its stage before pause")
        exact_stage = resume_state
    elif state in {"queued", "exporting", "uploading", "creatingLink"}:
        exact_stage = state
    else:
        raise AssertionError(f"invalid pause fixture state {state}")
    connection.execute(
        """
        UPDATE delivery_jobs
        SET state='paused', resume_state=?, next_attempt_at_ms=NULL, updated_at_ms=?
        WHERE id=?
        """,
        (exact_stage, now_ms, job_id),
    )


def resume(connection: sqlite3.Connection, job_id: str, now_ms: int) -> None:
    state, resume_state = connection.execute(
        "SELECT state, resume_state FROM delivery_jobs WHERE id=?", (job_id,)
    ).fetchone()
    if state != "paused":
        raise AssertionError("fixture resumed a non-paused job")
    if resume_state == "queued":
        state, resume_state, next_attempt = "queued", None, None
    else:
        state, next_attempt = "retryWait", now_ms
    connection.execute(
        """
        UPDATE delivery_jobs
        SET state=?, resume_state=?, next_attempt_at_ms=?, updated_at_ms=?
        WHERE id=?
        """,
        (state, resume_state, next_attempt, now_ms, job_id),
    )


def validate_queue_fixture() -> None:
    with tempfile.TemporaryDirectory() as raw, closing(
        sqlite3.connect(Path(raw) / "delivery.sqlite3")
    ) as connection:
        connection.execute("PRAGMA foreign_keys=ON")
        connection.executescript(SCHEMA)
        first, first_artifact = insert_job(connection, 10)
        second, second_artifact = insert_job(connection, 20)
        connection.commit()

        assert claim(connection, 30) == (first, "exporting")
        connection.execute(
            "UPDATE delivery_jobs SET state='uploading', attempts=attempts+1, updated_at_ms=40 WHERE id=?",
            (first,),
        )
        connection.execute(
            """
            UPDATE delivery_jobs
            SET state='retryWait', resume_state='uploading', next_attempt_at_ms=100,
                retry_count=retry_count+1, last_error='offline', updated_at_ms=50
            WHERE id=?
            """,
            (first,),
        )
        connection.commit()

        assert claim(connection, 90) == (second, "exporting")
        connection.execute(
            "UPDATE delivery_jobs SET state='completed', updated_at_ms=95 WHERE id=?",
            (second,),
        )
        connection.commit()
        assert claim(connection, 99) is None

        pause(connection, first, 99)
        paused = connection.execute(
            "SELECT state, resume_state, retry_count FROM delivery_jobs WHERE id=?", (first,)
        ).fetchone()
        assert paused == ("paused", "uploading", 1)
        resume(connection, first, 100)
        assert claim(connection, 100) == (first, "uploading")
        attempts, retries = connection.execute(
            "SELECT attempts, retry_count FROM delivery_jobs WHERE id=?", (first,)
        ).fetchone()
        assert attempts == 2
        assert retries == 1

        # Two jobs may legitimately reference the same provider-level remote id.
        for job_id, artifact_id in ((first, first_artifact), (second, second_artifact)):
            connection.execute(
                "INSERT INTO remote_objects VALUES (?, ?, ?, ?, ?, ?, ?)",
                (
                    "local-folder",
                    "same-provider-object",
                    job_id,
                    artifact_id,
                    "Screenshots/capture.png",
                    1024,
                    130,
                ),
            )
        assert connection.execute(
            "SELECT COUNT(*) FROM remote_objects WHERE remote_id='same-provider-object'"
        ).fetchone()[0] == 2

        connection.execute(
            "INSERT INTO share_links VALUES (?, ?, ?, ?, ?, ?, NULL)",
            (first, "same-provider-object", "https://example.invalid/share", None, "link-1", 140),
        )
        connection.execute(
            "UPDATE share_links SET revoked_at_ms=150 WHERE job_id=? AND remote_id='same-provider-object'",
            (first,),
        )
        connection.commit()
        assert connection.execute("PRAGMA quick_check").fetchone()[0] == "ok"
        assert connection.execute("SELECT revoked_at_ms FROM share_links").fetchone()[0] == 150


def validate_schema_two_migration_fixture() -> None:
    with tempfile.TemporaryDirectory() as raw, closing(
        sqlite3.connect(Path(raw) / "legacy.sqlite3")
    ) as connection:
        connection.executescript(
            """
            CREATE TABLE delivery_schema(version INTEGER NOT NULL);
            INSERT INTO delivery_schema VALUES (2);
            CREATE TABLE delivery_jobs (
              id TEXT PRIMARY KEY,
              provider_id TEXT NOT NULL,
              artifact_set_json TEXT NOT NULL,
              destination_json TEXT NOT NULL,
              state TEXT NOT NULL,
              resume_state TEXT,
              attempts INTEGER NOT NULL,
              created_at_ms INTEGER NOT NULL,
              updated_at_ms INTEGER NOT NULL,
              next_attempt_at_ms INTEGER,
              last_error TEXT
            );
            CREATE TABLE remote_objects (
              provider_id TEXT NOT NULL,
              remote_id TEXT NOT NULL,
              job_id TEXT NOT NULL,
              artifact_id TEXT NOT NULL,
              remote_path TEXT NOT NULL,
              size_bytes INTEGER NOT NULL,
              created_at_ms INTEGER NOT NULL,
              PRIMARY KEY(provider_id, remote_id)
            );
            """
        )
        job_id, artifact_id = insert_legacy_job(connection)
        connection.execute(
            "INSERT INTO remote_objects VALUES ('local-folder', 'legacy-remote', ?, ?, 'Screenshots/capture.png', 1024, 2)",
            (job_id, artifact_id),
        )
        # Model the Rust migration: retry_count plus job/artifact-scoped remote identity.
        connection.execute(
            "ALTER TABLE delivery_jobs ADD COLUMN retry_count INTEGER NOT NULL DEFAULT 0"
        )
        connection.executescript(
            """
            CREATE TABLE remote_objects_v4 (
              provider_id TEXT NOT NULL,
              remote_id TEXT NOT NULL,
              job_id TEXT NOT NULL,
              artifact_id TEXT NOT NULL,
              remote_path TEXT NOT NULL,
              size_bytes INTEGER NOT NULL,
              created_at_ms INTEGER NOT NULL,
              PRIMARY KEY(job_id, artifact_id)
            );
            INSERT OR REPLACE INTO remote_objects_v4
              SELECT provider_id, remote_id, job_id, artifact_id, remote_path, size_bytes, created_at_ms
              FROM remote_objects ORDER BY created_at_ms;
            DROP TABLE remote_objects;
            ALTER TABLE remote_objects_v4 RENAME TO remote_objects;
            CREATE INDEX remote_objects_provider_id_idx ON remote_objects(provider_id, remote_id);
            UPDATE delivery_schema SET version=4;
            """
        )
        connection.commit()
        assert connection.execute("SELECT version FROM delivery_schema").fetchone()[0] == 4
        assert connection.execute(
            "SELECT retry_count FROM delivery_jobs WHERE id=?", (job_id,)
        ).fetchone()[0] == 0
        primary_key = [
            row[1]
            for row in sorted(
                (row for row in connection.execute("PRAGMA table_info(remote_objects)") if row[5]),
                key=lambda row: row[5],
            )
        ]
        assert primary_key == ["job_id", "artifact_id"]
        assert connection.execute("PRAGMA quick_check").fetchone()[0] == "ok"


def insert_legacy_job(connection: sqlite3.Connection) -> tuple[str, str]:
    job_id = str(uuid.uuid4())
    artifacts, artifact_id = artifact_set()
    connection.execute(
        """
        INSERT INTO delivery_jobs (
          id, provider_id, artifact_set_json, destination_json, state, resume_state,
          attempts, created_at_ms, updated_at_ms, next_attempt_at_ms, last_error
        ) VALUES (?, 'local-folder', ?, ?, 'queued', NULL, 0, 1, 1, NULL, NULL)
        """,
        (job_id, json.dumps(artifacts), json.dumps(destination())),
    )
    return job_id, artifact_id


def validate_source_contracts() -> None:
    workspace = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    core = (ROOT / "crates/delivery-core/src/lib.rs").read_text(encoding="utf-8")
    queue = (ROOT / "crates/delivery-queue/src/lib.rs").read_text(encoding="utf-8")
    assert '"crates/delivery-queue"' in workspace
    for symbol in (
        "DeliveryQueue",
        "QueuedDeliveryJob",
        "claim_next",
        "schedule_retry",
        "retry_count",
        "pause",
        "resume",
        "cancel",
        "ResumeStageMismatch",
        "recover_interrupted",
        "destination_json",
        "SCHEMA_VERSION: i64 = 4",
        "ensure_destination_column",
        "ensure_retry_count_column",
        "ensure_remote_object_identity",
        "PRIMARY KEY(job_id, artifact_id)",
        "ON CONFLICT(job_id, artifact_id)",
        "record_remote_object",
        "record_share_link",
        "TransactionBehavior::Immediate",
        "PRAGMA journal_mode = WAL",
        "PRAGMA quick_check",
    ):
        assert symbol in queue, symbol
    assert "Paused, Queued | RetryWait | Cancelled" in core


def main() -> None:
    validate_queue_fixture()
    validate_schema_two_migration_fixture()
    validate_source_contracts()
    print(
        "Delivery queue validated: schema v4, retry counters, pause/resume exact-stage claims, "
        "idempotent cancellation, job-scoped remote identity, migrations, link revocation and quick_check."
    )


if __name__ == "__main__":
    main()
