// SPDX-License-Identifier: GPL-3.0-or-later
//! The debug log: JSON Lines, size capped, redacted. Events come in through `tracing` and leave
//! through one thread of its own, so no thread of a call ever waits for the disk.
//!
//! Format and rules follow the template of the Python programs: project chezmoi-gui, file
//! chezmoi_gui/debuglog.py, commit e256d3a. Where Amsel is stricter: addresses of the network and
//! links never reach the file, also with redaction off.
//!
//! Only listed fields are written, and only events of Amsel itself: what libraries report may
//! name addresses. Nothing here fails into the program or sends anything.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{Read as _, Write as _};
use std::net::{IpAddr, SocketAddr};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tracing::field::{Field, Visit};
use tracing::{Level, Metadata, Subscriber, span};

const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Plus the current file: 5 files.
const BACKUPS: u32 = 4;
const MAX_AGE_DAYS: u64 = 14;
/// DEBUG lines kept in memory, written only when an error follows.
const RING_LINES: usize = 500;
const QUEUE_LINES: usize = 2000;
/// Characters of a value in the log.
const TEXT_LIMIT: usize = 2000;
/// Characters which are redacted at all: the caller's thread pays for them.
const INPUT_LIMIT: usize = 4 * TEXT_LIMIT;

/// Fields which cannot hold anything of the user.
const FIELDS: &[&str] = &[
    "arch",
    "attempt",
    "audio_delay_ms",
    "audio_ms",
    "audio_peak",
    "build",
    "camera",
    "count",
    "cause",
    "cpu_ms",
    "cpu_percent",
    "hardware",
    "decoded",
    "decoder",
    "encoder",
    "error",
    "estimate_kbit",
    "firewall",
    "first",
    "fps_in",
    "fps_out",
    "height",
    "height_in",
    "height_out",
    "interface",
    "json",
    "kbit_in",
    "kbit_out",
    "kernel",
    "keyframes_asked",
    "log_level",
    "loss_in",
    "loss_out",
    "ms",
    "nacks",
    "opened",
    "named_addresses",
    "named_port",
    "on",
    "os",
    "path",
    "picture_memory",
    "previous",
    "reason",
    "redact",
    "refused",
    "rtt_ms",
    "rule",
    "sandbox",
    "sealed",
    "seconds",
    "sent",
    "signal",
    "software",
    "stats",
    "step",
    "version",
    "width",
    "window",
];
/// Fields written only with redaction off: device names are the user's.
const PRIVATE_FIELDS: &[&str] = &["device"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Debug,
    Info,
    Warn,
    Error,
    Off,
}

