use std::path::Path;
use std::time::Duration;

use atlas_delivery_core::{
    DeliveryDestination, DeliveryError, DeliveryJob, DeliveryJobState, RemoteObject, ShareLink,
};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

const SCHEMA_VERSION: i64 = 4;
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QueuedDeliveryJob {
    pub job: DeliveryJob,
    pub resume_state: Option<DeliveryJobState>,
    pub next_attempt_at_ms: Option<i64>,
    pub retry_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StoredRemoteObject {
    pub job_id: Uuid,
    pub artifact_id: Uuid,
    pub object: RemoteObject,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StoredShareLink {
    pub job_id: Uuid,
    pub remote_id: String,
    pub link: ShareLink,
    pub created_at_ms: i64,
    pub revoked_at_ms: Option<i64>,
}

pub struct DeliveryQueue {
    connection: Connection,
}

impl DeliveryQueue {
    /// Opens or creates a file-backed delivery queue.
    ///
    /// # Errors
    ///
    /// Returns an error when the parent directory, `SQLite` connection, configuration, or migration
    /// cannot be completed.
    pub fn open(path: &Path) -> Result<Self, DeliveryQueueError> {
        if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|source| DeliveryQueueError::CreateDirectory {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let connection = Connection::open(path)?;
        configure_connection(&connection, true)?;
        migrate(&connection)?;
        Ok(Self { connection })
    }

    /// Opens and migrates an in-memory delivery queue.
    ///
    /// # Errors
    ///
    /// Returns an error when `SQLite` setup or migration fails.
    pub fn open_in_memory() -> Result<Self, DeliveryQueueError> {
        let connection = Connection::open_in_memory()?;
        configure_connection(&connection, false)?;
        migrate(&connection)?;
        Ok(Self { connection })
    }

    /// Validates and persists a newly queued job.
    ///
    /// # Errors
    ///
    /// Returns an error when the job is invalid or not queued, serialization fails, or the `SQLite`
    /// insert fails.
    pub fn enqueue(&self, job: DeliveryJob) -> Result<QueuedDeliveryJob, DeliveryQueueError> {
        if job.state != DeliveryJobState::Queued {
            return Err(DeliveryQueueError::EnqueueState(job.state));
        }
        job.validate()?;
        let record = QueuedDeliveryJob {
            job,
            resume_state: None,
            next_attempt_at_ms: None,
            retry_count: 0,
        };
        insert_job(&self.connection, &record)?;
        Ok(record)
    }

    /// Loads a job by identifier.
    ///
    /// # Errors
    ///
    /// Returns an error when `SQLite` access, deserialization, or stored-state decoding fails.
    pub fn get(&self, job_id: Uuid) -> Result<Option<QueuedDeliveryJob>, DeliveryQueueError> {
        load_job(&self.connection, job_id)
    }

    /// Lists queued delivery records in creation order.
    ///
    /// # Errors
    ///
    /// Returns an error when the limit exceeds `SQLite`'s range, or a query or row decode fails.
    pub fn list(&self, limit: usize) -> Result<Vec<QueuedDeliveryJob>, DeliveryQueueError> {
        let limit = i64::try_from(limit.max(1)).map_err(|_| DeliveryQueueError::IntegerOverflow)?;
        let mut statement = self.connection.prepare_cached(
            "SELECT id, provider_id, artifact_set_json, destination_json, state, resume_state, attempts,
                    retry_count, created_at_ms, updated_at_ms, next_attempt_at_ms, last_error
             FROM delivery_jobs
             ORDER BY created_at_ms, id
             LIMIT ?1",
        )?;
        let rows = statement.query_map([limit], map_job_row)?;
        let mut jobs = Vec::new();
        for row in rows {
            jobs.push(row?);
        }
        Ok(jobs)
    }

    /// Atomically claims the next runnable queued or retrying job.
    ///
    /// # Errors
    ///
    /// Returns an error when a retry has no resume state, a transition is invalid, or the `SQLite`
    /// transaction fails.
    pub fn claim_next(&mut self, now_ms: i64) -> Result<Option<QueuedDeliveryJob>, DeliveryQueueError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let record = transaction
            .query_row(
                "SELECT id, provider_id, artifact_set_json, destination_json, state, resume_state, attempts,
                        retry_count, created_at_ms, updated_at_ms, next_attempt_at_ms, last_error
                 FROM delivery_jobs
                 WHERE state = 'queued'
                    OR (state = 'retryWait' AND next_attempt_at_ms <= ?1)
                 ORDER BY COALESCE(next_attempt_at_ms, created_at_ms), created_at_ms, id
                 LIMIT 1",
                [now_ms],
                map_job_row,
            )
            .optional()?;
        let Some(mut record) = record else {
            transaction.commit()?;
            return Ok(None);
        };
        let next = if record.job.state == DeliveryJobState::Queued {
            DeliveryJobState::Exporting
        } else {
            record
                .resume_state
                .ok_or(DeliveryQueueError::MissingResumeState(record.job.id))?
        };
        record.job.transition(next, now_ms)?;
        record.resume_state = None;
        record.next_attempt_at_ms = None;
        update_job(&transaction, &record)?;
        transaction.commit()?;
        Ok(Some(record))
    }

    /// Atomically transitions a persisted job.
    ///
    /// # Errors
    ///
    /// Returns an error when the job is missing, the transition is invalid, or persistence fails.
    pub fn transition(
        &mut self,
        job_id: Uuid,
        next: DeliveryJobState,
        now_ms: i64,
    ) -> Result<QueuedDeliveryJob, DeliveryQueueError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut record =
            load_job_in_transaction(&transaction, job_id)?.ok_or(DeliveryQueueError::JobNotFound(job_id))?;
        record.job.transition(next, now_ms)?;
        record.resume_state = None;
        record.next_attempt_at_ms = None;
        update_job(&transaction, &record)?;
        transaction.commit()?;
        Ok(record)
    }

    /// Schedules a failed stage to resume at or after a timestamp.
    ///
    /// # Errors
    ///
    /// Returns an error for an unsupported or mismatched resume stage, a missing job, an invalid
    /// transition, or a failed transaction.
    pub fn schedule_retry(
        &mut self,
        job_id: Uuid,
        resume_state: DeliveryJobState,
        next_attempt_at_ms: i64,
        error: impl Into<String>,
        now_ms: i64,
    ) -> Result<QueuedDeliveryJob, DeliveryQueueError> {
        if !matches!(
            resume_state,
            DeliveryJobState::Exporting | DeliveryJobState::Uploading | DeliveryJobState::CreatingLink
        ) {
            return Err(DeliveryQueueError::InvalidResumeState(resume_state));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut record =
            load_job_in_transaction(&transaction, job_id)?.ok_or(DeliveryQueueError::JobNotFound(job_id))?;
        if record.job.state != resume_state {
            return Err(DeliveryQueueError::ResumeStageMismatch {
                current: record.job.state,
                requested: resume_state,
            });
        }
        record.job.transition(DeliveryJobState::RetryWait, now_ms)?;
        record.job.last_error = Some(error.into());
        record.resume_state = Some(resume_state);
        record.next_attempt_at_ms = Some(next_attempt_at_ms.max(now_ms));
        record.retry_count = record.retry_count.saturating_add(1);
        update_job(&transaction, &record)?;
        transaction.commit()?;
        Ok(record)
    }

    /// Marks a persisted job as terminally failed.
    ///
    /// # Errors
    ///
    /// Returns an error when the job is missing, the transition is invalid, or persistence fails.
    pub fn mark_failed(
        &mut self,
        job_id: Uuid,
        error: impl Into<String>,
        now_ms: i64,
    ) -> Result<QueuedDeliveryJob, DeliveryQueueError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut record =
            load_job_in_transaction(&transaction, job_id)?.ok_or(DeliveryQueueError::JobNotFound(job_id))?;
        record.job.transition(DeliveryJobState::Failed, now_ms)?;
        record.job.last_error = Some(error.into());
        record.resume_state = None;
        record.next_attempt_at_ms = None;
        update_job(&transaction, &record)?;
        transaction.commit()?;
        Ok(record)
    }

    /// Pauses a non-terminal job while preserving its resume stage.
    ///
    /// # Errors
    ///
    /// Returns an error when the job is missing, terminal, lacks a resume state, cannot transition,
    /// or persistence fails.
    pub fn pause(&mut self, job_id: Uuid, now_ms: i64) -> Result<QueuedDeliveryJob, DeliveryQueueError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut record =
            load_job_in_transaction(&transaction, job_id)?.ok_or(DeliveryQueueError::JobNotFound(job_id))?;
        if record.job.state.is_terminal() {
            return Err(DeliveryQueueError::CannotPause(record.job.state));
        }
        if record.job.state == DeliveryJobState::Paused {
            transaction.commit()?;
            return Ok(record);
        }
        let resume_state = match record.job.state {
            DeliveryJobState::Queued => DeliveryJobState::Queued,
            DeliveryJobState::RetryWait => record
                .resume_state
                .ok_or(DeliveryQueueError::MissingResumeState(record.job.id))?,
            stage @ (DeliveryJobState::Exporting
            | DeliveryJobState::Uploading
            | DeliveryJobState::CreatingLink) => stage,
            DeliveryJobState::Paused
            | DeliveryJobState::Completed
            | DeliveryJobState::Failed
            | DeliveryJobState::Cancelled => {
                return Err(DeliveryQueueError::CannotPause(record.job.state));
            }
        };
        record.job.transition(DeliveryJobState::Paused, now_ms)?;
        record.resume_state = Some(resume_state);
        record.next_attempt_at_ms = None;
        update_job(&transaction, &record)?;
        transaction.commit()?;
        Ok(record)
    }

    /// Resumes a paused job immediately.
    ///
    /// # Errors
    ///
    /// Returns an error when the job is missing or not paused, its transition is invalid, or
    /// persistence fails.
    pub fn resume(&mut self, job_id: Uuid, now_ms: i64) -> Result<QueuedDeliveryJob, DeliveryQueueError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut record =
            load_job_in_transaction(&transaction, job_id)?.ok_or(DeliveryQueueError::JobNotFound(job_id))?;
        if record.job.state != DeliveryJobState::Paused {
            return Err(DeliveryQueueError::JobNotPaused(record.job.state));
        }
        let resume_state = record.resume_state.unwrap_or(DeliveryJobState::Queued);
        if resume_state == DeliveryJobState::Queued {
            record.job.transition(DeliveryJobState::Queued, now_ms)?;
            record.resume_state = None;
            record.next_attempt_at_ms = None;
        } else {
            record.job.transition(DeliveryJobState::RetryWait, now_ms)?;
            record.resume_state = Some(resume_state);
            record.next_attempt_at_ms = Some(now_ms);
        }
        update_job(&transaction, &record)?;
        transaction.commit()?;
        Ok(record)
    }

    /// Cancels a non-terminal job.
    ///
    /// # Errors
    ///
    /// Returns an error when the job is missing, already terminal, cannot transition, or persistence
    /// fails.
    pub fn cancel(&mut self, job_id: Uuid, now_ms: i64) -> Result<QueuedDeliveryJob, DeliveryQueueError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut record =
            load_job_in_transaction(&transaction, job_id)?.ok_or(DeliveryQueueError::JobNotFound(job_id))?;
        if record.job.state == DeliveryJobState::Cancelled {
            transaction.commit()?;
            return Ok(record);
        }
        if record.job.state.is_terminal() {
            return Err(DeliveryQueueError::CannotCancel(record.job.state));
        }
        record.job.transition(DeliveryJobState::Cancelled, now_ms)?;
        record.resume_state = None;
        record.next_attempt_at_ms = None;
        update_job(&transaction, &record)?;
        transaction.commit()?;
        Ok(record)
    }

    /// Moves in-progress jobs left by a stopped process into retry wait.
    ///
    /// # Errors
    ///
    /// Returns an error when the `SQLite` recovery transaction fails or a stored row is malformed.
    pub fn recover_interrupted(&mut self, now_ms: i64) -> Result<usize, DeliveryQueueError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut statement = transaction.prepare(
            "SELECT id, state
             FROM delivery_jobs
             WHERE state IN ('exporting', 'uploading', 'creatingLink')",
        )?;
        let interrupted = statement
            .query_map([], |row| {
                let id: String = row.get(0)?;
                let state: String = row.get(1)?;
                Ok((id, state))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);

        for (id, state) in &interrupted {
            transaction.execute(
                "UPDATE delivery_jobs
                 SET state = 'retryWait', resume_state = ?2, next_attempt_at_ms = ?3,
                     updated_at_ms = ?3, retry_count = retry_count + 1,
                     last_error = 'Recovered after an interrupted delivery process'
                 WHERE id = ?1",
                params![id, state, now_ms],
            )?;
        }
        transaction.commit()?;
        Ok(interrupted.len())
    }

    /// Inserts or updates a remote object produced by one artifact upload.
    ///
    /// # Errors
    ///
    /// Returns an error when the object size exceeds `SQLite`'s range or the write fails.
    pub fn record_remote_object(&self, record: &StoredRemoteObject) -> Result<(), DeliveryQueueError> {
        self.connection.execute(
            "INSERT INTO remote_objects (
               provider_id, remote_id, job_id, artifact_id, remote_path, size_bytes, created_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(job_id, artifact_id) DO UPDATE SET
               provider_id = excluded.provider_id,
               remote_id = excluded.remote_id,
               remote_path = excluded.remote_path,
               size_bytes = excluded.size_bytes,
               created_at_ms = excluded.created_at_ms",
            params![
                record.object.provider_id,
                record.object.remote_id,
                record.job_id.to_string(),
                record.artifact_id.to_string(),
                record.object.remote_path,
                sqlite_u64(record.object.size_bytes)?,
                record.created_at_ms,
            ],
        )?;
        Ok(())
    }

    /// Inserts or updates a share-link record.
    ///
    /// # Errors
    ///
    /// Returns [`DeliveryQueueError`] when the `SQLite` write fails.
    pub fn record_share_link(&self, record: &StoredShareLink) -> Result<(), DeliveryQueueError> {
        self.connection.execute(
            "INSERT INTO share_links (
               job_id, remote_id, url, expires_at_ms, remote_link_id, created_at_ms, revoked_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(job_id, remote_id, url) DO UPDATE SET
               expires_at_ms = excluded.expires_at_ms,
               remote_link_id = excluded.remote_link_id,
               revoked_at_ms = excluded.revoked_at_ms",
            params![
                record.job_id.to_string(),
                record.remote_id,
                record.link.url,
                record.link.expires_at_ms,
                record.link.remote_link_id,
                record.created_at_ms,
                record.revoked_at_ms,
            ],
        )?;
        Ok(())
    }

    /// Loads the most recent remote object for a job artifact.
    ///
    /// # Errors
    ///
    /// Returns an error when the `SQLite` query fails or stored object data is malformed.
    pub fn remote_object_for_artifact(
        &self,
        job_id: Uuid,
        artifact_id: Uuid,
    ) -> Result<Option<StoredRemoteObject>, DeliveryQueueError> {
        self.connection
            .query_row(
                "SELECT provider_id, remote_id, remote_path, size_bytes, created_at_ms
                 FROM remote_objects
                 WHERE job_id = ?1 AND artifact_id = ?2
                 ORDER BY created_at_ms DESC
                 LIMIT 1",
                params![job_id.to_string(), artifact_id.to_string()],
                |row| map_remote_object_row(row, job_id, artifact_id),
            )
            .optional()
            .map_err(DeliveryQueueError::from)
    }

    /// Lists every recorded remote object for a job.
    ///
    /// # Errors
    ///
    /// Returns an error when the `SQLite` query fails or a stored identifier or object is malformed.
    pub fn remote_objects_for_job(
        &self,
        job_id: Uuid,
    ) -> Result<Vec<StoredRemoteObject>, DeliveryQueueError> {
        let mut statement = self.connection.prepare_cached(
            "SELECT artifact_id, provider_id, remote_id, remote_path, size_bytes, created_at_ms
             FROM remote_objects
             WHERE job_id = ?1
             ORDER BY created_at_ms, artifact_id",
        )?;
        let rows = statement.query_map([job_id.to_string()], |row| {
            let artifact_id_text: String = row.get(0)?;
            let artifact_id = Uuid::parse_str(&artifact_id_text).map_err(to_sql_conversion_error)?;
            map_remote_object_row_at(row, 1, job_id, artifact_id)
        })?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row?);
        }
        Ok(records)
    }

    /// Loads the most recent non-revoked share link for a remote object.
    ///
    /// # Errors
    ///
    /// Returns an error when the `SQLite` query fails or stored link data is malformed.
    pub fn active_share_link_for_remote(
        &self,
        job_id: Uuid,
        remote_id: &str,
    ) -> Result<Option<StoredShareLink>, DeliveryQueueError> {
        self.connection
            .query_row(
                "SELECT url, expires_at_ms, remote_link_id, created_at_ms, revoked_at_ms
                 FROM share_links
                 WHERE job_id = ?1 AND remote_id = ?2 AND revoked_at_ms IS NULL
                 ORDER BY created_at_ms DESC
                 LIMIT 1",
                params![job_id.to_string(), remote_id],
                |row| map_share_link_row(row, job_id, remote_id.to_owned()),
            )
            .optional()
            .map_err(DeliveryQueueError::from)
    }

    /// Lists all share links recorded for a job.
    ///
    /// # Errors
    ///
    /// Returns an error when the `SQLite` query fails or stored link data is malformed.
    pub fn share_links_for_job(&self, job_id: Uuid) -> Result<Vec<StoredShareLink>, DeliveryQueueError> {
        let mut statement = self.connection.prepare_cached(
            "SELECT remote_id, url, expires_at_ms, remote_link_id, created_at_ms, revoked_at_ms
             FROM share_links
             WHERE job_id = ?1
             ORDER BY created_at_ms, remote_id, url",
        )?;
        let rows = statement.query_map([job_id.to_string()], |row| {
            let remote_id: String = row.get(0)?;
            map_share_link_row_at(row, 1, job_id, remote_id)
        })?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row?);
        }
        Ok(records)
    }

    /// Deletes the recorded remote object for one job artifact.
    ///
    /// # Errors
    ///
    /// Returns [`DeliveryQueueError`] when the `SQLite` delete fails.
    pub fn delete_remote_object(&self, job_id: Uuid, artifact_id: Uuid) -> Result<bool, DeliveryQueueError> {
        let deleted = self.connection.execute(
            "DELETE FROM remote_objects WHERE job_id = ?1 AND artifact_id = ?2",
            params![job_id.to_string(), artifact_id.to_string()],
        )?;
        Ok(deleted > 0)
    }

    /// Revokes every active share link for a remote object.
    ///
    /// # Errors
    ///
    /// Returns [`DeliveryQueueError`] when the `SQLite` update fails.
    pub fn revoke_share_links_for_remote(
        &self,
        job_id: Uuid,
        remote_id: &str,
        revoked_at_ms: i64,
    ) -> Result<usize, DeliveryQueueError> {
        Ok(self.connection.execute(
            "UPDATE share_links
             SET revoked_at_ms = ?3
             WHERE job_id = ?1 AND remote_id = ?2 AND revoked_at_ms IS NULL",
            params![job_id.to_string(), remote_id, revoked_at_ms],
        )?)
    }

    /// Revokes one exact active share-link URL.
    ///
    /// # Errors
    ///
    /// Returns [`DeliveryQueueError`] when the `SQLite` update fails.
    pub fn revoke_share_link(
        &self,
        job_id: Uuid,
        remote_id: &str,
        url: &str,
        revoked_at_ms: i64,
    ) -> Result<bool, DeliveryQueueError> {
        let updated = self.connection.execute(
            "UPDATE share_links
             SET revoked_at_ms = ?4
             WHERE job_id = ?1 AND remote_id = ?2 AND url = ?3 AND revoked_at_ms IS NULL",
            params![job_id.to_string(), remote_id, url, revoked_at_ms],
        )?;
        Ok(updated > 0)
    }

    /// Runs `SQLite`'s quick integrity check.
    ///
    /// # Errors
    ///
    /// Returns [`DeliveryQueueError`] when the pragma query fails.
    pub fn quick_check(&self) -> Result<String, DeliveryQueueError> {
        Ok(self
            .connection
            .query_row("PRAGMA quick_check", [], |row| row.get(0))?)
    }
}

