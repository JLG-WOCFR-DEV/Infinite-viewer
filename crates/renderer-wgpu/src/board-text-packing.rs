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
    for index in remaining {
        let [width, height] = sizes[index].map(|edge| edge.div_ceil(CELL_EDGE) as u8);
        let mut found = None;
        'pages: for (layer, page) in pages.iter_mut().enumerate() {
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
}