impl Severity {
    pub fn parse(word: &str) -> Option<Self> {
        Some(match word.to_ascii_lowercase().as_str() {
            "debug" => Self::Debug,
            "info" => Self::Info,
            "warning" | "warn" => Self::Warn,
            "error" => Self::Error,
            "off" => Self::Off,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
            Self::Off => "OFF",
        }
    }
}

// --- Redaction ---------------------------------------------------------------

/// Words which announce a secret, as a name or before its value.
const SECRET_WORDS: &[&str] = &[
    "password",
    "passwd",
    "passphrase",
    "pwd",
    "secret",
    "token",
    "api_key",
    "api-key",
    "apikey",
    "access_key",
    "private_key",
    "credential",
    "cookie",
    "authorization",
    "session",
    "ufrag",
];

fn announces(word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    let name = word.trim_end_matches([':', '=']).trim_start_matches('-');
    name == "bearer" || name == "basic" || name == "sid" || SECRET_WORDS.iter().any(|s| name.ends_with(s))
}

/// Characters of keys, hashes and their encodings.
fn encoded(c: char) -> bool {
    c.is_ascii_alphanumeric() || "+/=_-%".contains(c)
}

/// Whether this looks like a key, a hash or one of their encodings and not like a name.
fn random(run: &str) -> bool {
    let has = |f: fn(&u8) -> bool| run.bytes().any(|b| f(&b));
    let digit = has(u8::is_ascii_digit);
    (run.len() >= 20 && digit && has(u8::is_ascii_uppercase) && has(u8::is_ascii_lowercase))
        || (run.len() >= 20 && run.matches('%').count() >= 2)
        || (run.len() >= 32 && digit && run.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Eight or more pairs of hex digits with colons, as in the fingerprint of a certificate.
fn fingerprint(run: &str) -> bool {
    let mut pairs = run.split(':');
    run.len() >= 23 && pairs.all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The first address in a run of the characters addresses are made of, with its place.
fn address(run: &str) -> Option<(usize, usize)> {
    let starts = std::iter::once(0).chain(run.match_indices([':', '%', '_', '-']).map(|(i, _)| i + 1));
    for start in starts {
        let rest = &run[start..];
        // An address may be followed by a port, a zone or the punctuation of a sentence.
        for end in (2..=rest.len()).rev().filter(|&e| rest.is_char_boundary(e)) {
            let text = &rest[..end];
            let next = rest[end..].chars().next();
            if next.is_some_and(|c| c.is_ascii_alphanumeric()) {
                continue;
            }
            let found = text.parse::<IpAddr>().map(|a| !a.is_unspecified()).unwrap_or(false)
                || text.parse::<SocketAddr>().is_ok();
            // “::add” of a path in the source parses as well: without a digit it stays.
            if found && text.bytes().any(|b| b.is_ascii_digit()) {
                return Some((start, start + end));
            }
        }
    }
    None
}

#[derive(Clone, Default)]
pub struct Redactor {
    private: bool,
    home: String,
    user: String,
    host: String,
}

impl Redactor {
    pub fn new(private: bool, home: &str, user: &str, host: &str) -> Self {
        let home = home.trim_end_matches('/');
        let home = if home.len() > 1 { home } else { "" };
        Self { private, home: home.into(), user: user.into(), host: host.into() }
    }

    /// Removes secrets, links and addresses in every mode; with redaction on also the home
    /// folder, the names of user and computer and mail addresses.
    pub fn scrub(&self, text: &str) -> String {
        let mut cut = text.len().min(INPUT_LIMIT);
        let mut rest = 0;
        if cut < text.len() {
            // At white space only: half a key would no longer look like one.
            cut = text.as_bytes()[..cut].iter().rposition(u8::is_ascii_whitespace).unwrap_or(0);
            rest = text.len() - cut;
        }
        let mut text = text[..cut].to_string();
        if self.private && !self.home.is_empty() {
            text = text.replace(&format!("{}/", self.home), "~/");
        }
        let mut out = String::with_capacity(text.len());
        let delimiter = |c: char| c.is_whitespace() || "\"'`()[]{}<>,;“”„‘’".contains(c);
        let mut hide = false;
        for piece in text.split_inclusive(delimiter) {
            let word = piece.trim_end_matches(delimiter);
            let end = &piece[word.len()..];
            if word.is_empty() {
                out.push_str(end);
                continue;
            }
            if hide {
                // “password: bearer x” hides x as well.
                hide = announces(word);
                out.push_str("<secret>");
            } else {
                out.push_str(&self.word(word));
                hide = announces(word) && !word.contains("://");
            }
            out.push_str(end);
        }
        if rest > 0 {
            let _ = write!(out, "<{rest} bytes cut>");
        }
        out
    }

    fn word(&self, word: &str) -> String {
        if let Some((scheme, _)) = word.split_once("://") {
            return format!("{scheme}://<url>");
        }
        // The secret of a link without its beginning.
        if let Some((before, after)) = word.split_once('#')
            && after.len() >= 8
        {
            return format!("{}#…", self.word(before));
        }
        if let Some((name, value)) = word.split_once(['=', ':'])
            && !value.is_empty()
            && announces(name)
        {
            return format!("{name}{}<secret>", &word[name.len()..name.len() + 1]);
        }
        if fingerprint(word.trim_end_matches([':', '.'])) {
            return "<secret>".into();
        }
        if self.private && word.contains('@') && word.rsplit('@').next().is_some_and(|d| d.contains('.')) {
            return "<email>".into();
        }
        let word = self.addresses(word);
        // A path is judged part by part, anything else as a whole: base64 has “/” as well.
        let path = word.starts_with('/') || word.starts_with("~/") || word.starts_with("./");
        let inside = |c: char| encoded(c) && !(path && c == '/');
        let mut out = String::with_capacity(word.len());
        let mut start = 0;
        for (i, c) in word.char_indices().chain([(word.len(), ' ')]) {
            if i < word.len() && inside(c) {
                continue;
            }
            let run = &word[start..i];
            out.push_str(if random(run) { "<secret>" } else { run });
            if i < word.len() {
                out.push(c);
                start = i + c.len_utf8();
            }
        }
        if self.private { self.names(&out) } else { out }
    }

    fn addresses(&self, word: &str) -> String {
        let part = |c: char| c.is_ascii_alphanumeric() || ".:%_-".contains(c);
        let mut out = String::with_capacity(word.len());
        let mut left = word;
        while !left.is_empty() {
            let from = left.find(part).unwrap_or(left.len());
            out.push_str(&left[..from]);
            left = &left[from..];
            let length = left.find(|c| !part(c)).unwrap_or(left.len());
            let mut run = &left[..length];
            left = &left[length..];
            // No address is longer than this with its zone and port; what is, is not searched
            // and therefore not written either.
            if run.len() > 128 {
                out.push_str("<long>");
                continue;
            }
            while let Some((start, end)) = address(run) {
                out.push_str(&run[..start]);
                out.push_str("<address>");
                run = &run[end..];
            }
            out.push_str(run);
        }
        out
    }

    /// The names of user and computer, where they stand as words of their own.
    fn names(&self, text: &str) -> String {
        let mut text = text.to_string();
        let mut from = 0;
        while let Some(found) = text[from..].find("/home/") {
            from += found + "/home/".len();
            let length = text[from..].find(['/', ':']).unwrap_or(text.len() - from);
            text.replace_range(from..from + length, "<user>");
        }
        for (name, instead) in [(&self.host, "host-1"), (&self.user, "<user>")] {
            if name.len() < 3 || name == "root" || name == "localhost" {
                continue;
            }
            let alone = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
            let mut from = 0;
            while let Some(found) = text[from..].find(name.as_str()) {
                let start = from + found;
                let end = start + name.len();
                if alone(text[..start].chars().next_back()) && alone(text[end..].chars().next()) {
                    text.replace_range(start..end, instead);
                    from = start + instead.len();
                } else {
                    from = end;
                }
            }
        }
        text
    }

    /// A text as it goes into the file: redacted, then cut to the size of a value.
    fn value(&self, text: &str) -> String {
        let text = self.scrub(text);
        match text.char_indices().nth(TEXT_LIMIT) {
            Some((at, _)) => format!("{}…", &text[..at]),
            None => text,
        }
    }
}

// --- Time --------------------------------------------------------------------

/// “2026-12-28T13:14:15.016Z”, without a library for calendars.
fn stamp(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = since.as_secs();
    let (days, day) = (seconds / 86400, seconds % 86400);
    // Howard Hinnant, “civil_from_days”, for days after 1970.
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let date = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{date:02}T{:02}:{:02}:{:02}.{:03}Z",
        day / 3600,
        day / 60 % 60,
        day % 60,
        since.subsec_millis()
    )
}

// --- Files -------------------------------------------------------------------

fn create(path: &Path) -> std::io::Result<File> {
    // Not blocking: a pipe without a reader must not stall a call.
    OpenOptions::new().append(true).create(true).mode(0o600).custom_flags(libc::O_NONBLOCK).open(path)
}

/// Whether a file holds nothing yet or begins like this log.
fn empty_or_log(path: &Path) -> bool {
    const START: &[u8] = b"{\"ts\":\"";
    // Only a plain file is read: a pipe or device may never answer.
    if !fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0) {
        return true;
    }
    let mut head = [0; START.len()];
    File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && head == START
}

fn suffixed(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// The lock which rotation and cleaning hold, also against other runs.
fn locked(path: &Path) -> Option<File> {
    let lock = create(&suffixed(path, ".lock")).ok()?;
    lock.lock().ok()?;
    Some(lock)
}

/// Appends lines, one write each. The file in the folder of Amsel is rotated by size; a file the
/// user named starts over instead, because the program may not write beside it once restricted.
struct Target {
    path: PathBuf,
    file: File,
    named: bool,
    /// Only a debug log of Amsel is ever emptied.
    ours: bool,
    max: u64,
}

impl Target {
    /// Never fails: a full or missing disk costs the line, not the call.
    fn write(&mut self, line: &[u8]) {
        let Ok(info) = self.file.metadata() else { return };
        if !info.is_file() {
            let _ = self.file.write(line);
            return;
        }
        let full = info.len() > 0 && info.len() + line.len() as u64 > self.max;
        if self.named {
            if full {
                // A named file which held something else loses the line, never its content.
                if !self.ours {
                    return;
                }
                let _ = self.file.set_len(0);
            }
        } else {
            let same = fs::metadata(&self.path).is_ok_and(|m| m.ino() == info.ino());
            if !same {
                // Deleted or rotated by another run.
                let Ok(file) = create(&self.path) else { return };
                self.file = file;
            } else if full {
                self.rotate(info.ino());
            }
        }
        let _ = self.file.write_all(line);
    }

    fn rotate(&mut self, ino: u64) {
        let Some(_lock) = locked(&self.path) else { return };
        if fs::metadata(&self.path).is_ok_and(|m| m.ino() == ino) {
            for number in (1..BACKUPS).rev() {
                let from = suffixed(&self.path, &format!(".{number}"));
                let _ = fs::rename(from, suffixed(&self.path, &format!(".{}", number + 1)));
            }
            let _ = fs::rename(&self.path, suffixed(&self.path, ".1"));
        }
        if let Ok(file) = create(&self.path) {
            self.file = file;
        }
    }
}

/// The files of the log with their sizes, oldest first: only plain files which hold a log.
pub fn files(path: &Path, named: bool) -> Vec<(PathBuf, u64)> {
    let numbered = (1..=BACKUPS).rev().map(|n| suffixed(path, &format!(".{n}")));
    let numbered = numbered.filter(|_| !named);
    numbered
        .chain(std::iter::once(path.to_path_buf()))
        .filter_map(|file| {
            let info = fs::symlink_metadata(&file).ok().filter(|m| m.is_file())?;
            empty_or_log(&file).then_some((file, info.len()))
        })
        .collect()
}

/// Removes lines older than the limit; an empty file is deleted.
fn drop_old(path: &Path, now: SystemTime) {
    let cutoff = format!("{{\"ts\":\"{}", stamp(now - Duration::from_secs(MAX_AGE_DAYS * 86400)));
    let Some(_lock) = locked(path) else { return };
    let numbered = (1..=BACKUPS).map(|n| suffixed(path, &format!(".{n}")));
    for name in std::iter::once(path.to_path_buf()).chain(numbered) {
        if !fs::symlink_metadata(&name).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let Ok(text) = fs::read(&name) else { continue };
        let young = |line: &&[u8]| line.get(..cutoff.len()).is_some_and(|head| head >= cutoff.as_bytes());
        if text.split_inclusive(|&b| b == b'\n').next().is_some_and(|first| young(&first)) {
            continue;
        }
        let keep: Vec<u8> = text.split_inclusive(|&b| b == b'\n').filter(young).flatten().copied().collect();
        if keep.is_empty() {
            let _ = fs::remove_file(&name);
        } else {
            let fresh = suffixed(&name, ".new");
            let _ = fs::remove_file(&fresh);
            let written = create(&fresh).and_then(|mut f| f.write_all(&keep));
            if written.is_ok() {
                let _ = fs::rename(&fresh, &name);
            }
        }
    }
}

/// Start time of a process, so that a reused number is not taken for the old run.
fn start_time(pid: u32) -> Option<String> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?.1.split_whitespace().nth(19).map(str::to_string)
}

/// The markers of other runs, each with whether that run still lives.
fn markers(path: &Path) -> Vec<(PathBuf, bool)> {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else {
        return Vec::new();
    };
    let prefix = format!("{name}.running-");
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let pid = entry.file_name().to_str()?.strip_prefix(&prefix)?.parse().ok()?;
            let born = start_time(pid);
            let alive = born.is_some() && born == fs::read_to_string(entry.path()).ok();
            Some((entry.path(), alive))
        })
        .collect()
}

