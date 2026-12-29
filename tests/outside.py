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
  turn      like strict with a TURN server, the only way there; the program speaks DTLS to it
  turn-rsa  the same, but its certificate is of a kind the program does not know, so it goes on
            without DTLS
  turn-tcp  the same without any certificate, and the network of the guest lets nothing through
            but TCP
  turn-key  the control: the TURN server refuses the key, so there must be no call

Run inside `tests/box.sh networks`. Exit: 0 all passed, 1 a failure, 2 usage, 3 something was
BLOCKED. Links are secrets and are never printed or written.
"""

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
CASES = ("relay", "relay-v6", "home", "pcp", "upnp", "wall-relay", "wall", "closed", "strict",
         "stun", "public", "turn", "turn-rsa", "turn-tcp", "turn-key")
# What the user has set up in these cases, as in relays.conf.
OWN = {"stun": "stun=203.0.113.2", "turn": "turn=203.0.113.2", "turn-rsa": "turn=203.0.113.2",
       "turn-tcp": "turn=203.0.113.2", "turn-key": "turn=203.0.113.2"}
# The key of the server's certificate; without one it knows neither TLS nor DTLS.
CERTIFICATES = {"turn": ("ec", "-pkeyopt", "ec_paramgen_curve:P-256"), "turn-rsa": ("rsa:2048",)}
REALM = "example.org"
NO_RELAY = ("pcp", "upnp", "wall", "closed", "public", *OWN)
PUBLIC = "stun.cloudflare.com"
# What the router of the program speaks, if anything.
ROUTERS = {"pcp": "pcp", "upnp": "upnp", "wall-relay": "pcp", "wall": "upnp"}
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
NAT = """table ip nat {{
  chain post {{ type nat hook postrouting priority 100; oifname "{outer}" masquerade {how}; }}
}}"""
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
    if case == "home":
        net.add("router")
        attach("router", "out", 1, "198.51.100", "")
        net.forward("router")
        net.rules("router", NAT.format(outer="out", how="") + "\n" + FIREWALL.format(outer="out"))
        net.on("router", "ip", "link", "add", "in", "type", "bridge")
        net.address("router", "in", "192.168.1.1/24")
        net.on("router", "ip", "link", "set", "in", "up")
        for number, node in enumerate(("host", "guest"), 1):
            net.wire("router", f"p{number}", node, "eth0")
            net.on("router", "ip", "link", "set", f"p{number}", "master", "in")
            net.address(node, "eth0", f"192.168.1.{number + 1}/24")
            net.route(node, "192.168.1.1")
        net.rules("host", FIREWALL.format(outer="eth0"))
        return
    for number, node in enumerate(("host", "guest"), 1):
        router = f"r{node}"
        net.add(router)
        attach(router, "out", number, {1: "198.51.100", 2: "192.0.2"}[number], "")
        net.forward(router)
        net.wire(router, "in", node, "eth0")
        net.address(router, "in", f"192.168.{number}.1/24")
        net.address(node, "eth0", f"192.168.{number}.2/24")
        net.route(node, f"192.168.{number}.1")
        if node == "host" and case in ROUTERS:
            net.rules(router, MINIUPNPD)
        else:
            how = "random" if case == "strict" or case.startswith("turn") else ""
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


def own_servers(folder, server, key):
    """What `amsel relay add` leaves behind, with a keyring which knows this one key."""
    path = pathlib.Path(folder)
    (path / "amsel").mkdir()
    (path / "amsel/relays.conf").write_text(f"only={'false' if not server else 'true'}\n{server}\n")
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


def call(net, case):
    """Returns the verdicts of one case as pairs of (passed, text)."""
    relay, router = case not in NO_RELAY, ROUTERS.get(case)
    if relay:
        net.start("relay", str(TARGET / "amsel-relay"), stderr=subprocess.DEVNULL)
    home = tempfile.TemporaryDirectory()
    if case in OWN or case == "public":
        key = "north-" + os.urandom(8).hex()
        net.start("relay", "turnserver", "-n", "--log-file=stdout", "--listening-ip=203.0.113.2", "--relay-ip=203.0.113.2",
                  f"--realm={REALM}", "--use-auth-secret", f"--static-auth-secret={key}", "--no-cli",
                  *certificate(home.name, CERTIFICATES.get(case)), f"--pidfile={home.name}/turn.pid",
                  stdout=open(ROOT / f"target/e2e/outside-{case}.log", "w"), stderr=subprocess.STDOUT)
        own_servers(home.name, OWN.get(case, ""), "wrong" if case == "turn-key" else key)
        time.sleep(1)
    if router:
        config = tempfile.NamedTemporaryFile("w", suffix=".conf", delete=False)
        config.write(CONFIG.format(pcp="yes" if router == "pcp" else "no", upnp="yes" if router == "upnp" else "no"))
        config.close()
        net.start("rhost", "miniupnpd", "-d", "-f", config.name, "-P", f"{config.name}.pid",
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
    verdicts.append((link["router"] == router, f"the program tells what the router did: {link['router']}"))
    turn = {"turn": True, "turn-rsa": True, "turn-tcp": True, "turn-key": False}.get(case)
    verdicts.append((link["turn"] == turn, f"the program tells of the TURN server: {link['turn']}"))
    covered = case == "turn" if turn else None
    verdicts.append((link["turn_dtls"] == covered, f"the program speaks DTLS to it: {link['turn_dtls']}"))
    verdicts.append((link["stun"] == (case in ("stun", "public")), f"a STUN server was needed: {link['stun']}"))
    net.start("guest", "python3", "-m", "http.server", "8080", "--bind", "127.0.0.1", "--directory", str(ROOT / "web"),
              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(0.5)
    # The link goes through stdin, where no list of processes shows it.
    guest = net.start("guest", sys.executable, __file__, "--guest", stdin=subprocess.PIPE,
                      stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    possible = case not in ("wall", "closed", "strict", "turn-key")
    guest.stdin.write(json.dumps({"url": link["url"], "seconds": 20 if possible else 12}))
    guest.stdin.close()
    connected = event(program, "connected", 25 if possible else 12)
    if not possible:
        verdicts.append((connected is None, "there is no call without a way"))
        return verdicts
    verdicts.append((connected is not None, "the guest gets through"))
    if connected:
        guest.wait(40)
        told = json.loads(guest.stdout.read() or "{}")
        verdicts.append((told.get("pictures", 0) >= 60, f"the guest sees {told.get('pictures', 0)} pictures"))
        # Last, since the program tells it every five seconds.
        event(program, "ended", 10)
        stats = [e for e in program.seen if e["event"] == "stats"]
        came = sum(e["fps_in"] for e in stats)
        path = next((e["path"] for e in reversed(stats) if e.get("path")), None)
        expected = {"home": "local", "relay-v6": "internet-v6", "turn": "relay", "turn-rsa": "relay",
                    "turn-tcp": "relay"}.get(case, "internet-v4")
        verdicts.append((came > 0, "the program sees the guest"))
        verdicts.append((path == expected, f"the path is {path}"))
        if turn:
            # The server names its realm in the first answer, and the program in every question.
            read = pathlib.Path(heard).read_bytes()
            verdicts.append((len(read) > 100_000, f"the network carried {len(read)} bytes to and from the server"))
            verdicts.append(((REALM.encode() in read) != covered, "the network reads the questions only without DTLS"))
        print(f"INFO     {case}: joined in {told.get('connected_ms')} ms", flush=True)
    return verdicts


def guest():
    """Runs in the guest's network: opens the link, joins and counts pictures."""
    from playwright.sync_api import sync_playwright

    from call import CHROMIUM, SMALL, mark, rtp, stats, until

    order = json.load(sys.stdin)
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(args=CHROMIUM)
        # As after “Allow”: only then a browser tells the page where it is in its own network.
        context = browser.new_context(locale="en-US", permissions=["camera", "microphone"])
        context.add_init_script(SMALL)
        context.add_init_script("try { localStorage.setItem('amsel-tour', '1'); } catch {}")
        page = context.new_page()
        page.goto(order["url"])
        page.click("#preview", timeout=10000)
        page.click("#join", timeout=10000)
        begun = page.evaluate("performance.now()")
        at = until(page, mark(page, "connected"), order["seconds"])
        told = {"connected_ms": at and round(at - begun), "pictures": 0}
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
    # Only in the container: the public server is the one which this test starts.
    hosts = pathlib.Path("/etc/hosts")
    if PUBLIC not in hosts.read_text():
        with hosts.open("a") as file:
            file.write(f"{RELAY[4]} {PUBLIC}\n")
    cases = arguments or list(CASES)
    if len(cases) == 1:
        return one(cases[0])
    # Nothing here is measured, so three calls at a time disturb nobody.
    results, waiting, running = [], list(cases), []
    while waiting or running:
        while waiting and len(running) < 3:
            running.append(subprocess.Popen([sys.executable, __file__, waiting.pop(0)]))
        results += [p.returncode for p in running if p.poll() is not None]
        running = [p for p in running if p.returncode is None]
        time.sleep(0.1)
    print(f"{results.count(0)} of {len(cases)} cases passed")
    return 1 if any(r not in (0, 3) for r in results) else 3 if 3 in results else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
