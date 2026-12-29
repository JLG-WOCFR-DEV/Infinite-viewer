//! The manifest, the groups annotated by eye, and the split into a calibration half and a test half.

use std::collections::{BTreeMap, HashMap};

use sha2::{Digest, Sha256};

use crate::{LabError, Result};

/// What a photo is in the corpus for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Role {
    /// One of several photos taken within a minute of each other.
    Series,
    /// No other photo from the same camera within ten minutes.
    Isolated,
    /// One scene under several lights.
    Light,
    /// One scene from several angles.
    Angle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Photo {
    pub id: String,
    pub file: String,
    pub role: Role,
    /// Photos with the same group show the same subject. An empty annotation makes the photo its own group.
    pub group: String,
    /// Photos of one unit (a camera, a place, a scene) stay in the same half.
    pub unit: String,
    pub captured_at_ms: Option<i64>,
    pub sha256: String,
}

/// Reads `manifest.tsv` and overlays the groups of `groups.tsv` (`id`, `group`).
///
/// # Errors
///
/// A line without the expected columns, an unknown role, or an annotation for a photo the manifest does not hold.
pub fn read(manifest: &str, groups: &str) -> Result<Vec<Photo>> {
    let mut annotated: HashMap<&str, &str> = HashMap::new();
    for (index, line) in groups.lines().enumerate().skip(1) {
        let (id, group) = line.split_once('\t').ok_or(LabError::Manifest {
            line: index + 1,
            why: "the groups file needs two columns",
        })?;
        annotated.insert(id, group);
    }
    let mut photos = Vec::new();
    for (index, line) in manifest.lines().enumerate().skip(1) {
        let error = |why| LabError::Manifest { line: index + 1, why };
        let columns: Vec<&str> = line.split('\t').collect();
        let [id, file, _source, role, group, unit, time, _licence, sha256, _url] = columns[..] else {
            return Err(error("ten columns expected"));
        };
        let role = match role {
            "series" => Role::Series,
            "isolated" => Role::Isolated,
            "light" => Role::Light,
            "angle" => Role::Angle,
            _ => return Err(error("unknown role")),
        };
        let group = annotated.remove(id).unwrap_or(group);
        let captured_at_ms = if time.is_empty() {
            None
        } else {
            Some(
                time.parse()
                    .map_err(|_| error("the capture time is not a number"))?,
            )
        };
        photos.push(Photo {
            id: id.to_owned(),
            file: file.to_owned(),
            role,
            group: if group.is_empty() { id } else { group }.to_owned(),
            unit: unit.to_owned(),
            captured_at_ms,
            sha256: sha256.to_owned(),
        });
    }
    if annotated.is_empty() {
        Ok(photos)
    } else {
        Err(LabError::Usage(format!(
            "{} annotations name photos the manifest does not hold",
            annotated.len()
        )))
    }
}

/// Whether each photo belongs to the test half. Units go, largest first, to the half that holds fewer photos of
/// their family, so both halves are balanced and no camera, place or scene is in both.
#[must_use]
pub fn test_half(photos: &[Photo]) -> Vec<bool> {
    let family = |role| match role {
        Role::Series | Role::Isolated => Role::Series,
        other => other,
    };
    let mut units: BTreeMap<(Role, &str), usize> = BTreeMap::new();
    for photo in photos {
        *units.entry((family(photo.role), &photo.unit)).or_default() += 1;
    }
    let mut order: Vec<_> = units.into_iter().collect();
    // Equal sizes are ordered by hash: the alphabet would put similar names in the same half.
    order.sort_by_cached_key(|((role, unit), count)| {
        (
            *role,
            std::cmp::Reverse(*count),
            Sha256::digest(unit.as_bytes()).to_vec(),
        )
    });
    let mut filled: HashMap<(Role, bool), usize> = HashMap::new();
    let mut half: HashMap<(Role, &str), bool> = HashMap::new();
    for ((role, unit), count) in order {
        let size = |test| filled.get(&(role, test)).copied().unwrap_or(0);
        let test = size(true) < size(false);
        *filled.entry((role, test)).or_default() += count;
        half.insert((role, unit), test);
    }
    photos
        .iter()
        .map(|photo| {
            half.get(&(family(photo.role), photo.unit.as_str()))
                .copied()
                .unwrap_or(false)
        })
        .collect()
}
