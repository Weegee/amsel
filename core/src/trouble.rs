// SPDX-License-Identifier: GPL-3.0-or-later
//! Troubles: which one there is, what Amsel tries against it, and when the person is told. The
//! rules are in core/troubles.json; the guest page judges by the same ones with the same steps,
//! and tests/vectors/troubles.json holds both to it.
//!
//! The timeline remembers the last minutes for a report, in memory only. What may be in it is a
//! list as well: names and words outside of it are left out, so that no link, key, address or name
//! can get into a report by accident.

use std::collections::{BTreeMap, VecDeque};
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value as Json, json};

const RULES: &str = include_str!("../troubles.json");

/// One value which is watched.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Value {
    Word(&'static str),
    Number(f64),
    Flag(bool),
}

/// What is known at one moment. What is not known is left out and never raises an alarm.
pub type Signs = BTreeMap<&'static str, Value>;

/// How much a trouble weighs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    /// The call cannot begin or go on.
    Stop,
    /// The person should do something.
    Card,
    /// Good to know.
    Hint,
}

/// Something Amsel does by itself against a trouble.
#[derive(Debug)]
pub struct Attempt {
    pub name: String,
    /// Time it gets before the next one.
    wait: Duration,
    /// How often it is done within `memory`.
    most: usize,
}

#[derive(Debug)]
pub struct Rule {
    pub id: String,
    /// Its place in the list: the lower one weighs more.
    pub rank: usize,
    pub level: Level,
    /// For the person: what is wrong, and what helps. English, to be translated.
    pub title: String,
    pub text: String,
    /// For someone who knows the technology.
    pub technical: String,
    when: Vec<(String, char, Expected)>,
    hold: Duration,
    clear: Duration,
    /// Every time it is found all attempts are free again, instead of being counted over `memory`.
    fresh: bool,
    attempts: Vec<Attempt>,
}

#[derive(Debug)]
enum Expected {
    Word(String),
    Number(f64),
    Flag(bool),
}

/// The rules of one side.
#[derive(Debug)]
pub struct Rules {
    memory: Duration,
    quiet: Duration,
    rules: Vec<Rule>,
}

/// The rules for the program, and the words and names a timeline may hold.
static HOST: LazyLock<Rules> = LazyLock::new(|| Rules::of("host"));
static LIST: LazyLock<Json> =
    LazyLock::new(|| serde_json::from_str(RULES).expect("core/troubles.json is checked by the tests"));

fn seconds(value: &Json) -> Duration {
    Duration::from_secs(value.as_u64().unwrap_or(0))
}

fn text(value: &Json) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn list(value: &Json) -> &[Json] {
    value.as_array().map_or(&[], Vec::as_slice)
}

impl Rules {
    fn of(side: &str) -> Rules {
        let is_for =
            |entry: &Json| entry["sides"].is_null() || list(&entry["sides"]).iter().any(|s| s == side);
        let rules =
            list(&LIST["rules"]).iter().filter(|rule| is_for(rule)).enumerate().map(|(rank, rule)| Rule {
                id: text(&rule["id"]),
                rank,
                level: match rule["level"].as_str() {
                    Some("stop") => Level::Stop,
                    Some("card") => Level::Card,
                    _ => Level::Hint,
                },
                title: text(&rule["title"]),
                text: text(&rule["text"]),
                technical: text(&rule["technical"]),
                when: list(&rule["when"])
                    .iter()
                    .map(|c| {
                        let expected = match &c[2] {
                            Json::Bool(flag) => Expected::Flag(*flag),
                            Json::Number(n) => Expected::Number(n.as_f64().unwrap_or(f64::NAN)),
                            other => Expected::Word(text(other)),
                        };
                        (text(&c[0]), text(&c[1]).chars().next().unwrap_or('?'), expected)
                    })
                    .collect(),
                hold: seconds(&rule["hold"]),
                clear: seconds(&rule["clear"]),
                fresh: rule["fresh"] == true,
                attempts: list(&rule["try"])
                    .iter()
                    .filter(|attempt| is_for(attempt))
                    .map(|attempt| Attempt {
                        name: text(&attempt["do"]),
                        wait: seconds(&attempt["wait"]),
                        most: attempt["most"].as_u64().unwrap_or(1) as usize,
                    })
                    .collect(),
            });
        Rules { memory: seconds(&LIST["memory"]), quiet: seconds(&LIST["quiet"]), rules: rules.collect() }
    }
}

