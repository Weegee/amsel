// SPDX-License-Identifier: GPL-3.0-or-later
//! The window for contacts: add, call and remove them without a terminal. It is a process of its
//! own, like that for servers, since the one with a call may neither start other programs nor
//! reach the keyring again. What is done with a contact is in `contactcmd`, how it looks in
//! `view::contacts`.

use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use calloop::channel::Sender;
use gettextrs::gettext;
use wayland_client::Connection;

use crate::contactcmd::{self, Gone};
use crate::view::Id;
use crate::view::contacts::{Page, Step};
use crate::view::servers::Field;
use crate::window::{self, App};
use crate::{complain, fill};

/// What comes back from the work beside the window.
pub enum Answer {
    /// The keyring is open; the network is asked next.
    Opened,
    /// The link of the new contact, which is a secret.
    Link(String),
    /// Something to know while the phone is awaited.
    Told(String),
    /// Who was added, or why not; false if it was stopped.
    Added(String, Result<bool, (String, String)>),
    Removed(Result<Gone, String>),
    /// Whether the keys of the contact who is to be called can be read.
    Ready(String, bool),
    Back(Gone, bool),
    Pasted(Id, String),
    /// The word on the button goes back.
    Settled,
}

pub struct Desk {
    tell: Sender<Answer>,
    /// The guest page of `--page`, or empty.
    address: String,
    /// Stops the wait for a phone.
    adding: Option<(Arc<AtomicUsize>, JoinHandle<()>)>,
    /// Who was removed last.
    removed: Option<Gone>,
}

impl Desk {
    pub fn new(tell: Sender<Answer>, address: String) -> Desk {
        Desk { tell, address, adding: None, removed: None }
    }

    /// The keyring may take its time, so it is asked beside the window.
    fn work(&self, work: impl FnOnce() -> Answer + Send + 'static) {
        let tell = self.tell.clone();
        std::thread::spawn(move || drop(tell.send(work())));
    }

    fn stop(&mut self) {
        if let Some((signal, _)) = &self.adding {
            signal.store(1, Ordering::Relaxed);
        }
    }
}

/// The wait of a window which was closed; the program ends it before it ends itself.
static LEFT: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

/// A closed window adds nobody: the wait is stopped, and takes its entry of the keyring with it.
/// It may still ask the keyring or the network, so it is awaited once the window is gone.
impl Drop for Desk {
    fn drop(&mut self) {
        self.stop();
        if let (Some((_, thread)), Ok(mut left)) = (self.adding.take(), LEFT.lock()) {
            *left = Some(thread);
        }
    }
}

fn myself(args: &[&str]) -> bool {
    let Ok(program) = std::env::current_exe() else { return false };
    Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).spawn().is_ok()
}

impl App {
    pub fn open_contacts(&mut self, desk: Desk) {
        self.contacts = Some(desk);
        let me = std::env::var("USER").unwrap_or_else(|_| "Amsel".into());
        let mut page = Page::default();
        page.me.put(&me);
        page.names = contactcmd::names();
        self.model.contacts = Some(page);
        self.model.focus = Some(Id::NewContact);
        self.model.focus_visible = true;
        self.changed();
    }

    fn page(&mut self, act: impl FnOnce(&mut Page)) {
        if let Some(page) = &mut self.model.contacts {
            act(page);
            self.changed();
        }
    }