// --- The log -----------------------------------------------------------------

enum Item {
    Line(String),
    Flush(SyncSender<()>),
    Stop,
}

#[derive(Default)]
struct Memory {
    ring: VecDeque<String>,
    last: Option<(Severity, String, String, String)>,
    repeats: u64,
}

struct Shared {
    level: Severity,
    redactor: Redactor,
    run: String,
    start: Instant,
    memory: Mutex<Memory>,
    queue: SyncSender<Item>,
    dropped: AtomicU64,
    closed: AtomicBool,
    /// Until `write_from_now_on`, lines wait here with their file.
    waiting: Mutex<Option<(Target, Receiver<Item>)>>,
    writer: Mutex<Option<JoinHandle<()>>>,
    marker: Option<PathBuf>,
    folder: Option<PathBuf>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where to write and what; the program reads this from options, variables and its settings.
pub struct Config {
    pub level: Severity,
    pub path: PathBuf,
    /// The path was named by the user.
    pub named: bool,
    pub redactor: Redactor,
    pub max_bytes: u64,
}

impl Config {
    pub fn new(level: Severity, path: PathBuf, named: bool, redactor: Redactor) -> Self {
        Self { level, path, named, redactor, max_bytes: MAX_BYTES }
    }
}

/// One run of the program. Without a file every call does nothing.
#[derive(Clone, Default)]
pub struct Log(Option<Arc<Shared>>);

impl Log {
    /// Opens the file and notes how the run before ended. Nothing is written and no thread
    /// starts before `write_from_now_on`, so that the thread is born restricted.
    pub fn open(config: Config) -> Self {
        let Config { level, path, named, redactor, max_bytes } = config;
        if level == Severity::Off {
            return Self::default();
        }
        let folder = path.parent().filter(|p| !p.as_os_str().is_empty());
        if let Some(folder) = folder {
            let made = fs::DirBuilder::new().recursive(true).mode(0o700).create(folder);
            if made.is_err() {
                return Self::default();
            }
            if !named {
                let _ = fs::set_permissions(folder, fs::Permissions::from_mode(0o700));
            }
        }
        let mut previous = None;
        let mut marker = None;
        if !named {
            let mut unclean = false;
            let mut others = false;
            for (file, alive) in markers(&path) {
                if alive {
                    others = true;
                } else if fs::remove_file(file).is_ok() {
                    unclean = true;
                }
            }
            if !others {
                drop_old(&path, SystemTime::now());
            }
            previous = Some(if unclean {
                "unclean"
            } else if fs::metadata(&path).is_ok_and(|m| m.len() > 0) {
                "clean"
            } else {
                "none"
            });
        }
        let Ok(file) = create(&path) else { return Self::default() };
        let ours = !named || empty_or_log(&path);
        if !named {
            let own = suffixed(&path, &format!(".running-{}", std::process::id()));
            let born = start_time(std::process::id()).unwrap_or_default();
            if create(&own).and_then(|mut f| f.write_all(born.as_bytes())).is_ok() {
                marker = Some(own);
            }
        }
        let (queue, lines) = sync_channel(QUEUE_LINES);
        let folder = folder.filter(|_| !named).map(Path::to_path_buf);
        let seed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().subsec_nanos();
        let log = Self(Some(Arc::new(Shared {
            level,
            redactor,
            run: format!("{:08x}", seed ^ std::process::id().rotate_left(16)),
            start: Instant::now(),
            memory: Mutex::default(),
            queue,
            dropped: AtomicU64::new(0),
            closed: AtomicBool::new(false),
            waiting: Mutex::new(Some((Target { path, file, named, ours, max: max_bytes }, lines))),
            writer: Mutex::new(None),
            marker,
            folder,
        })));
        log.head(previous);
        log
    }

