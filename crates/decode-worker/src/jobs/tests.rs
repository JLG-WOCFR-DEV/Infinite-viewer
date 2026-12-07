//! The job queue: order, and what giving a job up does at each point of its life.

use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use media_transport::Lease;

use super::{Cancelled, Job, Jobs};

fn job(id: u64) -> Job {
    let lease = Lease {
        slot: 0,
        generation: id,
    };
    Job::new(id, lease, PathBuf::from("a.avif"), 1, None)
}

#[test]
fn jobs_run_in_the_order_they_were_asked() {
    let jobs = Jobs::default();
    for id in [3, 1, 2] {
        jobs.push(job(id));
    }
    jobs.close();
    let order: Vec<u64> = std::iter::from_fn(|| jobs.next()).map(|job| job.id).collect();
    assert_eq!(order, [3, 1, 2], "and a closed queue is still emptied");
}

#[test]
fn a_job_given_up_while_it_waits_never_starts() {
    let jobs = Jobs::default();
    for id in [1, 2, 3] {
        jobs.push(job(id));
    }
    let given_up = match jobs.cancel(2) {
        Cancelled::BeforeItStarted(job) => Some((job.id, job.wanted())),
        Cancelled::WhileItRuns | Cancelled::Unknown => None,
    };
    assert_eq!(
        given_up,
        Some((2, false)),
        "job 2 waited, and comes out with its flag set"
    );
    assert!(
        matches!(jobs.cancel(2), Cancelled::Unknown),
        "it is answered for once"
    );
    jobs.close();
    let order: Vec<u64> = std::iter::from_fn(|| jobs.next()).map(|job| job.id).collect();
    assert_eq!(order, [1, 3]);
}

#[test]
fn a_job_given_up_while_it_runs_sees_its_flag() {
    let jobs = Jobs::default();
    jobs.push(job(7));
    let running = jobs.next();
    assert_eq!(running.as_ref().map(Job::wanted), Some(true));
    assert!(matches!(jobs.cancel(7), Cancelled::WhileItRuns));
    assert_eq!(running.as_ref().map(Job::wanted), Some(false));
    // Giving it up twice changes nothing, and once it is answered it is unknown.
    assert!(matches!(jobs.cancel(7), Cancelled::WhileItRuns));
    jobs.answered(7);
    assert!(matches!(jobs.cancel(7), Cancelled::Unknown));
    assert!(matches!(jobs.cancel(99), Cancelled::Unknown), "a job never asked");
}

#[test]
fn a_decode_thread_waits_for_a_job_and_ends_when_the_queue_closes() {
    let jobs = Arc::new(Jobs::default());
    let thread = {
        let jobs = Arc::clone(&jobs);
        thread::spawn(move || {
            let first = jobs.next().map(|job| job.id);
            (first, jobs.next().map(|job| job.id))
        })
    };
    thread::sleep(Duration::from_millis(100));
    assert!(!thread.is_finished(), "it waits");
    jobs.push(job(5));
    thread::sleep(Duration::from_millis(100));
    assert!(!thread.is_finished(), "it waits for the next one");
    jobs.close();
    assert_eq!(thread.join().ok(), Some((Some(5), None)));
}
