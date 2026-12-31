// SPDX-License-Identifier: GPL-3.0-or-later
//! The tests of the template, in Rust: switches, size, redaction, write errors, crashes.
//! Secrets are invented and put together while the test runs.

use super::*;
use crate::{Printer, platform};
use amsel_core::call::{Event, Front};
use amsel_core::trouble::Step;

/// One test at a time sets the collector of its thread.
static ONE: Mutex<()> = Mutex::new(());

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("amsel-log-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Self(dir)
    }
    fn file(&self) -> PathBuf {
        self.0.join("amsel.log")
    }
    fn config(&self, level: Severity) -> Config {
        let redactor = Redactor::new(true, "/home/exampleuser", "exampleuser", "examplehost");
        Config::new(level, self.file(), false, redactor)
    }
    fn read(&self) -> String {
        fs::read_to_string(self.file()).unwrap_or_default()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Runs what reports through `tracing` with this log, and closes it.
fn run(config: Config, what: impl FnOnce(&Log)) {
    let _one = lock(&ONE);
    let log = Log::open(config);
    log.write_from_now_on();
    tracing::subscriber::with_default(log.subscriber(), || what(&log));
    log.close(0);
}

fn events(text: &str) -> Vec<serde_json::Value> {
    text.lines().map(|line| serde_json::from_str(line).expect(line)).collect()
}

fn names(text: &str) -> Vec<String> {
    events(text).iter().map(|e| e["event"].as_str().unwrap().to_string()).collect()
}

#[test]
fn a_run_has_a_head_fields_and_private_files() {
    let folder = Folder::new("head");
    run(folder.config(Severity::Info), |_| {
        tracing::info!(target: "amsel::call", ms = 12u64, first = true, nonsense = 1, "connected");
        // What a library reports may name addresses.
        tracing::error!(target: "str0m::ice", "candidate 192.0.2.7");
    });
    let lines = events(&folder.read());
    assert_eq!(names(&folder.read()), ["run.start", "connected", "run.end"]);
    let head = &lines[0];
    assert_eq!(head["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(head["previous"], "none");
    assert!(folder.read().starts_with("{\"ts\":\"20"), "{}", folder.read());
    let event = &lines[1];
    assert_eq!(
        (&event["comp"], &event["ms"], &event["omitted"]),
        (&"call".into(), &12.into(), &"nonsense".into())
    );
    for key in ["ts", "mono_ms", "sev", "run"] {
        assert!(!event[key].is_null(), "{key}");
    }
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&folder.0), mode(&folder.file())), (0o700, 0o600));
}

#[test]
fn debug_lines_appear_only_before_an_error() {
    let folder = Folder::new("ring");
    run(folder.config(Severity::Info), |_| {
        tracing::debug!(target: "amsel::media", fps_in = 1u64, "stats");
        tracing::info!(target: "amsel::call", "accepted");
    });
    assert!(!folder.read().contains("stats"));
    run(folder.config(Severity::Info), |_| {
        tracing::debug!(target: "amsel::media", fps_in = 2u64, "stats");
        tracing::error!(target: "amsel::call", "call.failed");
    });
    let written = names(&folder.read());
    assert_eq!(written[written.len() - 3..], ["stats", "call.failed", "run.end"]);
}

#[test]
fn repeats_are_counted() {
    let folder = Folder::new("repeat");
    run(folder.config(Severity::Info), |_| {
        for _ in 0..5 {
            tracing::warn!(target: "amsel::call", "interrupted");
        }
    });
    assert_eq!(names(&folder.read()), ["run.start", "interrupted", "log.repeat", "run.end"]);
    assert_eq!(events(&folder.read())[2]["count"], 4);
}