/// The rules of the program.
pub fn rules() -> &'static [Rule] {
    &HOST.rules
}

/// The rule of the program with this name.
pub fn rule(id: &str) -> Option<&'static Rule> {
    rules().iter().find(|rule| rule.id == id)
}

impl Rule {
    /// The names of what Amsel tries against it, one after the other.
    pub fn attempts(&self) -> impl Iterator<Item = &str> {
        self.attempts.iter().map(|attempt| attempt.name.as_str())
    }

    fn holds(&self, signs: &Signs) -> bool {
        self.when.iter().all(|(name, how, expected)| match (signs.get(name.as_str()), how, expected) {
            (Some(Value::Word(is)), '=', Expected::Word(word)) => is == word,
            (Some(Value::Flag(is)), '=', Expected::Flag(flag)) => is == flag,
            (Some(Value::Number(is)), '>', Expected::Number(limit)) => is > limit,
            (Some(Value::Number(is)), '<', Expected::Number(limit)) => is < limit,
            _ => false,
        })
    }
}

/// What happens to a trouble.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Found,
    /// Amsel does this now.
    Try(&'static str),
    /// Amsel cannot repair it: tell the person.
    Advise,
    /// It is gone, after this attempt if there was one. `told` says whether the person knew of it.
    Over {
        helped: Option<&'static str>,
        told: bool,
    },
}

impl Step {
    /// Its name, and the attempt which belongs to it.
    pub fn words(self) -> (&'static str, Option<&'static str>) {
        match self {
            Step::Found => ("found", None),
            Step::Try(what) => ("try", Some(what)),
            Step::Advise => ("advise", None),
            Step::Over { helped, .. } => ("over", helped),
        }
    }
}

#[derive(Default)]
struct State {
    /// Since when the rule holds, or since when it does not hold any more.
    since: Option<Duration>,
    good: Option<Duration>,
    found: bool,
    told: bool,
    /// When the next attempt may follow.
    next: Duration,
    last: Option<&'static str>,
    /// Attempts within `memory`, and when the person was told last.
    tried: Vec<(Duration, &'static str)>,
    spoke: Option<Duration>,
}

/// Judges the signs by the rules.
pub struct Doctor {
    rules: &'static Rules,
    states: Vec<State>,
}

impl Default for Doctor {
    fn default() -> Self {
        Doctor::new(&HOST)
    }
}

impl Doctor {
    fn new(rules: &'static Rules) -> Self {
        Doctor { rules, states: rules.rules.iter().map(|_| State::default()).collect() }
    }