fn configure_connection(connection: &Connection, wal: bool) -> Result<(), DeliveryQueueError> {
    connection.busy_timeout(BUSY_TIMEOUT)?;
    connection.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL;")?;
    if wal {
        connection.execute_batch("PRAGMA journal_mode = WAL;")?;
    }
    Ok(())
}

fn migrate(connection: &Connection) -> Result<(), DeliveryQueueError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS delivery_schema (
           version INTEGER NOT NULL
         );",
    )?;
    let version = connection
        .query_row("SELECT version FROM delivery_schema LIMIT 1", [], |row| {
            row.get::<_, i64>(0)
        })
        .optional()?;

    match version {
        None => {
            create_current_schema(connection)?;
            ensure_destination_column(connection)?;
            ensure_retry_count_column(connection)?;
            ensure_remote_object_identity(connection)?;
            connection.execute(
                "INSERT INTO delivery_schema(version) VALUES (?1)",
                [SCHEMA_VERSION],
            )?;
        }
        Some(1) => {
            ensure_destination_column(connection)?;
            ensure_retry_count_column(connection)?;
            create_current_schema(connection)?;
            ensure_remote_object_identity(connection)?;
            connection.execute("UPDATE delivery_schema SET version = ?1", [SCHEMA_VERSION])?;
        }
        Some(2 | 3) => {
            ensure_retry_count_column(connection)?;
            create_current_schema(connection)?;
            ensure_remote_object_identity(connection)?;
            connection.execute("UPDATE delivery_schema SET version = ?1", [SCHEMA_VERSION])?;
        }
        Some(found) if found == SCHEMA_VERSION => {
            create_current_schema(connection)?;
            ensure_destination_column(connection)?;
            ensure_retry_count_column(connection)?;
            ensure_remote_object_identity(connection)?;
        }
        Some(found) => {
            return Err(DeliveryQueueError::UnsupportedSchema {
                found,
                supported: SCHEMA_VERSION,
            });
        }
    }
    Ok(())
}

