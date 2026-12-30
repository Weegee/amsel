#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Real calls with Chromium through firewalls and routers which translate addresses.

Usage: tests/outside.py [CASE...]
Without a case all of them run, side by side. Every case has computers of its own:

  relay     both behind a router of their own, IPv4: the call needs the relay
  relay-v6  both behind a firewall, IPv6 alone: the call needs the relay
  home      both in one network, the program behind a firewall of its own, the relay outside
  pcp       the router of the program opens the port over PCP, no relay
  upnp      the same over UPnP
  wall-relay
            like pcp with a firewall on the computer of the program, and a relay
  wall      the control: like upnp with that firewall and no relay; the program still has to hear
            the router, but there must be no call
  closed    the control: no relay, and the router opens nothing, so there must be no call
  strict    the control: routers with another port for every target, for which there is no way
  stun      the router passes a port on and tells nobody; a server of the user tells the address
  public    the same with a public server, which here is one in the container under its name
  meet      both behind usual routers which open nothing, no relay: guest and program find each other
            at the meeting place (core/src/meet.rs) and call directly; it sees nothing but what the
            documents say, and nothing at all once they are connected
  meet-native
            the same with Amsel as the guest, and one of the two servers there is away
  meet-turn like strict with a TURN server beside the meeting place: the call goes on over the former
  meet-strict
            the control: like strict with the meeting place alone, so there must be no call, and the
            page has to say so
  turn      like strict with a TURN server, the only way there; the program speaks DTLS to it
  turn-rsa  the same, but its certificate is of a kind the program does not know, so it goes on
            without DTLS
  turn-tcp  the same without any certificate, and the network of the guest lets nothing through
            but TCP
  turn-key  the control: the TURN server refuses the key, so there must be no call

With the firewall of a Linux desktop on the computer of the program and the guest in the same network:
no call before, one after the helper has added its rule, and none after it has removed it. That is a
guest which cannot say where it is, like a browser; one which can gets in without any rule, and one
which forges that stays out:

  ufw       ufw as it is after “ufw enable”
  firewalld firewalld with its zone “public”

With a VPN, whose tunnel takes all but the home network:

  vpn-host  both in one Wi-Fi, the program with a VPN; router and public server would tell the
            address it hides
  vpn-guest the same, with Amsel as the guest which has the VPN
  vpn-both  the same, both have one, and there is public IPv6 beside the tunnels
  vpn-browser
            the same with Chromium as the guest which has the VPN
  vpn-firefox
            the same with Firefox, which offers nothing but the address of the tunnel: the call
            needs the relay
  vpn-away  in two networks, both with a VPN: the call needs the relay
  vpn-closed
            the control: the VPN takes the home network too, so there must be no call, and the
            program has to say which setting helps
  vpn-comes the guest turns its VPN on during the call, which has to go on
  vpn-late  the program does: the call breaks, and it has to say why

Run inside `tests/box.sh networks`. Exit: 0 all passed, 1 a failure, 2 usage, 3 something was
BLOCKED. Links are secrets and are never printed or written.
"""

import base64
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGET = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "release"
# A guest without a browser, see core/examples/visit.rs.
VISIT = TARGET / "examples/visit"
HELPER = TARGET / "amsel-firewall"
# The port of every call, see core/src/net.rs.
PORT = 27843
CASES = ("relay", "relay-v6", "home", "pcp", "upnp", "wall-relay", "wall", "closed", "strict",
         "stun", "public", "meet", "meet-native", "meet-turn", "meet-strict", "turn", "turn-rsa", "turn-tcp", "turn-key", "vpn-host", "vpn-guest", "vpn-both",
         "vpn-browser", "vpn-firefox", "vpn-away", "vpn-closed", "vpn-comes", "vpn-late", "ufw", "firewalld")
# Who has a VPN in these cases, and in the last two only later.
VPN = {"vpn-host": ("host",), "vpn-guest": ("guest",), "vpn-both": ("host", "guest"), "vpn-browser": ("guest",),
       "vpn-firefox": ("guest",), "vpn-away": ("host", "guest"), "vpn-closed": ("host",)}
LATER = {"vpn-comes": "guest", "vpn-late": "host"}
APART = ("vpn-away", *LATER)
# In these cases the guest is Amsel itself.
NATIVE = ("vpn-guest", "vpn-both", "meet-native", *LATER)
# What the user has set up in these cases, as in relays.conf.
OWN = {"stun": "stun=203.0.113.2", "turn": "turn=203.0.113.2", "turn-rsa": "turn=203.0.113.2",
       "turn-tcp": "turn=203.0.113.2", "turn-key": "turn=203.0.113.2",
       "meet-turn": "turn=203.0.113.2"}
# The key of the server's certificate; without one it knows neither TLS nor DTLS.
CERTIFICATES = {"turn": ("ec", "-pkeyopt", "ec_paramgen_curve:P-256"), "turn-rsa": ("rsa:2048",)}
REALM = "example.org"
RELAYED = (*APART, "vpn-firefox")
MEET = ("meet", "meet-native", "meet-turn", "meet-strict")
NO_RELAY = ("pcp", "upnp", "wall", "closed", "public", *OWN, *MEET, *(set(VPN) - set(RELAYED)))
PUBLIC = "stun.cloudflare.com"
# What the router of the program speaks, if anything.
ROUTERS = {"pcp": "pcp", "upnp": "upnp", "wall-relay": "pcp", "wall": "upnp", "vpn-host": "upnp"}
# Where the public server is the one of this test.
ASKED = ("public", "vpn-host", *MEET)
# The servers of the meeting place, see core/src/meet.rs, and where they are here.
PLACES = {"offchain.pub": "203.0.113.2", "relay.hivescope.xyz": "203.0.113.3"}
RELAY = {4: "203.0.113.2", 6: "2001:db8:ff::2"}

# Lets answers in and nothing else; for the routers and for the program's own firewall.
FIREWALL = """table inet wall {{
  chain in {{ type filter hook input priority 0; policy accept; iifname "{outer}" jump c; }}
  chain through {{ type filter hook forward priority 0; policy accept; iifname "{outer}" jump c; }}
  chain c {{
    ct state established,related accept
    meta l4proto ipv6-icmp accept
    drop
  }}
}}"""
# A guest which cannot say in its network where it is; only the announcements of SHOUT get out. What
# the program sends to the port of its call is counted.
MUTE = """table inet mute {
  chain out { type filter hook output priority 0; policy accept; udp dport 5353 meta mark != 7 drop; }
}"""
ANSWERS = """table inet answers {{
  counter heard {{ }}
  chain in {{ type filter hook input priority -300; policy accept; ip saddr 192.168.1.2 udp dport {port} counter name heard; }}
}}"""
# Announces a sealed name like core/src/near.rs, but from any port, also one which is in use:
# SOURCE PORT NAME TIMES
SHOUT = """
import socket, struct, sys, time
source, port, name, times = sys.argv[1], int(sys.argv[2]), sys.argv[3].encode(), int(sys.argv[4])
question = struct.pack("!6H", 0, 0, 1, 0, 0, 0) + bytes([len(name)]) + name + b"\\5local\\0\\0\\1\\0\\1"
udp = struct.pack("!4H", port, 5353, 8 + len(question), 0) + question
ends = socket.inet_aton(source) + socket.inet_aton("224.0.0.251")
head = struct.pack("!2B3H2BH", 0x45, 0, 0, 0, 0, 1, 17, 0) + ends
out = socket.socket(socket.AF_INET, socket.SOCK_RAW, socket.IPPROTO_RAW)
out.setsockopt(socket.SOL_SOCKET, socket.SO_MARK, 7)
out.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_IF, socket.inet_aton(source))
for _ in range(times):
    out.sendto(head + udp, ("224.0.0.251", 0))
    time.sleep(0.2)
