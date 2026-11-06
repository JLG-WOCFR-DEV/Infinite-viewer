use std::fmt;
use std::ops::{Deref, Range};
use std::sync::Arc;

use half::f16;

/// Memory that holds f16 samples for as long as it lives, such as a mapped shared-memory region.
pub trait SampleMemory: Send + Sync {
    /// All the samples of this memory. It must return the same slice on every call.
    fn samples(&self) -> &[f16];
}

/// f16 samples an image owns, or a range of a memory it keeps alive. Pixels that cross a process boundary in shared
/// memory stay there: reading them costs no copy.
#[derive(Clone)]
pub struct SampleBuffer(Storage);

#[derive(Clone)]
enum Storage {
    Owned(Vec<f16>),
    Shared {
        memory: Arc<dyn SampleMemory>,
        range: Range<usize>,
    },
}

impl SampleBuffer {
    /// `range` of `memory`, or `None` when the memory is shorter.
    #[must_use]
    pub fn shared(memory: Arc<dyn SampleMemory>, range: Range<usize>) -> Option<Self> {
        memory.samples().get(range.clone())?;
        Some(Self(Storage::Shared { memory, range }))
    }

    #[must_use]
    pub fn as_slice(&self) -> &[f16] {
        match &self.0 {
            Storage::Owned(samples) => samples,
            Storage::Shared { memory, range } => &memory.samples()[range.clone()],
        }
    }

    /// The samples as a vector, copying only when they live in shared memory.
    #[must_use]
    pub fn into_vec(self) -> Vec<f16> {
        match self.0 {
            Storage::Owned(samples) => samples,
            Storage::Shared { memory, range } => memory.samples()[range].to_vec(),
        }
    }
}

impl From<Vec<f16>> for SampleBuffer {
    fn from(samples: Vec<f16>) -> Self {
        Self(Storage::Owned(samples))
    }
}

impl Deref for SampleBuffer {
    type Target = [f16];

    fn deref(&self) -> &[f16] {
        self.as_slice()
    }
}

impl PartialEq for SampleBuffer {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl fmt::Debug for SampleBuffer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.0 {
            Storage::Owned(_) => "owned",
            Storage::Shared { .. } => "shared",
        };
        write!(formatter, "SampleBuffer({kind}, {} samples)", self.len())
    }
}
