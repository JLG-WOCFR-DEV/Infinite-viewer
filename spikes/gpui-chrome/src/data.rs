//! Deterministic fake library: rows are computed from their index, so 100,000 rows cost nothing.

pub const ROW_COUNT: usize = 100_000;

pub const COLUMNS: [&str; 5] = ["Nom", "Type", "Dimensions", "Taille", "Date"];

const KINDS: [&str; 5] = ["JPEG", "HEIC", "RAW", "PNG", "AVIF"];

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub index: usize,
    pub name: String,
    pub kind: &'static str,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub date: String,
}

fn mix(index: usize) -> u64 {
    // SplitMix64: cheap, stable pseudo-random attributes per row.
    let mut z = (index as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

pub fn row(index: usize) -> Row {
    let h = mix(index);
    let kind = KINDS[(h % KINDS.len() as u64) as usize];
    let landscape = h & 0x100 != 0;
    let (long, short) = (4000 + (h >> 12) % 4000, 2600 + (h >> 24) % 2400);
    let (width, height) = if landscape { (long, short) } else { (short, long) };
    Row {
        index,
        name: format!("IMG_{index:06}.{}", kind.to_ascii_lowercase()),
        kind,
        width: width as u32,
        height: height as u32,
        bytes: 800_000 + (h >> 32) % 40_000_000,
        date: format!(
            "{:04}-{:02}-{:02}",
            2014 + index * 12 / ROW_COUNT,
            1 + (h >> 40) % 12,
            1 + (h >> 48) % 28
        ),
    }
}

pub fn cell(row: &Row, col: usize) -> String {
    match col {
        0 => row.name.clone(),
        1 => row.kind.to_string(),
        2 => format!("{} × {}", row.width, row.height),
        3 => format!("{:.1} Mo", row.bytes as f64 / 1_000_000.0),
        _ => row.date.clone(),
    }
}

/// Sources sidebar tree: (id, label, children).
pub struct Source {
    pub id: &'static str,
    pub label: &'static str,
    pub children: Vec<Source>,
}

pub fn sources() -> Vec<Source> {
    let leaf = |id, label| Source {
        id,
        label,
        children: vec![],
    };
    vec![
        Source {
            id: "library",
            label: "Bibliothèque",
            children: vec![
                leaf("library/all", "Toutes les images"),
                leaf("library/favorites", "Favoris"),
                leaf("library/recent", "Récents"),
            ],
        },
        Source {
            id: "folders",
            label: "Dossiers",
            children: vec![
                Source {
                    id: "folders/photos",
                    label: "Photos",
                    children: vec![
                        leaf("folders/photos/2024", "2024 — Été à Kyōto"),
                        leaf("folders/photos/2025", "2025 — Noël"),
                    ],
                },
                leaf("folders/scans", "Numérisations"),
            ],
        },
        Source {
            id: "volumes",
            label: "Volumes",
            children: vec![leaf("volumes/dev", "Dev"), leaf("volumes/archive", "Archive NAS")],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_deterministic_and_cheap() {
        assert_eq!(row(42), row(42));
        assert_eq!(
            row(ROW_COUNT - 1).name,
            "IMG_099999.".to_string() + row(ROW_COUNT - 1).kind.to_ascii_lowercase().as_str()
        );
        assert!(row(0).date.starts_with("2014"));
    }
}
