// SPDX-License-Identifier: GPL-3.0-or-later
//! Microphone and speaker over PipeWire, 48 kHz mono. One connection, made before the sandbox
//! closes; streams for other devices are opened on it later.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use pipewire as pw;
use pw::properties::properties;
use pw::spa;
use pw::spa::pod::Pod;

use amsel_core::media::{Audio, Play, Record};

/// A microphone or a speaker the person can choose. The name is shown on screen only.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Device {
    /// What PipeWire is asked to connect to.
    pub node: String,
    pub name: String,
}

#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub struct Devices {
    pub microphones: Vec<Device>,
    pub speakers: Vec<Device>,
}

enum Command {
    Start { record: Record, play: Play, microphone: Option<String>, speaker: Option<String> },
    Microphone(Option<String>),
    Speaker(Option<String>),
    Stop,
    Quit,
}

/// What the server answers with once the connection to it is broken.
const EPIPE: i32 = 32;

/// The handle of the sound thread.
pub struct Sound {
    commands: pw::channel::Sender<Command>,
    devices: Arc<Mutex<Devices>>,
    lost: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// Samples of 10 ms at 48 kHz: the latency asked for.
const QUANTUM: &str = "480/48000";

impl Sound {
    /// Connects to PipeWire and lists the devices. `changed` is called from the sound thread
    /// whenever a device comes or goes.
    pub fn connect(changed: impl Fn() + Send + 'static) -> Result<Sound> {
        let devices = Arc::new(Mutex::new(Devices::default()));
        let (commands, receiver) = pw::channel::channel::<Command>();
        let (ready, connected) = mpsc::channel::<Result<()>>();
        let lost = Arc::new(AtomicBool::new(false));
        let (shared, gone) = (devices.clone(), lost.clone());
        let thread = std::thread::Builder::new().name("sound".into()).spawn(move || {
            run(receiver, shared, gone, Box::new(changed), ready);
        })?;
        connected.recv_timeout(Duration::from_secs(5)).map_err(|_| anyhow!("PipeWire does not answer"))??;
        Ok(Sound { commands, devices, lost, thread: Some(thread) })
    }

    pub fn devices(&self) -> Devices {
        self.devices.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Audio for Sound {
    /// Opens microphone and speaker; an empty choice means the one of the system.
    fn start(&self, record: Record, play: Play, microphone: Option<String>, speaker: Option<String>) {
        let _ = self.commands.send(Command::Start { record, play, microphone, speaker });
    }

    fn choose_microphone(&self, node: Option<String>) {
        let _ = self.commands.send(Command::Microphone(node));
    }

    fn choose_speaker(&self, node: Option<String>) {
        let _ = self.commands.send(Command::Speaker(node));
    }

    fn stop(&self) {
        let _ = self.commands.send(Command::Stop);
    }

    fn lost(&self) -> bool {
        self.lost.load(Relaxed)
    }

    fn gone(&self, node: &str, microphone: bool) -> bool {
        let devices = self.devices();
        let there = if microphone { devices.microphones } else { devices.speakers };
        !there.iter().any(|device| device.node == node)
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A stream with its callbacks, which live as long as it does.
struct Stream {
    _listener: Box<dyn std::any::Any>,
    stream: pw::stream::StreamRc,
}

struct State {
    record: Option<Rc<RefCell<Record>>>,
    play: Option<Rc<RefCell<Play>>>,
    capture: Option<Stream>,
    playback: Option<Stream>,
}

fn format() -> Result<Vec<u8>> {
    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::S16LE);
    info.set_rate(48_000);
    info.set_channels(1);
    let object = spa::pod::Object {
        type_: spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
        id: spa::param::ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    };
    let bytes = spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &spa::pod::Value::Object(object),
    )
    .map_err(|e| anyhow!("{e:?}"))?;
    Ok(bytes.0.into_inner())
}

fn stream(core: &pw::core::CoreRc, capture: bool, target: Option<&str>) -> Result<pw::stream::StreamRc> {
    let mut properties = properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => if capture { "Capture" } else { "Playback" },
        *pw::keys::MEDIA_ROLE => "Communication",
        *pw::keys::NODE_LATENCY => QUANTUM,
        *pw::keys::APP_NAME => "Amsel",
    };
    if let Some(target) = target {
        properties.insert("target.object", target);
    }
    let name = if capture { "amsel-microphone" } else { "amsel-speaker" };
    pw::stream::StreamRc::new(core.clone(), name, properties).context("PipeWire stream")
}

fn connect(stream: &pw::stream::StreamRc, direction: spa::utils::Direction) -> Result<()> {
    let format = format()?;
    let mut params = [Pod::from_bytes(&format).context("format")?];
    stream
        .connect(
            direction,
            None,
            pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS,
            &mut params,
        )
        .context("PipeWire connect")
}

fn capture(core: &pw::core::CoreRc, target: Option<&str>, record: Rc<RefCell<Record>>) -> Result<Stream> {
    let stream = stream(core, true, target)?;
    let listener = stream
        .add_local_listener_with_user_data(Vec::<i16>::new())
        .process(move |stream, samples| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            let Some(data) = buffer.datas_mut().first_mut() else { return };
            let (offset, size) = (data.chunk().offset() as usize, data.chunk().size() as usize);
            let Some(bytes) = data.data() else { return };
            let Some(sound) = bytes.get(offset..offset + size) else { return };
            samples.clear();
            samples.extend(sound.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])));
            (record.borrow_mut())(samples);
        })
        .register()
        .context("PipeWire listener")?;
    connect(&stream, spa::utils::Direction::Input)?;
    Ok(Stream { _listener: Box::new(listener), stream })
}

