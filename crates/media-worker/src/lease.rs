use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use atlas_media_protocol::{BufferLease, LeaseTransport};
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum LeaseError {
    #[error("lease I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("lease payload is too large for the protocol")]
    PayloadTooLarge,
    #[error("binary lease transport is unavailable")]
    Transport(#[from] atlas_media_protocol::lease_transport::TransportError),
}

#[cfg(test)]
struct FileIoHook(std::sync::Arc<dyn Fn(&'static str) + Send + Sync>);
#[cfg(test)]
impl std::fmt::Debug for FileIoHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FileIoHook")
    }
}

#[derive(Debug)]
pub struct LeaseManager {
    root: PathBuf,
    active: HashMap<Uuid, PathBuf>,
    #[cfg(test)]
    io_hook: Option<FileIoHook>,
}

impl LeaseManager {
    /// Creates a file-backed lease manager rooted at `root`.
    ///
    /// # Errors
    ///
    /// Returns [`LeaseError`] when the lease directory cannot be created.
    pub fn new(root: PathBuf) -> Result<Self, LeaseError> {
        fs::create_dir_all(&root)?;
        Ok(Self {
            root,
            active: HashMap::new(),
            #[cfg(test)]
            io_hook: None,
        })
    }

    /// Atomically publishes bytes as a protocol buffer lease.
    ///
    /// # Errors
    ///
    /// Returns an error when the payload length exceeds the protocol range or the temporary lease
    /// file cannot be written or renamed.
    pub fn publish(&mut self, bytes: &[u8]) -> Result<BufferLease, LeaseError> {
        self.publish_interruptible(
            Uuid::new_v4(),
            bytes,
            &std::sync::atomic::AtomicBool::new(false),
            &std::sync::atomic::AtomicBool::new(false),
        )
    }

    fn publish_interruptible(
        &mut self,
        lease_id: Uuid,
        bytes: &[u8],
        cancel: &std::sync::atomic::AtomicBool,
        closed: &std::sync::atomic::AtomicBool,
    ) -> Result<BufferLease, LeaseError> {
        use std::sync::atomic::Ordering;
        let final_path = self.root.join(format!("{lease_id}.rgba"));
        let temporary_path = self.root.join(format!(".{lease_id}.tmp"));
        let byte_len = u64::try_from(bytes.len()).map_err(|_| LeaseError::PayloadTooLarge)?;
        let result = (|| {
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temporary_path)?;
            for chunk in bytes.chunks(64 * 1024) {
                if cancel.load(Ordering::Acquire) || closed.load(Ordering::Acquire) {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::Interrupted,
                        "file publication cancelled",
                    ));
                }
                #[cfg(test)]
                if let Some(hook) = &self.io_hook {
                    (hook.0)("write");
                }
                file.write_all(chunk)?;
            }
            drop(file);
            fs::rename(&temporary_path, &final_path)?;
            #[cfg(test)]
            if let Some(hook) = &self.io_hook {
                (hook.0)("renamed");
            }
            if cancel.load(Ordering::Acquire) || closed.load(Ordering::Acquire) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "file publication cancelled",
                ));
            }
            Ok(())
        })();
        if let Err(error) = result {
            remove_if_exists(&temporary_path)?;
            remove_if_exists(&final_path)?;
            return Err(error.into());
        }
        self.active.insert(lease_id, final_path.clone());
        Ok(BufferLease {
            lease_id,
            byte_len,
            mapping_name: final_path.to_string_lossy().into_owned(),
            transport: LeaseTransport::File,
        })
    }

    /// Releases and removes an active lease.
    ///
    /// # Errors
    ///
    /// Returns [`LeaseError`] when the backing file cannot be removed.
    pub fn release(&mut self, lease_id: Uuid) -> Result<bool, LeaseError> {
        let Some(path) = self.active.remove(&lease_id) else {
            return Ok(false);
        };
        #[cfg(test)]
        if let Some(hook) = &self.io_hook {
            (hook.0)("release");
        }
        remove_if_exists(&path)?;
        Ok(true)
    }

    /// Releases every active lease owned by this manager.
    ///
    /// # Errors
    ///
    /// Returns [`LeaseError`] when a backing file cannot be removed.
    pub fn cleanup_all(&mut self) -> Result<(), LeaseError> {
        let paths = self.active.drain().map(|(_, path)| path).collect::<Vec<_>>();
        for path in paths {
            remove_if_exists(&path)?;
        }
        Ok(())
    }

    #[must_use]
    pub fn active_count(&self) -> usize {
        self.active.len()
    }
}

