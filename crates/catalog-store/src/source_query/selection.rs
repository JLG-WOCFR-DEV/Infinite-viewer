use super::{BrowseClassificationFilter, BrowseSort, CatalogError, CatalogStore};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

pub const MAX_SOURCE_SELECTION_ITEMS: usize = 50_000;

#[derive(Debug, Clone, Copy)]
pub struct SourceQuerySelectionRequest<'a> {
    pub query_id: Uuid,
    pub expected_revision: u64,
    pub filter: &'a BrowseClassificationFilter,
    pub sort: BrowseSort,
    pub selected_item_ids: &'a [Uuid],
    pub active_item_id: Option<Uuid>,
    pub selection_anchor_item_id: Option<Uuid>,
    pub fallback_index: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceQuerySelection {
    pub query_id: Uuid,
    pub revision: u64,
    pub total: usize,
    pub selected_item_ids: Vec<Uuid>,
    pub active_item_id: Option<Uuid>,
    pub active_index: Option<usize>,
    pub selection_anchor_item_id: Option<Uuid>,
}

impl CatalogStore {
    /// Reconciles saved display identities against a complete, revision-fenced native view.
    /// Only identity metadata is returned; files, camera state and image data stay outside this path.
    ///
    /// # Errors
    /// Rejects oversized/duplicate selections and reports stale scopes or catalogue failures.
    pub fn reconcile_source_query_selection(
        &mut self,
        request: SourceQuerySelectionRequest<'_>,
    ) -> Result<SourceQuerySelection, CatalogError> {
        if request.selected_item_ids.len() > MAX_SOURCE_SELECTION_ITEMS
            || request.selected_item_ids.iter().collect::<HashSet<_>>().len()
                != request.selected_item_ids.len()
        {
            return Err(CatalogError::InvalidSourceQuerySelection);
        }
        let layout = self.source_query_layout(
            request.query_id,
            request.expected_revision,
            request.filter,
            request.sort,
        )?;
        let order = layout
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| (item.item_id, index))
            .collect::<HashMap<_, _>>();
        let mut selected = request
            .selected_item_ids
            .iter()
            .copied()
            .filter(|id| order.contains_key(id))
            .collect::<Vec<_>>();
        let active = request
            .active_item_id
            .filter(|id| selected.contains(id))
            .or_else(|| selected.first().copied())
            .or_else(|| {
                if request.selected_item_ids.is_empty() {
                    return None;
                }
                let item = layout.items.get(
                    request
                        .fallback_index
                        .unwrap_or(0)
                        .min(layout.items.len().saturating_sub(1)),
                )?;
                selected.push(item.item_id);
                Some(item.item_id)
            });
        Ok(SourceQuerySelection {
            query_id: layout.query_id,
            revision: layout.revision,
            total: layout.items.len(),
            selected_item_ids: selected,
            active_item_id: active,
            active_index: active.and_then(|id| order.get(&id).copied()),
            selection_anchor_item_id: request
                .selection_anchor_item_id
                .filter(|id| order.contains_key(id))
                .or(active),
        })
    }
}
