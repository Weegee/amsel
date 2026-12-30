// SPDX-License-Identifier: GPL-3.0-or-later
//! What the window shows: from the state of the call to boxes, words and buttons with a place.
//! Nothing here knows Wayland, and nothing changes the state.

pub mod servers;
pub mod tree;

use std::time::Instant;

use amsel_core::net::Devices;
use gettextrs::gettext;
use pangocairo::pango::EllipsizeMode;

use crate::health::{self, Health, Mood};
use crate::paint::{Align, Item, Pen, Rect, Text};
use crate::sheet::{self, STEPS};
use crate::sound::Device;
use crate::theme::{BLACK, Colour, INK, ROSE, Theme, WHITE, faint, mix, rgb, visible};
use crate::{fill, icons};

/// The own picture with its border.
pub const OWN: (f64, f64) = (324.0, 184.0);
const OWN_ASKING: (f64, f64) = (384.0, 216.0);
const MARGIN: f64 = 20.0;
const ROUND: f64 = 58.0;
/// Behind words and signs on a picture.
const BADGE: Colour = [20.0 / 255.0, 22.0 / 255.0, 26.0 / 255.0, 0.82];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Wait,
    Ring,
    Call,
    Ended,
    Error,
    /// The servers of the user, in a window without a call.
    Servers,
}

/// Everything that can be pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Id {
    Copy,
    Cancel,
    Accept,
    Decline,
    Close,
    Microphone,
    Camera,
    More,
    HangUp,
    Lock,
    Own,
    MenuCamera,
    MenuMicrophone,
    MenuSpeaker,
    /// Standard or advanced.
    MenuView,
    /// A line of the open list.
    Choice(usize),
    Noise,
    Always,
    Hint,
    /// How the call is doing, and what happened.
    State,
    Report,
    /// What the card offers, and that it did not help.
    Remedy,
    NotHelped,
    Help,
    FullScreen,
    Introduce,
    Checked,
    CloseSheet,
    /// Lets guests through the firewall of this computer, or puts the question away.
    AllowFirewall,
    NotNow,
    /// Opens the window for the servers of the user, which then stand in the ones below.
    ShowServers,
    /// The same after a call nobody came to; this window goes.
    SetUp,
    /// Removes the server in this line.
    Take(usize),
    Undo,
    Again,
    Kind,
    Name,
    Key,
    Peek,
    Add,
    Only,
    /// Opens the sheet with the guest page, its field, and its two buttons.
    ChangePage,
    PageAddress,
    PageDefault,
    PageSave,
    /// The step to show next; 0 ends the introduction.
    Step(usize, Go),
}

impl Id {
    /// A field for typing.
    pub fn typed(self) -> bool {
        matches!(self, Id::Name | Id::Key | Id::PageAddress)
    }
}

/// The guest page where it may be changed: what is typed, and why it was not kept.
#[derive(Default)]
pub struct Guest {
    pub field: servers::Field,
    pub problem: Option<String>,
}

/// Which button of the introduction, since two of them may lead to the same step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    Skip,
    Back,
    Next,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sheet {
    Code,
    State,
    Help,
    /// The guest page, before a call.
    Page,
}

/// How far it is with the firewall of this computer, which keeps guests out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Firewall {
    /// Whether to let Amsel set its rule; `sure` if the rules could be read.
    Ask {
        sure: bool,
    },
    /// The system asks for the password.
    Asked,
    Failed,
    /// The rule is there.
    Done,
    /// Amsel cannot set the rule here, so it only says what helps.
    Tell(String),
}

pub struct Model {
    pub view: View,
    pub url: String,
    pub copied: bool,
    pub code: String,
    /// Whether the digits of this call were compared.
    pub checked: bool,
    pub microphone: bool,
    pub camera: bool,
    /// Whether there is a picture to switch on: a camera found, or one named on the command line.
    pub offers_camera: bool,
    /// Whether an own picture has come since the camera was switched on.
    pub own_picture: bool,
    /// Names of the cameras, and which one is used.
    pub cameras: Vec<String>,
    pub chosen: usize,
    pub microphones: Vec<Device>,
    pub speakers: Vec<Device>,
    /// What was chosen instead of the default of the system.
    pub microphone_node: Option<String>,
    pub speaker_node: Option<String>,
    pub accepted: Option<Instant>,
    /// Whether a picture of the guest has come, and its size.
    pub picture: bool,
    pub video: Option<(i32, i32)>,
    pub interrupted: bool,
    /// Which devices of the other side are on.
    pub theirs: Devices,
    pub toast: Option<(Option<Mood>, String)>,
    pub health: Health,
    /// The values of the call lie over the picture.
    pub advanced: bool,
    pub dim_light: bool,
    /// The own picture is the large one.
    pub swapped: bool,
    /// Of the own picture: 0 top left, 1 top right, 2 bottom left, 3 bottom right.
    pub corner: usize,
    /// Background noise is removed from the own microphone.
    pub remove_noise: bool,
    pub always: bool,
    pub hint: bool,
    /// The buttons and what belongs to them are there.
    pub chrome: bool,
    pub peek: bool,
    pub menu: bool,
    pub list: Option<Id>,
    pub sheet: Option<Sheet>,
    pub step: usize,
    pub focus: Option<Id>,
    pub focus_visible: bool,
    pub hover: Option<Id>,
    pub pressed: Option<Id>,
    pub tip: Option<Id>,
    /// Of the menu or the sheet, and of the open list.
    pub scroll: [f64; 2],
    pub reason: String,
    pub duration: Option<String>,
    pub error: String,
    /// What to know about the user's own servers before a guest comes.
    pub told: Vec<String>,
    /// They can be shown from here; it works once.
    pub offers_servers: bool,
    /// The way the call takes, and who sees the address.
    pub way: Option<String>,
    /// Nobody came while the link was valid.
    pub expired: bool,
    pub servers: Option<servers::Page>,
    /// None where the guest page cannot be changed here.
    pub guest: Option<Guest>,
    pub firewall: Option<Firewall>,
    /// The person has put the question about it away; it comes back once nothing arrives.
    pub firewall_later: bool,
}

impl Model {
    /// What is typed into this field.
    pub fn field(&mut self, id: Id) -> Option<&mut servers::Field> {
        match id {
            Id::PageAddress => self.guest.as_mut().map(|guest| &mut guest.field),
            _ => self.servers.as_mut()?.field(Some(id)),
        }
    }

    /// Whether the field shows dots.
    pub fn masked(&self, id: Id) -> bool {
        id == Id::Key && !self.servers.as_ref().is_some_and(|page| page.peek)
    }
}

/// The parts of the window, each on a surface of its own, from below to above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Base,
    Strip,
    /// Over the shade of the strip, but below it while it is the large one.
    Own,
    /// Around the picture of the guest while it is the small one.
    Frame,
    Badge,
    Sign,
    /// The values of the call.
    Live,
    Notes,
    /// What is wrong, and what helps.
    Card,
    Dim,
    Popup,
    List,
    Tip,
}

pub const PARTS: usize = Part::Tip as usize + 1;

#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub id: Id,
    pub at: Rect,
    pub enabled: bool,
    pub tip: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub part: Part,
    /// The whole surface, with the room for a shadow.
    pub at: Rect,
    /// What belongs to the panel for the pointer.
    pub body: Rect,
    pub items: Vec<Item>,
    pub controls: Vec<Control>,
    /// One colour all over: a single pixel is enough.
    pub flat: Option<Colour>,
    /// The own picture as it comes from the camera lies here instead of the items.
    pub live: bool,
}

#[derive(Default)]
pub struct Scene {
    pub panels: Vec<Panel>,
    /// Where the picture of the guest is.
    pub video: Option<Rect>,
    /// The buttons of the call stay while the pointer is here.
    pub buttons: Option<Rect>,
    /// How far the menu or the sheet, and the list, can be scrolled.
    pub scroll: [f64; 2],
    /// The least size of the window for this view.
    pub needs: (f64, f64),
    /// So high the window gets by itself where there is room.
    pub likes: f64,
}

impl Scene {
    pub fn panel(&self, part: Part) -> Option<&Panel> {
        self.panels.iter().find(|panel| panel.part == part)
    }

    pub fn control(&self, id: Id) -> Option<&Control> {
        self.panels.iter().flat_map(|panel| &panel.controls).find(|control| control.id == id)
    }

    /// What lies uppermost at a place.
    pub fn hit(&self, place: (f64, f64)) -> Option<&Control> {
        let panel = self.panels.iter().rev().find(|panel| {
            let through =
                matches!(panel.part, Part::Tip | Part::Notes | Part::Sign | Part::Live | Part::Strip);
            // Only the buttons of these count, not the room between them.
            if through {
                panel.controls.iter().any(|c| c.at.contains(place))
            } else {
                panel.body.contains(place)
            }
        })?;
        panel.controls.iter().rev().find(|control| control.at.contains(place))
    }

    /// What the Tab key goes through: only the uppermost thing which is open.
    pub fn reachable(&self) -> Vec<Id> {
        let top = [Part::List, Part::Popup].into_iter().find_map(|part| self.panel(part));
        let panels: Vec<&Panel> = match top {
            Some(top) => vec![top],
            None => self.panels.iter().collect(),
        };
        let controls = panels.iter().flat_map(|panel| &panel.controls);
        controls.filter(|c| c.enabled && !matches!(c.id, Id::Own)).map(|c| c.id).collect()
    }
}

pub fn minutes(seconds: u64) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

/// The link without its secret part, which nobody reads and a screenshot would carry away.
pub fn shown(url: &str) -> String {
    match url.split_once('#') {
        Some((page, _)) => format!("{page}#…"),
        None => url.to_string(),
    }
}

/// Six digits read more easily in two halves.
pub fn halves(code: &str) -> String {
    match code.len() {
        6 if code.is_ascii() => format!("{} {}", &code[..3], &code[3..]),
        _ => code.to_string(),
    }
}

/// As large as it fits into a place, in its middle.
pub fn contain(at: Rect, (w, h): (i32, i32)) -> Rect {
    let (w, h) = (f64::from(w.max(1)), f64::from(h.max(1)));
    let scale = (at.w / w).min(at.h / h);
    let (w, h) = ((w * scale).round(), (h * scale).round());
    Rect::new((at.x + (at.w - w) / 2.0).round(), (at.y + (at.h - h) / 2.0).round(), w, h)
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Plain,
    Suggested,
    Destructive,
}

/// Puts one thing below the other.
struct Stack<'a> {
    pen: &'a Pen,
    model: &'a Model,
    x: f64,
    w: f64,
    y: f64,
    items: Vec<Item>,
    controls: Vec<Control>,
}

impl<'a> Stack<'a> {
    fn new(pen: &'a Pen, model: &'a Model, x: f64, w: f64) -> Self {
        Stack { pen, model, x, w, y: 0.0, items: Vec::new(), controls: Vec::new() }
    }

    fn space(&mut self, by: f64) {
        self.y += by;
    }

    /// Words over the whole width, wrapped.
    fn text(&mut self, text: Text, align: Align) {
        let limit = text.width.unwrap_or(self.w).min(self.w);
        let text = text.within(limit, align);
        let (_, height) = self.pen.measure(&text);
        let x = match align {
            Align::Start => self.x,
            Align::Middle => self.x + (self.w - limit) / 2.0,
            Align::End => self.x + self.w - limit,
        };
        self.items.push(Item::Text { x: x.round(), y: self.y, text });
        self.y += height;
    }

    /// One line with its middle at a height.
    fn line(&mut self, x: f64, middle: f64, text: Text) -> f64 {
        let (width, height) = self.pen.measure(&text);
        self.items.push(Item::Text { x, y: (middle - height / 2.0).round(), text });
        width
    }

    fn plain(&self, words: impl Into<String>) -> Text {
        Text::new(words, self.pen.theme.text)
    }

    fn dimmed(&self) -> Colour {
        mix(self.pen.theme.back, self.pen.theme.text, 0.65)
    }

