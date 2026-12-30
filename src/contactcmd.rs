// SPDX-License-Identifier: GPL-3.0-or-later
//! `amsel contact`: the people whose phone rings with `amsel call NAME`, and how they are added.
//!
//! The names, the port they reach and the address of the guest page are in `contacts.conf`.
//! Everything secret is in the keyring of the desktop alone, one entry for each contact. What goes
//! over the wire is in `core/src/pair.rs` and `core/src/ring.rs`.

use std::ffi::OsString;
use std::io::{BufRead, IsTerminal};
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::time::{SystemTime, UNIX_EPOCH};

use amsel_core::Trouble;
use amsel_core::net::Host;
use amsel_core::pair::{self, Standing};
use amsel_core::push::{self, Address};
use amsel_core::ring::{Once, Ring};
use amsel_core::ways::Scout;
use anyhow::{Context, Result, ensure};
use gettextrs::gettext;
use qrcodegen::{QrCode, QrCodeEcc};
use serde_json::{Value, json};

use crate::firewall;
use crate::post::{Post, Sent};
use crate::relaycmd::{self, feed};
use crate::{complain, fill, note, out, page_refused, refused, style, without_secret};

/// A longer name fits into no list.
const NAME_MAX: usize = 60;
/// As long as the link in it is valid.
const LIFETIME: u32 = 3600;

#[derive(Debug, PartialEq)]
pub enum Action {
    List,
    Add { name: String, page: String, me: String, addresses: Vec<IpAddr> },
    Remove { name: String, sure: bool },
    Help,
}

/// What is no secret: everything but the names is the same for all contacts.
#[derive(Debug, Default, PartialEq)]
struct Book {
    names: Vec<String>,
    /// The links of the contacts name this port.
    port: u16,
}

impl Book {
    fn parse(text: &str) -> Book {
        let mut book = Book::default();
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            match key {
                "port" => book.port = value.parse().ok().filter(|port| *port >= 1024).unwrap_or(0),
                "contact" if name_fits(value) => book.names.push(value.into()),
                _ => {}
            }
        }
        book
    }

    fn text(&self) -> String {
        let names: String = self.names.iter().map(|name| format!("contact={name}\n")).collect();
        format!("port={}\n{names}", self.port)
    }

    fn load() -> Book {
        let text = file().and_then(|f| std::fs::read_to_string(f).ok());
        text.map(|t| Book::parse(&t)).unwrap_or_default()
    }

    fn save(&self) -> std::io::Result<()> {
        relaycmd::replace(&file().ok_or(std::io::ErrorKind::NotFound)?, &self.text())
    }
}

fn file() -> Option<PathBuf> {
    relaycmd::folder().map(|folder| folder.join("contacts.conf"))
}

fn name_fits(name: &str) -> bool {
    let length = name.chars().count();
    (1..=NAME_MAX).contains(&length) && name.trim() == name && !name.chars().any(char::is_control)
}

pub fn page_fits(page: &str) -> bool {
    let web = page.starts_with("http://") || page.starts_with("https://");
    web && !page.contains('#') && !page.contains(char::is_whitespace)
}

/// Everything about one contact which nobody else may know.
struct Secret {
    ring: Ring,
    card: String,
    page: String,
    standing: Standing,
}

impl Secret {
    fn text(&self) -> String {
        let (contact, chain, number) = self.ring.state();
        let (secret, certificate, private) = self.standing.secrets();
        json!({ "contact": hex(&contact), "chain": hex(&chain), "number": number, "card": self.card,
            "page": self.page, "secret": hex(secret), "certificate": hex(certificate),
            "private": hex(private) })
        .to_string()
    }

    fn read(name: &str, text: &str) -> Result<Secret> {
        let value: Value = serde_json::from_str(text)?;
        let text = |key: &str| value[key].as_str().context("entry");
        let bytes = |key: &str| unhex(text(key)?).context("entry");
        let array = |key: &str| <[u8; 32]>::try_from(bytes(key)?).ok().context("entry");
        let contact = bytes("contact")?.try_into().ok().context("entry")?;
        let number = value["number"].as_u64().and_then(|n| n.try_into().ok()).context("entry")?;
        Ok(Secret {
            ring: Ring::resume(contact, array("chain")?, number),
            card: text("card")?.into(),
            page: text("page")?.into(),
            standing: Standing::stored(name, array("secret")?, bytes("certificate")?, bytes("private")?)?,
        })
    }

    fn load(name: &str) -> Result<Secret> {
        let told = tool(&["lookup"], name).stdout(Stdio::piped()).output()?;
        ensure!(told.status.success(), "keyring");
        Secret::read(name, String::from_utf8(told.stdout)?.trim_end())
    }

