// SPDX-License-Identifier: GPL-3.0-or-later
//! The window for contacts: the list, the two steps of adding one, and the code their phone scans.

use qrcodegen::{QrCode, QrCodeEcc};

use super::servers::{Field, scrolling};
use super::*;

/// As wide as the page gets.
const WIDE: f64 = 520.0;
/// The largest side of the code with its quiet edge, and the edge itself in modules.
const CODE: f64 = 320.0;
const EDGE: i32 = 4;

#[derive(Default)]
pub enum Step {
    #[default]
    List,
    /// Who is added.
    Name,
    /// The keyring is opened while there is no link yet; then their phone scans the code.
    Waiting(Option<String>),
}

#[derive(Default)]
pub struct Page {
    pub names: Vec<String>,
    pub step: Step,
    /// What the new contact is called here, and what their phone calls this computer.
    pub name: Field,
    pub me: Field,
    /// What came of the last action, and whether that is good.
    pub said: (String, Option<bool>),
    /// What to know while the phone is awaited, such as about the firewall.
    pub notes: Vec<String>,
    /// The keyring has answered, and the code is being made.
    pub opened: bool,
    /// Who was removed and can be brought back.
    pub gone: Option<String>,
    /// Something is being removed or brought back.
    pub busy: bool,
    pub copied: bool,
}

impl Page {
    pub fn field(&mut self, id: Option<Id>) -> Option<&mut Field> {
        match id? {
            Id::ContactName => Some(&mut self.name),
            Id::MyName => Some(&mut self.me),
            _ => None,
        }
    }
}

/// The code for the camera of the phone. It is dark on white light or dark: a camera does not read
/// it the other way round.
fn code(stack: &mut Stack, url: &str) {
    let Ok(code) = QrCode::encode_text(url, QrCodeEcc::Low) else { return };
    let cells = f64::from(code.size() + 2 * EDGE);
    let cell = (stack.w.min(CODE) / cells).floor().max(2.0);
    let side = cell * cells;
    let at = Rect::new((stack.x + (stack.w - side) / 2.0).round(), stack.y.round(), side, side);
    let fill = |at, radius, fill| Item::Box { at, radius, fill, border: None };
    stack.items.push(fill(at, CORNERS[0], WHITE));
    for y in 0..code.size() {
        // Dark modules side by side are one box.
        let mut x = 0;
        while x < code.size() {
            let start = x;
            while x < code.size() && code.get_module(x, y) {
                x += 1;
            }
            if x > start {
                let place = |n: i32| f64::from(n + EDGE) * cell;
                let run = Rect::new(at.x + place(start), at.y + place(y), f64::from(x - start) * cell, cell);
                stack.items.push(fill(run, 0.0, BLACK));
            }
            x += 1;
        }
    }
    stack.y += side;
}