    fn title(&self, words: String) -> Text {
        self.plain(words).sized(1.45, 700)
    }

    fn button_size(&self, word: &str) -> (f64, f64) {
        let (w, h) = self.pen.measure(&self.plain(word));
        (w + 32.0, h + 16.0)
    }

    fn control(&mut self, id: Id, at: Rect, enabled: bool, tip: String) {
        self.controls.push(Control { id, at, enabled, tip });
    }

    /// The box of a button, round as on the phone, or of a field. The colours are those of the
    /// desktop, but the one button which matters is rose everywhere.
    fn frame(&mut self, id: Id, at: Rect, radius: f64, look: Look, enabled: bool) {
        let theme = &self.pen.theme;
        let (hover, pressed) = (self.model.hover == Some(id), self.model.pressed == Some(id));
        let edge = |colour| visible(colour, theme.back, theme.text, 3.0);
        let (fill, border) = match look {
            Look::Plain => (theme.button, edge(theme.border)),
            // Rose alone is weak against a light window.
            Look::Suggested => (ROSE, if theme.light() { INK } else { ROSE }),
            Look::Destructive => {
                (mix(theme.back, theme.error, 0.16), edge(mix(theme.border, theme.error, 0.6)))
            }
        };
        let strong = if look == Look::Destructive { theme.error } else { theme.accent };
        let (fill, border) = match () {
            _ if !enabled => (mix(theme.back, theme.text, 0.05), mix(theme.back, theme.border, 0.6)),
            _ if look == Look::Suggested && pressed => (mix(ROSE, INK, 0.18), border),
            _ if look == Look::Suggested && hover => (mix(ROSE, WHITE, 0.35), border),
            _ if pressed => (mix(fill, strong, 0.35), edge(strong)),
            _ if hover => (fill, edge(strong)),
            _ => (fill, border),
        };
        if self.model.focus_visible && self.model.focus == Some(id) {
            let ring = Some((2.0, theme.mark()));
            self.items.push(Item::Box {
                at: at.grown(3.0),
                radius: radius + 2.0,
                fill: faint(BLACK, 0.0),
                border: ring,
            });
        }
        self.items.push(Item::Box { at, radius, fill, border: Some((1.5, border)) });
    }

    fn button(&mut self, id: Id, at: Rect, word: &str, look: Look, tip: String) {
        self.frame(id, at, at.h / 2.0, look, true);
        let mut text = self.plain(word);
        if look == Look::Suggested {
            text.colour = INK;
        }
        let (w, h) = self.pen.measure(&text);
        let (x, y) = ((at.x + (at.w - w) / 2.0).round(), (at.y + (at.h - h) / 2.0).round());
        self.items.push(Item::Text { x, y, text });
        self.control(id, at, true, tip);
    }

    /// Buttons side by side, each as wide as its word.
    fn buttons(&mut self, list: Vec<(Id, String, Look, String)>, gap: f64, align: Align) {
        let sizes: Vec<(f64, f64)> = list.iter().map(|(_, word, ..)| self.button_size(word)).collect();
        let total = sizes.iter().map(|s| s.0).sum::<f64>() + gap * (list.len().saturating_sub(1)) as f64;
        let mut x = match align {
            Align::Start => self.x,
            Align::Middle => self.x + (self.w - total) / 2.0,
            Align::End => self.x + self.w - total,
        }
        .round();
        let height = sizes.first().map_or(0.0, |s| s.1);
        for ((id, word, look, tip), (width, _)) in list.into_iter().zip(sizes) {
            self.button(id, Rect::new(x, self.y, width, height), &word, look, tip);
            x += width + gap;
        }
        self.y += height;
    }

    fn wide_button(&mut self, id: Id, word: String) {
        let height = self.button_size(&word).1;
        self.button(id, Rect::new(self.x, self.y, self.w, height), &word, Look::Plain, String::new());
        self.y += height;
    }

    fn checkbox(&mut self, id: Id, on: bool, word: String) {
        let (accent, border, base) = (
            self.pen.theme.mark(),
            visible(self.pen.theme.border, self.pen.theme.back, self.pen.theme.text, 3.0),
            self.pen.theme.base,
        );
        let size = (self.pen.em * 1.2).round();
        let text = self.plain(word).within(self.w - size - 14.0, Align::Start);
        let height = self.pen.measure(&text).1.max(size) + 6.0;
        let whole = Rect::new(self.x, self.y, self.w, height);
        let tick = Rect::new(self.x + 4.0, (self.y + (height - size) / 2.0).round(), size, size);
        let hover = self.model.hover == Some(id);
        if self.model.focus_visible && self.model.focus == Some(id) {
            let ring = Some((2.0, accent));
            self.items.push(Item::Box { at: whole, radius: 5.0, fill: faint(BLACK, 0.0), border: ring });
        }
        let edge = if on || hover { accent } else { border };
        let inside = if on { mix(base, accent, 0.35) } else { base };
        self.items.push(Item::Box { at: tick, radius: 3.0, fill: inside, border: Some((1.0, edge)) });
        if on {
            let part = |x: f64, y: f64| (tick.x + size * x, tick.y + size * y);
            let points = vec![part(0.24, 0.52), part(0.43, 0.71), part(0.77, 0.3)];
            self.items.push(Item::Line { points, width: size / 8.0, colour: self.pen.theme.text });
        }
        let h = self.pen.measure(&text).1;
        self.items.push(Item::Text {
            x: tick.x + size + 6.0,
            y: (self.y + (height - h) / 2.0).round(),
            text,
        });
        self.control(id, whole, true, String::new());
        self.y += height;
    }

    /// A field which opens a list.
    fn field(&mut self, id: Id, at: Rect, value: &str, enabled: bool) {
        self.frame(id, at, 5.0, Look::Plain, enabled);
        let theme = &self.pen.theme;
        let colour = if enabled { theme.text } else { mix(theme.back, theme.text, 0.45) };
        let text = Text::new(value, colour).within(at.w - 40.0, Align::Start).cut(EllipsizeMode::End);
        let middle = at.middle().1;
        self.line(at.x + 9.0, middle, text);
        let x = at.x + at.w - 18.0;
        let points = vec![(x - 4.5, middle - 2.5), (x, middle + 2.5), (x + 4.5, middle - 2.5)];
        self.items.push(Item::Line { points, width: 1.6, colour });
        self.control(id, at, enabled, String::new());
    }

    fn shift(&mut self, dx: f64, dy: f64) {
        self.items.iter_mut().for_each(|item| item.shift(dx, dy));
        for control in &mut self.controls {
            (control.at.x, control.at.y) = (control.at.x + dx, control.at.y + dy);
        }
        self.y += dy;
    }

    /// Round buttons with a word below each, their row in the middle. Gives the row.
    fn rounds(&mut self, list: &[Id], over: bool) -> Rect {
        let model = self.model;
        let faces: Vec<(Id, Face)> = list.iter().map(|&id| (id, face(id, model))).collect();
        let word = |face: &Face| {
            let colour = if over { WHITE } else { self.pen.theme.text };
            let mut text = Text::new(face.word.clone(), colour).sized(0.85, 600);
            text.edge = over;
            text
        };
        let words: Vec<(Text, (f64, f64))> =
            faces.iter().map(|(_, face)| word(face)).map(|t| (t.clone(), self.pen.measure(&t))).collect();
        let cells: Vec<f64> = words.iter().map(|(_, (w, _))| w.max(84.0)).collect();
        // Hanging up lies away from the others, so that it is not hit by mistake.
        let apart = if list.contains(&Id::HangUp) { 32.0 } else { 0.0 };
        let gaps = (list.len() - 1) as f64;
        let bare = cells.iter().sum::<f64>();
        let gap = ((self.w - bare - apart) / gaps.max(1.0)).clamp(2.0, 18.0);
        let total = bare + gaps * gap + apart;
        let left = (self.x + (self.w - total) / 2.0).round();
        let (mut x, top) = (left, self.y);
        let tall = words.iter().map(|(_, (_, h))| *h).fold(0.0, f64::max);
        for (((id, face), (text, (w, _))), cell) in faces.into_iter().zip(words).zip(cells) {
            if id == Id::HangUp {
                x += apart;
            }
            let disc = Rect::new((x + (cell - ROUND) / 2.0).round(), top, ROUND, ROUND);
            let (fill, ink) = self.disc(id, &face, over);
            if self.model.focus_visible && self.model.focus == Some(id) {
                self.items.push(Item::Ring {
                    at: disc,
                    colour: if over { self.pen.theme.accent } else { self.pen.theme.mark() },
                    edges: over,
                });
            }
            self.items.push(Item::Box { at: disc, radius: ROUND / 2.0, fill, border: None });
            self.items.push(Item::Icon { at: disc.grown(-15.0), path: face.icon, colour: ink });
            self.items.push(Item::Text { x: (x + (cell - w) / 2.0).round(), y: top + ROUND + 6.0, text });
            self.control(id, disc, face.enabled, face.tip);
            x += cell + gap;
        }
        self.y = top + ROUND + 6.0 + tall;
        Rect::new(left, top, total, self.y - top)
    }

    /// Colours of a round button and of what is on it. Over a picture it stays dark, whatever the
    /// colours of the desktop; the accent is mixed in only as far as the white icon stays readable.
    fn disc(&self, id: Id, face: &Face, over: bool) -> (Colour, Colour) {
        let theme = &self.pen.theme;
        let hover = self.model.hover == Some(id);
        let pressed = self.model.pressed == Some(id) || (id == Id::More && self.model.menu);
        let night = rgb(0x1b1d22);
        match () {
            _ if id == Id::HangUp => (rgb(if hover { 0xb42318 } else { 0xd92d20 }), WHITE),
            _ if !face.enabled && over => (faint(night, 0.45), rgb(0x9a9ea6)),
            _ if !face.enabled => (mix(theme.back, theme.text, 0.07), mix(theme.back, theme.text, 0.5)),
            _ if face.off => (mix(WHITE, theme.error, 0.3), mix(BLACK, theme.error, 0.55)),
            _ if pressed && over => (mix(night, theme.accent, 0.45), WHITE),
            _ if pressed => (mix(theme.back, theme.accent, 0.5), theme.text),
            _ if hover && over => (mix(night, theme.accent, 0.35), WHITE),
            _ if hover => (mix(theme.back, theme.accent, 0.35), theme.text),
            _ if over => (faint(night, 0.82), WHITE),
            _ => (mix(theme.back, theme.text, 0.14), theme.text),
        }
    }
}

/// What a round button shows. Off is told three ways: colour, a crossed icon and the word.
struct Face {
    icon: &'static str,
    word: String,
    tip: String,
    off: bool,
    enabled: bool,
}

fn face(id: Id, model: &Model) -> Face {
    let (icon, word, tip, off) = match id {
        Id::Microphone if model.microphone => {
            (icons::MIC, gettext("Microphone"), gettext("Turn your microphone off (M)"), false)
        }
        Id::Microphone => (icons::MIC_OFF, gettext("Muted"), gettext("Turn your microphone on (M)"), true),
        Id::Camera if !model.offers_camera => {
            (icons::VIDEOCAM_OFF, gettext("Camera off"), gettext("No camera was found."), true)
        }
        Id::Camera if model.camera => {
            (icons::VIDEOCAM, gettext("Camera"), gettext("Turn your camera off (C)"), false)
        }
        Id::Camera => (icons::VIDEOCAM_OFF, gettext("Camera off"), gettext("Turn your camera on (C)"), true),
        Id::More => {
            (icons::MORE_HORIZ, gettext("More"), gettext("Devices, check code and full screen (F10)"), false)
        }
        _ => (icons::CALL_END, gettext("Hang up"), gettext("End the call (Ctrl+W)"), false),
    };
    Face { icon, word, tip, off, enabled: id != Id::Camera || model.offers_camera }
}

