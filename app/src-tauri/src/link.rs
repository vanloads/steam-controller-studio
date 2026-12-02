//! The command link: lets any feature run a short job against the connected controller
//! without opening its own handle. Jobs are queued and executed on the reader thread with
//! the endpoint that is currently sending state (cable or puck slot).
//!
//! Long-running streams (haptic audio) still open their own handle; this is for quick
//! request/response commands like settings and LED colour.

use hidapi::HidDevice;
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;
use tauri::{AppHandle, Manager};

type Job = Box<dyn FnOnce(&HidDevice) + Send>;

pub struct Link {
    tx: Mutex<Sender<Job>>,
    rx: Mutex<Receiver<Job>>,
}

impl Default for Link {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { tx: Mutex::new(tx), rx: Mutex::new(rx) }
    }
}

const NOT_CONNECTED: &str = "Controller not connected. Turn it on first.";

impl Link {
    /// Runs `f` with the live controller and waits for its result (up to 3 s).
    /// Blocking: call from a background thread or through [`on_controller`], not the UI thread.
    pub fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&HidDevice) -> anyhow::Result<T> + Send + 'static,
    ) -> Result<T, String> {
        let (rtx, rrx) = mpsc::channel();
        let job: Job = Box::new(move |dev| {
            let _ = rtx.send(f(dev));
        });
        self.tx.lock().unwrap().send(job).map_err(|_| NOT_CONNECTED.to_string())?;
        match rrx.recv_timeout(Duration::from_secs(3)) {
            Ok(r) => r.map_err(|e| format!("{e:#}")),
            // The reader dropped the job (no controller) or never got to it.
            Err(RecvTimeoutError::Disconnected | RecvTimeoutError::Timeout) => Err(NOT_CONNECTED.into()),
        }
    }

    /// Reader thread: run every queued job against `dev`.
    pub fn drain(&self, dev: &HidDevice) {
        let rx = self.rx.lock().unwrap();
        while let Ok(job) = rx.try_recv() {
            job(dev);
        }
    }

    /// Reader thread, no controller: drop queued jobs so callers fail fast.
    pub fn discard(&self) {
        let rx = self.rx.lock().unwrap();
        while rx.try_recv().is_ok() {}
    }
}

/// [`Link::run`] for async commands: runs `job` on a blocking thread and waits for its result.
pub async fn on_controller<T: Send + 'static>(
    app: &AppHandle,
    job: impl FnOnce(&HidDevice) -> anyhow::Result<T> + Send + 'static,
) -> Result<T, String> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || app.state::<Link>().run(job)).await.map_err(|e| e.to_string())?
}