fn remove_if_exists(path: &Path) -> Result<(), std::io::Error> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

type Wake = std::sync::Arc<dyn Fn() + Send + Sync>;

pub enum FilePayload {
    Preview(crate::codec::DecodedPreview),
    Animation(crate::codec::DecodedAnimation),
}

enum FileCommand {
    Publish {
        job_id: Uuid,
        asset_id: Uuid,
        grant: Option<atlas_media_protocol::lease_transport::LeaseGrant>,
        payload: Box<FilePayload>,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
        started_us: u64,
    },
    Release {
        lease_id: Uuid,
        cancelled_job: Option<Uuid>,
    },
}

pub struct FilePublished {
    pub job_id: Uuid,
    pub asset_id: Uuid,
    pub lease_id: Uuid,
    pub started_us: u64,
    pub result: Result<Option<atlas_media_protocol::MediaJobResult>, ()>,
}

pub enum FileCompletion {
    Published(Box<FilePublished>),
    Released {
        lease_id: Uuid,
        cancelled_job: Option<Uuid>,
    },
}

pub struct FilePublisher {
    sender: std::sync::mpsc::SyncSender<FileCommand>,
    completed: std::sync::mpsc::Receiver<FileCompletion>,
    closed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    wake: std::sync::Arc<std::sync::Mutex<Option<Wake>>>,
}

impl FilePublisher {
    pub fn new(root: PathBuf) -> Result<Self, LeaseError> {
        Ok(Self::start(LeaseManager::new(root)?))
    }

