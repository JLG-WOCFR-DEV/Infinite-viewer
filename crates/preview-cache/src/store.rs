//! Entries on disk: their paths, the versions kept, and the budget.

use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use cache_store::{CacheFileRecord, CacheStore};
use decoded_image::DecodedImage;

use crate::{CacheError, PIPELINE_VERSION, entry, preview};

/// What identifies a preview. Nothing about a display belongs here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PreviewKey {
    source: [u8; 32],
    max_edge: u32,
}

impl PreviewKey {
    /// The key of the file made of `bytes`, previewed at `max_edge`.
    #[must_use]
    pub fn of_file(bytes: &[u8], max_edge: u32) -> Self {
        Self {
            source: *blake3::hash(bytes).as_bytes(),
            max_edge,
        }
    }

    /// The key of the file read from `reader`, previewed at `max_edge`: the same key as [`Self::of_file`] on its
    /// bytes, without holding them in memory.
    ///
    /// # Errors
    ///
    /// Returns the reader's I/O error.
    pub fn of_reader(reader: &mut impl std::io::Read, max_edge: u32) -> std::io::Result<Self> {
        let mut hasher = blake3::Hasher::new();
        std::io::copy(reader, &mut hasher)?;
        Ok(Self {
            source: *hasher.finalize().as_bytes(),
            max_edge,
        })
    }

    fn relative_path(&self) -> PathBuf {
        let source = blake3::Hash::from_bytes(self.source).to_hex();
        PathBuf::from(version_directory())
            .join(&source[..2])
            .join(&source[2..4])
            .join(format!("{source}-{}.ivp", self.max_edge))
    }

    #[must_use]
    pub const fn max_edge(&self) -> u32 {
        self.max_edge
    }
}

fn version_directory() -> String {
    format!("p{PIPELINE_VERSION}")
}

/// What [`PreviewCache::put`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stored {
    /// Written, this many bytes.
    Written(u64),
    /// The key already had this entry.
    Present,
    /// The entry alone exceeds the budget, so it was not written.
    TooLarge(u64),
}

/// The decoded preview cache.
#[derive(Debug)]
pub struct PreviewCache {
    store: CacheStore,
    budget: u64,
    used: Mutex<u64>,
}

impl PreviewCache {
    /// Opens the cache at `root`, removes the entries of other pipeline versions, and enforces `budget` bytes.
    ///
    /// # Errors
    ///
    /// Returns a [`CacheError`] when the directory cannot be created or read.
    pub fn open(root: impl Into<PathBuf>, budget: u64) -> Result<Self, CacheError> {
        let store = CacheStore::open(root)?;
        let current = version_directory();
        let mut removed = false;
        for file in store.list_files()? {
            if !file.relative_path.starts_with(&current) {
                store.remove_relative(&file.relative_path)?;
                removed = true;
            }
        }
        if removed {
            store.remove_empty_directories()?;
        }
        let cache = Self {
            store,
            budget,
            used: Mutex::new(0),
        };
        cache.enforce_budget()?;
        Ok(cache)
    }

    /// The preview under `key`. A hit makes it the most recently used. A damaged entry is removed and is a miss.
    ///
    /// # Errors
    ///
    /// Returns a [`CacheError`] for an I/O failure other than the entry being absent.
    pub fn get(&self, key: &PreviewKey) -> Result<Option<DecodedImage>, CacheError> {
        let relative = key.relative_path();
        let bytes = match self.store.read_relative(&relative) {
            Ok(bytes) => bytes,
            Err(cache_store::CacheError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        };
        let Some(image) = entry::decode(&bytes) else {
            tracing::warn!("removing a damaged preview");
            self.store.remove_relative(&relative)?;
            // The damage may have changed its size, so the count starts over.
            self.enforce_budget()?;
            return Ok(None);
        };
        touch(&self.store.root().join(&relative))?;
        Ok(Some(image))
    }

    /// Whether `key` has an entry, without reading it: a damaged entry still counts until a [`Self::get`] finds it.
    #[must_use]
    pub fn contains(&self, key: &PreviewKey) -> bool {
        self.store.root().join(key.relative_path()).is_file()
    }

    /// Stores the preview of `image` under `key`, at the key's maximum edge, and evicts what the budget requires.
    ///
    /// # Errors
    ///
    /// Returns a [`CacheError`] when the preview cannot be built or written.
    pub fn put(&self, key: &PreviewKey, image: &DecodedImage) -> Result<Stored, CacheError> {
        let bytes = entry::encode(&preview(image, key.max_edge())?)?;
        let size = bytes.len() as u64;
        if size > self.budget {
            return Ok(Stored::TooLarge(size));
        }
        let outcome = self.store.write_relative(&key.relative_path(), &bytes)?;
        if outcome.disposition == cache_store::WriteDisposition::AlreadyPresent {
            return Ok(Stored::Present);
        }
        let over = {
            let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
            *used += size;
            *used > self.budget
        };
        if over {
            self.enforce_budget()?;
        }
        Ok(Stored::Written(size))
    }

    /// The bytes the entries take.
    #[must_use]
    pub fn used_bytes(&self) -> u64 {
        *self.used.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Recounts the entries, and removes the least recently used until the rest fit.
    fn enforce_budget(&self) -> Result<(), CacheError> {
        let mut files = self.store.list_files()?;
        let mut used: u64 = files.iter().map(|file| file.byte_size).sum();
        if used > self.budget {
            files.sort_by_key(last_used);
            for file in &files {
                if used <= self.budget {
                    break;
                }
                self.store.remove_relative(&file.relative_path)?;
                used = used.saturating_sub(file.byte_size);
            }
            self.store.remove_empty_directories()?;
        }
        *self.used.lock().unwrap_or_else(PoisonError::into_inner) = used;
        Ok(())
    }
}

/// An entry without a date goes first.
fn last_used(file: &CacheFileRecord) -> SystemTime {
    file.modified_at.unwrap_or(SystemTime::UNIX_EPOCH)
}

fn touch(path: &Path) -> Result<(), CacheError> {
    OpenOptions::new()
        .write(true)
        .open(path)?
        .set_modified(SystemTime::now())?;
    Ok(())
}
