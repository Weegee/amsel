// SPDX-License-Identifier: GPL-3.0-or-later
//! Asks the router over UPnP to pass one UDP port on, for routers which do not know PCP.
//!
//! Only the router itself is believed: what does not come from the address of the default route is
//! ignored. Nothing here reads more than a limited answer or waits longer than its deadline.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

/// How long the router keeps the port open. The call cannot ask again, since it gives up TCP
/// before it reads anything from a guest; so this has to be enough for the link and a long call.
const LEASE: u32 = 4 * 3600;
const LONGEST: u64 = 256 * 1024;
const SEARCH: &str = "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\n\
    ST: urn:schemas-upnp-org:device:InternetGatewayDevice:1\r\n\r\n";

/// Where the router takes requests for its internet connection.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    address: SocketAddrV4,
    path: String,
    service: String,
}

/// Looks for the router, whose address is known already.
pub fn find(router: Ipv4Addr, end: Instant) -> Option<Control> {
    find_by(router, SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900), end)
}

fn find_by(router: Ipv4Addr, group: SocketAddrV4, end: Instant) -> Option<Control> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    let mut buf = [0; 2000];
    let mut asked = None;
    while Instant::now() < end {
        // UDP may lose the question.
        if asked.is_none_or(|t: Instant| t.elapsed() >= Duration::from_millis(400)) {
            socket.send_to(SEARCH.as_bytes(), group).ok()?;
            // Also to the router alone, as UPnP 1.1 allows: a firewall on this computer lets an
            // answer in only from where a question went to.
            let _ = socket.send_to(SEARCH.as_bytes(), (router, group.port()));
            asked = Some(Instant::now());
        }
        socket.set_read_timeout(Some(Duration::from_millis(100))).ok()?;
        let Ok((n, source)) = socket.recv_from(&mut buf) else { continue };
        if source.ip() != IpAddr::V4(router) {
            continue;
        }
        let answer = String::from_utf8_lossy(&buf[..n]).into_owned();
        let Some((address, path)) = header(&answer, "location").and_then(|l| url(l, router)) else {
            continue;
        };
        let description = http(address, &format!("GET {path} HTTP/1.1\r\n"), "", end)?;
        return control(&description, address);
    }
    None
}

fn header<'a>(message: &'a str, name: &str) -> Option<&'a str> {
    let line = message.lines().skip(1).take_while(|l| !l.is_empty()).filter_map(|l| l.split_once(':'));
    line.map(|(n, v)| (n.trim(), v.trim())).find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v)
}

/// Splits an address of the router; one of any other computer is refused.
fn url(text: &str, router: Ipv4Addr) -> Option<(SocketAddrV4, String)> {
    let rest = text.strip_prefix("http://")?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let address = host.parse().or_else(|_| host.parse().map(|ip| SocketAddrV4::new(ip, 80))).ok()?;
    (*address.ip() == router).then(|| (address, format!("/{path}")))
}

/// The text of the first element with this name.
fn element<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = xml.split_once(&format!("<{name}>"))?;
    Some(rest.split_once(&format!("</{name}>"))?.0.trim())
}

fn control(description: &str, address: SocketAddrV4) -> Option<Control> {
    description.split("<service>").skip(1).find_map(|part| {
        let service = element(part, "serviceType")?;
        let kind = service.strip_prefix("urn:schemas-upnp-org:service:")?;
        if !kind.starts_with("WANIPConnection:") && !kind.starts_with("WANPPPConnection:") {
            return None;
        }
        let place = element(part, "controlURL")?;
        let (address, path) = if place.starts_with("http:") {
            url(place, *address.ip())?
        } else {
            (address, format!("/{}", place.trim_start_matches('/')))
        };
        // Both go into the head of a request.
        let clean = |s: &str| s.bytes().all(|b| b.is_ascii_graphic() && b != b'"');
        (clean(&path) && clean(service)).then(|| Control { address, path, service: service.into() })
    })
}