    #[cfg(test)]
    pub(crate) fn with_io_hook(
        root: PathBuf,
        hook: std::sync::Arc<dyn Fn(&'static str) + Send + Sync>,
    ) -> Result<Self, LeaseError> {
        let mut manager = LeaseManager::new(root)?;
        manager.io_hook = Some(FileIoHook(hook));
        Ok(Self::start(manager))
    }

    fn start(mut manager: LeaseManager) -> Self {
        let (sender, requests) = std::sync::mpsc::sync_channel(1024);
        let (results, completed) = std::sync::mpsc::channel();
        let closed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer_closed = std::sync::Arc::clone(&closed);
        let wake: std::sync::Arc<std::sync::Mutex<Option<Wake>>> = std::sync::Arc::default();
        let writer_wake = std::sync::Arc::clone(&wake);
        std::thread::spawn(move || {
            use std::sync::atomic::Ordering;
            while let Ok(command) = requests.recv() {
                if writer_closed.load(Ordering::Acquire) {
                    break;
                }
                match command {
                    FileCommand::Release {
                        lease_id,
                        cancelled_job,
                    } => {
                        if manager.release(lease_id).is_err() {
                            break;
                        }
                        if results
                            .send(FileCompletion::Released {
                                lease_id,
                                cancelled_job,
                            })
                            .is_err()
                        {
                            break;
                        }
                        if let Ok(wake) = writer_wake.lock()
                            && let Some(wake) = wake.as_ref()
                        {
                            wake();
                        }
                    }
                    FileCommand::Publish {
                        job_id,
                        asset_id,
                        grant,
                        payload,
                        cancel,
                        started_us,
                    } => {
                        let lease_id = grant.as_ref().map_or_else(Uuid::new_v4, |g| g.lease_id);
                        let (rgba, metadata, image, animation) = match *payload {
                            FilePayload::Preview(p) => (p.rgba, p.metadata, Some(p.descriptor), None),
                            FilePayload::Animation(a) => (a.rgba, a.metadata, None, Some(a.descriptor)),
                        };
                        let valid = grant.as_ref().is_none_or(|g| {
                            image.as_ref().is_some_and(|image| {
                                g.job_id == job_id
                                    && g.asset_id == asset_id
                                    && u64::try_from(rgba.capacity()).is_ok_and(|n| n <= g.max_byte_len)
                                    && atlas_media_protocol::lease_transport::LeaseFrameHeader {
                                        session_id: g.session_id,
                                        generation: g.generation,
                                        job_id,
                                        asset_id,
                                        lease_id,
                                        reservation_id: g.reservation_id,
                                        byte_len: u64::try_from(rgba.len()).unwrap_or(u64::MAX),
                                        width: image.width,
                                        height: image.height,
                                        stride_bytes: image.stride_bytes,
                                        started_us,
                                    }
                                    .validate_grant(g)
                                    .is_ok()
                            })
                        });
                        let publication = if valid {
                            manager.publish_interruptible(lease_id, &rgba, &cancel, &writer_closed)
                        } else {
                            Err(LeaseError::PayloadTooLarge)
                        };
                        // Terminal metadata never races a live worker pixel buffer.
                        drop(rgba);
                        let cancelled =
                            cancel.load(Ordering::Acquire) || writer_closed.load(Ordering::Acquire);
                        let result = if cancelled {
                            manager.release(lease_id).map(|_| None).map_err(|_| ())
                        } else {
                            publication
                                .map_err(|_| ())
                                .and_then(|lease| match (image, animation) {
                                    (Some(image), None) => {
                                        Ok(Some(atlas_media_protocol::MediaJobResult::Preview {
                                            metadata,
                                            image,
                                            lease,
                                        }))
                                    }
                                    (None, Some(animation)) => {
                                        Ok(Some(atlas_media_protocol::MediaJobResult::Animation {
                                            metadata,
                                            animation: Box::new(animation),
                                            lease,
                                        }))
                                    }
                                    _ => Err(()),
                                })
                        };
                        let failed = result.is_err();
                        if results
                            .send(FileCompletion::Published(Box::new(FilePublished {
                                job_id,
                                asset_id,
                                lease_id,
                                started_us,
                                result,
                            })))
                            .is_err()
                        {
                            break;
                        }
                        if let Ok(wake) = writer_wake.lock()
                            && let Some(wake) = wake.as_ref()
                        {
                            wake();
                        }
                        if failed {
                            break;
                        }
                    }
                }
            }
            writer_closed.store(true, Ordering::Release);
            drop(requests); // Destroy queued pixels before the session can finish.
            let _cleanup = manager.cleanup_all();
            if let Ok(wake) = writer_wake.lock()
                && let Some(wake) = wake.as_ref()
            {
                wake();
            }
        });
        Self {
            sender,
            completed,
            closed,
            wake,
        }
    }

    pub fn set_wake(&self, wake: Wake) {
        if let Ok(mut target) = self.wake.lock() {
            *target = Some(wake);
        }
    }

    pub fn publish(
        &self,
        job_id: Uuid,
        asset_id: Uuid,
        grant: Option<atlas_media_protocol::lease_transport::LeaseGrant>,
        payload: FilePayload,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
        started_us: u64,
    ) -> Result<(), LeaseError> {
        self.sender
            .try_send(FileCommand::Publish {
                job_id,
                asset_id,
                grant,
                payload: Box::new(payload),
                cancel,
                started_us,
            })
            .map_err(|_| LeaseError::PayloadTooLarge)
    }

    pub fn release(&self, id: Uuid) -> Result<(), LeaseError> {
        self.sender
            .try_send(FileCommand::Release {
                lease_id: id,
                cancelled_job: None,
            })
            .map_err(|_| LeaseError::PayloadTooLarge)
    }

    pub fn abandon(&self, job_id: Uuid, lease_id: Uuid) -> Result<(), LeaseError> {
        self.sender
            .try_send(FileCommand::Release {
                lease_id,
                cancelled_job: Some(job_id),
            })
            .map_err(|_| LeaseError::PayloadTooLarge)
    }

    pub fn collect(&self) -> Result<Option<FileCompletion>, LeaseError> {
        match self.completed.try_recv() {
            Ok(result) => Ok(Some(result)),
            Err(std::sync::mpsc::TryRecvError::Empty)
                if !self.closed.load(std::sync::atomic::Ordering::Acquire) =>
            {
                Ok(None)
            }
            Err(_) => Err(std::io::Error::other("file publisher stopped").into()),
        }
    }
}

impl Drop for FilePublisher {
    fn drop(&mut self) {
        self.closed.store(true, std::sync::atomic::Ordering::Release);
    }
}

struct Publication {
    grant: atlas_media_protocol::lease_transport::LeaseGrant,
    preview: crate::codec::DecodedPreview,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    started_us: u64,
}

pub struct Published {
    pub job_id: Uuid,
    pub asset_id: Uuid,
    pub lease_id: Uuid,
    pub started_us: u64,
    pub result: Result<
        Option<(
            atlas_media_protocol::ImageMetadata,
            atlas_media_protocol::ImageBufferDescriptor,
            BufferLease,
        )>,
        (),
    >,
    pub transferred: bool,
}

pub struct BinaryPublisher {
    sender: std::sync::mpsc::SyncSender<Publication>,
    completed: std::sync::mpsc::Receiver<Published>,
    closed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    socket: std::net::TcpStream,
}

impl BinaryPublisher {
    pub fn connect(
        configuration: &atlas_media_protocol::lease_transport::TransportConfiguration,
        wake: std::sync::Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, LeaseError> {
        use atlas_media_protocol::lease_transport::{authentication, configure_socket};
        use std::io::Read;
        let endpoint = configuration
            .endpoint
            .as_ref()
            .ok_or(LeaseError::PayloadTooLarge)?;
        let mut stream = std::net::TcpStream::connect_timeout(
            &std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, endpoint.port)),
            std::time::Duration::from_secs(1),
        )?;
        stream.set_read_timeout(Some(std::time::Duration::from_secs(2)))?;
        stream.set_write_timeout(Some(std::time::Duration::from_secs(2)))?;
        stream.write_all(&authentication(configuration).map_err(|_| LeaseError::PayloadTooLarge)?)?;
        let mut ack = [0; 8];
        stream.read_exact(&mut ack)?;
        if &ack != b"IVREADY1" {
            return Err(LeaseError::PayloadTooLarge);
        }
        configure_socket(&stream)?;
        let socket = stream.try_clone()?;
        let closed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer_closed = std::sync::Arc::clone(&closed);
        let (sender, requests) = std::sync::mpsc::sync_channel::<Publication>(256);
        let (results, completed) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(publication) = requests.recv() {
                use atlas_media_protocol::lease_transport::{LeaseFrameHeader, write_interruptible};
                use std::sync::atomic::Ordering;
                let Publication {
                    grant,
                    preview,
                    cancel,
                    started_us,
                } = publication;
                let cancelled = cancel.load(Ordering::Acquire);
                let header = LeaseFrameHeader {
                    session_id: grant.session_id,
                    generation: grant.generation,
                    job_id: grant.job_id,
                    asset_id: grant.asset_id,
                    lease_id: grant.lease_id,
                    reservation_id: grant.reservation_id,
                    byte_len: u64::try_from(preview.rgba.len()).unwrap_or(u64::MAX),
                    width: preview.descriptor.width,
                    height: preview.descriptor.height,
                    stride_bytes: preview.descriptor.stride_bytes,
                    started_us,
                };
                let sent = if cancelled {
                    Ok(())
                } else {
                    header
                        .validate_grant(&grant)
                        .and_then(|()| write_interruptible(&mut stream, &header.encode(), &writer_closed))
                        .and_then(|()| write_interruptible(&mut stream, &preview.rgba, &writer_closed))
                };
                let transferred = !cancelled && sent.is_ok();
                // Drop worker pixel ownership before completion permits the host to shrink credits.
                drop(preview.rgba);
                let result = sent
                    .map(|()| {
                        (!cancelled).then_some((
                            preview.metadata,
                            preview.descriptor,
                            BufferLease {
                                lease_id: grant.lease_id,
                                byte_len: header.byte_len,
                                mapping_name: String::new(),
                                transport: LeaseTransport::BinaryChannel,
                            },
                        ))
                    })
                    .map_err(|_| ());
                let failed = result.is_err();
                let _sent = results.send(Published {
                    job_id: grant.job_id,
                    asset_id: grant.asset_id,
                    lease_id: grant.lease_id,
                    started_us,
                    result,
                    transferred,
                });
                wake();
                if failed {
                    writer_closed.store(true, Ordering::Release);
                    break;
                }
            }
        });
        Ok(Self {
            sender,
            completed,
            closed,
            socket,
        })
    }

    pub fn publish(
        &self,
        grant: atlas_media_protocol::lease_transport::LeaseGrant,
        preview: crate::codec::DecodedPreview,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
        started_us: u64,
    ) -> Result<(), LeaseError> {
        self.sender
            .try_send(Publication {
                grant,
                preview,
                cancel,
                started_us,
            })
            .map_err(|_| LeaseError::PayloadTooLarge)
    }

    pub fn collect(&self) -> Option<Published> {
        self.completed.try_recv().ok()
    }
}

impl Drop for BinaryPublisher {
    fn drop(&mut self) {
        self.closed.store(true, std::sync::atomic::Ordering::Release);
        atlas_media_protocol::lease_transport::close_socket(&self.socket);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::LeaseManager;

    #[test]
    fn publishes_and_releases_file_backed_lease() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let mut manager = LeaseManager::new(directory.path().to_path_buf())?;
        let lease = manager.publish(&[1, 2, 3, 4])?;
        assert_eq!(fs::read(&lease.mapping_name)?, vec![1, 2, 3, 4]);
        assert!(manager.release(lease.lease_id)?);
        assert!(!std::path::Path::new(&lease.mapping_name).exists());
        Ok(())
    }
}