/// Everything the window shows in this state.
pub fn scene(model: &Model, pen: &Pen, (width, height): (i32, i32)) -> Scene {
    let window = Rect::new(0.0, 0.0, width.into(), height.into());
    let mut scene = Scene { needs: (480.0, 360.0), ..Scene::default() };
    match model.view {
        View::Call => call(model, pen, window, &mut scene),
        View::Servers => servers::servers(model, pen, window, &mut scene),
        _ => page(model, pen, window, &mut scene),
    }
    // Behind the sheet with the guest page nothing can be pressed, and it looks so.
    if model.sheet == Some(Sheet::Page) {
        let mut dim = panel(Part::Dim, window, Vec::new(), Vec::new());
        dim.flat = Some(faint(BLACK, 0.55));
        scene.panels.push(dim);
    }
    if model.step > 0 {
        if model.view != View::Wait {
            let mut dim = panel(Part::Dim, window, Vec::new(), Vec::new());
            dim.flat = Some(faint(BLACK, 0.55));
            scene.panels.push(dim);
        }
        card(model, pen, window, &mut scene);
    } else if let Some(sheet) = model.sheet {
        open_sheet(model, pen, window, sheet, &mut scene);
    } else if model.menu {
        menu(model, pen, window, &mut scene);
    }
    tip(model, pen, window, &mut scene);
    scene
}

fn panel(part: Part, at: Rect, items: Vec<Item>, controls: Vec<Control>) -> Panel {
    let (x, y, w, h) = at.whole();
    let at = Rect::new(x.into(), y.into(), w.into(), h.into());
    Panel { part, at, body: at, items, controls, flat: None, live: false }
}

/// The views without a picture of the guest: everything below each other, in the middle.
fn page(model: &Model, pen: &Pen, window: Rect, scene: &mut Scene) {
    let mut own = None;
    let mut stack = Stack::new(pen, model, 20.0, (window.w - 40.0).max(100.0));
    let column = pen.letter * 66.0;
    let words = |stack: &Stack, what: String| {
        let mut text = stack.plain(what);
        text.width = Some(column);
        text
    };
    match model.view {
        View::Wait => {
            stack.text(stack.title(gettext("Waiting for your guest")), Align::Middle);
            stack.space(20.0);
            let how = gettext("Send this link to one person. It is valid for 60 minutes and for one call.");
            stack.text(words(&stack, how), Align::Middle);
            stack.space(20.0);
            let link = if model.url.is_empty() { "…".into() } else { shown(&model.url) };
            stack.text(words(&stack, link).cut(EllipsizeMode::Middle), Align::Middle);
            stack.space(20.0);
            let copy = if model.copied { gettext("Copied") } else { gettext("Copy link") };
            let end = gettext("End without a call (Ctrl+W)");
            let mut buttons = vec![
                (Id::Copy, copy, Look::Suggested, String::new()),
                (Id::Cancel, gettext("Cancel"), Look::Plain, end),
            ];
            if model.guest.is_some() && !model.url.is_empty() {
                let tip = gettext("Which page the link opens for your guest");
                buttons.push((Id::ChangePage, gettext("Guest page…"), Look::Plain, tip));
            }
            stack.buttons(buttons, 20.0, Align::Middle);
            firewall(model, pen, &mut stack, &words);
            for (n, told) in model.told.iter().enumerate() {
                stack.space(if n == 0 { 24.0 } else { 8.0 });
                stack.text(words(&stack, told.clone()), Align::Middle);
            }
            if let Some((mood, hint)) = model.health.hint() {
                stack.space(20.0);
                let size = (pen.em * 1.5).round();
                let at = Rect::new((stack.x + (stack.w - size) / 2.0).round(), stack.y, size, size);
                let colour = shade(&pen.theme, mood);
                stack.items.push(Item::Icon { at, path: sign(mood), colour });
                stack.space(size + 6.0);
                stack.text(words(&stack, hint), Align::Middle);
            }
            if model.offers_servers && (!model.told.is_empty() || model.health.wants_server()) {
                stack.space(8.0);
                let show = (Id::ShowServers, gettext("Show your servers"), Look::Plain, String::new());
                stack.buttons(vec![show], 0.0, Align::Middle);
            }
        }
        View::Ring => {
            // On a window too low for all of it the own picture gives way, then the last line.
            let rest = asking(&mut Stack::new(pen, model, stack.x, stack.w), &words, 0.0, true).0;
            let room = window.h - 2.0 * MARGIN - rest;
            let tall = room.clamp(0.0, OWN_ASKING.1);
            let tall = if tall < 60.0 { 0.0 } else { tall.floor() };
            let (_, place) = asking(&mut stack, &words, tall, room >= 0.0);
            own = Some(place).filter(|_| tall > 0.0);
            scene.needs.1 = rest + 2.0 * MARGIN;
        }
        View::Ended => {
            stack.text(stack.title(gettext("Call ended")), Align::Middle);
            stack.space(20.0);
            stack.text(words(&stack, model.reason.clone()), Align::Middle);
            stack.space(20.0);
            if let Some(duration) = &model.duration {
                stack.text(words(&stack, duration.clone()), Align::Middle);
                stack.space(20.0);
            }
            let done = (Id::Close, gettext("Close"), Look::Suggested, String::new());
            stack.buttons(vec![done], 0.0, Align::Middle);
        }
        _ => {
            stack.text(stack.title(gettext("That did not work")), Align::Middle);
            stack.space(20.0);
            stack.text(words(&stack, model.error.clone()), Align::Middle);
            stack.space(8.0);
            let copied =
                if model.copied { gettext("Copied") } else { gettext("Ctrl+C copies this message.") };
            let mut hint = words(&stack, copied);
            hint.colour = stack.dimmed();
            stack.text(hint, Align::Middle);
            stack.space(20.0);
            let set_up = (Id::SetUp, gettext("Set up a server"), Look::Suggested, String::new());
            let mut buttons = vec![close(Id::Close)];
            if model.expired {
                buttons.insert(0, set_up);
            } else {
                buttons[0].2 = Look::Suggested;
            }
            stack.buttons(buttons, 20.0, Align::Middle);
        }
    }
    if model.view != View::Ring {
        scene.needs.1 = stack.y + 2.0 * MARGIN;
    }
    if matches!(model.view, View::Wait | View::Ended | View::Error) {
        brand(pen, &mut stack, window.h - 2.0 * MARGIN);
    }
    let top = ((window.h - stack.y) / 2.0).round().max(8.0);
    stack.shift(0.0, top);
    if let Some(own) = &mut own {
        own.y += top;
    }
    if model.step > 0 && model.view == View::Wait {
        // Everything is dark but what the first step speaks about.
        let copy = stack.controls.iter().find(|c| c.id == Id::Copy).filter(|_| model.step == 1);
        stack.items.push(Item::Dim { at: window, hole: copy.map(|c| c.at.grown(6.0)) });
        stack.controls.clear();
    }
    let ground = Item::Box { at: window, radius: 0.0, fill: pen.theme.back, border: None };
    stack.items.insert(0, ground);
    scene.panels.push(panel(Part::Base, window, stack.items, stack.controls));
    if let Some(own) = own {
        scene.panels.push(own_panel(model, pen, own, false));
    }
}

/// The logo with the name beside it, above what a page says before and after a call. On a window
/// too low for both it gives way, so it never pushes a button out.
fn brand(pen: &Pen, stack: &mut Stack, room: f64) {
    let size = (pen.em * 4.0).round();
    let (gap, below) = ((pen.em * 0.8).round(), 20.0);
    if stack.y + size + below > room {
        return;
    }
    // The name of the program, the same in every language.
    let name = stack.plain("Amsel").sized(1.9, 700);
    let (wide, tall) = pen.measure(&name);
    let x = (stack.x + (stack.w - size - gap - wide) / 2.0).round();
    stack.shift(0.0, size + below);
    stack.items.push(Item::Logo(Rect::new(x, 0.0, size, size)));
    let y = ((size - tall) / 2.0).round();
    stack.items.push(Item::Text { x: x + size + gap, y, text: name });
}

/// The firewall keeps guests out: one question with two answers, in the form of the other hints.
fn firewall(model: &Model, pen: &Pen, stack: &mut Stack, words: &dyn Fn(&Stack, String) -> Text) {
    let Some(state) = &model.firewall else { return };
    if model.firewall_later && !model.health.wants_server() && matches!(state, Firewall::Ask { .. }) {
        return;
    }
    let text = match state {
        Firewall::Ask { sure: true } => gettext(
            "The firewall of this computer keeps guests out. Amsel may add a rule for its port, which stays. It lets guests in from home networks.",
        ),
        Firewall::Ask { sure: false } => gettext(
            "The firewall of this computer probably keeps guests out. Amsel may add a rule for its port, which stays. It lets guests in from home networks.",
        ),
        Firewall::Asked => gettext("The system asks for your password. Then guests get in with this link."),
        Firewall::Failed => gettext(
            "The firewall was not changed, so it still keeps guests out. “amsel firewall allow” in a terminal says why.",
        ),
        Firewall::Done => gettext("The firewall lets guests in from home networks now."),
        Firewall::Tell(text) => text.clone(),
    };
    stack.space(20.0);
    let size = (pen.em * 1.5).round();
    let at = Rect::new((stack.x + (stack.w - size) / 2.0).round(), stack.y, size, size);
    let (mood, colour) = match state {
        Firewall::Done => (Mood::Good, rgb(0x27ae60)),
        _ => (Mood::Warn, rgb(0xe08a00)),
    };
    stack.items.push(Item::Icon { at, path: sign(mood), colour });
    stack.space(size + 6.0);
    stack.text(words(stack, text), Align::Middle);
    let again = matches!(state, Firewall::Failed);
    if again || matches!(state, Firewall::Ask { .. }) {
        stack.space(12.0);
        let tip = gettext("The system asks for your password");
        let allow = if again { gettext("Try again") } else { gettext("Allow") };
        let mut answers = vec![(Id::AllowFirewall, allow, Look::Plain, tip)];
        if !again {
            answers.push((Id::NotNow, gettext("Not now"), Look::Plain, String::new()));
        }
        stack.buttons(answers, 20.0, Align::Middle);
    }
}

fn close(id: Id) -> (Id, String, Look, String) {
    (id, gettext("Close"), Look::Plain, String::new())
}

/// Someone is there. Gives the height of it all and the place of the own picture.
fn asking(stack: &mut Stack, words: &dyn Fn(&Stack, String) -> Text, tall: f64, hint: bool) -> (f64, Rect) {
    stack.text(stack.title(gettext("Accept the call?")), Align::Middle);
    stack.space(8.0);
    let who = gettext("Someone opened your link. Until you accept, they see and hear nothing.");
    stack.text(words(stack, who), Align::Middle);
    stack.space(if tall > 0.0 { 20.0 } else { 0.0 });
    let wide = (tall * OWN_ASKING.0 / OWN_ASKING.1).round();
    let own = Rect::new((stack.x + (stack.w - wide) / 2.0).round(), stack.y, wide, tall);
    stack.space(tall + 8.0);
    // Translators: {} is six digits.
    let check = gettext(
        "Check code {}. Once you talk, compare it with the one your guest sees under “More”. Both the same: nobody in between.",
    );
    let digits = halves(&stack.model.code);
    let mut text = words(stack, fill(check.clone(), &[&digits]));
    text.digits = check.find("{}").map(|at| (at, at + digits.len()));
    stack.text(text, Align::Middle);
    stack.space(16.0);
    stack.rounds(&[Id::Microphone, Id::Camera, Id::More], false);
    stack.space(24.0);
    let goes_out = gettext("Picture and sound go out from now on (Ctrl+Enter)");
    let answers = vec![
        (Id::Accept, gettext("Accept"), Look::Suggested, goes_out),
        (Id::Decline, gettext("Decline"), Look::Destructive, gettext("Send the guest away (Ctrl+W)")),
    ];
    stack.buttons(answers, 40.0, Align::Middle);
    if hint {
        stack.space(16.0);
        let mut text = words(stack, gettext("Point at a button and it explains itself."));
        text.colour = stack.dimmed();
        stack.text(text, Align::Middle);
    }
    (stack.y, own)
}