fn create_current_schema(connection: &Connection) -> Result<(), DeliveryQueueError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS delivery_jobs (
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
         CREATE INDEX IF NOT EXISTS delivery_jobs_ready_idx
           ON delivery_jobs(state, next_attempt_at_ms, created_at_ms);
         CREATE TABLE IF NOT EXISTS remote_objects (
           provider_id TEXT NOT NULL,
           remote_id TEXT NOT NULL,
           job_id TEXT NOT NULL REFERENCES delivery_jobs(id) ON DELETE CASCADE,
           artifact_id TEXT NOT NULL,
           remote_path TEXT NOT NULL,
           size_bytes INTEGER NOT NULL,
           created_at_ms INTEGER NOT NULL,
           PRIMARY KEY(job_id, artifact_id)
         );
         CREATE INDEX IF NOT EXISTS remote_objects_provider_id_idx
           ON remote_objects(provider_id, remote_id);
         CREATE TABLE IF NOT EXISTS share_links (
           job_id TEXT NOT NULL REFERENCES delivery_jobs(id) ON DELETE CASCADE,
           remote_id TEXT NOT NULL,
           url TEXT NOT NULL,
           expires_at_ms INTEGER,
           remote_link_id TEXT,
           created_at_ms INTEGER NOT NULL,
           revoked_at_ms INTEGER,
           PRIMARY KEY(job_id, remote_id, url)
         );",
    )?;
    Ok(())
}