#[test]
fn an_option_wins_over_a_variable_over_the_settings() {
    let folder = Folder::new("switches");
    fs::create_dir_all(folder.0.join("amsel")).unwrap();
    fs::write(folder.0.join("amsel/amsel.conf"), "[debuglog]\nenabled = false\nredact=false\n").unwrap();
    let base = folder.0.clone();
    let env = |log: &'static str, file: &'static str| {
        let base = base.clone();
        move |name: &str| match name {
            "HOME" => Some(OsString::from("/home/exampleuser")),
            "XDG_CONFIG_HOME" => Some(base.clone().into()),
            "AMSEL_LOG" => Some(log.into()),
            "AMSEL_LOG_FILE" => Some(file.into()),
            _ => None,
        }
    };
    let get = |level, file, env| configure(level, file, env).unwrap();
    let settings_only = get(None, None, env("", ""));
    assert_eq!(settings_only.level, Severity::Off);
    assert!(!settings_only.redactor.private && !settings_only.named);
    assert_eq!(settings_only.path, Path::new("/home/exampleuser/.local/state/amsel/log/amsel.log"));
    let variable = get(None, None, env("warn", "/tmp/variable.log"));
    assert_eq!((variable.level, variable.named), (Severity::Warn, true));
    assert_eq!(variable.path, Path::new("/tmp/variable.log"));
    let option = get(Some(Severity::Debug), Some("/tmp/option.log".into()), env("warn", "/tmp/variable.log"));
    assert_eq!((option.level, option.path), (Severity::Debug, PathBuf::from("/tmp/option.log")));
    assert_eq!(settings("[other]\nenabled=false\n"), (true, true));
}

#[test]
fn off_writes_nothing_at_all() {
    let folder = Folder::new("off");
    run(folder.config(Severity::Off), |log| {
        tracing::error!(target: "amsel::call", "call.failed");
        assert!(log.folder().is_none());
    });
    assert!(!folder.0.exists());
}

#[test]
fn a_named_file_stays_below_the_limit_without_files_beside_it() {
    let folder = Folder::new("named");
    let mut config = folder.config(Severity::Info);
    config.named = true;
    config.max_bytes = 2000;
    run(config, |log| {
        assert!(log.folder().is_none());
        for count in 0..100u64 {
            tracing::info!(target: "amsel::call", count, "connected");
            log.flush();
        }
    });
    assert!(fs::metadata(folder.file()).unwrap().len() <= 2000);
    assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
}

#[test]
fn a_named_file_with_other_content_is_never_emptied() {
    let folder = Folder::new("foreign");
    fs::create_dir_all(&folder.0).unwrap();
    let kept = "a line of the user\n".repeat(200);
    fs::write(folder.file(), &kept).unwrap();
    let mut config = folder.config(Severity::Info);
    config.named = true;
    config.max_bytes = 2000;
    run(config, |_| tracing::info!(target: "amsel::call", "connected"));
    assert_eq!(folder.read(), kept);
}

#[test]
fn rotation_keeps_five_files_of_the_size_limit() {
    let folder = Folder::new("rotate");
    let mut config = folder.config(Severity::Info);
    config.max_bytes = 1000;
    run(config, |log| {
        for count in 0..200u64 {
            tracing::info!(target: "amsel::call", count, "connected");
            log.flush();
        }
    });
    let mut files = 0;
    for entry in fs::read_dir(&folder.0).unwrap() {
        let entry = entry.unwrap();
        if !entry.file_name().to_str().unwrap().ends_with(".lock") {
            assert!(entry.metadata().unwrap().len() <= 1000);
            files += 1;
        }
    }
    assert_eq!(files, 5);
}

#[test]
fn old_lines_are_deleted_at_start() {
    let folder = Folder::new("old");
    fs::create_dir_all(&folder.0).unwrap();
    let young = stamp(SystemTime::now());
    fs::write(folder.file(), format!("{{\"ts\":\"2000-01-01T00:00:00.000Z\"}}\n{{\"ts\":\"{young}\"}}\n"))
        .unwrap();
    fs::write(suffixed(&folder.file(), ".1"), "{\"ts\":\"2000-01-01T00:00:00.000Z\"}\n").unwrap();
    run(folder.config(Severity::Info), |_| {});
    assert!(!folder.read().contains("2000-01-01") && folder.read().contains(&young));
    assert!(!suffixed(&folder.file(), ".1").exists());
}

