// SPDX-License-Identifier: GPL-3.0-or-later
//! The page for the servers of the user: the list, a form below it and one switch.

use super::*;
use crate::relaywindow::{KINDS, purpose, title};

/// As wide as the page gets; a wide window does not pull the fields apart.
const WIDE: f64 = 580.0;
/// Higher than this the window does not grow by itself.
const TALL: f64 = 760.0;

/// What is typed into a field, with the place of the cursor and the other end of the selection.
#[derive(Clone, Default)]
pub struct Field {
    pub text: String,
    pub at: usize,
    pub from: usize,
}

impl Field {
    pub fn selection(&self) -> std::ops::Range<usize> {
        self.at.min(self.from)..self.at.max(self.from)
    }

    /// Types or pastes in place of the selection.
    pub fn put(&mut self, what: &str) {
        let what: String = what.chars().filter(|c| !c.is_control()).collect();
        let range = self.selection();
        self.at = range.start + what.len();
        self.from = self.at;
        self.text.replace_range(range, &what);
    }

    /// One character to the left or to the right of the cursor.
    pub fn beside(&self, back: bool) -> usize {
        match back {
            true => self.text[..self.at].char_indices().next_back().map_or(0, |(at, _)| at),
            false => self.text[self.at..].chars().next().map_or(self.at, |c| self.at + c.len_utf8()),
        }
    }

    pub fn erase(&mut self, back: bool) {
        if self.selection().is_empty() {
            self.from = self.beside(back);
        }
        self.put("");
    }

    pub fn go(&mut self, to: usize, selects: bool) {
        self.at = to;
        if !selects {
            self.from = to;
        }
    }

    pub fn select_all(&mut self) {
        (self.from, self.at) = (0, self.text.len());
    }
}

pub struct Row {
    pub name: String,
    pub kind: String,
    /// Whether it helps, once it has answered.
    pub works: Option<bool>,
    pub detail: String,
}

#[derive(Default)]
pub struct Page {
    pub rows: Vec<Row>,
    /// Which of `KINDS` is chosen.
    pub kind: usize,
    pub name: Field,
    pub key: Field,
    /// The key can be read.
    pub peek: bool,
    /// What came of the form, and whether that is good.
    pub said: (String, Option<bool>),
    /// What was removed and can be brought back.
    pub gone: Option<String>,
    /// Something is being added or removed.
    pub busy: bool,
    pub only: bool,
    pub only_help: String,
}

impl Page {
    pub fn field(&mut self, id: Option<Id>) -> Option<&mut Field> {
        match id? {
            Id::Name => Some(&mut self.name),
            Id::Key => Some(&mut self.key),
            _ => None,
        }
    }
}

/// The words as they are seen.
fn seen(masked: bool, words: &str) -> String {
    match masked {
        true => "•".repeat(words.chars().count()),
        false => words.into(),
    }
}

/// The room for the words within a field, how far they are moved to the left, and their cursor.
fn room(pen: &Pen, field: &Field, masked: bool, id: Id, at: Rect) -> (Rect, f64, f64) {
    let eye = if id == Id::Key { at.h } else { 0.0 };
    let room = Rect::new(at.x + M, at.y, at.w - 2.0 * M - eye, at.h);
    let cursor = width(pen, &seen(masked, &field.text[..field.at]));
    (room, (cursor - room.w + 2.0).max(0.0), cursor)
}

fn width(pen: &Pen, words: &str) -> f64 {
    if words.is_empty() { 0.0 } else { pen.measure(&Text::new(words, pen.theme.text)).0 }
}

/// The place in the words of a field which is next to this one on the screen.
pub fn nearest(pen: &Pen, field: &Field, masked: bool, id: Id, at: Rect, x: f64) -> usize {
    let (room, moved, _) = room(pen, field, masked, id, at);
    let text = &field.text;
    let ends = text.char_indices().map(|(n, _)| n).chain([text.len()]);
    let far = |n: &usize| (room.x - moved + width(pen, &seen(masked, &text[..*n])) - x).abs();
    ends.min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(0)
}

