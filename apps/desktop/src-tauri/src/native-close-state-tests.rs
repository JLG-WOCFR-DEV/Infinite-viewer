use super::*;
use std::{future::Future, pin::Pin, task::Poll, time::Duration};
type TestResult = Result<(), Box<dyn std::error::Error>>;

#[derive(Default)]
struct Fixture {
    state: NativeCloseState,
    application: Arc<NativeAdmission>,
    document: Arc<NativeAdmission>,
}
impl Fixture {
    fn request(&self, target: CloseTarget) -> Result<CloseWork, String> {
        self.state
            .request(target, &self.application, &self.document)?
            .ok_or_else(|| "missing producer".into())
    }
    fn closed(&self) {
        assert!(self.application.activity().is_err());
        assert!(self.document.activity().is_err());
        assert!(self.document.depart().is_err());
    }
}
async fn pending<T>(mut future: Pin<&mut impl Future<Output = T>>) -> bool {
    std::future::poll_fn(|cx| Poll::Ready(future.as_mut().poll(cx).is_pending())).await
}

#[test]
fn shutdown_supersedes_navigation_and_cannot_be_superseded_back() -> TestResult {
    let f = Fixture::default();
    let navigation = f.document.depart()?;
    let work = f.request(CloseTarget::Window)?;
    assert!(navigation.current().is_err());
    drop(navigation);
    f.closed();
    assert!(!f.state.allows_exit());
    f.state.recovered(work, None)?;
    assert!(f.document.depart().is_ok());
    assert!(f.application.activity().is_ok());
    Ok(())
}

#[tokio::test]
async fn repeated_close_has_one_decision_and_quit_only_promotes() -> TestResult {
    let f = Fixture::default();
    let mut work = f.request(CloseTarget::Window)?;
    for target in [CloseTarget::Window, CloseTarget::Application, CloseTarget::Window] {
        assert!(f.state.request(target, &f.application, &f.document)?.is_none());
    }
    assert_eq!(f.state.snapshot()?.target, Some(CloseTarget::Application));
    assert_eq!(f.state.snapshot()?.revision, "2");
    f.state.decide(work.id, true)?;
    f.state.decide(work.id, true)?;
    assert!(f.state.decide(work.id, false).is_err());
    assert!(f.state.decide(Uuid::new_v4(), true).is_err());
    assert!((&mut work.decision).await?);
    f.state.draining(work.id)?;
    assert_eq!(f.state.prepared(work.id)?, CloseTarget::Application);
    drop(work);
    f.closed();
    assert!(f.state.allows_exit());
    Ok(())
}

#[tokio::test]
async fn prepared_and_closing_retain_both_gates_after_producer_returns() -> TestResult {
    let f = Fixture::default();
    let mut work = f.request(CloseTarget::Window)?;
    assert!(f.state.prepared(work.id).is_err());
    assert!(f.state.closing(work.id).is_err());
    assert!(f.state.draining(work.id).is_err());
    f.state.decide(work.id, true)?;
    assert!((&mut work.decision).await?);
    f.state.draining(work.id)?;
    assert!(!f.state.allows_exit());
    let application = work.application.drain(Duration::from_secs(1)).await?;
    let document = work.document.drain(Duration::from_secs(1)).await?;
    f.state.prepared(work.id)?;
    f.closed();
    assert!(f.state.allows_exit());
    assert_eq!(f.state.closing(work.id)?, CloseTarget::Window);
    assert_eq!(f.state.closing(work.id)?, CloseTarget::Window);
    drop((application, document, work));
    f.closed();
    assert!(f.state.allows_exit()); // includes ExitRequested(None) after Destroyed
    Ok(())
}

#[test]
fn cancelled_or_failed_attempt_cannot_authorize_its_successor() -> TestResult {
    let f = Fixture::default();
    let first = f.request(CloseTarget::Window)?;
    let old = first.id;
    f.state.decide(old, false)?;
    let recovered = f.state.recovered(first, None)?;
    assert_eq!(recovered.phase, ClosePhase::Idle);
    assert!(recovered.request_id.is_none());
    let second = f.request(CloseTarget::Application)?;
    assert_ne!(old, second.id);
    assert!(f.state.decide(old, true).is_err());
    f.closed();
    let failed = f.state.recovered(second, Some("close failed".into()))?;
    assert_eq!(failed.phase, ClosePhase::Failed);
    assert!(!f.state.allows_exit());
    assert!(f.application.activity().is_ok());
    assert!(f.document.activity().is_ok());
    assert!(f.request(CloseTarget::Window).is_ok());
    Ok(())
}

#[tokio::test]
async fn shutdown_waits_for_previously_admitted_application_and_document_work() -> TestResult {
    let f = Fixture::default();
    let application = f.application.activity()?;
    let document = f.document.activity()?;
    let work = f.request(CloseTarget::Application)?;
    {
        let mut app_wait = std::pin::pin!(work.application.drain(Duration::from_secs(1)));
        let mut doc_wait = std::pin::pin!(work.document.drain(Duration::from_secs(1)));
        assert!(pending(app_wait.as_mut()).await);
        assert!(pending(doc_wait.as_mut()).await);
        drop(application);
        drop(app_wait.await?);
        assert!(pending(doc_wait.as_mut()).await);
        drop(document);
        drop(doc_wait.await?);
    }
    f.closed();
    f.state.recovered(work, None)?;
    Ok(())
}

#[tokio::test]
async fn failed_recovery_does_not_release_an_outstanding_exclusive_writer() -> TestResult {
    let f = Fixture::default();
    let work = f.request(CloseTarget::Window)?;
    let producer = work.document.drain(Duration::from_secs(1)).await?;
    f.state.recovered(work, Some("save result unknown".into()))?;
    assert!(f.document.activity().is_err());
    let retry = f.request(CloseTarget::Window)?;
    {
        let mut wait = std::pin::pin!(retry.document.drain(Duration::from_secs(1)));
        assert!(pending(wait.as_mut()).await);
        drop(producer);
        drop(wait.await?);
    }
    f.state.recovered(retry, None)?;
    assert!(f.document.activity().is_ok());
    Ok(())
}

#[test]
fn close_failure_revokes_exit_permission_before_restoring_workers() -> TestResult {
    let f = Fixture::default();
    let work = f.request(CloseTarget::Window)?;
    f.state.decide(work.id, true)?;
    f.state.draining(work.id)?;
    f.state.prepared(work.id)?;
    f.state.closing(work.id)?;
    assert!(f.state.allows_exit());
    f.state.recovering(work.id)?;
    assert!(!f.state.allows_exit());
    assert!(
        f.state
            .request(CloseTarget::Application, &f.application, &f.document)?
            .is_none()
    );
    f.closed();
    assert!(f.state.closing(work.id).is_err());
    f.state.recovered(work, Some("window close failed".into()))?;
    assert!(f.application.activity().is_ok());
    Ok(())
}
