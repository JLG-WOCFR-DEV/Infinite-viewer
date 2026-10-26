//! File-type detection candidates, generations and published results.

use std::fmt;
use std::path::Path;

use atlas_file_type_core::{
    ConfidenceScore, DetectedFileType, DetectionDecision, DetectorDescriptor, ExtensionAssessment,
    FileTypeCandidate, FileTypeSourceFingerprint,
};
use atlas_native_file_id::NativeFileIdKey;
use atlas_native_path_key::{NativePathKey, NativePathKind};
use rusqlite::{OptionalExtension, Transaction, params};
use uuid::Uuid;

use crate::{
    CatalogError, CatalogStore, storage::sqlite_integer, storage::sqlite_usize, storage::strict_u64,
};

const MAX_FILE_TYPE_CANDIDATE_PAGE_SIZE: usize = 128;
const MAX_FILE_TYPE_PENDING_GENERATION_PAGE_SIZE: usize = 128;

const FILE_TYPE_CANDIDATES_FROM_START_SQL: &str =
    "SELECT locations.location_id, locations.relative_path_key, locations.file_id_key,
            locations.byte_size, locations.modified_at_seconds,
            locations.modified_at_nanoseconds,
            cache.root_id, cache.relative_path_key, cache.claimed_extension,
            cache.file_id_key, cache.byte_size, cache.modified_at_seconds,
            cache.modified_at_nanoseconds, cache.detector_id, cache.adapter_version,
            cache.model_version, cache.detector_mode, cache.label, cache.mime_type,
            cache.type_group, cache.score, cache.decision, cache.extension_assessment,
            cache.created_at_ms, cache.updated_at_ms
     FROM asset_locations AS locations
     LEFT JOIN file_type_detections AS cache ON cache.location_id = locations.location_id
     WHERE locations.root_id = ?1
       AND locations.path_key_verified = 1
       AND locations.relative_path_key IS NOT NULL
       AND locations.file_id_key IS NOT NULL
       AND locations.modified_at_seconds IS NOT NULL
       AND locations.modified_at_nanoseconds IS NOT NULL
     ORDER BY locations.location_id
     LIMIT ?2";

pub const FILE_TYPE_CANDIDATES_AFTER_SQL: &str =
    "SELECT locations.location_id, locations.relative_path_key, locations.file_id_key,
            locations.byte_size, locations.modified_at_seconds,
            locations.modified_at_nanoseconds,
            cache.root_id, cache.relative_path_key, cache.claimed_extension,
            cache.file_id_key, cache.byte_size, cache.modified_at_seconds,
            cache.modified_at_nanoseconds, cache.detector_id, cache.adapter_version,
            cache.model_version, cache.detector_mode, cache.label, cache.mime_type,
            cache.type_group, cache.score, cache.decision, cache.extension_assessment,
            cache.created_at_ms, cache.updated_at_ms
     FROM asset_locations AS locations
     LEFT JOIN file_type_detections AS cache ON cache.location_id = locations.location_id
     WHERE locations.root_id = ?1
       AND locations.location_id > ?2
       AND locations.path_key_verified = 1
       AND locations.relative_path_key IS NOT NULL
       AND locations.file_id_key IS NOT NULL
       AND locations.modified_at_seconds IS NOT NULL
       AND locations.modified_at_nanoseconds IS NOT NULL
     ORDER BY locations.location_id
     LIMIT ?3";

const FILE_TYPE_PENDING_GENERATIONS_FROM_START_SQL: &str =
    "SELECT state.root_id, state.last_completed_scan_id
     FROM root_scan_state AS state
     JOIN roots ON roots.id = state.root_id
     WHERE state.last_completed_scan_id IS NOT NULL
       AND roots.path_key_verified = 1
       AND EXISTS (
         SELECT 1
         FROM asset_locations AS locations
         WHERE locations.root_id = state.root_id
           AND locations.path_key_verified = 1
           AND locations.relative_path_key IS NOT NULL
           AND locations.file_id_key IS NOT NULL
           AND locations.modified_at_seconds IS NOT NULL
           AND locations.modified_at_nanoseconds IS NOT NULL
           AND NOT EXISTS (
             SELECT 1
             FROM file_type_detections AS cache
             WHERE cache.location_id = locations.location_id
               AND cache.root_id = locations.root_id
               AND cache.relative_path_key = locations.relative_path_key
               AND cache.claimed_extension IS atlas_claimed_extension(locations.relative_path_key)
               AND cache.file_id_key = locations.file_id_key
               AND cache.byte_size = locations.byte_size
               AND cache.modified_at_seconds = locations.modified_at_seconds
               AND cache.modified_at_nanoseconds = locations.modified_at_nanoseconds
               AND cache.detector_id = ?1
               AND cache.adapter_version = ?2
               AND cache.model_version = ?3
               AND cache.detector_mode = ?4
           )
       )
     ORDER BY state.root_id
     LIMIT ?5";

