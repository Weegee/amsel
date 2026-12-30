// SPDX-License-Identifier: GPL-3.0-or-later
//! Which guest page the link of a call points at: `--page`, else the variable, else the settings
//! file, else the default.

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;

use amsel_core::link::{PAGE, page_ok};

/// The variable which names the guest page for one shell or service.
pub const VARIABLE: &str = "AMSEL_PAGE";

/// An address set for good which no link can point at, and where it stands.
#[derive(Debug, PartialEq)]
pub enum Wrong {
    Variable(String),
    File(PathBuf, String),
}

/// What `page=` under `[call]` in the settings file says, if it says something.
fn setting(text: &str) -> Option<&str> {
    let (mut inside, mut found) = (false, None);
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[call]";
        } else if inside
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "page"
        {
            found = Some(value.trim()).filter(|value| !value.is_empty());
        }
    }
    found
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
    let config = set("XDG_CONFIG_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
    let config = config.or_else(|| Some(PathBuf::from(set("HOME")?).join(".config")));
    let Some(file) = config.map(|folder| folder.join("amsel/amsel.conf")) else { return Ok(PAGE.into()) };
    let Ok(bytes) = fs::read(&file) else { return Ok(PAGE.into()) };
    match setting(&String::from_utf8_lossy(&bytes)) {
        Some(page) if page_ok(page) => Ok(page.into()),
        Some(page) => Err(Wrong::File(file, page.into())),
        None => Ok(PAGE.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
