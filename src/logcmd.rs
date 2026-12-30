// SPDX-License-Identifier: GPL-3.0-or-later
//! `amsel log`: where the debug log is, and how to read, open and delete it. The window cannot
//! offer this, because a call may neither start other programs nor write anywhere else.

use std::ffi::OsString;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use gettextrs::{gettext, pgettext};

use crate::debuglog;
use crate::{complain, fill, note, out, refused, style, without_secret};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Action {
    #[default]
    Where,
    Show,
    Open,
    Delete,
    Help,
}

#[derive(Debug, Default)]
pub struct Options {
    action: Action,
    yes: bool,
    dry_run: bool,
    file: Option<PathBuf>,
}

/// What follows `amsel log`.
pub fn arguments(args: impl IntoIterator<Item = OsString>) -> Result<Options, String> {
    use lexopt::prelude::*;
    let mut o = Options::default();
    let mut parser = lexopt::Parser::from_args(args);
    while let Some(arg) = parser.next().map_err(refused)? {
        match arg {
            Short('h') | Long("help") => return Ok(Options { action: Action::Help, ..o }),
            Short('y') | Long("yes") => o.yes = true,
            Short('n') | Long("dry-run") => o.dry_run = true,
            Long("log-file") => o.file = Some(parser.value().map_err(refused)?.into()),
            Value(word) if o.action == Action::Where => {
                o.action = match word.to_str() {
                    Some("show") => Action::Show,
                    Some("open") => Action::Open,
                    Some("delete") => Action::Delete,
                    _ => {
                        let word = without_secret(&word.to_string_lossy());
                        let what = gettext("“amsel log” knows show, open and delete, not “{}”.");
                        return Err(fill(what, &[&word]));
                    }
                };
            }
            other => return Err(refused(other.unexpected())),
        }
    }
    if o.action != Action::Delete && (o.yes || o.dry_run) {
        return Err(gettext("--yes and --dry-run belong to “amsel log delete”."));
    }
    Ok(o)
}

fn help() {
    let s = style(std::io::stdout().is_terminal());
    let title = |what: String| out(&format!("\n{}{what}{}", s.bold, s.off));
    let row = |command: &str, what: String| out(&format!("  {}{command:<18}{} {what}", s.code, s.off));
    let option = |name: &str, what: String| out(&format!("  {}{name:<22}{} {what}", s.code, s.off));
    let usage = gettext("Usage:");
    let options = gettext("OPTIONS");
    out(&format!("{usage} {}amsel log [show|open|delete] [{options}]{}\n", s.code, s.off));
    out(&gettext("Find, read and delete the debug log of Amsel."));
    out(&gettext("It holds no links and never leaves this computer."));
    title(gettext("Commands"));
    row("amsel log", gettext("Show where it is and how large"));
    row("amsel log show", gettext("Print it, oldest lines first"));
    row("amsel log open", gettext("Open its folder"));
    row("amsel log delete", gettext("Delete it; asks first"));
    title(gettext("Examples"));
    out(&format!("  {}", gettext("Save it to send it along:")));
    out(&format!("    {}amsel log show > amsel-debug.jsonl{}", s.code, s.off));
    title(gettext("Options"));
    option("-y, --yes", gettext("“delete” without asking"));
    option("-n, --dry-run", gettext("“delete” only says what it would delete"));
    option("    --log-file=FILE", gettext("Use this log file instead"));
    option("-h, --help", gettext("Show this help"));
}

fn kib(files: &[(PathBuf, u64)]) -> String {
    files.iter().map(|(_, size)| size).sum::<u64>().div_ceil(1024).to_string()
}

fn list(folder: &Path, files: &[(PathBuf, u64)]) {
    let s = style(std::io::stdout().is_terminal());
    let title = fill(gettext("Debug log: {} KiB in {}"), &[&kib(files), &folder.display().to_string()]);
    out(&format!("{}● {title}{}", s.bold, s.off));
    let row = |command: &str, what: String| out(&format!("  {}{command:<18}{} {what}", s.code, s.off));
    row("amsel log show", gettext("Read it"));
    row("amsel log open", gettext("Open its folder"));
    row("amsel log delete", gettext("Delete it"));
}

/// Oldest first. A closed pipe ends silently.
fn show(files: &[(PathBuf, u64)]) {
    let mut stdout = std::io::stdout().lock();
    for (file, _) in files {
        let Ok(text) = std::fs::read(file) else { continue };
        if stdout.write_all(&text).is_err() {
            break;
        }
    }
}

