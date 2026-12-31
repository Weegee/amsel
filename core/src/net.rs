// SPDX-License-Identifier: GPL-3.0-or-later
//! WebRTC transport: one UDP port, one other side, H.264 and Opus in and out. This device either made
//! the link and waits for its guest, or is the guest itself.
//!
//! str0m does no I/O itself. The first packet of a guest carries everything that is needed to
//! create the session, see `link.rs`; until then nothing is answered.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv6Addr, SocketAddr, UdpSocket};
use std::os::fd::{AsFd, OwnedFd};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, bail, ensure};
use aws_lc_rs::digest;
use rustix::event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll};
use rustix::time::{ClockId, clock_gettime};
use str0m::bwe::{Bitrate, BweKind};
use str0m::channel::{ChannelConfig, ChannelId};
use str0m::config::{DtlsCert, DtlsVersion, Fingerprint};
use str0m::crypto::CryptoProvider;
use str0m::format::{Codec, FormatParams};
use str0m::ice::IceCreds;
use str0m::media::{Frequency, KeyframeRequestKind, MediaKind, MediaTime, Mid, Pt};
use str0m::net::{Protocol, Receive};
use str0m::rtp::{Extension, ExtensionMap};
use str0m::{Candidate, Event, Input, Output, Rtc, RtcConfig};

use crate::Trouble;
use crate::dtls::{self, Transport};
use crate::keys::guest::{Hello, finish, hello};
use crate::keys::{Exchange, Keys};
use crate::link::{ANNOUNCED, Guest, Invite, Link, NAMED, Refusal};
use crate::media::{Frame, Kind};
use crate::meet::{Line, Order};
use crate::near::{self, Ear, OPENER};
use crate::pair::{Standing, Talk};
use crate::place::{Kind as Interface, Place, Segment, Turned, Vpn, is_near};
use crate::sframe::{self, Opener, Sealer};
use crate::turn::Access;
use crate::ways::{Heard, PATIENCE, PUBLIC, Plan, Reach, Scout, Ways, public};

/// SSRCs of what the native side sends; the guest page does not need to know them.
const AUDIO: u32 = 0x1a11_a001;
const VIDEO: u32 = 0x1a11_a002;
const RTX: u32 = 0x1a11_a003;
/// The same for what a guest sends which is Amsel itself, and its numbers for the rest. They are
/// free to choose; a browser takes others.
const GUEST_SSRCS: [u32; 3] = [0x1a11_b001, 0x1a11_b002, 0x1a11_b003];
const GUEST_OPUS: u8 = 111;
const GUEST_H264: u8 = 108;
const GUEST_RTX: u8 = 109;
const GUEST_MID: u8 = 4;
const GUEST_TWCC: u8 = 3;
/// How long a guest waits for the first answer, and how long between two connections it opens.
const ANSWER: Duration = Duration::from_secs(30);
const AGAIN: Duration = Duration::from_secs(8);
/// A guest tries for so long without the TURN server of the link, so that no server sees a call
/// which does not need it.
const DETOUR: Duration = Duration::from_secs(4);
/// The same for the public servers of the meeting place, see `meet.rs`.
const MEET: Duration = Duration::from_secs(2);
/// How long a guest waits for the answer of a STUN server before it names only what it knows.
const PLACED: Duration = Duration::from_millis(1500);
/// How long an invited guest may take to finish the handshake.
const HANDSHAKE: Duration = Duration::from_secs(15);
/// Silence after which a call counts as interrupted, and after which the guest may replace the
/// connection with a new one.
const QUIET: Duration = Duration::from_secs(3);
/// How long the connection may be gone before the call counts as lost.
const LOST: Duration = Duration::from_secs(30);
/// Connections one guest may open during a call.
const RECONNECTS: usize = 64;
/// How long a link admits a guest.
const VALID: Duration = Duration::from_secs(3600);
/// Signature checks per second for one source and for all of them. The total is far above what a
/// guest needs, so that a flood cannot easily lock the guest out.
const CHECKS_PER_SOURCE: u32 = 50;
const CHECKS: u32 = 20_000;
/// Sources counted on their own.
const SOURCES: usize = 1024;
/// Refusals remembered, so that each is reported once.
const REMEMBER: usize = 64;
/// Key agreements one link answers. Each is one guess at the six digits of the check code.
const AGREEMENTS: u32 = 64;
/// Addresses of one guest the relay may name.
const SEEN: usize = 8;
/// Places in the own network a guest may name for one link.
const PLACES: usize = 32;
/// Bytes of the longest message of the key agreement.
const MESSAGE: u32 = 4096;

/// Sends messages into a loop that sleeps in `Host::wait`.
pub struct Post<T> {
    tx: Sender<T>,
    fd: Arc<OwnedFd>,
}

impl<T> Clone for Post<T> {
    fn clone(&self) -> Self {
        Post { tx: self.tx.clone(), fd: self.fd.clone() }
    }
}

impl<T> Post<T> {
    /// Returns false once the receiving loop is gone.
    pub fn send(&self, msg: T) -> bool {
        self.tx.send(msg).is_ok() && rustix::io::write(&*self.fd, &1u64.to_ne_bytes()).is_ok()
    }
}

pub struct Inbox<T> {
    rx: Receiver<T>,
    fd: Arc<OwnedFd>,
}

impl<T> Inbox<T> {
    pub fn take(&self) -> Option<T> {
        self.rx.try_recv().ok()
    }

    /// Waits for the next one, for a thread which does nothing else. None once nobody can send.
    pub fn next(&self) -> Option<T> {
        self.rx.recv().ok()
    }

    /// Hears the bell, so that the next `poll` waits again.
    fn calm(&self) {
        let _ = rustix::io::read(&*self.fd, &mut [0u8; 8]);
    }
}

pub fn mailbox<T>() -> Result<(Post<T>, Inbox<T>)> {
    let fd = Arc::new(eventfd(0, EventfdFlags::NONBLOCK | EventfdFlags::CLOEXEC)?);
    let (tx, rx) = channel();
    Ok((Post { tx, fd: fd.clone() }, Inbox { rx, fd }))
}

/// Decides which incoming frames may reach the decoder. At the start and after a gap it holds
/// frames back until a keyframe arrives, and keeps asking for one.
#[derive(Default)]
pub struct Gate {
    open: bool,
    asked: Option<Instant>,
    /// Round trip to the guest, once known.
    pub round_trip: Option<Duration>,
}

impl Gate {
    /// Time until the request is repeated: long enough for the answer to have arrived.
    fn repeat(&self) -> Duration {
        let slowest = Duration::from_millis(500);
        self.round_trip
            .map_or(slowest, |t| (t * 2 + Duration::from_millis(100)).clamp(slowest * 2 / 5, slowest))
    }

    /// Holds everything back again, until the next keyframe.
    pub fn lost(&mut self) {
        self.open = false;
    }

    /// Returns whether to show the frame and whether to ask for a keyframe now.
    pub fn check(&mut self, keyframe: bool, contiguous: bool, now: Instant) -> (bool, bool) {
        self.open = keyframe || (self.open && contiguous);
        if self.open {
            self.asked = None;
            return (true, false);
        }
        let ask = self.asked.is_none_or(|t| now >= t + self.repeat());
        if ask {
            self.asked = Some(now);
        }
        (false, ask)
    }
}

/// How well the call goes, without any address.
#[derive(Default, Clone, Copy, Debug)]
pub struct Quality {
    pub rtt_ms: Option<u64>,
    /// Share of the packets lost towards the guest and from the guest, 0 to 1.
    pub loss_out: Option<f32>,
    pub loss_in: Option<f32>,
    pub estimate_kbit: Option<u32>,
    /// Packets of the picture the guest asked for again, and full pictures it asked for.
    pub nacks: u64,
    pub keyframes_asked: u64,
    /// "local", "internet-v4", "internet-v6", or "relay" over a TURN server.
    pub path: Option<&'static str>,
    /// "wlan", "lan", "mobile", "tunnel" or "other": what the packets of the call leave through.
    pub interface: Option<&'static str>,
    /// Frames encrypted for the guest, decrypted from the guest, and refused.
    pub sealed: u64,
    pub opened: u64,
    pub refused: u64,
    /// Which check the last refused one failed, never a byte of it.
    pub why: Option<(Kind, &'static str)>,
    /// How the packets below them are protected, once the handshake is done.
    pub transport: Option<Transport>,
}

/// How the guest at `remote` is reached from a computer with these addresses.
pub fn path_to(remote: IpAddr, own: &[IpAddr]) -> &'static str {
    let network = |a: &Ipv6Addr| a.segments()[..4].to_vec();
    match remote.to_canonical() {
        ip if is_near(ip) => "local",
        IpAddr::V4(_) => "internet-v4",
        // Two global addresses with the same first half are in the same network.
        IpAddr::V6(a) if own.iter().any(|o| matches!(o, IpAddr::V6(o) if network(o) == network(&a))) => {
            "local"
        }
        IpAddr::V6(_) => "internet-v6",
    }
}

/// Binds one socket per address, all on the same port. An address that is not ours (the public
/// one of a router) only goes into the link; the own address of that family is bound for it.
fn bind(addresses: &[IpAddr], port: u16) -> Result<Vec<(UdpSocket, SocketAddr)>> {
    let mut sockets: Vec<(UdpSocket, SocketAddr)> = Vec::new();
    let mut port = port;
    let mut open = |ip: IpAddr, sockets: &mut Vec<(UdpSocket, SocketAddr)>| -> Result<bool> {
        if sockets.iter().any(|(_, a)| a.ip() == ip) {
            return Ok(true);
        }
        match UdpSocket::bind((ip, port)) {
            Ok(socket) => {
                socket.set_nonblocking(true)?;
                let address = socket.local_addr()?;
                port = address.port();
                sockets.push((socket, address));
                Ok(true)
            }
            Err(e) if e.kind() == ErrorKind::AddrNotAvailable => Ok(false),
            Err(e) if e.kind() == ErrorKind::AddrInUse => Err(Trouble::PortInUse.into()),
            Err(e) => Err(e).context(Trouble::Port),
        }
    };
    let mut elsewhere = Vec::new();
    for &ip in addresses {
        if !open(ip, &mut sockets)? {
            elsewhere.push(ip.is_ipv4());
        }
    }
    if !elsewhere.is_empty() {
        for ip in Place::find(&[]).outward.into_iter().filter(|ip| elsewhere.contains(&ip.is_ipv4())) {
            open(ip, &mut sockets)?;
        }
    }
    if sockets.is_empty() {
        bail!(Trouble::NoAddress);
    }
    Ok(sockets)
}

/// Opens the sockets for a place: first those which reach the internet, whose number comes back as
/// well, then those for the home network alone. An address there which cannot be opened is left out.
fn settle(place: &mut Place, port: u16) -> Result<(Vec<(UdpSocket, SocketAddr)>, usize)> {
    let mut sockets = if place.outward.is_empty() { Vec::new() } else { bind(&place.outward, port)? };
    let outward = sockets.len();
    place.near.retain(|&ip| {
        let port = sockets.first().map_or(port, |(_, a)| a.port());
        let Ok(more) = bind(&[ip], port) else { return false };
        // Another address than this one is no help.
        let own = more.into_iter().filter(|(_, a)| a.ip() == ip).collect::<Vec<_>>();
        let opened = !own.is_empty();
        sockets.extend(own);
        opened
    });
    if sockets.is_empty() {
        bail!(Trouble::NoAddress);
    }
    Ok((sockets, outward))
}

/// The port of every call whose port nobody has named, so that one lasting rule of a firewall is
/// enough. It is not assigned by IANA, and below 32768, where Linux begins to give ports to
/// whoever asks for any, so that it is hardly ever taken.
pub const PORT: u16 = 27843;

/// Like `settle`, with this port or a free one if another program has it on any of the addresses.
fn settle_usual(place: &mut Place, usual: u16) -> Result<(Vec<(UdpSocket, SocketAddr)>, usize)> {
    let in_use =
        |ip: &IpAddr| matches!(UdpSocket::bind((*ip, usual)), Err(e) if e.kind() == ErrorKind::AddrInUse);
    if !place.outward.iter().chain(&place.near).any(in_use) {
        let near = place.near.clone();
        match settle(place, usual) {
            // An address from the command line may lead to one which was not looked at above.
            Err(e) if matches!(e.downcast_ref(), Some(Trouble::PortInUse)) => place.near = near,
            settled => return settled,
        }
    }
    settle(place, 0)
}

/// Limits how many packets of strangers are looked at, in windows of one second.
#[derive(Default)]
struct Limiter {
    since: Option<Instant>,
    total: u32,
    sources: HashMap<IpAddr, u32>,
}

impl Limiter {
    fn allow(&mut self, source: IpAddr, now: Instant) -> bool {
        if self.since.is_none_or(|t| now >= t + Duration::from_secs(1)) {
            self.since = Some(now);
            self.total = 0;
            self.sources.clear();
        }
        if self.total >= CHECKS {
            return false;
        }
        // One machine has a whole /64 of IPv6 addresses.
        let key = match source.to_canonical() {
            IpAddr::V6(a) => IpAddr::V6(Ipv6Addr::from_bits(a.to_bits() & !u128::from(u64::MAX))),
            v4 => v4,
        };
        if self.sources.len() < SOURCES || self.sources.contains_key(&key) {
            let count = self.sources.entry(key).or_default();
            if *count >= CHECKS_PER_SOURCE {
                return false;
            }
            *count += 1;
        }
        self.total += 1;
        true
    }
}

