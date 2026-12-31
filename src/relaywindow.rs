// SPDX-License-Identifier: GPL-3.0-or-later
//! The window for servers of the user: a list, and a form below it. It is a process of its own,
//! since the one with a call may neither start other programs nor write into the settings. How it
//! looks is in `view::servers`; here is what it does.

use std::io::Write;
use std::process::{ChildStdin, Command, Stdio};

use amsel_core::ways::{self, Check};
use calloop::channel::Sender;
use gettextrs::gettext;
use smithay_client_toolkit::seat::keyboard::Keysym;
use wayland_client::Connection;

use crate::relaycmd::{self, Desktop, Keyring, Kind, Server, Servers, Trouble};
use crate::view::Id;
use crate::view::servers::{Page, Row, nearest};
use crate::window::{self, App};
use crate::{complain, fill};

/// In the order in which they help, the first one chosen at the start.
pub const KINDS: [Kind; 4] = [Kind::Turn, Kind::Cloudflare, Kind::Relay, Kind::Stun];

/// Opens this window for a process which has given up the right to do so: a shell, started before,
/// which waits for one line. All that a taken over call can do with it is open this window.
#[derive(Default)]
pub struct Door(Option<ChildStdin>);

impl Door {
    /// For the window of this command, `relay` or `contact`; that of the contacts is told the guest
    /// page of `--page`, if there was one.
    pub fn new(command: &str, page: &str) -> Door {
        let Ok(program) = std::env::current_exe() else { return Door::default() };
        let mut shell = Command::new("/bin/sh");
        let script = "read -r open && exec \"$0\" \"$1\" window ${2:+\"--page=$2\"}";
        shell.args(["-c", script]).arg(program).arg(command).arg(page);
        let shell = shell.stdin(Stdio::piped()).stdout(Stdio::null()).spawn();
        Door(shell.ok().and_then(|mut shell| shell.stdin.take()))
    }

    /// Works once; the shell ends by itself when this process does.
    pub fn open(&mut self) {
        if let Some(mut shell) = self.0.take() {
            let _ = shell.write_all(b"open\n");
        }
    }
}

pub fn title(kind: Kind) -> String {
    match kind {
        Kind::Turn => gettext("TURN server"),
        Kind::Cloudflare => gettext("Cloudflare account"),
        Kind::Relay => gettext("Amsel relay"),
        Kind::Stun => gettext("STUN server"),
    }
}

pub fn purpose(kind: Kind) -> String {
    match kind {
        Kind::Turn => gettext(
            "Helps in almost every network. It passes the encrypted call on and sees both IP addresses.",
        ),
        Kind::Cloudflare => gettext(
            "Helps in almost every network, without a server of your own. Cloudflare passes the encrypted call on, sees both IP addresses and may charge you for it.",
        ),
        Kind::Relay => gettext(
            "Helps behind most routers at home. It sees both IP addresses, but the call does not pass it.",
        ),
        Kind::Stun => gettext(
            "Helps only if you have forwarded a port at your router yourself. It sees your IP address.",
        ),
    }
}

/// What comes back from the work beside the window.
pub enum Answer {
    Checked(Server, Check),
    Added(Server, Result<(), Trouble>),
    /// Its place, and its key if it had one.
    Removed(usize, Server, Result<Option<String>, Trouble>),
    Back(Server, Result<(), Trouble>),
    Pasted(Id, String),
}

/// What the page knows beside what it shows.
pub struct Desk {
    tell: Sender<Answer>,
    list: Vec<Server>,
    found: Vec<(Server, Check)>,
    /// What was removed last: its place, itself and its key.
    removed: Option<(usize, Server, Option<String>)>,
}

impl Desk {
    pub fn new(tell: Sender<Answer>) -> Desk {
        Desk { tell, list: Vec::new(), found: Vec::new(), removed: None }
    }

    /// The network and the keyring may take their time, so they are asked beside the window.
    fn work(&self, work: impl FnOnce() -> Answer + Send + 'static) {
        let tell = self.tell.clone();
        std::thread::spawn(move || drop(tell.send(work())));
    }

    /// Asks every server, all at once.
    fn ask_all(&self) {
        for server in self.list.clone() {
            self.work(move || {
                let key = key_of(&server);
                let check = relaycmd::check(&server, key.as_deref());
                Answer::Checked(server, check)
            });
        }
    }

    fn learn(&mut self, server: Server, check: Check) {
        self.found.retain(|(known, _)| *known != server);
        self.found.push((server, check));
    }

    fn known(&self, server: &Server) -> Option<Check> {
        self.found.iter().find(|(known, _)| known == server).map(|(_, check)| *check)
    }

