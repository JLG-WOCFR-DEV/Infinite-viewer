//! Named shared-memory regions.
//!
//! ```text
//! offset 0     header (HEADER_BYTES): magic, state, session, generation, sizes, CRC-32
//! HEADER_BYTES image description, JSON
//! page aligned f16 pixels, then the f16 gain map
//! ```
//!
//! The state goes to complete last, with release ordering, so a reader that sees it sees everything before it. A
//! worker that dies while writing leaves a region that is never complete.

#![allow(
    unsafe_code,
    reason = "POSIX shared memory is a C API, and a mapping is read as f16 samples: this module is the only raw \
              boundary, a mapping lives exactly as long as the `Mapping` that owns it, and every length is checked \
              against the mapped size before a slice is built"
)]

use std::sync::Arc;

use decoded_image::{DecodedImage, SampleBuffer, SampleMemory, f16};

use crate::TransportError;
use crate::description::ImageDescription;

/// Named slots of a session: at most this many regions exist at once, and their names can always be listed.
pub const SLOTS: u8 = 8;

const MAGIC: &[u8; 8] = b"IVREGN01";
/// Header layout version.
const VERSION: u32 = 1;
const HEADER_BYTES: usize = 128;
/// Pixels start on a page, so that a GPU upload can use the mapping as it is.
const PIXEL_ALIGNMENT: u64 = 16_384;
/// 250 MP of RGBA f16 and a gain map as large: the pixel limit of `media-decode`, doubled.
const MAX_REGION_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Checksummed in bands of this size, one thread each.
const CHECKSUM_BAND: usize = 64 * 1024 * 1024;

const STATE_WRITING: u32 = 0;
const STATE_COMPLETE: u32 = 1;
#[cfg_attr(
    not(unix),
    allow(dead_code, reason = "only the POSIX mapping reads the state word")
)]
const STATE_OFFSET: usize = 12;

/// The POSIX name of one slot. It fits macOS's limit of 31 bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionName(String);

impl RegionName {
    #[must_use]
    pub fn new(session: u64, slot: u8) -> Self {
        Self(format!("/iv-{session:016x}-{slot:02x}"))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Removes every slot name of a session. Absent names are fine: this is how a crash is cleaned up.
pub fn remove_session(session: u64) {
    for slot in 0..SLOTS {
        os::unlink(&RegionName::new(session, slot));
    }
}

/// Removes one slot's name.
pub fn remove_slot(session: u64, slot: u8) {
    os::unlink(&RegionName::new(session, slot));
}

/// Whether a slot's name exists, which only opening it can tell: POSIX cannot list shared memory.
#[must_use]
pub fn region_exists(session: u64, slot: u8) -> bool {
    os::Mapping::open(&RegionName::new(session, slot)).is_ok()
}

/// How far a publication has gone, for the worker's fault injection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// The region exists and its header says it is being written.
    HeaderWritten,
    /// Half of the pixels are in place.
    HalfWritten,
    /// The region is complete, and the host does not know yet.
    Complete,
}

/// What the worker writes into a slot.
pub struct Publication<'a> {
    pub name: &'a RegionName,
    pub session: u64,
    pub generation: u64,
}

/// The offsets a header declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Layout {
    total: u64,
    description: u64,
    pixels: u64,
    samples: u64,
}

impl Layout {
    fn new(description: u64, samples: u64) -> Option<Self> {
        let pixels = (HEADER_BYTES as u64)
            .checked_add(description)?
            .checked_next_multiple_of(PIXEL_ALIGNMENT)?;
        let total = pixels.checked_add(samples.checked_mul(2)?)?;
        (total <= MAX_REGION_BYTES).then_some(Self {
            total,
            description,
            pixels,
            samples,
        })
    }

    fn encode(&self, session: u64, generation: u64, checksum: u32) -> [u8; HEADER_BYTES] {
        let mut header = [0; HEADER_BYTES];
        header[..8].copy_from_slice(MAGIC);
        header[8..12].copy_from_slice(&VERSION.to_le_bytes());
        header[12..16].copy_from_slice(&STATE_WRITING.to_le_bytes());
        for (at, value) in [
            (16, session),
            (24, generation),
            (32, self.total),
            (40, self.description),
            (48, self.pixels),
            (56, self.samples),
        ] {
            header[at..at + 8].copy_from_slice(&value.to_le_bytes());
        }
        header[64..68].copy_from_slice(&checksum.to_le_bytes());
        header
    }
}