pub enum Happening {
    /// Each guest is reported at most once per reason.
    Refused(Reason),
    Connected,
    Media {
        kind: Kind,
        frame: Frame,
        keyframe: bool,
        contiguous: bool,
        /// When the guest took it, in nanoseconds since 1970, once the guest told its clock.
        captured: Option<u64>,
    },
    KeyframeWanted,
    /// The guest sent something unreadable; the picture needs a keyframe.
    Damaged,
    /// Nobody joined in time; the link admits nobody any more.
    Expired,
    /// Nothing has come from the guest for some seconds.
    Interrupted,
    /// The guest is back.
    Resumed,
    /// As a guest: there is no connection and there will be none.
    Failed(Trouble),
    /// What the bandwidth estimation allows for video, in kbit/s.
    Estimate(u32),
    /// The other side has sent its report: a guest because the person there chose to, or, with
    /// `by_itself`, either side as part of the exchange. What is in it is not checked yet.
    Report {
        text: Vec<u8>,
        by_itself: bool,
    },
    /// Which devices of the other side are on.
    Theirs(Devices),
    /// As a guest: the other side takes reports by itself, and has said so.
    Collects,
    /// As a guest: the other side has our report.
    ReportArrived,
    /// Somebody who becomes a contact said this, see `pair.rs`.
    Contact(Vec<u8>),
    Closed(End),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Reason {
    WrongSecret,
    Busy,
    /// The key agreement failed.
    Unconfirmed,
}

impl Reason {
    pub fn word(self) -> &'static str {
        match self {
            Reason::WrongSecret => "wrong-secret",
            Reason::Busy => "busy",
            Reason::Unconfirmed => "unconfirmed",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    /// The other side hung up.
    Guest,
    /// The connection broke off.
    Lost,
}

/// Whether an error on a UDP socket only tells that packets did not get through; ICE notices
/// when the other side stays away.
fn passing(error: ErrorKind) -> bool {
    use ErrorKind::*;
    matches!(error, ConnectionRefused | ConnectionReset | HostUnreachable | NetworkUnreachable | NetworkDown)
}

fn mids() -> (Mid, Mid) {
    // The guest page numbers its media sections in this order.
    ("0".into(), "1".into())
}

/// The time of the sender's clock at which the frame with the RTP time `ticks` was taken, from
/// its last report, which holds the time and the RTP time of one moment. Both streams share that
/// clock, so that the picture can wait for its sound.
fn capture_time(report: SystemTime, report_ticks: u64, ticks: u64, rate: u32) -> Option<u64> {
    let since = report.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_nanos() as i64;
    // RTP times are 32 bits and wrap; the report is never far from the frame.
    let delta = (ticks as u32).wrapping_sub(report_ticks as u32) as i32;
    u64::try_from(since + i64::from(delta) * 1_000_000_000 / i64::from(rate)).ok()
}

/// The settings both ends of a session share: what the guest told decides the numbers.
fn config(guest: &Guest, provider: &Arc<CryptoProvider>, certificate: &DtlsCert) -> RtcConfig {
    let mut extensions = ExtensionMap::empty();
    extensions.set(guest.mid_ext, Extension::RtpMid);
    extensions.set(guest.twcc_ext, Extension::TransportSequenceNumber);
    let mut config = RtcConfig::new()
        .set_crypto_provider(provider.clone())
        .set_dtls_cert(certificate.clone())
        // The newest the browser has, with ML-KEM if it can. Picture and sound are safe either way.
        .set_dtls_version(DtlsVersion::Auto)
        .clear_codecs()
        .set_extension_map(extensions)
        // The estimate before any feedback. A tenth of it is kept free, so that the picture starts
        // at its 600 kbit/s without a step down first.
        .enable_bwe(Some(Bitrate::kbps(700)))
        .set_stats_interval(Some(Duration::from_secs(1)))
        .set_sctp_max_message_size(MESSAGE)
        // A lost packet of sound is not asked for again. Held sound behind it would only add delay.
        .set_reordering_timeout_audio(Some(Duration::from_millis(60)));
    config.codec_config().add_config(
        guest.opus.into(),
        None,
        Codec::Opus,
        Frequency::FORTY_EIGHT_KHZ,
        Some(2),
        FormatParams { min_p_time: Some(10), use_inband_fec: Some(true), ..Default::default() },
    );
    config.codec_config().add_h264(guest.h264.into(), guest.rtx.map(Into::into), true, 0x42e01f);
    config
}

struct Session {
    rtc: Rtc,
    opus: Pt,
    h264: Pt,
    since: Instant,
    /// Where its first packet came from.
    source: SocketAddr,
    fingerprint: Vec<u8>,
    /// The ICE name the guest gave this side.
    name: String,
    /// Whether anything came from the guest itself, not only over the relay.
    direct: bool,
    /// Where the relay has seen this guest.
    seen: HashSet<SocketAddr>,
    channel: ChannelId,
    /// Of the picture sent to the other side.
    video: u32,
    keys: Agreement,
    /// What has come of a report of the guest so far.
    report: Vec<u8>,
    /// Only while two people become contacts.
    talk: Option<Talk>,
    /// The guest has said which of its devices are on, so it understands being told.
    listens: bool,
    /// What the other side has been told about the own devices.
    said: Option<Devices>,
}

/// What a guest says after the agreement.
#[derive(PartialEq, Debug)]
enum Told {
    Report {
        text: Vec<u8>,
        by_itself: bool,
    },
    /// Which of its devices are on.
    Devices(Devices),
    /// Its picture stands still and a new connection shall help, although this one is alive.
    Renewal,
}

/// Which devices of one side are on. A side too old to say so counts as on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Devices {
    pub microphone: bool,
    pub camera: bool,
}

impl Default for Devices {
    fn default() -> Self {
        Devices { microphone: true, camera: true }
    }
}

/// The first byte of the message which says it; the second has one bit for each device which is off.
const DEVICES: u8 = 3;

impl Devices {
    fn message(self) -> [u8; 2] {
        [DEVICES, u8::from(!self.microphone) | u8::from(!self.camera) << 1]
    }

    fn read(message: &[u8]) -> Option<Self> {
        let &[DEVICES, off] = message else { return None };
        Some(Devices { microphone: off & 1 == 0, camera: off & 2 == 0 })
    }
}

/// How long a guest which has said so may replace a connection which is alive.
const RENEWAL: Duration = Duration::from_secs(10);
/// More than the longest report a page can make.
const REPORT: usize = 512 * 1024;
/// Tells the guest that its report has arrived.
const ARRIVED: [u8; 1] = [4];
/// Tells the guest that this side exchanges reports. An older guest cannot open it and leaves it.
const COLLECTS: [u8; 1] = [5];
/// Between two parts of a report which goes by itself, so that picture and sound go first.
const PART_PAUSE: Duration = Duration::from_millis(50);

/// How far the key agreement of a session is. Pictures and sound need `Done`.
enum Agreement {
    Waiting,
    /// As a guest: the first message is ready or on its way.
    Asked(Box<Hello>),
    Answered(Box<Exchange>),
    Done(Box<Lanes>),
}

/// The encrypted streams of a session.
struct Lanes {
    audio_out: Sealer,
    video_out: Sealer,
    audio_in: Opener,
    video_in: Opener,
    report_in: Opener,
    state_out: Sealer,
    state_in: Opener,
    report_out: Sealer,
}

impl Lanes {
    fn new(keys: &Keys) -> Self {
        Lanes {
            audio_out: Sealer::new(&keys.host_audio, sframe::HOST_AUDIO),
            video_out: Sealer::new(&keys.host_video, sframe::HOST_VIDEO),
            audio_in: Opener::new(&keys.guest_audio, sframe::GUEST_AUDIO),
            video_in: Opener::new(&keys.guest_video, sframe::GUEST_VIDEO),
            report_in: Opener::new(&keys.guest_report, sframe::GUEST_REPORT),
            state_out: Sealer::new(&keys.host_state, sframe::HOST_STATE),
            state_in: Opener::new(&keys.guest_state, sframe::GUEST_STATE),
            report_out: Sealer::new(&keys.host_report, sframe::HOST_REPORT),
        }
    }

    /// The same streams from the other end.
    fn of_guest(keys: &Keys) -> Self {
        Lanes {
            audio_out: Sealer::new(&keys.guest_audio, sframe::GUEST_AUDIO),
            video_out: Sealer::new(&keys.guest_video, sframe::GUEST_VIDEO),
            audio_in: Opener::new(&keys.host_audio, sframe::HOST_AUDIO),
            video_in: Opener::new(&keys.host_video, sframe::HOST_VIDEO),
            report_in: Opener::new(&keys.host_report, sframe::HOST_REPORT),
            state_out: Sealer::new(&keys.guest_state, sframe::GUEST_STATE),
            state_in: Opener::new(&keys.host_state, sframe::HOST_STATE),
            report_out: Sealer::new(&keys.guest_report, sframe::GUEST_REPORT),
        }
    }
}

impl Session {
    fn lanes(&mut self) -> Option<&mut Lanes> {
        if let Agreement::Done(lanes) = &mut self.keys { Some(lanes) } else { None }
    }

    /// A message after the agreement. Its first byte says what it is: the last part of a report,
    /// an earlier one, or that the guest is about to open a new connection.
    fn told(&mut self, sealed: &[u8]) -> Option<Told> {
        // Whatever cannot be opened is left aside: a call does not end for it.
        let lanes = self.lanes()?;
        if let Ok(state) = lanes.state_in.part(sealed) {
            return Devices::read(&state).map(Told::Devices);
        }
        let part = lanes.report_in.part(sealed).ok()?;
        let (kind, text) = part.split_first()?;
        if *kind == 2 {
            return Some(Told::Renewal);
        }
        if self.report.len() + text.len() > REPORT {
            self.report.clear();
            return None;
        }
        self.report.extend(text);
        let by_itself = *kind == 3;
        (*kind == 0 || by_itself).then(|| Told::Report { text: std::mem::take(&mut self.report), by_itself })
    }

    fn secure(&self) -> bool {
        matches!(self.keys, Agreement::Done(_))
    }

    /// Whether this is the beginning of DTLS from where the guest's first valid packet came. A
    /// browser may send it before its answer to our own check of the path. str0m takes nothing but
    /// STUN until that answer, and the browser would only repeat itself 50 ms later or more.
    fn begins(&self, data: &[u8], source: SocketAddr) -> bool {
        const HANDSHAKE_RECORD: u8 = 22;
        data.first() == Some(&HANDSHAKE_RECORD) && source == self.source && !self.secure()
    }
}

fn goals(link: &Link) -> Vec<IpAddr> {
    link.addresses.iter().map(SocketAddr::ip).collect()
}

/// Listens for guests in every network one of these sockets is in.
fn ears(sockets: &[(UdpSocket, SocketAddr)]) -> Vec<Ear> {
    let own = sockets.iter().enumerate();
    own.filter_map(|(at, (_, address))| Ear::open(at, Segment::of(address.ip())?)).collect()
}

/// What a guest knows about its way to the other side.
struct Visit {
    /// The addresses of the link.
    remote: Vec<SocketAddr>,
    /// Where the other side is on its TURN server, and the access to that server.
    seat: Option<(SocketAddr, Access)>,
    /// Whether that server was asked, and whether the connection may go over it.
    asked: bool,
    seated: bool,
    /// Since when it tries to get through; None before `connect` and after giving up.
    begun: Option<Instant>,
    tried: Option<Instant>,
    /// Take the own addresses anew for each connection: a phone moves from one network to another.
    roaming: bool,
    /// `ANSWER`, `AGAIN` and `DETOUR`. Tests shorten the first and the last.
    answer: Duration,
    again: Duration,
    detour: Duration,
    /// Whether the other side waits at the meeting place, since when this side asks for its own
    /// address, and what it has said there.
    meets: bool,
    asking: Option<Instant>,
    said: Vec<SocketAddr>,
    /// Announcements since the last knock, and when the next one is due, see `near.rs`.
    announced: u32,
    announce: Option<Instant>,
}

/// A call which has begun. It outlives the connection, which the guest may open anew.
struct Call {
    /// Of the guest's certificate: only this guest may come back.
    fingerprint: Vec<u8>,
    heard: Instant,
    interrupted: bool,
    closed: bool,
}

fn since_boot() -> Duration {
    let t = clock_gettime(ClockId::Boottime);
    Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}

/// This end of the call: the one which made the link, or with `visit` its guest.
pub struct Host {
    visit: Option<Visit>,
    sockets: Vec<(UdpSocket, SocketAddr)>,
    /// The first ones of `sockets`, which may speak with the internet; the rest is for the home
    /// network alone.
    outward: usize,
    /// The own addresses, which the link names.
    place: Place,
    /// Whether the person has named the addresses.
    named: bool,
    turned: Turned,
    /// What else leads to these sockets.
    ways: Ways,
    /// The way to the meeting place as long as it is needed, and whether it was used.
    line: Option<Line>,
    met: bool,
    /// Where a guest in the own network can say where it is, and which places were named.
    ears: Vec<Ear>,
    places: HashSet<SocketAddr>,
    invite: Invite,
    /// Whom `invite` belongs to, if a contact calls with its own.
    caller: Option<String>,
    /// The contacts who may call as well while nobody else does.
    standing: Vec<Standing>,
    /// Whether whoever comes becomes a contact, see `pair.rs`.
    pairing: bool,
    /// Of the own certificate.
    fingerprint: Vec<u8>,
    /// Key agreements answered so far.
    agreements: u32,
    /// Six digits both sides can compare, once the guest is connected.
    code: String,
    /// The random name of the connection, for the reports of both sides.
    name: String,
    /// Whether anything at all has arrived at the port.
    reached: bool,
    /// When the guest said that it opens a new connection.
    renewal: Option<Instant>,
    provider: Arc<CryptoProvider>,
    certificate: DtlsCert,
    session: Option<Session>,
    /// As a guest: sealed parts of the own report which wait for room in the data channel.
    report_parts: VecDeque<Vec<u8>>,
    /// Set while the waiting parts go by themselves: the next one is not due before this.
    part_due: Option<Instant>,
    call: Option<Call>,
    /// ICE names of the guest already used, so that a recorded packet opens nothing again.
    used: HashSet<String>,
    /// Bytes of earlier connections.
    carried: (u64, u64),
    /// `QUIET` and `LOST`, shorter only in tests.
    quiet: Duration,
    lost: Duration,
    refused: HashSet<(Reason, SocketAddr)>,
    traffic: (u64, u64),
    round_trip: Option<Duration>,
    quality: Quality,
    next: Instant,
    /// Rounds in a row in which a socket could not be read.
    failed: u32,
    /// Time since boot when the link was made: unlike `Instant` it goes on while the computer
    /// sleeps.
    opened: Duration,
    /// `VALID`, shorter only in tests.
    valid: Duration,
    expired: bool,
    limiter: Limiter,
    /// The same for announcements, so that they cannot use up what guests need.
    heralds: Limiter,
}

impl Host {
    /// Opens the port and prepares one call. An empty `addresses` means the own ones, and
    /// port 0 a free one.
    pub fn new(addresses: &[IpAddr], port: u16) -> Result<Host> {
        Self::open(addresses, None, |place| settle(place, port))
    }

    /// The same on the usual port, see `PORT`, or on a free one if that is taken.
    pub fn usual(addresses: &[IpAddr]) -> Result<Host> {
        Self::open(addresses, None, |place| settle_usual(place, PORT))
    }

    /// Prepares one call with whoever made this link. Nothing is sent before `connect`.
    pub fn join(link: &Link, addresses: &[IpAddr]) -> Result<Host> {
        Self::open(addresses, Some(link), |place| settle(place, 0))
    }

    fn open(
        addresses: &[IpAddr],
        link: Option<&Link>,
        settle: impl FnOnce(&mut Place) -> Result<(Vec<(UdpSocket, SocketAddr)>, usize)>,
    ) -> Result<Host> {
        let visit = link.map(|link| Visit {
            remote: link.addresses.clone(),
            seat: link.seat.clone(),
            asked: false,
            seated: false,
            begun: None,
            tried: None,
            roaming: addresses.is_empty(),
            answer: ANSWER,
            again: AGAIN,
            detour: DETOUR,
            meets: link.meets,
            asking: None,
            said: Vec::new(),
            announced: 0,
            announce: None,
        });
        let named = !addresses.is_empty();
        let mut place = if named {
            Place::named(addresses.to_vec())
        } else {
            Place::find(&link.map(goals).unwrap_or_default())
        };
        let (sockets, outward) = settle(&mut place)?;
        // On Android no firewall keeps guests out, and listening would need one more permission.
        let ears = if link.is_some() || cfg!(target_os = "android") { Vec::new() } else { ears(&sockets) };
        let provider = Arc::new(dtls::provider());
        let certificate = provider.dtls_provider.generate_certificate().context("certificate")?;
        let hash = digest::digest(&digest::SHA256, &certificate.certificate);
        let invite = match link {
            Some(link) => link.invite.clone(),
            None => Invite::new(hash.as_ref().try_into().context("SHA-256")?)?,
        };
        Ok(Host {
            visit,
            sockets,
            outward,
            place,
            named,
            turned: Turned::default(),
            ways: Ways::default(),
            line: None,
            met: false,
            ears,
            places: HashSet::new(),
            invite,
            caller: None,
            standing: Vec::new(),
            pairing: false,
            fingerprint: hash.as_ref().into(),
            agreements: 0,
            code: String::new(),
            name: String::new(),
            reached: false,
            renewal: None,
            provider,
            certificate,
            session: None,
            report_parts: VecDeque::new(),
            part_due: None,
            call: None,
            used: HashSet::new(),
            carried: (0, 0),
            quiet: QUIET,
            lost: LOST,
            refused: HashSet::new(),
            traffic: (0, 0),
            round_trip: None,
            quality: Quality::default(),
            next: Instant::now(),
            failed: 0,
            opened: since_boot(),
            // Only the side which made the link counts its time.
            valid: if link.is_some() { Duration::MAX } else { VALID },
            expired: false,
            limiter: Limiter::default(),
            heralds: Limiter::default(),
        })
    }