    fn save(&self, name: &str) -> Result<()> {
        store(name, &self.text())
    }
}

fn store(name: &str, text: &str) -> Result<()> {
    let label = format!("--label=Amsel: {name}");
    let told = feed(tool(&["store", &label], name), text);
    ensure!(told.is_some_and(|told| told.status.success()), no_keyring());
    Ok(())
}

/// Takes what is in the keyring for this name out again; true if that worked.
fn clear(name: &str) -> bool {
    tool(&["clear"], name).status().is_ok_and(|status| status.success())
}

fn no_keyring() -> String {
    gettext(
        "The keys cannot be kept in the keyring. Check that secret-tool (libsecret) is installed and the keyring is open.",
    )
}

fn tool(action: &[&str], name: &str) -> Command {
    let mut tool = Command::new("secret-tool");
    tool.args(action).args(["application", "amsel", "kind", "contact", "name", name]);
    tool.stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::null());
    tool
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

/// Everything a call needs to know about the contacts, taken before the program locks itself.
#[derive(Default)]
pub struct Known {
    pub standing: Vec<Standing>,
    /// Where they call; 0 if there is nobody or another call has it.
    pub port: u16,
    pub said: Vec<String>,
}

/// Who may call while this program waits for a guest.
pub fn known() -> Known {
    let book = Book::load();
    let mut known = Known::default();
    if book.names.is_empty() {
        return known;
    }
    if UdpSocket::bind((Ipv4Addr::UNSPECIFIED, book.port)).is_err() {
        known
            .said
            .push(gettext("Another program has the port of your contacts, so they cannot call you now."));
        return known;
    }
    known.port = book.port;
    for name in &book.names {
        match Secret::load(name) {
            Ok(secret) => known.standing.push(secret.standing),
            Err(_) => known.said.push(fill(
                gettext("The keyring does not give out the keys of {}, who cannot call you now."),
                &[name],
            )),
        }
    }
    known
}

/// Makes the phone of one contact ring, once the link of the call is known.
pub struct Bell {
    name: String,
    page: String,
    once: Once,
    address: Address,
    post: Post,
}

/// It holds keys, so it never says what is in it.
impl std::fmt::Debug for Bell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Bell")
    }
}

impl Bell {
    /// Takes the keys and starts the process which sends. Both are forbidden later.
    pub fn new(name: &str) -> Result<Bell, (String, String)> {
        if !Book::load().names.iter().any(|n| n == name) {
            return Err((
                fill(gettext("There is no contact {}."), &[&without_secret(name)]),
                gettext("“amsel contact” lists them."),
            ));
        }
        let taken = Secret::load(name).and_then(|mut secret| {
            let (once, address) = (secret.ring.once()?, Address::read(&secret.card)?);
            // Stored before the message leaves: no key is used twice, even if this call fails.
            secret.save(name)?;
            Ok(Bell { name: name.into(), page: secret.page, once, address, post: Post::start()? })
        });
        taken.map_err(|_| (fill(gettext("The keys of {} cannot be read or written."), &[name]), no_keyring()))
    }

    pub fn page(&self) -> &str {
        &self.page
    }

    /// Sends the link and gives what became of it. This waits for the push service.
    pub fn ring(mut self, url: &str) -> (Sent, String) {
        let sent = self.send(url).unwrap_or(Sent::Refused);
        let text = match sent {
            Sent::Taken => gettext("A notification is on its way to {}."),
            Sent::Gone => gettext(
                "The phone of {} takes no notifications any more. Remove this contact and add it again.",
            ),
            Sent::Refused => gettext("The notification to {} was refused. Send the link instead."),
            Sent::Silent => gettext(
                "The notification to {} could not be sent. Check your connection, or send the link instead.",
            ),
        };
        (sent, fill(text, &[&self.name]))
    }

    fn send(&mut self, url: &str) -> Result<Sent> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let (page, fragment) = url.split_once('#').context("link")?;
        let once = std::mem::replace(&mut self.once, Ring::new(&[0; 32]).once()?);
        let ring = once.seal(fragment, now.try_into()?)?;
        let message = push::call(page, &ring, "Amsel", &gettext("Incoming call. Tap to open it."));
        Ok(self.post.send(&self.address.request(&message, origin(page), now, LIFETIME)?))
    }
}

/// The part of an address which names the site.
fn origin(page: &str) -> &str {
    let host = page.find("://").map_or(0, |at| at + 3);
    page[host..].find('/').map_or(page, |end| &page[..host + end])
}