impl Stack<'_> {
    fn says(&mut self, words: impl Into<String>) {
        let text = self.plain(words);
        self.text(text, Align::Start);
    }

    fn quiet(&mut self, words: String) {
        let mut text = self.plain(words);
        text.colour = self.dimmed();
        self.text(text, Align::Start);
    }

    /// A contact with its two buttons; what removes lies further away from what calls.
    fn contact(&mut self, n: usize, name: &str, busy: bool) {
        // Translators: a button; this contact is called now.
        let call = gettext("Call");
        // Translators: a button; the contact is removed from the list.
        let remove = gettext("Remove");
        let (call_w, high) = self.button_size(&call);
        let remove_w = self.button_size(&remove).0;
        let buttons = call_w + XL + remove_w;
        let room = self.w - 3.0 * M - buttons;
        // With large letters the buttons go below, so that the name stays whole.
        let below = room < self.pen.letter * 14.0;
        let wide = if below { self.w - 2.0 * M } else { room };
        let name_text = self.plain(name).sized(1.0, 700).within(wide, Align::Start);
        let name_text = name_text.cut(EllipsizeMode::End);
        let tall = self.pen.measure(&name_text).1;
        let (top, y) = match below {
            true => {
                self.line(self.x + M, self.y + M + tall / 2.0, name_text);
                (self.y + 2.0 * M + tall, self.y + M + tall + S)
            }
            false => {
                self.line(self.x + M, self.y + M + high / 2.0, name_text);
                (self.y + 2.0 * M + high, self.y + M)
            }
        };
        let right = self.x + self.w - M;
        let at = Rect::new((right - call_w).round(), y.round(), call_w, high);
        let tip = fill(gettext("Call {}"), &[name]);
        let press = if busy { Stack::locked } else { Stack::button };
        press(self, Id::Ring(n), at, &call, Look::Plain, tip);
        let at = Rect::new((at.x - XL - remove_w).round(), y.round(), remove_w, high);
        let tip = fill(gettext("Remove {}"), &[name]);
        press(self, Id::Forget(n), at, &remove, Look::Destructive, tip);
        // The Tab key goes from left to right.
        let end = self.controls.len();
        self.controls.swap(end - 2, end - 1);
        self.y = if below { top + high } else { top };
    }

    fn told(&mut self, page: &Page) {
        if page.said.0.is_empty() {
            return;
        }
        let mut text = self.plain(page.said.0.clone());
        if page.said.1 == Some(false) {
            text.colour = self.pen.theme.error;
        }
        self.text(text, Align::Start);
        self.space(L);
    }

    fn listed(&mut self, page: &Page) {
        self.text(self.title(gettext("Contacts")), Align::Start);
        self.space(S);
        self.quiet(gettext(
            "A call makes their phone show a notification, so you send no link. They can call you while Amsel waits for a guest.",
        ));
        self.space(L);
        self.told(page);
        if page.names.is_empty() {
            self.says(gettext("You have no contacts yet. To add one, their phone scans a code."));
        } else {
            let (first, top) = (self.items.len(), self.y);
            for (n, name) in page.names.iter().enumerate() {
                if n > 0 {
                    self.divide();
                }
                self.contact(n, name, page.busy);
            }
            self.ground(first, top);
        }
        if let Some(gone) = &page.gone {
            self.space(S);
            self.says(gone.clone());
            self.space(S);
            let undo = (Id::Undo, gettext("Undo"), Look::Plain, String::new());
            self.buttons(vec![undo], Align::Start);
        }
        self.space(L);
        let word = gettext("Add contact");
        // What runs is finished first: its answer belongs to the list.
        if page.busy {
            let (w, h) = self.button_size(&word);
            let at = Rect::new((self.x + self.w - w).round(), self.y, w, h);
            self.locked(Id::NewContact, at, &word, Look::Suggested, String::new());
            self.y += h;
        } else {
            let add = (Id::NewContact, word, Look::Suggested, String::new());
            self.buttons(vec![add], Align::End);
        }
    }

    fn naming(&mut self, page: &Page) {
        self.text(self.title(gettext("Add contact")), Align::Start);
        self.space(S);
        self.quiet(gettext(
            "First, on their iPhone: open the guest page in Safari, tap “Share”, then “Add to Home Screen”.",
        ));
        self.space(L);
        self.says(gettext("Their name"));
        self.space(S);
        self.entry(Id::ContactName, &page.name);
        self.space(M);
        self.says(gettext("Your name on their phone"));
        self.space(S);
        self.entry(Id::MyName, &page.me);
        self.space(L);
        self.told(page);
        let buttons = vec![
            (Id::StopAdding, gettext("Cancel"), Look::Plain, String::new()),
            (Id::ShowCode, gettext("Show code"), Look::Suggested, String::new()),
        ];
        self.buttons(buttons, Align::End);
    }

    fn waiting(&mut self, page: &Page, url: Option<&str>) {
        let name = page.name.text.trim();
        self.text(self.title(fill(gettext("Add {}"), &[name])), Align::Start);
        self.space(S);
        let mut buttons = vec![(Id::StopAdding, gettext("Cancel"), Look::Plain, String::new())];
        match url {
            None if page.opened => self.says(gettext("Making the code …")),
            None => self.says(gettext("Waiting for the keyring. Unlock it if the desktop asks.")),
            Some(url) => {
                self.says(fill(
                    gettext(
                        "On the phone of {}, open Amsel from the home screen, tap “Contacts”, then “+”, and scan the code.",
                    ),
                    &[name],
                ));
                self.space(L);
                code(self, url);
                self.space(L);
                self.quiet(gettext("Or send them the link. It is valid for 60 minutes."));
                self.space(S);
                self.says(fill(gettext("Waiting for the phone of {} …"), &[name]));
                let copy = if page.copied { gettext("Copied") } else { gettext("Copy link") };
                buttons.push((Id::CopyInvite, copy, Look::Plain, String::new()));
            }
        }
        for note in &page.notes {
            self.space(M);
            self.notice(Some(Mood::Warn), note.clone(), Vec::new());
        }
        self.space(L);
        self.buttons(buttons, Align::End);
    }
}

pub(super) fn contacts(model: &Model, pen: &Pen, window: Rect, scene: &mut Scene) {
    let Some(page) = &model.contacts else { return };
    let mut bar = Stack::new(pen, model, 0.0, window.w);
    bar.items.push(Item::Box { at: window, radius: 0.0, fill: pen.theme.card, border: None });
    let room = sidebar(pen, window, &mut bar);
    let wide = (room.w - 2.0 * XL).clamp(100.0, WIDE);
    let mut stack = Stack::new(pen, model, (room.x + (room.w - wide) / 2.0).round(), wide);
    stack.y = room.y + XL;
    match &page.step {
        Step::List => stack.listed(page),
        Step::Name => stack.naming(page),
        Step::Waiting(url) => stack.waiting(page, url.as_deref()),
    }
    stack.space(XL);
    scrolling(model, pen, window, room, &mut stack, scene);
    // The sidebar stays while the rest moves below it.
    let mut items = stack.items;
    items.insert(0, bar.items.remove(0));
    items.append(&mut bar.items);
    let mut controls = bar.controls;
    controls.append(&mut stack.controls);
    scene.panels.push(panel(Part::Base, window, items, controls));
}