fn field(header: &[u8], at: usize) -> u64 {
    header
        .get(at..at + 8)
        .and_then(|bytes| bytes.first_chunk())
        .map_or(0, |bytes| u64::from_le_bytes(*bytes))
}

/// CRC-32 of the description and the samples, in parallel bands.
fn checksum(parts: [&[u8]; 2]) -> u32 {
    let mut total = crc32fast::Hasher::new();
    for part in parts {
        let bands: Vec<crc32fast::Hasher> = std::thread::scope(|scope| {
            #[allow(
                clippy::needless_collect,
                reason = "every thread must be spawned before the first is joined"
            )]
            let handles: Vec<_> = part
                .chunks(CHECKSUM_BAND)
                .map(|band| {
                    scope.spawn(move || {
                        let mut hasher = crc32fast::Hasher::new();
                        hasher.update(band);
                        hasher
                    })
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|handle| handle.join().ok())
                .collect()
        });
        for band in bands {
            total.combine(&band);
        }
    }
    total.finalize()
}

const fn sample_bytes(samples: &[f16]) -> &[u8] {
    // SAFETY: `f16` is a `u16` with no padding; any of its bytes is a valid `u8`, and the length is in bytes.
    unsafe { std::slice::from_raw_parts(samples.as_ptr().cast(), size_of_val(samples)) }
}

/// Writes `image` into its slot and marks it complete. Returns the region's size. `reached` sees each stage.
///
/// # Errors
///
/// Returns a [`TransportError`] when the image is too large or the region cannot be created.
pub fn publish(
    image: &DecodedImage,
    publication: &Publication<'_>,
    reached: &mut dyn FnMut(Stage),
) -> Result<u64, TransportError> {
    let description = serde_json::to_vec(&ImageDescription::of(image))
        .map_err(|e| TransportError::InvalidDescription(e.to_string()))?;
    let pixels = sample_bytes(image.pixels());
    let map = image
        .gain_map()
        .map_or(&[][..], |map| sample_bytes(map.samples()));
    let samples = pixels.len() as u64 + map.len() as u64;
    let layout = Layout::new(description.len() as u64, samples / 2)
        .ok_or(TransportError::InvalidHeader("region size"))?;
    let total = usize::try_from(layout.total).map_err(|_| TransportError::InvalidHeader("region size"))?;
    let mut region = os::Mapping::create(publication.name, total)?;
    let bytes = region.bytes_mut();
    let start = usize::try_from(layout.pixels).map_err(|_| TransportError::InvalidHeader("pixel offset"))?;
    bytes[..HEADER_BYTES].copy_from_slice(&layout.encode(publication.session, publication.generation, 0));
    reached(Stage::HeaderWritten);
    let (head, body) = bytes.split_at_mut(start);
    head[HEADER_BYTES..HEADER_BYTES + description.len()].copy_from_slice(&description);
    let (pixel_area, map_area) = body.split_at_mut(pixels.len());
    let half = pixels.len() / 2;
    pixel_area[..half].copy_from_slice(&pixels[..half]);
    reached(Stage::HalfWritten);
    pixel_area[half..].copy_from_slice(&pixels[half..]);
    map_area.copy_from_slice(map);
    let sum = checksum([&head[HEADER_BYTES..HEADER_BYTES + description.len()], &*body]);
    head[..HEADER_BYTES].copy_from_slice(&layout.encode(publication.session, publication.generation, sum));
    region.mark_complete();
    reached(Stage::Complete);
    Ok(layout.total)
}

/// Bytes kept for the description when the samples are written before it is known. With them the pixels start on
/// the same page as in a region written at once, for any description that fits.
const DESCRIPTION_RESERVE: usize = 16_384 - HEADER_BYTES;
const _: () = assert!((DESCRIPTION_RESERVE + HEADER_BYTES) as u64 == PIXEL_ALIGNMENT);

/// A slot being written in place (lot B2): the worker converts its pixels straight into the region instead of
/// copying a finished image into it, so the f16 image is held once.
///
/// The region stays incomplete until [`Self::finish`], which needs the description: part of it, the content's
/// peak, is only known once the pixels are converted. A writer dropped before that removes the region's name.
pub struct RegionWriter<'a> {
    region: os::Mapping,
    publication: &'a Publication<'a>,
    pixels: usize,
    pixel_samples: usize,
    map_samples: usize,
    finished: bool,
}

