use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::oneshot;

type TestResult = Result<(), Box<dyn std::error::Error>>;
const LIMIT: Duration = Duration::from_secs(3);

fn request() -> Request {
    Request {
        kind: Kind::Recover,
        target: Target {
            checkpoint: Uuid::new_v4(),
            board_id: Uuid::new_v4(),
            installation_id: Uuid::new_v4(),
        },
    }
}
fn confirmation(request: Request) -> Confirmation {
    Confirmation {
        target: request.target,
        captured_sequence: "9007199254740993".into(),
    }
}

#[tokio::test]
async fn identical_recovery_joins_before_departure_and_survives_every_waiter() -> TestResult {
    let actions = Arc::new(Actions::default());
    let admission = Arc::new(crate::native_admission::NativeAdmission::default());
    let executions = Arc::new(AtomicUsize::new(0));
    let request = request();
    let (entered_tx, entered_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    let (done_tx, done_rx) = oneshot::channel();
    let producer_admission = Arc::clone(&admission);
    let calls = Arc::clone(&executions);
    let a = Arc::clone(&actions);
    let waiter = tokio::spawn(async move {
        a.run(request, move || async move {
            calls.fetch_add(1, Ordering::SeqCst);
            let departure = producer_admission.depart().map_err(|_| Failure::Unavailable)?;
            let phase = departure.drain(LIMIT).await.map_err(|_| Failure::Unavailable)?;
            entered_tx.send(()).map_err(|()| Failure::Unavailable)?;
            release_rx.await.map_err(|_| Failure::Unavailable)?;
            departure.current().map_err(|_| Failure::Stale)?;
            drop(phase);
            drop(departure);
            done_tx.send(()).map_err(|()| Failure::Unavailable)?;
            Ok(confirmation(request))
        })
        .await
    });
    tokio::time::timeout(LIMIT, entered_rx).await??;
    let calls = Arc::clone(&executions);
    let joined = actions.start_or_join(request, move || async move {
        calls.fetch_add(1, Ordering::SeqCst);
        Err(Failure::Invalid)
    })?;
    assert!(admission.activity().is_err());
    waiter.abort();
    assert!(waiter.await.is_err());
    drop(joined);
    release_tx.send(()).map_err(|()| "release lost")?;
    tokio::time::timeout(LIMIT, done_rx).await??;
    assert!(admission.activity().is_ok());
    assert_eq!(executions.load(Ordering::SeqCst), 1);
    Ok(())
}

#[tokio::test]
async fn shared_terminal_result_is_exact_and_each_key_field_excludes_other_work() -> TestResult {
    let actions = Arc::new(Actions::default());
    let request = request();
    let (release_tx, release_rx) = oneshot::channel();
    let mut first = actions.start_or_join(request, move || async move {
        release_rx.await.map_err(|_| Failure::Unavailable)?;
        Ok(confirmation(request))
    })?;
    let mut second = actions.start_or_join(request, || async { Err(Failure::Invalid) })?;
    let variants = [
        Request {
            kind: Kind::Retry,
            ..request
        },
        Request {
            target: Target {
                checkpoint: Uuid::new_v4(),
                ..request.target
            },
            ..request
        },
        Request {
            target: Target {
                board_id: Uuid::new_v4(),
                ..request.target
            },
            ..request
        },
        Request {
            target: Target {
                installation_id: Uuid::new_v4(),
                ..request.target
            },
            ..request
        },
    ];
    for other in variants {
        assert_eq!(
            actions.run(other, || async { Err(Failure::Invalid) }).await,
            Err(Failure::Busy)
        );
    }
    release_tx.send(()).map_err(|()| "release lost")?;
    tokio::time::timeout(LIMIT, first.changed()).await??;
    tokio::time::timeout(LIMIT, second.changed()).await??;
    assert_eq!(*first.borrow(), Some(Ok(confirmation(request))));
    assert_eq!(*second.borrow(), *first.borrow());
    assert_eq!(
        actions.run(variants[0], || async { Err(Failure::Stale) }).await,
        Err(Failure::Stale)
    );
    Ok(())
}

#[tokio::test]
async fn panic_before_future_creation_notifies_and_releases_only_its_slot() -> TestResult {
    let actions = Arc::new(Actions::default());
    let request = request();
    let result = tokio::time::timeout(
        LIMIT,
        actions.run(request, || -> std::future::Ready<ResultValue> {
            std::panic::resume_unwind(Box::new("injected producer loss"))
        }),
    )
    .await?;
    assert_eq!(result, Err(Failure::Unavailable));
    assert_eq!(
        actions
            .run(request, move || async move { Ok(confirmation(request)) })
            .await,
        Ok(confirmation(request))
    );
    Ok(())
}

#[tokio::test]
async fn ordinary_error_is_shared_and_invalid_identity_never_starts_work() -> TestResult {
    let actions = Arc::new(Actions::default());
    let request = request();
    let (tx, rx) = oneshot::channel();
    let mut first = actions.start_or_join(request, || async {
        rx.await.map_err(|_| Failure::Unavailable)?;
        Err(Failure::Unconfirmed)
    })?;
    let mut second = actions.start_or_join(request, || async { Err(Failure::Invalid) })?;
    tx.send(()).map_err(|()| "release lost")?;
    tokio::time::timeout(LIMIT, first.changed()).await??;
    tokio::time::timeout(LIMIT, second.changed()).await??;
    assert_eq!(*first.borrow(), Some(Err(Failure::Unconfirmed)));
    assert_eq!(*second.borrow(), *first.borrow());
    let invalid = Request {
        target: Target {
            installation_id: Uuid::nil(),
            ..request.target
        },
        ..request
    };
    assert_eq!(
        actions.run(invalid, || async { Err(Failure::Stale) }).await,
        Err(Failure::Invalid)
    );
    Ok(())
}
