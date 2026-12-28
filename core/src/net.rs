// SPDX-License-Identifier: GPL-3.0-or-later
//! WebRTC transport: one UDP port, one invited guest, H.264 and Opus in and out.
//!
//! str0m does no I/O itself. The first packet of a guest carries everything that is needed to
//! create the session, see `link.rs`; until then nothing is answered.

use std::collections::{HashMap, HashSet};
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
use crate::keys::{Exchange, Keys};
use crate::link::{Guest, Invite, Refusal};
use crate::media::{Frame, Kind};
use crate::sframe::{self, Opener, Sealer};

/// SSRCs of what the native side sends; the guest page does not need to know them.
const AUDIO: u32 = 0x1a11_a001;
const VIDEO: u32 = 0x1a11_a002;
const RTX: u32 = 0x1a11_a003;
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
    /// "local", "internet-v4" or "internet-v6".
    pub path: Option<&'static str>,
    /// Frames encrypted for the guest, decrypted from the guest, and refused.
    pub sealed: u64,
    pub opened: u64,
    pub refused: u64,
    /// How the packets below them are protected, once the handshake is done.
    pub transport: Option<Transport>,
}

/// How the guest at `remote` is reached from a computer with these addresses.
pub fn path_to(remote: IpAddr, own: &[IpAddr]) -> &'static str {
    let network = |a: &Ipv6Addr| a.segments()[..4].to_vec();
    match remote.to_canonical() {
        IpAddr::V4(a) if a.is_private() || a.is_link_local() || a.is_loopback() => "local",
        IpAddr::V4(_) => "internet-v4",
        IpAddr::V6(a) if a.is_loopback() || a.is_unique_local() || a.is_unicast_link_local() => "local",
        // Two global addresses with the same first half are in the same network.
        IpAddr::V6(a) if own.iter().any(|o| matches!(o, IpAddr::V6(o) if network(o) == network(&a))) => {
            "local"
        }
        IpAddr::V6(_) => "internet-v6",
    }
}

/// The first stable global IPv6 address in the text of /proc/net/if_inet6; a temporary privacy
/// address only if there is no other.
fn stable_ipv6(text: &str) -> Option<Ipv6Addr> {
    let usable = text.lines().filter_map(|line| {
        let mut columns = line.split_whitespace();
        let address = Ipv6Addr::from(u128::from_str_radix(columns.next()?, 16).ok()?);
        let scope = u8::from_str_radix(columns.nth(2)?, 16).ok()?;
        let flags = u8::from_str_radix(columns.next()?, 16).ok()?;
        let unique_local = address.octets()[0] & 0xfe == 0xfc;
        // Deprecated, tentative and duplicate addresses do not work.
        (scope == 0 && !unique_local && flags & 0x68 == 0).then_some((flags & 1, address))
    });
    usable.min_by_key(|(temporary, _)| *temporary).map(|(_, address)| address)
}

/// The addresses of this computer a guest could reach. Nothing is sent to find them.
fn own_addresses() -> Vec<IpAddr> {
    let v6 = std::fs::read_to_string("/proc/net/if_inet6").ok().and_then(|t| stable_ipv6(&t));
    // Connecting a UDP socket only chooses the route and with it the source address.
    let v4 = UdpSocket::bind("0.0.0.0:0").and_then(|s| {
        s.connect("192.0.2.1:9")?;
        s.local_addr()
    });
    let v4 = v4.ok().map(|a| a.ip()).filter(|ip| !ip.is_loopback() && !ip.is_unspecified());
    v4.into_iter().chain(v6.map(IpAddr::V6)).collect()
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
        for ip in own_addresses().into_iter().filter(|ip| elsewhere.contains(&ip.is_ipv4())) {
            open(ip, &mut sockets)?;
        }
    }
    if sockets.is_empty() {
        bail!(Trouble::NoAddress);
    }
    Ok(sockets)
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
    /// What the bandwidth estimation allows for video, in kbit/s.
    Estimate(u32),
    /// The guest has sent its report. What is in it is not checked yet.
    Report(Vec<u8>),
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
    /// The guest hung up.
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
    channel: ChannelId,
    keys: Agreement,
    /// What has come of a report of the guest so far.
    report: Vec<u8>,
}

/// What a guest says after the agreement.
#[derive(PartialEq, Debug)]
enum Told {
    Report(Vec<u8>),
    /// Its picture stands still and a new connection shall help, although this one is alive.
    Renewal,
}