    /// What follows from the signs at the time `now`, which only ever grows. The page has the same
    /// function, see `judge` in web/index.html.
    pub fn judge(&mut self, now: Duration, signs: &Signs) -> Vec<(&'static Rule, Step)> {
        let mut steps = Vec::new();
        let Rules { memory, quiet, rules } = self.rules;
        for (rule, s) in rules.iter().zip(&mut self.states) {
            if !rule.holds(signs) {
                s.since = None;
                if s.found && now - *s.good.get_or_insert(now) >= rule.clear {
                    steps.push((rule, Step::Over { helped: s.last, told: s.told }));
                    (s.found, s.told, s.last) = (false, false, None);
                    if rule.fresh {
                        s.tried.clear();
                    }
                }
                continue;
            }
            s.good = None;
            if !s.found {
                if now - *s.since.get_or_insert(now) < rule.hold {
                    continue;
                }
                (s.found, s.next) = (true, now);
                steps.push((rule, Step::Found));
            }
            if s.told || now < s.next {
                continue;
            }
            s.tried.retain(|(at, _)| now - *at < *memory);
            let left = |a: &&Attempt| s.tried.iter().filter(|(_, name)| *name == a.name).count() < a.most;
            if let Some(attempt) = rule.attempts.iter().find(left) {
                s.tried.push((now, &attempt.name));
                s.last = Some(&attempt.name);
                s.next = now + attempt.wait;
                steps.push((rule, Step::Try(&attempt.name)));
            } else if s.spoke.is_none_or(|at| now - at >= *quiet) {
                (s.told, s.spoke, s.last) = (true, Some(now), None);
                steps.push((rule, Step::Advise));
            }
        }
        steps
    }

    /// The one trouble the person should know of now.
    pub fn advice(&self) -> Option<&'static Rule> {
        self.rules.rules.iter().zip(&self.states).find(|(_, s)| s.told).map(|(rule, _)| rule)
    }
}