/// One request, and the body of a good answer.
fn http(address: SocketAddrV4, head: &str, body: &str, end: Instant) -> Option<String> {
    let left = || end.checked_duration_since(Instant::now()).filter(|d| !d.is_zero());
    let mut stream = TcpStream::connect_timeout(&SocketAddr::V4(address), left()?).ok()?;
    let length = body.len();
    let request =
        format!("{head}HOST: {address}\r\nCONNECTION: close\r\nCONTENT-LENGTH: {length}\r\n\r\n{body}");
    stream.set_write_timeout(left()).ok()?;
    stream.write_all(request.as_bytes()).ok()?;
    let mut answer = Vec::new();
    let mut buf = [0; 4096];
    loop {
        stream.set_read_timeout(Some(left()?)).ok()?;
        match stream.read(&mut buf).ok()? {
            0 => break,
            n => answer.extend(&buf[..n]),
        }
        let text = String::from_utf8_lossy(&answer);
        let whole = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
            header(head, "content-length")
                .and_then(|n| n.parse().ok())
                .is_some_and(|n: usize| body.len() >= n)
        });
        if whole {
            break;
        }
        if answer.len() as u64 > LONGEST {
            return None;
        }
    }
    let answer = String::from_utf8_lossy(&answer);
    let (head, body) = answer.split_once("\r\n\r\n")?;
    (head.split(' ').nth(1) == Some("200")).then(|| body.to_string())
}

impl Control {
    fn call(&self, action: &str, arguments: &str, end: Instant) -> Option<String> {
        let service = &self.service;
        let body = format!(
            "<?xml version=\"1.0\"?>\r\n<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
             s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body>\
             <u:{action} xmlns:u=\"{service}\">{arguments}</u:{action}></s:Body></s:Envelope>\r\n"
        );
        let head = format!(
            "POST {} HTTP/1.1\r\nCONTENT-TYPE: text/xml; charset=\"utf-8\"\r\nSOAPACTION: \"{service}#{action}\"\r\n",
            self.path
        );
        http(self.address, &head, &body, end)
    }

    /// Has the router pass a port on to `inside`, if possible the one with the same number. Returns
    /// its address on the internet. A router which only opens ports for ever refuses this, and that
    /// is wanted.
    pub fn open(&self, inside: SocketAddrV4, end: Instant) -> Option<SocketAddrV4> {
        let outside: Ipv4Addr =
            element(&self.call("GetExternalIPAddress", "", end)?, "NewExternalIPAddress")?.parse().ok()?;
        let (ip, own) = (inside.ip(), inside.port());
        // Every Amsel listens on the same port. Where another device at home has it at the router
        // already, one follows which only this device takes.
        let other = 40000 + (u32::from(*ip) % 20000) as u16;
        let port = [own, other].into_iter().find(|port| {
            let arguments = format!(
                "<NewRemoteHost></NewRemoteHost><NewExternalPort>{port}</NewExternalPort>\
                 <NewProtocol>UDP</NewProtocol><NewInternalPort>{own}</NewInternalPort>\
                 <NewInternalClient>{ip}</NewInternalClient><NewEnabled>1</NewEnabled>\
                 <NewPortMappingDescription>Amsel</NewPortMappingDescription>\
                 <NewLeaseDuration>{LEASE}</NewLeaseDuration>"
            );
            self.call("AddPortMapping", &arguments, end).is_some()
        })?;
        Some(SocketAddrV4::new(outside, port))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    const DESCRIPTION: &str = "<?xml version=\"1.0\"?><root><device><serviceList>\
        <service><serviceType>urn:schemas-upnp-org:service:Layer3Forwarding:1</serviceType>\
        <controlURL>/other</controlURL></service></serviceList><deviceList><device><serviceList>\
        <service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType>\
        <controlURL>/ctl/IPConn</controlURL></service></serviceList></device></deviceList></device></root>";
    const HERE: Ipv4Addr = Ipv4Addr::LOCALHOST;

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(5)
    }

    /// Answers one request after the other and returns what was asked.
    fn router(answers: Vec<(u16, String)>) -> (SocketAddrV4, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind((HERE, 0)).unwrap();
        let SocketAddr::V4(address) = listener.local_addr().unwrap() else { unreachable!() };
        let thread = std::thread::spawn(move || {
            let answer = |(status, body): (u16, String)| {
                let (mut stream, _) = listener.accept().unwrap();
                let mut asked = String::new();
                let mut buf = [0; 4096];
                while !asked.contains("\r\n\r\n")
                    || asked.contains("POST") && !asked.contains("Envelope>\r\n")
                {
                    let n = stream.read(&mut buf).unwrap();
                    asked.push_str(std::str::from_utf8(&buf[..n]).unwrap());
                }
                let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n", body.len());
                stream.write_all((head + &body).as_bytes()).unwrap();
                asked
            };
            answers.into_iter().map(answer).collect()
        });
        (address, thread)
    }