"""
NAT = """table ip nat {{
  chain post {{ type nat hook postrouting priority 100; oifname "{outer}" masquerade {how}; }}
}}"""
# What a device with a VPN must not send out beside the tunnel: anything to the internet, with the
# address of the tunnel into the home network, or a question to the router.
WATCH = """table inet watch {
  counter leaks { }
  chain out { type filter hook output priority 0; policy accept; oifname "wlan0" jump c; }
  chain c {
    ip daddr != { 192.168.0.0/16, 224.0.0.0/4 } counter name leaks
    ip saddr 10.64.0.0/16 counter name leaks
    ip daddr 192.168.0.0/16 udp dport { 1900, 5351 } counter name leaks
    ip6 daddr 2000::/3 counter name leaks
  }
}"""
# A VPN server takes only the address it has given.
TUNNEL = """table ip given {
  chain pre { type filter hook prerouting priority -200; iifname "in" ip saddr != 10.64.0.0/16 drop; }
}"""
# What miniupnpd fills in, as its own scripts make it.
MINIUPNPD = """table inet filter {
  chain input { type filter hook input priority 0; policy accept; ct state established,related accept; iifname "out" drop; }
  chain forward { type filter hook forward priority 0; policy drop;
    ct state established,related accept
    iifname "in" accept
    jump miniupnpd
  }
  chain miniupnpd { }
  chain prerouting { type nat hook prerouting priority -100; jump prerouting_miniupnpd; }
  chain postrouting { type nat hook postrouting priority 100; jump postrouting_miniupnpd; oifname "out" masquerade; }
  chain prerouting_miniupnpd { }
  chain postrouting_miniupnpd { }
}"""
CONFIG = """ext_ifname=out
listening_ip=in
ext_ip=198.51.100.2
ext_allow_private_ipv4=yes
enable_pcp_pmp={pcp}
enable_upnp={upnp}
secure_mode=yes
system_uptime=yes
uuid=00000000-0000-4000-8000-000000000001
allow 1024-65535 0.0.0.0/0 1024-65535
"""


# Chromium looks up a STUN server only with a name server, which is missing here: /etc/hosts does not do.
LOOKED_UP = """const Peer = RTCPeerConnection;
window.RTCPeerConnection = class extends Peer {
  constructor(set) { super({...set, iceServers: JSON.parse(JSON.stringify(set.iceServers).replace('%s', '%s'))}); }
};""" % (PUBLIC, RELAY[4])


def run(*command, **options):
    return subprocess.run(command, check=True, capture_output=True, text=True, **options)


class Net:
    """Computers and routers, as network namespaces named after this process."""

    def __init__(self):
        self.names = []
        self.running = []

    def name(self, node):
        return f"{node}-{os.getpid()}"

    def add(self, *nodes):
        for node in nodes:
            run("ip", "netns", "add", self.name(node))
            self.names.append(node)
            self.on(node, "ip", "link", "set", "lo", "up")
            # As systemd sets it: a packet may come in over another way than the one back. A
            # computer whose VPN has just come on then still hears what it can no longer answer.
            # The strict check of some systems would hide that, so it is not left to the computer.
            self.on(node, "sysctl", "-qw", "net.ipv4.conf.all.rp_filter=2", "net.ipv4.conf.default.rp_filter=2")

    def inside(self, node, *command):
        return ["nsenter", f"--net=/run/netns/{self.name(node)}", "--", *command]

    def on(self, node, *command, **options):
        return run(*self.inside(node, *command), **options)

    def start(self, node, *command, **options):
        process = subprocess.Popen(self.inside(node, *command), **options)
        self.running.append(process)
        return process

    def wire(self, a, a_if, b, b_if):
        run("ip", "link", "add", a_if, "netns", self.name(a), "type", "veth",
            "peer", "name", b_if, "netns", self.name(b))
        for node, interface in ((a, a_if), (b, b_if)):
            self.on(node, "ip", "link", "set", interface, "up")

    def address(self, node, interface, *addresses):
        for address in addresses:
            extra = ["nodad"] if ":" in address else []
            self.on(node, "ip", "addr", "add", address, "dev", interface, *extra)

    def route(self, node, *gateways):
        for gateway in gateways:
            self.on(node, "ip", *(["-6"] if ":" in gateway else []), "route", "add", "default", "via", gateway)

    def rules(self, node, text):
        self.on(node, "nft", "-f", "-", input=text)

    def forward(self, node):
        self.on(node, "sysctl", "-qw", "net.ipv4.ip_forward=1", "net.ipv6.conf.all.forwarding=1")

    def close(self):
        for process in reversed(self.running):
            process.terminate()
        for process in self.running:
            try:
                process.wait(5)
            except subprocess.TimeoutExpired:
                process.kill()
        for node in self.names:
            subprocess.run(["ip", "netns", "del", self.name(node)], check=False)


def tunnel(net, node):
    """A VPN server on the internet and the way to it, not in use yet."""
    number = {"host": 3, "guest": 4}[node]
    server = f"v{node}"
    net.add(server)
    net.wire("net", f"n{number}", server, "out")
    net.address("net", f"n{number}", f"198.18.{number}.1/24")
    net.address(server, "out", f"198.18.{number}.2/24")
    net.route(server, f"198.18.{number}.1")
    net.forward(server)
    net.wire(server, "in", node, "tun0")
    net.address(server, "in", f"10.64.{number}.1/24")
    net.address(node, "tun0", f"10.64.{number}.2/24")
    net.rules(server, "\n".join((NAT.format(outer="out", how=""), FIREWALL.format(outer="out"), TUNNEL)))


def connect_vpn(net, node, closed=False):
    """Turns the VPN on as wg-quick and Mullvad do: more exact routes go first, unless `closed`."""
    number = {"host": 3, "guest": 4}[node]
    net.on(node, "ip", "route", "add", "default", "via", f"10.64.{number}.1", "dev", "tun0", "table", "100")
    if not closed:
        net.on(node, "ip", "rule", "add", "pref", "100", "lookup", "main", "suppress_prefixlength", "0")
    net.on(node, "ip", "rule", "add", "pref", "101", "lookup", "100")
    net.rules(node, WATCH)


def leaks(net, node):
    """Packets which went out beside the tunnel."""
    told = json.loads(net.on(node, "nft", "-j", "list", "counter", "inet", "watch", "leaks").stdout)
    return next(o["counter"]["packets"] for o in told["nftables"] if "counter" in o)


# Settings, locks and the bus of the system of its own: a firewall which another case has turned on
# would otherwise be seen by the program and by the helper.
OWN_SETTINGS = ["unshare", "--mount", "--propagation", "private", "sh", "-ec", """
mount -t tmpfs tmpfs /run
for folder in /etc/ufw /etc/firewalld; do
    kept=$(mktemp -d)
    cp -a "$folder/." "$kept"
    mount -t tmpfs tmpfs "$folder"
    cp -a "$kept/." "$folder"
    rm -r "$kept"