pub fn arguments(args: impl IntoIterator<Item = OsString>) -> Result<Action, String> {
    use lexopt::prelude::*;
    let mut parser = lexopt::Parser::from_args(args);
    let value = |parser: &mut lexopt::Parser| parser.value().and_then(|v| v.string()).map_err(refused);
    let (mut words, mut page, mut me, mut sure) = (Vec::new(), None, None, false);
    let mut addresses = Vec::new();
    while let Some(arg) = parser.next().map_err(refused)? {
        match arg {
            Short('h') | Long("help") => return Ok(Action::Help),
            Short('p') | Long("page") => {
                let text = value(&mut parser)?;
                if !page_fits(&text) {
                    let what = gettext("--page needs an http:// or https:// address without “#”, not “{}”.");
                    return Err(fill(what, &[&without_secret(&text)]));
                }
                page = Some(text);
            }
            Short('a') | Long("address") => {
                let text = value(&mut parser)?;
                let address = text.parse::<IpAddr>().ok().filter(|a| !a.is_unspecified());
                addresses.push(address.ok_or_else(|| {
                    fill(gettext("--address needs an IP address, not “{}”."), &[&without_secret(&text)])
                })?);
            }
            Long("as") => me = Some(value(&mut parser)?),
            Short('y') | Long("yes") => sure = true,
            Value(word) if words.len() < 2 => words.push(word.string().map_err(refused)?),
            other => return Err(refused(other.unexpected())),
        }
    }
    let mut words = words.into_iter();
    let command = words.next();
    let named = |name: Option<String>| {
        let name = name.map(|n| n.trim().to_string()).unwrap_or_default();
        if name_fits(&name) {
            Ok(name)
        } else {
            Err(gettext("A contact needs a name of at most 60 letters."))
        }
    };
    match command.as_deref() {
        None | Some("list") => Ok(Action::List),
        Some("add") => {
            let name = named(words.next())?;
            let me = me.or_else(|| std::env::var("USER").ok()).unwrap_or_else(|| "Amsel".into());
            Ok(Action::Add { name, page: page.unwrap_or_default(), me: named(Some(me))?, addresses })
        }
        Some("remove") => Ok(Action::Remove { name: named(words.next())?, sure }),
        Some(other) => Err(fill(gettext("There is no command “{}”."), &[&without_secret(other)])),
    }
}

fn help() {
    let s = style(std::io::stdout().is_terminal());
    let usage = gettext("Usage:");
    out(&format!("{usage} {}amsel contact [add|remove] [NAME] [{}]{}\n", s.code, gettext("OPTIONS"), s.off));
    out(&gettext("Contacts have the guest page on their home screen. “amsel call NAME” makes their"));
    out(&gettext("phone show a notification, and they reach you while Amsel waits for a guest."));
    out(&gettext("The keys are kept in the keyring."));
    out(&format!("\n{}{}{}", s.bold, gettext("Examples"), s.off));
    let example = |what: String, command: &str| out(&format!("  {what}\n    {}{command}{}", s.code, s.off));
    example(gettext("Show a code which the phone of Anna scans:"), "amsel contact add Anna");
    example(gettext("Call Anna:"), "amsel call Anna");
    example(gettext("Forget Anna:"), "amsel contact remove Anna");
    out(&format!("\n{}{}{}", s.bold, gettext("Options"), s.off));
    let option = |name: &str, what: String| out(&format!("  {}{name:<20}{} {what}", s.code, s.off));
    option("-p, --page=URL", gettext("Address of your own guest page"));
    option("    --as=NAME", gettext("Your name on the phone (default: your login name)"));
    option("-a, --address=ADDR", gettext("Put this IP address into the link; repeatable"));
    option("-y, --yes", gettext("Remove without asking"));
    option("-h, --help", gettext("Show this help"));
}

fn list(book: &Book) {
    let s = style(std::io::stdout().is_terminal());
    let row = |command: &str, what: String| out(&format!("  {}{command:<28}{} {what}", s.code, s.off));
    if book.names.is_empty() {
        out(&format!("{}○ {}{}", s.bold, gettext("No contacts yet"), s.off));
        out("");
    } else {
        out(&format!("{}● {}{}", s.bold, gettext("Your contacts"), s.off));
        book.names.iter().for_each(|name| out(&format!("  {name}")));
        out("");
        row("amsel call NAME", gettext("Call one"));
        row("amsel contact remove NAME", gettext("Forget one"));
    }
    row("amsel contact add NAME", gettext("Add one: their phone scans a code"));
}