impl Stack<'_> {
    fn words(&mut self, words: impl Into<String>) {
        let text = self.plain(words);
        self.text(text, Align::Start);
    }

    pub(super) fn entry(&mut self, id: Id, field: &Field) {
        let masked = self.model.masked(id);
        let at = Rect::new(self.x, self.y, self.w, self.button_size("X").1);
        let theme = &self.pen.theme;
        let (here, hover) = (self.model.focus == Some(id), self.model.hover == Some(id));
        let border = match here {
            true => (2.0, theme.action),
            false if hover => (1.0, theme.action),
            false => (1.0, theme.outline()),
        };
        self.items.push(Item::Box { at, radius: CORNERS[0], fill: theme.card, border: Some(border) });
        let (room, moved, cursor) = room(self.pen, field, masked, id, at);
        let tall = self.pen.measure(&self.plain("X")).1;
        let (x, y) = (room.x - moved, (at.middle().1 - tall / 2.0).round());
        self.items.push(Item::Clip(room.grown(2.0)));
        let bar = |x: f64, w: f64, fill| {
            let at = Rect::new(x, y, w, tall);
            Item::Box { at, radius: 0.0, fill, border: None }
        };
        let marked = field.selection();
        if here && !marked.is_empty() {
            let from = width(self.pen, &seen(masked, &field.text[..marked.start]));
            let to = width(self.pen, &seen(masked, &field.text[..marked.end]));
            self.items.push(bar(x + from, to - from, mix(theme.card, theme.action, 0.3)));
        }
        if !field.text.is_empty() {
            self.items.push(Item::Text { x, y, text: self.plain(seen(masked, &field.text)) });
        }
        if here {
            self.items.push(bar(x + cursor, 1.5, theme.text));
        }
        self.items.push(Item::Unclip);
        self.control(id, at, true, String::new());
        if let (Id::Key, Some(page)) = (id, &self.model.servers) {
            let eye = Rect::new(at.x + at.w - at.h, at.y, at.h, at.h).grown(-3.0);
            if self.model.focus_visible && self.model.focus == Some(Id::Peek) {
                let ring = Some((2.0, theme.action));
                self.items.push(Item::Box { at: eye, radius: 5.0, fill: faint(BLACK, 0.0), border: ring });
            }
            let strong = page.peek || self.model.hover == Some(Id::Peek);
            let colour = if strong { theme.action } else { self.dimmed() };
            self.items.push(Item::Icon { at: eye.grown(-3.0), path: icons::VISIBILITY, colour });
            let tip = if page.peek { gettext("Hide what you typed") } else { gettext("Show what you typed") };
            self.control(Id::Peek, eye, true, tip);
        }
        self.y += at.h;
    }

    /// A button which ends at `right`. While something is under way it is pale and does nothing,
    /// but it keeps the keyboard. Gives its left edge.
    fn ending(&mut self, id: Id, right: f64, y: f64, word: String, look: Look, tip: String) -> f64 {
        let (w, h) = self.button_size(&word);
        let at = Rect::new((right - w).round(), y.round(), w, h);
        let waits = self.model.servers.as_ref().is_some_and(|page| page.busy);
        if waits && matches!(id, Id::Add | Id::Take(_)) {
            self.frame(id, at, at.h / 2.0, look, false);
            let mut text = self.plain(word);
            text.colour = self.pen.theme.unusable().1;
            let x = (at.x + (at.w - self.pen.measure(&text).0) / 2.0).round();
            self.line(x, at.middle().1, text);
            self.control(id, at, true, tip);
        } else {
            self.button(id, at, &word, look, tip);
        }
        at.x
    }

    fn row(&mut self, n: usize, row: &Row) {
        let theme = &self.pen.theme;
        let (state, colour) = match row.works {
            None => (gettext("Checking …"), theme.text),
            Some(true) => (format!("✓\u{2002}{}", gettext("Works")), theme.success),
            Some(false) => (format!("✗\u{2002}{}", gettext("Does not help")), theme.error),
        };
        let state = Text::new(state, colour);
        // Translators: a button; the server is removed from the list.
        let word = gettext("Remove");
        let (wide, high) = self.button_size(&word);
        let told = self.pen.measure(&state).0;
        let left = self.x + self.w - M - wide - M - told;
        let mut about = Stack::new(self.pen, self.model, self.x + M, left - self.x - 2.0 * M);
        // With large letters the state and the button go below, so that no name is broken.
        let below = about.w < self.pen.letter * 28.0;
        if below {
            about.w = self.w - 2.0 * M;
        }
        about.y = self.y + M;
        about.text(about.plain(row.name.clone()).sized(1.0, 700), Align::Start);
        about.words(row.kind.clone());
        if !row.detail.is_empty() {
            about.words(row.detail.clone());
        }
        let (bottom, middle) = match below {
            true => (about.y + S + high + M, about.y + S + high / 2.0),
            false => (about.y + M, (self.y + about.y + M) / 2.0),
        };
        self.items.append(&mut about.items);
        self.line(if below { self.x + M } else { left }, middle, state);
        let tip = fill(gettext("Remove {}"), &[&row.name]);
        self.ending(Id::Take(n), self.x + self.w - M, middle - high / 2.0, word, Look::Destructive, tip);
        self.y = bottom;
    }

    fn switch(&mut self, page: &Page) {
        let only = Line::new(Id::Only, gettext("Use only your own servers"), End::Switch(page.only));
        self.group(None, vec![only]);
        self.space(S - L);
        self.heading(page.only_help.clone());
    }
}