    fn row(&self, server: &Server) -> Row {
        let check = self.known(server);
        let detail = match check {
            None | Some(Check::Works | Check::Bare) => String::new(),
            Some(why) => relaycmd::problem(server, why),
        };
        let works = check.map(Check::works);
        Row { name: server.name.clone(), kind: title(server.kind), works, detail }
    }

    /// What the switch means now.
    fn only(&self, on: bool) -> String {
        let public = ways::PUBLIC[0].rsplit_once(':').map_or(ways::PUBLIC[0], |(name, _)| name);
        let hope = self.list.iter().any(|s| self.known(s).is_none_or(Check::works));
        match (on, hope) {
            (false, _) => fill(gettext("Now Amsel also asks {} if your router does not help."), &[public]),
            (true, true) => gettext("Now Amsel asks no public server."),
            (true, false) => gettext("Now Amsel asks no public server, and you have none which works."),
        }
    }
}

fn key_of(server: &Server) -> Option<String> {
    server.kind.secret().then(|| Desktop.get(server)).flatten()
}

impl App {
    pub fn open_servers(&mut self, desk: Desk) {
        self.model.servers = Some(Page::default());
        self.desk = Some(desk);
        self.model.focus = Some(Id::Name);
        self.model.focus_visible = true;
        self.load_servers();
        self.with(|desk, _| desk.ask_all());
    }

    fn with(&mut self, act: impl FnOnce(&mut Desk, &mut Page)) {
        if let (Some(desk), Some(page)) = (&mut self.desk, &mut self.model.servers) {
            act(desk, page);
            page.rows = desk.list.iter().map(|server| desk.row(server)).collect();
            page.only_help = desk.only(page.only);
            self.changed();
        }
    }

    fn load_servers(&mut self) {
        let servers = Servers::load();
        self.with(|desk, page| (desk.list, page.only) = (servers.list, servers.only));
    }

    /// What came of the last action stands at the form.
    fn say(&mut self, what: String, good: Option<bool>) {
        self.with(|desk, page| {
            page.said = (what, good);
            page.gone = None;
            desk.removed = None;
        });
    }

    fn complain(&mut self, (what, help): Trouble) {
        self.say(format!("✗\u{2002}{what}\n{help}").trim_end().to_string(), Some(false));
    }

    pub fn answered(&mut self, answer: Answer) {
        match answer {
            Answer::Checked(server, check) => self.with(|desk, _| desk.learn(server, check)),
            Answer::Added(server, done) => {
                self.with(|_, page| page.busy = false);
                if let Err(trouble) = done {
                    return self.complain(trouble);
                }
                let what = fill(gettext("{} works and helps from the next call on."), &[&server.name]);
                self.with(|desk, page| {
                    (page.name, page.key) = Default::default();
                    desk.learn(server, Check::Works);
                });
                self.load_servers();
                self.say(format!("✓\u{2002}{what}"), Some(true));
            }
            Answer::Removed(place, server, done) => {
                self.with(|_, page| page.busy = false);
                self.load_servers();
                match done {
                    Ok(key) => {
                        self.with(|desk, page| {
                            page.said = Default::default();
                            page.gone = Some(fill(gettext("Removed {}."), &[&server.name]));
                            desk.removed = Some((place, server, key));
                        });
                        self.model.focus = Some(Id::Undo);
                    }
                    Err(trouble) => self.complain(trouble),
                }
            }
            Answer::Back(server, done) => {
                self.with(|_, page| page.busy = false);
                self.load_servers();
                let place = self.desk.as_ref().and_then(|desk| desk.list.iter().position(|s| *s == server));
                self.model.focus = Some(place.map_or(Id::Name, Id::Take));
                if let Err(trouble) = done {
                    self.complain(trouble);
                }
            }
            Answer::Pasted(id, what) => self.with(|_, page| {
                if let Some(field) = page.field(Some(id)) {
                    field.put(what.trim());
                }
            }),
        }
    }

    /// Something on the page was pressed.
    pub fn serve(&mut self, id: Id) {
        let busy = self.model.servers.as_ref().is_none_or(|page| page.busy);
        match id {
            Id::Take(place) if !busy => self.take_away(place),
            Id::Undo if !busy => self.with(|desk, page| {
                let Some((place, server, key)) = desk.removed.take() else { return };
                (page.gone, page.busy) = (None, true);
                desk.work(move || {
                    let done = relaycmd::put(&server, Some(place), key.as_deref(), &Desktop);
                    Answer::Back(server, done)
                });
            }),
            Id::Again => self.with(|desk, _| {
                desk.found.clear();
                desk.ask_all();
            }),
            Id::Peek => self.with(|_, page| page.peek = !page.peek),
            Id::Add if !busy => self.try_it(),
            Id::Only => {
                let servers = Servers::load();
                let servers = Servers { only: !servers.only, ..servers };
                match relaycmd::save(&servers) {
                    Ok(()) => self.say(String::new(), None),
                    Err(trouble) => self.complain(trouble),
                }
                self.load_servers();
            }
            _ => {}
        }
    }