pub const FILE_TYPE_PENDING_GENERATIONS_AFTER_SQL: &str = "SELECT state.root_id, state.last_completed_scan_id
     FROM root_scan_state AS state
     JOIN roots ON roots.id = state.root_id
     WHERE state.root_id > ?1
       AND state.last_completed_scan_id IS NOT NULL
       AND roots.path_key_verified = 1
       AND EXISTS (
         SELECT 1
         FROM asset_locations AS locations
         WHERE locations.root_id = state.root_id
           AND locations.path_key_verified = 1
           AND locations.relative_path_key IS NOT NULL
           AND locations.file_id_key IS NOT NULL
           AND locations.modified_at_seconds IS NOT NULL
           AND locations.modified_at_nanoseconds IS NOT NULL
           AND NOT EXISTS (
             SELECT 1
             FROM file_type_detections AS cache
             WHERE cache.location_id = locations.location_id
               AND cache.root_id = locations.root_id
               AND cache.relative_path_key = locations.relative_path_key
               AND cache.claimed_extension IS atlas_claimed_extension(locations.relative_path_key)
               AND cache.file_id_key = locations.file_id_key
               AND cache.byte_size = locations.byte_size
               AND cache.modified_at_seconds = locations.modified_at_seconds
               AND cache.modified_at_nanoseconds = locations.modified_at_nanoseconds
               AND cache.detector_id = ?2
               AND cache.adapter_version = ?3
               AND cache.model_version = ?4
               AND cache.detector_mode = ?5
           )
       )
     ORDER BY state.root_id
     LIMIT ?6";

/// One exact, path-private location eligible for deferred file-type detection.
#[derive(Clone, Eq, PartialEq)]
pub struct FileTypeDetectionCandidate {
    root_id: Uuid,
    location_id: Uuid,
    absolute_path: NativePathKey,
    relative_path_key: NativePathKey,
    fingerprint: FileTypeSourceFingerprint,
    claimed_extension: Option<String>,
}

impl fmt::Debug for FileTypeDetectionCandidate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FileTypeDetectionCandidate")
            .field("root_id", &self.root_id)
            .field("location_id", &self.location_id)
            .field("absolute_path", &"[redacted]")
            .field("relative_path_key", &"[redacted]")
            .field("fingerprint", &"[redacted]")
            .field("claimed_extension", &self.claimed_extension)
            .finish()
    }
}

impl FileTypeDetectionCandidate {
    #[must_use]
    /// Returns the owning catalogue root.
    pub const fn root_id(&self) -> Uuid {
        self.root_id
    }

    #[must_use]
    /// Returns the stable catalogue location identifier.
    pub const fn location_id(&self) -> Uuid {
        self.location_id
    }

    #[must_use]
    /// Returns the Rust-only absolute native path capability.
    pub const fn absolute_path(&self) -> &NativePathKey {
        &self.absolute_path
    }

    #[must_use]
    /// Returns the exact relative path fence.
    pub const fn relative_path_key(&self) -> &NativePathKey {
        &self.relative_path_key
    }

    #[must_use]
    /// Returns the exact file identity, size, and timestamp fence.
    pub const fn fingerprint(&self) -> &FileTypeSourceFingerprint {
        &self.fingerprint
    }

    #[must_use]
    /// Returns the conservative ASCII extension claim, without a leading dot.
    pub fn claimed_extension(&self) -> Option<&str> {
        self.claimed_extension.as_deref()
    }
}