impl<'a> RegionWriter<'a> {
    /// Creates the slot's region for `pixel_samples` f16 pixel samples followed by `map_samples` of gain map.
    ///
    /// # Errors
    ///
    /// Returns a [`TransportError`] when the image is too large or the region cannot be created.
    pub fn create(
        publication: &'a Publication<'a>,
        pixel_samples: usize,
        map_samples: usize,
        reached: &mut dyn FnMut(Stage),
    ) -> Result<Self, TransportError> {
        let invalid = || TransportError::InvalidHeader("region size");
        let samples = (pixel_samples as u64)
            .checked_add(map_samples as u64)
            .ok_or_else(invalid)?;
        let layout = Layout::new(DESCRIPTION_RESERVE as u64, samples).ok_or_else(invalid)?;
        let total = usize::try_from(layout.total).map_err(|_| invalid())?;
        let pixels = usize::try_from(layout.pixels).map_err(|_| invalid())?;
        let mut region = os::Mapping::create(publication.name, total)?;
        // No description yet: the header says so until `finish` writes the real one.
        let writing = Layout {
            description: 0,
            ..layout
        };
        region.bytes_mut()[..HEADER_BYTES].copy_from_slice(&writing.encode(
            publication.session,
            publication.generation,
            0,
        ));
        reached(Stage::HeaderWritten);
        Ok(Self {
            region,
            publication,
            pixels,
            pixel_samples,
            map_samples,
            finished: false,
        })
    }

    /// Where the pixels and the gain map are written: two f16 slices of the sizes asked of [`Self::create`].
    ///
    /// # Errors
    ///
    /// Returns [`TransportError::InvalidHeader`] if the mapping does not hold these samples on a 2-byte boundary,
    /// which `create` rules out.
    pub fn samples_mut(&mut self) -> Result<(&mut [f16], &mut [f16]), TransportError> {
        let samples = self.pixel_samples + self.map_samples;
        let bytes = self
            .region
            .bytes_mut()
            .get_mut(self.pixels..self.pixels + samples * 2)
            .ok_or(TransportError::InvalidHeader("region size"))?;
        // SAFETY: every bit pattern is a valid `f16`, and the slice borrows `self`, which owns the mapping.
        // `align_to_mut` itself keeps to the 2-byte boundary; the pixels start on a page, so nothing is left out.
        let (before, samples, after) = unsafe { bytes.align_to_mut::<f16>() };
        if !before.is_empty() || !after.is_empty() {
            return Err(TransportError::InvalidHeader("pixel alignment"));
        }
        Ok(samples.split_at_mut(self.pixel_samples))
    }

    /// Writes the description, checksums the region and marks it complete. Returns the region's size.
    ///
    /// # Errors
    ///
    /// Returns a [`TransportError`] when the description does not describe the samples this writer was created
    /// for, or does not fit in the space kept for it.
    pub fn finish(
        mut self,
        description: &ImageDescription,
        reached: &mut dyn FnMut(Stage),
    ) -> Result<u64, TransportError> {
        if description.pixel_samples() != Some(self.pixel_samples)
            || description.gain_map_samples() != Some(self.map_samples)
        {
            return Err(TransportError::InvalidHeader("sample counts"));
        }
        let description =
            serde_json::to_vec(description).map_err(|e| TransportError::InvalidDescription(e.to_string()))?;
        if description.len() > DESCRIPTION_RESERVE {
            return Err(TransportError::InvalidDescription(
                "longer than the space kept for it".to_owned(),
            ));
        }
        let samples = (self.pixel_samples + self.map_samples) as u64;
        let layout = Layout::new(description.len() as u64, samples)
            .filter(|layout| usize::try_from(layout.pixels) == Ok(self.pixels))
            .ok_or(TransportError::InvalidHeader("region size"))?;
        let total =
            usize::try_from(layout.total).map_err(|_| TransportError::InvalidHeader("region size"))?;
        let (session, generation) = (self.publication.session, self.publication.generation);
        let (head, body) = self.region.bytes_mut().split_at_mut(self.pixels);
        head[HEADER_BYTES..HEADER_BYTES + description.len()].copy_from_slice(&description);
        let sum = checksum([
            &head[HEADER_BYTES..HEADER_BYTES + description.len()],
            &body[..total - self.pixels],
        ]);
        head[..HEADER_BYTES].copy_from_slice(&layout.encode(session, generation, sum));
        self.region.mark_complete();
        self.finished = true;
        reached(Stage::Complete);
        Ok(layout.total)
    }
}

