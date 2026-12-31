//! The Blood session (`blood/session`) seen from Rust: the order of a folder's photos and the moves among them.
//!
//! The state is a flat struct this side owns. A Blood trap leaves a zero answer and a code: it is read after each
//! call, and a trap keeps the state as it was.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use viewer_session::{EnumerateError, EnumerationCancellation, enumerate_direct_siblings};

/// `session.Navigation`, field for field.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Navigation {
    total: u64,
    index: u64,
    pending: i64,
    direction: i32,
    listed: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Move {
    Previous = 0,
    Next = 1,
    First = 2,
    Last = 3,
}

mod abi {
    use super::Navigation;

    #[allow(
        unsafe_code,
        reason = "the C ABI of the Blood library, as `blood build --emit-header` declares it"
    )]
    unsafe extern "C" {
        pub fn iv_cmp_names(left: *const u8, left_len: usize, right: *const u8, right_len: usize) -> i32;
        pub safe fn iv_navigation_opened() -> Navigation;
        pub fn iv_navigation_command(navigation: *mut Navigation, command: u32) -> bool;
        pub fn iv_navigation_list(navigation: *mut Navigation, at: u64, total: u64) -> bool;
        pub fn iv_navigation_preload(navigation: *const Navigation, out: *mut u64, out_len: usize) -> u64;
        pub safe fn iv_blood_last_trap_code() -> i32;
    }
}

/// Runs a call on a copy of the state, kept only if Blood did not trap.
fn guarded<T>(navigation: &mut Navigation, call: impl FnOnce(&mut Navigation) -> T) -> Option<T> {
    let mut next = *navigation;
    let answer = call(&mut next);
    (abi::iv_blood_last_trap_code() == 0).then(|| {
        *navigation = next;
        answer
    })
}

/// The natural order of two file names, decided in Blood.
#[must_use]
pub fn cmp_names(left: &[u8], right: &[u8]) -> Ordering {
    #[allow(
        unsafe_code,
        reason = "both slices are live for the call, which only reads them"
    )]
    let order = unsafe { abi::iv_cmp_names(left.as_ptr(), left.len(), right.as_ptr(), right.len()) };
    order.cmp(&0)
}

/// The opened photo, then its folder once it is listed.
#[derive(Clone, Debug)]
pub struct Session {
    paths: Vec<PathBuf>,
    navigation: Navigation,
}

impl Session {
    #[must_use]
    pub fn open(path: PathBuf) -> Self {
        Self {
            paths: vec![path],
            navigation: abi::iv_navigation_opened(),
        }
    }

    /// The photos beside `opened`, in Blood's order. **Blocks**: call it off the UI thread.
    ///
    /// # Errors
    ///
    /// Returns an [`EnumerateError`] when the folder cannot be listed.
    pub fn siblings(opened: &Path) -> Result<Vec<PathBuf>, EnumerateError> {
        let listing = enumerate_direct_siblings(opened, false, &EnumerationCancellation::default())?;
        let mut named: Vec<(Vec<u8>, PathBuf)> = listing
            .entries
            .into_iter()
            .filter_map(|entry| Some((entry.file_name, entry.path_key.to_path_buf().ok()?)))
            .collect();
        named.sort_by(|left, right| cmp_names(&left.0, &right.0).then_with(|| left.1.cmp(&right.1)));
        Ok(named.into_iter().map(|(_, path)| path).collect())
    }

    /// The photo the session was opened on, until its folder is listed.
    #[must_use]
    pub fn opened(&self) -> Option<&PathBuf> {
        (self.navigation.listed == 0).then(|| self.paths.first())?
    }

    /// Applies the folder's photos. Whether another photo is now the one to show.
    pub fn list(&mut self, paths: Vec<PathBuf>) -> bool {
        let Some(at) = self
            .paths
            .first()
            .and_then(|opened| paths.iter().position(|path| path == opened))
        else {
            return false;
        };
        let (at, total) = (at as u64, paths.len() as u64);
        #[allow(
            unsafe_code,
            reason = "an exclusive reference to a `Navigation`, live for the call"
        )]
        let moved = guarded(&mut self.navigation, |n| unsafe {
            abi::iv_navigation_list(n, at, total)
        });
        if moved.is_some() {
            self.paths = paths;
        }
        moved.unwrap_or_default()
    }

    /// Whether another photo is now the one to show. Before the folder is listed the move is kept for later.
    pub fn go(&mut self, to: Move) -> bool {
        #[allow(
            unsafe_code,
            reason = "an exclusive reference to a `Navigation`, live for the call"
        )]
        guarded(&mut self.navigation, |n| unsafe {
            abi::iv_navigation_command(n, to as u32)
        })
        .unwrap_or_default()
    }

    #[must_use]
    pub fn current(&self) -> Option<&Path> {
        self.at(self.navigation.index)
    }

    fn at(&self, index: u64) -> Option<&Path> {
        self.paths.get(usize::try_from(index).ok()?).map(PathBuf::as_path)
    }

    /// The photos to decode ahead, the current one first.
    #[must_use]
    pub fn preload(&self) -> Vec<&Path> {
        let mut out = [0_u64; 7];
        #[allow(unsafe_code, reason = "`out` holds the seven places the call may write")]
        let count =
            unsafe { abi::iv_navigation_preload(&raw const self.navigation, out.as_mut_ptr(), out.len()) };
        out.iter()
            .take(usize::try_from(count).unwrap_or_default())
            .filter_map(|index| self.at(*index))
            .collect()
    }

    /// `3 / 57`, once the folder is listed.
    #[must_use]
    pub fn position(&self) -> Option<String> {
        (self.navigation.listed == 1)
            .then(|| format!("{} / {}", self.navigation.index + 1, self.navigation.total))
    }

    #[must_use]
    pub const fn can_go_back(&self) -> bool {
        self.navigation.listed == 1 && self.navigation.index > 0
    }

    #[must_use]
    pub const fn can_go_on(&self) -> bool {
        self.navigation.listed == 1 && self.navigation.index + 1 < self.navigation.total
    }
}

