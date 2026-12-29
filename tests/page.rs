// SPDX-License-Identifier: GPL-3.0-or-later
//! The guest page in the link of the built program (see src/page.rs). Nothing here reaches a
//! network: with `--address` no router and no public server is asked.

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};

fn amsel(home: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_amsel"));
    command.arg("call").args(["--no-window", "--camera=test", "--json", "--address=127.0.0.1"]).args(args);
    command.env_remove("AMSEL_PAGE").env("LANGUAGE", "C").env("HOME", home);
    for (variable, folder) in
        [("XDG_CONFIG_HOME", "config"), ("XDG_STATE_HOME", "state"), ("XDG_RUNTIME_DIR", "")]
    {
        command.env(variable, home.join(folder));
    }
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command
}

/// Starts a call, takes the link it prints and ends the call.
fn link(home: &Path, args: &[&str]) -> String {
    let mut call = amsel(home, args).spawn().unwrap();
    let first = BufReader::new(call.stdout.take().unwrap()).lines().next();
    call.kill().unwrap();
    call.wait().unwrap();
    let line = first.expect("a line with the link").unwrap();
    let event: serde_json::Value = serde_json::from_str(&line).unwrap();
    event["url"].as_str().expect("the first event is the link").to_string()
}

#[test]
fn a_call_links_to_the_default_page_or_the_one_of_the_settings() {
    let home = std::env::temp_dir().join(format!("amsel-link-{}", std::process::id()));
    fs::create_dir_all(home.join("config/amsel")).unwrap();
    assert!(link(&home, &[]).starts_with("https://weegee.github.io/amsel-guest/#"), "without any option");

    let file = home.join("config/amsel/amsel.conf");
    fs::write(&file, "[call]\npage=https://example.org/amsel/\n").unwrap();
    assert!(link(&home, &[]).starts_with("https://example.org/amsel/#"), "as the settings say");
    assert!(link(&home, &["--page=https://example.net/"]).starts_with("https://example.net/#"), "the option");

    fs::write(&file, "[call]\npage=http://example.org/\n").unwrap();
    let mut call = amsel(&home, &[]).spawn().unwrap();
    let mut said = String::new();
    call.stderr.take().unwrap().read_to_string(&mut said).unwrap();
    assert_eq!(call.wait().unwrap().code(), Some(2), "{said}");
    assert!(said.contains(file.to_str().unwrap()), "the message names the place: {said}");
    fs::remove_dir_all(home).unwrap();
}