    fn head(&self, previous: Option<&str>) {
        let Some(shared) = &self.0 else { return };
        let read = |file: &str| fs::read_to_string(file).ok();
        let os = read("/etc/os-release")
            .and_then(|text| {
                text.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map(|v| v.trim_matches('"').into())
            })
            .unwrap_or_else(|| "Linux".to_string());
        let kernel = read("/proc/sys/kernel/osrelease").unwrap_or_default();
        let mut fields = vec![
            ("version", json(env!("CARGO_PKG_VERSION"))),
            ("build", json(if cfg!(debug_assertions) { "debug" } else { "release" })),
            ("os", json(&os)),
            ("kernel", json(kernel.trim())),
            ("arch", json(std::env::consts::ARCH)),
            ("log_level", json(shared.level.name())),
            ("redact", shared.redactor.private.to_string()),
        ];
        if let Some(previous) = previous {
            fields.push(("previous", json(previous)));
        }
        // The head is written at every level.
        shared.put(shared.line(Severity::Info, "log", "run.start", &fields));
        if previous == Some("unclean") {
            shared.put(shared.line(Severity::Warn, "log", "run.previous_unclean", &[]));
        }
    }

    /// The folder the program must still be able to write in once it is restricted. None for a
    /// file the user named, which stays open.
    pub fn folder(&self) -> Option<PathBuf> {
        self.0.as_ref()?.folder.clone()
    }