fn playback(core: &pw::core::CoreRc, target: Option<&str>, play: Rc<RefCell<Play>>) -> Result<Stream> {
    let stream = stream(core, false, target)?;
    let listener = stream
        .add_local_listener_with_user_data(Vec::<i16>::new())
        .process(move |stream, samples| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            // Frames the sound card asks for now; 10 ms if it does not say.
            let asked = buffer.requested() as usize;
            let Some(data) = buffer.datas_mut().first_mut() else { return };
            let frames = data.data().map_or(0, |bytes| bytes.len() / 2);
            let frames = if asked == 0 { frames.min(480) } else { frames.min(asked) };
            samples.clear();
            samples.resize(frames, 0);
            (play.borrow_mut())(samples);
            if let Some(bytes) = data.data() {
                for (to, from) in bytes.chunks_exact_mut(2).zip(samples.iter()) {
                    to.copy_from_slice(&from.to_le_bytes());
                }
            }
            let chunk = data.chunk_mut();
            *chunk.offset_mut() = 0;
            *chunk.stride_mut() = 2;
            *chunk.size_mut() = 2 * frames as u32;
        })
        .register()
        .context("PipeWire listener")?;
    connect(&stream, spa::utils::Direction::Output)?;
    Ok(Stream { _listener: Box::new(listener), stream })
}

impl State {
    fn open(&mut self, core: &pw::core::CoreRc, capturing: bool, target: Option<String>) {
        let target = target.as_deref();
        // A device which cannot be opened leaves the call without it; the choice stays open.
        if capturing {
            if let Some(old) = self.capture.take() {
                let _ = old.stream.disconnect();
            }
            self.capture = self.record.clone().and_then(|r| capture(core, target, r).ok());
        } else {
            if let Some(old) = self.playback.take() {
                let _ = old.stream.disconnect();
            }
            self.playback = self.play.clone().and_then(|p| playback(core, target, p).ok());
        }
    }
}

/// What a node is, from its properties: a microphone or a speaker.
fn device(properties: &spa::utils::dict::DictRef) -> Option<(bool, Device)> {
    let microphone = match properties.get("media.class")? {
        "Audio/Source" | "Audio/Source/Virtual" => true,
        "Audio/Sink" => false,
        _ => return None,
    };
    let node = properties.get("node.name")?.to_string();
    let name = properties
        .get("node.description")
        .or_else(|| properties.get("node.nick"))
        .unwrap_or(&node)
        .to_string();
    Some((microphone, Device { node, name }))
}

