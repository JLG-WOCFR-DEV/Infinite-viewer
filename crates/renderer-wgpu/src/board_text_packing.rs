//! Fixed 16-pixel cells inside 64 pages. Admission reserves all desired tiles before any upload.
pub const PAGE_COUNT: usize = 64;
pub const CELL_EDGE: u16 = 16;
const CELLS_PER_EDGE: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub layer: u8,
    pub x: u8,
    pub y: u8,
    width: u8,
    height: u8,
}
impl Slot {
    fn mask(self) -> u64 {
        let row = (1_u64 << self.width) - 1;
        (self.y..self.y + self.height).fold(0, |mask, y| mask | (row << (y * 8 + self.x)))
    }
    pub fn origin(self) -> [u16; 2] {
        [u16::from(self.x) * CELL_EDGE, u16::from(self.y) * CELL_EDGE]
    }
}

pub fn pack(sizes: &[[u16; 2]], retained: &[Option<Slot>]) -> Option<Vec<Slot>> {
    if sizes.len() > PAGE_COUNT * 64
        || retained.len() != sizes.len()
        || sizes.iter().flatten().any(|edge| !(3..=128).contains(edge))
    {
        return None;
    }
    let mut pages = [0_u64; PAGE_COUNT];
    let mut slots = retained.to_vec();
    for slot in retained.iter().flatten() {
        let page = pages.get_mut(usize::from(slot.layer))?;
        let mask = slot.mask();
        if *page & mask != 0 {
            return None;
        }
        *page |= mask;
    }
    let mut remaining = (0..sizes.len())
        .filter(|&i| slots[i].is_none())
        .collect::<Vec<_>>();
    remaining.sort_by_key(|&i| {
        std::cmp::Reverse(
            u32::from(sizes[i][0].div_ceil(CELL_EDGE)) * u32::from(sizes[i][1].div_ceil(CELL_EDGE)),
        )
    });
    // Occupancy only grows during admission. Once a page rejects a shape, later tiles of
    // that shape cannot fit there either. Other shapes retain independent starting pages.
    let mut first_possible_page = [0_usize; 64];
    for index in remaining {
        let [width, height] = sizes[index].map(|edge| edge.div_ceil(CELL_EDGE) as u8);
        let shape = usize::from(height - 1) * 8 + usize::from(width - 1);
        let mut found = None;
        'pages: for (layer, page) in pages.iter_mut().enumerate().skip(first_possible_page[shape]) {
            for y in 0..=CELLS_PER_EDGE - height {
                for x in 0..=CELLS_PER_EDGE - width {
                    let slot = Slot {
                        layer: layer as u8,
                        x,
                        y,
                        width,
                        height,
                    };
                    let mask = slot.mask();
                    if *page & mask == 0 {
                        *page |= mask;
                        found = Some(slot);
                        break 'pages;
                    }
                }
            }
            first_possible_page[shape] = layer + 1;
        }
        slots[index] = Some(found?);
    }
    slots.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packs_small_and_thin_tiles_without_changing_page_storage() {
        for (size, count) in [
            ([16, 16], 4096),
            ([128, 16], 512),
            ([16, 128], 512),
            ([128, 128], 64),
        ] {
            let slots = pack(&vec![size; count], &vec![None; count]);
            assert!(slots.is_some());
            assert!(pack(&vec![size; count + 1], &vec![None; count + 1]).is_none());
        }
    }
    #[test]
    fn keeps_retained_slots_and_reuses_holes_without_overlap() -> Result<(), String> {
        let original = pack(&[[128, 128]; 64], &[None; 64]).ok_or("full pack")?;
        let mut retained = original.iter().copied().map(Some).collect::<Vec<_>>();
        retained[17] = None;
        assert_eq!(pack(&[[128, 128]; 64], &retained).ok_or("hole reuse")?, original);
        retained[17] = Some(original[0]);
        assert!(pack(&[[128, 128]; 64], &retained).is_none());
        assert!(pack(&[[129, 1]], &[None]).is_none());
        Ok(())
    }
    #[test]
    fn a_page_rejected_for_one_shape_still_accepts_other_shapes_and_retained_holes() -> Result<(), String> {
        let mut sizes = vec![[96, 48]; 128];
        sizes.extend([[32, 128]; 64]);
        let slots = pack(&sizes, &vec![None; sizes.len()]).ok_or("mixed shapes fit")?;
        let mut occupied = std::collections::HashSet::new();
        for slot in &slots {
            for y in slot.y..slot.y + slot.height {
                for x in slot.x..slot.x + slot.width {
                    assert!(
                        occupied.insert((slot.layer, x, y)),
                        "allocated cells cannot overlap"
                    );
                }
            }
        }
        assert_eq!(occupied.len(), 64 * 52);
        let mut retained = slots.iter().copied().map(Some).collect::<Vec<_>>();
        sizes.push([32, 16]);
        retained.push(None);
        let expanded = pack(&sizes, &retained).ok_or("retained bottom-row hole fits")?;
        assert_eq!(&expanded[..slots.len()], slots.as_slice());
        let added = expanded.last().ok_or("new slot required")?;
        assert_eq!(added.layer, 0);
        assert_eq!(added.y, 6);
        Ok(())
    }
}