    /// Starts the thread which writes. Call it once the program is restricted.
    pub fn write_from_now_on(&self) {
        let Some(shared) = &self.0 else { return };
        let Some((mut target, lines)) = lock(&shared.waiting).take() else { return };
        let inner = shared.clone();
        let thread = std::thread::Builder::new().name("debuglog".into()).spawn(move || {
            while let Ok(item) = lines.recv() {
                match item {
                    Item::Line(line) => target.write(line.as_bytes()),
                    Item::Flush(done) => {
                        let _ = done.send(());
                    }
                    Item::Stop => break,
                }
                let dropped = inner.dropped.swap(0, Relaxed);
                if dropped > 0 {
                    let count = [("count", dropped.to_string())];
                    target.write(inner.line(Severity::Warn, "log", "log.dropped", &count).as_bytes());
                }
            }
        });
        *lock(&shared.writer) = thread.ok();
    }

    /// Waits until queued lines are written, at most a second.
    pub fn flush(&self) {
        let Some(shared) = &self.0 else { return };
        if lock(&shared.writer).is_none() {
            return;
        }
        let until = Instant::now() + Duration::from_secs(1);
        let (done, written) = sync_channel(1);
        let mut item = Item::Flush(done);
        while let Err(TrySendError::Full(back)) = shared.queue.try_send(item) {
            if Instant::now() >= until {
                return;
            }
            item = back;
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = written.recv_timeout(until.saturating_duration_since(Instant::now()));
    }

    /// Clean end of the run. Safe to call twice.
    pub fn close(&self, signal: usize) {
        let Some(shared) = &self.0 else { return };
        if shared.closed.load(Relaxed) {
            return;
        }
        // A run which failed before the program was restricted has no thread yet. What is
        // queued goes first, so that the last lines find room.
        self.write_from_now_on();
        self.flush();
        {
            let mut memory = lock(&shared.memory);
            shared.end_repeats(&mut memory);
        }
        let fields = if signal == 0 { vec![] } else { vec![("signal", signal.to_string())] };
        shared.put(shared.line(Severity::Info, "log", "run.end", &fields));
        shared.closed.store(true, Relaxed);
        self.flush();
        let _ = shared.queue.try_send(Item::Stop);
        if let Some(thread) = lock(&shared.writer).take() {
            // A disk which does not answer must not keep the program.
            let until = Instant::now() + Duration::from_secs(2);
            while !thread.is_finished() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        if let Some(marker) = &shared.marker {
            let _ = fs::remove_file(marker);
        }
    }

    /// The collector to set for `tracing`.
    pub fn subscriber(&self) -> Collector {
        Collector(self.clone())
    }
}

/// A string in quotes, for a line of JSON.
fn json(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

impl Shared {
    fn line(&self, sev: Severity, comp: &str, name: &str, fields: &[(&str, String)]) -> String {
        let mut line = format!(
            "{{\"ts\":\"{}\",\"mono_ms\":{},\"sev\":\"{}\",\"comp\":{},\"event\":{},\"run\":\"{}\"",
            stamp(SystemTime::now()),
            self.start.elapsed().as_millis(),
            sev.name(),
            json(comp),
            json(name),
            self.run
        );
        for (key, value) in fields {
            let _ = write!(line, ",\"{key}\":{value}");
        }
        line.push_str("}\n");
        line
    }

    /// Never waits: a full queue costs the line.
    fn put(&self, line: String) {
        if !self.closed.load(Relaxed) && self.queue.try_send(Item::Line(line)).is_err() {
            self.dropped.fetch_add(1, Relaxed);
        }
    }

    fn end_repeats(&self, memory: &mut Memory) {
        if memory.repeats > 0
            && let Some((_, comp, name, _)) = &memory.last
        {
            let fields = [("of", json(name)), ("count", memory.repeats.to_string())];
            self.put(self.line(Severity::Info, comp, "log.repeat", &fields));
            memory.repeats = 0;
        }
    }

    fn record(&self, sev: Severity, comp: &str, name: &str, fields: &[(&str, String)]) {
        let mut memory = lock(&self.memory);
        if sev < self.level {
            if sev == Severity::Debug {
                if memory.ring.len() == RING_LINES {
                    memory.ring.pop_front();
                }
                memory.ring.push_back(self.line(sev, comp, name, fields));
            }
            return;
        }
        let mut same = String::new();
        for (key, value) in fields {
            let _ = write!(same, "{key}={value} ");
        }
        let key = (sev, comp.to_string(), name.to_string(), same);
        if memory.last.as_ref() == Some(&key) && sev < Severity::Error {
            memory.repeats += 1;
            return;
        }
        self.end_repeats(&mut memory);
        memory.last = Some(key);
        if sev >= Severity::Error {
            while let Some(line) = memory.ring.pop_front() {
                self.put(line);
            }
        }
        self.put(self.line(sev, comp, name, fields));
    }
}

// --- What comes from `tracing` -----------------------------------------------

struct Values<'a> {
    redactor: &'a Redactor,
    name: String,
    fields: Vec<(&'static str, String)>,
    omitted: Vec<&'static str>,
}

impl Values<'_> {
    fn add(&mut self, field: &Field, value: impl FnOnce(&Redactor) -> String) {
        let key = field.name();
        let private = PRIVATE_FIELDS.contains(&key);
        if (private && !self.redactor.private) || (!private && FIELDS.contains(&key)) {
            self.fields.push((key, value(self.redactor)));
        } else if !private {
            self.omitted.push(key);
        }
    }

    fn text(&mut self, field: &Field, text: &str) {
        // The fixed name of the event.
        if field.name() == "message" {
            self.name = self.redactor.value(text);
        } else {
            self.add(field, |r| json(&r.value(text)));
        }
    }
}

impl Visit for Values<'_> {
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.add(field, |_| value.to_string());
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.add(field, |_| value.to_string());
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.add(field, |_| value.to_string());
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.add(field, |_| serde_json::Value::from((value * 1000.0).round() / 1000.0).to_string());
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.text(field, value);
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.text(field, &format!("{value:?}"));
    }
}

pub struct Collector(Log);

impl Subscriber for Collector {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        // Only Amsel: libraries report addresses and what a stranger sent.
        self.0.0.is_some() && metadata.is_event() && metadata.target().starts_with("amsel")
    }

