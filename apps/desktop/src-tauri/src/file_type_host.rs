use uuid::Uuid;

/// Disabled-by-default native file-type host boundary.
///
/// Product activation will replace this inert state only after a trusted bundled inventory and
/// durable generation bootstrap are available. The default state creates no thread, process,
/// database connection, or filesystem lookup.
#[derive(Debug, Default)]
pub enum FileTypeHostState {
    /// Optional detection is not configured for this build/runtime.
    #[default]
    Disabled,
}

/// Result of an internal post-scan generation notification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileTypeHostNotification {
    /// Optional file-type analysis is disabled and no work was started.
    Disabled,
}

impl FileTypeHostState {
    /// Accepts an authoritative generation notification without making scan success depend on the
    /// optional detector.
    #[must_use]
    pub const fn notify_completed_generation(
        &self,
        _root_id: Uuid,
        _generation: Uuid,
    ) -> FileTypeHostNotification {
        match self {
            Self::Disabled => FileTypeHostNotification::Disabled,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_host_is_inert() {
        let host = FileTypeHostState::default();
        assert_eq!(
            host.notify_completed_generation(Uuid::new_v4(), Uuid::new_v4()),
            FileTypeHostNotification::Disabled
        );
    }
}
