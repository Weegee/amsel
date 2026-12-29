// SPDX-License-Identifier: GPL-3.0-or-later
//! Sends the notification of a call (`amsel_core::push::Request`) to its push service. The program
//! forbids itself TCP, so a process of its own does it: started before that, locked down to HTTPS
//! and asked over its pipes. It does not believe the program either, which reads what strangers
//! send: it only takes what `push.rs` would build, for the services listed here.
//!
//! Over the pipes goes one line of JSON for each request and one word back, after `ready`.

#![cfg_attr(
    not(test),
    expect(dead_code, reason = "nothing in the program calls anybody yet, see docs/development/planned.md")
)]

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitCode, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use amsel_core::push::Request;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::{Value, json};

use crate::sandbox;

/// The first argument with which the program starts this process of itself.
pub const COMMAND: &str = "post";

/// The same as in `amsel_core::push`; a test keeps them together.
const SERVICES: [&str; 3] = ["web.push.apple.com", "fcm.googleapis.com", "updates.push.services.mozilla.com"];
const HEADERS: [&str; 5] = ["Authorization", "Content-Encoding", "Content-Type", "TTL", "Urgency"];
const BODY_MAX: usize = 4096;
/// A request with the longest body written as numbers, the longest path and the signature.
const LINE_MAX: u64 = 32 * 1024;
/// From the first try to connect to the answer of the service.
const PATIENCE: Duration = Duration::from_secs(10);
const READY: &str = "ready";

/// What became of a notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    /// The service took it; whether it arrives, nobody says.
    Taken,
    /// The address is no longer valid: this contact has to be paired again.
    Gone,
    /// The service does not want this request.
    Refused,
    /// No answer, or one which asks to try again.
    Silent,
}

impl Sent {
    const ALL: [(Sent, &str); 4] =
        [(Sent::Taken, "taken"), (Sent::Gone, "gone"), (Sent::Refused, "refused"), (Sent::Silent, "silent")];

    fn word(self) -> &'static str {
        Sent::ALL.iter().find(|(sent, _)| *sent == self).map_or("silent", |(_, word)| word)
    }

    /// RFC 8030: 201 is the answer for a message taken, 404 and 410 for a subscription which ended.
    fn from_status(status: u16) -> Sent {
        match status {
            200..=202 => Sent::Taken,
            404 | 410 => Sent::Gone,
            429 => Sent::Silent,
            400..=499 => Sent::Refused,
            _ => Sent::Silent,
        }
    }
}

/// The program's end of the process.
pub struct Post {
    process: Child,
    orders: Option<ChildStdin>,
    answers: BufReader<ChildStdout>,
    ready: bool,
}

impl Post {
    /// Only before `sandbox::calls`, which forbids to start anything.
    // The tests start themselves instead; tests/post.rs starts the program.
    #[cfg_attr(test, allow(dead_code))]
    pub fn start() -> io::Result<Post> {
        // The very same program, even if an update has replaced its file since.
        let mut command = Command::new("/proc/self/exe");
        command.arg(COMMAND);
        Post::launch(command)
    }

    fn launch(mut command: Command) -> io::Result<Post> {
        let mut process =
            command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let orders = process.stdin.take();
        let answers = BufReader::new(process.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?);
        Ok(Post { process, orders, answers, ready: false })
    }

    /// Waits for the answer of the service, so not on the thread of a window.
    pub fn send(&mut self, request: &Request) -> Sent {
        let order = json!({
            "host": request.host,
            "path": request.path,
            "headers": request.headers,
            "body": request.body,
        });
        self.ask(&order).unwrap_or(Sent::Silent)
    }

    fn ask(&mut self, order: &Value) -> io::Result<Sent> {
        while !self.ready {
            // The test runner writes in front of it.
            self.ready = self.line()?.ends_with(READY);
        }
        let orders = self.orders.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
        writeln!(orders, "{order}")?;
        orders.flush()?;
        let said = self.line()?;
        Ok(Sent::ALL.iter().find(|(_, word)| *word == said).map_or(Sent::Silent, |(sent, _)| *sent))
    }

