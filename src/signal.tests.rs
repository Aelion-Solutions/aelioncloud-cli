use super::{global_shield, run_with_signal, SignalShield};
use crate::error::{CliError, EXIT_CODE_INTERRUPTED};
use crate::utils::create_spinner;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tempfile::NamedTempFile;
use tokio::sync::{oneshot, Notify};

#[tokio::test]
async fn run_with_signal_passes_through_ok_and_error_when_not_interrupted() {
    let shield = SignalShield::new();
    assert!(!shield.is_active());
    assert!(!shield.is_interrupted());
    shield.check_interrupted().unwrap();
    global_shield().check_interrupted().unwrap();

    let ok_res = run_with_signal(async { Ok(()) }, std::future::pending(), &shield).await;
    assert!(ok_res.is_ok());

    let err_res = run_with_signal(
        async { Err(CliError::Api("upstream error".to_string())) },
        std::future::pending(),
        &shield,
    )
    .await;
    assert!(matches!(err_res, Err(CliError::Api(_))));
}

#[tokio::test]
async fn run_with_signal_cancels_immediately_cleans_up_temp_files_and_spinners_with_exit_130() {
    let shield = SignalShield::new();
    let (tx, rx) = oneshot::channel::<()>();
    let started = Arc::new(Notify::new());
    let started_clone = Arc::clone(&started);

    let temp_dir = tempfile::tempdir().unwrap();
    let tracked_path = Arc::new(std::sync::Mutex::new(None::<std::path::PathBuf>));
    let tracked_path_clone = Arc::clone(&tracked_path);

    let spinner_finished = Arc::new(AtomicBool::new(false));
    let spinner_finished_clone = Arc::clone(&spinner_finished);

    let dir_path = temp_dir.path().to_path_buf();
    let cmd = async move {
        let temp = NamedTempFile::new_in(&dir_path)?;
        *tracked_path_clone.lock().unwrap() = Some(temp.path().to_path_buf());

        let spinner = create_spinner(true, "Streaming...");
        struct DropObserver {
            flag: Arc<AtomicBool>,
        }
        impl Drop for DropObserver {
            fn drop(&mut self) {
                self.flag.store(true, Ordering::SeqCst);
            }
        }
        let _obs = DropObserver {
            flag: spinner_finished_clone,
        };
        let _keep_spinner = spinner;
        let _keep_temp = temp;

        started_clone.notify_one();
        std::future::pending::<()>().await;
        Ok(())
    };

    let trigger = async move {
        started.notified().await;
        let _ = tx.send(());
    };
    let signal_fut = async move {
        let _ = rx.await;
    };

    let (result, ()) = tokio::join!(run_with_signal(cmd, signal_fut, &shield), trigger);

    let err = result.unwrap_err();
    assert!(matches!(err, CliError::Interrupted(_)));
    assert_eq!(err.exit_code_u8(), EXIT_CODE_INTERRUPTED);
    assert!(shield.is_interrupted());
    assert!(matches!(
        shield.check_interrupted(),
        Err(CliError::Interrupted(_))
    ));
    assert!(spinner_finished.load(Ordering::SeqCst));

    let temp_file_path = tracked_path.lock().unwrap().clone().unwrap();
    assert!(
        !temp_file_path.exists(),
        "NamedTempFile must be deleted when command future is cancelled on Ctrl+C"
    );
}

#[tokio::test]
async fn run_with_signal_defers_ctrl_c_until_critical_section_completes() {
    let shield = Arc::new(SignalShield::new());
    let shield_for_cmd = Arc::clone(&shield);

    let entered = Arc::new(Notify::new());
    let entered_clone = Arc::clone(&entered);
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let swap_completed = Arc::new(AtomicBool::new(false));
    let swap_completed_clone = Arc::clone(&swap_completed);

    let (ctrl_c_tx, ctrl_c_rx) = oneshot::channel::<()>();

    let cmd = async move {
        let guard = shield_for_cmd.enter_owned();
        assert!(shield_for_cmd.is_active());
        entered_clone.notify_one();

        let done_flag = swap_completed_clone;
        tokio::task::spawn_blocking(move || {
            let _guard = guard;
            let _ = release_rx.recv();
            done_flag.store(true, Ordering::SeqCst);
        })
        .await
        .map_err(|err| CliError::Config(err.to_string()))?;

        // Simulate subsequent work after the critical section exits.
        std::future::pending::<()>().await;
        Ok(())
    };

    let swap_completed_for_driver = Arc::clone(&swap_completed);
    let driver = async move {
        entered.notified().await;
        // Fire Ctrl+C while critical section is active.
        let _ = ctrl_c_tx.send(());
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        // Critical section has not released yet, so swap_completed must still be false
        // and the command must NOT have been aborted early.
        assert!(!swap_completed_for_driver.load(Ordering::SeqCst));
        let _ = release_tx.send(());
    };

    let signal_fut = async move {
        let _ = ctrl_c_rx.await;
    };

    let (result, ()) = tokio::join!(run_with_signal(cmd, signal_fut, &shield), driver);

    let err = result.unwrap_err();
    assert!(matches!(err, CliError::Interrupted(_)));
    assert_eq!(err.exit_code_u8(), EXIT_CODE_INTERRUPTED);
    assert!(
        swap_completed.load(Ordering::SeqCst),
        "critical section must finish before returning Interrupted"
    );
    assert!(
        !shield.is_active(),
        "critical section guard must have released"
    );
}

#[tokio::test]
async fn run_with_signal_preserves_error_returned_inside_critical_section_during_ctrl_c() {
    let shield = Arc::new(SignalShield::new());
    let shield_for_cmd = Arc::clone(&shield);

    let entered = Arc::new(Notify::new());
    let entered_clone = Arc::clone(&entered);
    let release = Arc::new(Notify::new());
    let release_clone = Arc::clone(&release);
    let (ctrl_c_tx, ctrl_c_rx) = oneshot::channel::<()>();

    let cmd = async move {
        let _guard = shield_for_cmd.enter();
        entered_clone.notify_one();
        release_clone.notified().await;
        Err(CliError::Config("swap failed and rolled back".to_string()))
    };

    let driver = async move {
        entered.notified().await;
        let _ = ctrl_c_tx.send(());
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        release.notify_one();
    };

    let signal_fut = async move {
        let _ = ctrl_c_rx.await;
    };

    let (result, ()) = tokio::join!(run_with_signal(cmd, signal_fut, &shield), driver);

    let err = result.unwrap_err();
    assert!(matches!(err, CliError::Config(_)));
    assert!(err.to_string().contains("rolled back"));
}
