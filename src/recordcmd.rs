// SPDX-License-Identifier: GPL-3.0-or-later
//! `amsel report --saved` and `--delete`: the reports of both sides which calls have left here.

use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use amsel_core::records;
use gettextrs::{gettext, pgettext};

use crate::{complain, fill, note, out};

/// What `amsel report` shall do with the saved reports.
#[derive(Debug, Default, PartialEq)]
pub struct Options {
    pub delete: bool,
    pub yes: bool,
    pub dry_run: bool,
}

pub fn run(o: &Options) -> ExitCode {
    let Some(folder) = crate::records_folder() else {
        complain(&gettext("There is no home folder, so there are no saved reports."), "");
        return ExitCode::FAILURE;
    };
    let stdin = std::io::stdin();
    let mut lock = stdin.lock();
    let answer = stdin.is_terminal().then_some(&mut lock as &mut dyn BufRead);
    ExitCode::from(act(&folder, o, answer))
}

/// `answer` is None without a terminal.
fn act(folder: &Path, o: &Options, answer: Option<&mut dyn BufRead>) -> u8 {
    let files = records::list(folder);
    if files.is_empty() {
        note(&fill(gettext("There are no saved reports in {}."), &[&folder.display().to_string()]));
        return 0;
    }
    if !o.delete {
        for file in &files {
            out(&file.display().to_string());
        }
        note(&gettext("One file per call, kept for 14 days. “amsel report --delete” removes them."));
        return 0;
    }
    let what = |text: String| fill(text, &[&files.len().to_string(), &folder.display().to_string()]);
    if o.dry_run {
        out(&what(gettext("Would delete {} saved reports in {}.")));
        return 0;
    }
    if !o.yes {
        let Some(answer) = answer else {
            complain(&gettext("Without a terminal, deleting needs -y/--yes."), "");
            return 2;
        };
        let _ = write!(std::io::stderr(), "{} ", what(gettext("Delete {} saved reports in {}? [y/N]")));
        let mut line = String::new();
        let _ = answer.read_line(&mut line);
        let said = line.trim().to_lowercase();
        // Translators: the letter which confirms, as in “[y/N]”.
        if said != "y"
            && said != "yes"
            && said != pgettext("answer", "y")
            && said != pgettext("answer", "yes")
        {
            note(&gettext("Nothing was deleted."));
            return 1;
        }
    }
    match records::delete(folder) {
        Ok(_) => {
            out(&what(gettext("Deleted {} saved reports in {}.")));
            0
        }
        Err(e) => {
            complain(
                &fill(gettext("{} cannot be deleted: {}"), &[&folder.display().to_string(), &e.to_string()]),
                "",
            );
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guest_page_has_the_same_default_as_this_version() {
        let on = records::default_on(env!("CARGO_PKG_VERSION"));
        let page = include_str!("../web/index.html");
        assert!(page.contains(&format!("const REPORTS_ON = {on};")), "web/index.html: REPORTS_ON");
    }

    #[test]
    fn the_docs_name_every_value_a_report_may_hold() {
        let list: serde_json::Value = serde_json::from_str(include_str!("../core/troubles.json")).unwrap();
        for value in list["values"].as_array().unwrap() {
            let named = format!("`{}`", value.as_str().unwrap());
            for doc in [include_str!("../docs/troubles.md"), include_str!("../docs/de/troubles.md")] {
                assert!(doc.contains(&named), "docs/troubles.md: {named}");
            }
        }
    }

    #[test]
    fn deleting_asks_first() {
        let folder = std::env::temp_dir().join(format!("amsel-recordcmd-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("1-0123456789abcdef.json");
        std::fs::write(&file, "{}").unwrap();
        let delete = Options { delete: true, ..Default::default() };
        assert_eq!(act(&folder, &delete, None), 2);
        assert_eq!(act(&folder, &delete, Some(&mut &b"n\n"[..])), 1);
        assert_eq!(act(&folder, &Options { dry_run: true, delete: true, yes: false }, None), 0);
        assert!(file.exists());
        assert_eq!(act(&folder, &delete, Some(&mut &b"y\n"[..])), 0);
        assert!(!file.exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