    fn line(&mut self) -> io::Result<String> {
        let mut line = String::new();
        if self.answers.read_line(&mut line)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        line.truncate(line.trim_end().len());
        Ok(line)
    }
}

impl Drop for Post {
    fn drop(&mut self) {
        // The process ends when nobody can ask it any more.
        self.orders = None;
        let _ = self.process.wait();
    }
}

/// Where the process connects to and whom it believes. Tests put their own service here.
struct Way {
    port: u16,
    roots: RootCertStore,
    /// Instead of what the name of the service resolves to.
    instead: Option<SocketAddr>,
}

/// The process itself.
pub fn run() -> ExitCode {
    // Read before the files are locked away.
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    work(Way { port: 443, roots, instead: None })
}

fn work(way: Way) -> ExitCode {
    let Ok(config) = config(way.roots.clone()) else { return ExitCode::FAILURE };
    // As for a call, a kernel without Landlock protects less; the program tells the user.
    sandbox::sender(way.port);
    if sandbox::calls().is_err() {
        return ExitCode::FAILURE;
    }
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    if writeln!(output, "{READY}").and_then(|()| output.flush()).is_err() {
        return ExitCode::FAILURE;
    }
    loop {
        let mut line = Vec::new();
        match (&mut input).take(LINE_MAX).read_until(b'\n', &mut line) {
            Ok(0) => return ExitCode::SUCCESS,
            Ok(_) if line.ends_with(b"\n") => {}
            // Cut off in the middle: what follows cannot be told apart from a request.
            _ => return ExitCode::FAILURE,
        }
        let sent = match order(&line) {
            Some(request) => deliver(&config, &way, &request).unwrap_or(Sent::Silent),
            None => Sent::Refused,
        };
        if writeln!(output, "{}", sent.word()).and_then(|()| output.flush()).is_err() {
            return ExitCode::FAILURE;
        }
    }
}

/// The request on one line, if it is one which `push.rs` could have built.
fn order(line: &[u8]) -> Option<Request> {
    let told: Value = serde_json::from_slice(line).ok()?;
    let name = told["host"].as_str()?;
    let host = SERVICES.into_iter().find(|service| *service == name)?;
    let path = told["path"].as_str()?;
    // Nothing may end the first line of the request or a header early.
    let plain = path.starts_with('/') && path.len() <= 1025 && path.bytes().all(|b| b.is_ascii_graphic());
    if !plain {
        return None;
    }
    let headers = told["headers"].as_array()?.iter().map(|header| {
        let (name, value) = (header.get(0)?.as_str()?, header.get(1)?.as_str()?);
        let name = HEADERS.into_iter().find(|known| *known == name)?;
        value.bytes().all(|b| b == b' ' || b.is_ascii_graphic()).then(|| (name, value.to_string()))
    });
    let headers = headers.collect::<Option<Vec<_>>>()?;
    let body = told["body"].as_array()?;
    if body.len() > BODY_MAX {
        return None;
    }
    let body = body.iter().map(|byte| u8::try_from(byte.as_u64()?).ok()).collect::<Option<Vec<_>>>()?;
    Some(Request { host, path: path.to_string(), headers, body })
}

fn config(roots: RootCertStore) -> Result<Arc<ClientConfig>, rustls::Error> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

/// A connection which gives up at one moment, however slowly the other side trickles.
struct Until(TcpStream, Instant);

fn left(end: Instant) -> io::Result<Duration> {
    let left = end.saturating_duration_since(Instant::now());
    if left.is_zero() { Err(io::ErrorKind::TimedOut.into()) } else { Ok(left) }
}

impl Read for Until {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.set_read_timeout(Some(left(self.1)?))?;
        self.0.read(buffer)
    }
}

