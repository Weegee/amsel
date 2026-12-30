#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""A Nostr relay as small as the meeting place needs it, for tests/outside.py.

Usage: tests/nostr.py ADDRESS CERTIFICATE KEY LOG
As strict as a real one: it checks number and signature of every event (NIP-01, BIP 340), takes only
the kinds which are never stored and of the last minute, and hands them to whoever waits. The log gets
a line of JSON for each event and each question, as the operator would see it.
"""

import base64
import hashlib
import json
import socketserver
import ssl
import sys
import threading
import time

P = 2**256 - 2**32 - 977
N = 0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEBAAEDCE6AF48A03BBFD25E8CD0364141
G = (0x79BE667EF9DCBBAC55A06295CE870B07029BFCDB2DCE28D959F2815B16F81798,
     0x483ADA7726A3C4655DA4FBFC0E1108A8FD17B448A68554199C47D08FFB10D4B8)


def add(a, b):
    if a is None or b is None:
        return a or b
    if a[0] == b[0] and a[1] != b[1]:
        return None
    slope = (3 * a[0] * a[0] * pow(2 * a[1], -1, P) if a == b else (b[1] - a[1]) * pow(b[0] - a[0], -1, P)) % P
    x = (slope * slope - a[0] - b[0]) % P
    return x, (slope * (a[0] - x) - a[1]) % P


def times(point, n):
    result = None
    while n:
        if n & 1:
            result = add(result, point)
        point, n = add(point, point), n >> 1
    return result


def signed(message, key, signature):
    """BIP 340, “Verification”."""
    x, r, s = int.from_bytes(key), int.from_bytes(signature[:32]), int.from_bytes(signature[32:])
    y = pow((pow(x, 3, P) + 7) % P, (P + 1) // 4, P)
    if x >= P or r >= P or s >= N or y * y % P != (pow(x, 3, P) + 7) % P:
        return False
    tag = hashlib.sha256(b"BIP0340/challenge").digest()
    e = int.from_bytes(hashlib.sha256(tag + tag + signature[:32] + key + message).digest()) % N
    point = add(times(G, s), times((x, y if y % 2 == 0 else P - y), N - e))
    return point is not None and point[1] % 2 == 0 and point[0] == r


def wrong(event):
    """Why a relay would refuse this event, or None."""
    text = json.dumps([0, event["pubkey"], event["created_at"], event["kind"], event["tags"], event["content"]],
                      separators=(",", ":"), ensure_ascii=False)
    number = hashlib.sha256(text.encode()).digest()
    if number.hex() != event["id"]:
        return "invalid: id"
    if not signed(number, bytes.fromhex(event["pubkey"]), bytes.fromhex(event["sig"])):
        return "invalid: signature"
    if not 20000 <= event["kind"] < 30000:
        return "blocked: kind"
    return None if abs(time.time() - event["created_at"]) < 60 else "invalid: created_at"


class Relay(socketserver.ThreadingTCPServer):
    allow_reuse_address = daemon_threads = True
    lock = threading.Lock()

    def __init__(self, address, tls, log):
        super().__init__((address, 443), Guest)
        self.tls, self.log, self.waiting = tls, log, []

    def handle_error(self, request, client_address):
        print(f"nostr.py: {client_address[0]}: {sys.exception()}", file=sys.stderr)

    def note(self, **what):
        with self.lock:
            self.log.write(json.dumps({"at": time.time(), **what}) + "\n")
            self.log.flush()


class Guest(socketserver.StreamRequestHandler):
    def setup(self):
        self.request = self.server.tls.wrap_socket(self.request, server_side=True)
        super().setup()

    def send(self, message):
        data = json.dumps(message).encode()
        head = bytes([0x81, len(data)]) if len(data) < 126 else b"\x81\x7e" + len(data).to_bytes(2)
        with self.server.lock:
            self.wfile.write(head + data)

    def messages(self):
        while head := self.rfile.read(2):
            length = head[1] & 127
            if length == 126:
                length = int.from_bytes(self.rfile.read(2))
            mask = self.rfile.read(4)
            data = bytes(b ^ mask[i % 4] for i, b in enumerate(self.rfile.read(length)))
            if head[0] & 15 == 8:
                return
            if head[0] & 15 == 1:
                yield json.loads(data)

    def handle(self):
        self.rfile.readline()
        headers = {}
        while line := self.rfile.readline().strip().decode():
            name, _, value = line.partition(":")
            headers[name.lower()] = value.strip()
        proof = hashlib.sha1(headers["sec-websocket-key"].encode() + b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest()
        self.wfile.write(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                         b"Sec-WebSocket-Accept: " + base64.b64encode(proof) + b"\r\n\r\n")
        relay, own = self.server, []
        relay.note(host=headers["host"], came=True, who=self.client_address[0])
        self.send(["AUTH", "nobody has to answer this"])
        try:
            for message in self.messages():
                if message[0] == "REQ":
                    relay.note(host=headers["host"], asks=message[2], who=self.client_address[0])
                    own.append((self, message[1], message[2]))
                    relay.waiting.append(own[-1])
                    self.send(["EOSE", message[1]])
                elif message[0] == "EVENT":
                    event = message[1]
                    refused = wrong(event)
                    relay.note(host=headers["host"], event=event, who=self.client_address[0], refused=refused)
                    self.send(["OK", event["id"], refused is None, refused or ""])
                    names = {tag[1] for tag in event["tags"] if tag[0] == "x"}
                    for other, name, wanted in list(relay.waiting) if refused is None else []:
                        if event["kind"] in wanted["kinds"] and names & set(wanted["#x"]):
                            other.send(["EVENT", name, event])
        finally:
            for one in own:
                relay.waiting.remove(one)
            relay.note(host=headers["host"], left=True, who=self.client_address[0])


def main():
    if len(sys.argv) != 5:
        sys.exit("Usage: tests/nostr.py ADDRESS CERTIFICATE KEY LOG")
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain(sys.argv[2], sys.argv[3])
    with open(sys.argv[4], "a", encoding="utf-8") as log:
        Relay(sys.argv[1], tls, log).serve_forever()


if __name__ == "__main__":
    main()
