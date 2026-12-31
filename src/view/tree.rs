// SPDX-License-Identifier: GPL-3.0-or-later
//! What a screen reader hears of the window: every button and field with a name, and the words
//! beside them. It is made from the scene which is drawn, so nothing is in it which is not on the
//! screen; what a field for a key holds stays out even then.

use std::hash::{DefaultHasher, Hash, Hasher};

use gettextrs::gettext;

use super::{Control, Id, Model, Panel, Part, Scene, choices, face};
use crate::a11y::{Kind, Node, Shown};
use crate::paint::{Item, Text};
use crate::relaywindow::{KINDS, title};

/// A number which stays the same as long as the thing is there.
fn number(of: impl Hash) -> u64 {
    let mut hash = DefaultHasher::new();
    of.hash(&mut hash);
    // Never the window itself.
    hash.finish() | 1
}

/// The words which stand beside a field.
fn label(id: Id, model: &Model) -> Option<String> {
    let account =
        || model.servers.as_ref().is_some_and(|page| KINDS[page.kind] == crate::relaycmd::Kind::Cloudflare);
    Some(match id {
        Id::MenuCamera => gettext("Camera"),
        Id::MenuMicrophone => gettext("Microphone"),
        Id::MenuSpeaker => gettext("Speaker"),
        Id::MenuView => gettext("View"),
        Id::Kind => gettext("Kind"),
        Id::ContactName => gettext("Their name"),
        Id::MyName => gettext("Your name on their phone"),
        Id::Name if account() => gettext("Key ID"),
        Id::Name => gettext("Address, for example turn.example.org"),
        Id::Key if account() => gettext("API token"),
        Id::Key => gettext("Key"),
        _ => return None,
    })
}

fn words(panel: &Panel) -> impl Iterator<Item = (f64, f64, &Text)> {
    panel.items.iter().filter_map(|item| match item {
        Item::Text { x, y, text } => Some((*x, *y, text)),
        _ => None,
    })
}

/// Whether words are what a button or field shows. A field for typing moves its words to the left
/// when they are long, so its whole line counts.
fn within(control: &Control, x: f64, y: f64) -> bool {
    let at = control.at.grown(1.0);
    let typed = control.id.typed();
    at.contains((if typed { at.x } else { x }, y))
}

