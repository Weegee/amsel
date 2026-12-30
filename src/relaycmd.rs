// SPDX-License-Identifier: GPL-3.0-or-later
//! `amsel relay`: servers of the user which help guests from outside in. The window for them is in
//! `relaywindow.rs`; both do the same with what is here.
//!
//! Which servers there are is in `relays.conf`, one per line and the first ones first. What is
//! secret is in the keyring of the desktop alone.

use std::ffi::OsString;
use std::io::{BufRead, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};

use amsel_core::turn::{ACCESS, Access};
use amsel_core::ways::{self, Check, Plan};
use gettextrs::gettext;

use crate::{PROG, complain, fill, note, out, refused, relaywindow, style, without_secret};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Relay,
    Turn,
    Stun,
    Cloudflare,
}

impl Kind {
    const ALL: [Kind; 4] = [Kind::Relay, Kind::Turn, Kind::Stun, Kind::Cloudflare];

    /// As in the command and the file.
    fn word(self) -> &'static str {
        match self {
            Kind::Relay => "amsel",
            Kind::Turn => "turn",
            Kind::Stun => "stun",
            Kind::Cloudflare => "cloudflare",
        }
    }

    fn parse(text: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.word() == text)
    }

    pub fn secret(self) -> bool {
        matches!(self, Kind::Turn | Kind::Cloudflare)
    }

    /// What it does and what it learns.
    fn purpose(self) -> String {
        match self {
            Kind::Relay => gettext("tells from where your guest calls; sees both IP addresses"),
            Kind::Turn => {
                gettext("passes the encrypted call on if nothing else works; sees both IP addresses")
            }
            Kind::Stun => gettext("tells how the internet sees you; sees your IP address"),
            Kind::Cloudflare => gettext("like turn, with your own Cloudflare account"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub kind: Kind,
    /// Its address, for Cloudflare the number of the key.
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Servers {
    pub list: Vec<Server>,
    pub only: bool,
}

impl Servers {
    fn parse(text: &str) -> Servers {
        let mut servers = Servers::default();
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            let (key, value) = (key.trim(), value.trim());
            if key == "only" {
                servers.only = matches!(value, "true" | "yes" | "on" | "1");
            } else if let Some(kind) = Kind::parse(key).filter(|kind| good(*kind, value)) {
                servers.list.push(Server { kind, name: value.into() });
            }
        }
        servers
    }

    fn text(&self) -> String {
        let list = self.list.iter().map(|s| format!("{}={}\n", s.kind.word(), s.name));
        format!("only={}\n{}", self.only, list.collect::<String>())
    }

    pub fn load() -> Servers {
        let text = file().and_then(|f| std::fs::read_to_string(f).ok());
        text.map(|t| Servers::parse(&t)).unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        replace(&file().ok_or(std::io::ErrorKind::NotFound)?, &self.text())
    }
}

/// Writes a file so that at no moment there is half of it.
pub fn replace(file: &std::path::Path, text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(file.parent().expect("a folder"))?;
    let new = file.with_extension("new");
    std::fs::write(&new, text)?;
    std::fs::rename(new, file)
}

fn file() -> Option<PathBuf> {
    folder().map(|folder| folder.join("relays.conf"))
}

/// Where the settings of the user are.
pub fn folder() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let folder = set("XDG_CONFIG_HOME").filter(|p| p.is_absolute());
    Some(folder.or_else(|| Some(set("HOME")?.join(".config")))?.join("amsel"))
}

/// Whether this can be the name of such a server.
fn good(kind: Kind, name: &str) -> bool {
    let extra = if kind == Kind::Cloudflare { "" } else { ".-:[]" };
    (1..=200).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
}

/// Where the secrets are; another place in the tests.
pub trait Keyring {
    fn get(&self, server: &Server) -> Option<String>;
    fn set(&self, server: &Server, secret: &str) -> bool;
    fn clear(&self, server: &Server);
}

/// The keyring of the desktop over `secret-tool`, which takes the secret from its stdin.
pub struct Desktop;

impl Desktop {
    fn tool(action: &[&str], server: &Server) -> Command {
        let mut tool = Command::new("secret-tool");
        tool.args(action).args(["application", "amsel", "kind", server.kind.word(), "server", &server.name]);
        tool.stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::null());
        tool
    }
}

