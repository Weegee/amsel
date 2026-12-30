// SPDX-License-Identifier: GPL-3.0-or-later
//! How the call is doing, for the window: which troubles there are, what was tried against them,
//! and the last values. What is a trouble is decided in core/src/trouble.rs, never here.

use std::collections::VecDeque;

use amsel_core::call::{Cause, Stats};
use amsel_core::trouble::{Level, Rule, Step};
use gettextrs::{gettext, pgettext};

use crate::{fill, number, path_name};

/// How something is, shown by a sign and a colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Good,
    Warn,
    Bad,
}

/// The values of one moment. They come every five seconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct Values {
    kbit: (u64, u64),
    rtt_ms: Option<u64>,
    loss: (Option<f32>, Option<f32>),
    height: (i32, i32),
    fps: (u64, u64),
    /// Less is sent than was chosen.
    limited: bool,
    path: Option<&'static str>,
}

impl Values {
    pub fn of(stats: &Stats) -> Values {
        let quality = &stats.quality;
        Values {
            kbit: (stats.kbit_out, stats.kbit_in),
            rtt_ms: quality.rtt_ms,
            loss: (quality.loss_out, quality.loss_in),
            height: (stats.height_out, stats.height_in),
            fps: (stats.fps_out, stats.fps_in),
            limited: stats.cause != Cause::None,
            path: quality.path,
        }
    }
}

/// A line of what happened.
#[derive(Clone, Debug)]
pub struct Line {
    rule: &'static str,
    pub clock: String,
    pub words: String,
    pub end: String,
    pub mood: Mood,
    /// An attempt whose result is not known yet.
    open: bool,
}

/// A value over the picture: its name, what it is now, and its course.
pub struct Row {
    pub name: String,
    pub value: String,
    pub mood: Mood,
    pub course: Vec<f64>,
}

/// What the card offers to do, if there is something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remedy {
    ChooseMicrophone,
    RestartCamera,
}

#[derive(Default)]
pub struct Health {
    /// Troubles which are there, in the order of the list, and whether the person was told.
    found: Vec<(&'static Rule, bool)>,
    /// The card of this one was put away.
    hidden: Option<&'static str>,
    lines: VecDeque<Line>,
    values: VecDeque<Values>,
}

impl Health {
    const LINES: usize = 100;
    /// Two and a half minutes.
    const VALUES: usize = 30;

    pub fn measured(&mut self, values: Values) {
        self.values.push_back(values);
        if self.values.len() > Self::VALUES {
            self.values.pop_front();
        }
    }

    /// Remembers a step. `clock` is the time for the person.
    pub fn step(&mut self, rule: &'static Rule, step: Step, clock: String) {
        let id = rule.id.as_str();
        let line = |words, end, mood, open| Line { rule: id, clock, words, end, mood, open };
        match step {
            Step::Found => {
                let at = self.found.partition_point(|(other, _)| other.rank < rule.rank);
                self.found.insert(at, (rule, false));
            }
            Step::Try(what) => {
                self.failed(id);
                self.write(line(attempt(what), gettext("trying"), Mood::Warn, true));
            }
            Step::Advise => {
                self.failed(id);
                self.found.iter_mut().filter(|(other, _)| other.id == id).for_each(|(_, told)| *told = true);
                self.write(line(translated(&rule.technical), String::new(), Mood::Bad, false));
            }
            Step::Over { .. } => {
                self.found.retain(|(other, _)| other.id != id);
                self.hidden = self.hidden.filter(|hidden| *hidden != id);
                match self.lines.iter_mut().rfind(|line| line.rule == id && line.open) {
                    Some(line) => {
                        (line.end, line.mood, line.open) = (gettext("helps"), Mood::Good, false);
                    }
                    None => self.write(line(translated(&rule.title), gettext("over"), Mood::Good, false)),
                }
            }
        }
    }

    fn failed(&mut self, id: &str) {
        for line in self.lines.iter_mut().filter(|line| line.rule == id && line.open) {
            (line.end, line.mood, line.open) = (gettext("no help"), Mood::Bad, false);
        }
    }

    fn write(&mut self, line: Line) {
        self.lines.push_back(line);
        if self.lines.len() > Self::LINES {
            self.lines.pop_front();
        }
    }

