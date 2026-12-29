//! Recall@k, B-cubed F1, and a paired bootstrap that resamples whole groups.

use std::collections::HashMap;

/// A small reproducible generator (SplitMix64): the bench must give the same figures twice.
#[derive(Debug, Clone)]
pub struct Random(u64);

impl Random {
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub const fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0.0..1.0`.
    #[allow(clippy::cast_precision_loss, reason = "53 bits fit an f64")]
    pub const fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform in `0..count`; 0 for an empty range.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the remainder is below `count`, a usize"
    )]
    pub const fn below(&mut self, count: usize) -> usize {
        if count == 0 {
            0
        } else {
            (self.next() % count as u64) as usize
        }
    }
}

/// Share of the relevant items among the `k` nearest, out of what `k` places can hold.
///
/// At equal distances the relevant items come last: a method that cannot tell photos apart gets no credit for it.
/// `None` when nothing is relevant.
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "counts of a small corpus")]
pub fn recall_at(k: usize, mut gallery: Vec<(f32, bool)>) -> Option<f64> {
    let relevant = gallery.iter().filter(|(_, relevant)| *relevant).count();
    if relevant == 0 {
        return None;
    }
    gallery.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let found = gallery.iter().take(k).filter(|(_, relevant)| *relevant).count();
    Some(found as f64 / relevant.min(k) as f64)
}

/// B-cubed precision and recall of each item: the share of its cluster that is in its true group, and the share of
/// its true group that is in its cluster.
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "counts of a small corpus")]
pub fn b_cubed(clusters: &[usize], truth: &[usize]) -> Vec<(f64, f64)> {
    let mut cluster_size: HashMap<usize, usize> = HashMap::new();
    let mut group_size: HashMap<usize, usize> = HashMap::new();
    let mut both: HashMap<(usize, usize), usize> = HashMap::new();
    for (&cluster, &group) in clusters.iter().zip(truth) {
        *cluster_size.entry(cluster).or_default() += 1;
        *group_size.entry(group).or_default() += 1;
        *both.entry((cluster, group)).or_default() += 1;
    }
    clusters
        .iter()
        .zip(truth)
        .map(|(cluster, group)| {
            let shared = both[&(*cluster, *group)] as f64;
            (
                shared / cluster_size[cluster] as f64,
                shared / group_size[group] as f64,
            )
        })
        .collect()
}

/// Harmonic mean of the mean precision and the mean recall.
#[must_use]
pub fn f1(items: impl Iterator<Item = (f64, f64)>) -> f64 {
    let (count, precision, recall) = items.fold((0.0, 0.0, 0.0), |sum, item| {
        (sum.0 + 1.0, sum.1 + item.0, sum.2 + item.1)
    });
    if precision + recall == 0.0 {
        return 0.0;
    }
    let (precision, recall) = (precision / count, recall / count);
    2.0 * precision * recall / (precision + recall)
}

/// The 95 % interval of `statistic` over `rounds` resamples of `units` whole units, with replacement.
pub fn bootstrap(units: usize, rounds: usize, seed: u64, statistic: impl Fn(&[usize]) -> f64) -> (f64, f64) {
    let mut random = Random::new(seed);
    let mut values: Vec<f64> = (0..rounds)
        .map(|_| {
            let sample: Vec<usize> = (0..units).map(|_| random.below(units)).collect();
            statistic(&sample)
        })
        .collect();
    values.sort_by(f64::total_cmp);
    let at = |per_mille: usize| {
        let index = values.len().saturating_sub(1) * per_mille / 1000;
        values.get(index).copied().unwrap_or(f64::NAN)
    };
    (at(25), at(975))
}

#[cfg(test)]
mod tests {
    use super::{Random, b_cubed, bootstrap, f1, recall_at};

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    #[test]
    fn recall_worked_by_hand() {
        // Nearest first: yes, no, yes, no, yes. Two of the three relevant items are in the first three places.
        let gallery = vec![(0.1, true), (0.5, true), (0.2, false), (0.9, false), (0.95, true)];
        assert_eq!(recall_at(1, gallery.clone()), Some(1.0));
        assert!(recall_at(2, gallery.clone()).is_some_and(|r| close(r, 0.5)));
        assert!(recall_at(3, gallery).is_some_and(|r| close(r, 2.0 / 3.0)));
        assert_eq!(recall_at(3, vec![(0.1, false)]), None);
        assert_eq!(recall_at(1, vec![(0.1, true), (0.1, false)]), Some(0.0));
    }

    #[test]
    fn b_cubed_worked_by_hand() {
        // Truth {a, b, c} {d, e}; clusters {a, b} {c, d, e}.
        let items = b_cubed(&[0, 0, 1, 1, 1], &[0, 0, 0, 1, 1]);
        let expected = [
            (1.0, 2.0 / 3.0),
            (1.0, 2.0 / 3.0),
            (1.0 / 3.0, 1.0 / 3.0),
            (2.0 / 3.0, 1.0),
            (2.0 / 3.0, 1.0),
        ];
        for (item, expected) in items.iter().zip(expected) {
            assert!(
                close(item.0, expected.0) && close(item.1, expected.1),
                "{item:?} {expected:?}"
            );
        }
        // Precision (1 + 1 + 1/3 + 2/3 + 2/3) / 5 = 11/15; recall (2/3 + 2/3 + 1/3 + 1 + 1) / 5 = 11/15.
        assert!(close(f1(items.into_iter()), 11.0 / 15.0));
    }

    #[test]
    fn f1_uses_means_not_sums() {
        // Means 1.0 and 0.5: F1 is 2/3, whatever the count.
        assert!(close(f1([(1.0, 0.5); 4].into_iter()), 2.0 / 3.0));
        assert!(close(f1([(1.0, 0.5)].into_iter()), 2.0 / 3.0));
    }

    #[test]
    #[allow(clippy::cast_precision_loss, reason = "small counts")]
    fn a_bootstrap_repeats_and_surrounds_the_mean() {
        let values: Vec<f64> = (0..100).map(f64::from).collect();
        let mean = |sample: &[usize]| sample.iter().map(|i| values[*i]).sum::<f64>() / sample.len() as f64;
        let (low, high) = bootstrap(100, 1000, 1, mean);
        assert_eq!((low, high), bootstrap(100, 1000, 1, mean));
        // The standard error is 2.89: the interval is about 49.5 ± 5.7.
        assert!(
            (42.0..46.0).contains(&low) && (53.0..57.0).contains(&high),
            "{low} {high}"
        );
        assert_eq!(Random::new(1).below(0), 0);
    }
}
