//! Clean exit: on `RunEvent::Exit` the reader thread is asked to stop and given up to 1.5 s to
//! say it has (it releases held keys and unplugs the virtual pad on its way out); then the
//! pad, the single-instance guard and the tray icon are let go.

use super::*;

/// Asks the reader thread to stop (so it releases keys and unplugs the virtual pad).
#[derive(Default)]
pub struct Shutdown {
    requested: AtomicBool,
    reader_done: AtomicBool,
}

/// Reader thread: true once the app is exiting; return from the loop.
pub fn shutting_down(app: &AppHandle) -> bool {
    app.try_state::<Shutdown>().is_some_and(|s| s.requested.load(Ordering::Relaxed))
}

/// Reader thread: it has dropped its outputs and pad and is about to end.
pub fn reader_stopped(app: &AppHandle) {
    if let Some(s) = app.try_state::<Shutdown>() {
        s.reader_done.store(true, Ordering::Relaxed);
    }
}

/// From `main`'s run loop.
pub fn on_run_event(app: &AppHandle, e: &RunEvent) {
    if let RunEvent::Exit = e {
        if let Some(s) = app.try_state::<Shutdown>() {
            s.requested.store(true, Ordering::Relaxed);
            let t = Instant::now();
            // The reader polls every ~4 ms (1 s while no controller is found).
            while !s.reader_done.load(Ordering::Relaxed) && t.elapsed() < Duration::from_millis(1500) {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        crate::features::pad::on_exit();
        single_instance::release();
        if let Some(sys) = app.try_state::<System>()
            && let Some(t) = sys.tray.lock().unwrap().take() {
                let _ = t.icon.set_visible(false);
            }
    }
}
