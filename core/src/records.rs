// SPDX-License-Identifier: GPL-3.0-or-later
//! What a call keeps of itself afterwards: one file per call with the report of this side and of
//! the other one, both made of the same list of words and numbers, see `trouble`. The files stay
//! on this device, for [`DAYS`] days and up to [`MOST`] bytes together.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How long a record is kept.
pub const DAYS: u64 = 14;
/// How large all records may be together; the oldest go first.
pub const MOST: u64 = 10 * 1024 * 1024;

/// Whether reports are exchanged and kept unless the person has said otherwise: while Amsel is
/// before its 1.0.0, so that faults can be found. What somebody has chosen stays.
pub fn default_on(version: &str) -> bool {
    version.split('.').next() == Some("0")
}

/// Whether this is a name Amsel gives a record. Nothing else in the folder is ever touched.
fn ours(name: &str) -> bool {
    let Some((time, call)) = name.strip_suffix(".json").and_then(|stem| stem.split_once('-')) else {
        return false;
    };
    !time.is_empty()
        && time.bytes().all(|b| b.is_ascii_digit())
        && call.len() == 16
        && call.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The records in `folder`, the oldest first.
pub fn list(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut found: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter(|entry| entry.file_name().to_str().is_some_and(ours))
        .map(|entry| entry.path())
        .collect();
    found.sort();
    found
}

/// Removes every record; returns how many there were.
pub fn delete(folder: &Path) -> io::Result<usize> {
    let found = list(folder);
    for file in &found {
        fs::remove_file(file)?;
    }
    Ok(found.len())
}

/// Removes what is too old, then the oldest until the rest and `coming` bytes fit.
fn prune(folder: &Path, keep: &Path, coming: u64, now: SystemTime) {
    let mut kept = Vec::new();
    for file in list(folder).into_iter().filter(|file| file != keep) {
        let Ok(found) = fs::metadata(&file) else { continue };
        let age = found.modified().ok().and_then(|then| now.duration_since(then).ok());
        if age.is_some_and(|age| age > Duration::from_secs(DAYS * 24 * 60 * 60)) {
            let _ = fs::remove_file(&file);
        } else {
            kept.push((file, found.len()));
        }
    }
    let mut all: u64 = kept.iter().map(|(_, size)| size).sum::<u64>() + coming;
    for (file, size) in kept {
        if all <= MOST {
            break;
        }
        if fs::remove_file(file).is_ok() {
            all -= size;
        }
    }
}

/// The record of one call.
pub struct Record {
    file: PathBuf,
}

impl Record {
    /// `call` is the random name of the first connection of the call.
    pub fn new(folder: &Path, call: &str) -> Self {
        let began = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        Record { file: folder.join(format!("{began}-{call}.json")) }
    }

    /// Writes the record as it is now over the one before, so that a call which breaks off leaves
    /// its last state. Only the person may read it.
    pub fn write(&self, report: &serde_json::Value) -> io::Result<()> {
        let Some(folder) = self.file.parent() else { return Ok(()) };
        let mut private = fs::DirBuilder::new();
        let mut options = fs::OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
            private.mode(0o700);
            options.mode(0o600);
        }
        private.recursive(true).create(folder)?;
        let text = format!("{report:#}\n");
        prune(folder, &self.file, text.len() as u64, SystemTime::now());
        let next = self.file.with_extension("part");
        options.write(true).create(true).truncate(true);
        options.open(&next)?.write_all(text.as_bytes())?;
        fs::rename(next, &self.file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("amsel-records-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn exchange_is_on_before_the_first_stable_version_only() {
        assert!(default_on("0.6.0"));
        assert!(default_on("0.99.0"));
        assert!(!default_on("1.0.0"));
        assert!(!default_on("10.0.0"));
    }

    #[test]
    fn a_record_is_written_over_and_deleted() {
        let folder = Folder::new("write");
        let record = Record::new(&folder.0, "0123456789abcdef");
        record.write(&json!({"made": 1})).unwrap();
        record.write(&json!({"made": 2})).unwrap();
        fs::write(folder.0.join("mine.json"), "not a record").unwrap();
        let found = list(&folder.0);
        assert_eq!(found.len(), 1);
        assert!(fs::read_to_string(&found[0]).unwrap().contains("\"made\": 2"));
        assert_eq!(delete(&folder.0).unwrap(), 1);
        assert!(folder.0.join("mine.json").exists());
    }

    #[test]
    fn old_and_large_records_go() {
        let folder = Folder::new("prune");
        fs::create_dir_all(&folder.0).unwrap();
        let (first, second) =
            (folder.0.join("1-0123456789abcdef.json"), folder.0.join("2-0123456789abcdef.json"));
        fs::write(&first, vec![b' '; MOST as usize]).unwrap();
        fs::write(&second, "{}").unwrap();
        prune(&folder.0, &folder.0.join("new"), 1, SystemTime::now());
        assert_eq!(list(&folder.0), std::slice::from_ref(&second));
        let later = SystemTime::now() + Duration::from_secs((DAYS + 1) * 24 * 60 * 60);
        prune(&folder.0, &folder.0.join("new"), 1, later);
        assert!(list(&folder.0).is_empty());
    }
}