impl Drop for RegionWriter<'_> {
    fn drop(&mut self) {
        if !self.finished {
            // Nothing will complete this region, and the host must not find its name.
            os::unlink(self.publication.name);
        }
    }
}

/// A mapped region, checked. It keeps the mapping alive for the images that read it.
#[derive(Debug)]
pub struct ImageRegion(Arc<Mapped>);

/// The whole mapping, and where its samples start.
struct Mapped {
    mapping: os::Mapping,
    pixels: usize,
    samples: usize,
}

impl std::fmt::Debug for Mapped {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Mapped({} samples)", self.samples)
    }
}

impl SampleMemory for Mapped {
    fn samples(&self) -> &[f16] {
        let bytes = &self.mapping.bytes()[self.pixels..self.pixels + self.samples * 2];
        // SAFETY: the pixels start on a page, so on a 2-byte boundary; `read` checked the range against the mapping;
        // every bit pattern is a valid `f16`, and the slice lives no longer than `self`, which owns the mapping.
        unsafe { std::slice::from_raw_parts(bytes.as_ptr().cast(), self.samples) }
    }
}

impl ImageRegion {
    /// Maps the region of `lease_name`, removes its name so that nothing can outlive this mapping, and checks it
    /// against the lease and against the size the worker announced.
    ///
    /// # Errors
    ///
    /// Returns a [`TransportError`] for a missing, truncated, foreign, stale, unfinished or corrupted region.
    pub fn open(
        name: &RegionName,
        session: u64,
        generation: u64,
        announced: u64,
    ) -> Result<Self, TransportError> {
        let mapping = os::Mapping::open(name);
        os::unlink(name);
        Self::check(mapping?, session, generation, announced)
    }

    fn check(
        mapping: os::Mapping,
        session: u64,
        generation: u64,
        announced: u64,
    ) -> Result<Self, TransportError> {
        let bytes = mapping.bytes();
        let found = bytes.len() as u64;
        if bytes.len() < HEADER_BYTES {
            return Err(TransportError::Truncated {
                declared: HEADER_BYTES as u64,
                found,
            });
        }
        let header = &bytes[..HEADER_BYTES];
        if header[..8] != MAGIC[..] {
            return Err(TransportError::InvalidHeader("magic"));
        }
        if header[8..12] != VERSION.to_le_bytes() {
            return Err(TransportError::InvalidHeader("version"));
        }
        if field(header, 16) != session {
            return Err(TransportError::ForeignSession);
        }
        let held = field(header, 24);
        if held != generation {
            return Err(TransportError::StaleGeneration {
                expected: generation,
                found: held,
            });
        }
        if mapping.state() != STATE_COMPLETE {
            return Err(TransportError::Incomplete);
        }
        let (description_len, samples) = (field(header, 40), field(header, 56));
        let layout = Layout::new(description_len, samples).ok_or(TransportError::InvalidHeader("sizes"))?;
        if layout.total != field(header, 32)
            || layout.pixels != field(header, 48)
            || layout.total != announced
        {
            return Err(TransportError::InvalidHeader("sizes"));
        }
        // A mapping rounds up to a page, so only a shorter one is wrong.
        if layout.total > found {
            return Err(TransportError::Truncated {
                declared: layout.total,
                found,
            });
        }
        let invalid = || TransportError::InvalidHeader("sizes");
        let description_end = HEADER_BYTES
            .checked_add(usize::try_from(description_len).map_err(|_| invalid())?)
            .ok_or_else(invalid)?;
        let pixels = usize::try_from(layout.pixels).map_err(|_| invalid())?;
        let total = usize::try_from(layout.total).map_err(|_| invalid())?;
        let stored = u32::from_le_bytes([header[64], header[65], header[66], header[67]]);
        if checksum([&bytes[HEADER_BYTES..description_end], &bytes[pixels..total]]) != stored {
            return Err(TransportError::Corrupted);
        }
        Ok(Self(Arc::new(Mapped {
            pixels,
            samples: usize::try_from(samples).map_err(|_| invalid())?,
            mapping,
        })))
    }