    /// The uppermost trouble of a call the person was told of. One which keeps a call from
    /// beginning is no trouble of a call, see `hint`.
    fn told(&self) -> Option<&'static Rule> {
        self.found.iter().find(|(rule, told)| *told && rule.level != Level::Stop).map(|(rule, _)| *rule)
    }

    /// The trouble which needs the person: one at a time.
    pub fn card(&self) -> Option<&'static Rule> {
        let cards = self.found.iter().filter(|(rule, told)| *told && rule.level == Level::Card);
        cards.map(|(rule, _)| *rule).find(|rule| self.hidden != Some(&rule.id))
    }

    pub fn hide_card(&mut self) {
        self.hidden = self.card().map(|rule| rule.id.as_str());
    }

    /// What to know before anybody is there, also that a guest was turned away for its keys.
    pub fn hint(&self) -> Option<(Mood, String)> {
        let (rule, _) = self.found.iter().find(|(_, told)| *told)?;
        Some((if rule.level == Level::Hint { Mood::Warn } else { Mood::Bad }, said(rule)))
    }

    /// Whether a server of the user may help, because nothing has come from the guest or can.
    pub fn wants_server(&self) -> bool {
        const SERVER: [&str; 3] = ["nobody-heard", "vpn-closed", "vpn-unheard"];
        self.found.iter().any(|(rule, told)| *told && SERVER.contains(&rule.id.as_str()))
    }

    /// The line over the values. A card says what is wrong, so this says why. A trouble the
    /// program still works on is named as well, or all would seem well beside bad values.
    pub fn title(&self) -> (Mood, String) {
        let quiet = || self.found.iter().find(|(rule, _)| rule.level != Level::Stop).map(|(rule, _)| *rule);
        match self.told().or_else(quiet) {
            None => (Mood::Good, gettext("All is well")),
            Some(rule) if rule.level == Level::Card && self.told().is_some() => {
                (Mood::Bad, translated(&rule.technical))
            }
            Some(rule) => (Mood::Warn, translated(&rule.title)),
        }
    }

    pub fn lines(&self) -> impl DoubleEndedIterator<Item = &Line> {
        self.lines.iter()
    }

    pub fn rows(&self) -> Vec<Row> {
        let Some(v) = self.values.back() else { return Vec::new() };
        let sending = if v.limited { Mood::Warn } else { Mood::Good };
        let rate = |kbit: u64| fill(gettext("{} kbit/s"), &[&kbit.to_string()]);
        let picture = |height: i32, fps: u64| format!("{height}p {fps}/s");
        let judge = |value: Option<f64>, warn, bad| match value {
            Some(value) if value > bad => Mood::Bad,
            Some(value) if value > warn => Mood::Warn,
            _ => Mood::Good,
        };
        let (out, back) = (v.loss.0.map(f64::from), v.loss.1.map(f64::from));
        let row = |name, value, mood, of: fn(&Values) -> f64| Row {
            name,
            value,
            mood,
            course: self.values.iter().map(of).collect(),
        };
        let seen = if v.fps.1 == 0 { Mood::Warn } else { Mood::Good };
        let rtt = v.rtt_ms.map(|ms| ms as f64);
        vec![
            row(gettext("Sending"), rate(v.kbit.0), sending, |v| v.kbit.0 as f64),
            row(gettext("Receiving"), rate(v.kbit.1), Mood::Good, |v| v.kbit.1 as f64),
            row(gettext("Delay"), delay(v), judge(rtt, 200.0, 500.0), |v| v.rtt_ms.unwrap_or(0) as f64),
            row(gettext("Loss out"), percent(out), judge(out, 0.02, 0.08), |v| {
                v.loss.0.unwrap_or(0.0).into()
            }),
            row(gettext("Loss in"), percent(back), judge(back, 0.02, 0.08), |v| {
                v.loss.1.unwrap_or(0.0).into()
            }),
            row(gettext("Picture out"), picture(v.height.0, v.fps.0), sending, |v| v.fps.0 as f64),
            row(gettext("Picture in"), picture(v.height.1, v.fps.1), seen, |v| v.fps.1 as f64),
        ]
    }

    /// Every part from the own camera to the keys: name, how it is in a word, and its numbers.
    pub fn parts(&self, camera: bool, microphone: bool) -> Vec<(String, Mood, String, String)> {
        const RULES: [&[&str]; 6] = [
            &["camera-black", "camera-dark"],
            &["encoder-stuck", "device-busy", "network-narrow"],
            &["interrupted", "loss", "loss-out", "delay"],
            &["picture-stuck", "picture-small", "decoder-failed"],
            &[
                "sound-lost",
                "microphone-other",
                "speaker-other",
                "microphone-silent",
                "echo-heard",
                "microphone-overdriven",
            ],
            &["keys-refused"],
        ];
        let v = self.values.back();
        let numbers = |height: i32, fps: u64, kbit: u64| {
            format!("H.264 · {height}p · {fps}/s · {}", fill(gettext("{} kbit/s"), &[&kbit.to_string()]))
        };
        let network = |v: &Values| {
            let path = v.path.map(path_name).unwrap_or_else(|| gettext("unknown"));
            format!("{path} · {} · {} {}", delay(v), gettext("Loss"), percent(v.loss.1.map(f64::from)))
        };
        let facts = [
            (pgettext("part of the call", "Camera"), String::new(), camera),
            (gettext("Encoder"), v.map_or(String::new(), |v| numbers(v.height.0, v.fps.0, v.kbit.0)), true),
            (gettext("Network"), v.map_or(String::new(), network), true),
            (
                gettext("Other side"),
                v.map_or(String::new(), |v| numbers(v.height.1, v.fps.1, v.kbit.1)),
                true,
            ),
            (gettext("Sound"), "Opus".into(), microphone),
            (gettext("Keys"), "X25519 + ML-KEM-768 · SFrame AES-256-GCM".into(), true),
        ];
        let state = |rules: &[&str], on: bool| {
            let mine = || self.found.iter().filter(|(rule, _)| rules.contains(&rule.id.as_str()));
            if mine().any(|(rule, told)| *told && rule.level != Level::Hint) {
                (Mood::Bad, gettext("trouble"))
            } else if let Some((rule, _)) = mine().find(|(_, told)| *told) {
                (Mood::Warn, translated(&rule.title))
            } else if mine().next().is_some() {
                (Mood::Warn, gettext("being repaired"))
            } else if !on {
                (Mood::Warn, pgettext("part of the call", "off"))
            } else {
                (Mood::Good, pgettext("part of the call", "fine"))
            }
        };
        let parts = facts.into_iter().zip(RULES).map(|((name, facts, on), rules)| {
            let (mood, word) = state(rules, on);
            // What helps stands with the part, before its numbers.
            let told = self.found.iter().find(|(rule, told)| *told && rules.contains(&rule.id.as_str()));
            let advice = told.map(|(rule, _)| translated(&rule.text)).unwrap_or_default();
            let facts =
                [advice, facts].into_iter().filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n");
            (name, mood, word, facts)
        });
        parts.collect()
    }
}