    fn event(&self, event: &tracing::Event<'_>) {
        let Some(shared) = &self.0.0 else { return };
        let metadata = event.metadata();
        let level = *metadata.level();
        let sev = if level == Level::ERROR {
            Severity::Error
        } else if level == Level::WARN {
            Severity::Warn
        } else if level == Level::INFO {
            Severity::Info
        } else {
            Severity::Debug
        };
        let mut values = Values {
            redactor: &shared.redactor,
            name: String::new(),
            fields: Vec::new(),
            omitted: Vec::new(),
        };
        event.record(&mut values);
        if !values.omitted.is_empty() {
            values.fields.push(("omitted", json(&values.omitted.join(" "))));
        }
        let comp = match metadata.target().rsplit_once("::") {
            Some((_, last)) => last,
            None => "app",
        };
        shared.record(sev, comp, &values.name, &values.fields);
    }

    // Amsel has no spans.
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}

// --- Setup -------------------------------------------------------------------

/// What `[debuglog]` in the settings file says: (enabled, redact).
pub fn settings(text: &str) -> (bool, bool) {
    let (mut enabled, mut redact, mut inside) = (true, true, false);
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[debuglog]";
        } else if inside && let Some((key, value)) = line.split_once('=') {
            let off = matches!(value.trim().to_ascii_lowercase().as_str(), "false" | "no" | "off" | "0");
            match key.trim() {
                "enabled" => enabled = !off,
                "redact" => redact = !off,
                _ => {}
            }
        }
    }
    (enabled, redact)
}