/// The own picture, or the word that the camera is off.
fn own_panel(model: &Model, pen: &Pen, at: Rect, tells: bool) -> Panel {
    let mut own = panel(Part::Own, at, Vec::new(), Vec::new());
    own.live = model.camera && model.own_picture;
    if !own.live {
        let edge = Some((2.0, faint(WHITE, 0.55)));
        own.items.push(Item::Box { at, radius: 12.0, fill: rgb(0x15171b), border: edge });
        if !model.camera {
            let text = Text::new(gettext("Camera off"), WHITE);
            let (w, h) = pen.measure(&text);
            let (x, y) = at.middle();
            own.items.push(Item::Text { x: (x - w / 2.0).round(), y: (y - h / 2.0).round(), text });
        }
    }
    if tells {
        own.controls.push(own_control(at));
    }
    own
}

fn own_control(at: Rect) -> Control {
    let tip = gettext("Click to exchange the two pictures (V), drag to move (P)");
    Control { id: Id::Own, at, enabled: true, tip }
}

fn call(model: &Model, pen: &Pen, window: Rect, scene: &mut Scene) {
    let mut base = panel(Part::Base, window, Vec::new(), Vec::new());
    base.flat = Some(BLACK);
    scene.panels.push(base);

    // The buttons first: the own picture keeps clear of them.
    let mut stack = Stack::new(pen, model, 8.0, window.w - 16.0);
    let row = stack.rounds(&[Id::Microphone, Id::Camera, Id::More, Id::HangUp], true);
    let up = window.h - MARGIN - stack.y;
    stack.shift(0.0, up);
    let row = Rect { y: row.y + up, ..row };
    scene.needs.0 = row.w + 16.0;

    // The buttons stay while there is a card, so it always lies above them.
    let card = trouble(model, pen, window, row.y, scene);
    let above = card.as_ref().map_or(row.y, |card| card.body.y) - 12.0;
    let live = live(model, pen, window, above);

    // Beside the buttons on a wide window, above them on a narrow one.
    let (right, bottom) = (model.corner % 2 == 1, model.corner >= 2);
    let raised = bottom && model.chrome && window.w < 1100.0;
    let small = match (model.swapped, model.video) {
        (true, Some((w, h))) => {
            let fits = contain(Rect::new(0.0, 0.0, OWN.0 - 4.0, OWN.1 - 4.0), (w, h));
            (fits.w + 4.0, fits.h + 4.0)
        }
        _ => {
            let shrink = ((window.w - 2.0 * MARGIN) / OWN.0).min(window.h / 2.0 / OWN.1).min(1.0);
            ((OWN.0 * shrink).round(), (OWN.1 * shrink).round())
        }
    };
    let below = if raised { (window.h - row.y + 10.0).max(130.0) } else { MARGIN };
    let lies = |bottom: bool, (w, h): (f64, f64)| {
        let x = if right { window.w - MARGIN - w } else { MARGIN };
        Rect::new(x, if bottom { window.h - below - h } else { MARGIN }, w, h)
    };
    let mut place = lies(bottom, small);
    // The own picture makes room for the card, then for the values.
    if card.as_ref().is_some_and(|card| card.body.meets(&place)) {
        place = lies(false, small);
    }
    if live.as_ref().is_some_and(|live| live.at.meets(&place)) {
        place = lies(place.y > MARGIN, ((small.0 / 2.0).round(), (small.1 / 2.0).round()));
    }
    let guest = model.video.unwrap_or((16, 9));
    if model.swapped {
        let large = contain(window, (OWN.0 as i32 - 4, OWN.1 as i32 - 4));
        scene.panels.push(own_panel(model, pen, large, false));
        let edge = Some((2.0, rgb(0x9a9ea6)));
        let ring = Item::Box { at: place, radius: 2.0, fill: faint(BLACK, 0.0), border: edge };
        scene.panels.push(panel(Part::Frame, place, vec![ring], vec![own_control(place)]));
        scene.video = Some(place.grown(-2.0));
    } else {
        scene.video = Some(contain(window, guest));
        scene.panels.push(own_panel(model, pen, place, true));
    }

    if model.chrome {
        scene.buttons = Some(row);
        let tall = (window.h - row.y + 134.0).max(220.0).min(window.h);
        let strip = Rect::new(0.0, window.h - tall, window.w, tall);
        stack.items.insert(0, Item::Shade(strip));
        if !model.microphone && card.is_none() {
            let text = Text::new(gettext("Your microphone is off."), WHITE);
            let (w, h) = pen.measure(&text);
            let lower = window.h - 130.0_f64.max(window.h - row.y + 14.0);
            let at = Rect::new(((window.w - w) / 2.0).round() - 12.0, lower - h - 12.0, w + 24.0, h + 12.0);
            stack.items.extend(badge(at, text));
        }
        scene.panels.push(panel(Part::Strip, strip, stack.items, stack.controls));
        scene.panels.push(lock(model, pen));
    } else if !model.microphone {
        let at = Rect::new(MARGIN, window.h - MARGIN - 44.0, 44.0, 44.0);
        let (fill, ink) = (mix(WHITE, pen.theme.error, 0.3), mix(BLACK, pen.theme.error, 0.55));
        let items = vec![
            Item::Box { at, radius: 22.0, fill, border: None },
            Item::Icon { at: at.grown(-10.0), path: icons::MIC_OFF, colour: ink },
        ];
        scene.panels.push(panel(Part::Sign, at, items, Vec::new()));
    }
    scene.panels.extend(live);
    notes(model, pen, window, scene);
    scene.panels.extend(card);
}

/// The colour of a sign on a dark ground.
fn tint(mood: Mood) -> Colour {
    rgb(match mood {
        Mood::Good => 0x5fd68b,
        Mood::Warn => 0xffc94d,
        Mood::Bad => 0xff8a80,
    })
}

/// The colour of a sign on the ground of the window, where the tones for a dark ground are too
/// weak: green, orange or the desktop's red, taken towards the text until it can be seen.
fn shade(theme: &Theme, mood: Mood) -> Colour {
    let colour = match mood {
        Mood::Good => rgb(0x27ae60),
        Mood::Warn => rgb(0xe08a00),
        Mood::Bad => theme.error,
    };
    visible(colour, theme.back, theme.text, 3.0)
}

fn sign(mood: Mood) -> &'static str {
    if mood == Mood::Good { icons::CHECK_CIRCLE } else { icons::WARNING }
}

/// What is wrong in one sentence, and the one thing which helps most, over the buttons.
fn trouble(model: &Model, pen: &Pen, window: Rect, buttons: f64, scene: &mut Scene) -> Option<Panel> {
    let rule = model.health.card()?;
    let wide = (pen.letter * 40.0).max(340.0).min(window.w - 56.0);
    let mut stack = Stack::new(pen, model, ((window.w - wide) / 2.0).round(), wide);
    let title = stack.plain(gettext(rule.title.as_str())).sized(1.3, 700);
    let line = pen.measure(&title.clone().cut(EllipsizeMode::End).within(wide, Align::Start)).1;
    let size = (pen.em * 1.6).round();
    let at = Rect::new(stack.x, ((line - size) / 2.0).round(), size, size);
    stack.items.push(Item::Icon { at, path: icons::WARNING, colour: shade(&pen.theme, Mood::Warn) });
    (stack.x, stack.w) = (at.x + size + 10.0, wide - size - 10.0);
    stack.text(title, Align::Start);
    (stack.x, stack.w) = (at.x, wide);
    if !rule.text.is_empty() {
        stack.space(6.0);
        stack.text(stack.plain(gettext(rule.text.as_str())), Align::Start);
    }
    stack.space(14.0);
    if let Some((_, word)) = health::remedy(rule) {
        let height = stack.button_size(&word).1 + 10.0;
        let at = Rect::new(stack.x, stack.y, wide, height);
        stack.button(Id::Remedy, at, &word, Look::Suggested, String::new());
        stack.space(height + 8.0);
    }
    stack.wide_button(Id::NotHelped, gettext("That did not help"));
    let tall = stack.y;
    scene.needs.1 = scene.needs.1.max(tall + 36.0 + 12.0 + 12.0 + window.h - buttons);
    let top = (buttons - 12.0 - 18.0 - tall).max(18.0).round();
    stack.shift(0.0, top);
    let body = Rect::new(at.x - 18.0, top - 18.0, wide + 36.0, tall + 36.0);
    Some(Panel { part: Part::Card, ..boxed(stack, body, 16.0) })
}

/// The values of the call over the picture, as many as there is room for above `end`.
fn live(model: &Model, pen: &Pen, window: Rect, end: f64) -> Option<Panel> {
    const CURVE: (f64, f64) = (80.0, 14.0);
    if !model.advanced {
        return None;
    }
    // Below the lock, also while that is hidden: nothing moves when the buttons go.
    let top = lock(model, pen).at;
    let (x, y) = (top.x, top.y + top.h + 8.0);
    let wide = (pen.letter * 46.0).max(340.0).min(window.w - 2.0 * x) - 24.0;
    let mut stack = Stack::new(pen, model, x + 12.0, wide);
    let (mood, title) = model.health.title();
    let size = (pen.em * 1.2).round();
    let title = Text::new(title, WHITE).sized(1.0, 700).within(wide - size - 8.0, Align::Start);
    let tall = pen.measure(&title).1;
    let at = Rect::new(stack.x, 0.0, size, size);
    stack.items.push(Item::Icon { at, path: sign(mood), colour: tint(mood) });
    stack.items.push(Item::Text { x: stack.x + size + 8.0, y: 0.0, text: title });
    stack.y = tall.max(size);
    let room = end - y - 20.0;
    let height = pen.measure(&Text::new("X", WHITE)).1 + 4.0;
    let rows = model.health.rows();
    let grey = rgb(0xc3c7ce);
    let name = |row: &health::Row| Text::new(row.name.clone(), grey);
    let names = rows.iter().map(|row| pen.measure(&name(row)).0).fold(0.0, f64::max) + 14.0;
    if !rows.is_empty() {
        stack.space(4.0);
    }
    for row in rows {
        if stack.y + height > room {
            break;
        }
        let middle = stack.y + height / 2.0;
        stack.line(stack.x, middle, name(&row));
        stack.line(stack.x + names, middle, Text::new(row.value, tint(row.mood)));
        let most = row.course.iter().copied().fold(1e-9, f64::max);
        let left = stack.x + wide - CURVE.0;
        let step = CURVE.0 / 29.0;
        let point = |(n, value): (usize, &f64)| {
            (left + n as f64 * step, middle + CURVE.1 / 2.0 - CURVE.1 * value / most)
        };
        let points: Vec<_> = row.course.iter().enumerate().map(point).collect();
        if points.len() > 1 {
            stack.items.push(Item::Line { points, width: 1.6, colour: tint(row.mood) });
        }
        stack.space(height);
    }
    // What was tried; that something is wrong is the title already.
    let last: Vec<_> = model.health.lines().rev().filter(|line| !line.end.is_empty()).take(2).collect();
    for line in last.into_iter().rev() {
        let (words, end) =
            (format!("{} {}", line.clock, line.words), Text::new(line.end.clone(), tint(line.mood)));
        if stack.y + height > room {
            break;
        }
        let middle = stack.y + height / 2.0;
        let most = wide - pen.measure(&end).0 - 8.0;
        let words = Text::new(words, WHITE).within(most, Align::Start).cut(EllipsizeMode::End);
        let used = stack.line(stack.x, middle, words);
        stack.line(stack.x + used.min(most) + 8.0, middle, end);
        stack.space(height);
    }
    let at = Rect::new(x, y, wide + 24.0, stack.y + 20.0);
    stack.shift(0.0, y + 10.0);
    stack.items.insert(0, Item::Box { at, radius: 10.0, fill: BADGE, border: None });
    Some(panel(Part::Live, at, stack.items, Vec::new()))
}