    /// Looks for ways for a guest from outside, and waits a moment for the answers. Without this
    /// nothing is sent before a guest comes.
    pub fn open_ways(&mut self, scout: Scout) -> Result<()> {
        self.ways = Ways::new(&self.outward(), Some(scout))?;
        let end = Instant::now() + PATIENCE;
        let (_post, inbox) = mailbox::<()>()?;
        while Instant::now() < end && !self.ways.settled(Instant::now()) {
            // No guest knows the link yet, so nothing else can happen.
            self.drive()?;
            self.wait(&inbox, Duration::from_millis(20))?;
        }
        self.ways.close();
        Ok(())
    }

    /// Uses the meeting place: the caller waits there from now on, unless a router or a relay lets
    /// guests in anyway; a guest says there where it is, if it does not get through directly.
    pub fn meet(&mut self, mut line: Line) {
        let reach = self.ways.reach();
        match &self.visit {
            Some(visit) if visit.meets => self.line = Some(line),
            None if reach.router.is_none() && reach.relay != Some(true) => {
                line.give(Order::Listen(self.invite.topic().into()));
                (self.line, self.met) = (Some(line), true);
            }
            _ => {}
        }
    }

    /// Opens the way for guests which have said at the meeting place where they are.
    fn welcome(&mut self, now: Instant) {
        let Some(line) = &self.line else { return };
        line.heard.calm();
        // Bounded, like the packets of the call.
        for _ in 0..64 {
            let Some(said) = self.line.as_ref().and_then(|line| line.heard.take()) else { break };
            for at in self.invite.met(&said) {
                let new = !self.places.contains(&at);
                if !public(at.ip())
                    || !self.heralds.allow(at.ip(), now)
                    || new && (self.places.len() >= PLACES || !self.places.insert(at))
                {
                    continue;
                }
                for (socket, own) in &self.sockets[..self.outward] {
                    if own.is_ipv4() == at.is_ipv4() && self.place.allows(own.ip(), at.ip()) {
                        let _ = socket.send_to(&OPENER, at);
                    }
                }
            }
        }
    }

    /// As a guest: finds out from where the internet sees this device, and says so.
    fn introduce(&mut self, now: Instant) -> Result<()> {
        let own = self.outward();
        let (Some(visit), Some(line)) = (&mut self.visit, &mut self.line) else { return Ok(()) };
        let Some(asked) = visit.asking else {
            visit.asking = Some(now);
            // The search for a TURN server knows its answer already, or has to stay.
            if !visit.asked {
                let public = PUBLIC.iter().map(|name| name.to_string()).collect();
                self.ways = Ways::new(&own, Some(Scout::start(Plan { public, ..Default::default() })))?;
            }
            self.met = true;
            return Ok(());
        };
        let mut places = self.ways.addresses();
        if places.is_empty() && now < asked + PLACED {
            return Ok(());
        }
        places.extend(own.into_iter().filter(|a| public(a.ip())));
        places.dedup();
        places.truncate(NAMED);
        if !places.is_empty() && places != visit.said {
            line.give(Order::Tell(self.invite.topic().into(), self.invite.meet(&places)));
            visit.said = places;
        }
        Ok(())
    }

    /// Where servers and routers are asked from. An address of the home network never is: with a
    /// VPN the answer would be what the VPN hides.
    fn outward(&self) -> Vec<SocketAddr> {
        self.sockets[..self.outward].iter().map(|(_, a)| *a).collect()
    }

    /// Whether this call has the usual port, see `PORT`.
    pub fn is_usual(&self) -> bool {
        self.sockets[0].1.port() == PORT
    }

    /// What a VPN on this device does to the call.
    pub fn vpn(&self) -> Vpn {
        self.place.vpn
    }

    /// Whether this device has got another way to the internet since the link was made, which the
    /// link does not name. None while there is no network.
    pub fn moved(&self) -> Option<bool> {
        if self.named { Some(false) } else { self.place.changed() }
    }

    pub fn reach(&self) -> Reach {
        Reach { meet: self.met, ..self.ways.reach() }
    }

    /// Whether the link is too old to admit a guest.
    fn outdated(&self) -> bool {
        since_boot().saturating_sub(self.opened) >= self.valid
    }

    /// Lets these contacts call too, until the call begins.
    pub fn admit(&mut self, contacts: Vec<Standing>) {
        self.standing = contacts;
    }

    /// The name of the contact who calls, None if it is a guest with the link of this call.
    pub fn caller(&self) -> Option<&str> {
        self.caller.as_deref()
    }

    /// The guest becomes a contact and there is no call.
    pub fn pair(&mut self) {
        self.pairing = true;
    }

    /// Says something to somebody who becomes a contact.
    pub fn tell_contact(&mut self, text: &[u8]) -> Result<()> {
        let s = self.session.as_mut().context("session")?;
        let sealed = s.talk.as_mut().context("no contact")?.seal(text)?;
        ensure!(s.rtc.channel(s.channel).context("channel")?.write(true, &sealed)?, "channel");
        self.next = Instant::now();
        Ok(())
    }

    /// The root of the notifications for somebody who becomes a contact.
    pub fn contact_root(&self) -> Option<[u8; 32]> {
        self.session.as_ref()?.talk.as_ref().map(|talk| talk.root)
    }

    /// The UDP port which the link names.
    pub fn port(&self) -> u16 {
        self.sockets[0].1.port()
    }

    /// The same for the link which a contact keeps. It names no TURN server: that access ends.
    pub fn standing_fragment(&self, contact: &Standing) -> String {
        contact.invite.fragment(&self.addresses(), None)
    }

    /// The part of the link after `#`.
    pub fn fragment(&self) -> String {
        let (addresses, seat) = (self.addresses(), self.ways.seat());
        match self.met {
            true => self.invite.fragment_to_meet(&addresses, seat),
            false => self.invite.fragment(&addresses, seat),
        }
    }

    fn addresses(&self) -> Vec<SocketAddr> {
        let port = self.sockets[0].1.port();
        let own = self.place.outward.iter().chain(&self.place.near);
        let mut addresses: Vec<_> = own.map(|ip| SocketAddr::new(*ip, port)).collect();
        for address in self.ways.addresses() {
            if !addresses.contains(&address) {
                addresses.push(address);
            }
        }
        addresses
    }

    /// When the first valid packet of the current guest arrived.
    pub fn guest_since(&self) -> Option<Instant> {
        self.session.as_ref().map(|s| s.since)
    }

    /// The check code of the call.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The random name of the connection, the same on both sides and no secret.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether anything at all has arrived at the port, from anybody.
    pub fn reached(&self) -> bool {
        self.reached
    }

    /// Bytes sent and received so far.
    pub fn traffic(&self) -> (u64, u64) {
        (self.carried.0 + self.traffic.0, self.carried.1 + self.traffic.1)
    }

    /// As a guest: begins to reach the other side.
    pub fn connect(&mut self) -> Result<()> {
        let now = Instant::now();
        if let Some(visit) = self.visit.as_mut().filter(|v| v.begun.is_none()) {
            visit.begun = Some(now);
            self.knock(now)?;
        }
        Ok(())
    }

    /// As a guest: opens a connection, the first one or one in place of one which has gone quiet.
    fn knock(&mut self, now: Instant) -> Result<()> {
        let Some(visit) = &mut self.visit else { return Ok(()) };
        visit.tried = Some(now);
        let first = visit.remote[0];
        if visit.roaming {
            let remote: Vec<IpAddr> = visit.remote.iter().map(SocketAddr::ip).collect();
            let mut place = Place::find(&remote);
            // Without a network the old ones stay, until the next time.
            let away = place.outward.is_empty() && place.near.is_empty();
            if !away && !place.same(&self.place) {
                (self.sockets, self.outward) = settle(&mut place, 0)?;
                self.place = place;
                self.turned = Turned::default();
                // The place on the TURN server belonged to the old sockets.
                self.ways = Ways::default();
                visit.asked = false;
                visit.asking = None;
                visit.said.clear();
            }
        }
        (visit.announced, visit.announce) = (0, Some(now));
        visit.seated = self.ways.seat().is_some();
        // Where it is in its own network, in case a relay of the other side hands this on.
        // With a VPN that is not the address of the tunnel.
        let (outward, near) = self.sockets.split_at(self.outward);
        let local = near.iter().chain(outward).find_map(|(_, a)| match a {
            SocketAddr::V4(a) => Some(*a),
            SocketAddr::V6(_) => None,
        });
        // Both names together have to fit into 128 characters, see `link.rs`.
        let mut random = [0; 24];
        aws_lc_rs::rand::fill(&mut random).context("random numbers")?;
        let mut guest = Guest {
            local_ufrag: String::new(),
            ufrag: crate::link::name(&random[..6]),
            password: crate::link::name(&random[6..]),
            fingerprint: self.fingerprint.clone(),
            opus: GUEST_OPUS,
            h264: GUEST_H264,
            rtx: Some(GUEST_RTX),
            mid_ext: GUEST_MID,
            twcc_ext: GUEST_TWCC,
            audio_ssrc: GUEST_SSRCS[0],
            video_ssrc: GUEST_SSRCS[1],
            rtx_ssrc: Some(GUEST_SSRCS[2]),
            local,
        };
        guest.local_ufrag = self.invite.pack(&guest);
        let session = self.session(&guest, first, now)?;
        self.carried = self.traffic();
        self.traffic = (0, 0);
        self.report_parts.clear();
        self.session = Some(session);
        self.next = now;
        Ok(())
    }

    /// As a guest: tries again while nobody answers or the call is interrupted, and gives up.
    fn persist(&mut self, now: Instant, out: &mut Vec<Happening>) -> Result<()> {
        let Some(visit) = &mut self.visit else { return Ok(()) };
        let Some(begun) = visit.begun else { return Ok(()) };
        let gone = match &self.call {
            Some(call) => call.interrupted && !call.closed,
            None if now >= begun + visit.answer => {
                (visit.begun, visit.announce) = (None, None);
                self.session = None;
                self.report_parts.clear();
                let vpn = self.place.vpn != Vpn::Off;
                out.push(Happening::Failed(if vpn { Trouble::NoAnswerVpn } else { Trouble::NoAnswer }));
                return Ok(());
            }
            None => self.session.is_none(),
        };
        // A connection may still be open which gets no answer.
        let alone = gone || self.call.is_none() && !self.session.as_ref().is_some_and(Session::secure);
        if visit.announce.is_some_and(|at| now >= at) {
            visit.announce = alone.then(|| now + near::pause(visit.announced));
            visit.announced += 1;
            if alone {
                self.announce();
            }
        }
        if alone && self.line.is_some() && now >= begun + MEET {
            self.introduce(now)?;
        }
        let Some(visit) = &mut self.visit else { return Ok(()) };
        let late = self.call.is_some() || now >= begun + visit.detour;
        if alone
            && late
            && !visit.asked
            && let Some((_, access)) = &visit.seat
        {
            visit.asked = true;
            let own: Vec<SocketAddr> = self.sockets[..self.outward].iter().map(|(_, a)| *a).collect();
            let plan = Plan { turn: vec![access.clone()], ..Default::default() };
            self.ways = Ways::new(&own, Some(Scout::start(plan)))?;
        }
        let ready = !visit.seated && self.ways.seat().is_some();
        if alone && ready || gone && visit.tried.is_none_or(|t| now >= t + visit.again) {
            self.knock(now)?;
        }
        Ok(())
    }

    /// As a guest: says in the own network where it is, if the other side is there as well.
    fn announce(&self) {
        let Some(visit) = &self.visit else { return };
        for (socket, own) in &self.sockets {
            let segment = Segment::of(own.ip());
            if let Some(segment) = segment.filter(|s| visit.remote.iter().any(|r| s.holds(r.ip()))) {
                near::announce(socket, &segment, &self.invite.announce(*own));
            }
        }
    }

    /// Whether a guest may still have to find its way: only then somebody listens, so that a busy
    /// network does not wake a running call.
    fn listens(&self) -> bool {
        let through = self.session.as_ref().is_some_and(Session::secure);
        !self.expired && (!through || self.call.as_ref().is_some_and(|c| c.interrupted && !c.closed))
    }

    /// Opens the own firewall for guests which have said where they are.
    fn listen(&mut self, now: Instant) {
        for i in 0..self.ears.len() {
            // Bounded, like the packets of the call.
            for _ in 0..64 {
                let Some((said, from)) = self.ears[i].next() else { break };
                let (at, segment) = (self.ears[i].at, self.ears[i].segment);
                if self.believes(&segment, &said, from, now) {
                    let _ = self.sockets[at].0.send_to(&OPENER, from);
                }
            }
        }
    }

    /// Whether this is a guest of the link or a contact, at the very place it names and in this network.
    fn believes(
        &mut self,
        segment: &Segment,
        said: &[u8; ANNOUNCED],
        from: SocketAddr,
        now: Instant,
    ) -> bool {
        if !segment.holds(from.ip())
            || !self.place.allows(segment.own, from.ip())
            || !self.heralds.allow(from.ip(), now)
        {
            return false;
        }
        let mut invites = std::iter::once(&self.invite).chain(self.standing.iter().map(|c| &c.invite));
        let told = invites.any(|invite| invite.announced(said) == Some(from));
        told && (self.places.contains(&from) || self.places.len() < PLACES && self.places.insert(from))
    }

    /// The connection with this guest, from the end this device is at.
    fn session(&self, guest: &Guest, source: SocketAddr, now: Instant) -> Result<Session> {
        let (audio, video) = mids();
        let visiting = self.visit.is_some();
        let mut ice = [
            IceCreds { ufrag: guest.local_ufrag.clone(), pass: self.invite.password().into() },
            IceCreds { ufrag: guest.ufrag.clone(), pass: guest.password.clone() },
        ];
        let mut streams =
            [(AUDIO, VIDEO, guest.rtx.map(|_| RTX)), (guest.audio_ssrc, guest.video_ssrc, guest.rtx_ssrc)];
        let mut other = &guest.fingerprint[..];
        if visiting {
            ice.reverse();
            streams.reverse();
            other = self.invite.fingerprint();
        }
        let ([own_ice, other_ice], [out, into]) = (ice, streams);
        let mut rtc =
            config(guest, &self.provider, &self.certificate).set_local_ice_credentials(own_ice).build(now);
        // The first ones are preferred: the short way at home, if there is one.
        let (outward, near) = self.sockets.split_at(self.outward);
        for (_, address) in near.iter().chain(outward) {
            rtc.add_local_candidate(Candidate::host(*address, "udp")?);
        }
        for address in self.visit.iter().flat_map(|v| &v.remote) {
            rtc.add_remote_candidate(Candidate::host(*address, "udp")?);
        }
        if let Some((seat, _)) = self.visit.as_ref().filter(|v| v.seated).and_then(|v| v.seat.as_ref()) {
            rtc.add_remote_candidate(Candidate::relayed(*seat, *seat, "udp")?);
        }
        if let Some((seat, _)) = self.ways.seat() {
            rtc.add_local_candidate(Candidate::relayed(seat, seat, "udp")?);
        }
        let mut api = rtc.direct_api();
        api.set_ice_controlling(visiting);
        api.set_remote_ice_credentials(other_ice);
        api.set_remote_fingerprint(Fingerprint { hash_func: "sha-256".into(), bytes: other.into() });
        api.declare_media(audio, MediaKind::Audio);
        api.declare_media(video, MediaKind::Video);
        api.expect_stream_rx(into.0.into(), None, audio, None).suppress_nack(true);
        api.expect_stream_rx(into.1.into(), into.2.map(Into::into), video, None);
        api.declare_stream_tx(out.0.into(), None, audio, None);
        api.declare_stream_tx(out.1.into(), out.2.map(Into::into), video, None);
        api.enable_twcc_feedback();
        api.start_dtls(visiting)?;
        api.start_sctp(visiting);
        let label = "keys".to_string();
        let channel =
            api.create_data_channel(ChannelConfig { label, negotiated: Some(0), ..Default::default() });
        // Probing goes somewhat above the largest step, which needs some room to be reached.
        rtc.bwe().set_bitrate(Bitrate::kbps(0), Bitrate::kbps(2000));
        Ok(Session {
            rtc,
            opus: guest.opus.into(),
            h264: guest.h264.into(),
            since: now,
            source,
            fingerprint: other.into(),
            name: guest.local_ufrag.clone(),
            direct: false,
            seen: HashSet::new(),
            channel,
            video: out.1,
            keys: if visiting { Agreement::Asked(Box::new(hello()?)) } else { Agreement::Waiting },
            report: Vec::new(),
            listens: false,
            said: None,
            talk: None,
        })
    }

