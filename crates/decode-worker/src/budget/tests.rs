//! The budget's admission rules, with real threads where an order must be shown.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use super::Budget;

const GIB: u64 = 1024 * 1024 * 1024;
/// Long enough for a thread that could run to have run, short enough for a test.
const SETTLE: Duration = Duration::from_millis(150);

#[test]
fn decodes_that_fit_together_run_together() {
    let budget = Budget::new(6 * GIB);
    let first = budget.try_admit(2 * GIB);
    let second = budget.try_admit(3 * GIB);
    assert!(first.is_some() && second.is_some());
    assert_eq!(budget.load(), (2, 5 * GIB));
    // One more would pass the budget.
    assert!(budget.try_admit(2 * GIB).is_none());
    drop(first);
    assert_eq!(budget.load(), (1, 3 * GIB));
    assert!(budget.try_admit(2 * GIB).is_some(), "room was given back");
}

#[test]
fn a_decode_alone_is_always_admitted_whatever_it_costs() {
    let budget = Budget::new(GIB);
    let huge = budget.try_admit(40 * GIB);
    assert!(huge.is_some(), "the budget never refuses a file");
    assert!(budget.try_admit(1).is_none(), "but nothing runs beside it");
    drop(huge);
    assert_eq!(budget.load(), (0, 0));
    // An unknown cost is counted as the whole budget: alone, then.
    let unknown = budget.try_admit(u64::MAX);
    assert!(unknown.is_some());
    assert!(budget.try_admit(1).is_none());
}

/// Two 100 MP images of 3.6 GiB each do not fit in 6 GiB together: the second starts only when the first ends.
#[test]
fn a_decode_that_does_not_fit_waits_for_the_one_running() {
    let budget = Arc::new(Budget::new(6 * GIB));
    let cost = 3_600_000_000;
    let first = budget.admit(cost);
    let running = Arc::new(AtomicUsize::new(1));
    let (started, second_started) = mpsc::channel();
    let second = {
        let (budget, running) = (Arc::clone(&budget), Arc::clone(&running));
        thread::spawn(move || {
            let permit = budget.admit(cost);
            // Never two at once.
            let together = running.fetch_add(1, Ordering::SeqCst) + 1;
            let _ = started.send(together);
            drop(permit);
        })
    };
    assert!(
        second_started.recv_timeout(SETTLE).is_err(),
        "the second decode must wait while the first runs"
    );
    assert_eq!(budget.load(), (1, cost));
    running.fetch_sub(1, Ordering::SeqCst);
    drop(first);
    assert_eq!(second_started.recv_timeout(Duration::from_secs(5)), Ok(1));
    assert!(second.join().is_ok());
    assert_eq!(budget.load(), (0, 0));
}

/// A large decode that waits is not overtaken by small ones that would fit: they are admitted in order.
#[test]
fn decodes_are_admitted_in_the_order_they_asked() {
    let budget = Arc::new(Budget::new(6 * GIB));
    let running = budget.admit(4 * GIB);
    let (admitted, order) = mpsc::channel();
    let large = {
        let (budget, admitted) = (Arc::clone(&budget), admitted.clone());
        thread::spawn(move || {
            let permit = budget.admit(5 * GIB);
            let _ = admitted.send("large");
            thread::sleep(SETTLE);
            drop(permit);
        })
    };
    // Let the large one take its place in the queue.
    thread::sleep(SETTLE);
    // The small one fits beside the decode running, not beside the large one: once the large one is admitted,
    // the small one can only follow it, so the order the test reads is the order of admission and not a race
    // between two threads that were admitted together.
    assert!(
        budget.try_admit(2 * GIB).is_none(),
        "a small decode does not jump the queue, though it would fit"
    );
    let small = {
        let budget = Arc::clone(&budget);
        thread::spawn(move || {
            let permit = budget.admit(2 * GIB);
            let _ = admitted.send("small");
            drop(permit);
        })
    };
    assert!(
        order.recv_timeout(SETTLE).is_err(),
        "both wait for the running decode"
    );
    drop(running);
    assert_eq!(order.recv_timeout(Duration::from_secs(5)), Ok("large"));
    assert_eq!(order.recv_timeout(Duration::from_secs(5)), Ok("small"));
    assert!(large.join().is_ok() && small.join().is_ok());
    assert_eq!(budget.load(), (0, 0));
}