/// How every part of the call is doing, and what happened.
fn state(model: &Model, inner: &mut Stack) {
    let pen = inner.pen;
    let size = (pen.em * 1.1).round();
    let entry = |inner: &mut Stack, mood: Mood, words: String, weight: i32| {
        let text = inner.plain(words).sized(1.0, weight).within(inner.w - size - 8.0, Align::Start);
        let tall = pen.measure(&text).1;
        let at = Rect::new(inner.x, inner.y + 1.0, size, size);
        inner.items.push(Item::Icon { at, path: sign(mood), colour: shade(&pen.theme, mood) });
        inner.items.push(Item::Text { x: inner.x + size + 8.0, y: inner.y, text });
        inner.space(tall.max(size));
    };
    for (name, mood, word, facts) in model.health.parts(model.camera, model.microphone) {
        entry(inner, mood, format!("{name}: {word}"), 600);
        if !facts.is_empty() {
            let mut text = inner.plain(facts).within(inner.w - size - 8.0, Align::Start);
            text.colour = inner.dimmed();
            let tall = pen.measure(&text).1;
            inner.items.push(Item::Text { x: inner.x + size + 8.0, y: inner.y, text });
            inner.space(tall);
        }
        inner.space(8.0);
    }
    inner.space(6.0);
    inner.text(inner.plain(gettext("What happened")).sized(1.0, 700), Align::Start);
    inner.space(6.0);
    let before = inner.y;
    for line in model.health.lines() {
        let end = if line.end.is_empty() { String::new() } else { format!(": {}", line.end) };
        entry(inner, line.mood, format!("{} {}{end}", line.clock, line.words), 400);
        inner.space(4.0);
    }
    if inner.y == before {
        inner.text(inner.plain(gettext("Nothing has happened so far.")), Align::Start);
    }
    inner.space(14.0);
    inner.text(inner.plain(gettext("Report a problem")).sized(1.0, 700), Align::Start);
    inner.space(4.0);
    let what = gettext(
        "The report holds these lines and the values of the last ten minutes, but no link, key, check code, address, name, picture or sound. Copy it and send it to whoever helps you. Amsel sends nothing.",
    );
    inner.text(inner.plain(what), Align::Start);
}

fn badge(at: Rect, text: Text) -> [Item; 2] {
    let words = Item::Text { x: at.x + 12.0, y: at.y + 6.0, text };
    [Item::Box { at, radius: 10.0, fill: BADGE, border: None }, words]
}

/// The lock with the word “Check” until the digits were compared, and how long the call lasts.
/// Until then it is a rose button.
fn lock(model: &Model, pen: &Pen) -> Panel {
    let seconds = model.accepted.map_or(0, |at| at.elapsed().as_secs());
    let time = Text::new(minutes(seconds), WHITE);
    let word = Text::new(gettext("Check"), WHITE);
    let ((time_w, h), (word_w, _)) = (pen.measure(&time), pen.measure(&word));
    let time_w = time_w.max(pen.measure(&Text::new("00:00", WHITE)).0);
    let inside = 18.0 + if model.checked { 0.0 } else { 6.0 + word_w };
    let tall = h.max(18.0) + 12.0;
    let button = Rect::new(18.0, 18.0, inside + 24.0, tall);
    let at = Rect::new(12.0, 12.0, button.w + time_w + 26.0, tall + 12.0);
    let mut stack = Stack::new(pen, model, at.x, at.w);
    stack.items.push(Item::Box { at, radius: at.h / 2.0, fill: BADGE, border: None });
    let hover = model.hover == Some(Id::Lock);
    if model.focus_visible && model.focus == Some(Id::Lock) {
        // The badge is dark whatever the desktop, so a dark accent is brightened.
        let ring = Some((2.0, visible(pen.theme.accent, INK, WHITE, 3.0)));
        let around = button.grown(4.0);
        stack.items.push(Item::Box {
            at: around,
            radius: around.h / 2.0,
            fill: faint(BLACK, 0.0),
            border: ring,
        });
    }
    let (ground, border, ink) = match model.checked {
        true => (faint(WHITE, if hover { 0.16 } else { 0.0 }), None, WHITE),
        false => {
            let fill = if hover { mix(ROSE, WHITE, 0.35) } else { ROSE };
            (fill, pen.theme.light().then_some((1.5, INK)), INK)
        }
    };
    stack.items.push(Item::Box { at: button, radius: button.h / 2.0, fill: ground, border });
    let middle = button.middle().1;
    let sign = Rect::new(button.x + 12.0, middle - 9.0, 18.0, 18.0);
    stack.items.push(Item::Icon { at: sign, path: icons::LOCK, colour: ink });
    if !model.checked {
        stack.line(sign.x + 24.0, middle, Text { colour: ink, ..word });
    }
    stack.line(button.x + button.w + 8.0, middle, time);
    // True for every call, since there is none without it; see docs/development/post-quantum.md.
    // Translators: {} is six digits.
    let safe = gettext("Encrypted from end to end, also against future quantum computers. Check code {}");
    let tip = format!("{}\n{}", gettext("Compare the check code (F2)"), fill(safe, &[&halves(&model.code)]));
    stack.control(Id::Lock, button, true, tip);
    panel(Part::Badge, at, stack.items, stack.controls)
}

/// Messages below each other at the upper edge, and in the middle that there is no picture yet.
fn notes(model: &Model, pen: &Pen, window: Rect, scene: &mut Scene) {
    // A sign with its colour before the words, or the words alone.
    let mut lines: Vec<(Option<(&str, Colour)>, String)> = Vec::new();
    if let Some((mood, words)) = &model.toast {
        lines.push((mood.map(|mood| (sign(mood), tint(mood))), words.clone()));
    } else if model.peek {
        lines.push((None, gettext("Move the pointer for the buttons")));
    }
    // Stays as long as it is true: silence or a black picture is then no fault.
    if !model.theirs.microphone {
        lines.push((Some((icons::MIC_OFF, WHITE)), gettext("The other side’s microphone is off.")));
    }
    if !model.theirs.camera {
        lines.push((Some((icons::VIDEOCAM_OFF, WHITE)), gettext("The other side’s camera is off.")));
    }
    let mut add = |words| lines.push((None, words));
    // A card says it already.
    if model.interrupted && model.health.card().is_none_or(|rule| rule.id != "interrupted") {
        add(gettext("The connection is interrupted. Waiting up to 30 seconds for your guest."));
    }
    if model.dim_light {
        add(gettext("Little light. With more light your picture gets better."));
    }
    if !model.picture {
        add(gettext("Waiting for the picture…"));
    }
    if lines.is_empty() {
        return;
    }
    // Beside the lock, not over it.
    let beside = scene.panel(Part::Badge).map_or(20.0, |lock| lock.at.x + lock.at.w + 12.0);
    let widest = (pen.letter * 56.0).min(window.w - 2.0 * beside - 24.0).max(160.0);
    let mut items = Vec::new();
    let (mut y, mut left) = (12.0, window.w / 2.0);
    let last = lines.len() - 1;
    for (n, (icon, line)) in lines.into_iter().enumerate() {
        let mut text = Text::new(line, WHITE).within(widest, Align::Middle);
        let beside = if icon.is_some() { 26.0 } else { 0.0 };
        let (w, h) = pen.measure(&text);
        text.width = Some(w);
        let at = Rect::new(((window.w - w - beside) / 2.0).round() - 12.0, y, w + beside + 24.0, h + 12.0);
        left = left.min(at.x);
        let [ground, mut words] = badge(at, text);
        words.shift(beside, 0.0);
        items.extend([ground, words]);
        if let Some((path, colour)) = icon {
            let at = Rect::new(at.x + 12.0, (at.y + at.h / 2.0 - 9.0).round(), 18.0, 18.0);
            items.push(Item::Icon { at, path, colour });
        }
        y += at.h + if n == last { 0.0 } else { 8.0 };
    }
    let at = Rect::new(left, 12.0, window.w - 2.0 * left, y - 12.0);
    scene.panels.push(panel(Part::Notes, at, items, Vec::new()));
}

/// Room around a card for its shadow.
const SHADOW: f64 = 32.0;

/// A box over the window with what is in the stack, which starts at its upper left corner.
fn boxed(mut stack: Stack, body: Rect, radius: f64) -> Panel {
    let theme = &stack.pen.theme;
    let edge = Some((1.0, mix(theme.back, theme.border, 0.8)));
    let ground =
        [Item::Shadow { at: body, radius }, Item::Box { at: body, radius, fill: theme.back, border: edge }];
    stack.items.splice(0..0, ground);
    let mut card = panel(Part::Popup, body.grown(SHADOW), stack.items, stack.controls);
    card.body = body;
    card
}

/// Shows only as much of a stack as there is room for. Gives how far it can be scrolled.
fn scrolled(stack: &mut Stack, inner: Stack, at: Rect, scroll: f64) -> f64 {
    let most = (inner.y - at.h).max(0.0);
    let scroll = scroll.clamp(0.0, most).round();
    let mut inner = inner;
    let tall = inner.y;
    inner.shift(0.0, at.y - scroll);
    inner.controls.retain(|c| c.at.y + c.at.h > at.y + 2.0 && c.at.y < at.y + at.h - 2.0);
    stack.items.push(Item::Clip(at.grown(4.0)));
    stack.items.append(&mut inner.items);
    stack.items.push(Item::Unclip);
    stack.controls.append(&mut inner.controls);
    if most > 0.0 {
        let length = (at.h * at.h / tall).max(24.0);
        let y = at.y + (at.h - length) * scroll / most;
        let bar = Rect::new(at.x + at.w + 6.0, y, 6.0, length);
        let fill = faint(stack.pen.theme.text, 0.4);
        stack.items.push(Item::Box { at: bar, radius: 3.0, fill, border: None });
    }
    most
}

/// A step of the introduction.
fn card(model: &Model, pen: &Pen, window: Rect, scene: &mut Scene) {
    let count = fill(gettext("{} of {}"), &[&model.step.to_string(), &STEPS.to_string()]);
    let mut buttons = Vec::new();
    let mut add = |to, go, word, look| buttons.push((Id::Step(to, go), word, look, String::new()));
    if model.step < STEPS {
        add(0, Go::Skip, gettext("Skip"), Look::Plain);
    }
    if model.step > 1 {
        add(model.step - 1, Go::Back, gettext("Back"), Look::Plain);
    }
    match model.step < STEPS {
        true => add(model.step + 1, Go::Next, gettext("Next"), Look::Suggested),
        false => add(0, Go::Next, gettext("Done"), Look::Suggested),
    }
    let probe = Stack::new(pen, model, 0.0, 0.0);
    let foot = buttons.iter().map(|b| probe.button_size(&b.1).0 + 8.0).sum::<f64>()
        + pen.measure(&probe.plain(count.clone())).0
        + 12.0;
    let wide = (pen.letter * 42.0).max(foot).max(340.0).min(window.w - 56.0);
    let mut stack = Stack::new(pen, model, ((window.w - wide) / 2.0).round(), wide);
    let (title, words, shown) = sheet::step(model.step);
    stack.text(stack.title(title), Align::Start);
    stack.space(8.0);
    stack.text(stack.plain(words), Align::Start);
    if !shown.is_empty() {
        stack.space(12.0);
        for (n, path) in shown.iter().enumerate() {
            let at = Rect::new(stack.x + n as f64 * 48.0, stack.y, 28.0, 28.0);
            stack.items.push(Item::Icon { at, path, colour: pen.theme.text });
        }
        stack.space(28.0);
    }
    stack.space(16.0);
    let middle = stack.y + stack.button_size("X").1 / 2.0;
    let mut text = stack.plain(count);
    text.colour = stack.dimmed();
    stack.line(stack.x, middle, text);
    stack.buttons(buttons, 8.0, Align::End);
    let tall = stack.y;
    let top = (window.h - 40.0 - 20.0 - tall).max(24.0).round();
    scene.needs.1 = scene.needs.1.max(tall + 84.0);
    stack.shift(0.0, top);
    let body = Rect::new(stack.x - 20.0, top - 20.0, wide + 40.0, tall + 40.0);
    scene.panels.push(boxed(stack, body, 14.0));
}