#[cfg(test)]
mod tests {
    use viewer_controller::photo_session::{NavigateCommand, PhotoSession};
    use viewer_session::{cmp_natural_file_names, preload_offsets};

    use super::{Move, Navigation, Session, cmp_names};

    /// A small generator, so that a failure is the same on every machine.
    struct Random(u64);

    impl Random {
        fn below(&mut self, limit: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % limit
        }

        fn name(&mut self) -> Vec<u8> {
            const ALPHABET: &[u8] = b"00129aAZ._-\xc3\xa9";
            (0..self.below(12))
                .map(|_| ALPHABET[usize::try_from(self.below(ALPHABET.len() as u64)).unwrap()])
                .collect()
        }
    }

    #[test]
    fn blood_orders_names_as_the_rust_policy_does() {
        let mut random = Random(0x1f2e_3d4c_5b6a_7988);
        for _ in 0..200_000 {
            let (left, right) = (random.name(), random.name());
            assert_eq!(
                cmp_names(&left, &right),
                cmp_natural_file_names(&left, &right),
                "{:?} and {:?}",
                left.escape_ascii().to_string(),
                right.escape_ascii().to_string()
            );
        }
    }

    #[test]
    fn blood_moves_among_the_photos_as_the_rust_session_does() {
        const MOVES: [(Move, NavigateCommand); 4] = [
            (Move::Previous, NavigateCommand::Previous),
            (Move::Next, NavigateCommand::Next),
            (Move::First, NavigateCommand::First),
            (Move::Last, NavigateCommand::Last),
        ];
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        for name in [
            "1.jpg",
            "2.jpg",
            "02.jpg",
            "10.jpg",
            "a.jpg",
            "B.jpg",
            "é.png",
            "notes.txt",
            ".hidden.jpg",
        ] {
            std::fs::write(root.join(name), b"x").unwrap();
        }
        let mut random = Random(7);
        for round in 0..400 {
            let opened = root.join(["1.jpg", "10.jpg", "B.jpg", "é.png"][round % 4]);
            let mut ours = Session::open(opened.clone());
            let mut theirs = PhotoSession::open(&opened).unwrap();
            let listed_after = random.below(6);
            for step in 0..24 {
                if step == listed_after {
                    let moved = ours.list(Session::siblings(&opened).unwrap());
                    let expected = theirs.apply_listing(PhotoSession::list(&opened).unwrap());
                    assert_eq!(moved, expected.is_some());
                    assert_eq!(ours.paths.len(), theirs.len());
                }
                let (to, command) = MOVES[usize::try_from(random.below(4)).unwrap()];
                assert_eq!(
                    ours.go(to),
                    theirs.navigate(command).is_some(),
                    "{to:?} at {step}"
                );
                assert_eq!(ours.current(), theirs.requested_path().as_deref());
                assert_eq!(
                    ours.position(),
                    theirs.position().map(|position| position.label())
                );
                assert_eq!(ours.can_go_back(), theirs.can_go(NavigateCommand::Previous));
                assert_eq!(ours.can_go_on(), theirs.can_go(NavigateCommand::Next));
                assert_eq!(ours.preload().get(1).copied(), theirs.prefetch_path().as_deref());
            }
        }
    }

    #[test]
    fn blood_decodes_ahead_the_window_the_rust_session_does() {
        for total in 1..10_u8 {
            for index in 0..total {
                for direction in [-1_i8, 0, 1] {
                    let session = Session {
                        paths: (0..total).map(|at| at.to_string().into()).collect(),
                        navigation: Navigation {
                            total: total.into(),
                            index: index.into(),
                            pending: 0,
                            direction: direction.into(),
                            listed: 1,
                        },
                    };
                    let expected: Vec<String> = preload_offsets(direction)
                        .iter()
                        .map(|offset| isize::from(index) + offset)
                        .filter(|at| (0..isize::from(total)).contains(at))
                        .map(|at| at.to_string())
                        .collect();
                    let ours: Vec<_> = session
                        .preload()
                        .iter()
                        .map(|path| path.to_str().unwrap())
                        .collect();
                    assert_eq!(ours, expected, "{index} of {total}, going {direction}");
                }
            }
        }
    }
}