/// One keyset page of cache misses eligible for deferred detection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileTypeDetectionCandidatePage {
    /// At most 128 path-private candidates.
    pub candidates: Vec<FileTypeDetectionCandidate>,
    /// Resume key after the last returned miss when another miss exists.
    pub next_after_location_id: Option<Uuid>,
}

/// One path-free authoritative scan generation that still has cache misses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileTypePendingGeneration {
    /// Owning catalogue root.
    pub root_id: Uuid,
    /// Current safe `last_completed_scan_id` for the root.
    pub generation: Uuid,
}

/// One stable keyset page of authoritative generations requiring deferred work.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileTypePendingGenerationPage {
    /// At most 128 generations ordered by root identifier.
    pub generations: Vec<FileTypePendingGeneration>,
    /// Resume key after the last returned root when another generation exists.
    pub next_after_root_id: Option<Uuid>,
}

/// Path-free cached advisory detection that still matches current catalogue evidence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredFileTypeDetection {
    /// Owning catalogue root.
    pub root_id: Uuid,
    /// Stable catalogue location identifier.
    pub location_id: Uuid,
    /// Exact detector identity.
    pub descriptor: DetectorDescriptor,
    /// Bounded detector label.
    pub label: String,
    /// Bounded MIME type.
    pub mime_type: String,
    /// Bounded broad type group.
    pub group: String,
    /// Informative confidence in millionths.
    pub score: ConfidenceScore,
    /// Explicit adapter trust decision.
    pub decision: DetectionDecision,
    /// Advisory extension comparison.
    pub extension_assessment: ExtensionAssessment,
    /// Cache creation timestamp from `SQLite`.
    pub created_at_ms: i64,
    /// Last replacement timestamp from `SQLite`.
    pub updated_at_ms: i64,
}

/// Result of a source-fenced cache publication attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileTypeDetectionPublishStatus {
    /// The successful advisory result was inserted or replaced.
    Stored,
    /// Root generation, ownership, path, extension, fingerprint, or descriptor changed.
    Stale,
}

impl CatalogStore {
    /// Lists authoritative root generations that still have misses for one detector descriptor.
    ///
    /// Results are path-free and ordered by `root_id`. Pagination uses two explicit range-seek
    /// statements and a read transaction snapshot; callers must start a new sweep from `None` to
    /// discover a newer generation committed for a root already passed by the current cursor.
    ///
    /// # Errors
    ///
    /// Returns a query error outside `1..=128`, a fail-closed decode error for malformed root or
    /// generation identifiers, or a catalogue error when the snapshot cannot be read.
    pub fn list_file_type_pending_generations(
        &self,
        descriptor: &DetectorDescriptor,
        after_root_id: Option<Uuid>,
        limit: usize,
    ) -> Result<FileTypePendingGenerationPage, CatalogError> {
        if limit == 0 || limit > MAX_FILE_TYPE_PENDING_GENERATION_PAGE_SIZE {
            return Err(CatalogError::InvalidFileTypePendingGenerationQuery);
        }
        let transaction = self.connection.unchecked_transaction()?;
        let query_limit = sqlite_usize(limit.saturating_add(1), "file type pending generation page")?;
        let mut statement = transaction.prepare_cached(if after_root_id.is_some() {
            FILE_TYPE_PENDING_GENERATIONS_AFTER_SQL
        } else {
            FILE_TYPE_PENDING_GENERATIONS_FROM_START_SQL
        })?;
        let mut rows = if let Some(after_root_id) = after_root_id {
            statement.query(params![
                after_root_id,
                descriptor.detector_id(),
                descriptor.adapter_version(),
                descriptor.model_version(),
                descriptor.mode(),
                query_limit,
            ])?
        } else {
            statement.query(params![
                descriptor.detector_id(),
                descriptor.adapter_version(),
                descriptor.model_version(),
                descriptor.mode(),
                query_limit,
            ])?
        };
        let mut generations = Vec::with_capacity(limit.saturating_add(1));
        while let Some(row) = rows.next()? {
            let root_id = row.get::<_, Uuid>(0)?;
            let generation = row.get::<_, Uuid>(1)?;
            if root_id.is_nil() || generation.is_nil() {
                return Err(CatalogError::MalformedFileTypeDetection);
            }
            generations.push(FileTypePendingGeneration { root_id, generation });
        }
        drop(rows);
        drop(statement);
        let next_after_root_id = if generations.len() > limit {
            generations.truncate(limit);
            generations.last().map(|entry| entry.root_id)
        } else {
            None
        };
        transaction.commit()?;
        Ok(FileTypePendingGenerationPage {
            generations,
            next_after_root_id,
        })
    }