done
exec "$@"
""", "apart"]


def walled(net, case):
    """The program behind a firewall of the desktop, and a guest beside it."""
    net.add("host", "guest")
    net.wire("host", "eth0", "guest", "eth0")
    for number, node in enumerate(("host", "guest"), 1):
        net.address(node, "eth0", f"192.168.1.{number + 1}/24")
        net.route(node, f"192.168.1.{4 - number}")
    if case == "ufw":
        net.on("host", "ufw", "--force", "enable")
        # A rule of the user, which has to stay.
        net.on("host", "ufw", "allow", "proto", "udp", "from", "192.168.7.0/24", "to", "any", "port", str(PORT))
        return
    pathlib.Path("/run/dbus").mkdir(parents=True, exist_ok=True)
    net.start("host", "dbus-daemon", "--system", "--nofork", "--nopidfile", stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    net.start("host", "firewalld", "--nofork", "--nopid", stdout=subprocess.DEVNULL,
              stderr=open(ROOT / "target/e2e/outside-firewalld.log", "w"))
    end = time.monotonic() + 20
    while time.monotonic() < end:
        state = subprocess.run(net.inside("host", "firewall-cmd", "--state"), capture_output=True, text=True, check=False)
        if state.returncode == 0:
            return
        time.sleep(0.2)
    raise subprocess.CalledProcessError(1, ["", "", "", "", "firewalld"], stderr="firewalld does not start")


def through_wall(net, case):
    """The rule of Amsel in a real firewall: not there, there, and gone again."""
    home = tempfile.TemporaryDirectory()
    env = {**os.environ, "LC_ALL": "C.UTF-8", "XDG_CONFIG_HOME": home.name, "XDG_STATE_HOME": home.name}

    def program(*extra):
        started = net.start("host", str(TARGET / "amsel"), "call", *extra, "--page=http://localhost:8080/index.html", "--size=540",
                            "--no-window", "--software", "--json", stdout=subprocess.PIPE,
                            stderr=open(f"{home.name}/said", "w"), text=True, env=env)
        listen(started)
        return started, event(started, "link", 20)["url"]

    def visit(url):
        guest = net.on("guest", str(VISIT), "3", input=url)
        return json.loads(guest.stdout)

    def helper(word):
        return net.on("host", str(HELPER), word, env={}).stdout.strip()

    def status():
        return net.on("host", str(TARGET / "amsel"), "firewall", env=env).stdout.splitlines()[0]

    def rules():
        if case == "ufw":
            return net.on("host", "ufw", "show", "added").stdout
        return "".join(net.on("host", "firewall-cmd", *lasting, "--list-all-zones").stdout for lasting in ([], ["--permanent"]))

    # A browser cannot announce itself; this guest must not at first.
    net.rules("guest", MUTE)
    before = rules()
    first, url = program()
    said = pathlib.Path(home.name, "said").read_text()
    verdicts = [("amsel firewall allow" in said, "the program says which command helps"),
                (status() == f"○ {case} keeps guests out", f"amsel firewall: {status()}"),
                (helper("status") == f"{case} blocked", f"the helper: {helper('status')}")]
    verdicts.append((visit(url)["connected_ms"] is None, "before: no guest gets in"))
    helper("allow")
    helper("allow")
    after = rules()
    # Six ranges, with firewalld in the running and in the lasting settings.
    wanted = 6 * (1 if case == "ufw" else 2) + before.count(str(PORT))
    verdicts.append((after.count(str(PORT)) == wanted, f"{after.count(str(PORT))} of {wanted} rules, none twice"))
    verdicts.append((status() == f"● {case} lets guests in from home networks", f"amsel firewall: {status()}"))
    came = visit(url)
    verdicts.append((came["connected_ms"] is not None and came["pictures"] > 0,
                     f"allowed: the same link works, {came['pictures']} pictures in 3 s"))
    event(first, "ended", 10)
    helper("allow-internet")
    verdicts.append((helper("status") == f"{case} everywhere", f"with --internet: {helper('status')}"))
    if case == "firewalld":
        net.on("host", "firewall-cmd", "--reload")
        verdicts.append((helper("status") == "firewalld everywhere", "the rule stays after a reload"))
    helper("allow")
    verdicts.append((helper("status") == f"{case} home", f"without it again: {helper('status')}"))
    helper("remove")
    verdicts.append((rules() == before, "removed: every other rule is as it was"))
    verdicts.append((visit(program()[1])["connected_ms"] is None, "after: no guest gets in"))
    for words in ([], ["open"], ["allow", "40000"]):
        refused = subprocess.run(net.inside("host", str(HELPER), *words), capture_output=True, check=False)
        verdicts.append((refused.returncode == 2, f"the helper refuses {words}"))
    # The rule of Amsel is for its usual port alone, so another one gets a command of its own.
    other = program("--port=40000")[0]
    said = pathlib.Path(home.name, "said").read_text()
    other.terminate()
    other.wait(10)
    by_hand = next((line.split(": ")[-1] for line in said.splitlines() if "UDP port 40000" in line), "")
    verdicts.append(("40000" in by_hand and "192.168.0.0/16" in by_hand, f"with another port: {by_hand}"))
    net.on("host", "sh", "-ec", by_hand.replace("sudo ", ""))
    program("--port=40000")
    said = pathlib.Path(home.name, "said").read_text()
    verdicts.append(("firewall" not in said, "after that command nothing is said any more"))
    if case == "ufw":
        verdicts += rules_of_the_user(net, env, helper, status)
    helper("remove")
    if case == "ufw":
        verdicts += forged(net, lambda: program()[1])
    return verdicts + announced(net, case, lambda: visit(program()[1]), rules)


def forged(net, link):
    """Announcements which are not true: the program sends nothing back, and there is no call."""
    own = "192.168.1.3"

    def arrives(url):
        """A silent guest which tries to get in, and the port it does that from."""
        guest = net.start("guest", str(VISIT), "3", stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        guest.stdin.write(url)
        guest.stdin.close()
        end = time.monotonic() + 10
        while time.monotonic() < end:
            for line in net.on("guest", "ss", "-Hunap").stdout.splitlines():
                if f"pid={guest.pid}," in line:
                    port = int(next(word for word in line.split() if word.startswith(own)).split(":")[1])
                    net.rules("guest", ANSWERS.format(port=port))
                    return guest, port
            time.sleep(0.05)
        raise subprocess.CalledProcessError(1, ["", "", "", "", "visit"], stderr="the guest opens no port")

    def shout(url, named, port):
        """How often the program answers if the guest says from `port` that it is at `named`."""
        name = net.on("guest", str(VISIT), "--announce", f"{own}:{named}", input=url).stdout.strip()
        net.on("guest", "python3", "-c", SHOUT, own, str(port), name, "5")
        told = json.loads(net.on("guest", "nft", "-j", "reset", "counter", "inet", "answers", "heard").stdout)
        return next(o["counter"]["packets"] for o in told["nftables"] if "counter" in o)

    def came(guest):
        said = json.loads(guest.stdout.read())
        net.on("guest", "nft", "delete", "table", "inet", "answers")
        return said["connected_ms"] is not None

    # The same link with one bit of its secret changed, which begins behind the version.
    url = link()
    page, _, fragment = url.partition("#")
    secret = bytearray(base64.urlsafe_b64decode(fragment + "=" * (-len(fragment) % 4)))
    secret[1] ^= 1
    stranger = f"{page}#{base64.urlsafe_b64encode(secret).decode().rstrip('=')}"
    guest, port = arrives(url)
    verdicts = []
    for how, answers in (("with another key", shout(stranger, port, port)),
                         ("naming another port", shout(url, port + 1, port)),
                         ("from another port", shout(url, port, port + 1))):
        verdicts.append((answers == 0, f"forged, {how}: {answers} packets come back"))
    verdicts.append((not came(guest), "forged: no guest gets in"))
    # The same way with the truth, or the checks above would show nothing.
    url = link()
    guest, port = arrives(url)
    answers = shout(url, port, port)
    verdicts.append((came(guest) and answers > 0, "the control: the same with the right key and port gets in"))
    return verdicts


def announced(net, case, call, rules):
    """The guest says where it is, and gets in without a rule. That a silent one does not is shown before."""
    before = rules()
    verdicts = []
    net.on("guest", "nft", "delete", "table", "inet", "mute")

    def comes(where):
        came = call()
        verdicts.append((came["connected_ms"] is not None and came["pictures"] > 0,
                         f"announced, {where}: in after {came['connected_ms']} ms without a rule"))

    if case == "firewalld":
        # Its zone “public” takes no mDNS, so there the rule is still needed.
        verdicts.append((call()["connected_ms"] is None, "announced, zone public: no guest gets in"))
        net.on("host", "firewall-cmd", "--zone=home", "--change-interface=eth0")
        comes("zone home")
        return verdicts
    comes("IPv4")
    for number, node in enumerate(("host", "guest"), 1):
        net.on(node, "ip", "-4", "addr", "flush", "dev", "eth0")
        net.address(node, "eth0", f"2001:db8:1::{number + 1}/64")
        net.route(node, f"2001:db8:1::{4 - number}")
    comes("IPv6")
    verdicts.append((rules() == before, "and the rules are as they were"))
    return verdicts


def rules_of_the_user(net, env, helper, status):
    """What a real ufw writes for rules which look like an open door and are none."""
    ours = ["proto", "udp", "from", "any", "to", "any", "port", str(PORT)]
    verdicts = []
    net.on("host", "ufw", "allow", "in", "on", "docker0", *ours)
    verdicts.append((status() == "○ ufw keeps guests out", f"a rule for docker0 alone: {status()}"))
    helper("allow")
    verdicts.append((helper("status") == "ufw home", "and the rule of Amsel comes beside it"))
    helper("remove")
    net.on("host", "ufw", "insert", "1", "deny", "in", *ours)
    refused = subprocess.run(net.inside("host", str(HELPER), "allow"), capture_output=True, text=True, check=False)
    verdicts.append((refused.returncode == 1 and "a rule of your own" in refused.stderr, f"denied before: {refused.stderr.strip()}"))
    net.on("host", "ufw", "delete", "deny", "in", *ours)
    net.on("host", "ufw", "delete", "allow", "in", "on", "docker0", *ours)

    # Where only root may read the rules, what was set once is no proof.
    for file in ("user.rules", "user6.rules"):
        pathlib.Path("/etc/ufw", file).chmod(0o600)
    state = pathlib.Path(env["XDG_STATE_HOME"])
    state.chmod(0o755)
    kept = state / "amsel/firewall-allowed"
    kept.parent.mkdir(exist_ok=True)
    kept.parent.chmod(0o755)
    for word, told in ((None, "○ ufw probably keeps guests out; only root may read its rules"),
                       ("home", "○ ufw probably lets guests in from home networks; only root may read its rules"),
                       ("everywhere", "○ ufw probably lets guests in from everywhere; only root may read its rules")):
        if word:
            kept.write_text(f"{word}\n")
            kept.chmod(0o644)
        said = net.on("host", "setpriv", "--reuid=65534", "--regid=65534", "--clear-groups",
                      str(TARGET / "amsel"), "firewall", env=env).stdout.splitlines()[0]
        verdicts.append((said == told, f"without root, set once: {word}: {said}"))
    return verdicts


def build(net, case):
    """The internet in the middle with the relay, and a network at each side."""
    v6 = case == "relay-v6"
    net.add("net", "relay", "host", "guest")
    net.forward("net")

    def attach(node, interface, number, v4, six):
        net.wire("net", f"n{number}", node, interface)
        if not v6:
            net.address("net", f"n{number}", f"{v4}.1/24")
            net.address(node, interface, f"{v4}.2/24")
            net.route(node, f"{v4}.1")
        else:
            net.address("net", f"n{number}", f"{six}::1/64")
            net.address(node, interface, f"{six}::2/64")
            net.route(node, f"{six}::1")

    attach("relay", "eth0", 0, "203.0.113", "2001:db8:ff")
    if v6:
        for number, node in enumerate(("host", "guest"), 1):
            attach(node, "eth0", number, "", f"2001:db8:{number}")
        # The firewall of a home router, here in the computer itself: there is no translation.
        for node in ("host", "guest"):
            net.rules(node, FIREWALL.format(outer="eth0"))
        return
    vpn = case.startswith("vpn-")
    if vpn:
        for node in VPN.get(case) or (LATER[case],):
            tunnel(net, node)
    if case == "home" or vpn and case not in APART:
        own = "wlan0" if vpn else "eth0"
        net.add("router")
        attach("router", "out", 1, "198.51.100", "")
        net.forward("router")
        if case in ROUTERS:
            net.rules("router", MINIUPNPD)
        else:
            net.rules("router", NAT.format(outer="out", how="") + "\n" + FIREWALL.format(outer="out"))
        net.on("router", "ip", "link", "add", "in", "type", "bridge")
        net.address("router", "in", "192.168.1.1/24")
        net.on("router", "ip", "link", "set", "in", "up")
        for number, node in enumerate(("host", "guest"), 1):
            net.wire("router", f"p{number}", node, own)
            net.on("router", "ip", "link", "set", f"p{number}", "master", "in")
            net.address(node, own, f"192.168.1.{number + 1}/24")
            net.route(node, "192.168.1.1")
            if case == "vpn-both":
                net.address(node, own, f"2001:db8:1::{number + 1}/64")
                net.route(node, "2001:db8:1::1")
        if case == "vpn-both":
            net.address("router", "in", "2001:db8:1::1/64")
        if vpn:
            for node in VPN[case]:
                connect_vpn(net, node, closed=case == "vpn-closed")
        else:
            net.rules("host", FIREWALL.format(outer="eth0"))
        return
    for number, node in enumerate(("host", "guest"), 1):
        router = f"r{node}"
        net.add(router)
        attach(router, "out", number, {1: "198.51.100", 2: "192.0.2"}[number], "")
        net.forward(router)
        own = "wlan0" if vpn else "eth0"
        net.wire(router, "in", node, own)
        net.address(router, "in", f"192.168.{number}.1/24")
        net.address(node, own, f"192.168.{number}.2/24")
        net.route(node, f"192.168.{number}.1")
        if node in VPN.get(case, ()):
            connect_vpn(net, node)
        if node == "host" and case in ROUTERS:
            net.rules(router, MINIUPNPD)
        else:
            how = "random" if case in ("strict", "meet-strict", "meet-turn") or case.startswith("turn") else ""
            net.rules(router, NAT.format(outer="out", how=how) + "\n" + FIREWALL.format(outer="out"))
        if node == "host" and case in ("stun", "public"):
            net.on(router, "nft", "add chain ip nat pre { type nat hook prerouting priority -100; }")
            net.on(router, "nft", 'add rule ip nat pre iifname "out" udp dport 40000 dnat to 192.168.1.2')
            net.on(router, "nft", "insert rule inet wall c ct status dnat accept")
        if node == "guest" and case == "turn-tcp":
            net.on(router, "nft", "insert rule inet wall through meta l4proto udp drop")
    if case.startswith("wall"):
        net.rules("host", FIREWALL.format(outer="eth0"))


def listen(process):
    """Collects the program's events in the background."""
    process.seen = []
    threading.Thread(target=lambda: process.seen.extend(map(json.loads, process.stdout)), daemon=True).start()


