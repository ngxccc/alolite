use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use tokio::sync::{watch, Semaphore};

const DELIVERY_ACK_MAX_CONCURRENCY: usize = 16;
use tokio::task::JoinSet;

/// RAII guard for `AtomicBool` in-flight flags so early returns, cancellations, or panics
/// can never permanently wedge a flag to `true`.
pub(super) struct AtomicFlagGuard<'a> {
    flag: &'a AtomicBool,
}

impl<'a> AtomicFlagGuard<'a> {
    pub(super) fn try_acquire(flag: &'a AtomicBool) -> Option<Self> {
        (!flag.swap(true, Ordering::AcqRel)).then_some(Self { flag })
    }
}

impl Drop for AtomicFlagGuard<'_> {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

/// Resolves once `rx` observes `true` or its sender is dropped.
pub(super) async fn wait_cancelled(rx: &mut watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    while rx.changed().await.is_ok() {
        if *rx.borrow() {
            return;
        }
    }
}

/// Owns structured cancellation (`watch`) and tracked background/account tasks (`JoinSet`)
/// for a `CoreEngine` instance without adding external crates.
pub(super) struct EngineLifecycle {
    root_tx: watch::Sender<bool>,
    account_tx: StdMutex<watch::Sender<bool>>,
    background_tasks: StdMutex<JoinSet<()>>,
    account_tasks: StdMutex<JoinSet<()>>,
    delivery_ack_sem: Arc<Semaphore>,
}

impl EngineLifecycle {
    pub(super) fn new() -> Self {
        let (root_tx, _) = watch::channel(false);
        let (account_tx, _) = watch::channel(false);
        Self {
            root_tx,
            account_tx: StdMutex::new(account_tx),
            background_tasks: StdMutex::new(JoinSet::new()),
            account_tasks: StdMutex::new(JoinSet::new()),
            delivery_ack_sem: Arc::new(Semaphore::new(DELIVERY_ACK_MAX_CONCURRENCY)),
        }
    }

    pub(super) fn delivery_ack_semaphore(&self) -> Arc<Semaphore> {
        Arc::clone(&self.delivery_ack_sem)
    }

    pub(super) fn is_shutdown(&self) -> bool {
        *self.root_tx.borrow()
    }

    pub(super) fn root_rx(&self) -> watch::Receiver<bool> {
        self.root_tx.subscribe()
    }

    pub(super) fn account_rx(&self) -> watch::Receiver<bool> {
        self.account_tx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .subscribe()
    }

    pub(super) fn spawn_background<F>(&self, fut: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        if self.is_shutdown() {
            return;
        }
        let mut set = self
            .background_tasks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Reap finished tasks so the JoinSet stays bounded across long sessions.
        while set.try_join_next().is_some() {}
        set.spawn(fut);
    }

    pub(super) fn spawn_account<F>(&self, fut: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        if self.is_shutdown() {
            return;
        }
        let mut set = self
            .account_tasks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while set.try_join_next().is_some() {}
        set.spawn(fut);
    }

    /// Cancels the active account scope (including any per-account WS/sync tasks), installs a fresh
    /// account scope for the next login/switch, and drains tracked account tasks up to `timeout`.
    pub(super) async fn cancel_and_drain_account_tasks(&self, timeout: Duration) {
        let old_tx = {
            let mut guard = self
                .account_tx
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let (fresh_tx, _) = watch::channel(self.is_shutdown());
            std::mem::replace(&mut *guard, fresh_tx)
        };
        let _ = old_tx.send_replace(true);

        let mut account_set = {
            let mut guard = self
                .account_tasks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut *guard)
        };

