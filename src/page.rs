// SPDX-License-Identifier: GPL-3.0-or-later
//! Which guest page the link of a call points at: `--page`, else the variable, else the settings
//! file, else the default.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use amsel_core::link::{PAGE, page_ok};

/// The variable which names the guest page for one shell or service.
pub const VARIABLE: &str = "AMSEL_PAGE";

/// An address set for good which no link can point at, and where it stands.
#[derive(Debug, PartialEq)]
pub enum Wrong {
    Variable(String),
    File(PathBuf, String),
}

/// What `key=` under `[section]` in the settings file says, if it says something.
pub fn setting<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let (mut inside, mut found) = (false, None);
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) == Some(section);
        } else if inside
            && let Some((name, value)) = line.split_once('=')
            && name.trim() == key
        {
            found = Some(value.trim()).filter(|value| !value.is_empty());
        }
    }
    found
}

/// Where amsel.conf is, after `XDG_CONFIG_HOME` or `HOME`.
pub fn config_file(env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = |name: &str| env(name).filter(|value| !value.is_empty());
    let config = set("XDG_CONFIG_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
    let config = config.or_else(|| Some(PathBuf::from(set("HOME")?).join(".config")));
    config.map(|folder| folder.join("amsel/amsel.conf"))
}

/// The page for the next link. `option` is what `--page` said, empty without it; it was checked
/// when it was read, and unlike the other two it may name a page without https for a test.
pub fn choose(option: &str, env: impl Fn(&str) -> Option<OsString>) -> Result<String, Wrong> {
    if !option.is_empty() {
        return Ok(option.to_string());
    }
    let set = |name: &str| env(name).filter(|value| !value.is_empty());
    if let Some(value) = set(VARIABLE) {
        return match value.into_string() {
            Ok(page) if page_ok(&page) => Ok(page),
            Ok(page) => Err(Wrong::Variable(page)),
            Err(value) => Err(Wrong::Variable(value.to_string_lossy().into_owned())),
        };
    }
    let Some(file) = config_file(env) else { return Ok(PAGE.into()) };
    let Ok(bytes) = fs::read(&file) else { return Ok(PAGE.into()) };
    match setting(&String::from_utf8_lossy(&bytes), "call", "page") {
        Some(page) if page_ok(page) => Ok(page.into()),
        Some(page) => Err(Wrong::File(file, page.into())),
        None => Ok(PAGE.into()),
    }
}

/// The settings file which the window may write another page into: None where `--page` or the
/// variable decides, or where the file cannot be made. It is made here, empty, since the sandbox
/// later lets the program write this one file and make none.
pub fn changeable(option: &str, env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if !option.is_empty() || env(VARIABLE).is_some_and(|value| !value.is_empty()) {
        return None;
    }
    let file = config_file(env)?;
    fs::create_dir_all(file.parent()?).ok()?;
    OpenOptions::new().append(true).create(true).open(&file).ok()?;
    Some(file)
}

/// What `reports=` under `[call]` says: whether reports are exchanged and kept. None where the
/// settings leave it to the default.
pub fn reports(env: impl Fn(&str) -> Option<OsString>) -> Option<bool> {
    let text = fs::read(config_file(env)?).ok()?;
    match setting(&String::from_utf8_lossy(&text), "call", "reports")? {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

/// The settings file, made if it is not there, for the window to write `reports=` into.
pub fn settings_file(env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let file = config_file(env)?;
    fs::create_dir_all(file.parent()?).ok()?;
    OpenOptions::new().append(true).create(true).open(&file).ok()?;
    Some(file)
}

/// `text` with `page` under `[call]`, or without any for None; all other lines stay.
fn with_setting(text: &str, name: &str, page: Option<&str>) -> String {
    let (mut inside, mut lines, mut at) = (false, Vec::new(), None);
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed == "[call]";
            lines.push(line.to_string());
            if inside {
                at = Some(lines.len());
            }
        } else if !(inside && trimmed.split_once('=').is_some_and(|(key, _)| key.trim() == name)) {
            lines.push(line.to_string());
        }
    }
    if let Some(page) = page {
        let line = format!("{name}={page}");
        match at {
            Some(at) => lines.insert(at, line),
            None => lines.extend(["[call]".to_string(), line]),
        }
    }
    lines.into_iter().map(|line| line + "\n").collect()
}

/// Keeps `page` for the next links. The default is not written down, so that it may move.
pub fn save(file: &Path, page: &str) -> io::Result<()> {
    write(file, "page", Some(page).filter(|page| *page != PAGE))
}

/// Keeps what the person has chosen about reports, which an update leaves alone.
pub fn save_reports(file: &Path, on: bool) -> io::Result<()> {
    write(file, "reports", Some(if on { "on" } else { "off" }))
}

fn write(file: &Path, name: &str, value: Option<&str>) -> io::Result<()> {
    let text = match fs::read(file) {
        // What cannot be read as words is not rewritten.
        Ok(bytes) => String::from_utf8(bytes).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    fs::write(file, with_setting(&text, name, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_chosen_about_reports_stays_beside_the_page() {
        let folder = Folder::new("reports");
        let file = folder.0.join("amsel/amsel.conf");
        let env = |name: &str| (name == "XDG_CONFIG_HOME").then(|| folder.0.clone().into_os_string());
        assert_eq!(reports(env), None);
        save(&file, "https://home.example.org/").unwrap();
        save_reports(&file, false).unwrap();
        assert_eq!(reports(env), Some(false));
        save_reports(&file, true).unwrap();
        assert_eq!(reports(env), Some(true));
        assert_eq!(
            setting(&fs::read_to_string(&file).unwrap(), "call", "page"),
            Some("https://home.example.org/")
        );
    }

    /// An empty folder of its own for one test, gone when dropped.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("amsel-page-{name}-{}", std::process::id()));
            fs::create_dir_all(path.join("amsel")).unwrap();
            Self(path)
        }

        fn write(&self, text: &str) {
            fs::write(self.0.join("amsel/amsel.conf"), text).unwrap();
        }

        fn choose(&self, option: &str, variable: &str) -> Result<String, Wrong> {
            choose(option, |name| match name {
                "XDG_CONFIG_HOME" => Some(self.0.clone().into()),
                VARIABLE => Some(variable.into()),
                _ => None,
            })
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn option_before_variable_before_file_before_default() {
        let folder = Folder::new("order");
        assert_eq!(folder.choose("", "").unwrap(), PAGE, "without a file");
        folder.write("[debuglog]\nenabled=false\n");
        assert_eq!(folder.choose("", "").unwrap(), PAGE, "a file which does not name one");
        folder
            .write("[call]\n  page = https://file.example.org/ \n[debuglog]\npage=https://no.example.org/\n");
        assert_eq!(folder.choose("", "").unwrap(), "https://file.example.org/");
        let variable = "https://variable.example.org/";
        assert_eq!(folder.choose("", variable).unwrap(), variable);
        let option = "http://localhost:8080/";
        assert_eq!(folder.choose(option, variable).unwrap(), option);
    }

    #[test]
    fn the_window_keeps_a_page_and_leaves_the_rest_of_the_file() {
        let folder = Folder::new("save");
        let env = |name: &str| (name == "XDG_CONFIG_HOME").then(|| folder.0.clone().into());
        fs::remove_dir_all(folder.0.join("amsel")).unwrap();
        let file = changeable("", env).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "", "made before the sandbox");
        save(&file, "https://own.example.org/").unwrap();
        assert_eq!(folder.choose("", "").unwrap(), "https://own.example.org/");
        let other = "# mine\n[debuglog]\nenabled=false\n[call]\n page = https://old.example.org/\nx=1\n";
        folder.write(other);
        save(&file, "https://new.example.org/").unwrap();
        let kept = "# mine\n[debuglog]\nenabled=false\n[call]\npage=https://new.example.org/\nx=1\n";
        assert_eq!(fs::read_to_string(&file).unwrap(), kept);
        save(&file, PAGE).unwrap();
        assert!(!fs::read_to_string(&file).unwrap().contains("page"), "the default may move");
        assert_eq!(folder.choose("", "").unwrap(), PAGE);
    }

    #[test]
    fn the_window_changes_nothing_where_the_page_is_given() {
        let folder = Folder::new("given");
        let env = |name: &str| match name {
            "XDG_CONFIG_HOME" => Some(folder.0.clone().into()),
            VARIABLE => Some("https://variable.example.org/".into()),
            _ => None,
        };
        assert_eq!(changeable("", env), None);
        assert_eq!(changeable("https://option.example.org/", |_| None), None);
    }

    #[test]
    fn a_wrong_address_names_its_place() {
        let folder = Folder::new("wrong");
        folder.write("[call]\npage=http://example.org/\n");
        let file = folder.0.join("amsel/amsel.conf");
        assert_eq!(folder.choose("", ""), Err(Wrong::File(file, "http://example.org/".into())));
        assert_eq!(folder.choose("", "example.org"), Err(Wrong::Variable("example.org".into())));
        // What wins is not spoilt by what it wins over.
        assert!(folder.choose("", "https://example.org/").is_ok());
        folder.write("[call]\npage=\n");
        assert_eq!(folder.choose("", "").unwrap(), PAGE, "an empty value is none");
    }

    #[test]
    fn the_folder_below_home_counts_without_xdg() {
        let folder = Folder::new("home");
        fs::create_dir_all(folder.0.join(".config/amsel")).unwrap();
        fs::write(folder.0.join(".config/amsel/amsel.conf"), "[call]\npage=https://home.example.org/\n")
            .unwrap();
        let env = |name: &str| match name {
            "HOME" => Some(folder.0.clone().into()),
            "XDG_CONFIG_HOME" => Some("relative".into()),
            _ => None,
        };
        assert_eq!(choose("", env).unwrap(), "https://home.example.org/");
    }
}
