use std::path::PathBuf;

use atlas_secret_store::{SecretReference, SecretStoreError};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ArtifactKind {
    PreviewSdr,
    MasterHdr,
    EditableProject,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryArtifact {
    pub id: Uuid,
    pub kind: ArtifactKind,
    pub local_path: PathBuf,
    pub file_name: String,
    pub content_type: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactSet {
    pub preview_sdr: Option<DeliveryArtifact>,
    pub master_hdr: Option<DeliveryArtifact>,
    pub editable_project: Option<DeliveryArtifact>,
}

impl ArtifactSet {
    #[must_use]
    pub fn artifacts(&self) -> Vec<&DeliveryArtifact> {
        [
            self.preview_sdr.as_ref(),
            self.master_hdr.as_ref(),
            self.editable_project.as_ref(),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// Validates that the set is non-empty and every artifact has usable metadata.
    ///
    /// # Errors
    ///
    /// Returns an error when the set is empty or an artifact has an empty file name or content
    /// type.
    pub fn validate(&self) -> Result<(), DeliveryError> {
        let artifacts = self.artifacts();
        if artifacts.is_empty() {
            return Err(DeliveryError::EmptyArtifactSet);
        }
        for artifact in artifacts {
            if artifact.file_name.trim().is_empty() {
                return Err(DeliveryError::EmptyFileName(artifact.id));
            }
            if artifact.content_type.trim().is_empty() {
                return Err(DeliveryError::EmptyContentType(artifact.id));
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn artifact_by_id(&self, artifact_id: Uuid) -> Option<&DeliveryArtifact> {
        self.artifacts()
            .into_iter()
            .find(|artifact| artifact.id == artifact_id)
    }

    #[must_use]
    pub fn artifact_by_kind(&self, kind: ArtifactKind) -> Option<&DeliveryArtifact> {
        self.artifacts()
            .into_iter()
            .find(|artifact| artifact.kind == kind)
    }

    #[must_use]
    pub fn archive_artifacts(&self) -> Self {
        Self {
            preview_sdr: None,
            master_hdr: self.master_hdr.clone(),
            editable_project: self.editable_project.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[allow(
    clippy::struct_excessive_bools,
    reason = "provider features are independent capability flags in the serialized provider contract"
)]
pub struct ProviderCapabilities {
    pub upload: bool,
    pub delete_remote: bool,
    pub share_link: bool,
    pub direct_file_url: bool,
    pub password_link: bool,
    pub expiring_link: bool,
    pub maximum_downloads: bool,
    pub client_side_encryption: bool,
    pub remote_folders: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ConflictPolicy {
    Rename,
    Replace,
    Fail,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UploadRequest {
    pub artifact: DeliveryArtifact,
    pub remote_folder: String,
    pub conflict_policy: ConflictPolicy,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteObject {
    pub provider_id: String,
    pub remote_id: String,
    pub remote_path: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ShareOptions {
    pub expires_at_ms: Option<i64>,
    pub password_reference: Option<SecretReference>,
    pub maximum_downloads: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShareLink {
    pub url: String,
    pub expires_at_ms: Option<i64>,
    pub remote_link_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryDestination {
    pub remote_folder: String,
    pub conflict_policy: ConflictPolicy,
    pub share_artifact_id: Option<Uuid>,
    pub share_options: ShareOptions,
}

impl Default for DeliveryDestination {
    fn default() -> Self {
        Self {
            remote_folder: String::new(),
            conflict_policy: ConflictPolicy::Rename,
            share_artifact_id: None,
            share_options: ShareOptions::default(),
        }
    }
}

impl DeliveryDestination {
    /// Validates folder and share options against the job's artifact set.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid folder or secret reference, invalid share limits, an unknown
    /// share artifact, or share options without an artifact.
    pub fn validate(&self, artifacts: &ArtifactSet) -> Result<(), DeliveryError> {
        if self.remote_folder.contains('\0') {
            return Err(DeliveryError::InvalidRemoteFolder);
        }
        if let Some(password_reference) = &self.share_options.password_reference {
            password_reference.validate()?;
        }
        if self.share_options.maximum_downloads == Some(0) {
            return Err(DeliveryError::ZeroMaximumDownloads);
        }
        if self.share_options.expires_at_ms.is_some_and(|value| value <= 0) {
            return Err(DeliveryError::InvalidShareExpiration);
        }

        match self.share_artifact_id {
            Some(artifact_id) => {
                if artifacts.artifact_by_id(artifact_id).is_none() {
                    return Err(DeliveryError::UnknownShareArtifact(artifact_id));
                }
            }
            None if self.share_options != ShareOptions::default() => {
                return Err(DeliveryError::ShareOptionsWithoutArtifact);
            }
            None => {}
        }
        Ok(())
    }

    #[must_use]
    pub const fn requires_share_link(&self) -> bool {
        self.share_artifact_id.is_some()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryTarget {
    pub provider_id: String,
    pub remote_folder: String,
    pub conflict_policy: ConflictPolicy,
}

impl DeliveryTarget {
    /// Validates the provider identifier and remote folder.
    ///
    /// # Errors
    ///
    /// Returns an error when the provider identifier is empty or the folder contains a null byte.
    pub fn validate(&self) -> Result<(), DeliveryError> {
        if self.provider_id.trim().is_empty() {
            return Err(DeliveryError::EmptyProviderId);
        }
        if self.remote_folder.contains('\0') {
            return Err(DeliveryError::InvalidRemoteFolder);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryPlan {
    pub jobs: Vec<DeliveryJob>,
}

impl DeliveryPlan {
    /// Builds a plan that uploads and shares the SDR preview.
    ///
    /// # Errors
    ///
    /// Returns an error when the target or artifact set is invalid or lacks an SDR preview.
    pub fn share_sdr(
        artifacts: &ArtifactSet,
        target: DeliveryTarget,
        share_options: ShareOptions,
        created_at_ms: i64,
    ) -> Result<Self, DeliveryError> {
        target.validate()?;
        let preview = artifacts
            .artifact_by_kind(ArtifactKind::PreviewSdr)
            .cloned()
            .ok_or(DeliveryError::MissingArtifactKind(ArtifactKind::PreviewSdr))?;
        let preview_id = preview.id;
        Ok(Self {
            jobs: vec![new_job(
                target,
                ArtifactSet {
                    preview_sdr: Some(preview),
                    master_hdr: None,
                    editable_project: None,
                },
                Some(preview_id),
                share_options,
                created_at_ms,
            )?],
        })
    }

    /// Builds a plan that archives the HDR master and optional editable project.
    ///
    /// # Errors
    ///
    /// Returns an error when the target is invalid or the artifact set lacks an HDR master.
    pub fn archive_hdr(
        artifacts: &ArtifactSet,
        target: DeliveryTarget,
        created_at_ms: i64,
    ) -> Result<Self, DeliveryError> {
        target.validate()?;
        let archive = artifacts.archive_artifacts();
        if archive.master_hdr.is_none() {
            return Err(DeliveryError::MissingArtifactKind(ArtifactKind::MasterHdr));
        }
        Ok(Self {
            jobs: vec![new_job(
                target,
                archive,
                None,
                ShareOptions::default(),
                created_at_ms,
            )?],
        })
    }

    /// Builds a combined SDR-sharing and HDR-archive plan.
    ///
    /// # Errors
    ///
    /// Returns an error when either target is invalid or the required SDR and HDR artifacts are
    /// absent or invalid.
    pub fn share_sdr_and_archive_hdr(
        artifacts: &ArtifactSet,
        share_target: DeliveryTarget,
        archive_target: DeliveryTarget,
        share_options: ShareOptions,
        created_at_ms: i64,
    ) -> Result<Self, DeliveryError> {
        share_target.validate()?;
        archive_target.validate()?;
        let preview = artifacts
            .artifact_by_kind(ArtifactKind::PreviewSdr)
            .cloned()
            .ok_or(DeliveryError::MissingArtifactKind(ArtifactKind::PreviewSdr))?;
        let master = artifacts
            .artifact_by_kind(ArtifactKind::MasterHdr)
            .cloned()
            .ok_or(DeliveryError::MissingArtifactKind(ArtifactKind::MasterHdr))?;
        let preview_id = preview.id;

        if share_target == archive_target {
            return Ok(Self {
                jobs: vec![new_job(
                    share_target,
                    ArtifactSet {
                        preview_sdr: Some(preview),
                        master_hdr: Some(master),
                        editable_project: artifacts.editable_project.clone(),
                    },
                    Some(preview_id),
                    share_options,
                    created_at_ms,
                )?],
            });
        }

        Ok(Self {
            jobs: vec![
                new_job(
                    share_target,
                    ArtifactSet {
                        preview_sdr: Some(preview),
                        master_hdr: None,
                        editable_project: None,
                    },
                    Some(preview_id),
                    share_options,
                    created_at_ms,
                )?,
                new_job(
                    archive_target,
                    ArtifactSet {
                        preview_sdr: None,
                        master_hdr: Some(master),
                        editable_project: artifacts.editable_project.clone(),
                    },
                    None,
                    ShareOptions::default(),
                    created_at_ms,
                )?,
            ],
        })
    }

    /// Checks every job for one provider against its declared capabilities.
    ///
    /// # Errors
    ///
    /// Returns [`DeliveryError::ProviderCapabilityMissing`] for the first required capability the
    /// provider does not expose.
    pub fn validate_capabilities(
        &self,
        provider_id: &str,
        capabilities: ProviderCapabilities,
    ) -> Result<(), DeliveryError> {
        for job in self.jobs.iter().filter(|job| job.provider_id == provider_id) {
            if !capabilities.upload {
                return Err(DeliveryError::ProviderCapabilityMissing {
                    provider_id: provider_id.to_owned(),
                    capability: "upload",
                });
            }
            if job.destination.requires_share_link() && !capabilities.share_link {
                return Err(DeliveryError::ProviderCapabilityMissing {
                    provider_id: provider_id.to_owned(),
                    capability: "shareLink",
                });
            }
            if !job.destination.remote_folder.is_empty() && !capabilities.remote_folders {
                return Err(DeliveryError::ProviderCapabilityMissing {
                    provider_id: provider_id.to_owned(),
                    capability: "remoteFolders",
                });
            }
            if job.destination.share_options.password_reference.is_some() && !capabilities.password_link {
                return Err(DeliveryError::ProviderCapabilityMissing {
                    provider_id: provider_id.to_owned(),
                    capability: "passwordLink",
                });
            }
            if job.destination.share_options.expires_at_ms.is_some() && !capabilities.expiring_link {
                return Err(DeliveryError::ProviderCapabilityMissing {
                    provider_id: provider_id.to_owned(),
                    capability: "expiringLink",
                });
            }
            if job.destination.share_options.maximum_downloads.is_some() && !capabilities.maximum_downloads {
                return Err(DeliveryError::ProviderCapabilityMissing {
                    provider_id: provider_id.to_owned(),
                    capability: "maximumDownloads",
                });
            }
        }
        Ok(())
    }
}

fn new_job(
    target: DeliveryTarget,
    artifact_set: ArtifactSet,
    share_artifact_id: Option<Uuid>,
    share_options: ShareOptions,
    created_at_ms: i64,
) -> Result<DeliveryJob, DeliveryError> {
    let job = DeliveryJob {
        id: Uuid::new_v4(),
        provider_id: target.provider_id,
        artifact_set,
        destination: DeliveryDestination {
            remote_folder: target.remote_folder,
            conflict_policy: target.conflict_policy,
            share_artifact_id,
            share_options,
        },
        state: DeliveryJobState::Queued,
        attempts: 0,
        created_at_ms,
        updated_at_ms: created_at_ms,
        last_error: None,
    };
    job.validate()?;
    Ok(job)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DeliveryJobState {
    Queued,
    Exporting,
    Uploading,
    CreatingLink,
    RetryWait,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl DeliveryJobState {
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    #[must_use]
    pub const fn can_transition_to(self, next: Self) -> bool {
        use DeliveryJobState::{
            Cancelled, Completed, CreatingLink, Exporting, Failed, Paused, Queued, RetryWait, Uploading,
        };
        matches!(
            (self, next),
            (Queued, Exporting | Cancelled | Paused)
                | (Exporting, Uploading | RetryWait | Failed | Cancelled | Paused)
                | (
                    Uploading,
                    CreatingLink | Completed | RetryWait | Failed | Cancelled | Paused
                )
                | (CreatingLink, Completed | RetryWait | Failed | Cancelled | Paused)
                | (
                    RetryWait,
                    Exporting | Uploading | CreatingLink | Cancelled | Paused | Failed
                )
                | (Paused, Queued | RetryWait | Cancelled)
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryJob {
    pub id: Uuid,
    pub provider_id: String,
    pub artifact_set: ArtifactSet,
    pub destination: DeliveryDestination,
    pub state: DeliveryJobState,
    pub attempts: u32,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub last_error: Option<String>,
}

impl DeliveryJob {
    /// Validates the provider, artifact set, and destination.
    ///
    /// # Errors
    ///
    /// Returns an error when any job component violates its delivery contract.
    pub fn validate(&self) -> Result<(), DeliveryError> {
        if self.provider_id.trim().is_empty() {
            return Err(DeliveryError::EmptyProviderId);
        }
        self.artifact_set.validate()?;
        self.destination.validate(&self.artifact_set)
    }

    /// Transitions the job state and updates attempt bookkeeping.
    ///
    /// # Errors
    ///
    /// Returns [`DeliveryError::InvalidTransition`] when `next` is not reachable from the current
    /// state.
    pub fn transition(&mut self, next: DeliveryJobState, updated_at_ms: i64) -> Result<(), DeliveryError> {
        if !self.state.can_transition_to(next) {
            return Err(DeliveryError::InvalidTransition {
                from: self.state,
                to: next,
            });
        }
        self.state = next;
        self.updated_at_ms = updated_at_ms;
        if matches!(next, DeliveryJobState::Uploading) {
            self.attempts = self.attempts.saturating_add(1);
        }
        if next != DeliveryJobState::Failed {
            self.last_error = None;
        }
        Ok(())
    }
}

pub trait DeliveryProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn capabilities(&self) -> ProviderCapabilities;
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DeliveryError {
    #[error("an artifact set must contain at least one artifact")]
    EmptyArtifactSet,
    #[error("artifact {0} has an empty file name")]
    EmptyFileName(Uuid),
    #[error("artifact {0} has an empty content type")]
    EmptyContentType(Uuid),
    #[error("delivery provider id must not be empty")]
    EmptyProviderId,
    #[error("delivery preset requires a {0:?} artifact")]
    MissingArtifactKind(ArtifactKind),
    #[error("delivery remote folder contains an invalid null character")]
    InvalidRemoteFolder,
    #[error(transparent)]
    SecretReference(#[from] SecretStoreError),
    #[error("share maximum downloads must be greater than zero")]
    ZeroMaximumDownloads,
    #[error("share expiration must be a positive Unix timestamp in milliseconds")]
    InvalidShareExpiration,
    #[error("share artifact {0} is not part of this delivery job")]
    UnknownShareArtifact(Uuid),
    #[error("share options require a share artifact")]
    ShareOptionsWithoutArtifact,
    #[error("provider {provider_id} does not support required capability {capability}")]
    ProviderCapabilityMissing {
        provider_id: String,
        capability: &'static str,
    },
    #[error("invalid delivery transition from {from:?} to {to:?}")]
    InvalidTransition {
        from: DeliveryJobState,
        to: DeliveryJobState,
    },
    #[error("delivery provider is unavailable: {0}")]
    ProviderUnavailable(String),
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use atlas_secret_store::SecretReference;
    use uuid::Uuid;

    use super::{
        ArtifactKind, ArtifactSet, ConflictPolicy, DeliveryArtifact, DeliveryDestination, DeliveryError,
        DeliveryJob, DeliveryJobState, DeliveryPlan, DeliveryTarget, ProviderCapabilities, ShareOptions,
    };

    fn artifact(kind: ArtifactKind) -> DeliveryArtifact {
        DeliveryArtifact {
            id: Uuid::new_v4(),
            kind,
            local_path: PathBuf::from("capture.png"),
            file_name: "capture.png".to_owned(),
            content_type: "image/png".to_owned(),
            size_bytes: 1_024,
        }
    }

    #[test]
    fn share_and_archive_set_keeps_sdr_and_hdr_artifacts() -> Result<(), DeliveryError> {
        let set = ArtifactSet {
            preview_sdr: Some(artifact(ArtifactKind::PreviewSdr)),
            master_hdr: Some(artifact(ArtifactKind::MasterHdr)),
            editable_project: None,
        };
        set.validate()?;
        assert_eq!(set.artifacts().len(), 2);
        Ok(())
    }

    #[test]
    fn delivery_state_machine_rejects_partial_shortcuts() -> Result<(), DeliveryError> {
        let mut job = DeliveryJob {
            id: Uuid::new_v4(),
            provider_id: "pcloud".to_owned(),
            artifact_set: ArtifactSet {
                preview_sdr: Some(artifact(ArtifactKind::PreviewSdr)),
                master_hdr: None,
                editable_project: None,
            },
            destination: DeliveryDestination::default(),
            state: DeliveryJobState::Queued,
            attempts: 0,
            created_at_ms: 1,
            updated_at_ms: 1,
            last_error: None,
        };
        assert!(matches!(
            job.transition(DeliveryJobState::Completed, 2),
            Err(DeliveryError::InvalidTransition { .. })
        ));
        job.transition(DeliveryJobState::Exporting, 3)?;
        job.transition(DeliveryJobState::Uploading, 4)?;
        job.transition(DeliveryJobState::CreatingLink, 5)?;
        job.transition(DeliveryJobState::Completed, 6)?;
        assert_eq!(job.attempts, 1);
        assert!(job.state.is_terminal());
        Ok(())
    }

    #[test]
    fn retry_wait_resumes_the_failed_stage() -> Result<(), DeliveryError> {
        let mut job = DeliveryJob {
            id: Uuid::new_v4(),
            provider_id: "local-folder".to_owned(),
            artifact_set: ArtifactSet {
                preview_sdr: Some(artifact(ArtifactKind::PreviewSdr)),
                master_hdr: None,
                editable_project: None,
            },
            destination: DeliveryDestination::default(),
            state: DeliveryJobState::Queued,
            attempts: 0,
            created_at_ms: 1,
            updated_at_ms: 1,
            last_error: None,
        };
        job.transition(DeliveryJobState::Exporting, 2)?;
        job.transition(DeliveryJobState::RetryWait, 3)?;
        job.transition(DeliveryJobState::Exporting, 4)?;
        job.transition(DeliveryJobState::Uploading, 5)?;
        job.transition(DeliveryJobState::RetryWait, 6)?;
        job.transition(DeliveryJobState::Uploading, 7)?;
        job.transition(DeliveryJobState::CreatingLink, 8)?;
        job.transition(DeliveryJobState::RetryWait, 9)?;
        job.transition(DeliveryJobState::CreatingLink, 10)?;
        assert_eq!(job.attempts, 2);
        Ok(())
    }

    #[test]
    fn paused_work_reenters_the_claimable_retry_state() -> Result<(), DeliveryError> {
        let mut job = DeliveryJob {
            id: Uuid::new_v4(),
            provider_id: "local-folder".to_owned(),
            artifact_set: ArtifactSet {
                preview_sdr: Some(artifact(ArtifactKind::PreviewSdr)),
                master_hdr: None,
                editable_project: None,
            },
            destination: DeliveryDestination::default(),
            state: DeliveryJobState::Queued,
            attempts: 0,
            created_at_ms: 1,
            updated_at_ms: 1,
            last_error: None,
        };
        job.transition(DeliveryJobState::Exporting, 2)?;
        job.transition(DeliveryJobState::Paused, 3)?;
        job.transition(DeliveryJobState::RetryWait, 4)?;
        job.transition(DeliveryJobState::Exporting, 5)?;
        assert_eq!(job.state, DeliveryJobState::Exporting);
        Ok(())
    }

    fn target(provider_id: &str, remote_folder: &str) -> DeliveryTarget {
        DeliveryTarget {
            provider_id: provider_id.to_owned(),
            remote_folder: remote_folder.to_owned(),
            conflict_policy: ConflictPolicy::Rename,
        }
    }

    #[test]
    fn share_and_archive_combines_jobs_for_the_same_destination() -> Result<(), DeliveryError> {
        let preview = artifact(ArtifactKind::PreviewSdr);
        let master = artifact(ArtifactKind::MasterHdr);
        let project = artifact(ArtifactKind::EditableProject);
        let artifacts = ArtifactSet {
            preview_sdr: Some(preview.clone()),
            master_hdr: Some(master),
            editable_project: Some(project),
        };
        let plan = DeliveryPlan::share_sdr_and_archive_hdr(
            &artifacts,
            target("pcloud", "Screenshots/2026"),
            target("pcloud", "Screenshots/2026"),
            ShareOptions::default(),
            42,
        )?;
        assert_eq!(plan.jobs.len(), 1);
        assert_eq!(plan.jobs[0].artifact_set.artifacts().len(), 3);
        assert_eq!(plan.jobs[0].destination.share_artifact_id, Some(preview.id));
        Ok(())
    }

    #[test]
    fn share_and_archive_splits_jobs_across_providers() -> Result<(), DeliveryError> {
        let artifacts = ArtifactSet {
            preview_sdr: Some(artifact(ArtifactKind::PreviewSdr)),
            master_hdr: Some(artifact(ArtifactKind::MasterHdr)),
            editable_project: Some(artifact(ArtifactKind::EditableProject)),
        };
        let plan = DeliveryPlan::share_sdr_and_archive_hdr(
            &artifacts,
            target("s3", "public"),
            target("filen-cli", "private"),
            ShareOptions::default(),
            42,
        )?;
        assert_eq!(plan.jobs.len(), 2);
        assert_eq!(plan.jobs[0].provider_id, "s3");
        assert_eq!(plan.jobs[0].artifact_set.artifacts().len(), 1);
        assert_eq!(plan.jobs[1].provider_id, "filen-cli");
        assert_eq!(plan.jobs[1].artifact_set.artifacts().len(), 2);
        Ok(())
    }

    #[test]
    fn share_plan_requires_provider_share_capability() -> Result<(), DeliveryError> {
        let artifacts = ArtifactSet {
            preview_sdr: Some(artifact(ArtifactKind::PreviewSdr)),
            master_hdr: None,
            editable_project: None,
        };
        let plan = DeliveryPlan::share_sdr(
            &artifacts,
            target("local-folder", "Screenshots"),
            ShareOptions::default(),
            42,
        )?;
        assert!(matches!(
            plan.validate_capabilities(
                "local-folder",
                ProviderCapabilities {
                    upload: true,
                    ..ProviderCapabilities::default()
                },
            ),
            Err(DeliveryError::ProviderCapabilityMissing {
                capability: "shareLink",
                ..
            })
        ));
        Ok(())
    }

    #[test]
    fn share_options_require_matching_provider_capabilities() -> Result<(), DeliveryError> {
        let artifacts = ArtifactSet {
            preview_sdr: Some(artifact(ArtifactKind::PreviewSdr)),
            master_hdr: None,
            editable_project: None,
        };
        let plan = DeliveryPlan::share_sdr(
            &artifacts,
            target("pcloud", "Screenshots"),
            ShareOptions {
                expires_at_ms: Some(1_000),
                password_reference: Some(SecretReference::new("atlas", "pcloud", "share-password")?),
                maximum_downloads: Some(10),
            },
            42,
        )?;
        assert!(matches!(
            plan.validate_capabilities(
                "pcloud",
                ProviderCapabilities {
                    upload: true,
                    remote_folders: true,
                    share_link: true,
                    ..ProviderCapabilities::default()
                },
            ),
            Err(DeliveryError::ProviderCapabilityMissing {
                capability: "passwordLink",
                ..
            })
        ));
        plan.validate_capabilities(
            "pcloud",
            ProviderCapabilities {
                upload: true,
                remote_folders: true,
                share_link: true,
                password_link: true,
                expiring_link: true,
                maximum_downloads: true,
                ..ProviderCapabilities::default()
            },
        )?;
        Ok(())
    }
}