/// The words of a rule. The empty text is the header of a translation, never a translation.
fn translated(words: &str) -> String {
    if words.is_empty() { String::new() } else { gettext(words) }
}

/// What is wrong, and what helps.
pub fn said(rule: &Rule) -> String {
    // The words of the rule are for the guest, who can only ask for a link.
    if rule.id == "keys-refused" {
        return gettext(
            "The encryption with a guest could not be confirmed, so the call did not start. Cancel, and send a new link.",
        );
    }
    format!("{} {}", translated(&rule.title), translated(&rule.text)).trim_end().to_owned()
}

fn delay(v: &Values) -> String {
    v.rtt_ms.map_or_else(|| gettext("unknown"), |ms| format!("{ms} ms"))
}

fn percent(share: Option<f64>) -> String {
    share.map_or_else(|| gettext("unknown"), |share| format!("{} %", number(share * 100.0, 1)))
}

/// What Amsel does by itself, for the names in core/troubles.json.
fn attempt(name: &str) -> String {
    match name {
        "wait-for-guest" => gettext("wait for the other side"),
        "keyframe" => gettext("send a full picture"),
        "ask-keyframe" => gettext("ask for a full picture"),
        "reopen-camera" => gettext("open the camera anew"),
        "restart-picture" => gettext("start the picture anew"),
        other => other.to_owned(),
    }
}