#[test]
fn time_is_written_as_utc() {
    let at = UNIX_EPOCH + Duration::from_millis(1_709_164_799_016);
    assert_eq!(stamp(at), "2024-02-28T23:59:59.016Z");
    assert_eq!(stamp(UNIX_EPOCH + Duration::from_secs(1_709_164_800)), "2024-02-29T00:00:00.000Z");
}

#[test]
fn write_errors_stay_silent() {
    let redactor = Redactor::default();
    let full = Config::new(Severity::Info, "/dev/full".into(), true, redactor.clone());
    run(full, |_| tracing::error!(target: "amsel::call", "call.failed"));
    let nowhere = Config::new(Severity::Info, "/proc/nowhere/amsel.log".into(), false, redactor);
    run(nowhere, |log| {
        assert!(log.folder().is_none());
        tracing::error!(target: "amsel::call", "call.failed");
    });
}

#[test]
fn a_full_queue_costs_lines_and_no_time() {
    let folder = Folder::new("queue");
    let _one = lock(&ONE);
    let log = Log::open(folder.config(Severity::Info));
    // Nothing is written yet: a disk which does not answer.
    let began = Instant::now();
    tracing::subscriber::with_default(log.subscriber(), || {
        for count in 0..3000u64 {
            tracing::info!(target: "amsel::call", count, "connected");
        }
    });
    assert!(began.elapsed() < Duration::from_secs(5));
    log.write_from_now_on();
    log.flush();
    assert!(folder.read().contains("log.dropped"));
    log.close(0);
}

#[test]
fn an_unclean_end_is_told_at_the_next_start() {
    let folder = Folder::new("unclean");
    run(folder.config(Severity::Info), |_| {});
    fs::write(suffixed(&folder.file(), ".running-999999999"), "1").unwrap();
    run(folder.config(Severity::Info), |_| {});
    assert!(folder.read().contains("run.previous_unclean"));
    run(folder.config(Severity::Info), |_| {});
    let last = events(&folder.read()).iter().rfind(|e| e["event"] == "run.start").unwrap().clone();
    assert_eq!(last["previous"], "clean");
}

fn base64(text: &str) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in text.as_bytes().chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

