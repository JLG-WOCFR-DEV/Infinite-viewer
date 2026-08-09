use std::cmp::Ordering;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use atlas_delivery_core::{
    ConflictPolicy, DeliveryProvider, ProviderCapabilities, RemoteObject, UploadRequest,
};
use atlas_delivery_runtime::{
    CancellationToken, DeliveryProgress, ExecutionControl, ProgressStage, ProviderExecutionError,
    ProviderExecutor,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FilenCliVersion {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl FilenCliVersion {
    pub const MINIMUM_SUPPORTED: Self = Self {
        major: 0,
        minor: 2,
        patch: 7,
    };

    /// Parses the first semantic version found in CLI output.
    ///
    /// # Errors
    ///
    /// Returns [`FilenCliError::UnrecognizedVersion`] when `output` contains no
    /// three-component numeric version.
    pub fn parse(output: &str) -> Result<Self, FilenCliError> {
        for candidate in output.split(|character: char| !(character.is_ascii_digit() || character == '.')) {
            let mut parts = candidate.split('.');
            let Some(major) = parts.next() else {
                continue;
            };
            let Some(minor) = parts.next() else {
                continue;
            };
            let Some(patch) = parts.next() else {
                continue;
            };
            if parts.next().is_some() || major.is_empty() || minor.is_empty() || patch.is_empty() {
                continue;
            }
            let Ok(major) = major.parse::<u64>() else {
                continue;
            };
            let Ok(minor) = minor.parse::<u64>() else {
                continue;
            };
            let Ok(patch) = patch.parse::<u64>() else {
                continue;
            };
            return Ok(Self { major, minor, patch });
        }
        Err(FilenCliError::UnrecognizedVersion(output.to_owned()))
    }

    /// Verifies that this version satisfies the minimum supported version.
    ///
    /// # Errors
    ///
    /// Returns [`FilenCliError::UnsupportedVersion`] when this version predates
    /// [`Self::MINIMUM_SUPPORTED`].
    pub fn ensure_supported(self) -> Result<(), FilenCliError> {
        if self < Self::MINIMUM_SUPPORTED {
            Err(FilenCliError::UnsupportedVersion {
                found: self,
                minimum: Self::MINIMUM_SUPPORTED,
            })
        } else {
            Ok(())
        }
    }
}

impl PartialOrd for FilenCliVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for FilenCliVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "type", content = "path")]
pub enum FilenCliAuthentication {
    DefaultProfile,
    AuthConfigFile(PathBuf),
}

impl FilenCliAuthentication {
    fn validate(&self) -> Result<(), FilenCliError> {
        match self {
            Self::DefaultProfile => Ok(()),
            Self::AuthConfigFile(path) => validate_absolute_local_path(path, "auth config"),
        }
    }

