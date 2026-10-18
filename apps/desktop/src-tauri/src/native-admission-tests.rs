use super::*;
use std::{pin::Pin, task::Poll};
type TestResult = Result<(), Box<dyn std::error::Error>>;

#[tokio::test]
async fn recovery_never_supersedes_navigation_close_or_an_owned_phase() -> TestResult {
    let gate = Arc::new(NativeAdmission::default());
    let accepted = gate.activity()?;
    let navigation = gate.depart()?;
    assert!(gate.recover().is_err());
    navigation.current()?;
    drop(accepted);
    let phase = navigation.drain(Duration::from_secs(1)).await?;
    assert!(gate.recover().is_err());
    navigation.current()?;
    drop(navigation);
    assert!(gate.recover().is_err());
    drop(phase);
    let recovery = gate.recover()?;
    let navigation = gate.depart()?;
    assert!(recovery.current().is_err());
    drop(recovery);
    navigation.current()?;
    drop(navigation);
    let close = gate.shutdown()?;
    assert!(gate.recover().is_err());
    close.current()?;
    Ok(())
}

async fn pending<T>(mut future: Pin<&mut impl Future<Output = T>>) -> bool {
    std::future::poll_fn(|cx| Poll::Ready(future.as_mut().poll(cx).is_pending())).await
}

#[tokio::test]
async fn admission_closes_before_wait_and_drains_every_owned_activity() -> TestResult {
    let gate = Arc::new(NativeAdmission::default());
    let first = gate.activity()?;
    let second = gate.activity()?;
    let departure = gate.depart()?;
    assert!(gate.activity().is_err());
    let phase = {
        let mut drained = std::pin::pin!(departure.drain(Duration::from_secs(1)));
        assert!(pending(drained.as_mut()).await);
        drop(first);
        assert!(pending(drained.as_mut()).await);
        drop(second);
        drained.await?
    };
    assert!(gate.activity().is_err());
    drop(phase);
    assert!(gate.activity().is_err()); // still waiting for the destination install
    drop(departure);
    assert!(gate.activity().is_ok());
    Ok(())
}

#[tokio::test]
async fn latest_departure_supersedes_only_destination_not_producer() -> TestResult {
    let gate = Arc::new(NativeAdmission::default());
    let activity = gate.activity()?;
    let old = gate.depart()?;
    let latest = gate.depart()?;
    assert!(old.current().is_err());
    assert!(old.drain(Duration::from_secs(1)).await.is_err());
    drop(old);
    assert!(gate.activity().is_err());
    {
        let mut drained = std::pin::pin!(latest.drain(Duration::from_secs(1)));
        assert!(pending(drained.as_mut()).await);
        drop(activity);
        drop(drained.await?);
    }
    latest.current()?;
    drop(latest);
    assert!(gate.activity().is_ok());
    Ok(())
}

#[tokio::test]
async fn cancelling_ipc_cannot_release_the_native_producer() -> TestResult {
    let gate = Arc::new(NativeAdmission::default());
    let activity = gate.activity()?;
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let (finish_tx, finish_rx) = tokio::sync::oneshot::channel();
    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    let waiter = tokio::spawn(activity.run(async move {
        let _ = started_tx.send(());
        finish_rx.await.map_err(|_| "missing producer release")?;
        let _ = done_tx.send(());
        Ok(())
    }));
    started_rx.await?;
    waiter.abort();
    let _ = waiter.await;
    let departure = gate.depart()?;
    let mut drained = std::pin::pin!(departure.drain(Duration::from_secs(1)));
    assert!(pending(drained.as_mut()).await);
    finish_tx.send(()).map_err(|()| "producer vanished")?;
    done_rx.await?;
    drop(drained.await?);
    Ok(())
}

#[tokio::test]
async fn exclusive_save_retains_the_barrier_after_cancelled_departure() -> TestResult {
    let gate = Arc::new(NativeAdmission::default());
    let old = gate.depart()?;
    let phase = old.drain(Duration::from_secs(1)).await?;
    let producer = WritePermit::Departure(phase.clone());
    drop(phase);
    drop(old);
    assert!(gate.activity().is_err());
    let latest = gate.depart()?;
    let mut drained = std::pin::pin!(latest.drain(Duration::from_secs(1)));
    assert!(pending(drained.as_mut()).await);
    assert!(producer.belongs_to(&gate));
    drop(producer);
    drop(drained.await?);
    Ok(())
}

#[tokio::test]
async fn timeout_preserves_the_activity_and_allows_a_later_drain() -> TestResult {
    let gate = Arc::new(NativeAdmission::default());
    let activity = gate.activity()?;
    let old = gate.depart()?;
    assert!(old.drain(Duration::ZERO).await.is_err());
    drop(old);
    let next = gate.depart()?;
    let mut drained = std::pin::pin!(next.drain(Duration::from_secs(1)));
    assert!(pending(drained.as_mut()).await);
    drop(activity);
    drop(drained.await?);
    Ok(())
}

#[tokio::test]
async fn only_the_same_admission_owner_can_continue_an_accepted_write() -> TestResult {
    let gate = Arc::new(NativeAdmission::default());
    let foreign = Arc::new(NativeAdmission::default());
    let activity = WritePermit::Activity(gate.activity()?);
    assert!(activity.belongs_to(&gate));
    assert!(!activity.belongs_to(&foreign));
    let departure = gate.depart()?;
    drop(activity);
    let phase = WritePermit::Departure(departure.drain(Duration::from_secs(1)).await?);
    assert!(phase.belongs_to(&gate));
    assert!(!phase.belongs_to(&foreign));
    Ok(())
}

#[tokio::test]
async fn dropping_a_stale_install_cannot_reopen_new_departure() -> TestResult {
    let gate = Arc::new(NativeAdmission::default());
    let old = gate.depart()?;
    drop(old.drain(Duration::from_secs(1)).await?);
    let installer = old.clone();
    drop(old);
    let newer = gate.depart()?;
    drop(installer);
    assert!(gate.activity().is_err());
    newer.current()?;
    drop(newer);
    assert!(gate.activity().is_ok());
    Ok(())
}

#[tokio::test]
async fn background_intake_waits_until_the_last_exclusive_producer_releases() -> TestResult {
    let gate = Arc::new(NativeAdmission::default());
    let departure = gate.depart()?;
    let phase = departure.drain(Duration::from_secs(1)).await?;
    let mut waiting = std::pin::pin!(gate.wait_activity());
    assert!(pending(waiting.as_mut()).await);
    drop(departure);
    assert!(pending(waiting.as_mut()).await);
    drop(phase);
    drop(waiting.await?);
    assert!(gate.activity().is_ok());
    Ok(())
}

#[tokio::test]
async fn cancelled_background_intake_neither_owns_work_nor_blocks_drain() -> TestResult {
    let gate = Arc::new(NativeAdmission::default());
    let departure = gate.depart()?;
    {
        let mut waiting = std::pin::pin!(gate.wait_activity());
        assert!(pending(waiting.as_mut()).await);
    }
    drop(departure.drain(Duration::from_secs(1)).await?);
    drop(departure);
    drop(gate.wait_activity().await?);
    Ok(())
}
