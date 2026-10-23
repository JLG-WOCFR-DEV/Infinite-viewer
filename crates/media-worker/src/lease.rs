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

#[derive(Debug)]
pub struct LeaseManager {
    root: PathBuf,
    active: HashMap<Uuid, PathBuf>,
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
        })
    }

    /// Atomically publishes bytes as a protocol buffer lease.
    ///
    /// # Errors
    ///
    /// Returns an error when the payload length exceeds the protocol range or the temporary lease
    /// file cannot be written or renamed.
    pub fn publish(&mut self, bytes: &[u8]) -> Result<BufferLease, LeaseError> {
        let lease_id = Uuid::new_v4();
        let final_path = self.root.join(format!("{lease_id}.rgba"));
        let temporary_path = self.root.join(format!(".{lease_id}.tmp"));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary_path)?;
        file.write_all(bytes)?;
        fs::rename(&temporary_path, &final_path)?;

        let byte_len = u64::try_from(bytes.len()).map_err(|_| LeaseError::PayloadTooLarge)?;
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