    #[test]
    fn a_router_opens_the_port() {
        let external = "<s:Body><NewExternalIPAddress>203.0.113.9</NewExternalIPAddress></s:Body>";
        let (address, thread) =
            router(vec![(200, DESCRIPTION.into()), (200, external.into()), (200, String::new())]);
        let ssdp = UdpSocket::bind((HERE, 0)).unwrap();
        let SocketAddr::V4(group) = ssdp.local_addr().unwrap() else { unreachable!() };
        std::thread::spawn(move || {
            let mut buf = [0; 1000];
            let (n, from) = ssdp.recv_from(&mut buf).unwrap();
            assert!(buf[..n].starts_with(b"M-SEARCH * HTTP/1.1\r\n") && buf[..n].ends_with(b"\r\n\r\n"));
            let answer = format!("HTTP/1.1 200 OK\r\nEXT:\r\nLocation: http://{address}/desc.xml\r\n\r\n");
            ssdp.send_to(answer.as_bytes(), from).unwrap();
        });
        let control = find_by(HERE, group, soon()).unwrap();
        assert_eq!(control.path, "/ctl/IPConn");
        let opened = control.open("192.0.2.5:40000".parse().unwrap(), soon());
        assert_eq!(opened, Some("203.0.113.9:40000".parse().unwrap()));
        let asked = thread.join().unwrap();
        assert!(asked[0].starts_with("GET /desc.xml HTTP/1.1\r\n"), "{}", asked[0]);
        assert!(asked[2].contains("WANIPConnection:1#AddPortMapping\"\r\n"), "{}", asked[2]);
        assert!(asked[2].contains("<NewInternalClient>192.0.2.5</NewInternalClient>"), "{}", asked[2]);
        assert!(asked[2].contains("<NewLeaseDuration>14400</NewLeaseDuration>"), "{}", asked[2]);
    }

    #[test]
    fn a_router_may_refuse() {
        let external = "<NewExternalIPAddress>203.0.113.9</NewExternalIPAddress>";
        let (address, thread) =
            router(vec![(200, external.into()), (500, "<errorCode>725</errorCode>".into())]);
        let control = Control { address, path: "/x".into(), service: "s".into() };
        assert_eq!(control.open("192.0.2.5:40000".parse().unwrap(), soon()), None);
        thread.join().unwrap();
    }

    /// Two computers at home which both run Amsel have the same port, but one router.
    #[test]
    fn a_port_which_another_device_has_is_replaced() {
        let external = "<NewExternalIPAddress>203.0.113.9</NewExternalIPAddress>";
        let taken = "<errorCode>718</errorCode>";
        let (address, thread) =
            router(vec![(200, external.into()), (500, taken.into()), (200, String::new())]);
        let control = Control { address, path: "/x".into(), service: "s".into() };
        let opened = control.open("192.0.2.5:27843".parse().unwrap(), soon()).unwrap();
        assert!(*opened.ip() == Ipv4Addr::new(203, 0, 113, 9) && opened.port() >= 40000, "{opened}");
        let asked = thread.join().unwrap();
        assert!(asked[2].contains(&format!("<NewExternalPort>{}<", opened.port())), "{}", asked[2]);
        assert!(asked[2].contains("<NewInternalPort>27843<"), "{}", asked[2]);
    }

    #[test]
    fn only_the_router_is_believed() {
        assert!(url("http://192.0.2.1:49000/igd.xml", "192.0.2.1".parse().unwrap()).is_some());
        for text in ["http://192.0.2.9/igd.xml", "https://192.0.2.1/", "http://router/", "file:///etc/passwd"]
        {
            assert_eq!(url(text, "192.0.2.1".parse().unwrap()), None, "{text}");
        }
        let address = "192.0.2.1:49000".parse().unwrap();
        assert!(control(DESCRIPTION, address).is_some());
        assert_eq!(control(&DESCRIPTION.replace("/ctl/IPConn", "http://192.0.2.9/x"), address), None);
        assert_eq!(control(&DESCRIPTION.replace("/ctl/IPConn", "/x\r\nEvil: 1"), address), None);
        assert_eq!(control("<service><serviceType>", address), None);
    }
}