impl Keyring for Desktop {
    fn get(&self, server: &Server) -> Option<String> {
        let told = Desktop::tool(&["lookup"], server).stdout(Stdio::piped()).output().ok()?;
        let secret = String::from_utf8(told.stdout).ok()?;
        let secret = secret.trim_end_matches('\n');
        (told.status.success() && !secret.is_empty()).then(|| secret.into())
    }

    fn set(&self, server: &Server, secret: &str) -> bool {
        let label = format!("--label=Amsel: {}", server.name);
        feed(Desktop::tool(&["store", &label], server), secret).is_some_and(|told| told.status.success())
    }

    fn clear(&self, server: &Server) {
        let _ = Desktop::tool(&["clear"], server).status();
    }
}

/// Runs a program with this text on its stdin.
pub fn feed(mut command: Command, text: &str) -> Option<std::process::Output> {
    let mut child = command.stdin(Stdio::piped()).spawn().ok()?;
    let written = child.stdin.take()?.write_all(text.as_bytes());
    let told = child.wait_with_output().ok()?;
    written.ok().map(|()| told)
}

/// Where Cloudflare gives out access for a day.
const CLOUDFLARE: &str = "https://rtc.live.cloudflare.com";

/// Has Cloudflare make access for a day out of the lasting key, which stays on this computer.
/// curl gets the key over its stdin, where no list of processes shows it.
fn cloudflare(at: &str, id: &str, token: &str) -> Result<Access, Check> {
    let clean = |text: &str| text.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c));
    if !clean(token) || !clean(id) {
        return Err(Check::Refused);
    }
    let mut curl = Command::new("curl");
    curl.args(["-q", "--silent", "--max-time", "4", "--proto", "=https,http", "--config", "-"]);
    curl.args(["--write-out", "\n%{http_code}"]).stdout(Stdio::piped()).stderr(Stdio::null());
    let order = format!(
        "url = \"{at}/v1/turn/keys/{id}/credentials/generate-ice-servers\"\n\
         header = \"Authorization: Bearer {token}\"\nheader = \"Content-Type: application/json\"\n\
         data = \"{{\\\"ttl\\\": {}}}\"\n",
        ACCESS.as_secs()
    );
    let told = feed(curl, &order).ok_or(Check::Silent)?;
    let text = String::from_utf8_lossy(&told.stdout);
    let (body, code) = text.rsplit_once('\n').ok_or(Check::Silent)?;
    match code {
        "200" | "201" => read_access(body).ok_or(Check::Silent),
        "400" | "401" | "403" | "404" => Err(Check::Refused),
        _ => Err(Check::Silent),
    }
}

fn read_access(body: &str) -> Option<Access> {
    let told: serde_json::Value = serde_json::from_str(body).ok()?;
    let text = |v: &serde_json::Value, key: &str| Some(v.get(key)?.as_str()?.to_string());
    told["iceServers"].as_array()?.iter().find_map(|entry| {
        let (user, password) = (text(entry, "username")?, text(entry, "credential")?);
        let servers = entry["urls"].as_array()?.iter().filter_map(|url| url.as_str()?.strip_prefix("turn:"));
        let udp = servers.filter_map(|s| s.strip_suffix("?transport=udp"));
        let server = udp.min_by_key(|s| !s.ends_with(":3478"))?.to_string();
        Some(Access { server, user, password })
    })
}