/// The one thing which helps most, if a button can do it, and its word.
pub fn remedy(rule: &Rule) -> Option<(Remedy, String)> {
    match rule.id.as_str() {
        "microphone-silent" | "microphone-other" => {
            Some((Remedy::ChooseMicrophone, gettext("Choose another microphone")))
        }
        "encoder-stuck" | "camera-black" => {
            Some((Remedy::RestartCamera, gettext("Turn the camera off and on")))
        }
        _ => None,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use amsel_core::trouble::rule;

    /// A call in which these troubles were found and told.
    pub fn ill(ids: &[&str]) -> Health {
        let mut health = Health::default();
        for n in 0..40 {
            health.measured(Values {
                kbit: (900 - n * 10, 1200),
                rtt_ms: Some(40 + n % 7),
                loss: (Some(0.0), Some(0.041)),
                height: (540, 720),
                fps: (30, 30),
                limited: false,
                path: Some("local"),
            });
        }
        for id in ids {
            health.step(rule(id).unwrap(), Step::Found, "12:40:19".into());
            health.step(rule(id).unwrap(), Step::Advise, "12:40:31".into());
        }
        health
    }

    #[test]
    fn one_card_at_a_time_and_the_weightiest_first() {
        let mut health = ill(&["loss", "delay", "microphone-silent"]);
        assert_eq!(health.card().unwrap().id, "microphone-silent");
        assert!(health.parts(true, true)[4].3.contains("mute switch"), "the part says what helps");
        assert!(remedy(health.card().unwrap()).is_some());
        health.hide_card();
        assert_eq!(health.card().unwrap().id, "loss", "the next one shows when the first was put away");
        let over = Step::Over { helped: None, told: true };
        health.step(rule("microphone-silent").unwrap(), over, String::new());
        health.step(rule("loss").unwrap(), over, String::new());
        assert!(health.card().is_none(), "a hint is no card");
        assert_eq!(health.title().0, Mood::Warn);
        health.step(rule("delay").unwrap(), over, String::new());
        assert_eq!(health.title().0, Mood::Good);
    }

    #[test]
    fn a_guest_turned_away_for_its_keys_is_told_before_the_call() {
        let mut health = ill(&["loss", "keys-refused"]);
        let (mood, words) = health.hint().unwrap();
        assert!(mood == Mood::Bad && words.contains("encryption") && words.contains("new link"), "{words}");
        assert_eq!(health.card().unwrap().id, "loss", "it is no card of a call");
        assert_eq!(health.parts(true, true)[5].1, Mood::Bad);
        health.step(rule("keys-refused").unwrap(), Step::Over { helped: None, told: true }, String::new());
        assert!(!health.hint().unwrap().1.contains("encryption"), "it goes once a guest is connected");
    }

    #[test]
    fn what_was_tried_gets_its_result() {
        let mut health = Health::default();
        let stuck = rule("picture-stuck").unwrap();
        for step in [Step::Found, Step::Try("ask-keyframe"), Step::Try("restart-picture")] {
            health.step(stuck, step, String::new());
        }
        assert!(health.parts(true, true)[3].1 == Mood::Warn, "it is being repaired");
        assert_eq!(health.title().0, Mood::Warn, "not all is well while a repair goes on");
        health.step(stuck, Step::Over { helped: Some("restart-picture"), told: false }, String::new());
        let moods: Vec<_> = health.lines().map(|line| line.mood).collect();
        assert_eq!(moods, [Mood::Bad, Mood::Good]);
        assert!(health.parts(true, true).iter().all(|part| part.1 == Mood::Good));
    }

    #[test]
    fn the_values_are_kept_for_a_while_only() {
        let rows = ill(&[]).rows();
        assert_eq!(rows[0].course.len(), Health::VALUES);
        assert_eq!((rows[4].mood, rows[4].value.as_str()), (Mood::Warn, "4.1 %"));
    }

    #[test]
    fn every_attempt_of_the_program_has_words() {
        for rule in amsel_core::trouble::rules() {
            for name in rule.attempts() {
                assert_ne!(attempt(name), name, "{}", rule.id);
            }
        }
    }
}
