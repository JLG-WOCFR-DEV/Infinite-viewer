use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use atlas_delivery_core::{
    DeliveryJob, DeliveryJobState, DeliveryPlan, DeliveryProvider, ProviderCapabilities, RemoteObject,
    ShareLink, ShareOptions, UploadRequest,
};
use atlas_delivery_queue::{
    DeliveryQueue, DeliveryQueueError, QueuedDeliveryJob, StoredRemoteObject, StoredShareLink,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FailureDisposition {
    Retryable,
    Fatal,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderExecutionError {
    pub disposition: FailureDisposition,
    pub message: String,
}

impl ProviderExecutionError {
    #[must_use]
    pub fn retryable(message: impl Into<String>) -> Self {
        Self {
            disposition: FailureDisposition::Retryable,
            message: message.into(),
        }
    }

    #[must_use]
    pub fn fatal(message: impl Into<String>) -> Self {
        Self {
            disposition: FailureDisposition::Fatal,
            message: message.into(),
        }
    }

    #[must_use]
    pub fn cancelled() -> Self {
        Self {
            disposition: FailureDisposition::Cancelled,
            message: "delivery operation was cancelled".to_owned(),
        }
    }
}

impl fmt::Display for ProviderExecutionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ProviderExecutionError {}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProgressStage {
    Validating,
    Uploading,
    CreatingLink,
    Completed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryProgress {
    pub job_id: Uuid,
    pub artifact_id: Option<Uuid>,
    pub stage: ProgressStage,
    pub completed_bytes: u64,
    pub total_bytes: u64,
}

pub trait ProgressSink: Send + Sync {
    fn report(&self, progress: DeliveryProgress);
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NoopProgressSink;

impl ProgressSink for NoopProgressSink {
    fn report(&self, _progress: DeliveryProgress) {}
}

#[derive(Debug, Clone, Default)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
}

impl CancellationToken {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

pub struct ExecutionControl<'a> {
    pub cancellation: &'a CancellationToken,
    pub progress: &'a dyn ProgressSink,
}

impl ExecutionControl<'_> {
    /// Checks the shared cancellation flag at a provider boundary.
    ///
    /// # Errors
    ///
    /// Returns a cancelled [`ProviderExecutionError`] when cancellation was requested.
    pub fn check_cancelled(&self) -> Result<(), ProviderExecutionError> {
        if self.cancellation.is_cancelled() {
            Err(ProviderExecutionError::cancelled())
        } else {
            Ok(())
        }
    }
}

pub trait ProviderExecutor: DeliveryProvider {
    /// Uploads one artifact through the provider.
    ///
    /// # Errors
    ///
    /// Returns [`ProviderExecutionError`] when validation, cancellation, or provider I/O prevents
    /// the upload.
    fn upload(
        &self,
        job_id: Uuid,
        request: &UploadRequest,
        control: &ExecutionControl<'_>,
    ) -> Result<RemoteObject, ProviderExecutionError>;

    /// Creates a share link for a remote object.
    ///
    /// # Errors
    ///
    /// Returns [`ProviderExecutionError`] when the provider cannot create the requested link.
    fn create_share_link(
        &self,
        _job_id: Uuid,
        _object: &RemoteObject,
        _options: &ShareOptions,
        _control: &ExecutionControl<'_>,
    ) -> Result<ShareLink, ProviderExecutionError> {
        Err(ProviderExecutionError::fatal(format!(
            "provider {} does not implement public links",
            self.id()
        )))
    }

    /// Revokes a previously created share link.
    ///
    /// # Errors
    ///
    /// Returns [`ProviderExecutionError`] when the provider cannot revoke the link.
    fn revoke_share_link(
        &self,
        _link: &ShareLink,
        _control: &ExecutionControl<'_>,
    ) -> Result<(), ProviderExecutionError> {
        Err(ProviderExecutionError::fatal(format!(
            "provider {} does not implement link revocation",
            self.id()
        )))
    }

    /// Deletes a remote object.
    ///
    /// # Errors
    ///
    /// Returns [`ProviderExecutionError`] when the provider cannot delete the object.
    fn delete_remote(
        &self,
        _object: &RemoteObject,
        _control: &ExecutionControl<'_>,
    ) -> Result<bool, ProviderExecutionError> {
        Err(ProviderExecutionError::fatal(format!(
            "provider {} does not implement remote deletion",
            self.id()
        )))
    }
}

#[derive(Default)]
pub struct ProviderRegistry {
    providers: HashMap<String, Arc<dyn ProviderExecutor>>,
}

impl ProviderRegistry {
    /// Registers a provider under its stable identifier.
    ///
    /// # Errors
    ///
    /// Returns an error when the identifier is empty or already registered.
    pub fn register(&mut self, provider: Arc<dyn ProviderExecutor>) -> Result<(), DeliveryRuntimeError> {
        let id = provider.id().trim();
        if id.is_empty() {
            return Err(DeliveryRuntimeError::EmptyProviderId);
        }
        if self.providers.contains_key(id) {
            return Err(DeliveryRuntimeError::DuplicateProvider(id.to_owned()));
        }
        self.providers.insert(id.to_owned(), provider);
        Ok(())
    }

    #[must_use]
    pub fn get(&self, provider_id: &str) -> Option<Arc<dyn ProviderExecutor>> {
        self.providers.get(provider_id).cloned()
    }

    #[must_use]
    pub fn capabilities(&self, provider_id: &str) -> Option<ProviderCapabilities> {
        self.providers
            .get(provider_id)
            .map(|provider| provider.capabilities())
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.providers.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RetryPolicy {
    pub initial_delay_ms: i64,
    pub maximum_delay_ms: i64,
    pub maximum_retries: u32,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            initial_delay_ms: 1_000,
            maximum_delay_ms: 60_000,
            maximum_retries: 5,
        }
    }
}

impl RetryPolicy {
    /// Validates retry delays and the retry limit.
    ///
    /// # Errors
    ///
    /// Returns [`DeliveryRuntimeError::InvalidRetryPolicy`] for non-positive or inconsistent limits.
    pub const fn validate(self) -> Result<Self, DeliveryRuntimeError> {
        if self.initial_delay_ms <= 0
            || self.maximum_delay_ms < self.initial_delay_ms
            || self.maximum_retries == 0
        {
            return Err(DeliveryRuntimeError::InvalidRetryPolicy);
        }
        Ok(self)
    }

    #[must_use]
    pub fn delay_ms(self, retry_count: u32) -> i64 {
        let exponent = retry_count.min(30);
        let multiplier = 1_i64.checked_shl(exponent).unwrap_or(i64::MAX);
        self.initial_delay_ms
            .saturating_mul(multiplier)
            .min(self.maximum_delay_ms)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "type", content = "payload")]
pub enum RunOutcome {
    Idle,
    Completed {
        job_id: Uuid,
        remote_objects: Vec<RemoteObject>,
        share_link: Option<ShareLink>,
    },
    RetryScheduled {
        job_id: Uuid,
        stage: DeliveryJobState,
        retry_count: u32,
        next_attempt_at_ms: i64,
        error: String,
    },
    Failed {
        job_id: Uuid,
        stage: DeliveryJobState,
        error: String,
    },
    Cancelled {
        job_id: Uuid,
    },
}

pub struct DeliveryRuntime {
    queue: DeliveryQueue,
    registry: ProviderRegistry,
    retry_policy: RetryPolicy,
}

impl DeliveryRuntime {
    /// Builds a runtime around a persistent queue and provider registry.
    ///
    /// # Errors
    ///
    /// Returns [`DeliveryRuntimeError::InvalidRetryPolicy`] when `retry_policy` is invalid.
    pub fn new(
        queue: DeliveryQueue,
        registry: ProviderRegistry,
        retry_policy: RetryPolicy,
    ) -> Result<Self, DeliveryRuntimeError> {
        Ok(Self {
            queue,
            registry,
            retry_policy: retry_policy.validate()?,
        })
    }

    #[must_use]
    pub const fn queue(&self) -> &DeliveryQueue {
        &self.queue
    }

    pub const fn queue_mut(&mut self) -> &mut DeliveryQueue {
        &mut self.queue
    }

    /// Moves delivery stages interrupted by a previous process into retry wait.
    ///
    /// # Errors
    ///
    /// Returns [`DeliveryRuntimeError`] when queue recovery fails.
    pub fn recover_interrupted(&mut self, now_ms: i64) -> Result<usize, DeliveryRuntimeError> {
        Ok(self.queue.recover_interrupted(now_ms)?)
    }

    /// Revokes an active share link and records the revocation.
    ///
    /// # Errors
    ///
    /// Returns an error on cancellation, missing remote state or provider, provider failure, or
    /// queue persistence failure.
    pub fn revoke_share_link(
        &self,
        job_id: Uuid,
        remote_id: &str,
        url: &str,
        now_ms: i64,
        control: &ExecutionControl<'_>,
    ) -> Result<bool, DeliveryRuntimeError> {
        control
            .check_cancelled()
            .map_err(DeliveryRuntimeError::ProviderExecution)?;
        let stored_link = self
            .queue
            .share_links_for_job(job_id)?
            .into_iter()
            .find(|record| {
                record.remote_id == remote_id && record.link.url == url && record.revoked_at_ms.is_none()
            });
        let Some(stored_link) = stored_link else {
            return Ok(false);
        };
        let remote = self
            .queue
            .remote_objects_for_job(job_id)?
            .into_iter()
            .find(|record| record.object.remote_id == remote_id)
            .ok_or_else(|| DeliveryRuntimeError::RemoteObjectNotFound {
                job_id,
                remote_id: remote_id.to_owned(),
            })?;
        let provider = self
            .registry
            .get(&remote.object.provider_id)
            .ok_or_else(|| DeliveryRuntimeError::ProviderUnavailable(remote.object.provider_id.clone()))?;
        provider
            .revoke_share_link(&stored_link.link, control)
            .map_err(DeliveryRuntimeError::ProviderExecution)?;
        Ok(self.queue.revoke_share_link(job_id, remote_id, url, now_ms)?)
    }

    /// Deletes one uploaded artifact and revokes its active links.
    ///
    /// # Errors
    ///
    /// Returns an error on cancellation, missing provider, provider failure, or queue persistence
    /// failure.
    pub fn delete_remote_artifact(
        &self,
        job_id: Uuid,
        artifact_id: Uuid,
        now_ms: i64,
        control: &ExecutionControl<'_>,
    ) -> Result<bool, DeliveryRuntimeError> {
        control
            .check_cancelled()
            .map_err(DeliveryRuntimeError::ProviderExecution)?;
        let Some(remote) = self.queue.remote_object_for_artifact(job_id, artifact_id)? else {
            return Ok(false);
        };
        let provider = self
            .registry
            .get(&remote.object.provider_id)
            .ok_or_else(|| DeliveryRuntimeError::ProviderUnavailable(remote.object.provider_id.clone()))?;
        provider
            .delete_remote(&remote.object, control)
            .map_err(DeliveryRuntimeError::ProviderExecution)?;
        self.queue
            .revoke_share_links_for_remote(job_id, &remote.object.remote_id, now_ms)?;
        Ok(self.queue.delete_remote_object(job_id, artifact_id)?)
    }

    /// Claims and runs at most one delivery job until it yields a terminal or retry outcome.
    ///
    /// # Errors
    ///
    /// Returns [`DeliveryRuntimeError`] when queue access, validation, or provider execution cannot
    /// be converted into a normal [`RunOutcome`].
    pub fn run_once(
        &mut self,
        now_ms: i64,
        control: &ExecutionControl<'_>,
    ) -> Result<RunOutcome, DeliveryRuntimeError> {
        let Some(record) = self.queue.claim_next(now_ms)? else {
            return Ok(RunOutcome::Idle);
        };
        self.run_claimed(record, now_ms, control)
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the persisted delivery state machine is kept contiguous so every transition and recovery path is auditable"
    )]
    fn run_claimed(
        &mut self,
        mut record: QueuedDeliveryJob,
        now_ms: i64,
        control: &ExecutionControl<'_>,
    ) -> Result<RunOutcome, DeliveryRuntimeError> {
        let provider = self
            .registry
            .get(&record.job.provider_id)
            .ok_or_else(|| DeliveryRuntimeError::ProviderUnavailable(record.job.provider_id.clone()));
        let provider = match provider {
            Ok(provider) => provider,
            Err(error) => {
                return self.handle_failure(
                    &record,
                    record.job.state,
                    ProviderExecutionError::retryable(error.to_string()),
                    now_ms,
                );
            }
        };

        let plan = DeliveryPlan {
            jobs: vec![record.job.clone()],
        };
        if let Err(error) = plan.validate_capabilities(provider.id(), provider.capabilities()) {
            return self.handle_failure(
                &record,
                record.job.state,
                ProviderExecutionError::fatal(error.to_string()),
                now_ms,
            );
        }

        loop {
            if let Err(error) = control.check_cancelled() {
                return self.handle_failure(&record, record.job.state, error, now_ms);
            }

            match record.job.state {
                DeliveryJobState::Exporting => {
                    control.progress.report(DeliveryProgress {
                        job_id: record.job.id,
                        artifact_id: None,
                        stage: ProgressStage::Validating,
                        completed_bytes: 0,
                        total_bytes: total_bytes(&record.job),
                    });
                    if let Err(error) = validate_artifacts(&record.job) {
                        return self.handle_failure(&record, DeliveryJobState::Exporting, error, now_ms);
                    }
                    record = self
                        .queue
                        .transition(record.job.id, DeliveryJobState::Uploading, now_ms)?;
                }
                DeliveryJobState::Uploading => {
                    let total = total_bytes(&record.job);
                    let mut completed = 0_u64;
                    for artifact in record.job.artifact_set.artifacts() {
                        if let Err(error) = control.check_cancelled() {
                            return self.handle_failure(&record, DeliveryJobState::Uploading, error, now_ms);
                        }
                        let stored = self
                            .queue
                            .remote_object_for_artifact(record.job.id, artifact.id)?;
                        if let Some(stored) = stored {
                            if let Err(error) =
                                validate_remote_object(provider.id(), artifact.size_bytes, &stored.object)
                            {
                                return self.handle_failure(
                                    &record,
                                    DeliveryJobState::Uploading,
                                    error,
                                    now_ms,
                                );
                            }
                        } else {
                            if let Err(error) = validate_artifact(artifact) {
                                return self.handle_failure(
                                    &record,
                                    DeliveryJobState::Uploading,
                                    error,
                                    now_ms,
                                );
                            }
                            let request = UploadRequest {
                                artifact: artifact.clone(),
                                remote_folder: record.job.destination.remote_folder.clone(),
                                conflict_policy: record.job.destination.conflict_policy,
                            };
                            control.progress.report(DeliveryProgress {
                                job_id: record.job.id,
                                artifact_id: Some(artifact.id),
                                stage: ProgressStage::Uploading,
                                completed_bytes: completed,
                                total_bytes: total,
                            });
                            let object = match provider.upload(record.job.id, &request, control) {
                                Ok(object) => object,
                                Err(error) => {
                                    return self.handle_failure(
                                        &record,
                                        DeliveryJobState::Uploading,
                                        error,
                                        now_ms,
                                    );
                                }
                            };
                            if let Err(error) =
                                validate_remote_object(provider.id(), artifact.size_bytes, &object)
                            {
                                return self.handle_failure(
                                    &record,
                                    DeliveryJobState::Uploading,
                                    error,
                                    now_ms,
                                );
                            }
                            self.queue.record_remote_object(&StoredRemoteObject {
                                job_id: record.job.id,
                                artifact_id: artifact.id,
                                object,
                                created_at_ms: now_ms,
                            })?;
                        }
                        completed = completed.saturating_add(artifact.size_bytes);
                    }
                    let next = if record.job.destination.requires_share_link() {
                        DeliveryJobState::CreatingLink
                    } else {
                        DeliveryJobState::Completed
                    };
                    record = self.queue.transition(record.job.id, next, now_ms)?;
                    if next == DeliveryJobState::Completed {
                        return self.completed_outcome(&record, None, control);
                    }
                }
                DeliveryJobState::CreatingLink => {
                    control.progress.report(DeliveryProgress {
                        job_id: record.job.id,
                        artifact_id: record.job.destination.share_artifact_id,
                        stage: ProgressStage::CreatingLink,
                        completed_bytes: total_bytes(&record.job),
                        total_bytes: total_bytes(&record.job),
                    });
                    let artifact_id = record
                        .job
                        .destination
                        .share_artifact_id
                        .ok_or(DeliveryRuntimeError::MissingShareArtifact(record.job.id))?;
                    let remote = self
                        .queue
                        .remote_object_for_artifact(record.job.id, artifact_id)?
                        .ok_or(DeliveryRuntimeError::MissingRemoteObject {
                            job_id: record.job.id,
                            artifact_id,
                        })?;
                    if let Some(existing) = self
                        .queue
                        .active_share_link_for_remote(record.job.id, &remote.object.remote_id)?
                        .filter(|link| {
                            link.link
                                .expires_at_ms
                                .is_none_or(|expires_at_ms| expires_at_ms > now_ms)
                        })
                    {
                        record = self
                            .queue
                            .transition(record.job.id, DeliveryJobState::Completed, now_ms)?;
                        return self.completed_outcome(&record, Some(existing.link), control);
                    }
                    let link = match provider.create_share_link(
                        record.job.id,
                        &remote.object,
                        &record.job.destination.share_options,
                        control,
                    ) {
                        Ok(link) => link,
                        Err(error) => {
                            return self.handle_failure(
                                &record,
                                DeliveryJobState::CreatingLink,
                                error,
                                now_ms,
                            );
                        }
                    };
                    if let Err(error) = validate_share_link(&link) {
                        return self.handle_failure(&record, DeliveryJobState::CreatingLink, error, now_ms);
                    }
                    self.queue.record_share_link(&StoredShareLink {
                        job_id: record.job.id,
                        remote_id: remote.object.remote_id,
                        link: link.clone(),
                        created_at_ms: now_ms,
                        revoked_at_ms: None,
                    })?;
                    record = self
                        .queue
                        .transition(record.job.id, DeliveryJobState::Completed, now_ms)?;
                    return self.completed_outcome(&record, Some(link), control);
                }
                DeliveryJobState::Completed => {
                    return self.completed_outcome(&record, None, control);
                }
                DeliveryJobState::Cancelled => {
                    return Ok(RunOutcome::Cancelled {
                        job_id: record.job.id,
                    });
                }
                DeliveryJobState::Queued
                | DeliveryJobState::RetryWait
                | DeliveryJobState::Paused
                | DeliveryJobState::Failed => {
                    return Err(DeliveryRuntimeError::UnexpectedClaimedState(record.job.state));
                }
            }
        }
    }

    fn completed_outcome(
        &self,
        record: &QueuedDeliveryJob,
        share_link: Option<ShareLink>,
        control: &ExecutionControl<'_>,
    ) -> Result<RunOutcome, DeliveryRuntimeError> {
        let remote_objects = self
            .queue
            .remote_objects_for_job(record.job.id)?
            .into_iter()
            .map(|stored| stored.object)
            .collect::<Vec<_>>();
        control.progress.report(DeliveryProgress {
            job_id: record.job.id,
            artifact_id: None,
            stage: ProgressStage::Completed,
            completed_bytes: total_bytes(&record.job),
            total_bytes: total_bytes(&record.job),
        });
        Ok(RunOutcome::Completed {
            job_id: record.job.id,
            remote_objects,
            share_link,
        })
    }

    fn handle_failure(
        &mut self,
        record: &QueuedDeliveryJob,
        stage: DeliveryJobState,
        error: ProviderExecutionError,
        now_ms: i64,
    ) -> Result<RunOutcome, DeliveryRuntimeError> {
        match error.disposition {
            FailureDisposition::Cancelled => {
                self.queue.cancel(record.job.id, now_ms)?;
                Ok(RunOutcome::Cancelled {
                    job_id: record.job.id,
                })
            }
            FailureDisposition::Retryable if record.retry_count < self.retry_policy.maximum_retries => {
                let retry_count = record.retry_count.saturating_add(1);
                let next_attempt_at_ms =
                    now_ms.saturating_add(self.retry_policy.delay_ms(record.retry_count));
                self.queue.schedule_retry(
                    record.job.id,
                    stage,
                    next_attempt_at_ms,
                    error.message.clone(),
                    now_ms,
                )?;
                Ok(RunOutcome::RetryScheduled {
                    job_id: record.job.id,
                    stage,
                    retry_count,
                    next_attempt_at_ms,
                    error: error.message,
                })
            }
            FailureDisposition::Fatal | FailureDisposition::Retryable => {
                self.queue
                    .mark_failed(record.job.id, error.message.clone(), now_ms)?;
                Ok(RunOutcome::Failed {
                    job_id: record.job.id,
                    stage,
                    error: error.message,
                })
            }
        }
    }
}

fn validate_artifacts(job: &DeliveryJob) -> Result<(), ProviderExecutionError> {
    job.validate()
        .map_err(|error| ProviderExecutionError::fatal(error.to_string()))?;
    for artifact in job.artifact_set.artifacts() {
        validate_artifact(artifact)?;
    }
    Ok(())
}

fn validate_artifact(artifact: &atlas_delivery_core::DeliveryArtifact) -> Result<(), ProviderExecutionError> {
    let metadata = fs::metadata(&artifact.local_path).map_err(|error| {
        if matches!(
            error.kind(),
            std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ) {
            ProviderExecutionError::retryable(format!(
                "could not inspect artifact {}: {error}",
                artifact.local_path.display()
            ))
        } else {
            ProviderExecutionError::fatal(format!(
                "could not inspect artifact {}: {error}",
                artifact.local_path.display()
            ))
        }
    })?;
    if !metadata.is_file() {
        return Err(ProviderExecutionError::fatal(format!(
            "artifact is not a regular file: {}",
            artifact.local_path.display()
        )));
    }
    if metadata.len() != artifact.size_bytes {
        return Err(ProviderExecutionError::fatal(format!(
            "artifact size changed for {}: expected {}, found {}",
            artifact.local_path.display(),
            artifact.size_bytes,
            metadata.len()
        )));
    }
    Ok(())
}

fn validate_remote_object(
    provider_id: &str,
    expected_size: u64,
    object: &RemoteObject,
) -> Result<(), ProviderExecutionError> {
    if object.provider_id != provider_id
        || object.remote_id.trim().is_empty()
        || object.remote_path.trim().is_empty()
        || object.size_bytes != expected_size
    {
        return Err(ProviderExecutionError::fatal(format!(
            "provider {provider_id} returned an invalid remote object"
        )));
    }
    Ok(())
}

fn validate_share_link(link: &ShareLink) -> Result<(), ProviderExecutionError> {
    if !(link.url.starts_with("https://") || link.url.starts_with("http://localhost")) {
        return Err(ProviderExecutionError::fatal(
            "provider returned an invalid or insecure share link",
        ));
    }
    Ok(())
}

fn total_bytes(job: &DeliveryJob) -> u64 {
    job.artifact_set
        .artifacts()
        .into_iter()
        .fold(0_u64, |total, artifact| total.saturating_add(artifact.size_bytes))
}

#[derive(Debug, Error)]
pub enum DeliveryRuntimeError {
    #[error(transparent)]
    Queue(#[from] DeliveryQueueError),
    #[error("delivery provider id must not be empty")]
    EmptyProviderId,
    #[error("delivery provider is already registered: {0}")]
    DuplicateProvider(String),
    #[error("delivery provider is unavailable: {0}")]
    ProviderUnavailable(String),
    #[error("invalid delivery retry policy")]
    InvalidRetryPolicy,
    #[error("claimed delivery job has unexpected state {0:?}")]
    UnexpectedClaimedState(DeliveryJobState),
    #[error("delivery job {0} requires a share artifact")]
    MissingShareArtifact(Uuid),
    #[error("delivery job {job_id} has no remote object for artifact {artifact_id}")]
    MissingRemoteObject { job_id: Uuid, artifact_id: Uuid },
    #[error("delivery job {job_id} has no remote object with id {remote_id}")]
    RemoteObjectNotFound { job_id: Uuid, remote_id: String },
    #[error(transparent)]
    ProviderExecution(ProviderExecutionError),
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use atlas_delivery_core::{
        ArtifactKind, ArtifactSet, ConflictPolicy, DeliveryArtifact, DeliveryDestination, DeliveryJob,
        DeliveryJobState, DeliveryProvider, ProviderCapabilities, RemoteObject, ShareLink, ShareOptions,
    };
    use atlas_delivery_queue::{DeliveryQueue, StoredRemoteObject};
    use tempfile::TempDir;
    use uuid::Uuid;

    use super::{
        CancellationToken, DeliveryRuntime, ExecutionControl, FailureDisposition, NoopProgressSink,
        ProviderExecutionError, ProviderExecutor, ProviderRegistry, RetryPolicy, RunOutcome,
    };

    struct FakeProvider {
        uploads: AtomicUsize,
        deletes: AtomicUsize,
        revocations: AtomicUsize,
        fail_uploads: AtomicUsize,
        share_links: bool,
    }

    impl FakeProvider {
        fn successful(share_links: bool) -> Self {
            Self {
                uploads: AtomicUsize::new(0),
                deletes: AtomicUsize::new(0),
                revocations: AtomicUsize::new(0),
                fail_uploads: AtomicUsize::new(0),
                share_links,
            }
        }

        fn retry_once() -> Self {
            Self {
                uploads: AtomicUsize::new(0),
                deletes: AtomicUsize::new(0),
                revocations: AtomicUsize::new(0),
                fail_uploads: AtomicUsize::new(1),
                share_links: false,
            }
        }
    }

    impl DeliveryProvider for FakeProvider {
        fn id(&self) -> &'static str {
            "fake"
        }

        fn capabilities(&self) -> ProviderCapabilities {
            ProviderCapabilities {
                upload: true,
                delete_remote: true,
                share_link: self.share_links,
                expiring_link: self.share_links,
                remote_folders: true,
                ..ProviderCapabilities::default()
            }
        }
    }

    impl ProviderExecutor for FakeProvider {
        fn upload(
            &self,
            _job_id: Uuid,
            request: &atlas_delivery_core::UploadRequest,
            control: &ExecutionControl<'_>,
        ) -> Result<RemoteObject, ProviderExecutionError> {
            control.check_cancelled()?;
            if self
                .fail_uploads
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |value| value.checked_sub(1))
                .is_ok()
            {
                return Err(ProviderExecutionError::retryable("temporary outage"));
            }
            self.uploads.fetch_add(1, Ordering::AcqRel);
            Ok(RemoteObject {
                provider_id: self.id().to_owned(),
                remote_id: request.artifact.id.to_string(),
                remote_path: format!(
                    "{}/{}",
                    request.remote_folder.trim_matches('/'),
                    request.artifact.file_name
                ),
                size_bytes: request.artifact.size_bytes,
            })
        }

        fn create_share_link(
            &self,
            _job_id: Uuid,
            object: &RemoteObject,
            options: &ShareOptions,
            control: &ExecutionControl<'_>,
        ) -> Result<ShareLink, ProviderExecutionError> {
            control.check_cancelled()?;
            if !self.share_links {
                return Err(ProviderExecutionError::fatal("share links disabled"));
            }
            Ok(ShareLink {
                url: format!("https://example.test/{}", object.remote_id),
                expires_at_ms: options.expires_at_ms,
                remote_link_id: Some(object.remote_id.clone()),
            })
        }

        fn revoke_share_link(
            &self,
            _link: &ShareLink,
            control: &ExecutionControl<'_>,
        ) -> Result<(), ProviderExecutionError> {
            control.check_cancelled()?;
            self.revocations.fetch_add(1, Ordering::AcqRel);
            Ok(())
        }

        fn delete_remote(
            &self,
            _object: &RemoteObject,
            control: &ExecutionControl<'_>,
        ) -> Result<bool, ProviderExecutionError> {
            control.check_cancelled()?;
            self.deletes.fetch_add(1, Ordering::AcqRel);
            Ok(true)
        }
    }

    fn artifact(temp: &TempDir) -> Result<DeliveryArtifact, Box<dyn std::error::Error>> {
        let local_path = temp.path().join("capture.png");
        std::fs::write(&local_path, b"atlas")?;
        Ok(DeliveryArtifact {
            id: Uuid::new_v4(),
            kind: ArtifactKind::PreviewSdr,
            local_path,
            file_name: "capture.png".to_owned(),
            content_type: "image/png".to_owned(),
            size_bytes: 5,
        })
    }

    fn job(temp: &TempDir, share: bool) -> Result<DeliveryJob, Box<dyn std::error::Error>> {
        let artifact = artifact(temp)?;
        Ok(DeliveryJob {
            id: Uuid::new_v4(),
            provider_id: "fake".to_owned(),
            artifact_set: ArtifactSet {
                preview_sdr: Some(artifact.clone()),
                master_hdr: None,
                editable_project: None,
            },
            destination: DeliveryDestination {
                remote_folder: "Screenshots".to_owned(),
                conflict_policy: ConflictPolicy::Rename,
                share_artifact_id: share.then_some(artifact.id),
                share_options: ShareOptions {
                    expires_at_ms: share.then_some(60_000),
                    ..ShareOptions::default()
                },
            },
            state: DeliveryJobState::Queued,
            attempts: 0,
            created_at_ms: 1,
            updated_at_ms: 1,
            last_error: None,
        })
    }

    fn control<'a>(
        cancellation: &'a CancellationToken,
        progress: &'a NoopProgressSink,
    ) -> ExecutionControl<'a> {
        ExecutionControl {
            cancellation,
            progress,
        }
    }

    #[test]
    fn runtime_completes_upload_and_share() -> Result<(), Box<dyn std::error::Error>> {
        let temp = TempDir::new()?;
        let queue = DeliveryQueue::open_in_memory()?;
        let provider = std::sync::Arc::new(FakeProvider::successful(true));
        let mut registry = ProviderRegistry::default();
        registry.register(provider.clone())?;
        queue.enqueue(job(&temp, true)?)?;
        let mut runtime = DeliveryRuntime::new(queue, registry, RetryPolicy::default())?;
        let cancellation = CancellationToken::default();
        let progress = NoopProgressSink;
        let outcome = runtime.run_once(10, &control(&cancellation, &progress))?;
        assert!(matches!(
            outcome,
            RunOutcome::Completed {
                share_link: Some(_),
                ..
            }
        ));
        assert_eq!(provider.uploads.load(Ordering::Acquire), 1);
        assert_eq!(runtime.queue().quick_check()?, "ok");
        Ok(())
    }

    #[test]
    fn runtime_revokes_links_and_deletes_recorded_remote_objects() -> Result<(), Box<dyn std::error::Error>> {
        let temp = TempDir::new()?;
        let queue = DeliveryQueue::open_in_memory()?;
        let provider = std::sync::Arc::new(FakeProvider::successful(true));
        let mut registry = ProviderRegistry::default();
        registry.register(provider.clone())?;
        let record = queue.enqueue(job(&temp, true)?)?;
        let artifact_id = record
            .job
            .artifact_set
            .preview_sdr
            .as_ref()
            .ok_or_else(|| std::io::Error::other("missing artifact"))?
            .id;
        let mut runtime = DeliveryRuntime::new(queue, registry, RetryPolicy::default())?;
        let cancellation = CancellationToken::default();
        let progress = NoopProgressSink;
        let control = control(&cancellation, &progress);
        let outcome = runtime.run_once(10, &control)?;
        let (remote, link) = match outcome {
            RunOutcome::Completed {
                mut remote_objects,
                share_link: Some(link),
                ..
            } => {
                let remote = remote_objects
                    .pop()
                    .ok_or_else(|| std::io::Error::other("missing remote object"))?;
                (remote, link)
            }
            other => {
                return Err(std::io::Error::other(format!("unexpected delivery outcome: {other:?}")).into());
            }
        };
        assert!(runtime.revoke_share_link(record.job.id, &remote.remote_id, &link.url, 20, &control,)?);
        assert!(runtime.delete_remote_artifact(record.job.id, artifact_id, 30, &control,)?);
        assert_eq!(provider.revocations.load(Ordering::Acquire), 1);
        assert_eq!(provider.deletes.load(Ordering::Acquire), 1);
        assert!(
            runtime
                .queue()
                .remote_object_for_artifact(record.job.id, artifact_id)?
                .is_none()
        );
        assert!(
            runtime
                .queue()
                .share_links_for_job(record.job.id)?
                .iter()
                .all(|stored| stored.revoked_at_ms.is_some())
        );
        Ok(())
    }

    #[test]
    fn retryable_failure_resumes_exact_upload_stage() -> Result<(), Box<dyn std::error::Error>> {
        let temp = TempDir::new()?;
        let queue = DeliveryQueue::open_in_memory()?;
        let provider = std::sync::Arc::new(FakeProvider::retry_once());
        let mut registry = ProviderRegistry::default();
        registry.register(provider.clone())?;
        let record = queue.enqueue(job(&temp, false)?)?;
        let mut runtime = DeliveryRuntime::new(queue, registry, RetryPolicy::default())?;
        let cancellation = CancellationToken::default();
        let progress = NoopProgressSink;
        let first = runtime.run_once(10, &control(&cancellation, &progress))?;
        assert!(matches!(
            first,
            RunOutcome::RetryScheduled {
                stage: DeliveryJobState::Uploading,
                retry_count: 1,
                ..
            }
        ));
        let waiting = runtime
            .queue()
            .get(record.job.id)?
            .ok_or_else(|| std::io::Error::other("missing queued job"))?;
        assert_eq!(waiting.retry_count, 1);
        let second = runtime.run_once(1_010, &control(&cancellation, &progress))?;
        assert!(matches!(second, RunOutcome::Completed { .. }));
        assert_eq!(provider.uploads.load(Ordering::Acquire), 1);
        Ok(())
    }

    #[test]
    fn crash_recovery_does_not_repeat_recorded_upload() -> Result<(), Box<dyn std::error::Error>> {
        let temp = TempDir::new()?;
        let mut queue = DeliveryQueue::open_in_memory()?;
        let provider = std::sync::Arc::new(FakeProvider::successful(false));
        let mut registry = ProviderRegistry::default();
        registry.register(provider.clone())?;
        let record = queue.enqueue(job(&temp, false)?)?;
        let claimed = queue
            .claim_next(10)?
            .ok_or_else(|| std::io::Error::other("job not claimed"))?;
        let uploading = queue.transition(claimed.job.id, DeliveryJobState::Uploading, 11)?;
        let artifact = uploading
            .job
            .artifact_set
            .preview_sdr
            .as_ref()
            .ok_or_else(|| std::io::Error::other("missing artifact"))?;
        queue.record_remote_object(&StoredRemoteObject {
            job_id: uploading.job.id,
            artifact_id: artifact.id,
            object: RemoteObject {
                provider_id: "fake".to_owned(),
                remote_id: artifact.id.to_string(),
                remote_path: format!("Screenshots/{}", artifact.file_name),
                size_bytes: artifact.size_bytes,
            },
            created_at_ms: 12,
        })?;
        assert_eq!(queue.recover_interrupted(20)?, 1);
        let mut runtime = DeliveryRuntime::new(queue, registry, RetryPolicy::default())?;
        let cancellation = CancellationToken::default();
        let progress = NoopProgressSink;
        let outcome = runtime.run_once(20, &control(&cancellation, &progress))?;
        assert!(matches!(outcome, RunOutcome::Completed { .. }));
        assert_eq!(provider.uploads.load(Ordering::Acquire), 0);
        assert_eq!(
            runtime
                .queue()
                .get(record.job.id)?
                .ok_or_else(|| std::io::Error::other("missing job"))?
                .retry_count,
            1
        );
        Ok(())
    }

    #[test]
    fn cancellation_marks_claimed_job_cancelled() -> Result<(), Box<dyn std::error::Error>> {
        let temp = TempDir::new()?;
        let queue = DeliveryQueue::open_in_memory()?;
        let provider = std::sync::Arc::new(FakeProvider::successful(false));
        let mut registry = ProviderRegistry::default();
        registry.register(provider)?;
        let record = queue.enqueue(job(&temp, false)?)?;
        let mut runtime = DeliveryRuntime::new(queue, registry, RetryPolicy::default())?;
        let cancellation = CancellationToken::default();
        cancellation.cancel();
        let progress = NoopProgressSink;
        let outcome = runtime.run_once(10, &control(&cancellation, &progress))?;
        assert_eq!(
            outcome,
            RunOutcome::Cancelled {
                job_id: record.job.id
            }
        );
        assert_eq!(
            runtime
                .queue()
                .get(record.job.id)?
                .ok_or_else(|| std::io::Error::other("missing job"))?
                .job
                .state,
            DeliveryJobState::Cancelled
        );
        Ok(())
    }

    #[test]
    fn invalid_registry_and_retry_policy_fail_closed() {
        let invalid = RetryPolicy {
            initial_delay_ms: 0,
            maximum_delay_ms: 0,
            maximum_retries: 0,
        };
        assert!(invalid.validate().is_err());
        let error = ProviderExecutionError {
            disposition: FailureDisposition::Fatal,
            message: "redacted".to_owned(),
        };
        assert_eq!(error.to_string(), "redacted");
    }
}