    /// Sends one frame to the guest, if there is a connected one.
    pub fn send(&mut self, kind: Kind, frame: &Frame) -> Result<()> {
        let closed = self.call.as_ref().is_some_and(|c| c.closed);
        let Some(session) = self.session.as_mut().filter(|_| !closed) else { return Ok(()) };
        let Some(lanes) = session.lanes() else { return Ok(()) };
        // The only way out for pictures and sound: what is written below is always encrypted.
        let data = match kind {
            Kind::Audio => lanes.audio_out.sound(&frame.data)?,
            Kind::Video => lanes.video_out.picture(&frame.data)?,
        };
        self.quality.sealed += 1;
        let (audio, video) = mids();
        let (mid, pt, time) = match kind {
            Kind::Audio => {
                let time = MediaTime::new(frame.pts * 48 / 1_000_000, Frequency::FORTY_EIGHT_KHZ);
                (audio, session.opus, time)
            }
            Kind::Video => (video, session.h264, MediaTime::from_90khz(frame.pts * 9 / 100_000)),
        };
        // With the direct API the writer lists no payload types; the guest's own number is used.
        if let Some(writer) = session.rtc.writer(mid) {
            writer.write(pt, Instant::now(), time, data)?;
        }
        Ok(())
    }

    /// How long the oldest packet of the picture has been waiting to be sent.
    pub fn backlog(&mut self) -> Duration {
        let Some(session) = self.session.as_mut() else { return Duration::ZERO };
        let video = session.video;
        let mut api = session.rtc.direct_api();
        let queued = api.stream_tx(&video.into()).and_then(|s| s.queue_info()?.first_unsent());
        queued.map_or(Duration::ZERO, |since| since.elapsed())
    }

    pub fn quality(&self) -> Quality {
        self.quality
    }

    /// Round trip to the guest, once known.
    pub fn round_trip(&self) -> Option<Duration> {
        self.round_trip
    }

    /// Asks the guest for a new keyframe.
    pub fn want_keyframe(&mut self) {
        if let Some(session) = self.session.as_mut()
            && let Some(mut writer) = session.rtc.writer(mids().1)
        {
            let _ = writer.request_keyframe(None, KeyframeRequestKind::Pli);
        }
    }

