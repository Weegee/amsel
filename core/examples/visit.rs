// SPDX-License-Identifier: GPL-3.0-or-later
//! A guest without picture and sound of its own, for tests/outside.py: reads a link from the
//! standard input, joins the call for some seconds and says as one line of JSON how it went. With
//! --addresses it only lists where the link leads to; tests use it with documentation addresses.

use std::io::Read;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use amsel_core::link::Link;
use amsel_core::media::Kind;
use amsel_core::net::{Happening, Host, mailbox};

fn visit(link: &Link, stay: Duration) -> anyhow::Result<String> {
    let mut guest = Host::join(link, &[])?;
    let (_post, inbox) = mailbox::<()>()?;
    let begun = Instant::now();
    let (mut connected, mut failed, mut pictures) = (None, None, 0u32);
    guest.connect()?;
    while failed.is_none() && connected.is_none_or(|at: Instant| at.elapsed() < stay) {
        for happening in guest.drive()? {
            match happening {
                Happening::Connected => connected = connected.or(Some(Instant::now())),
                Happening::Media { kind: Kind::Video, .. } => pictures += 1,
                Happening::Failed(trouble) => failed = Some(trouble.to_string()),
                _ => {}
            }
        }
        guest.wait(&inbox, Duration::from_millis(100))?;
    }
    let quality = guest.quality();
    guest.hang_up();
    Ok(serde_json::json!({
        "connected_ms": connected.map(|at| (at - begun).as_millis() as u64),
        "failed": failed, "pictures": pictures, "path": quality.path, "interface": quality.interface,
    })
    .to_string())
}

fn main() -> ExitCode {
    let what = std::env::args().nth(1).unwrap_or_default();
    let stay = what.parse().map(Duration::from_secs);
    if what != "--addresses" && stay.is_err() {
        eprintln!("Usage: visit SECONDS|--addresses <LINK");
        return ExitCode::from(2);
    }
    let mut text = String::new();
    let read = std::io::stdin().read_to_string(&mut text).ok().and_then(|_| Link::read(text.trim()).ok());
    let Some(link) = read else {
        eprintln!("visit: error: the standard input is not a link");
        return ExitCode::from(2);
    };
    if what == "--addresses" {
        link.addresses.iter().for_each(|address| println!("{}", address.ip()));
        return ExitCode::SUCCESS;
    }
    match visit(&link, stay.unwrap_or_default()) {
        Ok(said) => {
            println!("{said}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("visit: error: {e:#}");
            ExitCode::FAILURE
        }
    }
}