        #[allow(
            clippy::let_underscore_must_use,
            reason = "bounded drain timeout falls through to abort_all"
        )]
        let _ = tokio::time::timeout(timeout, async {
            while account_set.join_next().await.is_some() {}
        })
        .await;
        account_set.abort_all();
    }

    /// Signals root and account cancellation so loops begin exiting immediately.
    pub(super) fn signal_shutdown(&self) {
        let _ = self.root_tx.send_replace(true);
        let guard = self
            .account_tx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = guard.send_replace(true);
    }

    /// Signals cancellation and drains all tracked account and background tasks up to `timeout`,
    /// aborting any stragglers once the deadline elapses.
    pub(super) async fn shutdown(&self, timeout: Duration) {
        self.signal_shutdown();

        let mut account_set = {
            let mut guard = self
                .account_tasks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut *guard)
        };
        let mut bg_set = {
            let mut guard = self
                .background_tasks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut *guard)
        };

        #[allow(
            clippy::let_underscore_must_use,
            reason = "bounded shutdown timeout falls through to abort_all"
        )]
        let _ = tokio::time::timeout(timeout, async {
            while account_set.join_next().await.is_some() {}
            while bg_set.join_next().await.is_some() {}
        })
        .await;
        account_set.abort_all();
        bg_set.abort_all();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn atomic_flag_guard_resets_on_drop_and_panic() {
        let flag = AtomicBool::new(false);
        {
            let guard = AtomicFlagGuard::try_acquire(&flag).expect("first acquire succeeds");
            assert!(flag.load(Ordering::Acquire));
            assert!(AtomicFlagGuard::try_acquire(&flag).is_none());
            drop(guard);
        }
        assert!(!flag.load(Ordering::Acquire));

        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = AtomicFlagGuard::try_acquire(&flag).expect("re-acquire succeeds");
            assert!(flag.load(Ordering::Acquire));
            panic!("simulated panic while guard held");
        }));
        assert!(panicked.is_err());
        assert!(!flag.load(Ordering::Acquire));
        assert!(AtomicFlagGuard::try_acquire(&flag).is_some());
    }

    #[tokio::test]
    async fn engine_lifecycle_cancels_and_drains_account_and_background_tasks() {
        let lifecycle = EngineLifecycle::new();
        let account_exited = Arc::new(AtomicBool::new(false));
        let bg_exited = Arc::new(AtomicBool::new(false));

        let mut account_rx = lifecycle.account_rx();
        let account_flag = Arc::clone(&account_exited);
        lifecycle.spawn_account(async move {
            wait_cancelled(&mut account_rx).await;
            account_flag.store(true, Ordering::Release);
        });

        let mut root_rx = lifecycle.root_rx();
        let bg_flag = Arc::clone(&bg_exited);
        lifecycle.spawn_background(async move {
            wait_cancelled(&mut root_rx).await;
            bg_flag.store(true, Ordering::Release);
        });

        tokio::task::yield_now().await;

        // Rotating account scope cancels account tasks while keeping root background tasks alive.
        lifecycle
            .cancel_and_drain_account_tasks(Duration::from_millis(200))
            .await;
        assert!(account_exited.load(Ordering::Acquire));
        assert!(!bg_exited.load(Ordering::Acquire));

        // Fresh account scope is not cancelled until shutdown.
        let fresh_account_rx = lifecycle.account_rx();
        assert!(!*fresh_account_rx.borrow());

        lifecycle.shutdown(Duration::from_millis(200)).await;
        assert!(bg_exited.load(Ordering::Acquire));
        assert!(lifecycle.is_shutdown());
    }

    #[tokio::test]
    async fn engine_lifecycle_shutdown_bounds_unresponsive_task_within_timeout() {
        let lifecycle = EngineLifecycle::new();
        lifecycle.spawn_background(async {
            // Deliberately ignore cancellation to verify bounded timeout + abort_all.
            std::future::pending::<()>().await;
        });

        let started = Instant::now();
        lifecycle.shutdown(Duration::from_millis(60)).await;
        let elapsed = started.elapsed();

        assert!(
            elapsed < Duration::from_millis(300),
            "shutdown should complete promptly after bounded timeout, took {elapsed:?}"
        );
        assert!(lifecycle.is_shutdown());
    }
}
