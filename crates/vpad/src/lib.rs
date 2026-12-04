//! Output side of the Studio's own input layer, built only on what the OS ships with.
//!
//! Keyboard and mouse ([`kbm`]): `SendInput` on Windows, with keys sent as hardware scan codes
//! so games that read raw input or DirectInput see them the same as a real keyboard; a uinput
//! keyboard / mouse device on Linux. [`Target`] and [`Outputs`] turn binding ids into press /
//! release edges; [`PreciseTimers`] holds the 1 ms system timer.
//!
//! Gamepad output is not here: Studio's virtual controller is an scpad pad (`scpad-client`,
//! app/src-tauri/src/gamepad.rs). Windows has no driver-free way to create a game controller:
//! `InputInjector` gamepad injection creates an "Xbox Virtual Game Controller" but XInput and
//! Windows.Gaming.Input don't list it.

#[doc(hidden)]
pub mod abi;
pub mod kbm;
#[cfg(target_os = "linux")]
mod uinput;

/// Holds Windows' timer resolution at 1 ms while alive, so the reader's 4 ms waits and sleeps
/// (which drive long-press, turbo and macro timing, and the virtual pad) don't stretch to
/// ~15 ms. The reader holds one only while a controller is talking; with none connected the
/// system timer is left alone (saves power). Holders are counted: the first one calls
/// `timeBeginPeriod(1)`, the last one dropped calls `timeEndPeriod(1)`, so the calls always
/// balance. Linux timers are already that precise; there this does nothing.
#[must_use = "the 1 ms timer is released when this is dropped"]
pub struct PreciseTimers(());

static PRECISE_HOLDERS: std::sync::Mutex<Holders> = std::sync::Mutex::new(Holders(0));

impl PreciseTimers {
    pub fn hold() -> Self {
        PRECISE_HOLDERS.lock().unwrap_or_else(|e| e.into_inner()).acquire(set_precise);
        PreciseTimers(())
    }

    /// Holders alive right now (diagnostics and tests).
    pub fn holders() -> usize {
        PRECISE_HOLDERS.lock().unwrap_or_else(|e| e.into_inner()).0
    }
}

impl Drop for PreciseTimers {
    fn drop(&mut self) {
        PRECISE_HOLDERS.lock().unwrap_or_else(|e| e.into_inner()).release(set_precise);
    }
}

/// Holder count; `on(true)` runs on 0 -> 1, `on(false)` on 1 -> 0 (under the caller's lock,
/// so a begin and an end never race).
struct Holders(usize);

impl Holders {
    fn acquire(&mut self, on: impl FnOnce(bool)) {
        self.0 += 1;
        if self.0 == 1 {
            on(true);
        }
    }

    fn release(&mut self, on: impl FnOnce(bool)) {
        match self.0 {
            0 => {} // unbalanced release: never end a period we didn't begin
            1 => {
                self.0 = 0;
                on(false);
            }
            _ => self.0 -= 1,
        }
    }
}

/// Windows 11 stops honouring `timeBeginPeriod` for a process whose windows are all hidden or
/// minimised, which is Studio in the tray during a game: the reader's 4 ms waits would stretch to
/// ~15.6 ms. Opting out of that throttling keeps the 1 ms timer while we hold it. Once per process;
/// harmless (and ignored) on Windows 10.
#[cfg(windows)]
fn keep_timer_when_hidden() {
    use windows::Win32::System::Threading::{
        GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
        PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling, SetProcessInformation,
    };
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // ControlMask = the policy we set; StateMask 0 = "do not ignore timer resolution requests".
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
            StateMask: 0,
        };
        // SAFETY: a correctly sized struct for ProcessPowerThrottling on our own process handle.
        let _ = unsafe {
            SetProcessInformation(
                GetCurrentProcess(),
                ProcessPowerThrottling,
                &state as *const _ as *const core::ffi::c_void,
                core::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            )
        };
    });
}

fn set_precise(on: bool) {
    #[cfg(windows)]
    unsafe {
        if on {
            keep_timer_when_hidden();
            let _ = windows::Win32::Media::timeBeginPeriod(1);
        } else {
            let _ = windows::Win32::Media::timeEndPeriod(1);
        }
    }
    #[cfg(not(windows))]
    let _ = on;
}