    pub fn choose_kind(&mut self, at: usize) {
        self.with(|_, page| (page.kind, page.said) = (at.min(KINDS.len() - 1), Default::default()));
    }

    /// Checks what was typed, and keeps it if it works.
    fn try_it(&mut self) {
        let Some(page) = &self.model.servers else { return };
        let kind = KINDS[page.kind];
        let server = match relaycmd::named(kind, page.name.text.trim()) {
            Ok(server) => server,
            Err(what) => {
                self.model.focus = Some(Id::Name);
                return self.complain((what, String::new()));
            }
        };
        let key = kind.secret().then(|| relaycmd::clean(&page.key.text)).flatten();
        if kind.secret() && key.is_none() {
            self.model.focus = Some(Id::Key);
            return self.complain((gettext("Without a key this server gives no access."), String::new()));
        }
        self.say(fill(gettext("Checking {} …"), &[&server.name]), None);
        self.with(|desk, page| {
            page.busy = true;
            desk.work(move || {
                let done = relaycmd::add(&server, key.as_deref(), &Desktop);
                Answer::Added(server, done)
            });
        });
    }

    fn take_away(&mut self, place: usize) {
        self.with(|desk, page| {
            let Some(server) = desk.list.get(place).cloned() else { return };
            page.busy = true;
            desk.work(move || {
                let key = key_of(&server);
                let done = relaycmd::remove(&server, &Desktop).map(|()| key);
                Answer::Removed(place, server, done)
            });
        });
    }

    /// Puts the cursor where a field was pressed.
    pub fn put_cursor(&mut self, id: Id, x: f64) {
        let Some(control) = self.scene.control(id) else { return };
        let masked = self.model.masked(id);
        let Some(field) = self.model.field(id) else { return };
        let to = nearest(&self.pen, field, masked, id, control.at, x);
        if let Some(field) = self.model.field(id) {
            field.go(to, false);
        }
    }

    /// Whether a field took the key.
    pub fn typed(&mut self, key: Keysym, (ctrl, shift, alt): (bool, bool, bool), text: Option<&str>) -> bool {
        let Some(id) = self.model.focus else { return false };
        let Some(field) = self.model.field(id) else { return false };
        match key {
            Keysym::Return | Keysym::KP_Enter if id == Id::PageAddress => self.act(Id::PageSave),
            Keysym::Return | Keysym::KP_Enter if matches!(id, Id::ContactName | Id::MyName) => {
                self.act(Id::ShowCode)
            }
            Keysym::Return | Keysym::KP_Enter => self.serve(Id::Add),
            Keysym::Left if !shift && !field.selection().is_empty() => {
                field.go(field.selection().start, false)
            }
            Keysym::Right if !shift && !field.selection().is_empty() => {
                field.go(field.selection().end, false)
            }
            Keysym::Left => field.go(field.beside(true), shift),
            Keysym::Right => field.go(field.beside(false), shift),
            Keysym::Home => field.go(0, shift),
            Keysym::End => field.go(field.text.len(), shift),
            Keysym::BackSpace => field.erase(true),
            Keysym::Delete => field.erase(false),
            Keysym::a if ctrl => field.select_all(),
            Keysym::v if ctrl && id == Id::PageAddress => self.paste_page(),
            Keysym::v if ctrl && self.contacts.is_some() => self.paste_contact(id),
            Keysym::v if ctrl => {
                if let Some(tell) = self.desk.as_ref().map(|desk| desk.tell.clone()) {
                    self.wayland.paste(move |what| drop(tell.send(Answer::Pasted(id, what))));
                }
            }
            // A key which nobody can read is not copied either.
            Keysym::c | Keysym::x if ctrl && id != Id::Key => {
                let what = field.text[field.selection()].to_string();
                if key == Keysym::x {
                    field.put("");
                }
                if !what.is_empty() {
                    self.wayland.copy(what);
                }
            }
            Keysym::Tab | Keysym::ISO_Left_Tab | Keysym::Escape => return false,
            _ if ctrl || alt => return false,
            _ => match text.filter(|text| !text.is_empty() && !text.contains(char::is_control)) {
                Some(text) => field.put(text),
                None => return false,
            },
        }
        self.changed();
        true
    }
}

/// Shows the window until it is closed.
pub fn run() -> u8 {
    let help = gettext("“amsel relay” does the same in the terminal.");
    let Ok(connection) = Connection::connect_to_env() else {
        complain(&gettext("No Wayland desktop was found."), &help);
        return 1;
    };
    match window::servers(connection) {
        Ok(()) => 0,
        Err(error) => {
            complain(&fill(gettext("The window cannot be shown: {}"), &[&format!("{error:#}")]), &help);
            1
        }
    }
}