fn url_encoded(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// The mandatory test: invented secrets go the real ways; none may be in the file, also not as
/// Base64 or encoded for a URL.
#[test]
fn secrets_never_reach_the_file() {
    let secret = format!("Zq7{}", "x9Kd".repeat(8));
    let password = ["hun", "ter2", "-pony"].concat();
    let link = format!("https://example.org/amsel/#{secret}");
    let addresses = ["192.0.2.77", "2001:db8::77", "198.51.100.9"];
    let fingerprint = ["AB"; 32].join(":");
    let camera = "Private Webcam";
    let error = format!(
        "no route to {a}:40000 and [{b}]:40001 (host:{c}), link {link}, again {secret} {} {} {} {} \
         password: {password} ice-pwd:{password} --token {password} {fingerprint} \
         in /home/exampleuser/file of exampleuser@example.net on examplehost",
        base64(&secret),
        base64(&link),
        url_encoded(&link),
        url_encoded(&format!("{secret}/+=")),
        a = addresses[0],
        b = addresses[1],
        c = addresses[2],
    );
    let hidden = [
        secret.clone(),
        base64(&secret),
        base64(&link),
        url_encoded(&link),
        password.clone(),
        fingerprint.clone(),
        "example.org".into(),
        camera.into(),
        "445566".into(),
        "exampleuser".into(),
    ];
    for redact in [true, false] {
        let folder = Folder::new(if redact { "secrets" } else { "secrets-full" });
        let mut config = folder.config(Severity::Debug);
        config.redactor = Redactor::new(redact, "/home/exampleuser", "exampleuser", "examplehost");
        run(config, |log| {
            let mut printer = Printer {
                json: false,
                stats: false,
                bell: None,
                heard: None,
                theirs: Default::default(),
                shape: None,
            };
            printer.event(Event::Link {
                port_taken: false,
                url: &link,
                sandbox: "full",
                reach: amsel_core::ways::Reach::default(),
            });
            printer.event(Event::Connected {
                milliseconds: 5,
                code: "445566",
                first: true,
                reach: amsel_core::ways::Reach::default(),
            });
            printer.event(Event::CameraFailed(camera));
            let rule = amsel_core::trouble::rule("picture-stuck").unwrap();
            printer.event(Event::Trouble { rule, step: Step::Try("ask-keyframe") });
            tracing::error!(target: "amsel::call", error = error.as_str(), "call.failed");
            tracing::info!(target: "amsel::window", url = link.as_str(), "not.listed");
            // The way of every error of a call.
            let failed = platform::in_log(anyhow::anyhow!("{error}"));
            drop(failed);
            catch_panics(log);
            let panicked = std::panic::catch_unwind(|| panic!("{error}"));
            drop(std::panic::take_hook());
            assert!(panicked.is_err());
        });
        let written = folder.read();
        for name in ["link.ready", "connected", "camera.failed", "trouble", "call.failed", "panic"] {
            assert!(names(&written).iter().any(|n| n == name), "{name}: {written}");
        }
        // The addresses stay out whatever is switched.
        for text in addresses {
            assert!(!written.contains(text), "{text}: {written}");
        }
        // With redaction off, the names of the person and the computer may stay.
        for text in &hidden {
            if !redact && text == "exampleuser" {
                continue;
            }
            assert!(!written.contains(text.as_str()), "{text}: {written}");
        }
        assert!(!redact || !written.contains("examplehost"), "{written}");
    }
}

#[test]
fn device_names_are_written_only_with_redaction_off() {
    for redact in [true, false] {
        let folder = Folder::new(if redact { "device" } else { "device-full" });
        let mut config = folder.config(Severity::Info);
        config.redactor = Redactor::new(redact, "", "", "");
        run(config, |_| {
            tracing::info!(target: "amsel::window", device = "usb-webcam", "command");
        });
        assert_eq!(folder.read().contains("usb-webcam"), !redact);
    }
}

#[test]
fn ordinary_texts_stay_readable() {
    let redactor = Redactor::new(true, "/home/exampleuser", "exampleuser", "examplehost");
    for text in [
        "the UDP port is in use: Address already in use (os error 98)",
        "GstVaH264Enc vah264enc0 at amsel_core::net 1.24.2 12:34:56",
        "/usr/lib/x86_64-linux-gnu/gstreamer-1.0/libgstva.so",
        "core::option::Option<T> in thread main",
    ] {
        assert_eq!(redactor.scrub(text), text);
    }
    assert_eq!(redactor.scrub("to 192.0.2.1:5000."), "to <address>.");
    assert_eq!(redactor.scrub("/home/exampleuser/x and /home/other/y"), "~/x and /home/<user>/y");
}

#[test]
fn long_texts_stay_cheap_and_say_what_was_cut() {
    let redactor = Redactor::default();
    let began = Instant::now();
    for unit in ["a", "1.", "a:", ": ", "-1", "%2"] {
        redactor.scrub(&unit.repeat(20_000));
    }
    redactor.scrub(&"fe80::1:2.3.4.5- ".repeat(2000));
    assert!(began.elapsed() < Duration::from_secs(10), "{:?}", began.elapsed());
    assert!(redactor.scrub(&"word ".repeat(4000)).ends_with(" bytes cut>"));
}