/// The code for the camera of the phone, two rows of it in each line. Its colours are part of it:
/// a camera does not read a light code on a dark ground.
fn code(url: &str) -> Option<String> {
    const EDGE: i32 = 4;
    let code = QrCode::encode_text(url, QrCodeEcc::Low).ok()?;
    let mut text = String::new();
    for y in (-EDGE..code.size() + EDGE).step_by(2) {
        text.push_str("\x1b[30;107m");
        for x in -EDGE..code.size() + EDGE {
            text.push(match (code.get_module(x, y), code.get_module(x, y + 1)) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        text.push_str("\x1b[0m\n");
    }
    Some(text)
}

fn add(name: &str, page: &str, me: &str, addresses: &[IpAddr]) -> Result<bool> {
    let signal = Arc::new(AtomicUsize::new(0));
    for sig in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
        let _ = signal_hook::flag::register_usize(sig, signal.clone(), sig as usize);
    }
    // Opens the keyring now, while no phone waits for it.
    store(name, "-")?;
    let met = show(name, page, me, addresses, &signal);
    if matches!(met, Ok(true)) {
        out(&fill(gettext("Added {}. Call with: amsel call {}"), &[name, &quoted(name)]));
    } else {
        clear(name);
    }
    met
}

/// Shows the code and waits for the phone.
fn show(name: &str, page: &str, me: &str, addresses: &[IpAddr], signal: &AtomicUsize) -> Result<bool> {
    let mut book = Book::load();
    // The first contact settles the port for all: the usual one, for which one rule of a firewall is enough.
    let mut host = if book.port == 0 { Host::usual(addresses)? } else { Host::new(addresses, book.port)? };
    if let Some(found) = firewall::in_the_way(host.port()).filter(|found| !found.assumed) {
        note(&firewall::warning(found));
    }
    if addresses.is_empty() {
        let (mut plan, said) = relaycmd::plan(&relaycmd::Servers::load(), &relaycmd::Desktop);
        said.iter().for_each(|text| note(text));
        plan.router = true;
        host.open_ways(Scout::start(plan))?;
    }
    let url = format!("{page}#{}{}", pair::PREFIX, host.fragment());
    if let Some(code) = code(&url).filter(|_| std::io::stdout().is_terminal()) {
        out(&code);
    }
    out(&url);
    note(&fill(
        gettext("On the phone of {}, open Amsel from the home screen, tap “Add contact” and scan the code."),
        &[name],
    ));
    note(&gettext("The link does the same if you send it. It is valid for 60 minutes. Ctrl+C stops."));
    let (standing, host_port) = (Standing::new(name)?, host.port());
    let hold = |agreed: pair::Agreed| {
        // Made again from what is stored, since the invitation itself is still in use.
        let (secret, certificate, private) = standing.secrets();
        let standing = Standing::stored(name, *secret, certificate.into(), private.into())?;
        Secret { ring: Ring::new(&agreed.root), card: agreed.card, page: page.into(), standing }.save(name)
    };
    pair::meet(&mut host, me, &standing, signal, hold, || {
        book.names.push(name.into());
        book.port = host_port;
        book.save().context(gettext("The list of contacts cannot be written"))
    })
}

/// For a command to copy.
fn quoted(name: &str) -> String {
    let plain = name.chars().all(|c| c.is_alphanumeric() || "-_.".contains(c)) && !name.starts_with('-');
    if plain { name.into() } else { format!("'{}'", name.replace('\'', r"'\''")) }
}

/// What went wrong, in the words of the person.
fn explain(error: &anyhow::Error) -> (String, String) {
    match error.downcast_ref::<Trouble>() {
        Some(Trouble::PortInUse) => (
            gettext("Another call is running, which has the port of your contacts."),
            gettext("End it and add the contact again."),
        ),
        Some(Trouble::NoAddress) => (
            gettext("This computer has no network connection."),
            gettext("Connect it and add the contact again."),
        ),
        Some(Trouble::Expired) => {
            (gettext("Nobody opened the link."), gettext("Add the contact again for a new one."))
        }
        Some(Trouble::LeftEarly) => (
            gettext("The phone left before the contact was stored. Nothing was added."),
            gettext("Add the contact again for a new code."),
        ),
        _ => (fill(gettext("The contact was not added: {}"), &[&format!("{error:#}")]), String::new()),
    }
}

fn remove(name: &str, sure: bool) -> u8 {
    let mut book = Book::load();
    if !book.names.iter().any(|n| n == name) {
        complain(
            &fill(gettext("There is no contact {}."), &[&without_secret(name)]),
            &gettext("“amsel contact” lists them."),
        );
        return 1;
    }
    if !sure {
        if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
            complain(
                &gettext("Removing a contact needs your answer."),
                &gettext("Without a terminal use --yes."),
            );
            return 2;
        }
        // Translators: the letter in brackets is the answer yes; “y” always works as well.
        note(&fill(gettext("Remove {}? To call again you both have to add each other anew. [y/N]"), &[name]));
        let mut answer = String::new();
        let _ = std::io::stdin().lock().read_line(&mut answer);
        // Translators: the answers which mean yes, separated by spaces.
        if !gettext("y yes").split(' ').any(|yes| yes == answer.trim().to_lowercase()) {
            note(&gettext("Nothing was removed."));
            return 1;
        }
    }
    book.names.retain(|n| n != name);
    let gone = clear(name);
    if !gone || book.save().is_err() {
        complain(&fill(gettext("{} could not be removed."), &[name]), &no_keyring());
        return 1;
    }
    out(&fill(gettext("Removed {}."), &[name]));
    0
}

