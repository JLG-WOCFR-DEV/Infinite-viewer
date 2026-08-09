#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AtlasAllocation {
    pub page: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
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
        size: [u32; 2],
    ) -> Option<AtlasAllocation> {
        let padded_width = size[0].checked_add(padding.checked_mul(2)?)?;
        let padded_height = size[1].checked_add(padding.checked_mul(2)?)?;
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
    max_pages: u32,
    pages: Vec<PageCursor>,
    free_slots: Vec<AtlasAllocation>,
}

impl DynamicAtlasAllocator {
    #[must_use]
    pub fn new(page_size: [u32; 2], padding: u32, max_pages: u32) -> Self {
        Self {
            page_size: [page_size[0].max(1), page_size[1].max(1)],
            padding,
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
            if let Some(allocation) = page.allocate(page_index, self.page_size, self.padding, size) {
                return Some(allocation);
            }
        }

        let page_count = u32::try_from(self.pages.len()).ok()?;
        if page_count >= self.max_pages {
            return None;
        }

        let mut page = PageCursor::new();
        let allocation = page.allocate(page_count, self.page_size, self.padding, size)?;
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

    pub fn reset(&mut self) {
        self.pages.clear();
        self.pages.push(PageCursor::new());
        self.free_slots.clear();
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
}