fn run(
    receiver: pw::channel::Receiver<Command>,
    devices: Arc<Mutex<Devices>>,
    lost: Arc<AtomicBool>,
    changed: Box<dyn Fn()>,
    ready: mpsc::Sender<Result<()>>,
) {
    let setup = || -> Result<_> {
        pw::init();
        let mainloop = pw::main_loop::MainLoopRc::new(None).context("PipeWire loop")?;
        let context = pw::context::ContextRc::new(&mainloop, None).context("PipeWire context")?;
        let core = context.connect_rc(None).context("PipeWire connect")?;
        let registry = core.get_registry_rc().context("PipeWire registry")?;
        Ok((mainloop, context, core, registry))
    };
    let (mainloop, _context, core, registry) = match setup() {
        Ok(all) => all,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };

    // Kind and node of every device by its id.
    type Nodes = BTreeMap<u32, (bool, Device)>;
    let nodes: Rc<RefCell<Nodes>> = Rc::default();
    let changed: Rc<dyn Fn()> = changed.into();
    let publish = {
        let (devices, changed) = (devices.clone(), changed.clone());
        move |nodes: &Nodes| {
            let pick = |microphone: bool| {
                nodes.values().filter(|(m, _)| *m == microphone).map(|(_, d)| d.clone()).collect()
            };
            let new = Devices { microphones: pick(true), speakers: pick(false) };
            let mut held = devices.lock().unwrap_or_else(|e| e.into_inner());
            if *held != new {
                *held = new;
                drop(held);
                changed();
            }
        }
    };
    let publish = Rc::new(publish);
    let (added, publish_added) = (nodes.clone(), publish.clone());
    let (removed, publish_removed) = (nodes.clone(), publish.clone());
    let _registry = registry
        .add_listener_local()
        .global(move |global| {
            if global.type_ == pw::types::ObjectType::Node
                && let Some(found) = global.props.and_then(device)
            {
                added.borrow_mut().insert(global.id, found);
                publish_added(&added.borrow());
            }
        })
        .global_remove(move |id| {
            if removed.borrow_mut().remove(&id).is_some() {
                publish_removed(&removed.borrow());
            }
        })
        .register();

    // The devices are known once the server has answered what was asked so far.
    let pending = match core.sync(0) {
        Ok(seq) => seq,
        Err(e) => {
            let _ = ready.send(Err(e.into()));
            return;
        }
    };
    let waiting = Rc::new(RefCell::new(Some(ready)));
    let done = waiting.clone();
    let _core = core
        .add_listener_local()
        .done(move |id, seq| {
            if id == pw::core::PW_ID_CORE
                && seq == pending
                && let Some(ready) = done.borrow_mut().take()
            {
                let _ = ready.send(Ok(()));
            }
        })
        // The server is gone, as after a restart. The rights given up before the call do not
        // allow a new connection, so the person is told.
        .error(move |id, _, result, _| {
            if id == pw::core::PW_ID_CORE && result == -EPIPE {
                lost.store(true, Relaxed);
            }
        })
        .register();

    let state = Rc::new(RefCell::new(State { record: None, play: None, capture: None, playback: None }));
    let (held, loop_ref, core_ref) = (state.clone(), mainloop.clone(), core.clone());
    let _attached = receiver.attach(mainloop.loop_(), move |command| {
        let mut state = held.borrow_mut();
        match command {
            Command::Start { record, play, microphone, speaker } => {
                state.record = Some(Rc::new(RefCell::new(record)));
                state.play = Some(Rc::new(RefCell::new(play)));
                state.open(&core_ref, false, speaker);
                state.open(&core_ref, true, microphone);
            }
            Command::Microphone(node) => state.open(&core_ref, true, node),
            Command::Speaker(node) => state.open(&core_ref, false, node),
            Command::Stop => {
                *state = State { record: None, play: None, capture: None, playback: None };
            }
            Command::Quit => loop_ref.quit(),
        }
    });
    mainloop.run();
}