/// The check code or the help. The call goes on behind it.
fn open_sheet(model: &Model, pen: &Pen, window: Rect, which: Sheet, scene: &mut Scene) {
    let wide = (pen.letter * 48.0).max(440.0).min(window.w - 64.0);
    let mut stack = Stack::new(pen, model, ((window.w - wide) / 2.0).round(), wide);
    let (top, tall) = match which {
        Sheet::Page => {
            let Some(guest) = &model.guest else { return };
            stack.text(stack.title(gettext("Guest page")), Align::Start);
            stack.space(12.0);
            let how = gettext(
                "Your guest's browser opens this page from the link. Change it only if you put a copy of the page on a server of your own.",
            );
            stack.text(stack.plain(how), Align::Start);
            stack.space(12.0);
            stack.entry(Id::PageAddress, &guest.field);
            if let Some(problem) = &guest.problem {
                stack.space(8.0);
                let mut words = stack.plain(problem.clone());
                words.colour = pen.theme.error;
                stack.text(words, Align::Start);
            }
            stack.space(16.0);
            let buttons = vec![
                (Id::PageDefault, gettext("Restore default"), Look::Plain, String::new()),
                (Id::CloseSheet, gettext("Cancel"), Look::Plain, String::new()),
                (Id::PageSave, gettext("Save"), Look::Suggested, String::new()),
            ];
            stack.buttons(buttons, 8.0, Align::End);
            let tall = stack.y;
            let top = ((window.h - tall) / 2.0).round().max(24.0);
            scene.needs.1 = scene.needs.1.max(tall + 48.0);
            stack.shift(0.0, top);
            (top, tall)
        }
        Sheet::Code => {
            stack.text(stack.title(gettext("Check code")), Align::Start);
            stack.space(12.0);
            let mut digits = stack.plain(halves(&model.code)).sized(2.0, 600);
            digits.mono = true;
            stack.text(digits, Align::Middle);
            stack.space(12.0);
            let how = gettext(
                "Read the digits to each other. If they are the same on both sides, nobody listens in on the way. If they differ, hang up.",
            );
            stack.text(stack.plain(how), Align::Start);
            stack.space(12.0);
            let word = gettext("Checked, the digits match");
            let height = stack.button_size(&word).1;
            let at = Rect::new(stack.x, stack.y, stack.w, height);
            stack.button(Id::Checked, at, &word, Look::Suggested, String::new());
            stack.space(height + 12.0);
            stack.buttons(vec![close(Id::CloseSheet)], 0.0, Align::End);
            let tall = stack.y;
            let top = ((window.h - tall) / 2.0).round().max(24.0);
            scene.needs.1 = scene.needs.1.max(tall + 48.0);
            stack.shift(0.0, top);
            (top, tall)
        }
        Sheet::Help | Sheet::State => {
            let top = 44.0;
            stack.y = top;
            let help = which == Sheet::Help;
            let title = if help { gettext("Help") } else { gettext("How the call is doing") };
            stack.text(stack.title(title), Align::Start);
            stack.space(12.0);
            let mut inner = Stack::new(pen, model, stack.x, wide - 14.0);
            if !help {
                state(model, &mut inner);
            }
            for (n, (heading, body)) in sheet::help().into_iter().enumerate().filter(|_| help) {
                inner.space(if n == 0 { 0.0 } else { 14.0 });
                inner.text(inner.plain(heading).sized(1.0, 700), Align::Start);
                inner.space(4.0);
                inner.text(inner.plain(body), Align::Start);
            }
            let height = stack.button_size("X").1;
            let room = Rect::new(stack.x, stack.y, wide - 14.0, window.h - top - height - 12.0 - stack.y);
            let room = Rect { h: room.h.max(40.0), ..room };
            scene.scroll[0] = scrolled(&mut stack, inner, room, model.scroll[0]);
            stack.y = room.y + room.h + 12.0;
            let mut buttons = vec![close(Id::CloseSheet)];
            // Alone it is the one which matters.
            if help {
                buttons[0].2 = Look::Suggested;
            } else {
                let word = if model.copied { gettext("Copied") } else { gettext("Copy the report") };
                buttons.insert(0, (Id::Report, word, Look::Suggested, String::new()));
            }
            stack.buttons(buttons, 8.0, Align::End);
            (top, stack.y - top)
        }
    };
    let body = Rect::new(stack.x - 20.0, top - 20.0, wide + 40.0, tall + 40.0);
    scene.panels.push(boxed(stack, body, 14.0));
}

/// What a list offers, which line counts now, and whether there is anything to choose.
pub fn choices(model: &Model, list: Id) -> (Vec<String>, usize, bool) {
    if list == Id::Kind {
        let now = model.servers.as_ref().map_or(0, |page| page.kind);
        return (crate::relaywindow::KINDS.map(crate::relaywindow::title).to_vec(), now, true);
    }
    if list == Id::MenuCamera {
        if model.cameras.is_empty() {
            // An empty list would say nothing.
            let instead = match model.offers_camera {
                true => gettext("Default of the system"),
                false => gettext("No camera was found."),
            };
            return (vec![instead], 0, false);
        }
        return (model.cameras.clone(), model.chosen, true);
    }
    if list == Id::MenuView {
        return (vec![gettext("Standard"), gettext("Advanced")], usize::from(model.advanced), true);
    }
    let (devices, node) = match list {
        Id::MenuSpeaker => (&model.speakers, &model.speaker_node),
        _ => (&model.microphones, &model.microphone_node),
    };
    let mut names = vec![gettext("Default of the system")];
    names.extend(devices.iter().map(|device| device.name.clone()));
    let at = node.as_ref().and_then(|node| devices.iter().position(|device| device.node == *node));
    (names, at.map_or(0, |at| at + 1), true)
}

/// What lies under “More”.
fn menu(model: &Model, pen: &Pen, window: Rect, scene: &mut Scene) {
    let wide = 360.0_f64.max(pen.em * 26.0).min(window.w - 40.0);
    let more = scene.control(Id::More).map_or(window, |more| more.at);
    let left = (more.middle().0 - wide / 2.0).clamp(20.0, (window.w - 20.0 - wide).max(20.0)).round();
    let mut inner = Stack::new(pen, model, left, wide);
    let rows = [
        (gettext("Check code"), None),
        (gettext("Camera"), Some(Id::MenuCamera)),
        (gettext("Microphone"), Some(Id::MenuMicrophone)),
        (gettext("Speaker"), Some(Id::MenuSpeaker)),
        // Translators: how much of the call is shown, standard or advanced.
        (gettext("View"), Some(Id::MenuView)),
    ];
    let connection = gettext("Connection");
    let titles = rows.iter().map(|(name, _)| name).chain([&connection]);
    let names = titles.map(|name| pen.measure(&inner.plain(name.clone())).0).fold(0.0, f64::max);
    let height = inner.button_size("X").1;
    for (name, id) in rows {
        let middle = inner.y + height / 2.0;
        let own = pen.measure(&inner.plain(name.clone())).0;
        inner.line(left + names - own, middle, inner.plain(name));
        let at = Rect::new(left + names + 12.0, inner.y, wide - names - 12.0, height);
        match id {
            None => drop(inner.line(at.x, middle, inner.plain(halves(&model.code)))),
            Some(id) => {
                let (values, now, enabled) = choices(model, id);
                inner.field(id, at, &values[now.min(values.len() - 1)], enabled);
            }
        }
        inner.space(height + 8.0);
        if id.is_none() {
            // Two sentences beside their name, which stands at the first line.
            let own = pen.measure(&inner.plain(connection.clone())).0;
            let (x, y) = (left + names - own, inner.y);
            inner.items.push(Item::Text { x, y, text: inner.plain(connection.clone()) });
            let way = inner.plain(model.way.clone().unwrap_or_else(|| "…".into()));
            let way = way.within(at.w, Align::Start);
            let tall = pen.measure(&way).1;
            inner.items.push(Item::Text { x: at.x, y, text: way });
            inner.space(tall + 12.0);
        }
    }
    inner.checkbox(Id::Noise, model.remove_noise, gettext("Remove background noise"));
    inner.space(4.0);
    inner.checkbox(Id::Always, model.always, gettext("Always show the buttons"));
    inner.space(4.0);
    inner.checkbox(Id::Hint, model.hint, gettext("Show a hint when the buttons go"));
    for (id, word) in [
        (Id::State, gettext("How the call is doing (I)")),
        (Id::Help, gettext("Help (H)")),
        (Id::FullScreen, gettext("Full screen (F11)")),
        (Id::Introduce, gettext("Introduction (F1)")),
    ] {
        inner.space(8.0);
        inner.wide_button(id, word);
    }
    let tall = inner.y.min(window.h - 40.0);
    let top = (more.y - 12.0 - 12.0 - tall).max(20.0).round();
    let mut stack = Stack::new(pen, model, left, wide);
    scene.scroll[0] = scrolled(&mut stack, inner, Rect::new(left, top, wide, tall), model.scroll[0]);
    let body = Rect::new(left - 12.0, top - 12.0, wide + 24.0, tall + 24.0);
    let field = model.list.and_then(|id| stack.controls.iter().find(|c| c.id == id).cloned());
    scene.panels.push(boxed(stack, body, 6.0));
    if let Some(field) = field {
        list(model, pen, window, &field, scene);
    }
}

/// The open list of a field, over it so that the current line lies where the field is.
fn list(model: &Model, pen: &Pen, window: Rect, field: &Control, scene: &mut Scene) {
    let (names, now, _) = choices(model, field.id);
    let (x, wide) = (field.at.x + 4.0, field.at.w - 8.0);
    let height = field.at.h;
    let mut inner = Stack::new(pen, model, x, wide);
    for (n, name) in names.iter().enumerate() {
        let (id, at) = (Id::Choice(n), Rect::new(x, inner.y, wide, height));
        if model.hover == Some(id) || model.focus == Some(id) {
            let fill = mix(pen.theme.base, pen.theme.accent, 0.35);
            inner.items.push(Item::Box { at, radius: 4.0, fill, border: None });
        }
        let weight = if n == now { 700 } else { 400 };
        let text = inner.plain(name.clone()).sized(1.0, weight);
        let text = text.within(wide - 14.0, Align::Start).cut(EllipsizeMode::End);
        inner.line(x + 6.0, at.middle().1, text);
        inner.control(id, at, true, String::new());
        inner.space(height);
    }
    let tall = inner.y.min(window.h - 32.0);
    let top = (field.at.y - now as f64 * height).min(window.h - 16.0 - tall).max(16.0).round();
    let mut stack = Stack::new(pen, model, x, wide);
    let room = Rect::new(x, top, wide - 8.0, tall);
    scene.scroll[1] = scrolled(&mut stack, inner, room, model.scroll[1]);
    let body = Rect::new(x - 4.0, top - 4.0, wide + 8.0, tall + 8.0);
    let mut open = boxed(stack, body, 6.0);
    open.part = Part::List;
    scene.panels.push(open);
}