    /// Something in the window for contacts was pressed.
    pub fn contact_pressed(&mut self, id: Id) {
        let Some(page) = &self.model.contacts else { return };
        let busy = page.busy;
        match id {
            Id::Invite => {
                let page = self.contacts.as_ref().map_or("", |desk| &desk.address);
                let named = format!("--page={page}");
                let with: &[&str] = if page.is_empty() { &["call"] } else { &["call", &named] };
                if myself(with) {
                    self.close();
                }
            }
            Id::NewContact if !busy => {
                self.page(|page| {
                    (page.step, page.name, page.gone) = (Step::Name, Field::default(), None);
                    page.said = Default::default();
                });
                self.model.focus = Some(Id::ContactName);
                self.model.scroll = [0.0; 2];
            }
            Id::StopAdding => {
                if let Some(desk) = &mut self.contacts {
                    desk.stop();
                }
                self.page(|page| (page.step, page.said) = (Step::List, Default::default()));
                self.model.focus = Some(Id::NewContact);
            }
            Id::ShowCode => self.invite(),
            Id::CopyInvite => {
                let Some(Step::Waiting(Some(url))) = self.model.contacts.as_ref().map(|p| &p.step) else {
                    return;
                };
                self.wayland.copy(url.clone());
                self.page(|page| page.copied = true);
                if let Some(desk) = &self.contacts {
                    desk.work(|| {
                        std::thread::sleep(window::COPIED);
                        Answer::Settled
                    });
                }
            }
            Id::Ring(place) if !busy => {
                let Some(name) = page.names.get(place).cloned() else { return };
                let what = fill(gettext("Calling {} …"), &[&name]);
                self.page(|page| (page.busy, page.said, page.gone) = (true, (what, None), None));
                if let Some(desk) = &self.contacts {
                    desk.work(move || {
                        let ready = contactcmd::ready(&name);
                        Answer::Ready(name, ready)
                    });
                }
            }
            Id::Forget(place) if !busy => {
                let Some(name) = page.names.get(place).cloned() else { return };
                self.page(|page| (page.busy, page.said, page.gone) = (true, Default::default(), None));
                if let Some(desk) = &self.contacts {
                    desk.work(move || {
                        let what = || fill(gettext("{} could not be removed."), &[&name]);
                        Answer::Removed(contactcmd::forget(&name).map_err(|()| what()))
                    });
                }
            }
            Id::Undo if !busy => {
                let Some(gone) = self.contacts.as_mut().and_then(|desk| desk.removed.take()) else { return };
                self.page(|page| (page.busy, page.gone) = (true, None));
                if let Some(desk) = &self.contacts {
                    desk.work(move || {
                        let done = contactcmd::restore(&gone).is_ok();
                        Answer::Back(gone, done)
                    });
                }
            }
            _ => {}
        }
    }

    /// Shows the code and waits for the phone, beside the window.
    fn invite(&mut self) {
        let Some(page) = &self.model.contacts else { return };
        let (name, me) = (page.name.text.trim().to_string(), page.me.text.trim().to_string());
        let wrong = if !amsel_core::contact::name_fits(&name) {
            Some((Id::ContactName, gettext("A contact needs a name of at most 60 letters.")))
        } else if !amsel_core::contact::name_fits(&me) {
            Some((Id::MyName, gettext("A contact needs a name of at most 60 letters.")))
        } else if page.names.contains(&name) {
            let what = fill(gettext("There already is a contact {}."), &[&name]);
            Some((Id::ContactName, what))
        } else {
            None
        };
        if let Some((id, what)) = wrong {
            self.model.focus = Some(id);
            return self.page(|page| page.said = (what, Some(false)));
        }
        let named = self.contacts.as_ref().map_or("", |desk| &desk.address);
        let address = match crate::page::choose(named, |name| std::env::var_os(name)) {
            Ok(address) => address,
            Err(error) => {
                let (what, help) = crate::page_refused(&error);
                return self.page(|page| page.said = (format!("{what}\n{help}"), Some(false)));
            }
        };
        // One wait at a time: the one before may still ask the keyring.
        let before = self.contacts.as_ref().and_then(|desk| desk.adding.as_ref());
        if before.is_some_and(|(_, thread)| !thread.is_finished()) {
            let what = gettext(
                "The attempt before has not ended yet. If the desktop asks for the password of the keyring, answer it, then choose “Show code” again.",
            );
            return self.page(|page| page.said = (what, Some(false)));
        }
        let Some(desk) = &mut self.contacts else { return };
        let signal = Arc::new(AtomicUsize::new(0));
        let (tell, stop) = (desk.tell.clone(), signal.clone());
        let thread = std::thread::spawn(move || {
            let told = |text: &str| drop(tell.send(Answer::Told(text.into())));
            let shown = |url: &str| drop(tell.send(Answer::Link(url.into())));
            let opened = || drop(tell.send(Answer::Opened));
            let done = contactcmd::invite(&name, &address, &me, &[], &stop, opened, told, shown);
            let done = done.map_err(|error| contactcmd::explain(&error));
            let _ = tell.send(Answer::Added(name, done));
        });
        desk.adding = Some((signal, thread));
        self.page(|page| {
            (page.step, page.said, page.copied) = (Step::Waiting(None), Default::default(), false);
            page.notes.clear();
            page.opened = false;
        });
        self.model.focus = Some(Id::StopAdding);
        self.model.scroll = [0.0; 2];
    }

