// SPDX-License-Identifier: GPL-3.0-or-later
//! The report of a running call. The call keeps its last minutes in memory only and hands them to
//! `amsel report` through a socket which nobody but the same user can open. This socket sends
//! nothing anywhere; the exchange with the other side is `core/src/records.rs`. What may be in a report is decided in core/src/trouble.rs.

use std::fs::{self, DirBuilder};
use std::io::{Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use amsel_core::trouble::Timeline;

/// How long either side waits for the other one.
const PATIENCE: Duration = Duration::from_secs(5);

/// Where the sockets are, if the login has a folder for them.
pub fn folder() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()).map(|dir| PathBuf::from(dir).join("amsel"))
}

/// The sockets in this folder, the newest first.
fn sockets(folder: &Path) -> Vec<PathBuf> {
    let mut found: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "sock"))
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    found.sort();
    found.into_iter().rev().map(|(_, path)| path).collect()
}

/// Connects to a call. The socket of a call which is over is taken away: the call itself may not
/// write there any more, see src/sandbox.rs.
fn connect(socket: &Path) -> Option<UnixStream> {
    let connected = UnixStream::connect(socket);
    if connected.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::ConnectionRefused) {
        let _ = fs::remove_file(socket);
    }
    connected.ok()
}

fn open(folder: &Path) -> std::io::Result<UnixListener> {
    if !folder.exists() {
        DirBuilder::new().mode(0o700).create(folder)?;
    }
    for old in sockets(folder) {
        connect(&old);
    }
    let socket = folder.join(format!("{}.sock", std::process::id()));
    let _ = fs::remove_file(&socket);
    UnixListener::bind(socket)
}

/// Opens the socket, before the files are restricted. An error means that this call has no report;
/// without a reason there is no folder for the socket.
pub fn prepare() -> Result<UnixListener, Option<std::io::Error>> {
    open(&folder().ok_or(None)?).map_err(Some)
}

/// The report as it is now.
pub fn text(timeline: &Mutex<Timeline>) -> String {
    let report = timeline.lock().unwrap_or_else(|e| e.into_inner()).report(env!("CARGO_PKG_VERSION"));
    format!("{report:#}\n")
}

/// Answers everyone who asks, on a thread of its own which starts after the files are restricted.
pub fn serve(listener: Option<UnixListener>, timeline: Arc<Mutex<Timeline>>) {
    let Some(listener) = listener else { return };
    let answer = move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                std::thread::sleep(PATIENCE);
                continue;
            };
            let _ = stream.set_write_timeout(Some(PATIENCE));
            let _ = stream.write_all(text(&timeline).as_bytes());
        }
    };
    let _ = std::thread::Builder::new().name("report".into()).spawn(answer);
}

fn ask(folder: &Path) -> Option<String> {
    sockets(folder).iter().find_map(|socket| {
        let mut stream = connect(socket)?;
        let mut report = String::new();
        stream.set_read_timeout(Some(PATIENCE)).ok()?;
        stream.read_to_string(&mut report).ok()?;
        (!report.is_empty()).then_some(report)
    })
}

/// The report of the newest call which is running.
pub fn fetch() -> Option<String> {
    ask(&folder()?)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn a_running_call_hands_out_its_report() {
        let folder = std::env::temp_dir().join(format!("amsel-report-{}", std::process::id()));
        // What a call which is over leaves behind.
        fs::create_dir_all(&folder).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
        drop(UnixListener::bind(folder.join("1.sock")).unwrap());
        assert!(ask(&folder).is_none(), "nobody is there");
        assert!(!folder.join("1.sock").exists(), "the old socket is gone");

        let timeline = Arc::new(Mutex::new(Timeline::default()));
        timeline.lock().unwrap().connected("0123456789abcdef");
        serve(Some(open(&folder).unwrap()), timeline);
        for _ in 0..2 {
            let report: serde_json::Value = serde_json::from_str(&ask(&folder).unwrap()).unwrap();
            assert_eq!(report["calls"][0], "0123456789abcdef");
            assert_eq!(report["version"], env!("CARGO_PKG_VERSION"));
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