/// The last minutes of a call, for a report.
#[derive(Default, Debug)]
pub struct Timeline {
    /// The random names of the connections, by which the reports of both sides belong together.
    calls: Vec<String>,
    /// The moment both sides count from: when the connection stood.
    began: Option<Instant>,
    entries: VecDeque<(Instant, Vec<(&'static str, Value)>)>,
    /// The report the guest has sent, cut down to what a report may hold.
    other: Option<Json>,
    /// This side has opened a link, so its report is the one of a guest.
    joined: bool,
}

impl Timeline {
    const KEEP: Duration = Duration::from_secs(600);
    const MOST: usize = 600;

    /// A connection with this name stands.
    pub fn connected(&mut self, name: &str) {
        self.began.get_or_insert_with(Instant::now);
        if is_name(name) && self.calls.len() < 64 {
            self.calls.push(name.to_owned());
        }
        self.note(&[("path", Value::Word("connected"))]);
    }

    /// This side has opened the link of the other one.
    pub fn join(&mut self) {
        self.joined = true;
    }

    /// Remembers these values, as far as a report may hold them.
    pub fn note(&mut self, values: &[(&'static str, Value)]) {
        let now = Instant::now();
        let kept: Vec<_> = values.iter().copied().filter(|(name, value)| allowed(name, value)).collect();
        if !kept.is_empty() {
            self.entries.push_back((now, kept));
        }
        while self.entries.len() > Self::MOST
            || self.entries.front().is_some_and(|(at, _)| now.duration_since(*at) > Self::KEEP)
        {
            self.entries.pop_front();
        }
    }

    /// Remembers a step of the doctor.
    pub fn step(&mut self, rule: &'static Rule, step: Step) {
        let (name, attempt) = step.words();
        let mut values = vec![("trouble", Value::Word(&rule.id)), ("step", Value::Word(name))];
        let key = if name == "over" { "helped" } else { "do" };
        values.extend(attempt.map(|what| (key, Value::Word(what))));
        self.note(&values);
    }

    /// Keeps a report of the other side, and nothing of it which is not on the list: whoever is
    /// there can send whatever they like. False if it is none.
    pub fn other_sent(&mut self, report: &[u8]) -> bool {
        let side = if self.joined { "host" } else { "guest" };
        let Ok(sent) = serde_json::from_slice::<Json>(report) else { return false };
        if sent["report"] != "amsel" || sent["side"] != side {
            return false;
        }
        let entries = list(&sent["timeline"]);
        let timeline: Vec<Json> = entries[entries.len().saturating_sub(Self::MOST)..]
            .iter()
            .filter_map(|entry| {
                let kept = entry.as_object()?.iter().filter(|(name, value)| match value {
                    _ if *name == "at" => value.is_number(),
                    Json::String(word) => known(name) && is_word(word),
                    Json::Number(_) | Json::Bool(_) => known(name),
                    _ => false,
                });
                Some(
                    kept.map(|(name, value)| (name.clone(), value.clone()))
                        .collect::<serde_json::Map<_, _>>(),
                )
            })
            .map(Json::Object)
            .collect();
        let calls: Vec<&Json> =
            list(&sent["calls"]).iter().filter(|c| c.as_str().is_some_and(is_name)).take(64).collect();
        let mut kept = json!({
            "report": "amsel", "format": 1, "side": side,
            "calls": calls, "made": sent["made"].as_u64(), "timeline": timeline,
        });
        // A browser names none.
        if let Some(version) = sent["version"].as_str().filter(|version| is_version(version)) {
            kept["version"] = json!(version);
        }
        self.other = Some(kept);
        true
    }

    /// The random name of the first connection of the call, once there was one.
    pub fn call(&self) -> Option<&str> {
        self.calls.first().map(String::as_str)
    }

    /// The report of this side and, under its name, the one of the other side if it has sent it.
    pub fn report(&self, version: &str) -> Json {
        let mut report = self.own_report(version);
        if let Some(other) = &self.other
            && let Some(side) = other["side"].as_str()
        {
            report[side] = other.clone();
        }
        report
    }

    /// The report of this side. Everything in it is a number, a flag or a word of the list.
    pub fn own_report(&self, version: &str) -> Json {
        let began = self.began.or(self.entries.front().map(|(at, _)| *at)).unwrap_or_else(Instant::now);
        let timeline: Vec<Json> = self
            .entries
            .iter()
            .map(|(at, values)| {
                let after = at.saturating_duration_since(began).as_secs_f64()
                    - began.saturating_duration_since(*at).as_secs_f64();
                let mut entry = json!({ "at": (after * 10.0).round() / 10.0 });
                for (name, value) in values {
                    entry[*name] = match value {
                        Value::Word(word) => json!(word),
                        Value::Number(n) => json!((n * 1000.0).round() / 1000.0),
                        Value::Flag(flag) => json!(flag),
                    };
                }
                entry
            })
            .collect();
        let made = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        json!({
            "report": "amsel", "format": 1, "side": if self.joined { "guest" } else { "host" }, "version": version,
            "calls": self.calls, "made": made, "timeline": timeline,
        })
    }
}

/// Whether this is a random name of a connection.
fn is_name(name: &str) -> bool {
    name.len() == 16 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether this is a version as Amsel writes it, such as 1.2.3: three short numbers, so that no
/// address and no words get through.
fn is_version(version: &str) -> bool {
    let number = |part: &str| (1..=4).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
    version.split('.').count() == 3 && version.split('.').all(number)
}

/// Whether a report may hold a value with this name.
fn known(name: &str) -> bool {
    list(&LIST["values"]).iter().any(|v| v == name)
}

/// Whether a report may hold this word.
fn is_word(word: &str) -> bool {
    static WORDS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
        let list: &'static Json = &LIST;
        let words = self::list(&list["words"]).iter().filter_map(Json::as_str);
        let rules = self::list(&list["rules"]).iter().flat_map(|rule| {
            let conditions = self::list(&rule["when"]).iter().filter_map(|c| c[2].as_str());
            let attempts = self::list(&rule["try"]).iter().filter_map(|a| a["do"].as_str());
            rule["id"].as_str().into_iter().chain(conditions).chain(attempts)
        });
        words.chain(rules).collect()
    });
    WORDS.contains(&word)
}

/// Whether a report may hold this value.
fn allowed(name: &str, value: &Value) -> bool {
    known(name)
        && match value {
            Value::Word(word) => is_word(word),
            Value::Number(n) => n.is_finite(),
            Value::Flag(_) => true,
        }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// The vectors live as long as the test, like the rules.
    fn vectors() -> &'static Json {
        static VECTORS: LazyLock<Json> = LazyLock::new(|| {
            serde_json::from_str(include_str!("../../tests/vectors/troubles.json")).unwrap()
        });
        &VECTORS
    }

    fn signs(from: &'static Json) -> Signs {
        let value = |v: &'static Json| match v {
            Json::Bool(flag) => Value::Flag(*flag),
            Json::Number(n) => Value::Number(n.as_f64().unwrap()),
            other => Value::Word(other.as_str().unwrap()),
        };
        from.as_object().unwrap().iter().map(|(name, v)| (name.as_str(), value(v))).collect()
    }

    /// Runs a vector as the page does in tests/test_page.py: one judgement a second.
    fn run(vector: &'static Json, side: &str) -> Vec<Json> {
        let mut doctor = Doctor::new(Box::leak(Box::new(Rules::of(side))));
        let (mut found, mut now) = (Vec::new(), Signs::new());
        let changes = vector["signs"].as_object().unwrap();
        for second in 0..=vector["seconds"].as_u64().unwrap() {
            if let Some(changed) = changes.get(&second.to_string()) {
                now = signs(&vectors()["good"]);
                now.extend(signs(changed));
            }
            for (rule, step) in doctor.judge(Duration::from_secs(second), &now) {
                found.push(match step {
                    Step::Found => json!([second, rule.id, "found"]),
                    Step::Try(what) => json!([second, rule.id, "try", what]),
                    Step::Advise => json!([second, rule.id, "advise"]),
                    Step::Over { helped, told } => json!([second, rule.id, "over", helped, told]),
                });
            }
        }
        found
    }

    #[test]
    fn both_sides_judge_by_the_vectors() {
        let mut seen = BTreeSet::new();
        for vector in list(&vectors()["cases"]) {
            for side in list(&vector["sides"]) {
                let side = side.as_str().unwrap();
                let found = run(vector, side);
                assert_eq!(found, list(&vector["steps"]), "{}, {side}: {found:?}", vector["name"]);
                seen.extend(found.iter().map(|s| (side.to_owned(), text(&s[1]))));
            }
        }
        for side in ["host", "guest"] {
            for rule in Rules::of(side).rules {
                assert!(
                    seen.contains(&(side.to_owned(), rule.id.clone())),
                    "no vector for {} on {side}",
                    rule.id
                );
            }
        }
    }

    #[test]
    fn half_an_hour_without_a_trouble_says_nothing() {
        let good = signs(&vectors()["good"]);
        for side in ["host", "guest"] {
            let mut doctor = Doctor::new(Box::leak(Box::new(Rules::of(side))));
            for second in 0..1800 {
                assert!(doctor.judge(Duration::from_secs(second), &good).is_empty());
            }
            assert!(
                doctor.judge(Duration::from_secs(1800), &Signs::new()).is_empty(),
                "nothing known, nothing said"
            );
        }
    }

    #[test]
    fn the_first_rule_of_the_list_is_told() {
        let mut doctor = Doctor::default();
        let both = Signs::from([
            ("path", Value::Word("up")),
            ("limited_by", Value::Word("network")),
            ("loss_in", Value::Number(0.2)),
        ]);
        for second in 0..12 {
            doctor.judge(Duration::from_secs(second), &both);
        }
        assert_eq!(doctor.advice().unwrap().id, "loss");
    }

    #[test]
    fn a_report_holds_only_what_the_list_allows() {
        const MARKS: [&str; 6] =
            ["SECRETSECRET", "123 456", "192.0.2.7", "2001:db8::7", "Webcam of Alice", "/home/USER/x"];
        let mut timeline = Timeline::default();
        timeline.connected("0123456789abcdef");
        timeline.connected("https://example.org/#SECRETSECRET");
        for mark in MARKS {
            timeline.note(&[("camera", Value::Word(mark)), ("rtt_ms", Value::Number(12.0))]);
            timeline.note(&[(mark, Value::Number(1.0)), (mark, Value::Flag(true))]);
        }
        timeline.note(&[("loss_in", Value::Number(f64::NAN)), ("way", Value::Word("internet-v6"))]);
        timeline.step(&HOST.rules[0], Step::Try("reopen-camera"));
        let report = timeline.report("0.0.0");
        let said = report.to_string();
        for mark in MARKS {
            assert!(!said.contains(mark), "{said}");
        }
        assert_eq!(report["calls"], json!(["0123456789abcdef"]));
        let entries = list(&report["timeline"]);
        assert_eq!(entries.len(), 1 + 1 + MARKS.len() + 1 + 1, "{said}");
        assert_eq!(entries.last().unwrap()["do"], "reopen-camera");
    }

    #[test]
    fn a_guest_takes_the_report_of_a_host_only() {
        let mut timeline = Timeline::default();
        timeline.join();
        let sent = |side: &str| json!({"report": "amsel", "side": side, "timeline": []}).to_string();
        assert!(!timeline.other_sent(sent("guest").as_bytes()));
        assert!(timeline.other_sent(sent("host").as_bytes()));
        assert_eq!(timeline.report("0.0.0")["host"]["side"], "host");
    }

    #[test]
    fn a_report_of_the_guest_is_cut_down_to_the_list() {
        let mut timeline = Timeline::default();
        for junk in [&b""[..], b"{", b"[]", b"{\"report\":\"amsel\"}", &[b'['; 5000], b"\xff\xfe"] {
            assert!(!timeline.other_sent(junk));
        }
        assert!(timeline.report("0.0.0").get("guest").is_none());
        let mark = "\u{1b}[31mSECRET 192.0.2.7";
        let mut entries = vec![
            json!({"at": 1.5, "camera": "gone", "rtt_ms": 12, "online": true}),
            json!({"at": mark, "camera": mark, mark: 1, "path": [mark], "step": {mark: mark}}),
            json!(mark),
        ];
        let sent = |timeline: &[Json]| {
            json!({"report": "amsel", "side": "guest", "format": mark, "calls": [mark, "0123456789abcdef"],
                "made": 7, "timeline": timeline, mark: mark})
            .to_string()
        };
        assert!(timeline.other_sent(sent(&entries).as_bytes()));
        let report = timeline.report("0.0.0");
        assert!(!report.to_string().contains("SECRET"), "{report}");
        assert_eq!(report["guest"]["timeline"], json!([entries[0], {}]));
        assert_eq!(report["guest"]["calls"], json!(["0123456789abcdef"]));
        entries.resize(2 * Timeline::MOST, json!({"rtt_ms": 1}));
        assert!(timeline.other_sent(sent(&entries).as_bytes()));
        assert_eq!(list(&timeline.report("0.0.0")["guest"]["timeline"]).len(), Timeline::MOST);
    }

    #[test]
    fn a_version_of_the_other_side_is_kept_only_as_a_version() {
        let mut timeline = Timeline::default();
        let mut kept = |version: Json| {
            let sent = json!({"report": "amsel", "side": "guest", "version": version, "timeline": []});
            assert!(timeline.other_sent(sent.to_string().as_bytes()));
            timeline.report("0.0.0")["guest"].get("version").cloned()
        };
        assert_eq!(kept(json!("0.7.0")), Some(json!("0.7.0")));
        for version in ["", "1.2", "192.0.2.7", "0.7.0 SECRET", "10000.0.0", "1..2"] {
            assert_eq!(kept(json!(version)), None, "{version}");
        }
        assert_eq!(kept(json!(7)), None);
    }

    #[test]
    fn a_timeline_does_not_grow_forever() {
        let mut timeline = Timeline::default();
        for _ in 0..2 * Timeline::MOST {
            timeline.note(&[("rtt_ms", Value::Number(1.0))]);
        }
        assert_eq!(timeline.entries.len(), Timeline::MOST);
    }
}