impl Write for Until {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.0.set_write_timeout(Some(left(self.1)?))?;
        self.0.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// One POST over HTTP/1.1, of whose answer only the status counts.
fn deliver(config: &Arc<ClientConfig>, way: &Way, request: &Request) -> io::Result<Sent> {
    let addresses = match way.instead {
        Some(address) => vec![address],
        // glibc sorts what it finds by a UDP connect to each address, which the lock allows on
        // port 53 alone.
        None => {
            let found = (request.host, 53).to_socket_addrs()?;
            found.map(|address| SocketAddr::new(address.ip(), way.port)).collect()
        }
    };
    let end = Instant::now() + PATIENCE;
    let mut connected = Err(io::Error::from(io::ErrorKind::AddrNotAvailable));
    for (tried, address) in addresses.iter().enumerate() {
        // Each address gets its share, so that a dead one does not use up the time of the next.
        let share = left(end)? / (addresses.len() - tried) as u32;
        connected = TcpStream::connect_timeout(address, share);
        if connected.is_ok() {
            break;
        }
    }
    let name = ServerName::try_from(request.host).map_err(io::Error::other)?;
    let tls = ClientConnection::new(config.clone(), name).map_err(io::Error::other)?;
    let mut stream = StreamOwned::new(tls, Until(connected?, end));

    let mut head = format!("POST {} HTTP/1.1\r\nHost: {}\r\n", request.path, request.host);
    for (name, value) in &request.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!("Content-Length: {}\r\nConnection: close\r\n\r\n", request.body.len()));
    stream.write_all(&[head.as_bytes(), &request.body].concat())?;
    stream.flush()?;

    let mut line = Vec::new();
    BufReader::new(stream).take(256).read_until(b'\n', &mut line)?;
    let line = String::from_utf8_lossy(&line);
    let mut words = line.split_ascii_whitespace();
    let status = words.next().filter(|version| version.starts_with("HTTP/1.")).and(words.next());
    Ok(status.and_then(|s| s.parse().ok()).map_or(Sent::Silent, Sent::from_status))
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;
    use std::net::{TcpListener, UdpSocket};
    use std::sync::mpsc;

    use aws_lc_rs::agreement::{ECDH_P256, PrivateKey};
    use aws_lc_rs::encoding::{AsBigEndian, EcPrivateKeyBin};
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    use rustls::{ServerConfig, ServerConnection};

    use super::*;

    const INSIDE: &str = "AMSEL_POST_TEST";

    /// This test binary, running only the named test, with `INSIDE` set.
    fn again(name: &str, inside: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", &format!("post::tests::{name}"), "--nocapture"]).env(INSIDE, inside);
        command
    }

    fn passes(mut command: Command) {
        let run = command.output().unwrap();
        print!("{}", String::from_utf8_lossy(&run.stdout));
        eprint!("{}", String::from_utf8_lossy(&run.stderr));
        assert!(run.status.success() && String::from_utf8_lossy(&run.stdout).contains("1 passed"));
    }

    /// The address of a subscription as a phone would give it, with keys made now.
    fn address(host: &str) -> anyhow::Result<amsel_core::push::Address> {
        let pair = || {
            let private = PrivateKey::generate(&ECDH_P256).unwrap();
            let public = private.compute_public_key().unwrap();
            let public: [u8; 65] = public.as_ref().try_into().unwrap();
            let bytes: EcPrivateKeyBin = private.as_be_bytes().unwrap();
            let bytes: [u8; 32] = bytes.as_ref().try_into().unwrap();
            (bytes, public)
        };
        let (_, subscription) = pair();
        let (private, public) = pair();
        let endpoint = format!("https://{host}/a/b");
        amsel_core::push::Address::new(&endpoint, subscription, [1; 16], (&private, public))
    }

    #[test]
    fn the_services_are_those_of_the_core() {
        for host in SERVICES {
            assert!(address(host).is_ok(), "{host}");
        }
        assert!(address("push.example.org").is_err());
    }

    fn line(host: &str, path: &str, header: (&str, &str), body: usize) -> Vec<u8> {
        json!({ "host": host, "path": path, "headers": [header], "body": vec![255; body] })
            .to_string()
            .into_bytes()
    }

