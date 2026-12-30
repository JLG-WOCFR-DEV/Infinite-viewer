#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AtlasAllocation {
    pub page: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl AtlasAllocation {
    /// The padded block that holds this entry: `[x, y, width, height]`.
    ///
    /// The block starts and ends on `alignment` boundaries, so a mip level up
    /// to `log2(alignment)` maps it onto whole texels that no neighbour shares.
    #[must_use]
    pub const fn padded_block(&self, padding: u32, alignment: u32) -> [u32; 4] {
        let alignment = if alignment == 0 { 1 } else { alignment };
        [
            self.x.saturating_sub(padding),
            self.y.saturating_sub(padding),
            align_up(self.width.saturating_add(padding.saturating_mul(2)), alignment),
            align_up(self.height.saturating_add(padding.saturating_mul(2)), alignment),
        ]
    }
}

const fn align_up(value: u32, alignment: u32) -> u32 {
    value.div_ceil(alignment).saturating_mul(alignment)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PageCursor {
    cursor_x: u32,
    shelf_y: u32,
    shelf_height: u32,
}

impl PageCursor {
    const fn new() -> Self {
        Self {
            cursor_x: 0,
            shelf_y: 0,
            shelf_height: 0,
        }
    }

    fn allocate(
        &mut self,
        page: u32,
        page_size: [u32; 2],
        padding: u32,
        alignment: u32,
        size: [u32; 2],
    ) -> Option<AtlasAllocation> {
        let padded_width = align_up(size[0].checked_add(padding.checked_mul(2)?)?, alignment);
        let padded_height = align_up(size[1].checked_add(padding.checked_mul(2)?)?, alignment);
        if padded_width > page_size[0] || padded_height > page_size[1] {
            return None;
        }

        if self.cursor_x.saturating_add(padded_width) > page_size[0] {
            self.shelf_y = self.shelf_y.saturating_add(self.shelf_height);
            self.cursor_x = 0;
            self.shelf_height = 0;
        }

        if self.shelf_y.saturating_add(padded_height) > page_size[1] {
            return None;
        }

        let allocation = AtlasAllocation {
            page,
            x: self.cursor_x.saturating_add(padding),
            y: self.shelf_y.saturating_add(padding),
            width: size[0],
            height: size[1],
        };
        self.cursor_x = self.cursor_x.saturating_add(padded_width);
        self.shelf_height = self.shelf_height.max(padded_height);
        Some(allocation)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DynamicAtlasAllocator {
    page_size: [u32; 2],
    padding: u32,
    alignment: u32,
    max_pages: u32,
    pages: Vec<PageCursor>,
    free_slots: Vec<AtlasAllocation>,
}

impl DynamicAtlasAllocator {
    #[must_use]
    pub fn new(page_size: [u32; 2], padding: u32, max_pages: u32) -> Self {
        Self::with_alignment(page_size, padding, 1, max_pages)
    }

    /// Every padded block starts and ends on a multiple of `alignment`, which
    /// must be a power of two dividing the page size for mip-safe packing.
    #[must_use]
    pub fn with_alignment(page_size: [u32; 2], padding: u32, alignment: u32, max_pages: u32) -> Self {
        Self {
            page_size: [page_size[0].max(1), page_size[1].max(1)],
            padding,
            alignment: alignment.max(1),
            max_pages: max_pages.max(1),
            pages: vec![PageCursor::new()],
            free_slots: Vec::new(),
        }
    }

    pub fn allocate(&mut self, size: [u32; 2]) -> Option<AtlasAllocation> {
        if size[0] == 0 || size[1] == 0 {
            return None;
        }
        if let Some(free_index) = self
            .free_slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.width >= size[0] && slot.height >= size[1])
            .min_by_key(|(_, slot)| u64::from(slot.width) * u64::from(slot.height))
            .map(|(index, _)| index)
        {
            let slot = self.free_slots.swap_remove(free_index);
            return Some(AtlasAllocation {
                width: size[0],
                height: size[1],
                ..slot
            });
        }

        for (page_index, page) in self.pages.iter_mut().enumerate() {
            let page_index = u32::try_from(page_index).ok()?;
            if let Some(allocation) =
                page.allocate(page_index, self.page_size, self.padding, self.alignment, size)
            {
                return Some(allocation);
            }
        }

        let page_count = u32::try_from(self.pages.len()).ok()?;
        if page_count >= self.max_pages {
            return None;
        }

        let mut page = PageCursor::new();
        let allocation = page.allocate(page_count, self.page_size, self.padding, self.alignment, size)?;
        self.pages.push(page);
        Some(allocation)
    }

    pub fn deallocate(&mut self, allocation: AtlasAllocation) {
        if allocation.width == 0
            || allocation.height == 0
            || allocation.page >= self.page_count()
            || self.free_slots.contains(&allocation)
        {
            return;
        }
        self.free_slots.push(allocation);
    }

    pub fn reset_page(&mut self, page: u32) {
        let Some(cursor) = self.pages.get_mut(page as usize) else {
            return;
        };
        *cursor = PageCursor::new();
        self.free_slots.retain(|slot| slot.page != page);
    }

    pub fn reset(&mut self) {
        self.pages.clear();
        self.pages.push(PageCursor::new());
        self.free_slots.clear();
    }

    #[must_use]
    pub const fn max_entry_size(&self) -> [u32; 2] {
        let aligned_width = (self.page_size[0] / self.alignment) * self.alignment;
        let aligned_height = (self.page_size[1] / self.alignment) * self.alignment;
        let double_padding = self.padding.saturating_mul(2);
        [
            aligned_width.saturating_sub(double_padding),
            aligned_height.saturating_sub(double_padding),
        ]
    }

    #[must_use]
    pub const fn page_size(&self) -> [u32; 2] {
        self.page_size
    }

    #[must_use]
    pub const fn max_pages(&self) -> u32 {
        self.max_pages
    }

    #[must_use]
    pub fn page_count(&self) -> u32 {
        u32::try_from(self.pages.len()).unwrap_or(u32::MAX)
    }

    #[must_use]
    pub fn estimated_rgba8_bytes(&self) -> u64 {
        u64::from(self.page_count())
            .saturating_mul(u64::from(self.page_size[0]))
            .saturating_mul(u64::from(self.page_size[1]))
            .saturating_mul(4)
    }
}

#[cfg(test)]
mod tests {
    use super::DynamicAtlasAllocator;

    #[test]
    fn aligned_blocks_never_share_a_texel_down_to_the_last_mip() {
        const ALIGNMENT: u32 = 8;
        const PADDING: u32 = 8;
        let mut atlas = DynamicAtlasAllocator::with_alignment([2_048, 2_048], PADDING, ALIGNMENT, 2);
        let sizes = [[160, 106], [107, 160], [160, 90], [133, 160], [640, 427], [1, 1]];
        let blocks = (0..300)
            .filter_map(|index| atlas.allocate(sizes[index % sizes.len()]))
            .map(|slot| (slot, slot.padded_block(PADDING, ALIGNMENT)))
            .collect::<Vec<_>>();
        assert!(blocks.len() > 100);
        for (index, (slot, block)) in blocks.iter().enumerate() {
            assert!(
                block.iter().all(|value| value % ALIGNMENT == 0),
                "block {block:?} is not aligned"
            );
            assert!(block[0] + PADDING <= slot.x && slot.x + slot.width + PADDING <= block[0] + block[2]);
            assert!(block[1] + PADDING <= slot.y && slot.y + slot.height + PADDING <= block[1] + block[3]);
            assert!(block[0] + block[2] <= 2_048 && block[1] + block[3] <= 2_048);
            for (other_slot, other) in blocks.iter().skip(index + 1) {
                if other_slot.page != slot.page {
                    continue;
                }
                let overlaps_x = block[0] < other[0] + other[2] && other[0] < block[0] + block[2];
                let overlaps_y = block[1] < other[1] + other[3] && other[1] < block[1] + block[3];
                assert!(!(overlaps_x && overlaps_y), "{block:?} overlaps {other:?}");
            }
        }
    }

    #[test]
    fn packs_many_thumbnails_across_pages() {
        let mut atlas = DynamicAtlasAllocator::new([4_096, 4_096], 2, 8);
        let allocations: Vec<_> = (0..1_000).filter_map(|_| atlas.allocate([160, 160])).collect();

        assert_eq!(allocations.len(), 1_000);
        assert!(atlas.page_count() > 1);
        assert!(allocations.iter().all(|slot| slot.x + slot.width <= 4_096));
        assert!(allocations.iter().all(|slot| slot.y + slot.height <= 4_096));
    }

    #[test]
    fn refuses_oversized_entries_and_page_overflow() {
        let mut atlas = DynamicAtlasAllocator::new([128, 128], 2, 1);
        assert!(atlas.allocate([256, 64]).is_none());

        let mut count = 0;
        while atlas.allocate([32, 32]).is_some() {
            count += 1;
        }
        assert!(count > 0);
        assert_eq!(atlas.page_count(), 1);
    }

    #[test]
    fn reuses_a_released_slot_without_growing_the_atlas() -> Result<(), &'static str> {
        let mut atlas = DynamicAtlasAllocator::new([128, 128], 2, 1);
        let released = atlas.allocate([48, 48]).ok_or("initial allocation failed")?;
        let page_count = atlas.page_count();
        atlas.deallocate(released);

        let reused = atlas.allocate([40, 32]).ok_or("released slot was not reused")?;
        assert_eq!(reused.page, released.page);
        assert_eq!(reused.x, released.x);
        assert_eq!(reused.y, released.y);
        assert_eq!(reused.width, 40);
        assert_eq!(reused.height, 32);
        assert_eq!(atlas.page_count(), page_count);
        Ok(())
    }

    #[test]
    fn max_entry_size_accounts_for_padding_and_alignment() {
        let mut atlas = DynamicAtlasAllocator::with_alignment([2_048, 2_048], 8, 8, 1);
        let max_size = atlas.max_entry_size();
        assert_eq!(max_size, [2_032, 2_032]);
        assert!(atlas.allocate([2_033, 64]).is_none());
        assert!(atlas.allocate(max_size).is_some());
    }

    #[test]
    fn reset_page_reclaims_fragmented_space_for_larger_entries() -> Result<(), &'static str> {
        let mut atlas = DynamicAtlasAllocator::with_alignment([256, 256], 8, 8, 1);
        let mut small_slots = Vec::new();
        while let Some(slot) = atlas.allocate([64, 64]) {
            small_slots.push(slot);
        }
        assert!(!small_slots.is_empty());
        assert!(atlas.allocate([160, 160]).is_none());

        for slot in small_slots {
            atlas.deallocate(slot);
        }
        // Individual 64x64 slots cannot hold a 160x160 preview until the page resets.
        assert!(atlas.allocate([160, 160]).is_none());
        atlas.reset_page(0);
        let large = atlas
            .allocate([160, 160])
            .ok_or("page reset did not reclaim contiguous space")?;
        assert_eq!(large.page, 0);
        assert_eq!([large.width, large.height], [160, 160]);
        Ok(())
    }
}
