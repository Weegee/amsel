// SPDX-License-Identifier: GPL-3.0-or-later
//! The window for screen readers and other aids, over AT-SPI. The window itself has given up the
//! session bus (`sandbox.rs`), so a process of its own, started before that, holds it: this
//! program once more. The window writes what it shows into its input, one line of JSON at a time,
//! and reads one line for each thing an aid wants. All a taken over window can do with it is show
//! other words. What goes in is made in `view/tree.rs`.

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use accesskit::{
    Action, ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, Live, Node as Plain,
    NodeId, Rect, Role, Toggled, TreeId, TreeInfo, TreeUpdate,
};
use serde::{Deserialize, Serialize};

/// The argument which makes this program the process beside the window; for people no command.
pub const COMMAND: &str = "a11y-bridge";

/// The window itself; everything else lies in it.
const ROOT: u64 = 0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Button,
    Check,
    Switch,
    /// A line to type into.
    Field,
    /// The same for what nobody else may read; its value is never filled in.
    Secret,
    /// A field which opens a list, and one line of that list.
    List,
    Line,
    Words,
    /// Words which are read out when they appear or change.
    News,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: u64,
    pub kind: Kind,
    pub name: String,
    pub help: String,
    pub value: String,
    /// Ticked, switched on or chosen.
    pub on: bool,
    pub enabled: bool,
    /// Left, top, width and height within the window.
    pub at: [f64; 4],
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    pub title: String,
    pub focused: bool,
    pub focus: Option<u64>,
    pub nodes: Vec<Node>,
}

/// What the other process says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Said {
    /// Somebody listens, so the window has to say what it shows.
    On,
    Off,
    Press(u64),
    Focus(u64),
}

impl Said {
    fn line(self) -> String {
        match self {
            Said::On => "on".into(),
            Said::Off => "off".into(),
            Said::Press(id) => format!("press {id}"),
            Said::Focus(id) => format!("focus {id}"),
        }
    }

    fn read(line: &str) -> Option<Said> {
        match line.split_once(' ') {
            None if line == "on" => Some(Said::On),
            None if line == "off" => Some(Said::Off),
            Some(("press", id)) => id.parse().ok().map(Said::Press),
            Some(("focus", id)) => id.parse().ok().map(Said::Focus),
            _ => None,
        }
    }
}

/// The window's end. Without the other process it does nothing.
#[derive(Default)]
pub struct Reader {
    from: Option<ChildStdout>,
    to: Option<ChildStdin>,
    lines: Option<mpsc::Sender<String>>,
    last: String,
    /// Somebody listens.
    pub on: bool,
}

impl Reader {
    /// Starts the other process. Before the window gives up the right to do so, and while the
    /// session bus is still in the environment.
    pub fn start() -> Reader {
        let Ok(program) = std::env::current_exe() else { return Reader::default() };
        let child = Command::new(program)
            .arg(COMMAND)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = child else { return Reader::default() };
        Reader { from: child.stdout.take(), to: child.stdin.take(), ..Reader::default() }
    }

    /// Hears what the other process says, and writes to it beside the window, which never waits.
    pub fn listen(&mut self, hear: impl Fn(Said) + Send + 'static) {
        if let Some(from) = self.from.take() {
            std::thread::spawn(move || {
                BufReader::new(from)
                    .lines()
                    .map_while(Result::ok)
                    .filter_map(|l| Said::read(&l))
                    .for_each(hear);
            });
        }
        if let Some(mut to) = self.to.take() {
            let (lines, next) = mpsc::channel::<String>();
            std::thread::spawn(move || {
                while let Ok(mut line) = next.recv() {
                    // Only the newest counts.
                    while let Ok(newer) = next.try_recv() {
                        line = newer;
                    }
                    if writeln!(to, "{line}").is_err() {
                        break;
                    }
                }
            });
            self.lines = Some(lines);
        }
    }

    /// Somebody has begun to listen and has heard nothing yet.
    pub fn forget(&mut self) {
        self.last.clear();
    }

    pub fn show(&mut self, shown: &Shown) {
        let Ok(line) = serde_json::to_string(shown) else { return };
        if line != self.last
            && let Some(lines) = &self.lines
        {
            let _ = lines.send(line.clone());
            self.last = line;
        }
    }
}

/// The process started before the window gave up its rights, until the window takes it.
static EARLY: Mutex<Option<Reader>> = Mutex::new(None);

pub fn start_early() {
    if let Ok(mut early) = EARLY.lock() {
        *early = Some(Reader::start());
    }
}

/// What `start_early` started; a second call gets a window nobody can read.
pub fn early() -> Reader {
    EARLY.lock().ok().and_then(|mut early| early.take()).unwrap_or_default()
}