/// Moves what does not fit into `room` below the edge, with a bar which says so.
pub(super) fn scrolling(
    model: &Model,
    pen: &Pen,
    window: Rect,
    room: Rect,
    stack: &mut Stack,
    scene: &mut Scene,
) {
    let tall = stack.y - room.y;
    scene.likes = (tall + room.y).min(TALL);
    scene.scroll[0] = (tall - room.h).max(0.0);
    let scroll = model.scroll[0].clamp(0.0, scene.scroll[0]).round();
    stack.shift(0.0, -scroll);
    if scene.scroll[0] > 0.0 {
        let length = (room.h * room.h / tall).max(24.0);
        let y = room.y + (room.h - length) * scroll / scene.scroll[0];
        let at = Rect::new(window.w - 9.0, y, 6.0, length);
        let fill = faint(pen.theme.text, super::SCROLL);
        stack.items.push(Item::Box { at, radius: 3.0, fill, border: None });
    }
}

pub(super) fn servers(model: &Model, pen: &Pen, window: Rect, scene: &mut Scene) {
    let Some(page) = &model.servers else { return };
    let wide = (window.w - 2.0 * XL).clamp(100.0, WIDE);
    let mut stack = Stack::new(pen, model, ((window.w - wide) / 2.0).round(), wide);
    stack.space(XL);
    stack.words(gettext(
        "A server set up here helps if somebody outside your home does not get through to you. It can neither see nor hear the call.",
    ));
    stack.space(XL);
    if page.rows.is_empty() {
        stack.words(gettext("You have not set up a server."));
    } else {
        let (first, top) = (stack.items.len(), stack.y);
        for (n, row) in page.rows.iter().enumerate() {
            if n > 0 {
                stack.divide();
            }
            stack.row(n, row);
        }
        stack.ground(first, top);
    }
    stack.space(S);
    if page.gone.is_some() || !page.rows.is_empty() {
        let (y, mut right) = (stack.y, stack.x + wide);
        let high = stack.button_size("X").1;
        let mut buttons = Vec::new();
        if !page.rows.is_empty() {
            right = stack.ending(Id::Again, right, y, gettext("Check again"), Look::Plain, String::new()) - S;
            buttons.extend(stack.controls.pop());
        }
        if let Some(gone) = &page.gone {
            right = stack.ending(Id::Undo, right, y, gettext("Undo"), Look::Plain, String::new()) - S;
            buttons.extend(stack.controls.pop());
            let text = stack.plain(gone.clone()).within(right - stack.x, Align::Start);
            stack.line(stack.x, y + high / 2.0, text.cut(EllipsizeMode::Middle));
        }
        // The Tab key goes from left to right.
        stack.controls.extend(buttons.into_iter().rev());
        stack.space(high);
    }

    stack.space(XL);
    stack.text(stack.plain(gettext("Add a server")).sized(HEAD, 700), Align::Start);
    stack.space(M);
    let kind = KINDS[page.kind];
    let account = kind == crate::relaycmd::Kind::Cloudflare;
    stack.words(gettext("Kind"));
    stack.space(S);
    let at = Rect::new(stack.x, stack.y, wide, stack.button_size("X").1);
    stack.field(Id::Kind, at, &title(kind), true);
    stack.space(at.h + S);
    stack.words(purpose(kind));
    stack.space(M);
    stack.words(match account {
        true => gettext("Key ID"),
        false => gettext("Address, for example turn.example.org"),
    });
    stack.space(S);
    stack.entry(Id::Name, &page.name);
    if kind.secret() {
        stack.space(M);
        stack.words(if account { gettext("API token") } else { gettext("Key") });
        stack.space(S);
        stack.entry(Id::Key, &page.key);
        stack.space(S);
        stack.words(match account {
            true => gettext(
                "The dashboard of Cloudflare shows both under “Realtime”. The token stays in your keyring.",
            ),
            false => gettext(
                "Whoever runs the server knows it; coturn calls it static-auth-secret. It stays in your keyring.",
            ),
        });
    }
    stack.space(XL);
    let word = gettext("Check and add");
    let (w, h) = stack.button_size(&word);
    let mut said = stack.plain(page.said.0.clone()).within(wide - w - 20.0, Align::Start);
    if page.said.1 == Some(false) {
        said.colour = pen.theme.error;
    }
    let told = if page.said.0.is_empty() { 0.0 } else { pen.measure(&said).1 };
    let high = told.max(h);
    if told > 0.0 {
        stack.line(stack.x, stack.y + high / 2.0, said);
    }
    let (right, top) = (stack.x + wide, stack.y + (high - h) / 2.0);
    stack.ending(Id::Add, right, top, word, Look::Suggested, String::new());
    stack.space(high + XL);
    stack.switch(page);
    stack.space(XL);

    scrolling(model, pen, window, window, &mut stack, scene);
    let ground = Item::Box { at: window, radius: 0.0, fill: pen.theme.card, border: None };
    stack.items.insert(0, ground);
    let field = stack.controls.iter().find(|c| model.list == Some(Id::Kind) && c.id == Id::Kind).cloned();
    scene.panels.push(panel(Part::Base, window, stack.items, stack.controls));
    if let Some(field) = field {
        list(model, pen, window, &field, scene);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_replaces_what_is_marked() {
        let mut field = Field::default();
        field.put("süd\n");
        assert_eq!((field.text.as_str(), field.at), ("süd", 4));
        field.go(field.beside(true), false);
        field.erase(true);
        assert_eq!((field.text.as_str(), field.at), ("sd", 1));
        field.go(field.beside(false), true);
        field.put("");
        assert_eq!(field.text, "s");
        field.select_all();
        field.put("nord");
        assert_eq!((field.text.as_str(), field.selection()), ("nord", 4..4));
        field.erase(false);
        assert_eq!(field.text, "nord");
    }
}