    /// Lists source-fenced cache misses for one authoritative completed scan generation.
    ///
    /// The query uses `(location_id > after)` keyset pagination and never exposes native paths in
    /// serialization or debug output. A read transaction captures the root key once for the page.
    /// Existing cache rows remain valid across later scans when every path and fingerprint fence
    /// still matches; the generation only authorizes this scheduling snapshot.
    ///
    /// # Errors
    ///
    /// Returns an explicit stale-generation error when `generation` is not the root's latest safe
    /// staged completion, a query error outside `1..=128`, or a fail-closed native/cache decode
    /// error for malformed durable evidence.
    pub fn list_file_type_candidates(
        &self,
        root_id: Uuid,
        descriptor: &DetectorDescriptor,
        generation: Uuid,
        after_location_id: Option<Uuid>,
        limit: usize,
    ) -> Result<FileTypeDetectionCandidatePage, CatalogError> {
        if limit == 0 || limit > MAX_FILE_TYPE_CANDIDATE_PAGE_SIZE {
            return Err(CatalogError::InvalidFileTypeCandidateQuery);
        }
        let transaction = self.connection.unchecked_transaction()?;
        let root_key = load_file_type_generation_root(&transaction, root_id, generation)?;
        let root_path = root_key.to_path_buf()?;
        let chunk_limit = sqlite_usize(MAX_FILE_TYPE_CANDIDATE_PAGE_SIZE + 1, "file type candidate chunk")?;
        let mut cursor = after_location_id;
        let mut candidates = Vec::with_capacity(limit.saturating_add(1));
        let mut exhausted = false;
        while candidates.len() <= limit && !exhausted {
            let mut statement = transaction.prepare_cached(if cursor.is_some() {
                FILE_TYPE_CANDIDATES_AFTER_SQL
            } else {
                FILE_TYPE_CANDIDATES_FROM_START_SQL
            })?;
            let mut rows = if let Some(after_location_id) = cursor {
                statement.query(params![root_id, after_location_id, chunk_limit])?
            } else {
                statement.query(params![root_id, chunk_limit])?
            };
            let mut scanned = 0_usize;
            let mut last_scanned = None;
            while let Some(row) = rows.next()? {
                scanned = scanned.saturating_add(1);
                let candidate = decode_file_type_candidate_row(row, root_id, &root_path)?;
                last_scanned = Some(candidate.location_id());
                if decode_file_type_cache_row(row, 6, &candidate, descriptor)?.is_none() {
                    candidates.push(candidate);
                    if candidates.len() > limit {
                        break;
                    }
                }
            }
            if candidates.len() > limit {
                break;
            }
            exhausted = scanned < MAX_FILE_TYPE_CANDIDATE_PAGE_SIZE + 1;
            if let Some(last_scanned) = last_scanned {
                cursor = Some(last_scanned);
            } else {
                exhausted = true;
            }
        }
        let next_after_location_id = if candidates.len() > limit {
            candidates.truncate(limit);
            candidates.last().map(FileTypeDetectionCandidate::location_id)
        } else {
            None
        };
        transaction.commit()?;
        Ok(FileTypeDetectionCandidatePage {
            candidates,
            next_after_location_id,
        })
    }