    #[test]
    fn only_requests_for_push_services_are_taken() {
        let host = "fcm.googleapis.com";
        let ttl = ("TTL", "60");
        let request = order(&line(host, "/a?b=c", ttl, BODY_MAX)).unwrap();
        assert_eq!((request.host, &request.path[..], request.body.len()), (host, "/a?b=c", BODY_MAX));
        for wrong in [
            line("push.example.org", "/a", ttl, 1),
            line("192.0.2.1", "/a", ttl, 1),
            line(host, "a", ttl, 1),
            line(host, "/a HTTP/1.1\r\nHost: example.org", ttl, 1),
            line(host, "/a", ("Host", "example.org"), 1),
            line(host, "/a", ("TTL", "60\r\nX: y"), 1),
            line(host, "/a", ttl, BODY_MAX + 1),
            b"{}".to_vec(),
            b"GET /".to_vec(),
        ] {
            assert!(order(&wrong).is_none(), "{}", String::from_utf8_lossy(&wrong));
        }
    }

    #[test]
    fn the_status_says_what_became_of_it() {
        for (status, sent) in [
            (201, Sent::Taken),
            (404, Sent::Gone),
            (410, Sent::Gone),
            (400, Sent::Refused),
            (403, Sent::Refused),
            (413, Sent::Refused),
            (429, Sent::Silent),
            (500, Sent::Silent),
            (301, Sent::Silent),
        ] {
            assert_eq!(Sent::from_status(status), sent, "{status}");
            assert_eq!(Sent::ALL.iter().find(|(_, word)| *word == sent.word()).unwrap().0, sent);
        }
    }