/// What the control under the pointer does.
fn tip(model: &Model, pen: &Pen, window: Rect, scene: &mut Scene) {
    let Some(control) = model.tip.and_then(|id| scene.control(id)).filter(|c| !c.tip.is_empty()) else {
        return;
    };
    let mut text = Text::new(control.tip.clone(), pen.theme.text).within(pen.letter * 44.0, Align::Start);
    let (w, h) = pen.measure(&text);
    text.width = Some(w);
    let (w, h) = (w + 16.0, h + 12.0);
    let below = control.at.y + control.at.h + 8.0;
    // Below the words of a round button there is no room at the lower edge.
    let y = if below + h + 8.0 < window.h - 60.0 { below } else { control.at.y - h - 10.0 };
    let x = (control.at.middle().0 - w / 2.0).clamp(4.0, (window.w - w - 4.0).max(4.0));
    let at = Rect::new(x.round(), y.max(4.0).round(), w, h);
    let border = Some((1.0, pen.theme.border));
    let items = vec![
        Item::Box { at, radius: 5.0, fill: pen.theme.back, border },
        Item::Text { x: at.x + 8.0, y: at.y + 6.0, text },
    ];
    scene.panels.push(panel(Part::Tip, at, items, Vec::new()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{Theme, contrast};

    fn model(view: View) -> Model {
        Model {
            view,
            url: "http://localhost/#x".into(),
            copied: false,
            code: "123456".into(),
            checked: false,
            microphone: false,
            camera: true,
            offers_camera: true,
            own_picture: true,
            cameras: Vec::new(),
            chosen: 0,
            microphones: Vec::new(),
            speakers: Vec::new(),
            microphone_node: None,
            speaker_node: None,
            accepted: None,
            picture: true,
            video: Some((720, 1280)),
            interrupted: false,
            theirs: Devices::default(),
            toast: None,
            health: Health::default(),
            advanced: false,
            dim_light: false,
            swapped: false,
            corner: 3,
            remove_noise: true,
            always: false,
            hint: true,
            chrome: true,
            peek: false,
            menu: false,
            list: None,
            sheet: None,
            step: 0,
            focus: None,
            focus_visible: false,
            hover: None,
            pressed: None,
            tip: None,
            scroll: [0.0; 2],
            reason: "The connection was lost.".into(),
            duration: None,
            error: "Another program uses this port.".into(),
            told: Vec::new(),
            offers_servers: true,
            way: None,
            expired: false,
            servers: None,
            guest: None,
            firewall: None,
            firewall_later: false,
        }
    }

    #[test]
    fn every_button_is_within_the_least_window_also_with_large_letters() {
        for font in [
            "Sans 10",
            "Sans 20",
            "Atkinson Hyperlegible,Sans 10",
            "Atkinson Hyperlegible,Sans 20",
            "OpenDyslexic,Sans 10",
            "OpenDyslexic,Sans 20",
        ] {
            let pen = Pen::new(Theme { font: font.into(), ..Theme::default() });
            for view in [View::Wait, View::Ring, View::Call, View::Ended, View::Error] {
                let mut model = model(view);
                for open in 0..9 {
                    model.step = open.clamp(4, 7) - 4;
                    model.health = match open {
                        0 | 1 => crate::health::tests::ill(&["loss"]),
                        4 => crate::health::tests::ill(&["microphone-silent", "delay"]),
                        5 => crate::health::tests::ill(&["keys-refused"]),
                        _ => Health::default(),
                    };
                    model.firewall = (open < 2).then_some(Firewall::Ask { sure: true });
                    model.advanced = open % 2 == 0;
                    model.menu = open == 1 && matches!(view, View::Ring | View::Call);
                    model.sheet = match open {
                        2 => Some(Sheet::Code),
                        3 => Some(Sheet::Help),
                        8 => Some(Sheet::State),
                        _ => None,
                    };
                    let needs = scene(&model, &pen, (480, 360)).needs;
                    let size = (needs.0.ceil().max(480.0), needs.1.ceil().max(360.0));
                    let window = Rect::new(-0.5, -0.5, size.0 + 1.0, size.1 + 1.0);
                    let scene = scene(&model, &pen, (size.0 as i32, size.1 as i32));
                    let top = scene.panels.last().expect("something is shown");
                    let scrolls = scene.scroll[0] > 0.0;
                    for control in scene.panels.iter().flat_map(|p| &p.controls) {
                        let (at, end) =
                            (control.at, (control.at.x + control.at.w, control.at.y + control.at.h));
                        let inside = window.contains((at.x, at.y)) && window.contains(end);
                        let below = scrolls && top.controls.contains(control);
                        assert!(
                            inside || below,
                            "{:?} in {view:?}, {font}, {open}: {at:?} of {size:?}",
                            control.id
                        );
                    }
                }
            }
        }
    }

    /// The terminal is not seen by whoever starts the program from the menu.
    #[test]
    fn a_server_which_cannot_help_is_told_while_waiting() {
        let mut model = model(View::Wait);
        let pen = Pen::new(crate::theme::Theme::default());
        assert!(scene(&model, &pen, (960, 640)).control(Id::ShowServers).is_none());
        model.told = vec!["The keyring does not give out the key for turn.example.org.".into()];
        let scene = scene(&model, &pen, (960, 640));
        assert!(scene.control(Id::ShowServers).is_some());
        let told = |item: &Item| matches!(item, Item::Text { text, .. } if text.words == model.told[0]);
        assert!(scene.panels[0].items.iter().any(told));
    }

    /// The question about the firewall is answered here, and comes back only when it matters.
    #[test]
    fn the_firewall_is_asked_about_once() {
        let pen = Pen::new(crate::theme::Theme::default());
        let mut model = model(View::Wait);
        let asked = |model: &Model| {
            let reachable = scene(model, &pen, (960, 640)).reachable();
            (reachable.contains(&Id::AllowFirewall), reachable.contains(&Id::NotNow))
        };
        assert_eq!(asked(&model), (false, false));
        for (state, expected) in [
            (Firewall::Ask { sure: true }, (true, true)),
            (Firewall::Ask { sure: false }, (true, true)),
            (Firewall::Asked, (false, false)),
            (Firewall::Failed, (true, false)),
            (Firewall::Done, (false, false)),
            (Firewall::Tell("“amsel firewall allow” lets them in.".into()), (false, false)),
        ] {
            model.firewall = Some(state.clone());
            assert_eq!(asked(&model), expected, "{state:?}");
            for dark in [false, true] {
                let Some(folder) = std::env::var_os("AMSEL_SHOTS") else { continue };
                let pen = Pen::new(Theme::breeze(dark));
                let state = format!("{state:?}").to_lowercase();
                let name: String = state.chars().take_while(char::is_ascii_alphabetic).collect();
                let path = std::path::Path::new(&folder)
                    .join(format!("firewall-{name}-{}.png", if dark { "dark" } else { "light" }));
                crate::paint::picture(&pen, &scene(&model, &pen, (960, 640)).panels, (960, 640), &path);
            }
        }
        (model.firewall, model.firewall_later) = (Some(Firewall::Ask { sure: true }), true);
        assert_eq!(asked(&model), (false, false), "put away for good");
        model.health = crate::health::tests::ill(&["nobody-heard"]);
        assert_eq!(asked(&model), (true, true), "nothing arrives, so it is asked again");
    }

    /// A server helps when nothing arrives, not when the keys of a guest were wrong.
    #[test]
    fn a_guest_who_cannot_get_in_leads_to_the_servers() {
        let pen = Pen::new(crate::theme::Theme::default());
        for (id, offered) in
            [("nobody-heard", true), ("vpn-closed", true), ("vpn-unheard", true), ("keys-refused", false)]
        {
            let mut model = model(View::Wait);
            model.health = crate::health::tests::ill(&[id]);
            let scene = scene(&model, &pen, (960, 640));
            assert_eq!(scene.reachable().contains(&Id::ShowServers), offered, "{id}");
        }
    }

    /// What does not fit is reached by scrolling, and nothing of it is lost for the keyboard.
    #[test]
    fn the_page_for_servers_works_in_a_low_window_and_for_every_kind() {
        let row = || servers::Row {
            name: "a-long-name-of-a-server.example.org".into(),
            kind: "TURN server".into(),
            works: Some(false),
            detail: "It does not answer. Check whether it runs.".into(),
        };
        for dpi in [96.0, 192.0] {
            let pen = Pen::new(crate::theme::Theme { dpi, ..Default::default() });
            for kind in 0..4 {
                let mut model = model(View::Servers);
                model.servers = Some(servers::Page { rows: vec![row(), row()], kind, ..Default::default() });
                model.scroll[0] = f64::MAX / 2.0;
                let scene = scene(&model, &pen, (480, 360));
                let secret = [Id::Key, Id::Peek].into_iter().filter(|_| kind < 2);
                let first = [Id::Take(0), Id::Take(1), Id::Again, Id::Kind, Id::Name].into_iter();
                let order: Vec<Id> = first.chain(secret).chain([Id::Add, Id::Only]).collect();
                assert_eq!(scene.reachable(), order);
                assert!(scene.scroll[0] > 0.0);
                let last = scene.control(Id::Only).unwrap().at;
                assert!(last.y + last.h <= 360.0, "{last:?}");
                for control in &scene.panels[0].controls {
                    let at = control.at;
                    assert!(at.x >= 0.0 && at.x + at.w <= 480.0, "{control:?}");
                }
            }
        }
    }

    #[test]
    fn a_guest_turned_away_for_its_keys_shows_while_waiting() {
        for dark in [false, true] {
            let pen = Pen::new(Theme::breeze(dark));
            let mut model = model(View::Wait);
            let signs = |model: &Model| {
                let scene = scene(model, &pen, (960, 640));
                let items = scene.panels.iter().flat_map(|p| &p.items);
                items.filter(|i| matches!(i, Item::Icon { path, .. } if *path == icons::WARNING)).count()
            };
            assert_eq!(signs(&model), 0);
            model.health = crate::health::tests::ill(&["keys-refused"]);
            assert_eq!(signs(&model), 1, "the refused guest is told with a sign");
            if let Some(folder) = std::env::var_os("AMSEL_SHOTS") {
                let side = if dark { "dark" } else { "light" };
                let path = std::path::Path::new(&folder).join(format!("refused-{side}.png"));
                crate::paint::picture(&pen, &scene(&model, &pen, (960, 640)).panels, (960, 640), &path);
            }
        }
    }

    /// Put together while it runs, so that nothing here looks like a secret.
    #[test]
    fn a_screen_reader_hears_neither_a_typed_key_nor_the_secret_of_a_link() {
        let pen = Pen::new(crate::theme::Theme::default());
        let secret = ["made", "up"].concat().repeat(20);
        let told = |model: &Model| {
            let shown = tree::shown(&scene(model, &pen, (480, 360)), model, "Amsel");
            let nodes = shown.nodes.iter().map(|n| format!("{} {} {}", n.name, n.help, n.value));
            nodes.collect::<Vec<_>>().join("\n")
        };
        for peek in [false, true] {
            let mut model = model(View::Servers);
            let mut page = servers::Page { peek, ..Default::default() };
            page.key.put(&secret);
            model.servers = Some(page);
            model.focus = Some(Id::Key);
            let all = told(&model);
            assert!(all.contains("Key"), "{all}");
            assert!(!all.contains("madeup") && !all.contains('•'), "{all}");
        }
        let mut model = model(View::Wait);
        model.url = format!("https://example.org/#{secret}");
        let all = told(&model);
        assert!(all.contains("example.org") && !all.contains("madeup"), "{all}");
    }

    /// The guest page is changed in a sheet of the waiting window, where nothing else decides it.
    #[test]
    fn the_guest_page_is_changed_before_a_call() {
        use amsel_core::link::PAGE;
        for dark in [false, true] {
            let pen = Pen::new(Theme::breeze(dark));
            let shot = |model: &Model, name: &str, size: (i32, i32)| {
                if let Some(folder) = std::env::var_os("AMSEL_SHOTS") {
                    let side = if dark { "dark" } else { "light" };
                    let path = std::path::Path::new(&folder).join(format!("page-{name}-{side}.png"));
                    crate::paint::picture(&pen, &scene(model, &pen, size).panels, size, &path);
                }
            };
            let mut model = model(View::Wait);
            model.url = format!("{PAGE}#x");
            assert!(scene(&model, &pen, (960, 640)).control(Id::ChangePage).is_none(), "given otherwise");
            model.guest = Some(Guest::default());
            assert!(scene(&model, &pen, (480, 360)).reachable().contains(&Id::ChangePage));
            shot(&model, "wait", (960, 640));
            model.sheet = Some(Sheet::Page);
            model.focus = Some(Id::PageAddress);
            model.guest.as_mut().unwrap().field.put(PAGE);
            let small = scene(&model, &pen, (480, 360));
            assert_eq!(small.reachable(), [Id::PageAddress, Id::PageDefault, Id::CloseSheet, Id::PageSave]);
            assert!(small.needs.1 <= 360.0, "{}", small.needs.1);
            shot(&model, "sheet", (960, 640));
            shot(&model, "sheet-small", (480, 360));
            let guest = model.guest.as_mut().unwrap();
            guest.field = Default::default();
            guest.field.put("example.org");
            guest.problem =
                Some("The address needs to begin with https:// and have no “#” or spaces.".into());
            shot(&model, "sheet-wrong", (480, 360));
            assert!(scene(&model, &pen, (480, 360)).needs.1 <= 360.0, "with the reason as well");
        }
    }

    /// A picture for a look at it: where AMSEL_SHOTS names a folder.
    #[test]
    fn a_card_lies_over_nothing_that_is_needed() {
        for (name, advanced, ids, size) in [
            ("card", false, &["microphone-silent"][..], (960, 640)),
            ("card-small", false, &["interrupted"], (480, 480)),
            ("advanced", true, &[], (960, 640)),
            ("advanced-card", true, &["loss"], (960, 640)),
            ("advanced-small", true, &["delay"], (480, 480)),
            ("state", false, &["loss", "delay"], (960, 640)),
        ] {
            for dark in [false, true] {
                let pen = Pen::new(Theme::breeze(dark));
                let mut model = model(View::Call);
                (model.microphone, model.advanced) = (true, advanced);
                model.health = crate::health::tests::ill(ids);
                model.sheet = (name == "state").then_some(Sheet::State);
                let scene = scene(&model, &pen, size);
                let own = scene.panel(Part::Own).expect("the own picture").at;
                if let Some(card) = scene.panel(Part::Card) {
                    assert!(!card.body.meets(&own), "{name}: the own picture stays visible");
                    assert!(
                        !card.body.meets(&scene.buttons.expect("the buttons")),
                        "{name}: so do the buttons"
                    );
                    if let Some(live) = scene.panel(Part::Live) {
                        assert!(!card.body.meets(&live.at), "{name}: and the values");
                    }
                }
                assert_eq!(scene.panel(Part::Live).is_some(), advanced);
                if let Some(folder) = std::env::var_os("AMSEL_SHOTS") {
                    let side = if dark { "dark" } else { "light" };
                    let path = std::path::Path::new(&folder).join(format!("{name}-{side}.png"));
                    crate::paint::picture(&pen, &scene.panels, size, &path);
                }
            }
        }
    }

    /// What the other side has switched off is said over the picture, also without the buttons.
    #[test]
    fn what_the_other_side_has_off_is_said() {
        for (name, size) in [("theirs", (960, 640)), ("theirs-small", (480, 480))] {
            for chrome in [true, false] {
                let pen = Pen::new(Theme::breeze(true));
                let mut model = model(View::Call);
                model.chrome = chrome;
                let icons = |model: &Model| {
                    let scene = scene(model, &pen, size);
                    let items = scene.panel(Part::Notes).map(|note| {
                        note.items.iter().filter(|item| matches!(item, Item::Icon { .. })).count()
                    });
                    items.unwrap_or(0)
                };
                assert_eq!(icons(&model), 0);
                model.theirs = Devices { microphone: false, camera: true };
                assert_eq!(icons(&model), 1);
                model.theirs = Devices { microphone: false, camera: false };
                assert_eq!(icons(&model), 2);
                let shown = scene(&model, &pen, size);
                let note = shown.panel(Part::Notes).expect("the notes");
                assert!(!note.at.meets(&shown.panel(Part::Own).expect("the own picture").at), "{name}");
                if let Some(folder) = std::env::var_os("AMSEL_SHOTS") {
                    let path = std::path::Path::new(&folder).join(format!("{name}-{chrome}.png"));
                    crate::paint::picture(&pen, &shown.panels, size, &path);
                }
            }
        }
    }

    /// The signs on the ground of the window, measured where they are drawn.
    #[test]
    fn signs_can_be_seen_light_and_dark() {
        for dark in [false, true] {
            let theme = Theme::breeze(dark);
            let back = theme.back;
            let pen = Pen::new(theme);
            let mut seen = Vec::new();
            for (view, sheet, ids) in [
                (View::Wait, None, &["delay"][..]),
                (View::Wait, None, &["microphone-silent"]),
                (View::Call, None, &["microphone-silent"]),
                (View::Call, Some(Sheet::State), &["loss", "delay"]),
            ] {
                let mut model = model(view);
                (model.microphone, model.sheet) = (true, sheet);
                model.health = crate::health::tests::ill(ids);
                let scene = scene(&model, &pen, (960, 640));
                for item in scene.panels.iter().filter(|p| p.part != Part::Live).flat_map(|p| &p.items) {
                    match item {
                        Item::Icon { path, colour, .. }
                            if *path == icons::WARNING || *path == icons::CHECK_CIRCLE =>
                        {
                            let ratio = contrast(*colour, back);
                            assert!(ratio >= 3.0, "{ids:?} dark={dark}: {ratio:.2}:1");
                            seen.push(*colour);
                        }
                        _ => {}
                    }
                }
            }
            for mood in [Mood::Good, Mood::Warn, Mood::Bad] {
                assert!(seen.contains(&shade(&pen.theme, mood)), "{mood:?} dark={dark}: not measured");
            }
        }
    }

    #[test]
    fn the_logo_stands_before_and_after_a_call_and_gives_way_on_a_low_window() {
        let pen = Pen::new(Theme::breeze(false));
        let logos = |model: &Model, high| {
            let scene = scene(model, &pen, (960, high));
            let items = scene.panels.iter().flat_map(|p| &p.items);
            (items.filter(|i| matches!(i, Item::Logo(_))).count(), scene.needs.1)
        };
        for view in [View::Wait, View::Ended, View::Error] {
            let model = model(view);
            let (shown, needs) = logos(&model, 640);
            assert_eq!(shown, 1, "{view:?}");
            // A screen reader hears the name once, as the title of the window.
            let told = tree::shown(&scene(&model, &pen, (960, 640)), &model, "Amsel");
            assert!(told.nodes.iter().all(|node| node.name != "Amsel"), "{view:?}");
            // What the window has to have stays the page without the logo.
            assert_eq!(logos(&model, needs as i32), (0, needs), "{view:?}");
        }
        for view in [View::Ring, View::Call] {
            assert_eq!(logos(&model(view), 640).0, 0, "{view:?}");
        }
    }

    /// Each button of the views with words: round, to be seen on the window, its word readable,
    /// and one of them rose.
    #[test]
    fn every_button_is_round_stands_out_and_one_is_rose() {
        let accents = [0x3daee9, 0xf5c211, 0x1a237e, 0xe93d58];
        for (dark, accent) in [false, true].into_iter().flat_map(|d| accents.map(|a| (d, a))) {
            let theme = Theme { accent: rgb(accent), ..Theme::breeze(dark) };
            let back = theme.back;
            let pen = Pen::new(theme);
            for (name, view, expired) in [
                ("wait", View::Wait, false),
                ("ring", View::Ring, false),
                ("ended", View::Ended, false),
                ("error", View::Error, false),
                ("expired", View::Error, true),
                ("call", View::Call, false),
            ] {
                let mut model = model(view);
                (model.expired, model.focus_visible, model.microphone) = (expired, true, true);
                let plain = scene(&model, &pen, (960, 640));
                if let Some(folder) = std::env::var_os("AMSEL_SHOTS") {
                    let side = if dark { "dark" } else { "light" };
                    let path = std::path::Path::new(&folder).join(format!("{name}-{side}-{accent:06x}.png"));
                    crate::paint::picture(&pen, &plain.panels, (960, 640), &path);
                }
                let mut rose = 0;
                for id in plain.reachable() {
                    if matches!(id, Id::Microphone | Id::Camera | Id::More | Id::HangUp | Id::Own) {
                        continue;
                    }
                    model.focus = Some(id);
                    let scene = scene(&model, &pen, (960, 640));
                    let at = scene.control(id).expect("the button").at;
                    let items: Vec<_> = scene.panels.iter().flat_map(|p| &p.items).collect();
                    let boxed = |wanted: Rect| {
                        items.iter().find_map(|item| match item {
                            Item::Box { at, radius, fill, border } if *at == wanted => {
                                Some((*radius, *fill, *border))
                            }
                            _ => None,
                        })
                    };
                    let (radius, fill, border) = boxed(at).expect("its box");
                    assert_eq!(radius, at.h / 2.0, "{name} {id:?}: round");
                    let words = items.iter().find_map(|item| match item {
                        Item::Text { x, y, text } if at.contains((*x + 1.0, *y + 1.0)) => Some(text),
                        _ => None,
                    });
                    let words = words.expect("its word").colour;
                    assert!(contrast(words, fill) >= 4.5, "{name} {id:?} {dark}: the word");
                    rose += usize::from(fill == ROSE);
                    // In the call the button lies on the dark badge.
                    let ground = if view == View::Call { INK } else { back };
                    let edge = border.map_or(fill, |(_, colour)| colour);
                    let seen = contrast(edge, ground).max(contrast(fill, ground));
                    assert!(seen >= 3.0, "{name} {id:?} {dark}: {seen}");
                    let around = at.grown(if view == View::Call { 4.0 } else { 3.0 });
                    let (_, _, ring) = boxed(around).expect("the keyboard is shown");
                    let ring = contrast(ring.expect("a ring").1, ground);
                    assert!(ring >= 3.0, "{name} {id:?} {dark} {accent:06x}: ring {ring}");
                }
                assert_eq!(rose, 1, "{name}");
            }
        }
    }

    #[test]
    fn the_only_button_of_the_help_is_rose() {
        let pen = Pen::new(Theme::default());
        let mut model = model(View::Call);
        model.sheet = Some(Sheet::Help);
        let scene = scene(&model, &pen, (960, 640));
        assert_eq!(scene.reachable(), [Id::CloseSheet]);
        let close = scene.control(Id::CloseSheet).expect("the button").at;
        let mut items = scene.panels.iter().flat_map(|p| &p.items);
        assert!(items.any(|i| matches!(i, Item::Box { at, fill, .. } if *at == close && *fill == ROSE)));
    }

    #[test]
    fn the_word_of_a_waiting_button_stays_in_its_middle() {
        let pen = Pen::new(Theme::default());
        let mut model = model(View::Servers);
        model.servers = Some(servers::Page { busy: true, ..Default::default() });
        let scene = scene(&model, &pen, (960, 640));
        let at = scene.control(Id::Add).expect("the button").at;
        let mut items = scene.panels.iter().flat_map(|p| &p.items);
        let (x, text) = items
            .find_map(|item| match item {
                Item::Text { x, y, text } if at.contains((*x + 1.0, *y + 1.0)) => Some((*x, text)),
                _ => None,
            })
            .expect("its word");
        let (left, right) = (x - at.x, at.x + at.w - x - pen.measure(text).0);
        assert!((left - right).abs() <= 1.0, "{left} left, {right} right");
    }

    #[test]
    fn an_open_sheet_keeps_the_keyboard_to_itself() {
        let pen = Pen::new(Theme::default());
        let mut model = model(View::Call);
        assert!(scene(&model, &pen, (960, 640)).reachable().contains(&Id::HangUp));
        model.sheet = Some(Sheet::Code);
        assert_eq!(scene(&model, &pen, (960, 640)).reachable(), [Id::Checked, Id::CloseSheet]);
    }

    #[test]
    fn the_secret_part_of_a_link_is_not_shown() {
        assert_eq!(shown("https://example.org/a#secret"), "https://example.org/a#…");
    }
}