    /// Reports whether a scan generation remains the root's latest safe completion.
    ///
    /// # Errors
    ///
    /// Returns a redacted catalogue error if the generation fence cannot be read.
    pub fn file_type_generation_is_current(
        &self,
        root_id: Uuid,
        generation: Uuid,
    ) -> Result<bool, CatalogError> {
        self.connection
            .query_row(
                "SELECT EXISTS(
                   SELECT 1 FROM root_scan_state
                   WHERE root_id = ?1 AND last_completed_scan_id = ?2
                 )",
                params![root_id, generation],
                |row| row.get::<_, bool>(0),
            )
            .map_err(CatalogError::from)
    }

    /// Publishes one successful advisory result if the scan and every source fence remain current.
    ///
    /// No failure outcome is accepted by this API. The scan UUID authorizes publication but is not
    /// stored as cache validity: later scans may reuse the row when exact evidence is unchanged.
    ///
    /// # Errors
    ///
    /// Returns a catalogue error for malformed caller output, native evidence, integer overflow,
    /// or a failed transaction. Ordinary concurrent changes return `Stale` without writing.
    #[allow(
        clippy::too_many_arguments,
        reason = "every provenance fence is explicit at the cache publication boundary"
    )]
    pub fn publish_file_type_detection(
        &mut self,
        root_id: Uuid,
        generation: Uuid,
        expected_relative_path_key: &NativePathKey,
        expected_claimed_extension: Option<&str>,
        expected_fingerprint: &FileTypeSourceFingerprint,
        expected_descriptor: &DetectorDescriptor,
        result: &DetectedFileType,
    ) -> Result<FileTypeDetectionPublishStatus, CatalogError> {
        validate_file_type_result(result)?;
        let location_id = result.source_id();
        if result.descriptor != *expected_descriptor
            || result.source_fingerprint() != expected_fingerprint
            || expected_relative_path_key.kind() != NativePathKind::Relative
            || claimed_extension_for_relative_path(expected_relative_path_key)?
                != expected_claimed_extension.map(ToOwned::to_owned)
            || (expected_claimed_extension.is_none()
                && result.extension_assessment != ExtensionAssessment::Inconclusive)
        {
            return Ok(FileTypeDetectionPublishStatus::Stale);
        }
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current = load_publishable_file_type_location(&transaction, root_id, generation, location_id)?;
        let Some((current_path, current_fingerprint)) = current else {
            transaction.commit()?;
            return Ok(FileTypeDetectionPublishStatus::Stale);
        };
        let current_claimed_extension = claimed_extension_for_relative_path(&current_path)?;
        if current_path != *expected_relative_path_key
            || current_claimed_extension.as_deref() != expected_claimed_extension
            || current_fingerprint != *expected_fingerprint
        {
            transaction.commit()?;
            return Ok(FileTypeDetectionPublishStatus::Stale);
        }
        let now_ms =
            transaction.query_row("SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER)", [], |row| {
                row.get::<_, i64>(0)
            })?;
        transaction.execute(
            "INSERT INTO file_type_detections (
               location_id, root_id, relative_path_key, claimed_extension, file_id_key,
               byte_size, modified_at_seconds, modified_at_nanoseconds,
               detector_id, adapter_version, model_version, detector_mode,
               label, mime_type, type_group, score, decision, extension_assessment,
               created_at_ms, updated_at_ms
             ) VALUES (
               ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
               ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?19
             )
             ON CONFLICT(location_id) DO UPDATE SET
               root_id = excluded.root_id,
               relative_path_key = excluded.relative_path_key,
               claimed_extension = excluded.claimed_extension,
               file_id_key = excluded.file_id_key,
               byte_size = excluded.byte_size,
               modified_at_seconds = excluded.modified_at_seconds,
               modified_at_nanoseconds = excluded.modified_at_nanoseconds,
               detector_id = excluded.detector_id,
               adapter_version = excluded.adapter_version,
               model_version = excluded.model_version,
               detector_mode = excluded.detector_mode,
               label = excluded.label,
               mime_type = excluded.mime_type,
               type_group = excluded.type_group,
               score = excluded.score,
               decision = excluded.decision,
               extension_assessment = excluded.extension_assessment,
               updated_at_ms = excluded.updated_at_ms",
            params![
                location_id,
                root_id,
                current_path.as_blob(),
                current_claimed_extension,
                current_fingerprint.file_id().as_blob(),
                sqlite_integer(current_fingerprint.byte_size(), "file type source byte size")?,
                current_fingerprint.modified_seconds(),
                i64::from(current_fingerprint.modified_nanoseconds()),
                expected_descriptor.detector_id(),
                expected_descriptor.adapter_version(),
                expected_descriptor.model_version(),
                expected_descriptor.mode(),
                result.label.as_str(),
                result.mime_type.as_str(),
                result.group.as_str(),
                i64::from(result.score.parts()),
                detection_decision_storage_code(result.decision),
                extension_assessment_storage_code(result.extension_assessment),
                now_ms,
            ],
        )?;
        transaction.commit()?;
        Ok(FileTypeDetectionPublishStatus::Stored)
    }

    /// Loads a cached advisory result only when every current path, extension, source, and model
    /// fence still matches. Scan generation is intentionally not a cache-validity condition.
    ///
    /// # Errors
    ///
    /// Returns a fail-closed native/cache decode error for malformed durable evidence.
    pub fn get_current_file_type_detection(
        &self,
        root_id: Uuid,
        location_id: Uuid,
        descriptor: &DetectorDescriptor,
    ) -> Result<Option<StoredFileTypeDetection>, CatalogError> {
        let root_path = self
            .connection
            .query_row(
                "SELECT path_key FROM roots WHERE id = ?1 AND path_key_verified = 1",
                [root_id],
                |row| row.get::<_, Vec<u8>>(0),
            )
            .optional()?
            .map(NativePathKey::from_blob)
            .transpose()?
            .filter(|key| key.kind() == NativePathKind::Absolute)
            .ok_or(CatalogError::AssetLocationNotFound)?
            .to_path_buf()?;
        let mut statement = self.connection.prepare_cached(
            "SELECT locations.location_id, locations.relative_path_key, locations.file_id_key,
                    locations.byte_size, locations.modified_at_seconds,
                    locations.modified_at_nanoseconds,
                    cache.root_id, cache.relative_path_key, cache.claimed_extension,
                    cache.file_id_key, cache.byte_size, cache.modified_at_seconds,
                    cache.modified_at_nanoseconds, cache.detector_id, cache.adapter_version,
                    cache.model_version, cache.detector_mode, cache.label, cache.mime_type,
                    cache.type_group, cache.score, cache.decision, cache.extension_assessment,
                    cache.created_at_ms, cache.updated_at_ms
             FROM asset_locations AS locations
             LEFT JOIN file_type_detections AS cache ON cache.location_id = locations.location_id
             WHERE locations.root_id = ?1 AND locations.location_id = ?2
               AND locations.path_key_verified = 1
               AND locations.relative_path_key IS NOT NULL
               AND locations.file_id_key IS NOT NULL
               AND locations.modified_at_seconds IS NOT NULL
               AND locations.modified_at_nanoseconds IS NOT NULL",
        )?;
        let mut rows = statement.query(params![root_id, location_id])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let candidate = decode_file_type_candidate_row(row, root_id, &root_path)?;
        decode_file_type_cache_row(row, 6, &candidate, descriptor)
    }
}