/// The log as options, variables and settings want it. An option wins over a variable, a
/// variable over the settings file.
pub fn configure(
    level: Option<Severity>,
    file: Option<PathBuf>,
    env: impl Fn(&str) -> Option<OsString>,
) -> Option<Config> {
    let set = |name: &str| env(name).filter(|v| !v.is_empty());
    let home = set("HOME").map(PathBuf::from);
    let directory = |variable: &str, fallback: &str| {
        let named = set(variable).map(PathBuf::from).filter(|p| p.is_absolute());
        named.or_else(|| Some(home.as_ref()?.join(fallback)))
    };
    let conf = directory("XDG_CONFIG_HOME", ".config").map(|d| d.join("amsel/amsel.conf"));
    let text = conf.and_then(|f| fs::read_to_string(f).ok()).unwrap_or_default();
    let (enabled, redact) = settings(&text);
    let variable = set("AMSEL_LOG").and_then(|v| Severity::parse(v.to_str()?));
    let level = level.or(variable).unwrap_or(if enabled { Severity::Info } else { Severity::Off });
    let file = file.or_else(|| set("AMSEL_LOG_FILE").map(PathBuf::from));
    let named = file.is_some();
    let path = match file {
        Some(file) => file,
        None => directory("XDG_STATE_HOME", ".local/state")?.join("amsel/log/amsel.log"),
    };
    let text = |name: &str| set(name).and_then(|v| v.into_string().ok()).unwrap_or_default();
    let host = fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let home = home.as_ref().and_then(|h| h.to_str()).unwrap_or_default();
    let redactor = Redactor::new(redact, home, &text("USER"), host.trim());
    Some(Config::new(level, path, named, redactor))
}

/// A crash of Amsel goes to the log with where it happened, then to the hook before.
pub fn catch_panics(log: &Log) {
    let log = log.clone();
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let thread = std::thread::current();
        let said = panic.payload_as_str().unwrap_or("not a text");
        let place = panic.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let stack = std::backtrace::Backtrace::force_capture();
        let said = format!("{said} at {place} in thread {}\n{stack}", thread.name().unwrap_or("?"));
        tracing::error!(target: "amsel::app", error = said.as_str(), "panic");
        log.flush();
        before(panic);
    }));
}

#[cfg(test)]
mod tests;
