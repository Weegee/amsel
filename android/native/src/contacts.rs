// SPDX-License-Identifier: GPL-3.0-or-later
//! Contacts of the app, which takes the part of the program: it shows the code a phone scans and
//! rings that phone for a call. The app keeps the keys, sealed with a key of the Android Keystore.
//! Nothing here logs or returns an error text, which could name an address.

use std::net::{Ipv4Addr, UdpSocket};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{SystemTime, UNIX_EPOCH};

use amsel_core::Trouble;
use amsel_core::contact::{self, Saved, name_fits};
use amsel_core::link::page_ok;
use amsel_core::net::Host;
use amsel_core::pair::{self, Standing};
use amsel_core::push::Address;
use amsel_core::ring::Ring;
use anyhow::{Context, Result, ensure};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use qrcodegen::{QrCode, QrCodeEcc};

/// The links of the contacts which a waiting call answers to; a broken entry is left out.
pub fn standing(contacts: &str) -> Vec<Standing> {
    let read = |line: &str| {
        let (name, text) = line.split_once('\t')?;
        Saved::read(name, text).ok().map(|saved| saved.standing)
    };
    contacts.lines().filter_map(read).collect()
}

/// Who can call a waiting call, the port it takes, and whether another program has that of the
/// contacts: then none of them can call, and the call takes any free port instead of failing.
pub fn waiting(contacts: &str, port: u16) -> (Vec<Standing>, u16, bool) {
    if port != 0 && UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).is_err() {
        return (Vec::new(), 0, !contacts.is_empty());
    }
    (standing(contacts), port, false)
}

/// What the app does while a phone becomes a contact.
pub trait Pairing: Sync {
    /// The link to show as a code and to send.
    fn link(&self, url: &str);
    /// Puts the keys away, with the port which the link of this contact names.
    fn hold(&self, saved: &str, port: u16) -> bool;
    /// The phone has stored the contact, so it counts now.
    fn keep(&self) -> bool;
}

/// How adding a contact ended, as the app reads it.
pub const ADDED: i32 = 0;
const STOPPED: i32 = 1;
const EXPIRED: i32 = 2;
const LEFT: i32 = 3;
const NETWORK: i32 = 4;
const PORT: i32 = 5;
const OTHER: i32 = 6;

/// Waits for a phone which opens the link, until `stop` is set. `me` is the name it shows there,
/// `port` the one of the other contacts, 0 before the first.
pub fn add(page: &str, me: &str, name: &str, port: u16, stop: &AtomicUsize, app: &impl Pairing) -> i32 {
    match meet(page, me, name, port, stop, app) {
        Ok(true) => ADDED,
        Ok(false) => STOPPED,
        Err(error) => match error.downcast_ref::<Trouble>() {
            Some(Trouble::Expired) => EXPIRED,
            Some(Trouble::LeftEarly) => LEFT,
            Some(Trouble::NoAddress) => NETWORK,
            Some(Trouble::PortInUse | Trouble::Port) => PORT,
            _ => OTHER,
        },
    }
}

fn meet(page: &str, me: &str, name: &str, port: u16, stop: &AtomicUsize, app: &impl Pairing) -> Result<bool> {
    ensure!(page_ok(page) && name_fits(name) && name_fits(me), "what was asked for");
    let mut host = if port == 0 { Host::usual(&[])? } else { Host::new(&[], port)? };
    let port = host.port();
    let standing = Standing::new(name)?;
    app.link(&format!("{page}#{}{}", pair::PREFIX, host.fragment()));
    let hold = |agreed: pair::Agreed| {
        let (secret, certificate, private) = standing.secrets();
        let standing = Standing::stored(name, *secret, certificate.into(), private.into())?;
        let saved = Saved { ring: Ring::new(&agreed.root), card: agreed.card, page: page.into(), standing };
        ensure!(app.hold(&saved.text(), port), "keys");
        Ok(())
    };
    pair::meet(&mut host, me, &standing, stop, hold, || {
        ensure!(app.keep(), "contact");
        Ok(())
    })
}

/// The notification which carries the link of a call to a contact, as lines: the new text of the
/// contact, the address of the push service, one `name`, tab, `value` per header, and the body in
/// Base64. The app stores the first line before it sends the rest.
pub fn ring(name: &str, saved: &str, url: &str, body: &str) -> Result<String> {
    let mut saved = Saved::read(name, saved)?;
    let once = saved.ring.once()?;
    let address = Address::read(&saved.card)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let request = contact::request(once, &address, url, body, now)?;
    let mut lines = vec![saved.text(), format!("https://{}{}", request.host, request.path)];
    lines.extend(request.headers.iter().map(|(name, value)| format!("{name}\t{value}")));
    lines.push(STANDARD.encode(&request.body));
    ensure!(lines.iter().all(|line| !line.contains('\n')), "a line break");
    Ok(lines.join("\n"))
}

/// The guest page of a contact, which also the link of a call to them opens.
pub fn page(name: &str, saved: &str) -> Result<String> {
    Ok(Saved::read(name, saved).context("contact")?.page)
}

/// The code of a link: its side length and a line of 0 and 1 for each row.
pub fn code(text: &str) -> Option<String> {
    let code = QrCode::encode_text(text, QrCodeEcc::Low).ok()?;
    let row = |y| (0..code.size()).map(|x| if code.get_module(x, y) { '1' } else { '0' }).collect();
    let rows: Vec<String> = (0..code.size()).map(row).collect();
    Some(rows.join("\n"))
}

/// Set by the app to stop `add`.
pub static STOP: AtomicUsize = AtomicUsize::new(0);

pub fn stop(yes: bool) {
    STOP.store(yes.into(), Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Nobody(std::sync::Mutex<String>);

    impl Pairing for Nobody {
        fn link(&self, url: &str) {
            *self.0.lock().unwrap() = url.into();
            stop(true);
        }
        fn hold(&self, _: &str, _: u16) -> bool {
            false
        }
        fn keep(&self) -> bool {
            false
        }
    }

    #[test]
    fn a_code_has_as_many_rows_as_columns() {
        let code = code("https://example.org/#pair=x").unwrap();
        assert!(code.lines().count() >= 21);
        assert!(code.lines().all(|row| row.len() == code.lines().count()));
    }

    #[test]
    fn junk_is_no_contact() {
        assert!(standing("Anna\t{}\nnothing\n").is_empty());
        assert!(ring("Anna", "{}", "https://example.org/#x", "body").is_err());
        assert!(page("Anna", "-").is_err());
    }

    #[test]
    fn a_taken_port_stops_the_contacts_but_not_the_call() {
        let standing = Standing::new("Anna").unwrap();
        let ring = Ring::new(&[7; 32]);
        let page = "https://example.org/".into();
        let saved = Saved { ring, card: "{}".into(), page, standing };
        let contacts = format!("Anna\t{}", saved.text());
        let other = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let port = other.local_addr().unwrap().port();
        let (callers, taken, blocked) = waiting(&contacts, port);
        assert!(callers.is_empty() && taken == 0 && blocked);
        assert!(!waiting("", port).2);
        drop(other);
        let (callers, taken, blocked) = waiting(&contacts, port);
        assert!(callers.len() == 1 && taken == port && !blocked);
    }

    #[test]
    fn adding_refuses_a_bad_name_before_it_shows_a_link() {
        let app = Nobody(Default::default());
        assert_eq!(add("https://example.org/", "me", "", 0, &STOP, &app), OTHER);
        assert!(app.0.lock().unwrap().is_empty());
    }
}
