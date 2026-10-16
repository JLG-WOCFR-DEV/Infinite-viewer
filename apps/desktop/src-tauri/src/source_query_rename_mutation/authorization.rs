use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use atlas_rename_core::{
    PreparedRenameOperation, RenameOperationState, RenameOwner, SourceQueryRenameContext,
};
use uuid::Uuid;

use super::{CommandResult, error};

const CAPACITY: usize = 16;
const TTL: Duration = Duration::from_mins(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PreviewBinding {
    pub context: SourceQueryRenameContext,
    pub operation_id: Uuid,
    pub plan_hash: [u8; 32],
}

struct Preview {
    binding: PreviewBinding,
    operation: Option<PreparedRenameOperation>,
    updated_at: Instant,
}

#[derive(Default)]
pub(super) struct PreviewRegistry {
    entries: HashMap<Uuid, Preview>,
    order: VecDeque<Uuid>,
}

impl PreviewRegistry {
    pub fn insert(
        &mut self,
        operation: PreparedRenameOperation,
        now: Instant,
    ) -> CommandResult<(Uuid, PreviewBinding)> {
        let RenameOwner::SourceQuery(context) = operation.owner() else {
            return Err(error("invalidRequest"));
        };
        let binding = PreviewBinding {
            context,
            operation_id: operation.operation_id(),
            plan_hash: operation.plan_hash(),
        };
        let token = Uuid::new_v4();
        self.entries
            .retain(|_, entry| now.saturating_duration_since(entry.updated_at) <= TTL);
        self.order.retain(|id| self.entries.contains_key(id));
        while self.order.len() >= CAPACITY {
            if let Some(id) = self.order.pop_front() {
                self.entries.remove(&id);
            }
        }
        self.entries.insert(
            token,
            Preview {
                binding,
                operation: Some(operation),
                updated_at: now,
            },
        );
        self.order.push_back(token);
        Ok((token, binding))
    }

    pub fn authorize(
        &mut self,
        token: Uuid,
        binding: PreviewBinding,
        now: Instant,
    ) -> CommandResult<Option<PreparedRenameOperation>> {
        let entry = self
            .entries
            .get_mut(&token)
            .ok_or_else(|| error("expiredPreview"))?;
        if now.saturating_duration_since(entry.updated_at) > TTL {
            return Err(error("expiredPreview"));
        }
        if entry.binding != binding {
            return Err(error("stalePreview"));
        }
        entry.updated_at = now;
        Ok(entry.operation.take())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ResumeBinding {
    pub query_id: Uuid,
    pub operation_id: Uuid,
    pub revision: u64,
    pub plan_hash: [u8; 32],
    pub state: RenameOperationState,
}

struct Resume {
    binding: ResumeBinding,
    updated_at: Instant,
}

#[derive(Default)]
pub(super) struct ResumeRegistry {
    entries: HashMap<Uuid, Resume>,
    order: VecDeque<Uuid>,
}

impl ResumeRegistry {
    pub fn insert(&mut self, binding: ResumeBinding, now: Instant) -> Uuid {
        self.entries
            .retain(|_, entry| now.saturating_duration_since(entry.updated_at) <= TTL);
        self.order.retain(|id| self.entries.contains_key(id));
        while self.order.len() >= CAPACITY {
            if let Some(id) = self.order.pop_front() {
                self.entries.remove(&id);
            }
        }
        let token = Uuid::new_v4();
        self.entries.insert(
            token,
            Resume {
                binding,
                updated_at: now,
            },
        );
        self.order.push_back(token);
        token
    }

    pub fn authorize(
        &mut self,
        token: Uuid,
        query_id: Uuid,
        operation_id: Uuid,
        revision: u64,
        now: Instant,
    ) -> CommandResult<ResumeBinding> {
        let entry = self
            .entries
            .get_mut(&token)
            .ok_or_else(|| error("resumeUnavailable"))?;
        if now.saturating_duration_since(entry.updated_at) > TTL {
            return Err(error("resumeUnavailable"));
        }
        if entry.binding.query_id != query_id
            || entry.binding.operation_id != operation_id
            || entry.binding.revision != revision
        {
            return Err(error("staleResume"));
        }
        entry.updated_at = now;
        Ok(entry.binding)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_tokens_bind_query_operation_revision_and_expire_without_consuming_foreign_attempts() {
        let now = Instant::now();
        let binding = ResumeBinding {
            query_id: Uuid::new_v4(),
            operation_id: Uuid::new_v4(),
            revision: 4,
            plan_hash: [1; 32],
            state: RenameOperationState::Publishing,
        };
        let mut registry = ResumeRegistry::default();
        let token = registry.insert(binding, now);
        assert!(
            registry
                .authorize(token, Uuid::new_v4(), binding.operation_id, 4, now)
                .is_err()
        );
        assert!(
            registry
                .authorize(token, binding.query_id, Uuid::new_v4(), 4, now)
                .is_err()
        );
        assert!(
            registry
                .authorize(token, binding.query_id, binding.operation_id, 5, now)
                .is_err()
        );
        assert_eq!(
            registry
                .authorize(token, binding.query_id, binding.operation_id, 4, now)
                .ok(),
            Some(binding)
        );
        assert_eq!(
            registry
                .authorize(token, binding.query_id, binding.operation_id, 4, now)
                .ok(),
            Some(binding)
        );
        assert!(
            registry
                .authorize(
                    token,
                    binding.query_id,
                    binding.operation_id,
                    4,
                    now + TTL + Duration::from_millis(1)
                )
                .is_err()
        );
    }
}