/// The whole tree for AccessKit.
fn update(shown: &Shown) -> TreeUpdate {
    let mut window = Plain::new(Role::Window);
    window.set_label(shown.title.as_str());
    let mut seen = HashSet::from([ROOT]);
    let mut nodes = Vec::new();
    // Two of the same number would end AccessKit.
    for node in shown.nodes.iter().filter(|node| seen.insert(node.id)) {
        let role = match node.kind {
            Kind::Button => Role::Button,
            Kind::Check => Role::CheckBox,
            Kind::Switch => Role::Switch,
            Kind::Field => Role::TextInput,
            Kind::Secret => Role::PasswordInput,
            Kind::List => Role::ComboBox,
            Kind::Line => Role::ListBoxOption,
            Kind::Words | Kind::News => Role::Label,
        };
        let mut plain = Plain::new(role);
        if role == Role::Label {
            plain.set_value(node.name.as_str());
        } else {
            plain.set_label(node.name.as_str());
            if !node.value.is_empty() {
                plain.set_value(node.value.as_str());
            }
            plain.add_action(Action::Focus);
            if node.enabled {
                plain.add_action(Action::Click);
            } else {
                plain.set_disabled();
            }
        }
        if !node.help.is_empty() {
            plain.set_description(node.help.as_str());
        }
        match node.kind {
            Kind::Check | Kind::Switch => {
                plain.set_toggled(if node.on { Toggled::True } else { Toggled::False });
            }
            Kind::Line => plain.set_selected(node.on),
            Kind::News => plain.set_live(Live::Polite),
            _ => {}
        }
        let [x, y, w, h] = node.at;
        plain.set_bounds(Rect { x0: x, y0: y, x1: x + w, y1: y + h });
        nodes.push((NodeId(node.id), plain));
    }
    window.set_children(nodes.iter().map(|(id, _)| *id).collect::<Vec<_>>());
    nodes.push((NodeId(ROOT), window));
    let mut tree = TreeInfo::new(NodeId(ROOT));
    tree.toolkit_name = Some("Amsel".into());
    let focus = shown.focus.filter(|id| seen.contains(id)).unwrap_or(ROOT);
    TreeUpdate { nodes, tree: Some(tree), tree_id: TreeId::ROOT, focus: NodeId(focus) }
}

fn say(said: Said) {
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{}", said.line()).and_then(|()| out.flush());
}

/// What AccessKit asks of the other process, from a thread of its own.
struct Listener(Arc<Mutex<Shown>>);

impl ActivationHandler for Listener {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        say(Said::On);
        self.0.lock().ok().map(|shown| update(&shown))
    }
}

impl ActionHandler for Listener {
    fn do_action(&mut self, request: ActionRequest) {
        match request.action {
            Action::Click => say(Said::Press(request.target_node.0)),
            Action::Focus => say(Said::Focus(request.target_node.0)),
            _ => {}
        }
    }
}

impl DeactivationHandler for Listener {
    fn deactivate_accessibility(&mut self) {
        say(Said::Off);
    }
}

/// The other process, until the window closes its input. Without a session bus, or with no aid at
/// work, AccessKit does nothing.
pub fn bridge() -> std::process::ExitCode {
    let shown = Arc::new(Mutex::new(Shown::default()));
    let mut adapter = accesskit_unix::Adapter::new(
        Listener(shown.clone()),
        Listener(shown.clone()),
        Listener(shown.clone()),
    );
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(next) = serde_json::from_str::<Shown>(&line) else { continue };
        let focused = next.focused;
        let Ok(mut now) = shown.lock() else { break };
        *now = next;
        let tree = update(&now);
        // AccessKit may call back while it takes the tree.
        drop(now);
        adapter.update_window_focus_state(focused);
        adapter.update_if_active(|| tree);
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_is_read_back() {
        for said in [Said::On, Said::Off, Said::Press(7), Said::Focus(u64::MAX)] {
            assert_eq!(Said::read(&said.line()), Some(said));
        }
        for line in ["", "press", "press x", "on 1", "quit 3"] {
            assert_eq!(Said::read(line), None, "{line}");
        }
    }

    #[test]
    fn a_tree_has_each_number_once_and_a_focus_which_is_in_it() {
        let node = |id, kind| Node { id, kind, name: "x".into(), enabled: true, ..Node::default() };
        let shown = Shown {
            focus: Some(9),
            nodes: vec![node(1, Kind::Button), node(1, Kind::Words), node(2, Kind::News)],
            ..Shown::default()
        };
        let tree = update(&shown);
        let numbers: Vec<u64> = tree.nodes.iter().map(|(id, _)| id.0).collect();
        assert_eq!(numbers, [1, 2, ROOT]);
        assert_eq!(tree.focus, NodeId(ROOT));
    }
}