    fn append_arguments(&self, arguments: &mut Vec<String>) {
        if let Self::AuthConfigFile(path) = self {
            arguments.push("--auth-config-path".to_owned());
            arguments.push(path.to_string_lossy().into_owned());
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FilenCliAccount {
    pub account_id: String,
    pub executable_path: PathBuf,
    pub config_dir: Option<PathBuf>,
    pub authentication: FilenCliAuthentication,
}

impl FilenCliAccount {
    /// Creates and validates a Filen CLI account configuration.
    ///
    /// # Errors
    ///
    /// Returns an error when the account identifier is empty or an executable,
    /// configuration, or authentication path is not absolute and valid.
    pub fn new(
        account_id: impl Into<String>,
        executable_path: PathBuf,
        config_dir: Option<PathBuf>,
        authentication: FilenCliAuthentication,
    ) -> Result<Self, FilenCliError> {
        let account = Self {
            account_id: account_id.into(),
            executable_path,
            config_dir,
            authentication,
        };
        account.validate()?;
        Ok(account)
    }

    /// Validates this Filen CLI account configuration.
    ///
    /// # Errors
    ///
    /// Returns an error when the account identifier is empty or a configured
    /// local path is not absolute and valid.
    pub fn validate(&self) -> Result<(), FilenCliError> {
        if self.account_id.trim().is_empty() {
            return Err(FilenCliError::EmptyAccountId);
        }
        validate_absolute_local_path(&self.executable_path, "executable")?;
        if let Some(config_dir) = &self.config_dir {
            validate_absolute_local_path(config_dir, "config directory")?;
        }
        self.authentication.validate()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FilenCliCommandPlan {
    pub executable_path: PathBuf,
    pub arguments: Vec<String>,
    pub account_id: String,
}

impl FilenCliCommandPlan {
    #[must_use]
    pub fn contains_raw_credentials(&self) -> bool {
        self.arguments.iter().any(|argument| {
            matches!(
                argument.as_str(),
                "--email" | "-e" | "--password" | "-p" | "--two-factor-code" | "-t"
            ) || argument.starts_with("--email=")
                || argument.starts_with("-e=")
                || argument.starts_with("--password=")
                || argument.starts_with("-p=")
                || argument.starts_with("--two-factor-code=")
                || argument.starts_with("-t=")
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FilenCliUploadPlan {
    pub command: FilenCliCommandPlan,
    pub local_path: PathBuf,
    pub cloud_path: String,
    pub expected_size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FilenCliDeletePlan {
    pub command: FilenCliCommandPlan,
    pub cloud_path: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FilenCliRunnerOptions {
    pub timeout_ms: u64,
    pub poll_interval_ms: u64,
    pub maximum_stdout_bytes: usize,
    pub maximum_stderr_bytes: usize,
}

impl Default for FilenCliRunnerOptions {
    fn default() -> Self {
        Self {
            timeout_ms: 10 * 60 * 1_000,
            poll_interval_ms: 25,
            maximum_stdout_bytes: 1024 * 1024,
            maximum_stderr_bytes: 256 * 1024,
        }
    }
}

impl FilenCliRunnerOptions {
    /// Validates runner timeouts, polling, and output limits.
    ///
    /// # Errors
    ///
    /// Returns [`FilenCliRunnerError::InvalidOptions`] when a limit is zero or
    /// the polling interval exceeds the timeout.
    pub const fn validate(self) -> Result<Self, FilenCliRunnerError> {
        if self.timeout_ms == 0
            || self.poll_interval_ms == 0
            || self.poll_interval_ms > self.timeout_ms
            || self.maximum_stdout_bytes == 0
            || self.maximum_stderr_bytes == 0
        {
            return Err(FilenCliRunnerError::InvalidOptions);
        }
        Ok(self)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FilenCliRunOutput {
    pub exit_code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    pub elapsed_ms: u64,
}

impl FilenCliRunOutput {
    #[must_use]
    pub fn success(&self) -> bool {
        self.exit_code == Some(0)
    }

    #[must_use]
    pub fn combined_text(&self) -> String {
        let mut text = String::from_utf8_lossy(&self.stdout).into_owned();
        if !self.stderr.is_empty() {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&String::from_utf8_lossy(&self.stderr));
        }
        text
    }
}

#[derive(Debug, Clone)]
pub struct FilenCliRunner {
    options: FilenCliRunnerOptions,
}

impl FilenCliRunner {
    /// Creates a runner with validated execution options.
    ///
    /// # Errors
    ///
    /// Returns [`FilenCliRunnerError::InvalidOptions`] when `options` is
    /// internally inconsistent.
    pub fn new(options: FilenCliRunnerOptions) -> Result<Self, FilenCliRunnerError> {
        Ok(Self {
            options: options.validate()?,
        })
    }

    #[must_use]
    pub const fn options(&self) -> FilenCliRunnerOptions {
        self.options
    }

    /// Executes a credential-safe Filen CLI command plan.
    ///
    /// # Errors
    ///
    /// Returns an error when the plan is invalid, execution is cancelled or
    /// times out, the process cannot be started or terminated, or its output
    /// cannot be captured.
    pub fn run(
        &self,
        plan: &FilenCliCommandPlan,
        cancellation: &CancellationToken,
    ) -> Result<FilenCliRunOutput, FilenCliRunnerError> {
        validate_absolute_local_path(&plan.executable_path, "executable")
            .map_err(|error| FilenCliRunnerError::InvalidPlan(error.to_string()))?;
        if plan.contains_raw_credentials() {
            return Err(FilenCliRunnerError::InvalidPlan(
                "raw credential argument rejected".to_owned(),
            ));
        }
        if cancellation.is_cancelled() {
            return Err(FilenCliRunnerError::Cancelled);
        }

        let mut child = Command::new(&plan.executable_path)
            .args(&plan.arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|source| FilenCliRunnerError::Spawn {
                path: plan.executable_path.clone(),
                source,
            })?;
        let stdout = child
            .stdout
            .take()
            .ok_or(FilenCliRunnerError::MissingPipe("stdout"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or(FilenCliRunnerError::MissingPipe("stderr"))?;
        let stdout_limit = self.options.maximum_stdout_bytes;
        let stderr_limit = self.options.maximum_stderr_bytes;
        let stdout_reader = std::thread::spawn(move || read_bounded(stdout, stdout_limit));
        let stderr_reader = std::thread::spawn(move || read_bounded(stderr, stderr_limit));

        let started = Instant::now();
        let timeout = Duration::from_millis(self.options.timeout_ms);
        let poll_interval = Duration::from_millis(self.options.poll_interval_ms);
        let status = loop {
            if cancellation.is_cancelled() {
                terminate_child(&mut child)?;
                join_capture(stdout_reader, "stdout")?;
                join_capture(stderr_reader, "stderr")?;
                return Err(FilenCliRunnerError::Cancelled);
            }
            if started.elapsed() >= timeout {
                terminate_child(&mut child)?;
                join_capture(stdout_reader, "stdout")?;
                join_capture(stderr_reader, "stderr")?;
                return Err(FilenCliRunnerError::Timeout {
                    timeout_ms: self.options.timeout_ms,
                });
            }
            match child.try_wait().map_err(FilenCliRunnerError::Wait)? {
                Some(status) => break status,
                None => std::thread::sleep(poll_interval),
            }
        };

        let stdout = join_capture(stdout_reader, "stdout")?;
        let stderr = join_capture(stderr_reader, "stderr")?;
        let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        Ok(FilenCliRunOutput {
            exit_code: status.code(),
            stdout: stdout.bytes,
            stderr: stderr.bytes,
            stdout_truncated: stdout.truncated,
            stderr_truncated: stderr.truncated,
            elapsed_ms,
        })
    }
}

#[derive(Debug)]
struct BoundedCapture {
    bytes: Vec<u8>,
    truncated: bool,
}

fn read_bounded(mut reader: impl Read, maximum_bytes: usize) -> Result<BoundedCapture, io::Error> {
    let mut bytes = Vec::with_capacity(maximum_bytes.min(64 * 1024));
    let mut buffer = [0_u8; 8 * 1024];
    let mut truncated = false;
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        let remaining = maximum_bytes.saturating_sub(bytes.len());
        let keep = remaining.min(read);
        bytes.extend_from_slice(&buffer[..keep]);
        truncated |= keep < read;
    }
    Ok(BoundedCapture { bytes, truncated })
}

fn join_capture(
    reader: std::thread::JoinHandle<Result<BoundedCapture, io::Error>>,
    stream: &'static str,
) -> Result<BoundedCapture, FilenCliRunnerError> {
    reader
        .join()
        .map_err(|_| FilenCliRunnerError::ReaderPanicked(stream))?
        .map_err(|source| FilenCliRunnerError::Read { stream, source })
}

fn terminate_child(child: &mut std::process::Child) -> Result<ExitStatus, FilenCliRunnerError> {
    match child.kill() {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => {}
        Err(source) => return Err(FilenCliRunnerError::Kill(source)),
    }
    child.wait().map_err(FilenCliRunnerError::Wait)
}

#[derive(Debug, Clone)]
pub struct FilenCliProvider {
    account: FilenCliAccount,
}

pub struct FilenCliExecutor {
    provider: FilenCliProvider,
    runner: FilenCliRunner,
    validated_version: Mutex<Option<FilenCliVersion>>,
}

impl FilenCliExecutor {
    /// Combines a validated provider and process runner.
    ///
    /// # Errors
    ///
    /// Returns [`FilenCliRunnerError::InvalidPlan`] when the provider account
    /// configuration is invalid.
    pub fn new(provider: FilenCliProvider, runner: FilenCliRunner) -> Result<Self, FilenCliRunnerError> {
        provider
            .account()
            .validate()
            .map_err(|error| FilenCliRunnerError::InvalidPlan(error.to_string()))?;
        Ok(Self {
            provider,
            runner,
            validated_version: Mutex::new(None),
        })
    }

    fn ensure_supported_version(
        &self,
        cancellation: &CancellationToken,
    ) -> Result<FilenCliVersion, ProviderExecutionError> {
        let cached = self
            .validated_version
            .lock()
            .map_err(|_| ProviderExecutionError::fatal("Filen version cache is poisoned"))?;
        if let Some(version) = *cached {
            return Ok(version);
        }
        drop(cached);

        let output = self
            .runner
            .run(&self.provider.plan_version_probe(), cancellation)
            .map_err(|error| map_runner_execution_error(&error))?;
        if !output.success() {
            return Err(nonzero_execution_error(&output));
        }
        if output.stdout_truncated || output.stderr_truncated {
            return Err(ProviderExecutionError::fatal(
                "Filen version output exceeded the configured limit",
            ));
        }
        let version = FilenCliVersion::parse(&output.combined_text())
            .and_then(|version| {
                version.ensure_supported()?;
                Ok(version)
            })
            .map_err(|error| ProviderExecutionError::fatal(error.to_string()))?;
        let mut cached = self
            .validated_version
            .lock()
            .map_err(|_| ProviderExecutionError::fatal("Filen version cache is poisoned"))?;
        *cached = Some(version);
        drop(cached);
        Ok(version)
    }
}

impl FilenCliProvider {
    /// Creates a provider from a validated Filen CLI account.
    ///
    /// # Errors
    ///
    /// Returns an error when `account` is invalid.
    pub fn new(account: FilenCliAccount) -> Result<Self, FilenCliError> {
        account.validate()?;
        Ok(Self { account })
    }

    #[must_use]
    pub const fn account(&self) -> &FilenCliAccount {
        &self.account
    }

    #[must_use]
    pub fn plan_version_probe(&self) -> FilenCliCommandPlan {
        FilenCliCommandPlan {
            executable_path: self.account.executable_path.clone(),
            arguments: vec!["--skip-update".to_owned(), "--version".to_owned()],
            account_id: self.account.account_id.clone(),
        }
    }

    /// Builds a deterministic, credential-safe upload plan.
    ///
    /// # Errors
    ///
    /// Returns an error when the artifact or destination is invalid, the source
    /// path is not absolute, the artifact is empty, the conflict policy is not
    /// deterministic rename, or raw credentials would enter the command.
    pub fn plan_upload(&self, request: &UploadRequest) -> Result<FilenCliUploadPlan, FilenCliError> {
        if request.artifact.size_bytes == 0 {
            return Err(FilenCliError::EmptyArtifact);
        }
        validate_absolute_local_path(&request.artifact.local_path, "upload source")?;
        validate_file_name(&request.artifact.file_name)?;
        if request.conflict_policy != ConflictPolicy::Rename {
            return Err(FilenCliError::UnsupportedConflictPolicy(request.conflict_policy));
        }
        let folder = portable_cloud_folder(&request.remote_folder)?;
        let file_name =
            deterministic_renamed_file_name(&request.artifact.file_name, &request.artifact.id.to_string())?;
        let cloud_path = if folder == "/" {
            format!("/{file_name}")
        } else {
            format!("{folder}/{file_name}")
        };
        let mut arguments = self.common_arguments();
        arguments.push("upload".to_owned());
        arguments.push(request.artifact.local_path.to_string_lossy().into_owned());
        arguments.push(cloud_path.clone());
        let command = FilenCliCommandPlan {
            executable_path: self.account.executable_path.clone(),
            arguments,
            account_id: self.account.account_id.clone(),
        };
        if command.contains_raw_credentials() {
            return Err(FilenCliError::RawCredentialArgument);
        }
        Ok(FilenCliUploadPlan {
            command,
            local_path: request.artifact.local_path.clone(),
            cloud_path,
            expected_size: request.artifact.size_bytes,
        })
    }

    /// Converts a completed upload plan into a remote object.
    ///
    /// # Errors
    ///
    /// Returns an error when the plan does not belong to this account, contains
    /// an invalid source or cloud path, or describes an empty artifact.
    pub fn complete_upload(&self, plan: &FilenCliUploadPlan) -> Result<RemoteObject, FilenCliError> {
        self.ensure_command_belongs_to_account(&plan.command)?;
        validate_absolute_local_path(&plan.local_path, "upload source")?;
        if plan.expected_size == 0 {
            return Err(FilenCliError::EmptyArtifact);
        }
        let cloud_path = validate_cloud_path(&plan.cloud_path)?;
        let mut expected_arguments = self.common_arguments();
        expected_arguments.push("upload".to_owned());
        expected_arguments.push(plan.local_path.to_string_lossy().into_owned());
        expected_arguments.push(cloud_path.clone());
        if plan.command.arguments != expected_arguments {
            return Err(FilenCliError::PlanDoesNotBelongToAccount);
        }
        Ok(RemoteObject {
            provider_id: self.id().to_owned(),
            remote_id: cloud_path.clone(),
            remote_path: cloud_path,
            size_bytes: plan.expected_size,
        })
    }

    /// Builds a command plan for deleting a remote Filen object.
    ///
    /// # Errors
    ///
    /// Returns an error when the object belongs to another provider or its
    /// cloud path is invalid.
    pub fn plan_delete_remote(&self, object: &RemoteObject) -> Result<FilenCliDeletePlan, FilenCliError> {
        ensure_provider(object, self.id())?;
        let cloud_path = validate_cloud_path(&object.remote_path)?;
        let mut arguments = self.common_arguments();
        arguments.push("rm".to_owned());
        arguments.push(cloud_path.clone());
        let command = FilenCliCommandPlan {
            executable_path: self.account.executable_path.clone(),
            arguments,
            account_id: self.account.account_id.clone(),
        };
        Ok(FilenCliDeletePlan { command, cloud_path })
    }

    fn common_arguments(&self) -> Vec<String> {
        let mut arguments = vec![
            "--skip-update".to_owned(),
            "--quiet".to_owned(),
            "--json".to_owned(),
        ];
        if let Some(config_dir) = &self.account.config_dir {
            arguments.push("--config-dir".to_owned());
            arguments.push(config_dir.to_string_lossy().into_owned());
        }
        self.account.authentication.append_arguments(&mut arguments);
        arguments
    }

    fn ensure_command_belongs_to_account(&self, command: &FilenCliCommandPlan) -> Result<(), FilenCliError> {
        if command.account_id != self.account.account_id
            || command.executable_path != self.account.executable_path
            || command.contains_raw_credentials()
        {
            return Err(FilenCliError::PlanDoesNotBelongToAccount);
        }
        Ok(())
    }
}

impl DeliveryProvider for FilenCliProvider {
    fn id(&self) -> &'static str {
        "filen-cli"
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            upload: true,
            delete_remote: true,
            share_link: false,
            direct_file_url: false,
            password_link: false,
            expiring_link: false,
            maximum_downloads: false,
            client_side_encryption: true,
            remote_folders: true,
        }
    }
}

impl DeliveryProvider for FilenCliExecutor {
    fn id(&self) -> &'static str {
        self.provider.id()
    }

    fn capabilities(&self) -> ProviderCapabilities {
        self.provider.capabilities()
    }
}

impl ProviderExecutor for FilenCliExecutor {
    fn upload(
        &self,
        job_id: uuid::Uuid,
        request: &UploadRequest,
        control: &ExecutionControl<'_>,
    ) -> Result<RemoteObject, ProviderExecutionError> {
        control.check_cancelled()?;
        self.ensure_supported_version(control.cancellation)?;
        let plan = self
            .provider
            .plan_upload(request)
            .map_err(|error| ProviderExecutionError::fatal(error.to_string()))?;
        control.progress.report(DeliveryProgress {
            job_id,
            artifact_id: Some(request.artifact.id),
            stage: ProgressStage::Uploading,
            completed_bytes: 0,
            total_bytes: request.artifact.size_bytes,
        });
        let output = self
            .runner
            .run(&plan.command, control.cancellation)
            .map_err(|error| map_runner_execution_error(&error))?;
        if !output.success() {
            return Err(nonzero_execution_error(&output));
        }
        if output.stdout_truncated || output.stderr_truncated {
            return Err(ProviderExecutionError::fatal(
                "Filen CLI output exceeded the configured safety limit",
            ));
        }
        let object = self
            .provider
            .complete_upload(&plan)
            .map_err(|error| ProviderExecutionError::fatal(error.to_string()))?;
        control.progress.report(DeliveryProgress {
            job_id,
            artifact_id: Some(request.artifact.id),
            stage: ProgressStage::Uploading,
            completed_bytes: request.artifact.size_bytes,
            total_bytes: request.artifact.size_bytes,
        });
        Ok(object)
    }

    fn delete_remote(
        &self,
        object: &RemoteObject,
        control: &ExecutionControl<'_>,
    ) -> Result<bool, ProviderExecutionError> {
        control.check_cancelled()?;
        self.ensure_supported_version(control.cancellation)?;
        let plan = self
            .provider
            .plan_delete_remote(object)
            .map_err(|error| ProviderExecutionError::fatal(error.to_string()))?;
        let output = self
            .runner
            .run(&plan.command, control.cancellation)
            .map_err(|error| map_runner_execution_error(&error))?;
        if output.success() {
            Ok(true)
        } else {
            Err(nonzero_execution_error(&output))
        }
    }
}

fn map_runner_execution_error(error: &FilenCliRunnerError) -> ProviderExecutionError {
    let message = error.to_string();
    match error {
        FilenCliRunnerError::Cancelled => ProviderExecutionError::cancelled(),
        FilenCliRunnerError::Timeout { .. }
        | FilenCliRunnerError::Wait(_)
        | FilenCliRunnerError::Kill(_)
        | FilenCliRunnerError::Read { .. } => ProviderExecutionError::retryable(message),
        FilenCliRunnerError::Spawn { source, .. }
            if !matches!(
                source.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
            ) =>
        {
            ProviderExecutionError::retryable(message)
        }
        FilenCliRunnerError::InvalidOptions
        | FilenCliRunnerError::InvalidPlan(_)
        | FilenCliRunnerError::Spawn { .. }
        | FilenCliRunnerError::MissingPipe(_)
        | FilenCliRunnerError::ReaderPanicked(_) => ProviderExecutionError::fatal(message),
    }
}

fn nonzero_execution_error(output: &FilenCliRunOutput) -> ProviderExecutionError {
    let text = output.combined_text();
    let normalized = text.to_ascii_lowercase();
    let fatal = [
        "authentication",
        "unauthorized",
        "invalid credential",
        "not logged in",
        "permission denied",
        "invalid cloud path",
        "not found",
    ]
    .iter()
    .any(|marker| normalized.contains(marker));
    let message = if text.trim().is_empty() {
        format!("Filen CLI exited with status {:?}", output.exit_code)
    } else {
        format!(
            "Filen CLI exited with status {:?}: {}",
            output.exit_code,
            text.trim()
        )
    };
    if fatal {
        ProviderExecutionError::fatal(message)
    } else {
        ProviderExecutionError::retryable(message)
    }
}

fn deterministic_renamed_file_name(file_name: &str, stable_id: &str) -> Result<String, FilenCliError> {
    validate_file_name(file_name)?;
    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .ok_or_else(|| FilenCliError::InvalidFileName(file_name.to_owned()))?;
    let suffix = stable_id.replace('-', "");
    let extension = path.extension().and_then(|value| value.to_str());
    Ok(extension.map_or_else(
        || format!("{stem}--{suffix}"),
        |extension| format!("{stem}--{suffix}.{extension}"),
    ))
}

fn portable_cloud_folder(value: &str) -> Result<String, FilenCliError> {
    if value.chars().any(char::is_control) || value.contains('\\') {
        return Err(FilenCliError::InvalidCloudPath(value.to_owned()));
    }
    if value.is_empty() || value == "/" {
        return Ok("/".to_owned());
    }
    let trimmed = value.trim_matches('/');
    if trimmed.is_empty() {
        return Ok("/".to_owned());
    }
    let mut segments = Vec::new();
    for segment in trimmed.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(FilenCliError::InvalidCloudPath(value.to_owned()));
        }
        segments.push(segment);
    }
    Ok(format!("/{}", segments.join("/")))
}

fn validate_cloud_path(value: &str) -> Result<String, FilenCliError> {
    if !value.starts_with('/')
        || value == "/"
        || value.ends_with('/')
        || value.contains('\\')
        || value.chars().any(char::is_control)
    {
        return Err(FilenCliError::InvalidCloudPath(value.to_owned()));
    }
    for segment in value[1..].split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(FilenCliError::InvalidCloudPath(value.to_owned()));
        }
    }
    Ok(value.to_owned())
}

fn validate_file_name(value: &str) -> Result<(), FilenCliError> {
    if value.trim().is_empty()
        || value == "."
        || value == ".."
        || value.contains('/')
        || value.contains('\\')
        || value.chars().any(char::is_control)
    {
        return Err(FilenCliError::InvalidFileName(value.to_owned()));
    }
    Ok(())
}

fn validate_absolute_local_path(path: &Path, label: &'static str) -> Result<(), FilenCliError> {
    if !path.is_absolute() || path.as_os_str().is_empty() || path.to_string_lossy().contains('\0') {
        return Err(FilenCliError::InvalidLocalPath {
            label,
            path: path.to_path_buf(),
        });
    }
    Ok(())
}

fn ensure_provider(object: &RemoteObject, provider_id: &str) -> Result<(), FilenCliError> {
    if object.provider_id == provider_id {
        Ok(())
    } else {
        Err(FilenCliError::WrongProvider {
            expected: provider_id.to_owned(),
            actual: object.provider_id.clone(),
        })
    }
}

#[derive(Debug, Error)]
pub enum FilenCliError {
    #[error("Filen CLI account id must not be empty")]
    EmptyAccountId,
    #[error("invalid Filen CLI {label} path: {path}")]
    InvalidLocalPath { label: &'static str, path: PathBuf },
    #[error("unrecognized Filen CLI version output: {0}")]
    UnrecognizedVersion(String),
    #[error("Filen CLI {found:?} is unsupported; minimum supported version is {minimum:?}")]
    UnsupportedVersion {
        found: FilenCliVersion,
        minimum: FilenCliVersion,
    },
    #[error("zero-byte artifacts are not uploaded")]
    EmptyArtifact,
    #[error("invalid Filen artifact file name: {0}")]
    InvalidFileName(String),
    #[error("invalid Filen cloud path: {0}")]
    InvalidCloudPath(String),
    #[error("Filen CLI provider supports only deterministic rename uploads, not {0:?}")]
    UnsupportedConflictPolicy(ConflictPolicy),
    #[error("Filen CLI command contains a raw credential argument")]
    RawCredentialArgument,
    #[error("Filen CLI plan does not belong to this account")]
    PlanDoesNotBelongToAccount,
    #[error("Filen remote object belongs to {actual}, expected {expected}")]
    WrongProvider { expected: String, actual: String },
}

#[derive(Debug, Error)]
pub enum FilenCliRunnerError {
    #[error("invalid Filen CLI runner options")]
    InvalidOptions,
    #[error("invalid Filen CLI command plan: {0}")]
    InvalidPlan(String),
    #[error("failed to start Filen CLI at {path}: {source}")]
    Spawn {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("Filen CLI did not expose its {0} pipe")]
    MissingPipe(&'static str),
    #[error("Filen CLI {stream} reader failed: {source}")]
    Read {
        stream: &'static str,
        #[source]
        source: io::Error,
    },
    #[error("Filen CLI {0} reader thread panicked")]
    ReaderPanicked(&'static str),
    #[error("waiting for Filen CLI failed: {0}")]
    Wait(#[source] io::Error),
    #[error("terminating Filen CLI failed: {0}")]
    Kill(#[source] io::Error),
    #[error("Filen CLI exceeded its {timeout_ms} ms execution timeout")]
    Timeout { timeout_ms: u64 },
    #[error("Filen CLI execution was cancelled")]
    Cancelled,
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use atlas_delivery_core::{
        ArtifactKind, ConflictPolicy, DeliveryArtifact, DeliveryProvider, UploadRequest,
    };
    use uuid::Uuid;

    use atlas_delivery_runtime::CancellationToken;

    use super::{
        FilenCliAccount, FilenCliAuthentication, FilenCliCommandPlan, FilenCliError, FilenCliProvider,
        FilenCliRunner, FilenCliRunnerError, FilenCliRunnerOptions, FilenCliVersion,
    };

    #[cfg(target_os = "windows")]
    fn absolute_path(value: &str) -> PathBuf {
        PathBuf::from(format!(r"C:\AtlasTests\{value}"))
    }

    #[cfg(not(target_os = "windows"))]
    fn absolute_path(value: &str) -> PathBuf {
        PathBuf::from(format!("/tmp/atlas-tests/{value}"))
    }

    fn provider() -> Result<FilenCliProvider, FilenCliError> {
        FilenCliProvider::new(FilenCliAccount::new(
            "filen-main",
            absolute_path("filen"),
            Some(absolute_path("config")),
            FilenCliAuthentication::DefaultProfile,
        )?)
    }

    fn request(policy: ConflictPolicy) -> UploadRequest {
        UploadRequest {
            artifact: DeliveryArtifact {
                id: Uuid::from_u128(0x85e6_a25b_bb76_4d65_888b_0cfb_1bcc_370b),
                kind: ArtifactKind::MasterHdr,
                local_path: absolute_path("capture.avif"),
                file_name: "capture.avif".to_owned(),
                content_type: "image/avif".to_owned(),
                size_bytes: 8_192,
            },
            remote_folder: "Screenshots/HDR/2026/08".to_owned(),
            conflict_policy: policy,
        }
    }

    #[test]
    fn current_cli_version_is_supported() -> Result<(), FilenCliError> {
        let version = FilenCliVersion::parse("Welcome to Filen CLI v0.2.7!")?;
        assert_eq!(version, FilenCliVersion::MINIMUM_SUPPORTED);
        version.ensure_supported()
    }

    #[test]
    fn upload_plan_disables_updates_and_avoids_credentials() -> Result<(), FilenCliError> {
        let provider = provider()?;
        let plan = provider.plan_upload(&request(ConflictPolicy::Rename))?;
        assert_eq!(plan.command.arguments[0], "--skip-update");
        assert!(plan.command.arguments.contains(&"--json".to_owned()));
        assert!(plan.command.arguments.contains(&"upload".to_owned()));
        assert!(!plan.command.contains_raw_credentials());
        assert!(plan.cloud_path.contains("85e6a25bbb764d65888b0cfb1bcc370b"));
        Ok(())
    }

    #[test]
    fn destructive_or_racy_conflict_policies_are_rejected() -> Result<(), FilenCliError> {
        let provider = provider()?;
        assert!(matches!(
            provider.plan_upload(&request(ConflictPolicy::Replace)),
            Err(FilenCliError::UnsupportedConflictPolicy(ConflictPolicy::Replace))
        ));
        assert!(matches!(
            provider.plan_upload(&request(ConflictPolicy::Fail)),
            Err(FilenCliError::UnsupportedConflictPolicy(ConflictPolicy::Fail))
        ));
        Ok(())
    }

    #[test]
    fn runner_rejects_invalid_options_and_pre_cancelled_work() -> Result<(), Box<dyn std::error::Error>> {
        assert!(matches!(
            FilenCliRunner::new(FilenCliRunnerOptions {
                timeout_ms: 0,
                ..FilenCliRunnerOptions::default()
            }),
            Err(FilenCliRunnerError::InvalidOptions)
        ));
        let runner = FilenCliRunner::new(FilenCliRunnerOptions::default())?;
        let cancellation = CancellationToken::default();
        cancellation.cancel();
        let plan = FilenCliCommandPlan {
            executable_path: absolute_path("missing-filen"),
            arguments: vec!["--version".to_owned()],
            account_id: "filen-main".to_owned(),
        };
        assert!(matches!(
            runner.run(&plan, &cancellation),
            Err(FilenCliRunnerError::Cancelled)
        ));
        Ok(())
    }

    #[test]
    fn runner_rejects_raw_credentials_before_process_spawn() -> Result<(), Box<dyn std::error::Error>> {
        let runner = FilenCliRunner::new(FilenCliRunnerOptions::default())?;
        let plan = FilenCliCommandPlan {
            executable_path: absolute_path("missing-filen"),
            arguments: vec!["--password=secret".to_owned()],
            account_id: "filen-main".to_owned(),
        };
        assert!(matches!(
            runner.run(&plan, &CancellationToken::default()),
            Err(FilenCliRunnerError::InvalidPlan(_))
        ));
        Ok(())
    }

    #[test]
    fn capabilities_are_private_archive_only() -> Result<(), FilenCliError> {
        let capabilities = provider()?.capabilities();
        assert!(capabilities.upload);
        assert!(capabilities.client_side_encryption);
        assert!(!capabilities.share_link);
        assert!(!capabilities.direct_file_url);
        Ok(())
    }
}