/// Small decodes behind one another are all admitted as soon as they fit, without waiting for each other to end.
#[test]
fn several_waiting_decodes_that_fit_start_together() {
    let budget = Arc::new(Budget::new(6 * GIB));
    let blocker = budget.admit(6 * GIB);
    let (admitted, count) = mpsc::channel();
    let (release, held) = mpsc::channel::<()>();
    let held = Arc::new(std::sync::Mutex::new(held));
    let waiting: Vec<_> = (0..3)
        .map(|_| {
            let (budget, admitted, held) = (Arc::clone(&budget), admitted.clone(), Arc::clone(&held));
            thread::spawn(move || {
                let permit = budget.admit(2 * GIB);
                let _ = admitted.send(());
                // Hold the permit until the test has counted the three of them.
                let _ = held.lock().map(|held| held.recv());
                drop(permit);
            })
        })
        .collect();
    thread::sleep(SETTLE);
    drop(blocker);
    for _ in 0..3 {
        assert!(count.recv_timeout(Duration::from_secs(5)).is_ok());
    }
    assert_eq!(budget.load(), (3, 6 * GIB));
    drop(release);
    for thread in waiting {
        assert!(thread.join().is_ok());
    }
}

/// A decode given up while it waits leaves the queue at once, and the one behind it takes its turn.
#[test]
fn a_decode_given_up_while_it_waits_lets_the_next_one_through() {
    let budget = Arc::new(Budget::new(GIB));
    let running = budget.admit(GIB);
    let wanted = Arc::new(AtomicBool::new(true));
    let (answers, answered) = mpsc::channel();
    let given_up = {
        let (budget, wanted, answers) = (Arc::clone(&budget), Arc::clone(&wanted), answers.clone());
        thread::spawn(move || {
            let permit = budget.admit_while(GIB, &|| wanted.load(Ordering::SeqCst));
            let _ = answers.send(("given up", permit.is_some()));
        })
    };
    thread::sleep(SETTLE);
    let behind = {
        let budget = Arc::clone(&budget);
        thread::spawn(move || {
            let permit = budget.admit_while(GIB, &|| true);
            let _ = answers.send(("behind", permit.is_some()));
        })
    };
    thread::sleep(SETTLE);
    assert!(answered.try_recv().is_err(), "both wait for the decode running");
    wanted.store(false, Ordering::SeqCst);
    budget.wake();
    assert_eq!(
        answered.recv_timeout(SETTLE * 10),
        Ok(("given up", false)),
        "it leaves without waiting for room"
    );
    assert!(
        answered.try_recv().is_err(),
        "the one behind still waits for room"
    );
    drop(running);
    assert_eq!(answered.recv_timeout(SETTLE * 10), Ok(("behind", true)));
    for thread in [given_up, behind] {
        assert!(thread.join().is_ok());
    }
    assert_eq!(budget.load(), (0, 0));
    assert!(budget.try_admit(1).is_some(), "nobody is left in the queue");
}

/// A decode given up further back in the queue is skipped when its turn comes.
#[test]
fn a_decode_given_up_behind_another_is_skipped_at_its_turn() {
    let budget = Arc::new(Budget::new(GIB));
    let running = budget.admit(GIB);
    let wanted = Arc::new(AtomicBool::new(true));
    let (answers, answered) = mpsc::channel();
    let wait = |name: &'static str, wanted: Option<Arc<AtomicBool>>| {
        let (budget, answers) = (Arc::clone(&budget), answers.clone());
        let thread = thread::spawn(move || {
            let permit = budget.admit_while(GIB, &|| {
                wanted.as_ref().is_none_or(|wanted| wanted.load(Ordering::SeqCst))
            });
            let _ = answers.send((name, permit.is_some()));
            // Held until the test has seen who ran.
            thread::sleep(SETTLE);
        });
        thread::sleep(SETTLE);
        thread
    };
    let threads = [
        wait("first", None),
        wait("given up", Some(Arc::clone(&wanted))),
        wait("last", None),
    ];
    wanted.store(false, Ordering::SeqCst);
    budget.wake();
    assert_eq!(answered.recv_timeout(SETTLE * 10), Ok(("given up", false)));
    drop(running);
    assert_eq!(answered.recv_timeout(SETTLE * 10), Ok(("first", true)));
    assert_eq!(
        answered.recv_timeout(SETTLE * 10),
        Ok(("last", true)),
        "its place is skipped"
    );
    for thread in threads {
        assert!(thread.join().is_ok());
    }
    assert_eq!(budget.load(), (0, 0));
}