/// How long a guest which has said so may replace a connection which is alive.
const RENEWAL: Duration = Duration::from_secs(10);
/// More than the longest report a page can make.
const REPORT: usize = 512 * 1024;
/// Tells the guest that its report has arrived.
const ARRIVED: [u8; 1] = [4];

/// How far the key agreement of a session is. Pictures and sound need `Done`.
enum Agreement {
    Waiting,
    Answered(Box<Exchange>),
    Done(Box<Lanes>),
}

/// The four encrypted streams of a session.
struct Lanes {
    audio_out: Sealer,
    video_out: Sealer,
    audio_in: Opener,
    video_in: Opener,
    report_in: Opener,
}

impl Lanes {
    fn new(keys: &Keys) -> Self {
        Lanes {
            audio_out: Sealer::new(&keys.host_audio, sframe::HOST_AUDIO),
            video_out: Sealer::new(&keys.host_video, sframe::HOST_VIDEO),
            audio_in: Opener::new(&keys.guest_audio, sframe::GUEST_AUDIO),
            video_in: Opener::new(&keys.guest_video, sframe::GUEST_VIDEO),
            report_in: Opener::new(&keys.guest_report, sframe::GUEST_REPORT),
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
        let part = self.lanes()?.report_in.part(sealed).ok()?;
        let (kind, text) = part.split_first()?;
        if *kind == 2 {
            return Some(Told::Renewal);
        }
        if self.report.len() + text.len() > REPORT {
            self.report.clear();
            return None;
        }
        self.report.extend(text);
        (*kind == 0).then(|| Told::Report(std::mem::take(&mut self.report)))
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

pub struct Host {
    sockets: Vec<(UdpSocket, SocketAddr)>,
    /// The addresses the link names.
    addresses: Vec<IpAddr>,
    invite: Invite,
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
}

impl Host {
    /// Opens the port and prepares one call. An empty `addresses` means the own ones, and
    /// port 0 a free one.
    pub fn new(addresses: &[IpAddr], port: u16) -> Result<Host> {
        let addresses = if addresses.is_empty() { own_addresses() } else { addresses.to_vec() };
        let sockets = bind(&addresses, port)?;
        let provider = Arc::new(dtls::provider());
        let certificate = provider.dtls_provider.generate_certificate().context("certificate")?;
        let hash = digest::digest(&digest::SHA256, &certificate.certificate);
        let invite = Invite::new(hash.as_ref().try_into().context("SHA-256")?)?;
        Ok(Host {
            sockets,
            addresses,
            invite,
            fingerprint: hash.as_ref().into(),
            agreements: 0,
            code: String::new(),
            name: String::new(),
            reached: false,
            renewal: None,
            provider,
            certificate,
            session: None,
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
            valid: VALID,
            expired: false,
            limiter: Limiter::default(),
        })
    }

    /// Whether the link is too old to admit a guest.
    fn outdated(&self) -> bool {
        since_boot().saturating_sub(self.opened) >= self.valid
    }

    /// The part of the link after `#`.
    pub fn fragment(&self) -> String {
        self.invite.fragment(self.sockets[0].1.port(), &self.addresses)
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

    fn session(&self, guest: &Guest, source: SocketAddr, now: Instant) -> Result<Session> {
        let (audio, video) = mids();
        let mut rtc = config(guest, &self.provider, &self.certificate)
            .set_local_ice_credentials(IceCreds {
                ufrag: guest.local_ufrag.clone(),
                pass: self.invite.password().into(),
            })
            .build(now);
        for (_, address) in &self.sockets {
            rtc.add_local_candidate(Candidate::host(*address, "udp")?);
        }
        let mut api = rtc.direct_api();
        api.set_ice_controlling(false);
        api.set_remote_ice_credentials(IceCreds { ufrag: guest.ufrag.clone(), pass: guest.password.clone() });
        api.set_remote_fingerprint(Fingerprint {
            hash_func: "sha-256".into(),
            bytes: guest.fingerprint.clone(),
        });
        api.declare_media(audio, MediaKind::Audio);
        api.declare_media(video, MediaKind::Video);
        api.expect_stream_rx(guest.audio_ssrc.into(), None, audio, None).suppress_nack(true);
        api.expect_stream_rx(guest.video_ssrc.into(), guest.rtx_ssrc.map(Into::into), video, None);
        api.declare_stream_tx(AUDIO.into(), None, audio, None);
        api.declare_stream_tx(VIDEO.into(), guest.rtx.map(|_| RTX.into()), video, None);
        api.enable_twcc_feedback();
        api.start_dtls(false)?;
        api.start_sctp(false);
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
            fingerprint: guest.fingerprint.clone(),
            channel,
            keys: Agreement::Waiting,
            report: Vec::new(),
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
        let mut api = session.rtc.direct_api();
        let queued = api.stream_tx(&VIDEO.into()).and_then(|s| s.queue_info()?.first_unsent());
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
        if self.drain(&mut out).is_err() {
            self.damaged(&mut out);
        }
        let mut failure = None;
        let mut buf = [0u8; 2000];
        for i in 0..self.sockets.len() {
            // A flood must not keep the loop from its other work.
            for _ in 0..256 {
                match self.sockets[i].0.recv_from(&mut buf) {
                    Ok((n, source)) => {
                        self.reached = true;
                        self.packet(&buf[..n], source, self.sockets[i].1, &mut out)?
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
        }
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
            out.push(Happening::Expired);
        }
        Ok(out)
    }

    fn packet(
        &mut self,
        data: &[u8],
        source: SocketAddr,
        destination: SocketAddr,
        out: &mut Vec<Happening>,
    ) -> Result<()> {
        let Ok(contents) = data.try_into() else { return Ok(()) };
        let now = Instant::now();
        let input = Input::Receive(now, Receive { proto: Protocol::Udp, source, destination, contents });
        if self.session.as_ref().is_some_and(|s| s.rtc.accepts(&input) || s.begins(data, source)) {
            if self.session.as_ref().is_some_and(Session::secure) {
                self.heard(now);
            }
            return self.feed(input, out);
        }
        let waiting = self.session.is_none() && self.call.is_none();
        if (waiting && self.outdated()) || !self.limiter.allow(source.ip(), now) {
            return Ok(());
        }
        let guest = match self.invite.check(data) {
            Ok(guest) => guest,
            Err(Refusal::WrongSecret) => {
                self.refuse(Reason::WrongSecret, source, out);
                return Ok(());
            }
            Err(Refusal::Noise) => return Ok(()),
        };
        if !waiting {
            let known =
                self.call.as_ref().map(|c| &c.fingerprint).or(self.session.as_ref().map(|s| &s.fingerprint));
            if known != Some(&guest.fingerprint) {
                self.refuse(Reason::Busy, source, out);
                return Ok(());
            }
            // The guest itself: a new connection replaces one which has gone quiet or was given up.
            let renewed = self.renewal.is_some_and(|at| now < at + RENEWAL);
            let quiet =
                self.call.as_ref().is_some_and(|c| !c.closed && (renewed || now >= c.heard + self.quiet));
            if !quiet || self.used.contains(&guest.local_ufrag) || self.used.len() >= RECONNECTS {
                return Ok(());
            }
            self.carried = self.traffic();
            self.traffic = (0, 0);
        }
        // Numbers str0m cannot work with end this attempt, not the program.
        let Ok(session) = self.session(&guest, source, now) else { return Ok(()) };
        self.used.insert(guest.local_ufrag);
        self.renewal = None;
        self.session = Some(session);
        self.feed(input, out)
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
                    if let Some((socket, _)) = socket {
                        let _ = socket.send_to(&t.contents, t.destination);
                    }
                }
                Output::Event(event) => match event {
                    Event::ChannelData(message) if message.id == s.channel && s.secure() => {
                        match s.told(&message.data) {
                            Some(Told::Report(text)) => out.push(Happening::Report(text)),
                            Some(Told::Renewal) => self.renewal = Some(Instant::now()),
                            None => {}
                        }
                    }
                    Event::ChannelData(message) if message.id == s.channel => {
                        if self.agree(&message.data, out).is_err() {
                            // Only somebody with the secret gets here, and with the wrong keys.
                            self.session = None;
                            if self.refused.len() < REMEMBER {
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
                        let Ok(data) = opened else {
                            self.quality.refused += 1;
                            if video {
                                out.push(Happening::Damaged);
                            }
                            continue;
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
                            let own = self.addresses.clone();
                            quality.path = Some(path_to(pair.remote.addr.ip(), &own));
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
        match std::mem::replace(&mut s.keys, Agreement::Waiting) {
            Agreement::Waiting => {
                self.agreements += 1;
                ensure!(self.agreements <= AGREEMENTS, "too many attempts");
                let prints = [&self.fingerprint[..], &s.fingerprint];
                let (exchange, answer) = Exchange::answer(self.invite.psk(), prints, message)?;
                let mut channel = s.rtc.channel(s.channel).context("channel")?;
                ensure!(channel.write(true, &answer)?, "channel");
                s.keys = Agreement::Answered(Box::new(exchange));
            }
            Agreement::Answered(exchange) => {
                let keys = exchange.confirm(message)?;
                s.keys = Agreement::Done(Box::new(Lanes::new(&keys)));
                (self.code, self.name) = (keys.code, keys.name);
                let (heard, fingerprint) = (Instant::now(), s.fingerprint.clone());
                match &mut self.call {
                    Some(call) => call.heard = heard,
                    None => {
                        self.call = Some(Call { fingerprint, heard, interrupted: false, closed: false });
                    }
                }
                out.push(Happening::Connected);
            }
            // Nothing more is agreed on.
            done => s.keys = done,
        }
        Ok(())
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
        let sleep = self.next.saturating_duration_since(Instant::now()).min(limit);
        let timeout = Timespec { tv_sec: sleep.as_secs() as _, tv_nsec: sleep.subsec_nanos() as _ };
        let mut fds = vec![PollFd::from_borrowed_fd(inbox.fd.as_fd(), PollFlags::IN)];
        fds.extend(self.sockets.iter().map(|(socket, _)| PollFd::new(socket, PollFlags::IN)));
        match poll(&mut fds, Some(&timeout)) {
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e).context("poll"),
        }
        if fds[0].revents().contains(PollFlags::IN) {
            let _ = rustix::io::read(&*inbox.fd, &mut [0u8; 8]);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::guest::{Hello, finish, hello};
    use crate::link::request;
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
            Self::with(certificate, ip, host, ufrag, named, DtlsVersion::Auto)
        }

        /// The same page with a new connection, as after a network change.
        fn again(&self, host: &Host, ufrag: &str) -> Self {
            Self::with(self.certificate.clone(), LOCAL, host, ufrag, None, DtlsVersion::Auto)
        }

        /// A browser which begins the handshake in its own way.
        fn speaking(version: DtlsVersion, host: &Host) -> Self {
            let certificate = host.provider.dtls_provider.generate_certificate().unwrap();
            Self::with(certificate, LOCAL, host, "abcd", None, version)
        }

        fn with(
            certificate: DtlsCert,
            ip: &str,
            host: &Host,
            ufrag: &str,
            named: Option<[u8; 32]>,
            version: DtlsVersion,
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
            rtc.add_remote_candidate(Candidate::host(host.sockets[0].1, "udp").unwrap());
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
                hello: hello(),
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
                        self.lanes = Some(Lanes {
                            audio_out: Sealer::new(&keys.guest_audio, sframe::GUEST_AUDIO),
                            video_out: Sealer::new(&keys.guest_video, sframe::GUEST_VIDEO),
                            audio_in: Opener::new(&keys.host_audio, sframe::HOST_AUDIO),
                            video_in: Opener::new(&keys.host_video, sframe::HOST_VIDEO),
                            // Nobody sends a report to a guest.
                            report_in: Opener::new(&keys.guest_report, sframe::GUEST_REPORT),
                        });
                        self.report_out = Some(Sealer::new(&keys.guest_report, sframe::GUEST_REPORT));
                        self.code = keys.code;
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
                .filter_map(|h| if let Happening::Report(r) = h { Some(r.len()) } else { None })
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
        let name = format!("amsel3{}:abcd", "A".repeat(104));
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
        request(&format!("amsel3{}:abcd", "A".repeat(104)), other.password())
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

    #[test]
    fn only_stable_global_ipv6_addresses_are_offered() {
        let lines = "\
            00000000000000000000000000000001 01 80 10 80       lo\n\
            fd000000000000000000000000000001 02 40 00 80     eth0\n\
            20010db8000000000000000000000002 02 40 00 01     eth0\n\
            20010db8000000000000000000000003 02 40 00 20     eth0\n\
            20010db8000000000000000000000001 02 40 00 00     eth0\n";
        assert_eq!(stable_ipv6(lines), Some("2001:db8::1".parse().unwrap()));
        let temporary = "20010db8000000000000000000000002 02 40 00 01 eth0\n";
        assert_eq!(stable_ipv6(temporary), Some("2001:db8::2".parse().unwrap()));
        assert_eq!(stable_ipv6(""), None);
    }
}