    /// A push service on this computer with a certificate of its own for `host`. It answers one
    /// connection after the other with these statuses and hands over what it was sent.
    fn service(
        host: &str,
        statuses: Vec<u16>,
    ) -> (SocketAddr, CertificateDer<'static>, mpsc::Receiver<Vec<u8>>) {
        let made = rcgen::generate_simple_self_signed(vec![host.to_string()]).unwrap();
        let certificate = made.cert.der().clone();
        let key = PrivateKeyDer::Pkcs8(made.signing_key.serialize_der().into());
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![certificate.clone()], key)
            .unwrap();
        let config = Arc::new(config);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let (hand, got) = mpsc::channel();
        std::thread::spawn(move || {
            for status in statuses {
                let (socket, _) = listener.accept().unwrap();
                let mut stream = StreamOwned::new(ServerConnection::new(config.clone()).unwrap(), socket);
                let (mut request, mut piece) = (Vec::new(), [0; 1024]);
                while !complete(&request) {
                    match stream.read(&mut piece) {
                        Ok(read) if read > 0 => request.extend_from_slice(&piece[..read]),
                        _ => break,
                    }
                }
                hand.send(request).unwrap();
                let _ = write!(stream, "HTTP/1.1 {status} x\r\nContent-Length: 0\r\n\r\n");
                let _ = stream.flush();
            }
        });
        (at, certificate, got)
    }

    fn complete(request: &[u8]) -> bool {
        let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") else { return false };
        let head = String::from_utf8_lossy(&request[..end]);
        let length = head.lines().find_map(|line| line.strip_prefix("Content-Length: ")?.parse().ok());
        length.is_some_and(|length: usize| request.len() >= end + 4 + length)
    }

    /// Three processes: this one plays the push services, a second one is the program, which may
    /// no longer use TCP, and the third one sends.
    #[test]
    fn a_notification_reaches_a_push_service_while_the_program_keeps_no_tcp() {
        const NAME: &str = "a_notification_reaches_a_push_service_while_the_program_keeps_no_tcp";
        let inside = std::env::var(INSIDE).unwrap_or_default();
        let mut words = inside.split(' ');
        match (words.next(), words.next(), words.next()) {
            (Some("program"), Some(port), Some(certificate)) => {
                let at: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
                let mut post = Post::launch(again(NAME, &format!("sender {port} {certificate}"))).unwrap();
                // As in a call: the process is started first, then the program locks itself.
                let level = sandbox::files(&sandbox::Needs::default());
                sandbox::calls().unwrap();
                if level == "full" {
                    let refused = TcpStream::connect(at).unwrap_err();
                    assert_eq!(refused.kind(), ErrorKind::PermissionDenied, "{refused}");
                } else {
                    eprintln!("BLOCKED: this kernel cannot forbid TCP ({level})");
                }
                let message = amsel_core::push::call("https://example.org/", "ring", "Amsel", "Call");
                let address = address("web.push.apple.com").unwrap();
                let mut request = address.request(&message, "https://example.org", 1, 60).unwrap();
                assert_eq!(post.send(&request), Sent::Taken);
                assert_eq!(post.send(&request), Sent::Gone);
                // The certificate is for another name.
                request.host = "fcm.googleapis.com";
                assert_eq!(post.send(&request), Sent::Silent);
                request.host = "push.example.org";
                assert_eq!(post.send(&request), Sent::Refused);
            }
            (Some("sender"), Some(port), Some(certificate)) => {
                let port: u16 = port.parse().unwrap();
                let mut roots = RootCertStore::empty();
                roots.add(CertificateDer::from(std::fs::read(certificate).unwrap())).unwrap();
                let instead = Some(format!("127.0.0.1:{port}").parse().unwrap());
                assert_eq!(work(Way { port, roots, instead }), ExitCode::SUCCESS);
            }
            _ => {
                let (at, certificate, got) = service("web.push.apple.com", vec![201, 410, 201]);
                let file = std::env::temp_dir().join(format!("amsel-test-cert-{}", std::process::id()));
                std::fs::write(&file, &certificate).unwrap();
                passes(again(NAME, &format!("program {} {}", at.port(), file.display())));
                std::fs::remove_file(&file).unwrap();
                let first = got.recv_timeout(Duration::from_secs(5)).unwrap();
                let end = first.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
                let head = String::from_utf8_lossy(&first[..end]);
                assert!(head.starts_with("POST /a/b HTTP/1.1\r\nHost: web.push.apple.com\r\n"), "{head}");
                for header in ["Authorization: vapid t=", "Content-Encoding: aes128gcm", "TTL: 60"] {
                    assert!(head.contains(header), "{head}");
                }
                assert!(complete(&first));
            }
        }
    }

    #[test]
    fn the_sender_keeps_only_https() {
        const NAME: &str = "the_sender_keeps_only_https";
        if std::env::var_os(INSIDE).is_none() {
            passes(again(NAME, "1"));
            return;
        }
        let own = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let allowed = TcpListener::bind("127.0.0.1:0").unwrap();
        let other = TcpListener::bind("127.0.0.1:0").unwrap();
        let datagrams = UdpSocket::bind("127.0.0.1:0").unwrap();
        // SAFETY: asks for the version of Landlock and changes nothing.
        let abi = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, 0, 0, 1) };
        let written = std::env::temp_dir().join(format!("amsel-test-post-{}", std::process::id()));
        let level = sandbox::sender(allowed.local_addr().unwrap().port());
        if level == "none" {
            eprintln!("BLOCKED: this kernel has no Landlock");
            return;
        }
        sandbox::calls().unwrap();
        let denied = |e: io::Error| assert_eq!(e.kind(), ErrorKind::PermissionDenied, "{e}");
        denied(std::fs::read(own).unwrap_err());
        denied(std::fs::write(&written, b"x").unwrap_err());
        denied(Command::new("/usr/bin/true").status().unwrap_err());
        std::fs::read("/etc/hosts").unwrap();
        if abi >= 4 {
            TcpStream::connect(allowed.local_addr().unwrap()).unwrap();
            denied(TcpStream::connect(other.local_addr().unwrap()).unwrap_err());
            denied(TcpListener::bind("127.0.0.1:0").unwrap_err());
        } else {
            eprintln!("BLOCKED: this kernel cannot limit TCP");
        }
        if abi >= 10 {
            // As a lookup does: any port of its own, and only port 53 to talk to.
            let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
            socket.connect("127.0.0.1:53").unwrap();
            let to = datagrams.local_addr().unwrap();
            denied(socket.send_to(b"x", to).unwrap_err());
            denied(socket.connect(to).unwrap_err());
            denied(UdpSocket::bind("127.0.0.1:45678").unwrap_err());
        } else {
            eprintln!("BLOCKED: this kernel cannot limit UDP");
        }
    }
}
