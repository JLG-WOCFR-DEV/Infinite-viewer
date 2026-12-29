//! Single-linkage grouping: two photos of a camera are together when a chain of accepted pairs joins them.

/// A pair of photos from the same camera, by index, with what the methods compare.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pair {
    pub a: usize,
    pub b: usize,
    pub seconds: f64,
    pub hash: f32,
    pub histogram: f32,
    pub print: f32,
}

/// The cluster of each of `count` photos once every pair `accept` takes is joined.
#[must_use]
pub fn single_linkage(count: usize, pairs: &[Pair], accept: impl Fn(&Pair) -> bool) -> Vec<usize> {
    const fn root(parent: &mut [usize], mut item: usize) -> usize {
        while parent[item] != item {
            parent[item] = parent[parent[item]];
            item = parent[item];
        }
        item
    }
    let mut parent: Vec<usize> = (0..count).collect();
    for pair in pairs.iter().filter(|pair| accept(pair)) {
        let (a, b) = (root(&mut parent, pair.a), root(&mut parent, pair.b));
        parent[a.max(b)] = a.min(b);
    }
    (0..count).map(|item| root(&mut parent, item)).collect()
}

#[cfg(test)]
mod tests {
    use super::{Pair, single_linkage};

    #[test]
    fn a_chain_joins_and_a_refused_pair_does_not() {
        let pair = |a, b, seconds| Pair {
            a,
            b,
            seconds,
            hash: 0.0,
            histogram: 0.0,
            print: 0.0,
        };
        let pairs = [pair(3, 1, 2.0), pair(1, 2, 2.0), pair(0, 4, 50.0)];
        assert_eq!(single_linkage(5, &pairs, |p| p.seconds < 10.0), [0, 1, 1, 1, 4]);
    }
}