fn ensure_remote_object_identity(connection: &Connection) -> Result<(), DeliveryQueueError> {
    if !table_exists(connection, "remote_objects")? {
        return Ok(());
    }
    let mut statement = connection.prepare("PRAGMA table_info(remote_objects)")?;
    let rows = statement.query_map([], |row| Ok((row.get::<_, String>(1)?, row.get::<_, i64>(5)?)))?;
    let mut primary_key = Vec::new();
    for row in rows {
        let (name, position) = row?;
        if position > 0 {
            primary_key.push((position, name));
        }
    }
    primary_key.sort_by_key(|(position, _)| *position);
    let primary_key_names = primary_key
        .iter()
        .map(|(_, name)| name.as_str())
        .collect::<Vec<_>>();
    let desired = primary_key_names.as_slice() == ["job_id", "artifact_id"];
    if desired {
        connection.execute(
            "CREATE INDEX IF NOT EXISTS remote_objects_provider_id_idx ON remote_objects(provider_id, remote_id)",
            [],
        )?;
        return Ok(());
    }

    let transaction = connection.unchecked_transaction()?;
    transaction.execute_batch(
        "CREATE TABLE remote_objects_v4 (
           provider_id TEXT NOT NULL,
           remote_id TEXT NOT NULL,
           job_id TEXT NOT NULL REFERENCES delivery_jobs(id) ON DELETE CASCADE,
           artifact_id TEXT NOT NULL,
           remote_path TEXT NOT NULL,
           size_bytes INTEGER NOT NULL,
           created_at_ms INTEGER NOT NULL,
           PRIMARY KEY(job_id, artifact_id)
         );
         INSERT OR REPLACE INTO remote_objects_v4 (
           provider_id, remote_id, job_id, artifact_id, remote_path, size_bytes, created_at_ms
         )
         SELECT provider_id, remote_id, job_id, artifact_id, remote_path, size_bytes, created_at_ms
         FROM remote_objects
         ORDER BY created_at_ms;
         DROP TABLE remote_objects;
         ALTER TABLE remote_objects_v4 RENAME TO remote_objects;
         CREATE INDEX remote_objects_provider_id_idx
           ON remote_objects(provider_id, remote_id);",
    )?;
    transaction.commit()?;
    Ok(())
}