pub fn run(action: Action) -> ExitCode {
    ExitCode::from(match action {
        Action::List => {
            list(&Book::load());
            0
        }
        Action::Help => {
            help();
            0
        }
        Action::Remove { name, sure } => remove(&name, sure),
        Action::Add { name, .. } if Book::load().names.contains(&name) => {
            complain(
                &fill(gettext("There already is a contact {}."), &[&name]),
                &gettext("Choose another name, or remove it first."),
            );
            1
        }
        Action::Add { name, page, me, addresses } => {
            let page = match crate::page::choose(&page, |name| std::env::var_os(name)) {
                Ok(page) => page,
                Err(wrong) => {
                    let (what, help) = page_refused(&wrong);
                    complain(&what, &help);
                    return ExitCode::from(2);
                }
            };
            match add(&name, &page, &me, &addresses) {
                Ok(true) => 0,
                Ok(false) => 130,
                Err(error) => {
                    let (what, help) = explain(&error);
                    complain(&what, &help);
                    1
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Action, String> {
        arguments(args.iter().map(|a| a.into()))
    }

    #[test]
    fn commands_are_understood() {
        assert_eq!(parse(&[]), Ok(Action::List));
        let page = "--page=https://example.org/";
        let Ok(Action::Add { name, me, .. }) = parse(&["add", " Anna B ", page, "--as=Ben"]) else {
            panic!()
        };
        assert_eq!((&name[..], &me[..]), ("Anna B", "Ben"));
        assert_eq!(parse(&["remove", "Anna", "-y"]), Ok(Action::Remove { name: "Anna".into(), sure: true }));
        for wrong in [
            &["add", page][..],
            &["add", "a\nb", page],
            &["add", "A", "--page=x"],
            &["call"],
            &["add", "A", "B"],
        ] {
            assert!(parse(wrong).is_err(), "{wrong:?}");
        }
        let secret = parse(&["add", "A", "--page=https://example.org/#pair=secret"]).unwrap_err();
        assert!(!secret.contains("secret"), "{secret}");
    }

    #[test]
    fn the_file_holds_names_and_skips_junk() {
        let book = Book { names: vec!["Anna".into(), "Ben = B".into()], port: 40000 };
        assert_eq!(Book::parse(&book.text()), book);
        assert_eq!(Book::parse("port=80\nwhat=x\ncontact=\n\nwhat"), Book::default());
    }

    #[test]
    fn the_secrets_come_back_as_they_were_and_the_ring_goes_on() {
        let standing = Standing::new("Anna").unwrap();
        let mut secret = Secret {
            ring: Ring::new(&[7; 32]),
            card: "{}".into(),
            page: "https://example.org/".into(),
            standing,
        };
        secret.ring.once().unwrap();
        let again = Secret::read("Anna", &secret.text()).unwrap();
        assert_eq!(again.text(), secret.text());
        assert_eq!(again.ring.state().2, 1);
        assert!(Secret::read("Anna", "{}").is_err());
    }

    #[test]
    fn a_site_is_named_without_its_path() {
        assert_eq!(origin("https://example.org/amsel/"), "https://example.org");
        assert_eq!(origin("http://127.0.0.1:8000"), "http://127.0.0.1:8000");
    }

    #[test]
    fn a_name_can_be_copied_into_a_shell() {
        assert_eq!(
            (quoted("Anna"), quoted("Anna B"), quoted("O'B")),
            ("Anna".into(), "'Anna B'".into(), r"'O'\''B'".into())
        );
    }
}