fn load_file_type_generation_root(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    generation: Uuid,
) -> Result<NativePathKey, CatalogError> {
    let root_key = transaction
        .query_row(
            "SELECT roots.path_key
             FROM roots
             JOIN root_scan_state AS state ON state.root_id = roots.id
             WHERE roots.id = ?1
               AND roots.path_key_verified = 1
               AND state.last_completed_scan_id = ?2",
            params![root_id, generation],
            |row| row.get::<_, Vec<u8>>(0),
        )
        .optional()?
        .ok_or(CatalogError::FileTypeScanGenerationStale { root_id, generation })?;
    let root_key = NativePathKey::from_blob(root_key)?;
    if root_key.kind() != NativePathKind::Absolute {
        return Err(CatalogError::MalformedFileTypeDetection);
    }
    Ok(root_key)
}

fn decode_file_type_candidate_row(
    row: &rusqlite::Row<'_>,
    root_id: Uuid,
    root_path: &Path,
) -> Result<FileTypeDetectionCandidate, CatalogError> {
    let location_id = row.get::<_, Uuid>(0)?;
    let relative_path_key = NativePathKey::from_blob(row.get::<_, Vec<u8>>(1)?)?;
    if relative_path_key.kind() != NativePathKind::Relative {
        return Err(CatalogError::MalformedFileTypeDetection);
    }
    let file_id = NativeFileIdKey::try_from_blob(&row.get::<_, Vec<u8>>(2)?)?;
    let byte_size = strict_u64(row.get::<_, i64>(3)?)?;
    let modified_seconds = row.get::<_, i64>(4)?;
    let modified_nanoseconds =
        u32::try_from(row.get::<_, i64>(5)?).map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    let fingerprint =
        FileTypeSourceFingerprint::new(file_id, byte_size, modified_seconds, modified_nanoseconds)
            .map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    let claimed_extension = claimed_extension_for_relative_path(&relative_path_key)?;
    let relative_path = relative_path_key.to_path_buf()?;
    let absolute_path = NativePathKey::from_absolute_path(&root_path.join(relative_path))?;
    Ok(FileTypeDetectionCandidate {
        root_id,
        location_id,
        absolute_path,
        relative_path_key,
        fingerprint,
        claimed_extension,
    })
}