    /// The image this region holds, reading its samples in place.
    ///
    /// # Errors
    ///
    /// Returns a [`TransportError`] when the description is invalid or does not match the samples.
    pub fn into_image(self) -> Result<DecodedImage, TransportError> {
        let bytes = self.0.mapping.bytes();
        let description_len = usize::try_from(field(bytes, 40))
            .map_err(|_| TransportError::InvalidHeader("description size"))?;
        let description: ImageDescription =
            serde_json::from_slice(&bytes[HEADER_BYTES..HEADER_BYTES + description_len])
                .map_err(|e| TransportError::InvalidDescription(e.to_string()))?;
        let expected = description
            .pixel_samples()
            .zip(description.gain_map_samples())
            .and_then(|(pixels, map)| pixels.checked_add(map));
        if expected != Some(self.0.samples) {
            return Err(TransportError::InvalidDescription(
                "the samples do not match the image's dimensions".to_owned(),
            ));
        }
        let split = description
            .pixel_samples()
            .ok_or(TransportError::InvalidHeader("pixel count"))?;
        let has_gain_map = description.gain_map_row().is_some();
        let memory: Arc<dyn SampleMemory> = self.0;
        let shared = |range| {
            SampleBuffer::shared(Arc::clone(&memory), range)
                .ok_or(TransportError::InvalidHeader("sample range"))
        };
        let pixels = shared(0..split)?;
        let total = memory.samples().len();
        let gain_map = has_gain_map.then(|| shared(split..total)).transpose()?;
        description.into_image(pixels, gain_map)
    }
}

#[cfg(unix)]
mod os {
    use std::ffi::CString;
    use std::io::Error;
    use std::os::raw::c_uint;
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::{RegionName, STATE_COMPLETE, STATE_OFFSET};
    use crate::TransportError;

    fn c_name(name: &RegionName) -> Result<CString, TransportError> {
        CString::new(name.as_str()).map_err(|_| TransportError::InvalidHeader("region name"))
    }

    /// Removes a name, whether or not it exists. A mapping of it stays valid.
    pub fn unlink(name: &RegionName) {
        if let Ok(name) = c_name(name) {
            // SAFETY: `name` is a valid C string; the call reads it and touches nothing else.
            unsafe { libc::shm_unlink(name.as_ptr()) };
        }
    }

    /// An `mmap` of a shared-memory object, unmapped on drop.
    pub struct Mapping {
        start: NonNull<u8>,
        len: usize,
    }

    // SAFETY: the mapping belongs to this value alone. It is plain memory, and shared access is read-only.
    unsafe impl Send for Mapping {}
    // SAFETY: as above; `&Mapping` only reads.
    unsafe impl Sync for Mapping {}

    /// Closes a file descriptor on every path.
    struct Descriptor(libc::c_int);

    impl Drop for Descriptor {
        fn drop(&mut self) {
            // SAFETY: this value owns the descriptor, closed once.
            unsafe { libc::close(self.0) };
        }
    }

    impl Mapping {
        /// A new object for `name`, replacing any left by an expired lease, sized `len`, readable and writable by
        /// this user alone.
        pub fn create(name: &RegionName, len: usize) -> Result<Self, TransportError> {
            unlink(name);
            let name = c_name(name)?;
            let mode: c_uint = 0o600;
            // SAFETY: `name` is a valid C string; the flags ask for a new object.
            let descriptor =
                unsafe { libc::shm_open(name.as_ptr(), libc::O_CREAT | libc::O_EXCL | libc::O_RDWR, mode) };
            if descriptor < 0 {
                return Err(TransportError::Memory(Error::last_os_error()));
            }
            let descriptor = Descriptor(descriptor);
            let size =
                libc::off_t::try_from(len).map_err(|_| TransportError::InvalidHeader("region size"))?;
            // SAFETY: the descriptor is open for writing.
            if unsafe { libc::ftruncate(descriptor.0, size) } != 0 {
                return Err(TransportError::Memory(Error::last_os_error()));
            }
            Self::map(&descriptor, len, libc::PROT_READ | libc::PROT_WRITE)
        }