#[cfg(test)]
mod precise_timer_tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn holding_the_timer_opts_out_of_hidden_window_timer_throttling() {
        use windows::Win32::System::Threading::{
            GetCurrentProcess, GetProcessInformation, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling,
        };
        let _one = HOLDERS_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let _held = PreciseTimers::hold();
        let mut st = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ..Default::default() };
        unsafe {
            GetProcessInformation(
                GetCurrentProcess(),
                ProcessPowerThrottling,
                &mut st as *mut _ as *mut core::ffi::c_void,
                core::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            )
        }
        .expect("GetProcessInformation(ProcessPowerThrottling)");
        assert_ne!(st.ControlMask & PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, 0, "policy not set");
        assert_eq!(st.StateMask & PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, 0, "timer requests still ignored");
    }

    #[test]
    fn begin_and_end_balance_across_nested_holders() {
        let mut calls = Vec::new();
        let mut h = Holders(0);
        h.acquire(|on| calls.push(on));
        h.acquire(|on| calls.push(on));
        h.release(|on| calls.push(on));
        assert_eq!(calls, vec![true], "still held by one");
        h.release(|on| calls.push(on));
        assert_eq!(calls, vec![true, false]);
        h.release(|on| calls.push(on));
        assert_eq!(calls, vec![true, false], "extra release ends nothing");
        h.acquire(|on| calls.push(on));
        assert_eq!(calls, vec![true, false, true], "a later connect begins again");
    }

    /// Tests that hold the process-wide timer count run one at a time (they run in parallel
    /// otherwise, and one test's holder would show up in the other's count).
    static HOLDERS_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn guards_count_holders_and_release_on_drop() {
        let _one = HOLDERS_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let before = PreciseTimers::holders();
        let a = PreciseTimers::hold();
        let b = PreciseTimers::hold();
        assert_eq!(PreciseTimers::holders(), before + 2);
        drop(a);
        assert_eq!(PreciseTimers::holders(), before + 1);
        drop(b);
        assert_eq!(PreciseTimers::holders(), before);
    }

    /// What a holder changes. `std::thread::sleep` already uses a high-resolution waitable
    /// timer, but a timed wait on a handle (hidapi's `read_timeout`: WaitForSingleObject on the
    /// overlapped read) is rounded to the system tick: ~15.6 ms for a 4 ms wait without a holder.
    /// `cargo test -p vpad --release --lib precise_timer_tests -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn measure_timer_resolution() {
        let avg = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..50 {
                f();
            }
            t.elapsed().as_secs_f64() * 1000.0 / 50.0
        };
        let sleep = || std::thread::sleep(std::time::Duration::from_millis(4));
        #[cfg(windows)]
        let event = unsafe { windows::Win32::System::Threading::CreateEventW(None, true, false, None).unwrap() };
        let wait = || {
            #[cfg(windows)]
            unsafe {
                windows::Win32::System::Threading::WaitForSingleObject(event, 4);
            }
            #[cfg(not(windows))]
            std::thread::sleep(std::time::Duration::from_millis(4));
        };
        let row = |label: &str| println!("{label:<16} sleep(4 ms) {:.2} ms, 4 ms handle wait {:.2} ms", avg(&sleep), avg(&wait));
        row("no holder");
        let held = PreciseTimers::hold();
        row("held");
        drop(held);
        row("released again");
    }
}

/// Something a controller button can be bound to on the PC side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    Key(kbm::Key),
    Mouse(kbm::MouseButton),
}

impl Target {
    /// Parses binding ids like `Key:KeyW`, `Key:Space`, `Mouse:Left`, `Mouse:WheelUp`.
    /// Key names are browser `KeyboardEvent.code` values.
    pub fn parse(id: &str) -> Option<Self> {
        let (kind, name) = id.split_once(':')?;
        match kind {
            "Key" => kbm::Key::from_code(name).map(Target::Key),
            "Mouse" => kbm::MouseButton::from_name(name).map(Target::Mouse),
            _ => None,
        }
    }

    pub fn press(self) {
        match self {
            Target::Key(k) => kbm::key(k, true),
            Target::Mouse(m) => kbm::mouse(m, true),
        }
    }

    pub fn release(self) {
        match self {
            Target::Key(k) => kbm::key(k, false),
            Target::Mouse(m) => kbm::mouse(m, false),
        }
    }
}

/// Turns "which outputs should be held now" into press/release edges, so each output is
/// pressed once and always released (also when this is dropped).
#[derive(Default)]
pub struct Outputs {
    held: Vec<Target>,
}

impl Outputs {
    pub fn apply(&mut self, want: &[Target]) {
        self.held.retain(|t| {
            let keep = want.contains(t);
            if !keep {
                t.release();
            }
            keep
        });
        for &t in want {
            if !self.held.contains(&t) {
                t.press();
                self.held.push(t);
            }
        }
    }

    pub fn release_all(&mut self) {
        self.apply(&[]);
    }
}

impl Drop for Outputs {
    fn drop(&mut self) {
        self.release_all();
    }
}