fn decode_file_type_cache_row(
    row: &rusqlite::Row<'_>,
    start: usize,
    candidate: &FileTypeDetectionCandidate,
    expected_descriptor: &DetectorDescriptor,
) -> Result<Option<StoredFileTypeDetection>, CatalogError> {
    let Some(root_id) = row.get::<_, Option<Uuid>>(start)? else {
        return Ok(None);
    };
    let relative_path_key = NativePathKey::from_blob(row.get::<_, Vec<u8>>(start + 1)?)?;
    let claimed_extension = row.get::<_, Option<String>>(start + 2)?;
    let file_id = NativeFileIdKey::try_from_blob(&row.get::<_, Vec<u8>>(start + 3)?)?;
    let fingerprint = FileTypeSourceFingerprint::new(
        file_id,
        strict_u64(row.get::<_, i64>(start + 4)?)?,
        row.get(start + 5)?,
        u32::try_from(row.get::<_, i64>(start + 6)?).map_err(|_| CatalogError::MalformedFileTypeDetection)?,
    )
    .map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    let descriptor = DetectorDescriptor::new(
        row.get::<_, String>(start + 7)?,
        row.get::<_, String>(start + 8)?,
        row.get::<_, String>(start + 9)?,
        row.get::<_, String>(start + 10)?,
    )
    .map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    let label = row.get::<_, String>(start + 11)?;
    let mime_type = row.get::<_, String>(start + 12)?;
    let group = row.get::<_, String>(start + 13)?;
    let score_parts = u32::try_from(row.get::<_, i64>(start + 14)?)
        .map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    let score =
        ConfidenceScore::from_parts(score_parts).map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    let decision = detection_decision_from_storage_code(&row.get::<_, String>(start + 15)?)?;
    let extension_assessment = extension_assessment_from_storage_code(&row.get::<_, String>(start + 16)?)?;
    FileTypeCandidate::new(
        label.clone(),
        mime_type.clone(),
        group.clone(),
        score,
        decision,
        std::iter::empty::<String>(),
    )
    .map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    if (decision == DetectionDecision::GenericFallback || claimed_extension.is_none())
        && extension_assessment != ExtensionAssessment::Inconclusive
    {
        return Err(CatalogError::MalformedFileTypeDetection);
    }
    let created_at_ms = row.get::<_, i64>(start + 17)?;
    let updated_at_ms = row.get::<_, i64>(start + 18)?;
    if updated_at_ms < created_at_ms {
        return Err(CatalogError::MalformedFileTypeDetection);
    }
    let current = root_id == candidate.root_id
        && relative_path_key == candidate.relative_path_key
        && claimed_extension.as_deref() == candidate.claimed_extension()
        && fingerprint == candidate.fingerprint
        && descriptor == *expected_descriptor;
    if !current {
        return Ok(None);
    }
    Ok(Some(StoredFileTypeDetection {
        root_id,
        location_id: candidate.location_id,
        descriptor,
        label,
        mime_type,
        group,
        score,
        decision,
        extension_assessment,
        created_at_ms,
        updated_at_ms,
    }))
}

