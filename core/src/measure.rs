// SPDX-License-Identifier: GPL-3.0-or-later
//! Counters of this process, read from /proc.

use std::collections::BTreeMap;
use std::fs;
use std::time::Instant;

use rustix::time::{ClockId, clock_gettime};

/// CPU time in nanoseconds by part of the program.
type Parts = BTreeMap<&'static str, u64>;

pub const PARTS: [&str; 4] = ["send", "receive", "network", "other"];

#[derive(Clone)]
pub struct Snapshot {
    pub at: Instant,
    /// CPU time of the whole process in nanoseconds, including threads that have ended.
    pub cpu: u64,
    pub parts: Parts,
    /// Busy time of the GPU engines in nanoseconds, for example "render" and "video".
    pub gpu: BTreeMap<String, u64>,
    pub sent: u64,
    pub shown: u64,
}

impl Snapshot {
    pub fn now(sent: u64, shown: u64) -> Self {
        Snapshot { at: Instant::now(), cpu: cpu_time(), parts: parts(), gpu: gpu(), sent, shown }
    }
}

pub fn cpu_time() -> u64 {
    let t = clock_gettime(ClockId::ProcessCPUTime);
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
}

/// GStreamer names its threads after the element that owns them, see src/media.rs of the program.
fn part_of(thread: &str, main: bool) -> &'static str {
    match thread {
        _ if main => "network",
        t if t.starts_with("send-") => "send",
        t if t.starts_with("recv-") => "receive",
        _ => "other",
    }
}

fn parts() -> Parts {
    let mut parts: Parts = PARTS.into_iter().map(|p| (p, 0)).collect();
    let main = std::process::id().to_string();
    for task in fs::read_dir("/proc/self/task").into_iter().flatten().flatten() {
        let name = fs::read_to_string(task.path().join("comm")).unwrap_or_default();
        let stat = fs::read_to_string(task.path().join("schedstat")).unwrap_or_default();
        let ns: u64 = stat.split(' ').next().and_then(|v| v.parse().ok()).unwrap_or(0);
        *parts.entry(part_of(name.trim(), *task.file_name() == *main)).or_default() += ns;
    }
    parts
}

fn gpu() -> BTreeMap<String, u64> {
    let texts = fs::read_dir("/proc/self/fdinfo").into_iter().flatten().flatten();
    engines(texts.filter_map(|f| fs::read_to_string(f.path()).ok()))
}

/// Adds up `drm-engine-NAME: N ns` over all DRM clients. Several file descriptors can belong to
/// one client and then repeat its numbers.
fn engines(texts: impl Iterator<Item = String>) -> BTreeMap<String, u64> {
    let mut clients: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    for text in texts {
        let mut id = None;
        let mut busy = BTreeMap::new();
        for (key, value) in text.lines().filter_map(|l| l.split_once(':')) {
            if key == "drm-client-id" {
                id = Some(value.trim().to_owned());
            } else if let Some(engine) = key.strip_prefix("drm-engine-")
                && let Some(ns) = value.trim().strip_suffix(" ns").and_then(|v| v.parse().ok())
            {
                busy.insert(engine.to_owned(), ns);
            }
        }
        if let Some(id) = id {
            clients.insert(id, busy);
        }
    }
    let mut sum = BTreeMap::new();
    for (engine, ns) in clients.into_values().flatten() {
        *sum.entry(engine).or_default() += ns;
    }
    sum
}

/// What one measured stretch cost.
pub struct Report {
    pub seconds: f64,
    pub sent: u64,
    pub shown: u64,
    /// CPU milliseconds per picture sent plus picture shown, for the whole process.
    pub cpu_ms: f64,
    pub cpu_percent: f64,
    /// CPU milliseconds per picture by part, in the order of `PARTS`.
    pub parts: Vec<(&'static str, f64)>,
    pub gpu_percent: BTreeMap<String, f64>,
}

impl Report {
    /// A stretch without pictures has no cost per picture and gives None.
    pub fn new(a: &Snapshot, b: &Snapshot) -> Option<Self> {
        let ns = (b.at - a.at).as_nanos() as f64;
        let (sent, shown) = (b.sent - a.sent, b.shown - a.shown);
        if sent == 0 || shown == 0 || ns == 0.0 {
            return None;
        }
        // Both directions run at the same rate; one picture time covers one of each.
        let pairs = (sent + shown) as f64 / 2.0;
        let ms = |ns: u64, pictures: f64| ns as f64 / 1e6 / pictures;
        let parts = PARTS
            .into_iter()
            .map(|p| {
                let pictures = match p {
                    "send" => sent as f64,
                    "receive" => shown as f64,
                    _ => pairs,
                };
                (p, ms(b.parts[p].saturating_sub(a.parts[p]), pictures))
            })
            .collect();
        let gpu_percent = b
            .gpu
            .iter()
            .map(|(e, v)| (e.clone(), v.saturating_sub(*a.gpu.get(e).unwrap_or(&0)) as f64 / ns * 100.0))
            .collect();
        Some(Report {
            seconds: ns / 1e9,
            sent,
            shown,
            cpu_ms: ms(b.cpu - a.cpu, pairs),
            cpu_percent: (b.cpu - a.cpu) as f64 / ns * 100.0,
            parts,
            gpu_percent,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn snapshot(at: Instant, scale: u64) -> Snapshot {
        let ms = 1_000_000;
        Snapshot {
            at,
            cpu: 100 * ms * scale,
            parts: [("send", 40), ("receive", 30), ("network", 20), ("other", 10)]
                .map(|(p, v)| (p, v * ms * scale))
                .into(),
            gpu: [("video".to_owned(), 50 * ms * scale)].into(),
            sent: 30 * scale,
            shown: 30 * scale,
        }
    }

    #[test]
    fn report_divides_by_pictures() {
        let t = Instant::now();
        let a = snapshot(t, 1);
        let b = snapshot(t + Duration::from_secs(1), 2);
        let r = Report::new(&a, &b).unwrap();
        assert!((r.cpu_ms - 100.0 / 30.0).abs() < 1e-9);
        assert!((r.cpu_percent - 10.0).abs() < 1e-9);
        assert!((r.parts[0].1 - 40.0 / 30.0).abs() < 1e-9);
        assert!((r.gpu_percent["video"] - 5.0).abs() < 1e-9);
    }

    #[test]
    fn nothing_shown_gives_no_report() {
        let t = Instant::now();
        let a = snapshot(t, 1);
        let mut b = snapshot(t + Duration::from_secs(1), 2);
        b.shown = a.shown;
        assert!(Report::new(&a, &b).is_none());
    }

    #[test]
    fn repeated_gpu_clients_count_once() {
        let one = "drm-client-id:\t7\ndrm-engine-video:\t100 ns\n".to_owned();
        let two = "drm-client-id:\t8\ndrm-engine-video:\t5 ns\ndrm-engine-capacity-video:\t2\n".to_owned();
        let sum = engines([one.clone(), one, two].into_iter());
        assert_eq!(sum, [("video".to_owned(), 105)].into());
    }

    #[test]
    fn threads_map_to_parts() {
        assert_eq!(part_of("send-src:src", false), "send");
        assert_eq!(part_of("recv-src:src", false), "receive");
        assert_eq!(part_of("amsel", true), "network");
        assert_eq!(part_of("GstWlDisplay", false), "other");
    }
}