        /// The existing object of `name`, read-only, at its full size.
        pub fn open(name: &RegionName) -> Result<Self, TransportError> {
            let name = c_name(name)?;
            // SAFETY: `name` is a valid C string; the mode is ignored without O_CREAT.
            let descriptor = unsafe { libc::shm_open(name.as_ptr(), libc::O_RDONLY, 0 as c_uint) };
            if descriptor < 0 {
                return Err(TransportError::Memory(Error::last_os_error()));
            }
            let descriptor = Descriptor(descriptor);
            let mut status = std::mem::MaybeUninit::<libc::stat>::uninit();
            // SAFETY: the descriptor is open and `status` is valid for one `stat`.
            if unsafe { libc::fstat(descriptor.0, status.as_mut_ptr()) } != 0 {
                return Err(TransportError::Memory(Error::last_os_error()));
            }
            // SAFETY: `fstat` succeeded, so it filled `status`.
            let size = unsafe { status.assume_init() }.st_size;
            let len = usize::try_from(size).map_err(|_| TransportError::InvalidHeader("region size"))?;
            Self::map(&descriptor, len, libc::PROT_READ)
        }

        fn map(descriptor: &Descriptor, len: usize, protection: libc::c_int) -> Result<Self, TransportError> {
            if len == 0 {
                return Err(TransportError::Truncated {
                    declared: 1,
                    found: 0,
                });
            }
            // SAFETY: a new shared mapping of `len` bytes at an address the system chooses; the descriptor is open.
            let start = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    len,
                    protection,
                    libc::MAP_SHARED,
                    descriptor.0,
                    0,
                )
            };
            if start == libc::MAP_FAILED {
                return Err(TransportError::Memory(Error::last_os_error()));
            }
            let start = NonNull::new(start.cast()).ok_or(TransportError::InvalidHeader("mapping"))?;
            Ok(Self { start, len })
        }

        pub const fn bytes(&self) -> &[u8] {
            // SAFETY: `start` addresses `len` mapped bytes for as long as `self` lives.
            unsafe { std::slice::from_raw_parts(self.start.as_ptr(), self.len) }
        }

        pub const fn bytes_mut(&mut self) -> &mut [u8] {
            // SAFETY: as above; only `create` maps writable, and `&mut self` makes this slice unique.
            unsafe { std::slice::from_raw_parts_mut(self.start.as_ptr(), self.len) }
        }

        const fn state_word(&self) -> &AtomicU32 {
            // SAFETY: the mapping starts on a page, so offset 12 is aligned for a u32, and it is at least a header
            // long wherever this is called. The atomic only ever reads or stores this word.
            #[allow(
                clippy::cast_ptr_alignment,
                reason = "offset 12 of a page is aligned for a u32"
            )]
            unsafe {
                &*self.start.as_ptr().add(STATE_OFFSET).cast::<AtomicU32>()
            }
        }

        pub fn state(&self) -> u32 {
            self.state_word().load(Ordering::Acquire)
        }

        pub fn mark_complete(&self) {
            self.state_word().store(STATE_COMPLETE, Ordering::Release);
        }
    }

    impl Drop for Mapping {
        fn drop(&mut self) {
            // SAFETY: `start` and `len` come from one successful `mmap`, unmapped once; no slice outlives `self`.
            unsafe { libc::munmap(self.start.as_ptr().cast(), self.len) };
        }
    }
}

#[cfg(not(unix))]
#[allow(
    clippy::unused_self,
    clippy::missing_const_for_fn,
    clippy::needless_pass_by_ref_mut,
    reason = "the shape of the POSIX `Mapping`, until the Windows session writes this one"
)]
mod os {
    use super::RegionName;
    use crate::TransportError;

    pub fn unlink(_: &RegionName) {}

    pub struct Mapping;

    impl Mapping {
        pub fn create(_: &RegionName, _: usize) -> Result<Self, TransportError> {
            Err(TransportError::Unsupported)
        }

        pub fn open(_: &RegionName) -> Result<Self, TransportError> {
            Err(TransportError::Unsupported)
        }

        pub fn bytes(&self) -> &[u8] {
            &[]
        }

        pub fn bytes_mut(&mut self) -> &mut [u8] {
            &mut []
        }

        pub fn state(&self) -> u32 {
            0
        }

        pub fn mark_complete(&self) {}
    }
}

#[cfg(all(test, unix))]
mod tests;
