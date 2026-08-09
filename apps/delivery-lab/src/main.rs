use std::env;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use atlas_delivery_core::{
    ArtifactKind, ArtifactSet, ConflictPolicy, DeliveryArtifact, DeliveryDestination, DeliveryJob,
    DeliveryJobState, ShareOptions,
};
use atlas_delivery_queue::DeliveryQueue;
use atlas_delivery_runtime::{
    CancellationToken, DeliveryRuntime, ExecutionControl, NoopProgressSink, ProviderRegistry, RetryPolicy,
};
use atlas_provider_local_folder::LocalFolderProvider;
use tempfile::TempDir;
use uuid::Uuid;

fn main() -> Result<()> {
    let arguments = env::args().skip(1).collect::<Vec<_>>();
    let Some(command) = arguments.first().map(String::as_str) else {
        print_usage();
        return Ok(());
    };

    match command {
        "smoke-local" => smoke_local(arguments.get(1).map(PathBuf::from)),
        "run-local" => {
            let queue_path = required_path(&arguments, 1, "queue path")?;
            let provider_root = required_path(&arguments, 2, "provider root")?;
            run_local(&queue_path, &provider_root)
        }
        "inspect" => {
            let queue_path = required_path(&arguments, 1, "queue path")?;
            inspect(&queue_path)
        }
        "recover" => {
            let queue_path = required_path(&arguments, 1, "queue path")?;
            recover(&queue_path)
        }
        "help" | "--help" | "-h" => {
            print_usage();
            Ok(())
        }
        other => bail!("unknown delivery-lab command: {other}"),
    }
}

fn smoke_local(destination_root: Option<PathBuf>) -> Result<()> {
    let workspace = TempDir::new().context("create delivery smoke workspace")?;
    let source = workspace.path().join("capture.png");
    std::fs::write(&source, b"atlas delivery smoke")
        .with_context(|| format!("write smoke artifact {}", source.display()))?;

    let destination_guard = if destination_root.is_none() {
        Some(TempDir::new().context("create smoke provider root")?)
    } else {
        None
    };
    let destination = destination_root
        .or_else(|| {
            destination_guard
                .as_ref()
                .map(|temporary| temporary.path().to_path_buf())
        })
        .context("resolve smoke provider root")?;
    let queue_path = workspace.path().join("delivery.sqlite3");
    let queue = DeliveryQueue::open(&queue_path)?;
    let job = smoke_job(source, now_ms()?);
    let job_id = job.id;
    queue.enqueue(job)?;

    let mut runtime = runtime(queue, &destination)?;
    let cancellation = CancellationToken::default();
    let progress = NoopProgressSink;
    let outcome = runtime.run_once(
        now_ms()?,
        &ExecutionControl {
            cancellation: &cancellation,
            progress: &progress,
        },
    )?;
    let persisted = runtime
        .queue()
        .get(job_id)?
        .context("smoke job disappeared from queue")?;
    let report = serde_json::json!({
        "queuePath": queue_path,
        "providerRoot": destination,
        "outcome": outcome,
        "persistedState": persisted.job.state,
        "remoteObjects": runtime.queue().remote_objects_for_job(job_id)?,
        "quickCheck": runtime.queue().quick_check()?,
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

fn run_local(queue_path: &Path, provider_root: &Path) -> Result<()> {
    let queue = DeliveryQueue::open(queue_path)?;
    let mut runtime = runtime(queue, provider_root)?;
    let recovered = runtime.recover_interrupted(now_ms()?)?;
    let cancellation = CancellationToken::default();
    let progress = NoopProgressSink;
    let outcome = runtime.run_once(
        now_ms()?,
        &ExecutionControl {
            cancellation: &cancellation,
            progress: &progress,
        },
    )?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "recovered": recovered,
            "outcome": outcome,
            "quickCheck": runtime.queue().quick_check()?,
        }))?
    );
    Ok(())
}

fn inspect(queue_path: &Path) -> Result<()> {
    let queue = DeliveryQueue::open(queue_path)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "jobs": queue.list(1_000)?,
            "quickCheck": queue.quick_check()?,
        }))?
    );
    Ok(())
}

fn recover(queue_path: &Path) -> Result<()> {
    let mut queue = DeliveryQueue::open(queue_path)?;
    let recovered = queue.recover_interrupted(now_ms()?)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "recovered": recovered,
            "jobs": queue.list(1_000)?,
            "quickCheck": queue.quick_check()?,
        }))?
    );
    Ok(())
}

fn runtime(queue: DeliveryQueue, provider_root: &Path) -> Result<DeliveryRuntime> {
    let provider = Arc::new(LocalFolderProvider::new(provider_root)?);
    let mut registry = ProviderRegistry::default();
    registry.register(provider)?;
    let runtime = DeliveryRuntime::new(queue, registry, RetryPolicy::default())?;
    Ok(runtime)
}

fn smoke_job(source: PathBuf, created_at_ms: i64) -> DeliveryJob {
    let artifact = DeliveryArtifact {
        id: Uuid::new_v4(),
        kind: ArtifactKind::PreviewSdr,
        local_path: source,
        file_name: "capture.png".to_owned(),
        content_type: "image/png".to_owned(),
        size_bytes: 20,
    };
    DeliveryJob {
        id: Uuid::new_v4(),
        provider_id: "local-folder".to_owned(),
        artifact_set: ArtifactSet {
            preview_sdr: Some(artifact),
            master_hdr: None,
            editable_project: None,
        },
        destination: DeliveryDestination {
            remote_folder: "Screenshots/Smoke".to_owned(),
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

fn required_path(arguments: &[String], index: usize, label: &str) -> Result<PathBuf> {
    arguments
        .get(index)
        .map(PathBuf::from)
        .with_context(|| format!("missing {label}"))
}

fn now_ms() -> Result<i64> {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("system clock is before the Unix epoch")?;
    i64::try_from(duration.as_millis()).context("current timestamp exceeds i64")
}

fn print_usage() {
    eprintln!(
        "Atlas delivery lab\n\n\
         Commands:\n\
           smoke-local [provider-root]\n\
           run-local <queue.sqlite3> <provider-root>\n\
           inspect <queue.sqlite3>\n\
           recover <queue.sqlite3>"
    );
}