/// What the servers do for one call, and what to tell the user about those which cannot help.
pub fn plan(servers: &Servers, keyring: &dyn Keyring) -> (Plan, Vec<String>) {
    let (mut plan, mut said) = (Plan::default(), Vec::new());
    for server in &servers.list {
        let name = server.name.clone();
        let secret = || keyring.get(server).ok_or(());
        match server.kind {
            Kind::Relay => plan.relays.push(name),
            Kind::Stun => plan.stun.push(name),
            Kind::Turn | Kind::Cloudflare => match secret() {
                Err(()) => {
                    let text = gettext(
                        "The keyring does not give out the key for {}, so this call does without it.",
                    );
                    said.push(fill(text, &[&server.name]));
                }
                Ok(secret) => match access(server, &secret) {
                    Ok(access) => plan.turn.push(access),
                    Err(why) => said.push(problem(server, why)),
                },
            },
        }
    }
    if !servers.only {
        plan.public = ways::PUBLIC.iter().map(|name| name.to_string()).collect();
    }
    (plan, said)
}

fn access(server: &Server, secret: &str) -> Result<Access, Check> {
    if server.kind == Kind::Cloudflare {
        return cloudflare(CLOUDFLARE, &server.name, secret);
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    Ok(Access::from_key(&server.name, secret, now.map_or(0, |t| t.as_secs())))
}

/// Asks this server alone.
pub fn check(server: &Server, secret: Option<&str>) -> Check {
    let mut plan = Plan::default();
    match (server.kind, secret) {
        (Kind::Relay, _) => plan.relays.push(server.name.clone()),
        (Kind::Stun, _) => plan.stun.push(server.name.clone()),
        (_, None) => return Check::Refused,
        (_, Some(secret)) => match access(server, secret) {
            Ok(access) => plan.turn.push(access),
            Err(why) => return why,
        },
    }
    ways::check(plan)
}

pub fn problem(server: &Server, why: Check) -> String {
    let text = match why {
        Check::Works => gettext("{} works."),
        Check::Bare => gettext(
            "{} works, but without DTLS: the network can see what Amsel asks it, not the call itself.",
        ),
        Check::Unknown => gettext("There is no server named {}. Check the spelling and your connection."),
        Check::Silent => {
            gettext("{} does not answer. Check that it runs and that its firewall lets Amsel through.")
        }
        Check::Forbidden => gettext(
            "{} takes the key, but does not let you and your guest meet there. For coturn, add its own address as allowed-peer-ip.",
        ),
        Check::Refused => gettext(
            "{} refuses the key. Check the key, or ask whoever runs the server whether it gives access by key.",
        ),
    };
    fill(text, &[&server.name])
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Action {
    #[default]
    List,
    Add(Server),
    Remove(String),
    Check,
    Only(bool),
    Window,
    Help,
}

/// The server of this name, or why there cannot be one.
pub fn named(kind: Kind, name: &str) -> Result<Server, String> {
    if good(kind, name) {
        return Ok(Server { kind, name: name.into() });
    }
    let text = match kind {
        Kind::Cloudflare => gettext("The ID of a Cloudflare key has only letters and digits, not “{}”."),
        _ => gettext("A server needs a name or an IP address, not “{}”."),
    };
    Err(fill(text, &[&without_secret(name)]))
}

/// What follows `amsel relay`.
pub fn arguments(args: impl IntoIterator<Item = OsString>) -> Result<Action, String> {
    use lexopt::prelude::*;
    let mut words = Vec::new();
    let mut parser = lexopt::Parser::from_args(args);
    while let Some(arg) = parser.next().map_err(refused)? {
        match arg {
            Short('h') | Long("help") => return Ok(Action::Help),
            Value(word) => words.push(word.string().map_err(refused)?),
            other => return Err(refused(other.unexpected())),
        }
    }
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    Ok(match words[..] {
        [] => Action::List,
        ["check"] => Action::Check,
        ["window"] => Action::Window,
        ["only", "on"] => Action::Only(true),
        ["only", "off"] => Action::Only(false),
        ["remove", name] => Action::Remove(name.into()),
        ["add", kind, name] => {
            let Some(kind) = Kind::parse(kind) else {
                let text = gettext("A server is one of amsel, turn, stun and cloudflare, not “{}”.");
                return Err(fill(text, &[&without_secret(kind)]));
            };
            Action::Add(named(kind, name)?)
        }
        // Never repeated: somebody may have put the key there.
        ["add", _, _, ..] => {
            return Err(gettext(
                "Give only kind and address. Amsel asks for the key, so that no list of commands keeps it.",
            ));
        }
        _ => {
            return Err(gettext(
                "“amsel relay” knows add KIND ADDRESS, remove ADDRESS, check, only on, only off and window.",
            ));
        }
    })
}

/// What came over the keyboard, a byte at a time and without the help of the terminal.
#[derive(Debug, PartialEq, Eq)]
enum Typed {
    Line(String),
    /// Ctrl+C.
    Stopped,
}

fn typed(keys: impl Iterator<Item = u8>) -> Typed {
    let mut line = Vec::new();
    for key in keys {
        match key {
            3 => return Typed::Stopped,
            b'\n' | b'\r' | 4 => break,
            // Backspace takes back a whole letter, Ctrl+U everything.
            8 | 127 => while line.pop().is_some_and(|byte: u8| byte & 0xc0 == 0x80) {},
            21 => line.clear(),
            _ => line.push(key),
        }
    }
    Typed::Line(String::from_utf8_lossy(&line).into_owned())
}

/// What can be a key, without what a clipboard adds around it.
pub fn clean(key: &str) -> Option<String> {
    let key = key.trim();
    (!key.is_empty() && !key.contains(char::is_control)).then(|| key.into())
}

/// Reads one line without showing it.
fn secret(question: &str) -> Option<String> {
    use rustix::termios::{LocalModes, OptionalActions, SpecialCodeIndex, tcgetattr, tcsetattr};
    let stdin = std::io::stdin();
    let Some(before) = stdin.is_terminal().then(|| tcgetattr(&stdin).ok()).flatten() else {
        let mut line = String::new();
        stdin.lock().read_line(&mut line).ok()?;
        return clean(&line);
    };
    let _ = write!(std::io::stderr(), "{question} ");
    let mut quiet = before.clone();
    // Every key arrives at once, Ctrl+C too, so the terminal is never left silent.
    quiet.local_modes.remove(LocalModes::ECHO | LocalModes::ISIG | LocalModes::ICANON);
    quiet.special_codes[SpecialCodeIndex::VMIN] = 1;
    quiet.special_codes[SpecialCodeIndex::VTIME] = 0;
    tcsetattr(&stdin, OptionalActions::Flush, &quiet).ok()?;
    let typed = typed(stdin.lock().bytes().map_while(Result::ok));
    let _ = tcsetattr(&stdin, OptionalActions::Flush, &before);
    note("");
    match typed {
        Typed::Line(line) => clean(&line),
        Typed::Stopped => std::process::exit(130),
    }
}

/// The commands with their purpose, as the list and the help show them.
fn commands(servers: &Servers) {
    let s = style(std::io::stdout().is_terminal());
    let row = |command: &str, what: String| out(&format!("  {}{command:<34}{} {what}", s.code, s.off));
    for kind in Kind::ALL {
        let what = if kind == Kind::Cloudflare { "KEY-ID" } else { "ADDRESS" };
        row(&format!("amsel relay add {} {what}", kind.word()), kind.purpose());
    }
    row("amsel relay window", gettext("Do all this in a window"));
    match servers.only {
        true => row("amsel relay only off", gettext("Ask public servers again")),
        false => row("amsel relay only on", gettext("Never ask a public server")),
    }
}

fn help() {
    let s = style(std::io::stdout().is_terminal());
    let row = |command: &str, what: String| out(&format!("  {}{command:<34}{} {what}", s.code, s.off));
    out(&format!("{} {}{PROG} relay [{}]{}\n", gettext("Usage:"), s.code, gettext("COMMAND"), s.off));
    out(&gettext("Set up servers which help if a guest outside your home does not get through."));
    out(&gettext("Amsel asks for a key itself and keeps it in the keyring."));
    out(&format!("\n{}{}{}", s.bold, gettext("Commands"), s.off));
    row("amsel relay", gettext("Show your servers"));
    row("amsel relay check", gettext("Ask each of them now"));
    row("amsel relay remove ADDRESS", gettext("Remove one"));
    commands(&Servers::default());
    row("amsel relay only off", gettext("Ask public servers again"));
    out(&format!("\n{}{}{}", s.bold, gettext("Examples"), s.off));
    out(&format!("  {}amsel relay add turn turn.example.org{}", s.code, s.off));
    out(&format!("  {}amsel relay add cloudflare 0a1b2c3d{}", s.code, s.off));
}

fn list(servers: &Servers) {
    let s = style(std::io::stdout().is_terminal());
    let row = |command: &str, what: String| out(&format!("  {}{command:<34}{} {what}", s.code, s.off));
    if servers.list.is_empty() {
        out(&format!("{}○ {}{}", s.bold, gettext("No server of your own"), s.off));
        out(&gettext("You need one only if a guest outside your home does not get through."));
    } else {
        out(&format!("{}● {}{}", s.bold, gettext("Your servers, asked in this order"), s.off));
        for server in &servers.list {
            out(&format!("  {:<11} {}{}{}", server.kind.word(), s.code, server.name, s.off));
            out(&format!("  {:<11} {}", "", server.kind.purpose()));
        }
    }
    out(&match servers.only {
        true => gettext("Public servers are off: only your own ones are asked."),
        false => fill(
            gettext("If your router does not help, Amsel also asks {}, which then sees your IP address."),
            &[ways::PUBLIC[0].rsplit_once(':').map_or(ways::PUBLIC[0], |(name, _)| name)],
        ),
    });
    out("");
    if !servers.list.is_empty() {
        row("amsel relay check", gettext("Ask each of them now"));
        row("amsel relay remove ADDRESS", gettext("Remove one"));
    }
    commands(servers);
}

/// What went wrong, and what helps or what it means.
pub type Trouble = (String, String);

pub fn save(servers: &Servers) -> Result<(), Trouble> {
    servers.save().map_err(|e| {
        (fill(gettext("The list of servers cannot be saved: {}"), &[&e.to_string()]), String::new())
    })
}

fn told(done: Result<(), Trouble>) -> u8 {
    done.map_or_else(
        |(what, help)| {
            complain(&what, &help);
            1
        },
        |()| 0,
    )
}

/// Tries the server and keeps it if it works; otherwise nothing changes.
pub fn add(server: &Server, key: Option<&str>, keyring: &dyn Keyring) -> Result<(), Trouble> {
    let found = check(server, key);
    if !found.works() {
        return Err((problem(server, found), gettext("Nothing was added.")));
    }
    put(server, None, key, keyring)
}

/// Keeps a server, at this place of the list or as the last one.
pub fn put(
    server: &Server,
    place: Option<usize>,
    key: Option<&str>,
    keyring: &dyn Keyring,
) -> Result<(), Trouble> {
    if let Some(key) = key
        && !keyring.set(server, key)
    {
        return Err((
            gettext("The key cannot be kept in the keyring, so nothing was added."),
            gettext("Check that secret-tool (libsecret) is installed and the keyring is open."),
        ));
    }
    let mut servers = Servers::load();
    servers.list.retain(|s| s != server);
    let place = place.unwrap_or(usize::MAX).min(servers.list.len());
    servers.list.insert(place, server.clone());
    save(&servers)
}

/// Removes a server and its key.
pub fn remove(server: &Server, keyring: &dyn Keyring) -> Result<(), Trouble> {
    let mut servers = Servers::load();
    servers.list.retain(|s| s != server);
    save(&servers)?;
    if server.kind.secret() {
        keyring.clear(server);
    }
    Ok(())
}

/// Asks for the key if there is one, then adds the server.
fn ask_and_add(server: &Server) -> u8 {
    let mut key = None;
    if server.kind.secret() {
        key = secret(&match server.kind {
            Kind::Cloudflare => gettext("API token of this key:"),
            _ => gettext("Key of the server (static-auth-secret):"),
        });
        if key.is_none() {
            complain(&gettext("Without a key this server gives no access."), "");
            return 2;
        }
    }
    let done = add(server, key.as_deref(), &Desktop);
    if done.is_ok() {
        out(&fill(gettext("{} works and helps from the next call on."), &[&server.name]));
    }
    told(done)
}

pub fn run(action: Action) -> ExitCode {
    let mut servers = Servers::load();
    ExitCode::from(match action {
        Action::List => {
            list(&servers);
            0
        }
        Action::Add(server) => ask_and_add(&server),
        Action::Window => relaywindow::run(),
        Action::Help => {
            help();
            0
        }
        Action::Remove(name) => {
            let gone: Vec<Server> = servers.list.into_iter().filter(|s| s.name == name).collect();
            if gone.is_empty() {
                complain(
                    &fill(gettext("There is no server {}."), &[&without_secret(&name)]),
                    &gettext("“amsel relay” lists them."),
                );
                1
            } else {
                let done = told(gone.iter().try_for_each(|server| remove(server, &Desktop)));
                if done == 0 {
                    out(&fill(gettext("Removed {}."), &[&name]));
                }
                done
            }
        }
        Action::Check => {
            if servers.list.is_empty() {
                note(&gettext("There is no server of your own."));
            }
            let s = style(std::io::stdout().is_terminal());
            let mut bad = 0;
            for server in &servers.list {
                let key = server.kind.secret().then(|| Desktop.get(server)).flatten();
                let found = check(server, key.as_deref());
                let (sign, tone) = if found.works() { ("✓", s.code) } else { ("✗", s.bad) };
                out(&format!("{tone}{sign}{} {}", s.off, problem(server, found)));
                bad |= u8::from(!found.works());
            }
            bad
        }
        Action::Only(only) => {
            servers.only = only;
            let done = told(save(&servers));
            if done == 0 {
                out(&match only {
                    true => gettext("From the next call on only your own servers are asked."),
                    false => gettext(
                        "From the next call on public servers are asked if your router does not help.",
                    ),
                });
            }
            done
        }
    })
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    struct Drawer(Option<&'static str>);

    impl Keyring for Drawer {
        fn get(&self, _: &Server) -> Option<String> {
            self.0.map(Into::into)
        }
        fn set(&self, _: &Server, _: &str) -> bool {
            true
        }
        fn clear(&self, _: &Server) {}
    }

    fn parse(args: &[&str]) -> Result<Action, String> {
        arguments(args.iter().map(|a| a.into()))
    }

    #[test]
    fn commands_are_understood() {
        assert_eq!(parse(&[]), Ok(Action::List));
        assert_eq!(parse(&["only", "on"]), Ok(Action::Only(true)));
        assert_eq!(parse(&["add", "turn", "--help"]), Ok(Action::Help));
        let server = Server { kind: Kind::Turn, name: "turn.example.org:3478".into() };
        assert_eq!(parse(&["add", "turn", "turn.example.org:3478"]), Ok(Action::Add(server)));
        for args in [
            &["add"][..],
            &["add", "other", "relay.example.org"],
            &["add", "turn", "turn:relay.example.org?x"],
            &["add", "cloudflare", "a.b"],
            &["only"],
            &["remove"],
            &["--page=x"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
        let said = parse(&["add", "turn", "turn.example.org", "SECRETSECRET"]).unwrap_err();
        assert!(!said.contains("SECRETSECRET"), "{said}");
    }

    #[test]
    fn a_key_is_typed_without_the_terminal() {
        let line = |keys: &str| typed(keys.bytes());
        assert_eq!(line("north\nmore"), Typed::Line("north".into()));
        assert_eq!(line("noß\x7frth\r"), Typed::Line("north".into()));
        assert_eq!(line("wrong\x15north\x04"), Typed::Line("north".into()));
        assert_eq!(line("nor\x03th\n"), Typed::Stopped);
        assert_eq!(clean(" north\n"), Some("north".into()));
        assert_eq!((clean(" "), clean("no\u{1b}[Arth")), (None, None));
    }

    #[test]
    fn the_file_keeps_the_order_and_skips_junk() {
        let text = "only=true\nturn=turn.example.org\namsel=192.0.2.2:3478\n";
        let servers = Servers::parse(text);
        assert_eq!((servers.list.len(), servers.only), (2, true));
        assert_eq!(servers.text(), text);
        assert_eq!(Servers::parse("odd\nturn=\nstun=a b\nother=x\n"), Servers::default());
    }

    #[test]
    fn own_servers_join_the_public_ones_unless_told_otherwise() {
        let mut servers = Servers::parse("turn=turn.example.org\namsel=192.0.2.2\nstun=192.0.2.3\n");
        let (plan, said) = super::plan(&servers, &Drawer(Some("north")));
        assert_eq!((plan.relays.len(), plan.stun.len(), plan.turn.len(), said.len()), (1, 1, 1, 0));
        assert_eq!(plan.public.len(), ways::PUBLIC.len());
        // The lasting key is not in what goes into the link.
        assert!(!plan.turn[0].password.contains("north") && !plan.turn[0].user.contains("north"));
        servers.only = true;
        let (plan, said) = super::plan(&servers, &Drawer(None));
        assert!(plan.public.is_empty() && plan.turn.is_empty());
        assert!(said[0].contains("turn.example.org"), "{said:?}");
    }

    /// Cloudflare as its documentation describes it; never tried with a real account.
    fn answers(status: &'static str, body: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        let served = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let (mut asked, mut buf) = (String::new(), [0; 1000]);
            while !asked.ends_with('}') {
                let n = stream.read(&mut buf).unwrap();
                asked.push_str(&String::from_utf8_lossy(&buf[..n]));
            }
            let length = body.len();
            write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {length}\r\n\r\n{body}").unwrap();
            asked
        });
        (at, served)
    }

    #[test]
    fn cloudflare_gives_access_for_a_day() {
        let body = r#"{"iceServers":[{"urls":["stun:stun.cloudflare.com:3478"]},{"urls":["turn:turn.cloudflare.com:53?transport=udp","turn:turn.cloudflare.com:3478?transport=udp","turns:turn.cloudflare.com:443?transport=tcp"],"username":"for-a-day","credential":"short"}]}"#;
        let (at, served) = answers("201 Created", body);
        let access = cloudflare(&at, "0a1b", "to-ken").unwrap();
        assert_eq!(access.server, "turn.cloudflare.com:3478");
        assert_eq!((access.user.as_str(), access.password.as_str()), ("for-a-day", "short"));
        let asked = served.join().unwrap();
        assert!(asked.starts_with("POST /v1/turn/keys/0a1b/credentials/generate-ice-servers "), "{asked}");
        assert!(
            asked.contains("Authorization: Bearer to-ken") && asked.ends_with("{\"ttl\": 86400}"),
            "{asked}"
        );
        let (at, _) = answers("401 Unauthorized", "{}");
        assert_eq!(cloudflare(&at, "0a1b", "wrong"), Err(Check::Refused));
        let (at, _) = answers("201 Created", "{}");
        assert_eq!(cloudflare(&at, "0a1b", "to-ken"), Err(Check::Silent));
        // Nothing gets into the orders for curl.
        assert_eq!(cloudflare(&at, "0a1b", "x\"\nurl = \"http://192.0.2.1"), Err(Check::Refused));
    }
}