fn control(control: &Control, panel: &Panel, model: &Model) -> Node {
    let id = control.id;
    let inside: Vec<&str> = words(panel)
        .filter(|(x, y, _)| within(control, *x, *y))
        .map(|(_, _, text)| text.words.as_str())
        .collect();
    let tip = control.tip.as_str();
    let (head, rest) = tip.split_once('\n').unwrap_or((tip, ""));
    let mut node = Node {
        id: number(format!("{id:?}")),
        enabled: control.enabled,
        at: [control.at.x, control.at.y, control.at.w, control.at.h],
        ..Node::default()
    };
    match id {
        Id::Microphone | Id::Camera | Id::More | Id::HangUp => {
            (node.name, node.help) = (face(id, model).word, tip.into());
        }
        // What is drawn on these says less than their tip.
        Id::Lock | Id::Own | Id::Peek | Id::Take(_) | Id::Ring(_) | Id::Forget(_) => {
            (node.name, node.help) = (head.into(), rest.into())
        }
        Id::MenuCamera | Id::MenuMicrophone | Id::MenuSpeaker | Id::MenuView | Id::Kind => {
            node.kind = Kind::List;
            node.value = match (&model.servers, id) {
                (Some(page), Id::Kind) => title(KINDS[page.kind]),
                _ => {
                    let (values, now, _) = choices(model, id);
                    values.get(now).or(values.last()).cloned().unwrap_or_default()
                }
            };
        }
        Id::Name => {
            node.kind = Kind::Field;
            node.value = model.servers.as_ref().map(|page| page.name.text.clone()).unwrap_or_default();
        }
        Id::Key => node.kind = Kind::Secret,
        Id::ContactName | Id::MyName => {
            node.kind = Kind::Field;
            let page = model.contacts.as_ref();
            node.value = page.map_or_else(String::new, |page| match id {
                Id::MyName => page.me.text.clone(),
                _ => page.name.text.clone(),
            });
        }
        Id::PageAddress => {
            node.kind = Kind::Field;
            node.name = gettext("Address of the guest page");
            node.value = model.guest.as_ref().map(|guest| guest.field.text.clone()).unwrap_or_default();
        }
        _ => {
            node.name = inside.first().map_or(head, |first| first).into();
            let more = inside.iter().skip(1).copied().chain([tip]);
            node.help = more.filter(|w| !w.is_empty() && *w != node.name).collect::<Vec<_>>().join("\n");
        }
    }
    match id {
        Id::Noise => (node.kind, node.on) = (Kind::Switch, model.remove_noise),
        Id::Reports => (node.kind, node.on) = (Kind::Switch, model.exchange),
        Id::Always => (node.kind, node.on) = (Kind::Switch, model.always),
        Id::Hint => (node.kind, node.on) = (Kind::Switch, model.hint),
        Id::Only => {
            (node.kind, node.on) = (Kind::Switch, model.servers.as_ref().is_some_and(|page| page.only));
        }
        Id::Choice(at) => {
            let now = model.list.map(|list| choices(model, list).1);
            (node.kind, node.on) = (Kind::Line, now == Some(at));
        }
        Id::Add | Id::Take(_) => {
            node.enabled &= !model.servers.as_ref().is_some_and(|page| page.busy);
        }
        Id::NewContact | Id::Ring(_) | Id::Forget(_) => {
            node.enabled &= !model.contacts.as_ref().is_some_and(|page| page.busy);
        }
        _ => {}
    }
    if let Some(label) = label(id, model) {
        node.name = label;
    }
    node
}

/// What of the told things may be pressed, by its number.
pub fn reachable(scene: &Scene, shown: &Shown) -> Vec<(u64, Id)> {
    let controls = scene.panels.iter().flat_map(|panel| &panel.controls);
    let told = |number| shown.nodes.iter().any(|node| node.id == number && node.enabled);
    controls.map(|c| (number(format!("{:?}", c.id)), c.id)).filter(|(n, _)| told(*n)).collect()
}

/// Everything in the scene. An open menu or list is all there is, as for the Tab key, besides what
/// the window says by itself.
pub fn shown(scene: &Scene, model: &Model, title: &str) -> Shown {
    let top = [Part::List, Part::Popup].into_iter().find(|part| scene.panel(*part).is_some());
    let mut shown = Shown { title: title.into(), ..Shown::default() };
    for panel in &scene.panels {
        let speaks = matches!(panel.part, Part::Notes | Part::Card);
        if panel.part == Part::Tip || top.is_some_and(|top| panel.part != top && !speaks) {
            continue;
        }
        let controls: Vec<Node> = panel.controls.iter().map(|c| control(c, panel, model)).collect();
        let mut count = 0;
        for (x, y, text) in words(panel) {
            // The words on and below a button are its name.
            // Nor is the name beside the logo: the window has already said it as its title.
            if panel.controls.iter().any(|c| within(c, x, y))
                || controls.iter().any(|c| c.name == text.words)
                || text.words == title
            {
                continue;
            }
            count += 1;
            let headline = text.weight >= 700 && text.size >= 1.4;
            shown.nodes.push(Node {
                // By its place in the panel: words which change there are read out again.
                id: number((panel.part as usize, count)),
                kind: if speaks || headline { Kind::News } else { Kind::Words },
                name: text.words.clone(),
                enabled: true,
                at: [x, y, text.width.unwrap_or(0.0), 0.0],
                ..Node::default()
            });
        }
        shown.nodes.extend(controls);
    }
    shown.focus = model.focus.map(|id| number(format!("{id:?}")));
    shown
}