fn load_publishable_file_type_location(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    generation: Uuid,
    location_id: Uuid,
) -> Result<Option<(NativePathKey, FileTypeSourceFingerprint)>, CatalogError> {
    let row = transaction
        .query_row(
            "SELECT locations.relative_path_key, locations.file_id_key, locations.byte_size,
                    locations.modified_at_seconds, locations.modified_at_nanoseconds
             FROM asset_locations AS locations
             JOIN root_scan_state AS state ON state.root_id = locations.root_id
             WHERE locations.root_id = ?1
               AND locations.location_id = ?2
               AND locations.path_key_verified = 1
               AND locations.relative_path_key IS NOT NULL
               AND locations.file_id_key IS NOT NULL
               AND locations.modified_at_seconds IS NOT NULL
               AND locations.modified_at_nanoseconds IS NOT NULL
               AND state.last_completed_scan_id = ?3",
            params![root_id, location_id, generation],
            |row| {
                Ok((
                    row.get::<_, Vec<u8>>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((relative_path_key, file_id, byte_size, modified_seconds, modified_nanoseconds)) = row else {
        return Ok(None);
    };
    let relative_path_key = NativePathKey::from_blob(relative_path_key)?;
    if relative_path_key.kind() != NativePathKind::Relative {
        return Err(CatalogError::MalformedFileTypeDetection);
    }
    let fingerprint = FileTypeSourceFingerprint::new(
        NativeFileIdKey::try_from_blob(&file_id)?,
        strict_u64(byte_size)?,
        modified_seconds,
        u32::try_from(modified_nanoseconds).map_err(|_| CatalogError::MalformedFileTypeDetection)?,
    )
    .map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    Ok(Some((relative_path_key, fingerprint)))
}

pub fn claimed_extension_for_relative_path(path_key: &NativePathKey) -> Result<Option<String>, CatalogError> {
    if path_key.kind() != NativePathKind::Relative {
        return Err(CatalogError::MalformedFileTypeDetection);
    }
    let path = path_key.to_path_buf()?;
    let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
        return Ok(None);
    };
    if !file_name.is_ascii() {
        return Ok(None);
    }
    let normalized = file_name.to_ascii_lowercase();
    let dot_count = normalized.bytes().filter(|byte| *byte == b'.').count();
    if dot_count != 1 || normalized.starts_with('.') || normalized.ends_with('.') {
        return Ok(None);
    }
    // Until the detector contract carries all suffix alternatives, known compound archives and
    // every multi-dot basename fail closed instead of manufacturing a false mismatch.
    if matches!(normalized.as_str(), "tar.gz" | "tar.bz2" | "tar.xz" | "tar.zst") {
        return Ok(None);
    }
    let extension = normalized
        .rsplit_once('.')
        .map(|(_, extension)| extension)
        .ok_or(CatalogError::MalformedFileTypeDetection)?;
    let probe_score = ConfidenceScore::from_parts(0).map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    if FileTypeCandidate::new(
        "extension-probe",
        "application/octet-stream",
        "unknown",
        probe_score,
        DetectionDecision::GenericFallback,
        [extension],
    )
    .is_err()
    {
        return Ok(None);
    }
    Ok(Some(extension.to_owned()))
}

fn validate_file_type_result(result: &DetectedFileType) -> Result<(), CatalogError> {
    FileTypeCandidate::new(
        result.label.clone(),
        result.mime_type.clone(),
        result.group.clone(),
        result.score,
        result.decision,
        std::iter::empty::<String>(),
    )
    .map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    if result.decision == DetectionDecision::GenericFallback
        && result.extension_assessment != ExtensionAssessment::Inconclusive
    {
        return Err(CatalogError::MalformedFileTypeDetection);
    }
    Ok(())
}

const fn detection_decision_storage_code(decision: DetectionDecision) -> &'static str {
    match decision {
        DetectionDecision::Trusted => "trusted",
        DetectionDecision::GenericFallback => "generic_fallback",
    }
}

fn detection_decision_from_storage_code(code: &str) -> Result<DetectionDecision, CatalogError> {
    match code {
        "trusted" => Ok(DetectionDecision::Trusted),
        "generic_fallback" => Ok(DetectionDecision::GenericFallback),
        _ => Err(CatalogError::MalformedFileTypeDetection),
    }
}

const fn extension_assessment_storage_code(assessment: ExtensionAssessment) -> &'static str {
    match assessment {
        ExtensionAssessment::Match => "match",
        ExtensionAssessment::Mismatch => "mismatch",
        ExtensionAssessment::Inconclusive => "inconclusive",
    }
}

fn extension_assessment_from_storage_code(code: &str) -> Result<ExtensionAssessment, CatalogError> {
    match code {
        "match" => Ok(ExtensionAssessment::Match),
        "mismatch" => Ok(ExtensionAssessment::Mismatch),
        "inconclusive" => Ok(ExtensionAssessment::Inconclusive),
        _ => Err(CatalogError::MalformedFileTypeDetection),
    }
}
