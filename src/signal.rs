use crate::error::{CliError, Result};
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use tokio::sync::Notify;

const INTERRUPTED_MESSAGE: &str = "Operation interrupted by user (Ctrl+C)";

/// Coordinates graceful Ctrl+C cancellation with critical-section shielding.
///
/// Operations outside a critical section are cancelled immediately on Ctrl+C so
/// Rust `Drop` handlers clean up spinners and temporary files and the CLI exits
/// with standard status code `130`. Critical sections (such as atomic binary
/// replacement during `aecli update`) acquire a guard that defers exit until
/// the critical section completes or rolls back safely.
pub(crate) struct SignalShield {
    active: AtomicUsize,
    interrupted: AtomicBool,
    released: Notify,
}

impl SignalShield {
    pub(crate) fn new() -> Self {
        Self {
            active: AtomicUsize::new(0),
            interrupted: AtomicBool::new(false),
            released: Notify::new(),
        }
    }

    pub(crate) fn enter(&self) -> CriticalSectionGuard<'_> {
        self.active.fetch_add(1, Ordering::SeqCst);
        CriticalSectionGuard { shield: self }
    }

    pub(crate) fn enter_owned(self: &Arc<Self>) -> OwnedCriticalSectionGuard {
        self.active.fetch_add(1, Ordering::SeqCst);
        OwnedCriticalSectionGuard {
            shield: Arc::clone(self),
        }
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst) > 0
    }

    pub(crate) fn is_interrupted(&self) -> bool {
        self.interrupted.load(Ordering::SeqCst)
    }

    pub(crate) fn mark_interrupted(&self) {
        self.interrupted.store(true, Ordering::SeqCst);
    }

    pub(crate) fn check_interrupted(&self) -> Result<()> {
        if self.is_interrupted() {
            return Err(CliError::Interrupted(INTERRUPTED_MESSAGE.to_string()));
        }
        Ok(())
    }

    pub(crate) async fn wait_until_unshielded(&self) {
        loop {
            let notified = self.released.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if !self.is_active() {
                return;
            }
            notified.await;
        }
    }

    fn exit_critical_section(&self) {
        if self.active.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.released.notify_waiters();
        }
    }
}

pub(crate) struct CriticalSectionGuard<'a> {
    shield: &'a SignalShield,
}

impl Drop for CriticalSectionGuard<'_> {
    fn drop(&mut self) {
        self.shield.exit_critical_section();
    }
}

pub(crate) struct OwnedCriticalSectionGuard {
    shield: Arc<SignalShield>,
}

impl Drop for OwnedCriticalSectionGuard {
    fn drop(&mut self) {
        self.shield.exit_critical_section();
    }
}

static GLOBAL_SHIELD: OnceLock<Arc<SignalShield>> = OnceLock::new();

pub(crate) fn global_shield() -> &'static Arc<SignalShield> {
    GLOBAL_SHIELD.get_or_init(|| Arc::new(SignalShield::new()))
}

pub(crate) async fn run_with_ctrl_c<F>(command: F) -> Result<()>
where
    F: Future<Output = Result<()>>,
{
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::warn!(error = %err, "failed to listen for ctrl+c signal");
            std::future::pending::<()>().await;
        }
    };
    run_with_signal(command, ctrl_c, global_shield()).await
}

pub(crate) async fn run_with_signal<F, S>(
    command: F,
    shutdown_signal: S,
    shield: &SignalShield,
) -> Result<()>
where
    F: Future<Output = Result<()>>,
    S: Future<Output = ()>,
{
    tokio::pin!(command);
    tokio::pin!(shutdown_signal);

    let interrupted = tokio::select! {
        biased;
        res = &mut command => return res,
        () = &mut shutdown_signal => {
            shield.mark_interrupted();
            true
        }
    };

    if interrupted && shield.is_active() {
        tracing::warn!("ctrl+c received during critical section; waiting for safe completion");
        let unshielded = shield.wait_until_unshielded();
        tokio::pin!(unshielded);
        tokio::select! {
            biased;
            res = &mut command => {
                res?;
            }
            () = &mut unshielded => {}
        }
    }

    Err(CliError::Interrupted(INTERRUPTED_MESSAGE.to_string()))
}

#[cfg(test)]
#[path = "signal.tests.rs"]
mod tests;