/// Asks before it deletes. `answer` is None without a terminal.
fn delete(folder: &str, files: &[(PathBuf, u64)], o: &Options, answer: Option<&mut dyn BufRead>) -> u8 {
    let what = |text: String| fill(text, &[folder, &kib(files)]);
    if o.dry_run {
        out(&what(gettext("Would delete the debug log in {} ({} KiB).")));
        return 0;
    }
    if !o.yes {
        let Some(answer) = answer else {
            complain(&gettext("Without a terminal, deleting needs -y/--yes."), "");
            return 2;
        };
        let _ = write!(std::io::stderr(), "{} ", what(gettext("Delete the debug log in {} ({} KiB)? [y/N]")));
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
    for (file, _) in files {
        if let Err(e) = std::fs::remove_file(file) {
            complain(
                &fill(gettext("{} cannot be deleted: {}"), &[&file.display().to_string(), &e.to_string()]),
                "",
            );
            return 1;
        }
    }
    out(&what(gettext("Deleted the debug log in {} ({} KiB).")));
    0
}

pub fn run(o: Options) -> ExitCode {
    if o.action == Action::Help {
        help();
        return ExitCode::SUCCESS;
    }
    let Some(config) = debuglog::configure(None, o.file.clone(), |name| std::env::var_os(name)) else {
        complain(&gettext("There is no home folder, so there is no debug log."), "");
        return ExitCode::FAILURE;
    };
    let folder = match config.path.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(folder) => folder.to_path_buf(),
        None => PathBuf::from("."),
    };
    let files = debuglog::files(&config.path, config.named);
    if files.is_empty() {
        note(&fill(gettext("There is no debug log in {}."), &[&folder.display().to_string()]));
        return ExitCode::SUCCESS;
    }
    match o.action {
        Action::Help => {}
        Action::Where => list(&folder, &files),
        Action::Show => show(&files),
        Action::Open => {
            let opened = std::process::Command::new("xdg-open").arg(&folder).status();
            if !opened.is_ok_and(|status| status.success()) {
                complain(
                    &fill(gettext("The folder {} cannot be opened."), &[&folder.display().to_string()]),
                    &gettext("Check that xdg-open is installed."),
                );
                return ExitCode::FAILURE;
            }
        }
        Action::Delete => {
            let stdin = std::io::stdin();
            let terminal = stdin.is_terminal();
            let mut lock = stdin.lock();
            let answer = terminal.then_some(&mut lock as &mut dyn BufRead);
            return ExitCode::from(delete(&folder.display().to_string(), &files, &o, answer));
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options, String> {
        arguments(args.iter().map(|a| a.into()))
    }

    #[test]
    fn actions_are_understood() {
        assert_eq!(parse(&[]).unwrap().action, Action::Where);
        assert_eq!(parse(&["show"]).unwrap().action, Action::Show);
        let o = parse(&["delete", "-n", "--log-file=/tmp/x.log"]).unwrap();
        assert!(o.action == Action::Delete && o.dry_run && !o.yes && o.file.is_some());
        for args in [&["--help"][..], &["-h"], &["show", "--help"], &["delete", "-h"]] {
            assert_eq!(parse(args).unwrap().action, Action::Help, "{args:?}");
        }
        for args in [&["all"][..], &["show", "open"], &["show", "-y"], &["--page=x"]] {
            assert!(parse(args).is_err(), "{args:?}");
        }
        let said = parse(&["https://example.org/#SECRETSECRET"]).unwrap_err();
        assert!(!said.contains("SECRETSECRET"), "{said}");
    }

    #[test]
    fn deleting_asks_first_and_takes_only_the_log() {
        let folder = std::env::temp_dir().join(format!("amsel-logcmd-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("amsel.log");
        let line = "{\"ts\":\"2026-01-01T00:00:00.000Z\"}\n";
        std::fs::write(&path, line).unwrap();
        std::fs::write(folder.join("amsel.log.1"), line).unwrap();
        std::fs::write(folder.join("notes.txt"), "kept").unwrap();
        // A file of the user which was named by mistake is not a log.
        assert!(debuglog::files(&folder.join("notes.txt"), true).is_empty());
        let files = debuglog::files(&path, false);
        assert_eq!(files.len(), 2);
        let mut o = Options { action: Action::Delete, dry_run: true, ..Default::default() };
        assert_eq!(delete("there", &files, &o, None), 0);
        o.dry_run = false;
        assert_eq!(delete("there", &files, &o, None), 2);
        assert_eq!(delete("there", &files, &o, Some(&mut "n\n".as_bytes())), 1);
        assert!(path.exists());
        assert_eq!(delete("there", &files, &o, Some(&mut "y\n".as_bytes())), 0);
        assert!(!path.exists() && !folder.join("amsel.log.1").exists() && folder.join("notes.txt").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