    /// Moves all pending input and output, then returns what happened. Never blocks.
    pub fn drive(&mut self) -> Result<Vec<Happening>> {
        let mut out = Vec::new();
        self.flush_report();
        if self.drain(&mut out).is_err() {
            self.damaged(&mut out);
        }
        self.ask_ways()?;
        if self.listens() {
            self.listen(Instant::now());
            if self.visit.is_none() {
                self.welcome(Instant::now());
            }
        }
        let mut failure = None;
        let mut buf = [0u8; 2000];
        for i in 0..self.sockets.len() {
            // A flood must not keep the loop from its other work.
            for _ in 0..256 {
                match self.sockets[i].0.recv_from(&mut buf) {
                    Ok((n, source)) => {
                        let destination = self.sockets[i].1;
                        if !self.place.allows(destination.ip(), source.ip()) {
                            continue;
                        }
                        // After a VPN has come or gone, what cannot be answered is not heard.
                        let (own, other) = (destination.ip(), source.ip());
                        if !self.named && !self.turned.answers(&self.place, own, other, Instant::now()) {
                            continue;
                        }
                        // It has done its work in the firewall, and is no sign of the other side.
                        if buf[..n] == OPENER {
                            continue;
                        }
                        let heard = self.ways.receive(i, source, &buf[..n], Instant::now());
                        // An answer of a router or a server is no sign of a guest.
                        self.reached |= !matches!(heard, Heard::Mine);
                        match heard {
                            Heard::Other => self.packet(&buf[..n], source, destination, false, &mut out)?,
                            Heard::Guest { from, at } if from.is_ipv4() == destination.is_ipv4() => {
                                self.packet(&buf[at..n], from, destination, true, &mut out)?;
                            }
                            Heard::Guest { .. } => {}
                            Heard::Passed { to, packets } => {
                                for (from, packet) in packets {
                                    self.packet(&packet, from, to, false, &mut out)?;
                                }
                            }
                            // The relay may have told a cookie, which goes back at once.
                            Heard::Mine => self.ask_ways()?,
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == ErrorKind::Interrupted || passing(e.kind()) => continue,
                    // Try again in the next round; the socket may recover.
                    Err(e) => {
                        failure = Some(e);
                        break;
                    }
                }
            }
        }
        match failure {
            Some(e) if self.failed >= 100 => return Err(e).context("UDP receive"),
            Some(_) => self.failed += 1,
            None => self.failed = 0,
        }
        let now = Instant::now();
        if now >= self.next {
            self.feed(Input::Timeout(now), &mut out)?;
        }
        if self.session.as_ref().is_some_and(|s| !s.secure() && now >= s.since + HANDSHAKE) {
            self.session = None;
            self.report_parts.clear();
        }
        self.persist(now, &mut out)?;
        if let Some(call) = self.call.as_mut().filter(|c| !c.closed) {
            let silence = now.saturating_duration_since(call.heard);
            if silence >= self.lost {
                call.closed = true;
                out.push(Happening::Closed(End::Lost));
            } else if call.interrupted != (silence >= self.quiet) {
                call.interrupted = !call.interrupted;
                out.push(if call.interrupted { Happening::Interrupted } else { Happening::Resumed });
            }
        }
        // A call that has begun is never cut off; only waiting for a guest ends.
        if self.call.is_none() && self.session.is_none() && !self.expired && self.outdated() {
            self.expired = true;
            self.line = None;
            out.push(Happening::Expired);
        }
        Ok(out)
    }

    fn ask_ways(&mut self) -> Result<()> {
        let own = self.outward();
        for (socket, to, question) in self.ways.due(&own, Instant::now())? {
            let _ = self.sockets[socket].0.send_to(&question, to);
        }
        Ok(())
    }

    /// Sends to where the relay has seen this guest, which opens the way for what the guest sends
    /// directly. Its packet itself is not answered: an answer has to come from where the question
    /// went to, and that was the relay.
    fn seen(&mut self, guest: &Guest, from: SocketAddr, out: &mut Vec<Happening>) -> Result<()> {
        let local = guest.local.filter(|a| a.ip().is_private() && self.ways.at_home(from.ip()));
        let Some(s) = self.session.as_mut().filter(|s| s.name == guest.local_ufrag) else { return Ok(()) };
        for address in [Some(from), local.map(SocketAddr::V4)].into_iter().flatten() {
            if s.seen.len() < SEEN
                && s.seen.insert(address)
                && let Ok(candidate) = Candidate::host(address, "udp")
            {
                s.rtc.add_remote_candidate(candidate);
            }
        }
        self.feed(Input::Timeout(Instant::now()), out)
    }

    /// A packet of a guest, which the relay may have handed on.
    fn packet(
        &mut self,
        data: &[u8],
        source: SocketAddr,
        destination: SocketAddr,
        relayed: bool,
        out: &mut Vec<Happening>,
    ) -> Result<()> {
        let Ok(contents) = data.try_into() else { return Ok(()) };
        let now = Instant::now();
        let input = Input::Receive(now, Receive { proto: Protocol::Udp, source, destination, contents });
        if !relayed && self.session.as_ref().is_some_and(|s| s.rtc.accepts(&input) || s.begins(data, source))
        {
            if let Some(s) = &mut self.session {
                s.direct = true;
            }
            if self.session.as_ref().is_some_and(Session::secure) {
                self.heard(now);
            }
            return self.feed(input, out);
        }
        // Nobody comes to a guest.
        if self.visit.is_some() {
            return Ok(());
        }
        let waiting = self.session.is_none() && self.call.is_none();
        if (waiting && self.outdated()) || !self.limiter.allow(source.ip(), now) {
            return Ok(());
        }
        let guest = 'known: {
            match self.invite.check(data) {
                Ok(guest) => guest,
                Err(Refusal::WrongSecret) => {
                    if let Some((at, guest)) = self.contact(data) {
                        if !waiting {
                            self.refuse(Reason::Busy, source, out);
                            return Ok(());
                        }
                        self.exchange(at);
                        break 'known guest;
                    }
                    self.refuse(Reason::WrongSecret, source, out);
                    return Ok(());
                }
                Err(Refusal::Noise) => return Ok(()),
            }
        };
        if relayed && self.session.as_ref().is_some_and(|s| s.name == guest.local_ufrag) {
            return self.seen(&guest, source, out);
        }
        if !waiting {
            let known =
                self.call.as_ref().map(|c| &c.fingerprint).or(self.session.as_ref().map(|s| &s.fingerprint));
            if known != Some(&guest.fingerprint) {
                self.refuse(Reason::Busy, source, out);
                return Ok(());
            }
            // The guest itself: a new connection replaces one which has gone quiet or was given up.
            let renewed = self.renewal.is_some_and(|at| now < at + RENEWAL);
            let quiet = match &self.call {
                Some(c) => !c.closed && (renewed || now >= c.heard + self.quiet),
                // The relay knows this guest, but only the way it tries now leads here.
                None => !relayed && self.session.as_ref().is_some_and(|s| !s.direct),
            };
            if !quiet || self.used.contains(&guest.local_ufrag) || self.used.len() >= RECONNECTS {
                return Ok(());
            }
            self.carried = self.traffic();
            self.traffic = (0, 0);
        }
        // Numbers str0m cannot work with end this attempt, not the program.
        let Ok(session) = self.session(&guest, source, now) else { return Ok(()) };
        self.used.insert(guest.local_ufrag.clone());
        self.renewal = None;
        self.report_parts.clear();
        self.session = Some(session);
        if relayed { self.seen(&guest, source, out) } else { self.feed(input, out) }
    }

    /// Which contact this first packet of a guest came from.
    fn contact(&self, data: &[u8]) -> Option<(usize, Guest)> {
        self.standing.iter().enumerate().find_map(|(at, c)| Some((at, c.invite.check(data).ok()?)))
    }

    /// Goes on with the invitation and certificate of a contact. Those of the link take its place, so
    /// that they still count if this one does not get through.
    fn exchange(&mut self, at: usize) {
        let contact = &mut self.standing[at];
        std::mem::swap(&mut self.invite, &mut contact.invite);
        std::mem::swap(&mut self.certificate, &mut contact.certificate);
        std::mem::swap(&mut self.caller, &mut contact.name);
        self.fingerprint = self.invite.fingerprint().into();
    }

    fn heard(&mut self, now: Instant) {
        if let Some(call) = &mut self.call {
            call.heard = now;
        }
    }

    fn refuse(&mut self, reason: Reason, source: SocketAddr, out: &mut Vec<Happening>) {
        if self.refused.len() < REMEMBER && self.refused.insert((reason, source)) {
            out.push(Happening::Refused(reason));
        }
    }

    /// The session refused something from a connected guest. Once DTLS is up, anything the guest
    /// sends must not end the call unless the library has closed it.
    fn damaged(&mut self, out: &mut Vec<Happening>) {
        let Some(s) = &mut self.session else { return };
        if !s.secure() {
            self.session = None;
            self.report_parts.clear();
        } else if s.rtc.is_alive() {
            if !out.iter().any(|h| matches!(h, Happening::Damaged)) {
                out.push(Happening::Damaged);
            }
        } else if let Some(call) = self.call.as_mut().filter(|c| !c.closed) {
            call.closed = true;
            out.push(Happening::Closed(End::Lost));
        }
    }

    /// Hands input to the session. A handshake that fails drops the guest and keeps waiting.
    fn feed(&mut self, input: Input, out: &mut Vec<Happening>) -> Result<()> {
        let Some(s) = &mut self.session else { return Ok(()) };
        let result = s.rtc.handle_input(input).map_err(anyhow::Error::from);
        let result = result.and_then(|()| self.drain(out));
        if result.is_err() {
            self.damaged(out);
        }
        Ok(())
    }

    fn drain(&mut self, out: &mut Vec<Happening>) -> Result<()> {
        let Some(mut s) = self.session.as_mut() else {
            self.next = Instant::now() + Duration::from_secs(1);
            return Ok(());
        };
        loop {
            let (output, agreed) = dtls::watched(|| s.rtc.poll_output());
            self.quality.transport = agreed.or(self.quality.transport);
            match output? {
                Output::Timeout(at) => {
                    self.next = at;
                    return Ok(());
                }
                Output::Transmit(t) => {
                    let socket = self.sockets.iter().find(|(_, a)| *a == t.source);
                    // UDP may drop; a full buffer or a closed peer is handled like packet loss.
                    if let Some((socket, own)) = socket {
                        if self.place.allows(own.ip(), t.destination.ip()) {
                            let _ = socket.send_to(&t.contents, t.destination);
                        }
                    } else if let Some((socket, to, packets)) =
                        self.ways.wrap(t.source, t.destination, &t.contents)
                    {
                        for packet in packets {
                            let _ = self.sockets[socket].0.send_to(&packet, to);
                        }
                    }
                }
                Output::Event(event) => match event {
                    Event::ChannelOpen(id, _) if id == s.channel => {
                        if let Agreement::Asked(hello) = &s.keys
                            && let Some(mut channel) = s.rtc.channel(id)
                        {
                            ensure!(channel.write(true, &hello.message)?, "channel");
                        }
                    }
                    Event::ChannelData(message)
                        if message.id == s.channel
                            && self.visit.is_some()
                            && message.data.as_slice() == ARRIVED =>
                    {
                        out.push(Happening::ReportArrived);
                    }
                    Event::ChannelData(message)
                        if message.id == s.channel
                            && self.visit.is_some()
                            && message.data.as_slice() == COLLECTS =>
                    {
                        out.push(Happening::Collects);
                    }
                    Event::ChannelData(message) if message.id == s.channel && s.talk.is_some() => {
                        // Whatever cannot be opened is left aside.
                        if let Some(text) = s.talk.as_mut().and_then(|t| t.open(&message.data).ok()) {
                            out.push(Happening::Contact(text));
                        }
                    }
                    Event::ChannelData(message) if message.id == s.channel && s.secure() => {
                        match s.told(&message.data) {
                            Some(Told::Report { text, by_itself }) => {
                                out.push(Happening::Report { text, by_itself });
                            }
                            // Only a guest opens a new connection.
                            Some(Told::Renewal) if self.visit.is_none() => {
                                self.renewal = Some(Instant::now())
                            }
                            Some(Told::Devices(devices)) => {
                                s.listens = true;
                                out.push(Happening::Theirs(devices));
                            }
                            Some(Told::Renewal) | None => {}
                        }
                    }
                    Event::ChannelData(message) if message.id == s.channel => {
                        if self.agree(&message.data, out).is_err() {
                            // Only somebody with the secret gets here, and with the wrong keys.
                            self.session = None;
                            self.report_parts.clear();
                            if let Some(visit) = &mut self.visit {
                                visit.begun = None;
                                out.push(Happening::Failed(Trouble::Unconfirmed));
                            } else if self.refused.len() < REMEMBER {
                                out.push(Happening::Refused(Reason::Unconfirmed));
                            }
                            self.next = Instant::now();
                            return Ok(());
                        }
                        s = self.session.as_mut().context("session")?;
                    }
                    Event::MediaData(m) => {
                        let video = m.mid == mids().1;
                        // Before the keys are confirmed nothing is accepted.
                        let Some(lanes) = s.lanes() else { continue };
                        let opened = if video {
                            lanes.video_in.picture(&m.data)
                        } else {
                            lanes.audio_in.sound(&m.data)
                        };
                        let data = match opened {
                            Ok(data) => data,
                            Err(error) => {
                                self.quality.refused += 1;
                                let kind = if video { Kind::Video } else { Kind::Audio };
                                self.quality.why = Some((kind, sframe::step(&error)));
                                if video {
                                    out.push(Happening::Damaged);
                                }
                                continue;
                            }
                        };
                        self.quality.opened += 1;
                        let (kind, rate) = if m.mid == mids().0 {
                            (Kind::Audio, Frequency::FORTY_EIGHT_KHZ)
                        } else {
                            (Kind::Video, Frequency::NINETY_KHZ)
                        };
                        let ticks = u128::from(m.time.rebase(rate).numer());
                        let pts = (ticks * 1_000_000_000 / u128::from(rate.get())) as u64;
                        let captured = m.last_sender_info.and_then(|info| {
                            capture_time(info.ntp_time, info.rtp_time.numer(), ticks as u64, rate.get())
                        });
                        out.push(Happening::Media {
                            kind,
                            keyframe: m.is_keyframe(),
                            contiguous: m.contiguous,
                            frame: Frame { data: data.into(), pts },
                            captured,
                        });
                    }
                    Event::KeyframeRequest(_) => out.push(Happening::KeyframeWanted),
                    Event::EgressBitrateEstimate(BweKind::Twcc { estimate, .. }) => {
                        out.push(Happening::Estimate((estimate.as_u64() * 9 / 10_000) as u32));
                    }
                    Event::PeerStats(p) => {
                        self.traffic = (p.peer_bytes_tx, p.peer_bytes_rx);
                        let pair = p.selected_candidate_pair.as_ref();
                        let echo = pair.and_then(|c| c.current_round_trip_time);
                        self.round_trip = p.rtt.or(echo).or(self.round_trip);
                        let quality = &mut self.quality;
                        quality.rtt_ms = self.round_trip.map(|t| t.as_millis() as u64);
                        quality.loss_out = p.egress_loss_fraction.or(quality.loss_out);
                        quality.loss_in = p.ingress_loss_fraction.or(quality.loss_in);
                        quality.estimate_kbit = p.bwe_tx.map(|b| (b.as_u64() / 1000) as u32);
                        if let Some(pair) = pair {
                            let passed = self.ways.seat().is_some_and(|(seat, _)| seat == pair.local.addr);
                            let far = pair.remote.addr.ip();
                            // The relay may as well be the one of the other side, which the link names.
                            let seat = self.visit.as_ref().and_then(|v| v.seat.as_ref());
                            let relayed = passed || seat.is_some_and(|(seat, _)| *seat == pair.remote.addr);
                            let path = if relayed { "relay" } else { path_to(far, &self.place.outward) };
                            quality.path = Some(path);
                            // To a TURN server the packets leave where the internet is reached.
                            let first = self.place.outward.first().copied();
                            let from = if passed { first } else { Some(pair.local.addr.ip()) };
                            let kind = from.and_then(|ip| self.place.kind(ip));
                            quality.interface = kind.map(Interface::word).or(quality.interface);
                        }
                    }
                    Event::MediaEgressStats(m) if m.mid == mids().1 => {
                        self.quality.nacks = m.nacks;
                        self.quality.keyframes_asked = m.plis + m.firs;
                    }
                    Event::Closed => {
                        if let Some(call) = self.call.as_mut().filter(|c| !c.closed) {
                            call.closed = true;
                            out.push(Happening::Closed(End::Guest));
                        }
                    }
                    _ => {}
                },
            }
        }
    }

    /// One message of the key agreement. After the last one the call begins.
    fn agree(&mut self, message: &[u8], out: &mut Vec<Happening>) -> Result<()> {
        let s = self.session.as_mut().context("session")?;
        let keys = match std::mem::replace(&mut s.keys, Agreement::Waiting) {
            Agreement::Waiting => {
                self.agreements += 1;
                ensure!(self.agreements <= AGREEMENTS, "too many attempts");
                let prints = [&self.fingerprint[..], &s.fingerprint];
                let (exchange, answer) = Exchange::answer(self.invite.psk(), prints, message)?;
                let mut channel = s.rtc.channel(s.channel).context("channel")?;
                ensure!(channel.write(true, &answer)?, "channel");
                s.keys = Agreement::Answered(Box::new(exchange));
                return Ok(());
            }
            Agreement::Answered(exchange) => {
                let keys = exchange.confirm(message)?;
                s.keys = Agreement::Done(Box::new(Lanes::new(&keys)));
                keys
            }
            Agreement::Asked(hello) => {
                let prints = [&s.fingerprint[..], &self.fingerprint];
                let (keys, done) = finish(self.invite.psk(), prints, &hello, message)?;
                let mut channel = s.rtc.channel(s.channel).context("channel")?;
                ensure!(channel.write(true, &done)?, "channel");
                s.keys = Agreement::Done(Box::new(Lanes::of_guest(&keys)));
                keys
            }
            // Nothing more is agreed on.
            done => {
                s.keys = done;
                return Ok(());
            }
        };
        if self.pairing {
            let of = if self.visit.is_some() { Talk::of_guest } else { Talk::of_host };
            s.talk = Some(of(&keys.contact)?);
        }
        self.ways.joined();
        self.line = None;
        (self.code, self.name) = (keys.code, keys.name);
        let (heard, fingerprint) = (Instant::now(), s.fingerprint.clone());
        match &mut self.call {
            Some(call) => call.heard = heard,
            None => self.call = Some(Call { fingerprint, heard, interrupted: false, closed: false }),
        }
        out.push(Happening::Connected);
        Ok(())
    }

    /// Tells the other side which own devices are on, if that is news to this connection. The
    /// side which is called says it only once it has been told the same: a page or program from
    /// before this message gets nothing it does not know.
    pub fn tell_devices(&mut self, devices: Devices) {
        let visiting = self.visit.is_some();
        let Some(s) = self.session.as_mut().filter(|s| visiting || s.listens) else { return };
        if s.said == Some(devices) {
            return;
        }
        let Some(lanes) = s.lanes() else { return };
        let Ok(sealed) = lanes.state_out.part(&devices.message()) else { return };
        let Some(mut channel) = s.rtc.channel(s.channel) else { return };
        if channel.write(true, &sealed).unwrap_or(false) {
            s.said = Some(devices);
            self.next = Instant::now();
        }
    }

    /// Seals this report in parts and queues them for the data channel: a guest's because the
    /// person there chose to, or, with `by_itself`, either side's as part of the exchange. False if
    /// there is no living connection, or for one which goes by itself while another report is still
    /// on its way out. One the person sends waits its turn behind that.
    pub fn send_report(&mut self, text: &[u8], by_itself: bool) -> bool {
        let idle = self.report_parts.is_empty();
        if text.is_empty() || (by_itself && !idle) {
            return false;
        }
        let Some(s) = self.session.as_mut().filter(|s| s.secure()) else { return false };
        let Agreement::Done(lanes) = &mut s.keys else { return false };
        let sealer = &mut lanes.report_out;
        let mut parts = VecDeque::new();
        for (at, chunk) in text.chunks(4000).enumerate() {
            let kind = if (at + 1) * 4000 < text.len() {
                1
            } else if by_itself {
                3
            } else {
                0
            };
            let Ok(part) = sealer.part(&[&[kind], chunk].concat()) else { return false };
            parts.push_back(part);
        }
        self.report_parts.append(&mut parts);
        // Behind a report which goes by itself, the pauses of that one stay.
        if idle {
            self.part_due = by_itself.then(Instant::now);
        }
        self.next = Instant::now();
        true
    }

    /// Sends what still waits of the own report without pauses: this side is about to hang up.
    pub fn hurry_report(&mut self) {
        self.part_due = None;
        self.next = Instant::now();
    }

    /// Puts waiting parts of the own report into the data channel as far as it has room.
    fn flush_report(&mut self) {
        loop {
            if let Some(due) = self.part_due
                && !self.report_parts.is_empty()
                && Instant::now() < due
            {
                self.next = self.next.min(due);
                return;
            }
            let Some(part) = self.report_parts.pop_front() else { return };
            let Some(s) = self.session.as_mut().filter(|s| s.secure()) else {
                self.report_parts.clear();
                return;
            };
            let Some(mut channel) = s.rtc.channel(s.channel) else {
                self.report_parts.clear();
                return;
            };
            match channel.write(true, &part) {
                Ok(true) => {
                    if self.part_due.is_some() {
                        self.part_due = Some(Instant::now() + PART_PAUSE);
                    }
                }
                Ok(false) => {
                    self.report_parts.push_front(part);
                    // Full until the other side confirms something; no use in asking all the time.
                    self.next = self.next.min(Instant::now() + Duration::from_millis(10));
                    return;
                }
                Err(_) => {
                    self.report_parts.clear();
                    return;
                }
            }
        }
    }

    /// Tells the guest that this side exchanges reports. False if that could not be said yet.
    pub fn collect(&mut self) -> bool {
        let Some(s) = self.session.as_mut().filter(|s| s.secure()) else { return false };
        let Some(mut channel) = s.rtc.channel(s.channel) else { return false };
        let said = matches!(channel.write(true, &COLLECTS), Ok(true));
        self.next = Instant::now();
        said
    }

    /// Whether parts of the own report still wait for the data channel.
    pub fn report_waits(&self) -> bool {
        !self.report_parts.is_empty()
    }

    /// Tells the guest that its report has arrived and could be read.
    pub fn report_arrived(&mut self) {
        let Some(s) = self.session.as_mut().filter(|s| s.secure()) else { return };
        if let Some(mut channel) = s.rtc.channel(s.channel) {
            // Without this word the page says that nothing has arrived.
            let _ = channel.write(true, &ARRIVED);
        }
        self.next = Instant::now();
    }

    /// Tells the guest that the call is over.
    pub fn hang_up(&mut self) {
        let Some(s) = &mut self.session else { return };
        if let Some(call) = &mut self.call {
            call.closed = true;
        }
        if s.rtc.close().is_err() {
            return;
        }
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline {
            if self.drain(&mut Vec::new()).is_err()
                || !self.session.as_ref().is_some_and(|s| s.rtc.is_alive())
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
            if let Some(s) = &mut self.session {
                let _ = s.rtc.handle_input(Input::Timeout(Instant::now()));
            }
        }
    }

    /// Sleeps until a packet, a message or a deadline is due.
    pub fn wait<T>(&self, inbox: &Inbox<T>, limit: Duration) -> Result<()> {
        let next = self.ways.next().map_or(self.next, |t| t.min(self.next));
        let next = self.visit.as_ref().and_then(|v| v.announce).map_or(next, |t| t.min(next));
        let sleep = next.saturating_duration_since(Instant::now()).min(limit);
        let timeout = Timespec { tv_sec: sleep.as_secs() as _, tv_nsec: sleep.subsec_nanos() as _ };
        let mut fds = vec![PollFd::from_borrowed_fd(inbox.fd.as_fd(), PollFlags::IN)];
        fds.extend(self.sockets.iter().map(|(socket, _)| PollFd::new(socket, PollFlags::IN)));
        if self.listens() {
            fds.extend(self.ears.iter().map(|ear| PollFd::new(ear.socket(), PollFlags::IN)));
            fds.extend(
                self.line.iter().map(|line| PollFd::from_borrowed_fd(line.heard.fd.as_fd(), PollFlags::IN)),
            );
        }
        match poll(&mut fds, Some(&timeout)) {
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e).context("poll"),
        }
        if fds[0].revents().contains(PollFlags::IN) {
            inbox.calm();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::request;
    use crate::ways::Plan;
    use str0m::rtp::RtpWrite;

    const LOCAL: &str = "127.0.0.1";

    fn host() -> Host {
        Host::new(&[LOCAL.parse().unwrap()], 0).unwrap()
    }

    /// What a browser would be, made from str0m.
    struct TestGuest {
        rtc: Rtc,
        socket: UdpSocket,
        address: SocketAddr,
        connected: bool,
        /// Of all packets which came in, in bytes.
        largest: usize,
        /// Answers to checks of the path which wait until DTLS has begun, if they shall wait.
        late: Option<Vec<(Vec<u8>, SocketAddr)>>,
        /// Packets with a part of a ClientHello which went out.
        hellos: usize,
        got: Vec<(Mid, Vec<u8>)>,
        certificate: DtlsCert,
        /// The ICE name it asks for, which its first packet carries.
        name: String,
        channel: ChannelId,
        hello: Hello,
        psk: Vec<u8>,
        /// Of both certificates, as this guest sees them.
        prints: [Vec<u8>; 2],
        lanes: Option<Lanes>,
        report_out: Option<Sealer>,
        /// Messages which came after the agreement.
        told: Vec<Vec<u8>>,
        code: String,
    }

    impl TestGuest {
        /// `named` replaces the fingerprint the guest tells about itself.
        fn new(host: &Host, ufrag: &str, named: Option<[u8; 32]>) -> Self {
            Self::at(LOCAL, host, ufrag, named)
        }

        fn at(ip: &str, host: &Host, ufrag: &str, named: Option<[u8; 32]>) -> Self {
            let certificate = host.provider.dtls_provider.generate_certificate().unwrap();
            Self::with(certificate, ip, host, ufrag, named, DtlsVersion::Auto, None)
        }

        /// The same page with a new connection, as after a network change.
        fn again(&self, host: &Host, ufrag: &str) -> Self {
            Self::with(self.certificate.clone(), LOCAL, host, ufrag, None, DtlsVersion::Auto, None)
        }

        /// A browser which begins the handshake in its own way.
        fn speaking(version: DtlsVersion, host: &Host) -> Self {
            let certificate = host.provider.dtls_provider.generate_certificate().unwrap();
            Self::with(certificate, LOCAL, host, "abcd", None, version, None)
        }

        /// `door` is the only address of the host it knows.
        fn with(
            certificate: DtlsCert,
            ip: &str,
            host: &Host,
            ufrag: &str,
            named: Option<[u8; 32]>,
            version: DtlsVersion,
            door: Option<SocketAddr>,
        ) -> Self {
            let socket = UdpSocket::bind((ip, 0)).unwrap();
            socket.set_nonblocking(true).unwrap();
            let address = socket.local_addr().unwrap();
            let hash = digest::digest(&digest::SHA256, &certificate.certificate);
            let mut guest = Guest {
                local_ufrag: String::new(),
                ufrag: ufrag.into(),
                password: "abcdefghijklmnopqrstuvwx".into(),
                fingerprint: named.map_or_else(|| hash.as_ref().into(), |f| f.into()),
                opus: 111,
                h264: 108,
                rtx: Some(109),
                mid_ext: 4,
                twcc_ext: 3,
                audio_ssrc: 1001,
                video_ssrc: 1002,
                rtx_ssrc: Some(1003),
                local: None,
            };
            guest.local_ufrag = host.invite.pack(&guest);
            let (audio, video) = mids();
            let now = Instant::now();
            let mut rtc = config(&guest, &host.provider, &certificate)
                .set_dtls_version(version)
                .set_local_ice_credentials(IceCreds {
                    ufrag: guest.ufrag.clone(),
                    pass: guest.password.clone(),
                })
                .build(now);
            rtc.add_local_candidate(Candidate::host(address, "udp").unwrap());
            rtc.add_remote_candidate(Candidate::host(door.unwrap_or(host.sockets[0].1), "udp").unwrap());
            let remote = digest::digest(&digest::SHA256, &host.certificate.certificate);
            let mut api = rtc.direct_api();
            api.set_ice_controlling(true);
            api.set_remote_ice_credentials(IceCreds {
                ufrag: guest.local_ufrag.clone(),
                pass: host.invite.password().into(),
            });
            api.set_remote_fingerprint(Fingerprint {
                hash_func: "sha-256".into(),
                bytes: remote.as_ref().into(),
            });
            api.declare_media(audio, MediaKind::Audio);
            api.declare_media(video, MediaKind::Video);
            api.declare_stream_tx(guest.audio_ssrc.into(), None, audio, None);
            api.declare_stream_tx(guest.video_ssrc.into(), Some(1003.into()), video, None);
            api.expect_stream_rx(AUDIO.into(), None, audio, None).suppress_nack(true);
            api.expect_stream_rx(VIDEO.into(), Some(RTX.into()), video, None);
            api.enable_twcc_feedback();
            api.start_dtls(true).unwrap();
            api.start_sctp(true);
            let channel =
                api.create_data_channel(ChannelConfig { negotiated: Some(0), ..Default::default() });
            TestGuest {
                rtc,
                socket,
                address,
                connected: false,
                largest: 0,
                late: None,
                hellos: 0,
                got: Vec::new(),
                certificate,
                name: guest.local_ufrag,
                channel,
                hello: hello().unwrap(),
                psk: host.invite.psk().into(),
                prints: [remote.as_ref().into(), hash.as_ref().into()],
                lanes: None,
                report_out: None,
                told: Vec::new(),
                code: String::new(),
            }
        }

        fn drive(&mut self) {
            let mut buf = [0u8; 2000];
            while let Ok((n, source)) = self.socket.recv_from(&mut buf) {
                self.largest = self.largest.max(n);
                let Ok(contents) = buf[..n].try_into() else { continue };
                let packet = Receive { proto: Protocol::Udp, source, destination: self.address, contents };
                let _ = self.rtc.handle_input(Input::Receive(Instant::now(), packet));
                self.drain();
            }
            let _ = self.rtc.handle_input(Input::Timeout(Instant::now()));
            self.drain();
        }

        fn drain(&mut self) {
            loop {
                match self.rtc.poll_output() {
                    Ok(Output::Timeout(_)) | Err(_) => {
                        if self.hellos > 0 {
                            for (answer, to) in self.late.take().into_iter().flatten() {
                                let _ = self.socket.send_to(&answer, to);
                            }
                        }
                        return;
                    }
                    Ok(Output::Transmit(t)) => {
                        // A STUN success response, and a handshake record with a ClientHello.
                        if t.contents.starts_with(&[1, 1])
                            && let Some(late) = &mut self.late
                        {
                            late.push((t.contents.to_vec(), t.destination));
                            continue;
                        }
                        self.hellos += usize::from(t.contents[0] == 22 && t.contents[13] == 1);
                        let _ = self.socket.send_to(&t.contents, t.destination);
                    }
                    Ok(Output::Event(Event::ChannelOpen(..))) => self.tell(&self.hello.message.clone()),
                    Ok(Output::Event(Event::ChannelData(m))) if self.connected => self.told.push(m.data),
                    Ok(Output::Event(Event::ChannelData(m))) => {
                        let prints = [&self.prints[0][..], &self.prints[1]];
                        let Ok((keys, done)) = finish(&self.psk, prints, &self.hello, &m.data) else {
                            continue;
                        };
                        self.tell(&done);
                        self.lanes = Some(Lanes::of_guest(&keys));
                        self.report_out = Some(Sealer::new(&keys.guest_report, sframe::GUEST_REPORT));
                        (self.code, self.name) = (keys.code, keys.name);
                        self.connected = true;
                    }
                    Ok(Output::Event(Event::MediaData(m))) => {
                        let lanes = self.lanes.as_mut().expect("media before the keys");
                        let data = if m.mid == mids().0 {
                            lanes.audio_in.sound(&m.data)
                        } else {
                            lanes.video_in.picture(&m.data)
                        };
                        self.got.push((m.mid, data.expect("not encrypted for this guest")));
                    }
                    Ok(Output::Event(_)) => {}
                }
            }
        }

        fn tell(&mut self, message: &[u8]) {
            assert!(self.rtc.channel(self.channel).unwrap().write(true, message).unwrap());
        }

        fn send(&mut self, mid: Mid, pt: u8, time: MediaTime, data: &[u8]) {
            let lanes = self.lanes.as_mut().unwrap();
            let sealed =
                if mid == mids().0 { lanes.audio_out.sound(data) } else { lanes.video_out.picture(data) };
            self.send_plain(mid, pt, time, &sealed.unwrap());
        }

        /// Sends it as it is, which no page does.
        fn send_plain(&mut self, mid: Mid, pt: u8, time: MediaTime, data: &[u8]) {
            if let Some(writer) = self.rtc.writer(mid) {
                writer.write(pt.into(), Instant::now(), time, data.to_vec()).unwrap();
            }
        }
    }

    fn nal(header: u8, len: usize) -> Vec<u8> {
        // 0x11 upwards never forms a start code.
        let body = (0..len).map(|i| 0x11 + (i % 200) as u8);
        [0, 0, 0, 1, header].into_iter().chain(body).collect()
    }

    fn picture() -> Vec<u8> {
        [nal(0x67, 12), nal(0x68, 4), nal(0x65, 9000)].concat()
    }

    const SOUND: [u8; 40] = [0xfc; 40];

    /// Drives host and guests until `done` or for `limit`, and returns what the host saw.
    fn run(
        host: &mut Host,
        guests: &mut [&mut TestGuest],
        limit: Duration,
        mut done: impl FnMut(&[Happening], &[&mut TestGuest]) -> bool,
    ) -> Vec<Happening> {
        let (_post, inbox) = mailbox::<()>().unwrap();
        let end = Instant::now() + limit;
        let mut seen = Vec::new();
        while Instant::now() < end && !done(&seen, guests) {
            for guest in guests.iter_mut() {
                guest.drive();
            }
            seen.extend(host.drive().unwrap());
            host.wait(&inbox, Duration::from_millis(2)).unwrap();
        }
        seen
    }

    fn connected(seen: &[Happening]) -> bool {
        seen.iter().any(|h| matches!(h, Happening::Connected))
    }

    fn refusals(seen: &[Happening]) -> Vec<Reason> {
        seen.iter().filter_map(|h| if let Happening::Refused(r) = h { Some(*r) } else { None }).collect()
    }

    fn connect(host: &mut Host, guest: &mut TestGuest) {
        let seen =
            run(host, &mut [guest], Duration::from_secs(10), |seen, g| connected(seen) && g[0].connected);
        assert!(connected(&seen) && guest.connected, "not connected");
    }

    #[test]
    fn a_taken_usual_port_gives_way_to_a_free_one() {
        let here = IpAddr::from([127, 0, 0, 1]);
        let mut place = Place::find(&[]);
        (place.outward, place.near) = (vec![here], Vec::new());
        // Whatever is free now stands for the usual port.
        let usual = UdpSocket::bind((here, 0)).unwrap().local_addr().unwrap().port();
        let (sockets, _) = settle_usual(&mut place, usual).unwrap();
        assert!(sockets.iter().all(|(_, at)| at.port() == usual), "the usual port is free");
        let (others, _) = settle_usual(&mut place, usual).unwrap();
        assert!(others.iter().all(|(_, at)| at.port() != usual && at.port() != 0), "it is taken");
    }

    #[test]
    fn an_invited_guest_exchanges_media() {
        let mut host = host();
        let mut guest = TestGuest::new(&host, "abcd", None);
        connect(&mut host, &mut guest);
        let (audio, video) = mids();
        let (_post, inbox) = mailbox::<()>().unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        let mut arrived = HashSet::new();
        let mut back = HashSet::new();
        for n in 0u64.. {
            assert!(Instant::now() < end, "host got {arrived:?}, guest got {back:?}");
            let time = n * 33_333_333;
            host.send(Kind::Video, &Frame { data: picture().into(), pts: time }).unwrap();
            host.send(Kind::Audio, &Frame { data: SOUND.to_vec().into(), pts: time }).unwrap();
            guest.send(video, 108, MediaTime::from_90khz(n * 3000), &picture());
            guest.send(audio, 111, MediaTime::new(n * 960, Frequency::FORTY_EIGHT_KHZ), &SOUND);
            for h in host.drive().unwrap() {
                if let Happening::Media { kind, frame, .. } = h {
                    let expected = if kind == Kind::Audio { SOUND.to_vec() } else { picture() };
                    assert_eq!(*frame.data, expected[..]);
                    arrived.insert(kind == Kind::Audio);
                }
            }
            guest.drive();
            for (mid, data) in guest.got.drain(..) {
                let expected = if mid == audio { SOUND.to_vec() } else { picture() };
                assert_eq!(data, expected);
                back.insert(mid == audio);
            }
            if arrived.len() == 2 && back.len() == 2 {
                break;
            }
            host.wait(&inbox, Duration::from_millis(20)).unwrap();
        }
        host.hang_up();
    }

    #[test]
    fn a_report_arrives_whole_or_not_at_all() {
        let mut host = host();
        let mut guest = TestGuest::new(&host, "abcd", None);
        connect(&mut host, &mut guest);
        let reports = |seen: &[Happening]| -> Vec<usize> {
            seen.iter()
                .filter_map(|h| if let Happening::Report { text: r, .. } = h { Some(r.len()) } else { None })
                .collect()
        };
        // Noise and a repeated part leave the call and the report alone. The parts are small, since
        // str0m as a sender keeps only ten packets at a time.
        let part = |guest: &mut TestGuest, more: u8, text: &[u8]| {
            guest.report_out.as_mut().unwrap().part(&[&[more], text].concat()).unwrap()
        };
        let (first, last) = (part(&mut guest, 1, &[b'a'; 3000]), part(&mut guest, 0, b"end"));
        for message in [b"noise", &first[..], &first, &last] {
            guest.tell(message);
        }
        let seen = run(&mut host, &mut [&mut guest], Duration::from_secs(5), |s, _| !reports(s).is_empty());
        assert_eq!(reports(&seen), [3003]);
        host.report_arrived();
        run(&mut host, &mut [&mut guest], Duration::from_secs(5), |_, g| !g[0].told.is_empty());
        assert_eq!(guest.told, [ARRIVED]);

        for _ in 0..REPORT / 16_000 + 2 {
            let sealed = part(&mut guest, 1, &[b'a'; 16_000]);
            assert_eq!(host.session.as_mut().unwrap().told(&sealed), None);
            assert!(host.session.as_ref().unwrap().report.len() <= REPORT, "it does not grow forever");
        }
        assert!(host.call.as_ref().is_some_and(|c| !c.closed));
    }

    #[test]
    fn a_report_from_a_guest_of_amsel_arrives_and_is_answered() {
        let mut host = host();
        let guest = &mut visitor(&host);
        guest.connect().unwrap();
        visit(&mut host, guest, |here, there| connected(here) && connected(there));
        // More parts than a data channel takes at once, so they go out over several rounds.
        let text = vec![b'x'; 50_000];
        assert!(guest.send_report(&text, false));
        let mut got = None;
        let mut answered = false;
        visit(&mut host, guest, |here, there| {
            if let Some(report) = here.iter().find_map(|h| match h {
                Happening::Report { text, by_itself: false } => Some(text),
                _ => None,
            }) {
                got = Some(report.clone());
            }
            answered |= there.iter().any(|h| matches!(h, Happening::ReportArrived));
            got.is_some()
        });
        assert_eq!(got.as_deref(), Some(&text[..]));
        assert!(!answered, "no answer before the host has read the report");
        host.report_arrived();
        visit(&mut host, guest, |_, there| there.iter().any(|h| matches!(h, Happening::ReportArrived)));
        // The exchange: the host says that it takes part, and both send by themselves.
        assert!(host.collect());
        visit(&mut host, guest, |_, there| there.iter().any(|h| matches!(h, Happening::Collects)));
        assert!(host.send_report(&text, true));
        let mut got = None;
        visit(&mut host, guest, |_, there| {
            got = got.take().or_else(|| {
                there.iter().find_map(|h| match h {
                    Happening::Report { text, by_itself: true } => Some(text.clone()),
                    _ => None,
                })
            });
            got.is_some()
        });
        assert_eq!(got.as_deref(), Some(&text[..]));
        assert!(!host.report_waits());
        // Parts of a report which goes by itself keep a distance, the last one of a call does not.
        assert!(host.send_report(&text[..20_000], true));
        host.drive().unwrap();
        assert!(host.report_waits());
        host.hurry_report();
        host.drive().unwrap();
        assert!(!host.report_waits());
        // One the person sends waits behind one which goes by itself, and both arrive whole.
        let (swapped, chosen) = (vec![b'a'; 20_000], vec![b'm'; 100]);
        assert!(guest.send_report(&swapped, true));
        assert!(guest.send_report(&chosen, false));
        assert!(!guest.send_report(&chosen, true));
        let mut got = Vec::new();
        visit(&mut host, guest, |here, _| {
            got = here
                .iter()
                .filter_map(|h| match h {
                    Happening::Report { text, by_itself } => Some((text.clone(), *by_itself)),
                    _ => None,
                })
                .collect();
            got.len() == 2
        });
        assert_eq!(got, [(swapped, true), (chosen, false)]);
    }

    #[test]
    fn a_guest_which_says_so_may_replace_a_living_connection() {
        let mut host = host();
        let mut first = TestGuest::new(&host, "abcd", None);
        connect(&mut host, &mut first);
        let mut second = first.again(&host, "efgh");
        let seen = run(&mut host, &mut [&mut first, &mut second], Duration::from_secs(1), |_, _| false);
        assert!(!connected(&seen), "not without a word");

        let word = first.report_out.as_mut().unwrap().part(&[2]).unwrap();
        first.tell(&word);
        run(&mut host, &mut [&mut first], Duration::from_millis(200), |_, _| false);
        assert!(host.renewal.is_some());
        // Somebody else gains nothing by it.
        let mut other = TestGuest::new(&host, "ijkl", None);
        let seen = run(&mut host, &mut [&mut first, &mut other], Duration::from_secs(1), |_, _| false);
        assert!(!connected(&seen) && refusals(&seen) == [Reason::Busy]);
        let mut third = first.again(&host, "mnop");
        connect(&mut host, &mut third);
        assert!(host.renewal.is_none(), "it holds for one connection");
        assert!(host.call.as_ref().is_some_and(|c| !c.closed));
    }

    /// Chrome brings its half of the hybrid exchange along, Firefox waits to be asked for it, and
    /// an old one knows only DTLS 1.2. The keys of picture and sound do not depend on any of it.
    #[test]
    fn the_transport_is_as_safe_as_the_browser_allows() {
        for (version, group, agreed) in [
            (DtlsVersion::Dtls13, "X25519MLKEM768", "DTLS 1.3"),
            (DtlsVersion::Auto, "X25519MLKEM768", "DTLS 1.3"),
            (DtlsVersion::Dtls12, "X25519", "DTLS 1.2"),
        ] {
            let mut host = host();
            assert_eq!(host.quality().transport, None);
            let mut guest = TestGuest::speaking(version, &host);
            connect(&mut host, &mut guest);
            let expected = Transport { version: agreed, group, cipher: "SRTP_AEAD_AES_256_GCM" };
            assert_eq!(host.quality().transport, Some(expected), "{version}");
            assert_eq!(host.code(), guest.code);
            // IPv6 guarantees 1280 bytes, of which 48 are headers.
            assert!(guest.largest <= 1200, "a packet of {} bytes", guest.largest);
        }
    }

    #[test]
    fn a_handshake_before_the_path_is_confirmed_is_not_lost() {
        let mut host = host();
        let mut guest = TestGuest::speaking(DtlsVersion::Dtls13, &host);
        guest.late = Some(Vec::new());
        connect(&mut host, &mut guest);
        // Its share for ML-KEM does not fit into one packet. More than two were a repetition.
        assert_eq!(guest.hellos, 2);
    }

    /// A relay on this computer until the test ends.
    fn relay(ports: std::ops::RangeInclusive<u16>) -> (String, Sender<()>) {
        let mut server = amsel_relay::Server::new(0, ports).unwrap();
        let name = format!("{LOCAL}:{}", server.port().unwrap());
        let (stop, stopped) = channel();
        std::thread::spawn(move || {
            while stopped.try_recv() != Err(std::sync::mpsc::TryRecvError::Disconnected) {
                server.serve(Duration::from_millis(20)).unwrap();
            }
        });
        (name, stop)
    }

    #[test]
    fn a_guest_known_only_to_the_relay_gets_through() {
        let (name, _stop) = relay(47100..=47109);
        let mut host = host();
        host.open_ways(Scout::start(Plan { relays: vec![name], ..Default::default() })).unwrap();
        assert_eq!(host.reach(), Reach { relay: Some(true), own: true, ..Default::default() });
        let door = *host.ways.addresses().last().unwrap();
        assert!((47100..=47109).contains(&door.port()));
        let certificate = host.provider.dtls_provider.generate_certificate().unwrap();
        let mut guest =
            TestGuest::with(certificate, LOCAL, &host, "abcd", None, DtlsVersion::Auto, Some(door));
        connect(&mut host, &mut guest);
        assert_eq!(host.code(), guest.code);
    }

    #[test]
    fn a_silent_relay_holds_the_link_up_only_briefly() {
        let silent = UdpSocket::bind((LOCAL, 0)).unwrap();
        let mut host = host();
        let since = Instant::now();
        let relays = vec![silent.local_addr().unwrap().to_string()];
        host.open_ways(Scout::start(Plan { relays, ..Default::default() })).unwrap();
        assert!(since.elapsed() < PATIENCE + Duration::from_secs(1), "{:?}", since.elapsed());
        assert_eq!(host.reach(), Reach { relay: Some(false), own: true, ..Default::default() });
        let mut guest = TestGuest::new(&host, "abcd", None);
        connect(&mut host, &mut guest);
    }

    #[test]
    fn both_sides_show_the_same_code() {
        let mut host = host();
        let mut guest = TestGuest::new(&host, "abcd", None);
        connect(&mut host, &mut guest);
        assert_eq!(host.code(), guest.code);
        assert_eq!(host.code().len(), 7);
    }

    #[test]
    fn nothing_flows_before_the_keys() {
        for wrong in ["secret", "fingerprint", "nothing"] {
            let mut host = host();
            let mut guest = TestGuest::new(&host, "abcd", None);
            match wrong {
                "secret" => guest.psk = vec![0; 32],
                "fingerprint" => guest.prints[0] = vec![9; 32],
                // A page which leaves the layer out.
                _ => guest.hello.message.clear(),
            }
            let (audio, video) = mids();
            let (mut seen, end) = (Vec::new(), Instant::now() + Duration::from_secs(2));
            for n in 0u64.. {
                if Instant::now() >= end {
                    break;
                }
                let time = MediaTime::from_90khz(n * 1800);
                guest.send_plain(video, 108, time, &picture());
                guest.send_plain(audio, 111, MediaTime::new(n * 960, Frequency::FORTY_EIGHT_KHZ), &SOUND);
                host.send(Kind::Audio, &Frame { data: SOUND.to_vec().into(), pts: n * 20_000_000 }).unwrap();
                host.send(Kind::Video, &Frame { data: picture().into(), pts: n * 20_000_000 }).unwrap();
                seen.extend(run(&mut host, &mut [&mut guest], Duration::from_millis(20), |_, _| false));
            }
            assert!(!connected(&seen) && !guest.connected, "{wrong}");
            assert!(!seen.iter().any(|h| matches!(h, Happening::Media { .. })), "{wrong}");
            assert_eq!((host.quality().sealed, host.quality().opened), (0, 0), "{wrong}");
        }
    }

    /// Amsel as the guest of Amsel, until `done` or for five seconds.
    fn visit(host: &mut Host, guest: &mut Host, mut done: impl FnMut(&[Happening], &[Happening]) -> bool) {
        let (mut here, mut there) = (Vec::new(), Vec::new());
        let end = Instant::now() + Duration::from_secs(5);
        while !done(&here, &there) {
            assert!(Instant::now() < end, "nothing more happens");
            here.extend(host.drive().unwrap());
            there.extend(guest.drive().unwrap());
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn visitor(host: &Host) -> Host {
        let link = Link::read(&host.fragment()).unwrap();
        Host::join(&link, &[LOCAL.parse().unwrap()]).unwrap()
    }

    #[test]
    fn each_side_learns_which_devices_of_the_other_are_off() {
        let (mut host, mut guest) = (host(), None);
        let guest = guest.insert(visitor(&host));
        guest.connect().unwrap();
        visit(&mut host, guest, |here, there| connected(here) && connected(there));
        let theirs = |seen: &[Happening]| {
            seen.iter().filter_map(|h| if let Happening::Theirs(d) = h { Some(*d) } else { None }).next_back()
        };
        let muted = Devices { microphone: false, camera: true };
        let dark = Devices { microphone: true, camera: false };

        // A guest from before this message says nothing, and so it is told nothing.
        host.tell_devices(muted);
        for _ in 0..50 {
            assert_eq!(theirs(&guest.drive().unwrap()), None);
            host.drive().unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }

        guest.tell_devices(dark);
        visit(&mut host, guest, |here, _| theirs(here) == Some(dark));
        // Now the side which is called knows that it is understood.
        host.tell_devices(muted);
        visit(&mut host, guest, |_, there| theirs(there) == Some(muted));
        // Both on again, in both directions.
        guest.tell_devices(Devices::default());
        host.tell_devices(Devices::default());
        visit(&mut host, guest, |here, there| {
            theirs(here) == Some(Devices::default()) && theirs(there) == Some(Devices::default())
        });
    }

    #[test]
    fn a_word_about_devices_is_read_as_it_was_written() {
        for microphone in [false, true] {
            for camera in [false, true] {
                let devices = Devices { microphone, camera };
                assert_eq!(Devices::read(&devices.message()), Some(devices));
            }
        }
        assert_eq!(Devices::read(&[DEVICES]), None);
        assert_eq!(Devices::read(&[0, 1]), None);
    }

    #[test]
    fn amsel_can_be_the_guest() {
        let (mut host, mut guest) = (host(), None);
        let guest = guest.insert(visitor(&host));
        // Nothing leaves before the person wants to join.
        for _ in 0..20 {
            guest.drive().unwrap();
            assert!(host.drive().unwrap().is_empty() && host.session.is_none());
        }
        guest.connect().unwrap();
        visit(&mut host, guest, |here, there| connected(here) && connected(there));
        assert_eq!(host.code(), guest.code());
        assert_eq!(host.code().len(), 7);
        let transport = guest.quality().transport.expect("a handshake");
        assert_eq!(Some(transport), host.quality().transport);

        let sound = Frame { data: vec![0xfc, 1, 2, 3].into(), pts: 20_000_000 };
        let shown = Frame { data: picture().into(), pts: 33_000_000 };
        for end in [&mut host, &mut *guest] {
            end.send(Kind::Audio, &sound).unwrap();
            end.send(Kind::Video, &shown).unwrap();
        }
        let got = |seen: &[Happening]| {
            let has = |wanted, frame: &Frame| {
                seen.iter().any(|h| {
                    matches!(h, Happening::Media { kind, frame: f, .. }
                    if *kind == wanted && f.data == frame.data)
                })
            };
            has(Kind::Audio, &sound) && has(Kind::Video, &shown)
        };
        visit(&mut host, guest, |here, there| got(here) && got(there));
        guest.hang_up();
        visit(&mut host, guest, |here, _| here.iter().any(|h| matches!(h, Happening::Closed(End::Guest))));
        // Whoever has got through is silent in the own network, also after the call.
        std::thread::sleep(near::pause(0) * 2);
        guest.drive().unwrap();
        assert_eq!(guest.visit.as_ref().unwrap().announce, None);
    }

    #[test]
    fn amsel_as_the_guest_takes_the_way_over_the_server_of_the_link() {
        for covered in [true, false] {
            over_the_server_of_the_link(covered);
        }
    }

    fn over_the_server_of_the_link(covered: bool) {
        let (access, _stop) = crate::turn::tests::server(covered);
        let mut host = host();
        host.open_ways(Scout::start(Plan { turn: vec![access], ..Default::default() })).unwrap();
        assert_eq!((host.reach().turn, host.reach().covered), (Some(true), Some(covered)));
        let mut link = Link::read(&host.fragment()).unwrap();
        // Nobody answers at the only address of the host itself.
        let silent = UdpSocket::bind((LOCAL, 0)).unwrap();
        link.addresses = vec![silent.local_addr().unwrap()];
        let mut guest = Host::join(&link, &[LOCAL.parse().unwrap()]).unwrap();
        guest.visit.as_mut().unwrap().detour = Duration::from_millis(300);
        guest.connect().unwrap();
        visit(&mut host, &mut guest, |here, there| connected(here) && connected(there));
        assert_eq!(host.code(), guest.code());
        // Without such a server in the link nobody gets through.
        link.seat = None;
        let mut lost = Host::join(&link, &[LOCAL.parse().unwrap()]).unwrap();
        lost.visit.as_mut().unwrap().answer = Duration::from_millis(600);
        lost.connect().unwrap();
        visit(&mut host, &mut lost, |_, there| {
            there.iter().any(|h| matches!(h, Happening::Failed(Trouble::NoAnswer)))
        });
    }

    #[test]
    fn only_a_guest_in_the_own_network_is_let_in() {
        let mut host = host();
        let at = |text: &str| -> SocketAddr { text.parse().unwrap() };
        let wlan = Segment::test("192.168.1.2", "255.255.255.0");
        let now = Instant::now();
        let guest = at("192.168.1.3:40000");
        let said = host.invite.announce(guest);
        assert!(host.believes(&wlan, &said, guest, now) && host.believes(&wlan, &said, guest, now));
        // Heard and sent again from somewhere else, or made without the link.
        for other in ["192.168.1.4:40000", "192.168.1.3:40001"] {
            assert!(!host.believes(&wlan, &said, at(other), now), "{other}");
        }
        let stranger = Invite::new([9; 32]).unwrap().announce(guest);
        assert!(!host.believes(&wlan, &stranger, guest, now));
        // Nothing is ever sent out of the own network, whoever asks for it.
        for away in ["192.168.2.3:40000", "198.51.100.1:40000", "[2001:db8::1]:40000"] {
            let said = host.invite.announce(at(away));
            assert!(!host.believes(&wlan, &said, at(away), now), "{away}");
        }
        // Only so many places for one link; the known ones stay.
        for port in 1..200 {
            let next = SocketAddr::new(guest.ip(), port);
            let later = now + Duration::from_secs(port.into());
            assert_eq!(host.believes(&wlan, &host.invite.announce(next), next, later), port < PLACES as u16);
        }
        assert!(host.believes(&wlan, &said, guest, now + Duration::from_secs(300)));
    }

    #[test]
    fn a_guest_opens_a_new_connection_when_the_old_one_is_gone() {
        let mut host = host();
        let mut guest = visitor(&host);
        guest.connect().unwrap();
        visit(&mut host, &mut guest, |here, there| connected(here) && connected(there));
        // The way is gone: the guest is in another network now.
        guest.sockets = bind(&[LOCAL.parse().unwrap()], 0).unwrap();
        guest.session.as_mut().unwrap().rtc.disconnect();
        // What was still under way is read first. Then the times pass at once, instead of waits
        // made short: on a slow computer the guest gave up each new connection for the next one
        // before it was made.
        host.drive().unwrap();
        for end in [&mut host, &mut guest] {
            end.call.as_mut().unwrap().heard -= QUIET;
        }
        let tried = &mut guest.visit.as_mut().unwrap().tried;
        *tried = tried.map(|at| at - AGAIN);
        visit(&mut host, &mut guest, |here, there| {
            connected(here) && connected(there) && there.iter().any(|h| matches!(h, Happening::Resumed))
        });
        assert_eq!(host.code(), guest.code());
        // One new connection was enough.
        assert_eq!(host.used.len(), 2);
    }

    #[test]
    fn a_guest_gives_up_when_nobody_answers() {
        let mut host = host();
        // Another secret, and the certificate of this link.
        let other = Invite::new(host.fingerprint.clone().try_into().unwrap()).unwrap();
        let fragment = other.fragment(&[host.sockets[0].1], None);
        let mut guest = Host::join(&Link::read(&fragment).unwrap(), &[LOCAL.parse().unwrap()]).unwrap();
        guest.visit.as_mut().unwrap().answer = Duration::from_millis(300);
        guest.connect().unwrap();
        visit(&mut host, &mut guest, |here, there| {
            refusals(here) == [Reason::WrongSecret]
                && there.iter().any(|h| matches!(h, Happening::Failed(Trouble::NoAnswer)))
        });
        // Nothing is due any more, or its loop would never sleep again.
        assert_eq!(guest.visit.as_ref().unwrap().announce, None);
    }

    #[test]
    fn a_plain_frame_in_a_call_is_refused() {
        let mut host = host();
        let mut guest = TestGuest::new(&host, "abcd", None);
        connect(&mut host, &mut guest);
        let (audio, video) = mids();
        for n in 0..5 {
            guest.send_plain(video, 108, MediaTime::from_90khz(n * 3000), &picture());
            guest.send_plain(audio, 111, MediaTime::new(n * 960, Frequency::FORTY_EIGHT_KHZ), &SOUND);
        }
        let seen = run(&mut host, &mut [&mut guest], Duration::from_secs(1), |_, _| false);
        assert!(!seen.iter().any(|h| matches!(h, Happening::Media { .. } | Happening::Closed(_))));
        assert!(host.quality().refused >= 8, "{}", host.quality().refused);
        assert!(host.quality().why.is_some());
        // The call goes on.
        for n in 5..15 {
            guest.send(audio, 111, MediaTime::new(n * 960, Frequency::FORTY_EIGHT_KHZ), &SOUND);
        }
        let seen = run(&mut host, &mut [&mut guest], Duration::from_secs(1), |_, _| false);
        assert!(seen.iter().any(|h| matches!(h, Happening::Media { .. })));
    }

    #[test]
    fn a_wrong_secret_is_refused_once() {
        let mut host = host();
        let other = Invite::new([0; 32]).unwrap();
        let socket = UdpSocket::bind((LOCAL, 0)).unwrap();
        let name = format!("amsel4{}:abcd", "A".repeat(112));
        for _ in 0..10 {
            socket.send_to(&request(&name, other.password()), host.sockets[0].1).unwrap();
        }
        let seen = run(&mut host, &mut [], Duration::from_millis(500), |_, _| false);
        assert_eq!(refusals(&seen), [Reason::WrongSecret]);
        assert_eq!(seen.len(), 1);
        socket.set_nonblocking(true).unwrap();
        assert!(socket.recv_from(&mut [0; 100]).is_err(), "a stranger got an answer");
    }

    /// A request with a well formed name, signed with another secret.
    fn forged() -> Vec<u8> {
        let other = Invite::new([0; 32]).unwrap();
        request(&format!("amsel4{}:abcd", "A".repeat(112)), other.password())
    }

    fn silent(socket: &UdpSocket) -> bool {
        socket.set_nonblocking(true).unwrap();
        socket.recv_from(&mut [0; 100]).is_err()
    }

    #[test]
    fn nothing_is_answered_without_the_secret() {
        let mut host = host();
        let socket = UdpSocket::bind((LOCAL, 0)).unwrap();
        for i in 0..1000u32 {
            let data = if i % 2 == 0 { forged() } else { i.to_be_bytes().repeat(8) };
            socket.send_to(&data, host.sockets[0].1).unwrap();
            if i % 100 == 99 {
                host.drive().unwrap();
            }
        }
        run(&mut host, &mut [], Duration::from_millis(200), |_, _| false);
        assert!(silent(&socket), "a stranger got an answer");
    }

    #[test]
    fn one_source_is_limited() {
        let mut host = host();
        let socket = UdpSocket::bind((LOCAL, 0)).unwrap();
        let forged = forged();
        for _ in 0..200 {
            socket.send_to(&forged, host.sockets[0].1).unwrap();
        }
        host.drive().unwrap();
        assert_eq!(host.limiter.total, CHECKS_PER_SOURCE);
        assert!(silent(&socket));
        let mut guest = TestGuest::at("127.0.0.2", &host, "abcd", None);
        connect(&mut host, &mut guest);
    }

    #[test]
    fn the_limits_hold_over_all_sources() {
        let (mut limiter, now) = (Limiter::default(), Instant::now());
        let source = |n: u32| IpAddr::from((0x0a00_0000 + n).to_be_bytes());
        let allowed = (0..30_000).filter(|&n| limiter.allow(source(n), now)).count();
        assert_eq!(allowed, CHECKS as usize);
        assert_eq!(limiter.sources.len(), SOURCES);
        assert!(limiter.allow(source(0), now + Duration::from_secs(1)));
        // Addresses of one /64 count as one source.
        let mut limiter = Limiter::default();
        let near = |n: u16| format!("2001:db8::{n:x}").parse().unwrap();
        let allowed = (0..200).filter(|&n| limiter.allow(near(n), now)).count();
        assert_eq!(allowed, CHECKS_PER_SOURCE as usize);
    }

    #[test]
    fn an_expired_link_admits_nobody() {
        let mut host = host();
        host.valid = Duration::ZERO;
        let mut guest = TestGuest::new(&host, "abcd", None);
        let seen = run(&mut host, &mut [&mut guest], Duration::from_secs(1), |_, _| false);
        assert_eq!(seen.iter().filter(|h| matches!(h, Happening::Expired)).count(), 1);
        assert!(!connected(&seen) && !guest.connected);
    }

    #[test]
    fn a_running_call_outlives_the_link() {
        let mut host = host();
        let mut guest = TestGuest::new(&host, "abcd", None);
        connect(&mut host, &mut guest);
        host.valid = Duration::ZERO;
        let seen = run(&mut host, &mut [&mut guest], Duration::from_millis(300), |_, _| false);
        assert!(!seen.iter().any(|h| matches!(h, Happening::Expired | Happening::Closed(_))));
    }

    #[test]
    fn a_second_guest_is_refused() {
        let mut host = host();
        let mut first = TestGuest::new(&host, "abcd", None);
        connect(&mut host, &mut first);
        let mut second = TestGuest::new(&host, "efgh", None);
        let seen = run(&mut host, &mut [&mut first, &mut second], Duration::from_secs(2), |_, _| false);
        assert_eq!(refusals(&seen), [Reason::Busy]);
        assert!(!second.connected);
        assert!(!seen.iter().any(|h| matches!(h, Happening::Closed(_))));
        for i in 0..5 {
            host.send(Kind::Audio, &Frame { data: SOUND.to_vec().into(), pts: i * 20_000_000 }).unwrap();
            run(&mut host, &mut [&mut first], Duration::from_millis(20), |_, _| false);
        }
        assert!(!first.got.is_empty(), "the first guest no longer gets anything");
    }

    /// A call which has gone quiet after `quiet`.
    fn quiet_call(quiet: Duration) -> (Host, TestGuest) {
        let mut host = host();
        host.quiet = quiet;
        let mut guest = TestGuest::new(&host, "abcd", None);
        connect(&mut host, &mut guest);
        let seen = run(&mut host, &mut [], quiet * 3, |_, _| false);
        assert!(seen.iter().any(|h| matches!(h, Happening::Interrupted)));
        (host, guest)
    }

    #[test]
    fn the_same_guest_may_come_back() {
        let (mut host, first) = quiet_call(Duration::from_millis(100));
        let mut second = first.again(&host, "efgh");
        let seen = run(&mut host, &mut [&mut second], Duration::from_secs(10), |seen, g| {
            connected(seen) && g[0].connected && seen.iter().any(|h| matches!(h, Happening::Resumed))
        });
        assert!(connected(&seen) && second.connected, "not connected again");
        assert!(seen.iter().any(|h| matches!(h, Happening::Resumed)));
        assert!(refusals(&seen).is_empty());
    }

    #[test]
    fn a_replayed_first_packet_changes_nothing() {
        let (mut host, first) = quiet_call(Duration::from_millis(100));
        let mut second = first.again(&host, "efgh");
        run(&mut host, &mut [&mut second], Duration::from_secs(10), |seen, g| {
            connected(seen) && g[0].connected
        });
        run(&mut host, &mut [], Duration::from_millis(300), |_, _| false);
        // The name of the connection which was replaced, as a recording of its first packet has it.
        let socket = UdpSocket::bind((LOCAL, 0)).unwrap();
        let replay = request(&format!("{}:abcd", first.name), host.invite.password());
        socket.send_to(&replay, host.sockets[0].1).unwrap();
        let seen = run(&mut host, &mut [], Duration::from_millis(100), |_, _| false);
        assert!(!connected(&seen) && refusals(&seen).is_empty());
        assert!(silent(&socket), "the replayed packet got an answer");
        let back = run(&mut host, &mut [&mut second], Duration::from_secs(10), |seen, _| {
            seen.iter().any(|h| matches!(h, Happening::Resumed))
        });
        assert!(back.iter().any(|h| matches!(h, Happening::Resumed)), "the second connection is gone");
    }

    #[test]
    fn another_certificate_is_busy() {
        let (mut host, _first) = quiet_call(Duration::from_millis(100));
        let mut stranger = TestGuest::new(&host, "efgh", None);
        let seen = run(&mut host, &mut [&mut stranger], Duration::from_secs(1), |_, _| false);
        assert_eq!(refusals(&seen), [Reason::Busy]);
        assert!(!stranger.connected);
    }

    #[test]
    fn an_active_call_is_not_replaced() {
        let mut host = host();
        host.quiet = Duration::from_secs(1);
        let mut first = TestGuest::new(&host, "abcd", None);
        connect(&mut host, &mut first);
        let mut second = first.again(&host, "efgh");
        let (audio, _) = mids();
        let (mut seen, end) = (Vec::new(), Instant::now() + Duration::from_secs(2));
        for n in 0u64.. {
            if Instant::now() >= end {
                break;
            }
            first.send(audio, 111, MediaTime::new(n * 960, Frequency::FORTY_EIGHT_KHZ), &SOUND);
            seen.extend(run(&mut host, &mut [&mut first, &mut second], Duration::from_millis(20), |_, _| {
                false
            }));
        }
        assert!(!second.connected && !connected(&seen) && refusals(&seen).is_empty());
        assert!(!seen.iter().any(|h| matches!(h, Happening::Interrupted | Happening::Closed(_))));
    }

    #[test]
    fn a_call_which_stays_quiet_is_lost() {
        let mut host = host();
        (host.quiet, host.lost) = (Duration::from_millis(100), Duration::from_millis(300));
        let mut guest = TestGuest::new(&host, "abcd", None);
        connect(&mut host, &mut guest);
        let seen = run(&mut host, &mut [], Duration::from_millis(600), |_, _| false);
        assert_eq!(seen.iter().filter(|h| matches!(h, Happening::Closed(End::Lost))).count(), 1);
    }

    #[test]
    fn another_certificate_fails() {
        let mut host = host();
        let mut guest = TestGuest::new(&host, "abcd", Some([9; 32]));
        let seen = run(&mut host, &mut [&mut guest], Duration::from_secs(3), |_, _| false);
        assert!(!connected(&seen));
    }

    #[test]
    fn a_pause_in_the_sound_is_not_a_loss() {
        let mut host = host();
        let mut guest = TestGuest::new(&host, "abcd", None);
        connect(&mut host, &mut guest);
        let audio = mids().0;
        let mut seen = Vec::new();
        // Three packets, a second without any, three more: the sequence numbers go on.
        for n in [0, 1, 2, 52, 53, 54] {
            guest.send(audio, 111, MediaTime::new(n * 960, Frequency::FORTY_EIGHT_KHZ), &SOUND);
            seen.extend(run(&mut host, &mut [&mut guest], Duration::from_millis(100), |_, _| false));
        }
        let heard: Vec<bool> = seen
            .iter()
            .filter_map(|h| match h {
                Happening::Media { kind: Kind::Audio, contiguous, .. } => Some(*contiguous),
                _ => None,
            })
            .collect();
        assert!(heard.len() >= 5 && heard.iter().skip(1).all(|&c| c), "{heard:?}");
    }

    #[test]
    fn a_bad_picture_does_not_end_the_call() {
        let mut host = host();
        let mut guest = TestGuest::new(&host, "abcd", None);
        connect(&mut host, &mut guest);
        let (_post, inbox) = mailbox::<()>().unwrap();
        let (mut media, mut damaged) = (0, 0);
        let end = Instant::now() + Duration::from_secs(20);
        let mut n = 0u16;
        while Instant::now() < end && (n < 200 || media < 190) {
            if n < 200 {
                let data = match n {
                    50 | 120 => vec![0x78, 0xff, 0xff, 1, 2],
                    _ => {
                        let lanes = guest.lanes.as_mut().unwrap();
                        // One packet holds one unit without its start code.
                        lanes.video_out.picture(&nal(0x65, 6)).unwrap().split_off(4)
                    }
                };
                let time = u32::from(n) * 3000;
                let seq = u64::from(n + 100).into();
                let packet = RtpWrite::new(108.into(), seq, time, Instant::now(), data).marker(true);
                guest.rtc.direct_api().stream_tx(&1002.into()).unwrap().write_rtp(packet);
                n += 1;
            }
            guest.drive();
            for h in host.drive().unwrap() {
                match h {
                    Happening::Media { .. } => media += 1,
                    Happening::Damaged => damaged += 1,
                    Happening::Closed(_) => panic!("the call ended"),
                    _ => {}
                }
            }
            host.wait(&inbox, Duration::from_millis(5)).unwrap();
        }
        assert!(media >= 190, "only {media} pictures arrived, {damaged} damaged");
        assert!(damaged > 0, "the bad packets were not noticed");
    }

    #[test]
    fn junk_from_the_guest_does_not_end_the_call() {
        let mut host = host();
        let mut guest = TestGuest::new(&host, "abcd", None);
        connect(&mut host, &mut guest);
        // A fixed seed, so that a failure can be repeated.
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut random = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for i in 0..10_000 {
            let mut data: Vec<u8> = (0..1 + random() % 1200).map(|_| random() as u8).collect();
            // Half of them look like RTP, RTCP or DTLS, which reach deeper.
            if i % 2 == 0 {
                data[0] = [0x80, 0x81, 0x90, 22, 23, 21][(random() % 6) as usize];
            }
            guest.socket.send_to(&data, host.sockets[0].1).unwrap();
            if i % 100 == 99 {
                let seen = host.drive().unwrap();
                assert!(!seen.iter().any(|h| matches!(h, Happening::Closed(_))), "the call ended");
            }
        }
        let seen = run(&mut host, &mut [&mut guest], Duration::from_millis(500), |_, _| false);
        assert!(!seen.iter().any(|h| matches!(h, Happening::Closed(_))), "the call ended");
    }

    #[test]
    fn gate_waits_for_a_keyframe_after_a_gap() {
        let (mut gate, t) = (Gate::default(), Instant::now());
        // The first keyframe can get lost while the connection is being set up.
        assert_eq!(gate.check(false, true, t), (false, true));
        assert_eq!(gate.check(true, true, t), (true, false));
        assert_eq!(gate.check(false, true, t), (true, false));
        assert_eq!(gate.check(false, false, t), (false, true));
        assert_eq!(gate.check(false, true, t), (false, false));
        let later = t + Duration::from_millis(500);
        assert_eq!(gate.check(false, true, later), (false, true));
        assert_eq!(gate.check(true, true, later), (true, false));
    }

    #[test]
    fn the_gate_asks_again_after_the_round_trip() {
        let (mut gate, t) = (Gate::default(), Instant::now());
        for (round_trip, after) in [(None, 500), (Some(5), 200), (Some(100), 300), (Some(900), 500)] {
            gate.round_trip = round_trip.map(Duration::from_millis);
            gate.check(true, true, t);
            assert_eq!(gate.check(false, false, t), (false, true));
            assert_eq!(gate.check(false, true, t + Duration::from_millis(after - 1)), (false, false));
            assert_eq!(gate.check(false, true, t + Duration::from_millis(after)), (false, true));
        }
    }

    #[test]
    fn quality_names_the_path_without_the_address() {
        let own: Vec<IpAddr> = vec!["2001:db8:1:2::1".parse().unwrap()];
        for (remote, path) in [
            ("192.168.1.9", "local"),
            ("169.254.3.4", "local"),
            ("192.0.2.7", "internet-v4"),
            ("::ffff:10.0.0.1", "local"),
            ("fd00::5", "local"),
            ("fe80::5", "local"),
            ("2001:db8:1:2:aaaa::9", "local"),
            ("2001:db8:9:9::9", "internet-v6"),
        ] {
            assert_eq!(path_to(remote.parse().unwrap(), &own), path, "{remote}");
        }
    }

    /// The program sends first only to what a guest with the link has left, and never into a network
    /// at home or to this computer.
    #[test]
    fn the_meeting_place_opens_only_ways_to_the_internet() {
        let mut host = host();
        assert!(!Link::read(&host.fragment()).unwrap().meets);
        let (post, heard) = mailbox().unwrap();
        let (tx, orders) = channel();
        host.meet(Line::new(Box::new(move |order| tx.send(order).unwrap()), heard));
        assert!(matches!(orders.try_recv(), Ok(Order::Listen(topic)) if topic == host.invite.topic()));
        assert!(Link::read(&host.fragment()).unwrap().meets && host.reach().meet);
        let places = |some: [&str; 3]| some.map(|a| a.parse::<SocketAddr>().unwrap());
        let stranger = Invite::new([7; 32]).unwrap();
        assert!(post.send(stranger.meet(&places(["198.51.100.1:1", "198.51.100.2:2", "198.51.100.3:3"]))));
        assert!(post.send(host.invite.meet(&places(["192.168.1.9:4", "127.0.0.1:5", "198.51.100.7:6"]))));
        host.welcome(Instant::now());
        assert_eq!(host.places.iter().copied().collect::<Vec<_>>(), ["198.51.100.7:6".parse().unwrap()]);
    }
}
