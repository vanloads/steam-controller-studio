//! One running copy (Linux): an abstract Unix socket the first copy listens on. A second start
//! connects to it (which asks the first copy to show its window) and exits. Abstract sockets
//! vanish with the process, so a crash leaves nothing stale behind; the name carries the user id
//! because the abstract namespace is shared by every user on the machine.

use super::*;
use std::io::ErrorKind;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};

static STOP: AtomicBool = AtomicBool::new(false);
static CLOSED: AtomicBool = AtomicBool::new(false);
static LISTENING: AtomicBool = AtomicBool::new(false);

fn addr() -> Option<SocketAddr> {
    let uid = std::fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0);
    // Debug builds (cargo run) get their own name, so they don't hand off to an installed copy.
    let kind = if cfg!(debug_assertions) { ".debug" } else { "" };
    SocketAddr::from_abstract_name(format!("SteamControllerStudio.Show{kind}.{uid}")).ok()
}

pub fn claim(wait: Duration) -> bool {
    let Some(addr) = addr() else { return true };
    let start = Instant::now();
    loop {
        match UnixListener::bind_addr(&addr) {
            Ok(l) => {
                LISTENING.store(true, Ordering::Relaxed);
                std::thread::spawn(move || watch(l));
                return true;
            }
            Err(e) if e.kind() == ErrorKind::AddrInUse => {}
            Err(_) => return true, // can't tell: run anyway
        }
        if start.elapsed() >= wait {
            // Another copy runs: connecting asks it to show itself.
            let _ = UnixStream::connect_addr(&addr);
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn watch(l: UnixListener) {
    for conn in l.incoming() {
        if STOP.load(Ordering::Relaxed) {
            break;
        }
        if conn.is_ok() {
            second_start();
        }
    }
    drop(l);
    CLOSED.store(true, Ordering::Relaxed);
}

/// Closes our socket so a restarted copy can take over.
pub fn release() {
    if !LISTENING.swap(false, Ordering::Relaxed) {
        return;
    }
    STOP.store(true, Ordering::Relaxed);
    // Wake the listener so it sees STOP.
    if let Some(a) = addr() {
        let _ = UnixStream::connect_addr(&a);
    }
    let t = Instant::now();
    while !CLOSED.load(Ordering::Relaxed) && t.elapsed() < Duration::from_millis(1000) {
        std::thread::sleep(Duration::from_millis(5));
    }
}