    pub fn contact_answered(&mut self, answer: Answer) {
        match answer {
            Answer::Link(url) => self.page(|page| {
                if matches!(page.step, Step::Waiting(_)) {
                    page.step = Step::Waiting(Some(url));
                }
            }),
            Answer::Opened => self.page(|page| page.opened = true),
            Answer::Told(text) => self.page(|page| page.notes.push(text)),
            Answer::Added(name, done) => {
                if let Some(desk) = &mut self.contacts {
                    desk.adding = None;
                }
                let waits = matches!(self.model.contacts.as_ref().map(|p| &p.step), Some(Step::Waiting(_)));
                match done {
                    Ok(true) => {
                        let what = format!("✓\u{2002}{}", fill(gettext("Added {}."), &[&name]));
                        self.page(|page| {
                            page.names = contactcmd::names();
                            (page.step, page.said) = (Step::List, (what, Some(true)));
                        });
                        self.model.focus = Some(Id::NewContact);
                    }
                    Err((what, help)) if waits => {
                        let what = format!("✗\u{2002}{what}\n{help}").trim_end().to_string();
                        self.page(|page| (page.step, page.said) = (Step::Name, (what, Some(false))));
                        self.model.focus = Some(Id::ShowCode);
                    }
                    _ => {}
                }
            }
            Answer::Removed(done) => match done {
                Ok(gone) => {
                    let what = fill(gettext("Removed {}."), &[&gone.name]);
                    self.page(|page| {
                        (page.busy, page.gone) = (false, Some(what));
                        page.names = contactcmd::names();
                    });
                    if let Some(desk) = &mut self.contacts {
                        desk.removed = Some(gone);
                    }
                    self.model.focus = Some(Id::Undo);
                }
                Err(what) => {
                    let what = format!("✗\u{2002}{what}\n{}", contactcmd::no_keyring());
                    self.page(|page| {
                        (page.busy, page.said) = (false, (what, Some(false)));
                        page.names = contactcmd::names();
                    });
                }
            },
            Answer::Ready(name, ready) => {
                if ready && myself(&["call", "--", &name]) {
                    return self.close();
                }
                let what = fill(gettext("The keys of {} cannot be read or written."), &[&name]);
                let what = format!("✗\u{2002}{what}\n{}", contactcmd::no_keyring());
                self.page(|page| (page.busy, page.said) = (false, (what, Some(false))));
            }
            Answer::Back(gone, done) => {
                let said = match done {
                    true => Default::default(),
                    false => (format!("✗\u{2002}{}", contactcmd::no_keyring()), Some(false)),
                };
                // Where it failed, “Undo” stays for another try.
                let still = (!done).then(|| fill(gettext("Removed {}."), &[&gone.name]));
                self.page(|page| {
                    (page.busy, page.said, page.gone) = (false, said, still);
                    page.names = contactcmd::names();
                });
                self.model.focus = Some(Id::NewContact);
                if !done {
                    if let Some(desk) = &mut self.contacts {
                        desk.removed = Some(gone);
                    }
                    self.model.focus = Some(Id::Undo);
                }
            }
            Answer::Pasted(id, what) => self.page(|page| {
                if let Some(field) = page.field(Some(id)) {
                    field.put(what.trim());
                }
            }),
            Answer::Settled => self.page(|page| page.copied = false),
        }
    }

    /// Puts what is in the clipboard into this field.
    pub fn paste_contact(&mut self, id: Id) {
        if let Some(tell) = self.contacts.as_ref().map(|desk| desk.tell.clone()) {
            self.wayland.paste(move |what| drop(tell.send(Answer::Pasted(id, what))));
        }
    }
}

/// Shows the window until it is closed.
pub fn run(page: String) -> u8 {
    let help = gettext("“amsel contact” does the same in the terminal.");
    let Ok(connection) = Connection::connect_to_env() else {
        complain(&gettext("No Wayland desktop was found."), &help);
        return 1;
    };
    let code = match window::contacts(connection, page) {
        Ok(()) => 0,
        Err(error) => {
            complain(&fill(gettext("The window cannot be shown: {}"), &[&format!("{error:#}")]), &help);
            1
        }
    };
    if let Some(thread) = LEFT.lock().ok().and_then(|mut left| left.take()) {
        let _ = thread.join();
    }
    code
}