def event(process, wanted, seconds):
    """The first event of this kind, waiting for it."""
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        found = [e for e in list(process.seen) if e["event"] == wanted]
        if found or process.poll() is not None:
            return found[0] if found else None
        time.sleep(0.05)
    return None


def own_servers(folder, server, key, only=True):
    """What `amsel relay add` leaves behind, with a keyring which knows this one key."""
    path = pathlib.Path(folder)
    (path / "amsel").mkdir()
    (path / "amsel/relays.conf").write_text(f"only={'true' if only else 'false'}\n{server}\n")
    tool = path / "secret-tool"
    tool.write_text(f"#!/bin/sh\necho {key}\n")
    tool.chmod(0o755)


def certificate(folder, kind):
    """The options which give a TURN server a certificate of this kind, or none."""
    if not kind:
        return ["--no-tls", "--no-dtls"]
    cert, key = f"{folder}/cert.pem", f"{folder}/key.pem"
    # Not the realm: DTLS 1.2 shows the certificate to everybody.
    run("openssl", "req", "-x509", "-nodes", "-days", "2", "-subj", "/CN=turn.test",
        "-newkey", *kind, "-keyout", key, "-out", cert)
    return [f"--cert={cert}", f"--pkey={key}"]


def meeting_place(net, case, folder):
    """Two servers with the names of the real ones, whose certificate this process and its children trust."""
    cert, key = f"{folder}/place.pem", f"{folder}/place.key"
    names = ",".join(f"DNS:{name}" for name in PLACES)
    run("openssl", "req", "-x509", "-nodes", "-days", "2", "-subj", "/CN=meeting.test", "-addext", f"subjectAltName={names}",
        "-addext", "basicConstraints=critical,CA:FALSE", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-keyout", key, "-out", cert)
    os.environ["SSL_CERT_FILE"] = cert
    for address in list(PLACES.values())[:1 if case == "meet-native" else 2]:
        if address != RELAY[4]:
            net.address("relay", "eth0", f"{address}/24")
        net.start("relay", sys.executable, str(ROOT / "tests/nostr.py"), address, cert, key, f"{folder}/place.log")


def left_there(case, folder, connected):
    """What the operators of the meeting place saw; `connected` is the time of the connection, if any."""
    time.sleep(3)
    seen = [json.loads(line) for line in pathlib.Path(folder, "place.log").read_text().splitlines()]
    events, asked = [s for s in seen if "event" in s], [s for s in seen if "asks" in s]
    here = 1 if case == "meet-native" else 2
    names = {tag[1] for s in events for tag in s["event"]["tags"]} | {name for s in asked for name in s["asks"]["#x"]}
    texts = [base64.urlsafe_b64decode(s["event"]["content"]) for s in events]
    verdicts = [
        (len(asked) == here and {s["who"] for s in asked} == {"198.51.100.2"}, f"the program waits at {len(asked)} of {here} servers"),
        (bool(events) and all(s["refused"] is None for s in events), f"they take all {len(events)} events of the guest"),
        ({s["who"] for s in events} == {"192.0.2.2"}, "and see its address as the sender"),
        (len(names) == 1, "both sides use one name, and it is all which is open"),
        ({len(x) for x in texts} == {66} and not any(bytes([192, 0, 2, 2]) in x for x in texts), "the addresses are sealed"),
        (len({s["event"]["pubkey"] for s in events}) == len(events), "every event has a key of its own")]
    if connected:
        late = [s for s in events if s["at"] > connected + 1]
        verdicts.append((not late, f"{len(late)} events come after the connection"))
        verdicts.append((sum("came" in s for s in seen) == sum("left" in s for s in seen), "and both sides have hung up there"))
    return verdicts


def call(net, case):
    """Returns the verdicts of one case as pairs of (passed, text)."""
    relay, router = case not in NO_RELAY, ROUTERS.get(case)
    if relay:
        net.start("relay", str(TARGET / "amsel-relay"), stderr=subprocess.DEVNULL)
    home = tempfile.TemporaryDirectory()
    if case in OWN or case in ASKED:
        key = "north-" + os.urandom(8).hex()
        net.start("relay", "turnserver", "-n", "--log-file=stdout", "--listening-ip=203.0.113.2", "--relay-ip=203.0.113.2",
                  f"--realm={REALM}", "--use-auth-secret", f"--static-auth-secret={key}", "--no-cli",
                  *certificate(home.name, CERTIFICATES.get(case)), f"--pidfile={home.name}/turn.pid",
                  stdout=open(ROOT / f"target/e2e/outside-{case}.log", "w"), stderr=subprocess.STDOUT)
        own_servers(home.name, OWN.get(case, ""), "wrong" if case == "turn-key" else key, case in OWN and case not in MEET)
        if case in MEET:
            meeting_place(net, case, home.name)
        time.sleep(1)
    if router:
        config = tempfile.NamedTemporaryFile("w", suffix=".conf", delete=False)
        config.write(CONFIG.format(pcp="yes" if router == "pcp" else "no", upnp="yes" if router == "upnp" else "no"))
        config.close()
        net.start("router" if case == "vpn-host" else "rhost", "miniupnpd", "-d", "-f", config.name, "-P", f"{config.name}.pid",
                  stdout=subprocess.DEVNULL, stderr=open(ROOT / f"target/e2e/outside-{case}.log", "w"))
        time.sleep(1.5)
    heard = f"{home.name}/heard.pcap"
    if case.startswith("turn"):
        net.start("host", "tcpdump", "-i", "any", "-U", "-w", heard, "udp port 3478",
                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(1)
    v = 6 if case == "relay-v6" else 4
    program = net.start("host", str(TARGET / "amsel"), "call", "--page=http://localhost:8080/index.html",
                        "--size=540", "--no-window", "--software", "--json", "--stats",
                        *([f"--relay={RELAY[v]}"] if relay else []),
                        *(["--port=40000"] if case in ("stun", "public") else []),
                        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True,
                        env={**os.environ, "LC_ALL": "C.UTF-8", "XDG_CONFIG_HOME": home.name,
                             "PATH": f"{home.name}:{os.environ['PATH']}"})
    listen(program)
    link = event(program, "link", 20)
    if not link:
        return [(False, "the program prints a link")]
    verdicts = [(link["relay"] == (True if relay else None), f"the program tells of the relay: {link['relay']}")]
    hides = "host" in VPN.get(case, ())
    router = None if hides else router
    verdicts.append((link["router"] == router, f"the program tells what the router did: {link['router']}"))
    turn = {"turn": True, "turn-rsa": True, "turn-tcp": True, "turn-key": False, "meet-turn": True}.get(case)
    verdicts.append((link["turn"] == turn, f"the program tells of the TURN server: {link['turn']}"))
    covered = case == "turn" if turn else None
    verdicts.append((link["turn_dtls"] == covered, f"the program speaks DTLS to it: {link['turn_dtls']}"))
    verdicts.append((link["stun"] == (case == "stun" or case in ASKED and case != "meet-turn"), f"a STUN server was needed: {link['stun']}"))
    verdicts.append((link["meet"] == (case in MEET) or case not in (*MEET, "stun", "pcp", "upnp", "relay"),
                     f"the program waits at the meeting place: {link['meet']}"))
    if case.startswith("vpn-"):
        # Of the program with a VPN nothing but the tunnel, its way out and the private address.
        named = set(run(str(VISIT), "--addresses", input=link["url"]).stdout.split())
        lan = "192.168.1.2"
        wanted = {"10.64.3.2"} if hides else {lan}
        wanted |= {lan} if hides and case != "vpn-closed" else set()
        wanted |= {"198.18.3.2"} if case in ("vpn-host", "vpn-away") else {"198.51.100.2"} if case in RELAYED else set()
        wanted |= {RELAY[4]} if relay else set()
        verdicts.append((named == wanted, f"the link names {len(named & wanted)} of {len(wanted)} addresses and {len(named - wanted)} others"))
    if case in NATIVE:
        verdicts += native(net, case, program, link["url"])
        return verdicts + (left_there(case, home.name, None) if case in MEET else [])
    net.start("guest", "python3", "-m", "http.server", "8080", "--bind", "127.0.0.1", "--directory", str(ROOT / "web"),
              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(0.5)
    # The link goes through stdin, where no list of processes shows it.
    guest = net.start("guest", sys.executable, __file__, "--guest", stdin=subprocess.PIPE,
                      stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    possible = case not in ("wall", "closed", "strict", "turn-key", "vpn-closed", "meet-strict")
    guest.stdin.write(json.dumps({"url": link["url"], "firefox": case == "vpn-firefox", "meet": case in MEET,
                                "seconds": 20 if possible else 40 if case == "meet-strict" else 12}))
    guest.stdin.close()
    # A loaded machine starts the browser late; a call which comes is not waited for any longer.
    connected = event(program, "connected", 75 if possible else 12)
    since = time.time()
    if not possible:
        verdicts.append((connected is None, "there is no call without a way"))
        if case == "vpn-closed":
            verdicts.append((advised(program, "vpn-closed", 10), "the program says which setting of the VPN helps"))
        if case == "meet-strict":
            guest.wait(60)
            told = json.loads(guest.stdout.read() or "{}")
            verdicts.append((told.get("connected_ms") is None and "connect" in told.get("state", ""), f"the page says “{told.get('state')}”"))
            verdicts += left_there(case, home.name, None)
        return verdicts
    verdicts.append((connected is not None, "the guest gets through"))
    guest.wait(90)
    told = json.loads(guest.stdout.read() or "{}")
    if not connected:
        # Without an answer the browser itself failed; what it says holds no link but in “navigating to”.
        why = [line for line in guest.stderr.read().splitlines() if "Error" in line and "://" not in line]
        print(f"INFO     {case}: the page says “{told.get('state')}” {why[-1:]}", flush=True)
    else:
        verdicts.append((told.get("pictures", 0) >= 60, f"the guest sees {told.get('pictures', 0)} pictures"))
        # Last, since the program tells it every five seconds.
        event(program, "ended", 10)
        stats = [e for e in program.seen if e["event"] == "stats"]
        came = sum(e["fps_in"] for e in stats)
        path = next((e["path"] for e in reversed(stats) if e.get("path")), None)
        expected = {"home": "local", "relay-v6": "internet-v6", "turn": "relay", "turn-rsa": "relay",
                    "turn-tcp": "relay", "meet-turn": "relay"}.get(case, "internet-v4")
        if case.startswith("vpn-") and case not in RELAYED:
            expected = "local"
        verdicts.append((came > 0, "the program sees the guest"))
        verdicts.append((path == expected, f"the path is {path}"))
        if turn and case not in MEET:
            # The server names its realm in the first answer, and the program in every question.
            read = pathlib.Path(heard).read_bytes()
            verdicts.append((len(read) > 100_000, f"the network carried {len(read)} bytes to and from the server"))
            verdicts.append(((REALM.encode() in read) != covered, "the network reads the questions only without DTLS"))
        if case.startswith("vpn-"):
            verdicts += through(net, case, stats)
        if case in MEET:
            verdicts += left_there(case, home.name, since)
        print(f"INFO     {case}: joined in {told.get('connected_ms')} ms", flush=True)
    return verdicts


def advised(process, rule, seconds):
    """Whether the program tells the person about this trouble in time."""
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if any(e["event"] == "trouble" and e["id"] == rule and e["step"] == "advise" for e in list(process.seen)):
            return True
        time.sleep(0.1)
    return False


def through(net, case, stats):
    """What the call of the program left through, and that nothing went out beside a tunnel."""
    used = next((e.get("interface") for e in reversed(stats) if e.get("interface")), None)
    expected = "tunnel" if case == "vpn-away" else "wlan"
    # A browser chooses its addresses itself, and no page can change that.
    browser = case not in NATIVE
    if browser and "guest" in VPN.get(case, ()):
        print(f"INFO     {case}: the browser sends {leaks(net, 'guest')} packets beside its tunnel", flush=True)
    count = sum(leaks(net, node) for node in VPN.get(case, ()) if node == "host" or not browser)
    return [(used == expected, f"the program names what it leaves through: {used}"),
            (count == 0, f"{count} packets of Amsel show beside the tunnel what the VPN hides")]


def native(net, case, program, url):
    """The part of a case in which Amsel is the guest too."""
    stay = 25 if case in LATER else 6
    guest = net.start("guest", str(VISIT), str(stay), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                      stderr=subprocess.DEVNULL, text=True)
    guest.stdin.write(url)
    guest.stdin.close()
    connected = event(program, "connected", 25)
    verdicts = [(connected is not None, "the guest gets through")]
    if not connected:
        return verdicts
    if case in LATER:
        time.sleep(3)
        connect_vpn(net, LATER[case])
        if case == "vpn-late":
            verdicts.append((advised(program, "network-changed", 20), "the program says why the connection broke"))
            return verdicts
        verdicts.append((event(program, "interrupted", 15) is not None, "the VPN breaks the connection"))
        verdicts.append((event(program, "resumed", 20) is not None, "the call goes on through the tunnel"))
        return verdicts
    guest.wait(30)
    told = json.loads(guest.stdout.read() or "{}")
    event(program, "ended", 10)
    stats = [e for e in program.seen if e["event"] == "stats"]
    verdicts.append((told.get("pictures", 0) >= 60, f"the guest gets {told.get('pictures', 0)} pictures"))
    if case == "meet-native":
        verdicts.append((told.get("path") == "internet-v4", f"the path of the guest is {told.get('path')}"))
        return verdicts
    verdicts.append((told.get("path") == "local", f"the path of the guest is {told.get('path')}"))
    verdicts.append((told.get("interface") == "wlan", f"the guest names what it leaves through: {told.get('interface')}"))
    return verdicts + through(net, case, stats)


def guest():
    """Runs in the guest's network: opens the link, joins and counts pictures."""
    from playwright.sync_api import sync_playwright

    from call import CHROMIUM, FIREFOX, SMALL, mark, rtp, stats, until

    order = json.load(sys.stdin)
    with sync_playwright() as playwright:
        # As after “Allow”: only then a browser tells the page where it is in its own network.
        if order["firefox"]:
            browser = playwright.firefox.launch(firefox_user_prefs=FIREFOX)
            context = browser.new_context(locale="en-US")
        else:
            browser = playwright.chromium.launch(args=[*CHROMIUM, *(["--ignore-certificate-errors"] if order["meet"] else [])])
            context = browser.new_context(locale="en-US", permissions=["camera", "microphone"])
        context.add_init_script(SMALL)
        context.add_init_script("try { localStorage.setItem('amsel-tour', '1'); } catch {}")
        if order["meet"]:
            context.add_init_script(LOOKED_UP)
        page = context.new_page()
        page.goto(order["url"])
        page.click("#preview", timeout=30000)
        page.click("#join", timeout=30000)
        begun = page.evaluate("performance.now()")
        at = until(page, mark(page, "connected"), order["seconds"])
        told = {"connected_ms": at and round(at - begun), "pictures": 0, "state": page.text_content("#state")}
        if at:
            page.wait_for_timeout(8000)
            told["pictures"] = rtp(stats(page), "inbound-rtp", "video").get("framesDecoded", 0)
            page.evaluate("end(T.ended)")
            page.wait_for_timeout(500)
        browser.close()
    print(json.dumps(told))


def one(case):
    net = Net()
    try:
        if case in ("ufw", "firewalld"):
            walled(net, case)
            verdicts = through_wall(net, case)
        else:
            build(net, case)
            verdicts = call(net, case)
    except subprocess.CalledProcessError as error:
        print(f"BLOCKED  {case}: {' '.join(error.cmd[4:8])}: {error.stderr.strip()[:300]}", flush=True)
        return 3
    finally:
        net.close()
    for passed, text in verdicts:
        print(f"{'PASS' if passed else 'FAIL':<7}  {case}: {text}", flush=True)
    return 0 if all(passed for passed, _ in verdicts) else 1


def main(arguments):
    if arguments == ["--guest"]:
        guest()
        return 0
    if any(a not in CASES for a in arguments):
        print(f"Usage: tests/outside.py [CASE...]\nCASE is one of: {', '.join(CASES)}", file=sys.stderr)
        return 2
    (ROOT / "target/e2e").mkdir(parents=True, exist_ok=True)
    # Only in the container: the public servers are the ones which this test starts.
    hosts = pathlib.Path("/etc/hosts")
    if PUBLIC not in hosts.read_text():
        with hosts.open("a") as file:
            file.write(f"{RELAY[4]} {PUBLIC}\n" + "".join(f"{address} {name}\n" for name, address in PLACES.items()))
    cases = arguments or list(CASES)
    if len(cases) == 1:
        return one(cases[0])
    # Nothing here is measured, so three calls at a time disturb nobody.
    results, waiting, running = [], list(cases), []
    while waiting or running:
        while waiting and len(running) < 3:
            case = waiting.pop(0)
            own = OWN_SETTINGS if case in ("ufw", "firewalld") else []
            running.append(subprocess.Popen([*own, sys.executable, __file__, case]))
        results += [p.returncode for p in running if p.poll() is not None]
        running = [p for p in running if p.returncode is None]
        time.sleep(0.1)
    print(f"{results.count(0)} of {len(cases)} cases passed")
    return 1 if any(r not in (0, 3) for r in results) else 3 if 3 in results else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