fn table_exists(connection: &Connection, table: &str) -> Result<bool, DeliveryQueueError> {
    Ok(connection
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [table],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

fn ensure_destination_column(connection: &Connection) -> Result<(), DeliveryQueueError> {
    if !table_exists(connection, "delivery_jobs")? {
        return Ok(());
    }
    if !column_exists(connection, "delivery_jobs", "destination_json")? {
        connection.execute("ALTER TABLE delivery_jobs ADD COLUMN destination_json TEXT", [])?;
    }
    let destination = serde_json::to_string(&DeliveryDestination::default())?;
    connection.execute(
        "UPDATE delivery_jobs
         SET destination_json = ?1
         WHERE destination_json IS NULL OR destination_json = ''",
        [destination],
    )?;
    Ok(())
}

fn ensure_retry_count_column(connection: &Connection) -> Result<(), DeliveryQueueError> {
    if !table_exists(connection, "delivery_jobs")? {
        return Ok(());
    }
    if !column_exists(connection, "delivery_jobs", "retry_count")? {
        connection.execute(
            "ALTER TABLE delivery_jobs ADD COLUMN retry_count INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    Ok(())
}

fn column_exists(connection: &Connection, table: &str, column: &str) -> Result<bool, DeliveryQueueError> {
    let mut statement = connection.prepare(&format!("PRAGMA table_info({table})"))?;
    let columns = statement.query_map([], |row| row.get::<_, String>(1))?;
    for existing in columns {
        if existing? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

fn insert_job(connection: &Connection, record: &QueuedDeliveryJob) -> Result<(), DeliveryQueueError> {
    connection.execute(
        "INSERT INTO delivery_jobs (
           id, provider_id, artifact_set_json, destination_json, state, resume_state, attempts,
           retry_count, created_at_ms, updated_at_ms, next_attempt_at_ms, last_error
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        job_params(record)?,
    )?;
    Ok(())
}

fn update_job(transaction: &Transaction<'_>, record: &QueuedDeliveryJob) -> Result<(), DeliveryQueueError> {
    let changed = transaction.execute(
        "UPDATE delivery_jobs SET
           provider_id = ?2,
           artifact_set_json = ?3,
           destination_json = ?4,
           state = ?5,
           resume_state = ?6,
           attempts = ?7,
           retry_count = ?8,
           created_at_ms = ?9,
           updated_at_ms = ?10,
           next_attempt_at_ms = ?11,
           last_error = ?12
         WHERE id = ?1",
        job_params(record)?,
    )?;
    if changed == 0 {
        return Err(DeliveryQueueError::JobNotFound(record.job.id));
    }
    Ok(())
}

fn job_params(record: &QueuedDeliveryJob) -> Result<[rusqlite::types::Value; 12], DeliveryQueueError> {
    use rusqlite::types::Value;

    Ok([
        record.job.id.to_string().into(),
        record.job.provider_id.clone().into(),
        serde_json::to_string(&record.job.artifact_set)?.into(),
        serde_json::to_string(&record.job.destination)?.into(),
        state_name(record.job.state).to_owned().into(),
        record
            .resume_state
            .map(state_name)
            .map_or(Value::Null, |state| Value::Text(state.to_owned())),
        i64::from(record.job.attempts).into(),
        i64::from(record.retry_count).into(),
        record.job.created_at_ms.into(),
        record.job.updated_at_ms.into(),
        record.next_attempt_at_ms.map_or(Value::Null, Value::Integer),
        record.job.last_error.clone().map_or(Value::Null, Value::Text),
    ])
}

fn load_job(connection: &Connection, job_id: Uuid) -> Result<Option<QueuedDeliveryJob>, DeliveryQueueError> {
    Ok(connection
        .query_row(
            "SELECT id, provider_id, artifact_set_json, destination_json, state, resume_state, attempts,
                    retry_count, created_at_ms, updated_at_ms, next_attempt_at_ms, last_error
             FROM delivery_jobs WHERE id = ?1",
            [job_id.to_string()],
            map_job_row,
        )
        .optional()?)
}

fn load_job_in_transaction(
    transaction: &Transaction<'_>,
    job_id: Uuid,
) -> Result<Option<QueuedDeliveryJob>, DeliveryQueueError> {
    Ok(transaction
        .query_row(
            "SELECT id, provider_id, artifact_set_json, destination_json, state, resume_state, attempts,
                    retry_count, created_at_ms, updated_at_ms, next_attempt_at_ms, last_error
             FROM delivery_jobs WHERE id = ?1",
            [job_id.to_string()],
            map_job_row,
        )
        .optional()?)
}

fn map_job_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<QueuedDeliveryJob> {
    let id_text: String = row.get(0)?;
    let artifact_json: String = row.get(2)?;
    let destination_json: String = row.get(3)?;
    let state_text: String = row.get(4)?;
    let resume_text: Option<String> = row.get(5)?;
    let attempts: i64 = row.get(6)?;
    let retry_count: i64 = row.get(7)?;
    let id = Uuid::parse_str(&id_text).map_err(to_sql_conversion_error)?;
    let artifact_set = serde_json::from_str(&artifact_json).map_err(to_sql_conversion_error)?;
    let destination = serde_json::from_str(&destination_json).map_err(to_sql_conversion_error)?;
    let state = parse_state(&state_text).map_err(to_sql_conversion_error)?;
    let resume_state = resume_text
        .as_deref()
        .map(parse_state)
        .transpose()
        .map_err(to_sql_conversion_error)?;
    let attempts = u32::try_from(attempts).map_err(to_sql_conversion_error)?;
    let retry_count = u32::try_from(retry_count).map_err(to_sql_conversion_error)?;
    Ok(QueuedDeliveryJob {
        job: DeliveryJob {
            id,
            provider_id: row.get(1)?,
            artifact_set,
            destination,
            state,
            attempts,
            created_at_ms: row.get(8)?,
            updated_at_ms: row.get(9)?,
            last_error: row.get(11)?,
        },
        resume_state,
        next_attempt_at_ms: row.get(10)?,
        retry_count,
    })
}

fn map_remote_object_row(
    row: &rusqlite::Row<'_>,
    job_id: Uuid,
    artifact_id: Uuid,
) -> rusqlite::Result<StoredRemoteObject> {
    map_remote_object_row_at(row, 0, job_id, artifact_id)
}

fn map_remote_object_row_at(
    row: &rusqlite::Row<'_>,
    offset: usize,
    job_id: Uuid,
    artifact_id: Uuid,
) -> rusqlite::Result<StoredRemoteObject> {
    let size_bytes: i64 = row.get(offset + 3)?;
    let size_bytes = u64::try_from(size_bytes).map_err(to_sql_conversion_error)?;
    Ok(StoredRemoteObject {
        job_id,
        artifact_id,
        object: RemoteObject {
            provider_id: row.get(offset)?,
            remote_id: row.get(offset + 1)?,
            remote_path: row.get(offset + 2)?,
            size_bytes,
        },
        created_at_ms: row.get(offset + 4)?,
    })
}

fn map_share_link_row(
    row: &rusqlite::Row<'_>,
    job_id: Uuid,
    remote_id: String,
) -> rusqlite::Result<StoredShareLink> {
    map_share_link_row_at(row, 0, job_id, remote_id)
}

fn map_share_link_row_at(
    row: &rusqlite::Row<'_>,
    offset: usize,
    job_id: Uuid,
    remote_id: String,
) -> rusqlite::Result<StoredShareLink> {
    Ok(StoredShareLink {
        job_id,
        remote_id,
        link: ShareLink {
            url: row.get(offset)?,
            expires_at_ms: row.get(offset + 1)?,
            remote_link_id: row.get(offset + 2)?,
        },
        created_at_ms: row.get(offset + 3)?,
        revoked_at_ms: row.get(offset + 4)?,
    })
}

const fn state_name(state: DeliveryJobState) -> &'static str {
    match state {
        DeliveryJobState::Queued => "queued",
        DeliveryJobState::Exporting => "exporting",
        DeliveryJobState::Uploading => "uploading",
        DeliveryJobState::CreatingLink => "creatingLink",
        DeliveryJobState::RetryWait => "retryWait",
        DeliveryJobState::Paused => "paused",
        DeliveryJobState::Completed => "completed",
        DeliveryJobState::Failed => "failed",
        DeliveryJobState::Cancelled => "cancelled",
    }
}

fn parse_state(value: &str) -> Result<DeliveryJobState, std::io::Error> {
    match value {
        "queued" => Ok(DeliveryJobState::Queued),
        "exporting" => Ok(DeliveryJobState::Exporting),
        "uploading" => Ok(DeliveryJobState::Uploading),
        "creatingLink" => Ok(DeliveryJobState::CreatingLink),
        "retryWait" => Ok(DeliveryJobState::RetryWait),
        "paused" => Ok(DeliveryJobState::Paused),
        "completed" => Ok(DeliveryJobState::Completed),
        "failed" => Ok(DeliveryJobState::Failed),
        "cancelled" => Ok(DeliveryJobState::Cancelled),
        other => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("invalid persisted delivery state: {other}"),
        )),
    }
}

fn sqlite_u64(value: u64) -> Result<i64, DeliveryQueueError> {
    i64::try_from(value).map_err(|_| DeliveryQueueError::IntegerOverflow)
}

fn to_sql_conversion_error(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(error))
}

#[derive(Debug, Error)]
pub enum DeliveryQueueError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Delivery(#[from] DeliveryError),
    #[error("failed to create delivery queue directory {path}: {source}")]
    CreateDirectory {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("delivery job {0} was not found")]
    JobNotFound(Uuid),
    #[error("delivery job {0} has no retry resume state")]
    MissingResumeState(Uuid),
    #[error("delivery jobs must be enqueued in queued state, found {0:?}")]
    EnqueueState(DeliveryJobState),
    #[error("delivery job cannot be paused from {0:?}")]
    CannotPause(DeliveryJobState),
    #[error("delivery job cannot be resumed because its state is {0:?}")]
    JobNotPaused(DeliveryJobState),
    #[error("delivery job cannot be cancelled from terminal state {0:?}")]
    CannotCancel(DeliveryJobState),
    #[error("invalid delivery retry resume state: {0:?}")]
    InvalidResumeState(DeliveryJobState),
    #[error(
        "delivery retry must resume the stage that failed; current stage is {current:?}, requested {requested:?}"
    )]
    ResumeStageMismatch {
        current: DeliveryJobState,
        requested: DeliveryJobState,
    },
    #[error("delivery queue integer exceeds SQLite range")]
    IntegerOverflow,
    #[error("unsupported delivery queue schema {found}; supported version is {supported}")]
    UnsupportedSchema { found: i64, supported: i64 },
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use atlas_delivery_core::{
        ArtifactKind, ArtifactSet, ConflictPolicy, DeliveryArtifact, DeliveryDestination, DeliveryJob,
        DeliveryJobState, ShareOptions,
    };
    use uuid::Uuid;

    use super::{DeliveryQueue, DeliveryQueueError};

    fn job(created_at_ms: i64) -> DeliveryJob {
        DeliveryJob {
            id: Uuid::new_v4(),
            provider_id: "local-folder".to_owned(),
            artifact_set: ArtifactSet {
                preview_sdr: Some(DeliveryArtifact {
                    id: Uuid::new_v4(),
                    kind: ArtifactKind::PreviewSdr,
                    local_path: PathBuf::from("capture.png"),
                    file_name: "capture.png".to_owned(),
                    content_type: "image/png".to_owned(),
                    size_bytes: 1_024,
                }),
                master_hdr: None,
                editable_project: None,
            },
            destination: DeliveryDestination {
                remote_folder: "Screenshots".to_owned(),
                conflict_policy: ConflictPolicy::Rename,
                share_artifact_id: None,
                share_options: ShareOptions::default(),
            },
            state: DeliveryJobState::Queued,
            attempts: 0,
            created_at_ms,
            updated_at_ms: created_at_ms,
            last_error: None,
        }
    }

    #[test]
    fn queue_claims_jobs_once_and_persists_transitions() -> Result<(), DeliveryQueueError> {
        let mut queue = DeliveryQueue::open_in_memory()?;
        let first = queue.enqueue(job(10))?;
        queue.enqueue(job(20))?;

        let claimed = queue
            .claim_next(30)?
            .ok_or(DeliveryQueueError::JobNotFound(first.job.id))?;
        assert_eq!(claimed.job.id, first.job.id);
        assert_eq!(claimed.job.state, DeliveryJobState::Exporting);
        let uploading = queue.transition(first.job.id, DeliveryJobState::Uploading, 40)?;
        assert_eq!(uploading.job.attempts, 1);
        assert_eq!(queue.list(10)?.len(), 2);
        assert_eq!(queue.quick_check()?, "ok");
        Ok(())
    }

    #[test]
    fn retry_wait_resumes_exact_failed_stage() -> Result<(), DeliveryQueueError> {
        let mut queue = DeliveryQueue::open_in_memory()?;
        let record = queue.enqueue(job(10))?;
        queue.claim_next(20)?;
        queue.transition(record.job.id, DeliveryJobState::Uploading, 30)?;
        let waiting = queue.schedule_retry(
            record.job.id,
            DeliveryJobState::Uploading,
            100,
            "network unavailable",
            40,
        )?;
        assert_eq!(waiting.job.state, DeliveryJobState::RetryWait);
        assert_eq!(waiting.retry_count, 1);
        assert!(queue.claim_next(99)?.is_none());
        let resumed = queue
            .claim_next(100)?
            .ok_or(DeliveryQueueError::JobNotFound(record.job.id))?;
        assert_eq!(resumed.job.state, DeliveryJobState::Uploading);
        assert_eq!(resumed.job.attempts, 2);
        Ok(())
    }

    #[test]
    fn retry_cannot_skip_the_failed_stage() -> Result<(), DeliveryQueueError> {
        let mut queue = DeliveryQueue::open_in_memory()?;
        let record = queue.enqueue(job(10))?;
        queue.claim_next(20)?;
        assert!(matches!(
            queue.schedule_retry(
                record.job.id,
                DeliveryJobState::Uploading,
                100,
                "export failed",
                30,
            ),
            Err(DeliveryQueueError::ResumeStageMismatch {
                current: DeliveryJobState::Exporting,
                requested: DeliveryJobState::Uploading,
            })
        ));
        Ok(())
    }

    #[test]
    fn interrupted_stages_are_recovered_without_skipping_work() -> Result<(), DeliveryQueueError> {
        let mut queue = DeliveryQueue::open_in_memory()?;
        let record = queue.enqueue(job(10))?;
        queue.claim_next(20)?;
        queue.transition(record.job.id, DeliveryJobState::Uploading, 30)?;
        assert_eq!(queue.recover_interrupted(40)?, 1);
        let recovered = queue
            .get(record.job.id)?
            .ok_or(DeliveryQueueError::JobNotFound(record.job.id))?;
        assert_eq!(recovered.job.state, DeliveryJobState::RetryWait);
        assert_eq!(recovered.resume_state, Some(DeliveryJobState::Uploading));
        assert_eq!(
            queue.claim_next(40)?.map(|item| item.job.state),
            Some(DeliveryJobState::Uploading)
        );
        Ok(())
    }

    #[test]
    fn paused_active_job_reenters_claim_queue_at_exact_stage() -> Result<(), DeliveryQueueError> {
        let mut queue = DeliveryQueue::open_in_memory()?;
        let record = queue.enqueue(job(10))?;
        queue.claim_next(20)?;
        queue.transition(record.job.id, DeliveryJobState::Uploading, 30)?;

        let paused = queue.pause(record.job.id, 40)?;
        assert_eq!(paused.job.state, DeliveryJobState::Paused);
        assert_eq!(paused.resume_state, Some(DeliveryJobState::Uploading));
        assert!(queue.claim_next(40)?.is_none());

        let resumed = queue.resume(record.job.id, 50)?;
        assert_eq!(resumed.job.state, DeliveryJobState::RetryWait);
        assert_eq!(resumed.resume_state, Some(DeliveryJobState::Uploading));
        let claimed = queue
            .claim_next(50)?
            .ok_or(DeliveryQueueError::JobNotFound(record.job.id))?;
        assert_eq!(claimed.job.state, DeliveryJobState::Uploading);
        assert_eq!(claimed.job.attempts, 2);
        Ok(())
    }

    #[test]
    fn paused_retry_preserves_failed_stage_and_cancel_is_idempotent() -> Result<(), DeliveryQueueError> {
        let mut queue = DeliveryQueue::open_in_memory()?;
        let record = queue.enqueue(job(10))?;
        queue.claim_next(20)?;
        let waiting = queue.schedule_retry(
            record.job.id,
            DeliveryJobState::Exporting,
            1_000,
            "temporary export failure",
            30,
        )?;
        assert_eq!(waiting.resume_state, Some(DeliveryJobState::Exporting));

        let paused = queue.pause(record.job.id, 40)?;
        assert_eq!(paused.resume_state, Some(DeliveryJobState::Exporting));
        let resumed = queue.resume(record.job.id, 50)?;
        assert_eq!(resumed.job.state, DeliveryJobState::RetryWait);
        assert_eq!(resumed.next_attempt_at_ms, Some(50));
        assert_eq!(
            queue.claim_next(50)?.map(|item| item.job.state),
            Some(DeliveryJobState::Exporting)
        );
        let cancelled = queue.cancel(record.job.id, 60)?;
        assert_eq!(cancelled.job.state, DeliveryJobState::Cancelled);
        assert_eq!(
            queue.cancel(record.job.id, 70)?.job.state,
            DeliveryJobState::Cancelled
        );
        Ok(())
    }

    #[test]
    fn remote_identity_is_scoped_to_job_and_artifact() -> Result<(), DeliveryQueueError> {
        let queue = DeliveryQueue::open_in_memory()?;
        let first = queue.enqueue(job(10))?;
        let second = queue.enqueue(job(20))?;
        let first_artifact = first
            .job
            .artifact_set
            .preview_sdr
            .as_ref()
            .ok_or(DeliveryQueueError::JobNotFound(first.job.id))?;
        let second_artifact = second
            .job
            .artifact_set
            .preview_sdr
            .as_ref()
            .ok_or(DeliveryQueueError::JobNotFound(second.job.id))?;
        for (job_id, artifact_id) in [
            (first.job.id, first_artifact.id),
            (second.job.id, second_artifact.id),
        ] {
            queue.record_remote_object(&super::StoredRemoteObject {
                job_id,
                artifact_id,
                object: atlas_delivery_core::RemoteObject {
                    provider_id: "local-folder".to_owned(),
                    remote_id: "same-provider-object".to_owned(),
                    remote_path: "Screenshots/capture.png".to_owned(),
                    size_bytes: 1_024,
                },
                created_at_ms: 30,
            })?;
        }
        assert_eq!(queue.remote_objects_for_job(first.job.id)?.len(), 1);
        assert_eq!(queue.remote_objects_for_job(second.job.id)?.len(), 1);
        Ok(())
    }

    #[test]
    fn schema_one_jobs_receive_a_default_destination() -> Result<(), DeliveryQueueError> {
        let temporary = tempfile::tempdir().map_err(|source| DeliveryQueueError::CreateDirectory {
            path: std::path::PathBuf::from("delivery-migration-test"),
            source,
        })?;
        let path = temporary.path().join("delivery.sqlite3");
        let connection = rusqlite::Connection::open(&path)?;
        connection.execute_batch(
            "CREATE TABLE delivery_schema(version INTEGER NOT NULL);
             INSERT INTO delivery_schema(version) VALUES (1);
             CREATE TABLE delivery_jobs (
               id TEXT PRIMARY KEY,
               provider_id TEXT NOT NULL,
               artifact_set_json TEXT NOT NULL,
               state TEXT NOT NULL,
               resume_state TEXT,
               attempts INTEGER NOT NULL,
               created_at_ms INTEGER NOT NULL,
               updated_at_ms INTEGER NOT NULL,
               next_attempt_at_ms INTEGER,
               last_error TEXT
             );",
        )?;
        let legacy = job(10);
        connection.execute(
            "INSERT INTO delivery_jobs (
               id, provider_id, artifact_set_json, state, resume_state, attempts,
               created_at_ms, updated_at_ms, next_attempt_at_ms, last_error
             ) VALUES (?1, ?2, ?3, 'queued', NULL, 0, 10, 10, NULL, NULL)",
            rusqlite::params![
                legacy.id.to_string(),
                legacy.provider_id,
                serde_json::to_string(&legacy.artifact_set)?,
            ],
        )?;
        drop(connection);

        let queue = DeliveryQueue::open(&path)?;
        let migrated = queue
            .get(legacy.id)?
            .ok_or(DeliveryQueueError::JobNotFound(legacy.id))?;
        assert_eq!(migrated.job.destination, DeliveryDestination::default());
        assert_eq!(queue.quick_check()?, "ok");
        Ok(())
    }

    #[test]
    fn schema_two_migrates_retry_count_and_remote_identity() -> Result<(), DeliveryQueueError> {
        let temporary = tempfile::tempdir().map_err(|source| DeliveryQueueError::CreateDirectory {
            path: std::path::PathBuf::from("delivery-schema-two-test"),
            source,
        })?;
        let path = temporary.path().join("delivery.sqlite3");
        let connection = rusqlite::Connection::open(&path)?;
        connection.execute_batch(
            "CREATE TABLE delivery_schema(version INTEGER NOT NULL);
             INSERT INTO delivery_schema(version) VALUES (2);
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
               job_id TEXT NOT NULL REFERENCES delivery_jobs(id) ON DELETE CASCADE,
               artifact_id TEXT NOT NULL,
               remote_path TEXT NOT NULL,
               size_bytes INTEGER NOT NULL,
               created_at_ms INTEGER NOT NULL,
               PRIMARY KEY(provider_id, remote_id)
             );",
        )?;
        let legacy = job(10);
        let artifact_id = legacy
            .artifact_set
            .preview_sdr
            .as_ref()
            .ok_or(DeliveryQueueError::JobNotFound(legacy.id))?
            .id;
        connection.execute(
            "INSERT INTO delivery_jobs (
               id, provider_id, artifact_set_json, destination_json, state, resume_state,
               attempts, created_at_ms, updated_at_ms, next_attempt_at_ms, last_error
             ) VALUES (?1, ?2, ?3, ?4, 'queued', NULL, 0, 10, 10, NULL, NULL)",
            rusqlite::params![
                legacy.id.to_string(),
                legacy.provider_id,
                serde_json::to_string(&legacy.artifact_set)?,
                serde_json::to_string(&legacy.destination)?,
            ],
        )?;
        connection.execute(
            "INSERT INTO remote_objects VALUES (
               'local-folder', 'remote-1', ?1, ?2, 'Screenshots/capture.png', 1024, 11
             )",
            rusqlite::params![legacy.id.to_string(), artifact_id.to_string()],
        )?;
        drop(connection);

        let queue = DeliveryQueue::open(&path)?;
        let migrated = queue
            .get(legacy.id)?
            .ok_or(DeliveryQueueError::JobNotFound(legacy.id))?;
        assert_eq!(migrated.retry_count, 0);
        assert!(
            queue
                .remote_object_for_artifact(legacy.id, artifact_id)?
                .is_some()
        );
        assert_eq!(
            queue
                .connection
                .query_row("SELECT version FROM delivery_schema", [], |row| row
                    .get::<_, i64>(0),)?,
            4
        );
        assert_eq!(queue.quick_check()?, "ok");
        Ok(())
    }
}
