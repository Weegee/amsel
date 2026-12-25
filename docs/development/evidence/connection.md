# Lean private 1:1 WebRTC calls by link as a FaceTime replacement

Frage: Goal: a very lean private app for one-to-one video and audio calls between people, as a personal replacement for FaceTime. The caller runs a native or web app on Android (GrapheneOS, Pixel 8 Pro) or Linux (Arch/CachyOS, KDE Plasma, Wayland), creates a link and sends it by any messenger; the other person opens the link in the browser without account or installation, often Safari on an iPhone (iOS 26 or 27), also Chrome on Android and Windows. Media should flow directly peer to peer, without an intermediate media server. State of late 2026; prefer official docs, RFCs, WebKit and Chromium trackers, measurements. 1. What does WebRTC need besides the two peers: signaling, STUN, TURN. How can signaling be done with no own server or a minimal one: offer in the link's fragment plus answer path, Nostr or MQTT or BitTorrent relays (for example Trystero), a tiny WebSocket relay on a home server or a serverless edge worker, WHIP/WHEP style. Compare by reliability, privacy, and whether one link can work without sending something back. 2. How often do direct connections fail without TURN (published rates, mobile carrier CGNAT, IPv6, Germany), and what is the leanest fallback: own coturn or eturnal or a Rust TURN on a home server or small VPS, cost and bandwidth of a relayed HD call, public STUN servers. 3. Safari on iPhone as the guest: which codecs WebRTC supports (H.264, HEVC, VP9, AV1) with hardware encode and decode per iPhone generation, getUserMedia limits (resolution, 60 fps, camera switching), behaviour when the screen locks or the app goes to the background, audio routing, picture in picture, known open WebKit bugs, permission prompts. 4. Incoming calls: how the owner can be rung on Android (GrapheneOS without Google services: UnifiedPush, foreground service, ConnectionService or Core-Telecom, full-screen intent) and on Linux, and how an iPhone web page could be rung (web push needs a Home Screen app). 5. Moving a running call from phone to PC and back: ICE restart, joining with a second device and replaceTrack or a short three-peer overlap, how other products do it, expected interruption. 6. End-to-end security of such a link call: DTLS-SRTP fingerprints in the signaling, secrets in the URL fragment, short authentication strings, IP address exposure to the other side, link expiry and reuse.
Stand: 2026-12-25 19:07 (luna), Tiefe deep, 3,51 USD API-Gegenwert, 5 min 40 s

## Kurzantwort

Yes, this is feasible: use a link whose URL fragment holds a room ID and secret, a tiny WebSocket relay that exchanges the encrypted offer and answer live, direct DTLS-SRTP media, and a small TURN server as fallback (inferred). A link containing only an offer cannot complete a call without a return path [1][2]; a true one-way link needs a publicly reachable native listener and is documented only for data channels [64][65]. Test Safari backgrounding, screen lock and device handover on a real iPhone first, because the sources leave these largely open (inferred).

## Ergebnisse

### Point 1: Signaling, STUN, TURN

ICE uses STUN to learn public addresses and run checks, and TURN to provide relayed addresses [2]. Transport of offer and answer is left to the application [1]. The caller must install the guest's answer, which carries ICE credentials and a DTLS fingerprint that do not exist before the guest's browser creates them [1][2] (inferred).

| Option | Reliability | Privacy | One link, nothing sent back? |
|---|---|---|---|
| Offer in fragment, manual answer | Poor: reported to time out within seconds [3] | No signaling relay (inferred) | No [1] |
| Trystero over Nostr, MQTT or BitTorrent | Uses 5, 4 or 3 relays by default, so one failure is tolerable [4]; no measurements found | SDP is AES-256-GCM encrypted before reaching a relay [9] | One link for the user; the answer returns automatically (inferred) |
| Own WebSocket relay | Under your control, but depends on your host (inferred) | No third-party relay (inferred) | Same (inferred) |
| Cloudflare Durable Object | Managed; the free 100,000 requests per day are ample for two people [5] (inferred) | Cloudflare is in the path; encrypt the payload (inferred) | Same (inferred) |
| WHIP style | Needs a reachable HTTP endpoint [72] | Depends on the endpoint (inferred) | No: the answer returns in the 201 response [72] |
| WebRTC Direct style | Needs a publicly reachable listener [64] | No signaling relay; the link carries IP, port and fingerprint [64] (inferred) | **Yes**, documented for data channels only [64][65] |

- **WHIP:** It is designed for one-way ingestion into a media server, so only its request/response pattern is reusable [6] (inferred).
- **Trystero self-hosting:** Its relay package needs Node 22 or later and TLS in production [4].
- **One-way variant:** The browser writes the remote answer itself from data in the link. Version 2 leaves the local ICE credentials untouched [65], which avoids Chromium's announced rejection of modified credentials [66]. Home IPv6 gateways with stateful filtering normally block unsolicited inbound traffic, so a pinhole is needed [69] (inferred). An October 2026 project using this scheme had not been tried on a real iPhone [68].

Create the offer when the guest opens the page, not when the link is made (inferred).

### Point 2: Direct connection failures and fallback

**Published rates**
- callstats.io found that 22% of conferences needed TURN and about 9% needed TCP (2015–2016) [14]. The data is old, comes from one vendor and counts conferences, not one-to-one calls [14].
- A libp2p study measured 70% ± 7.1% success for the hole-punching stage [15][87]. This is not WebRTC, and the rate is conditional on earlier stages succeeding [15][87].
- About 40% of CGNAT deployments used mapping that hinders hole punching, according to a 2016 study [15].

**Germany**
- IPv6 adoption is 65%, so you cannot assume both ends have it [17].
- An O2 customer's mobile router had only a private CGNAT address in July 2026; a public IPv4 cost a one-off €49.99 [88].
- Telekom mobile gave IPv6 plus a private IPv4 address on its older APN in 2020 [16].

As a planning assumption, expect about one call in five to need a relay (inferred).

**Fallback options**

| Option | Cost and effort | Notes |
|---|---|---|
| eturnal on a small VPS | From €5.99 per month excl. VAT, with at least 20 TB of traffic in the EU [25] | Built-in STUN; TLS on 443 must be configured [21] |
| coturn on the same VPS | Same | Actively maintained [19]; several advisories in July and August 2026, some high severity, so patch promptly [18] |
| turn-rs (Rust) | Same | The newest releases are 5.0.0 alphas with large protocol changes [22] |
| Cloudflare TURN | 1,000 GB per month free, then $0.05 per GB [24] | TLS on 5349 or 443 [23] |
| Home server | No VPS rental (inferred) | Probably unreachable over IPv4 behind CGNAT (inferred) |

- **Bandwidth:** H.264 webcam targets are 1.25 Mbps for 720p30 and 2.70 Mbps for 1080p30 [26]. A relay therefore sends about 1.1–2.4 GB per call-hour, and 1,000 GB covers roughly 400 hours or more [24][26] (inferred).
- **Dual stack:** TURN can bridge IPv4 and IPv6 peers and accept clients over TCP where UDP is blocked [27] (inferred).
- **Public STUN:** Cloudflare (stun.cloudflare.com:3478) [23] and stunserver2025.stunprotocol.org:3478 [28] are available. Your own eturnal makes them unnecessary [21] (inferred).

### Point 3: Safari on iPhone as guest

**Codecs**

| Codec | What is established |
|---|---|
| H.264 | Listed for playback and recording on iPhone 15 (A16) and 17 Pro (A19 Pro) [31][32]; the safest default (inferred) |
| HEVC | WebRTC support since Safari 18.0 [29]; gated by a platform check [76] |
| VP9 | Profile 0 and hardware decoding are gated by platform checks [76]; support per chip is unknown |
| AV1 | Not in iPhone 15's playback list [32]. Hardware decoding on iPhone 15 Pro was fixed in Safari 18.0 [29]. Playback only is listed for iPhone 17, 17 Pro and 18 Pro [31][77][78]. Safari 27.3 added a software fallback [30] |

Apple's lists describe playback and recording, not the WebRTC path. No evidence of hardware AV1 encoding was found [31][77][78] (inferred).

**Camera**
- WebKit clamps the requested frame rate to the format's range and maps front and back cameras to the user and environment facing modes [86].
- An open bug reports a 60 fps cap, and another reports an iPhone 17 Pro page crash at 3024x2268 [37]. Start with 720p30 and treat 1080p or 60 fps as optional (inferred).
- Older guidance says a second getUserMedia call for the same media type mutes the earlier track, so retest camera switching [93].

**Background and lock**
- A third-party test on Safari 26.0.1 found the camera muted while the page is hidden and unmuted on return [35]. WebKit's code also updates capture on visibility changes [79].
- A WebKit engineer said in 2020 that a page capturing the microphone is not suspended in the background, but that a phone call mutes the track [81].
- Safari 27.0 keeps the audio session active while the microphone is live [34].
- Screen lock and picture in picture during a call remain unconfirmed.

**Audio routing**
- Safari 26.0 added speaker selection on iOS [33][83].
- Safari 27.3 fixed setSinkId() reporting success without switching output [30].
- Open bugs concern Bluetooth not connecting after joining, calls not recovering after Siri with Bluetooth headphones, and a microphone track ending mid-session [37].

**Permissions and versions**
- For Home Screen apps, a WebKit engineer described the intent as no repeat prompt for 24 hours while capture is ongoing [85]. Hash-only navigation resetting permission was the subject of that bug, so do not change the fragment during a call [85] (inferred).
- Starting audio needs a user gesture according to older guidance, so use a "Join" button [93] (inferred).
- Prefer iOS 27.3 (inferred). Safari 27.0 fixed relay-only ICE gathering [34], 27.2 fixed persistent microphone failures after an audio service reset [84], and 27.3 fixed rejection of TURN URLs with ?transport=tcp [30].

### Point 4: Ringing

**GrapheneOS**
1. *Wake:* ntfy holds a foreground service with a persistent notification and claims delivery in Doze; its F-Droid build does this without Firebase [38]. It can act as a UnifiedPush distributor [38]. The specification requires raising your app to foreground importance for 5 seconds, enough to start a foreground service [39]. An own listener needs a battery-optimization exemption instead [40][41] (inferred).
2. *Register:* Core-Telecom provides call registration, answer/reject control and audio routing, using foreground service types on Android 14 and later [43].
3. *Show:* Post a CallStyle notification within 5 seconds [43]. Add a full-screen intent and check canUseFullScreenIntent(); a sideloaded app should keep the install-time grant [45] (inferred).
4. *Answer:* Start microphone and camera from the notification interaction, because background starts are generally blocked [40]. Android 17 also restricts background audio, but services started by the Telecom library get the needed access [46].

**Linux/Plasma**
- Run a background listener that sends a critical notification with actions and category call.incoming [47] (inferred).
- Plasma's hint parser does not read sound hints, so loop the ringtone in the app [48] (inferred).
- Plasma has a user setting to show critical notifications during Do Not Disturb [49].
- Use the activation token from the click to raise the window, but do not rely on receiving one [47].

**iPhone web page**
- Web push requires a Home Screen web app (iOS 16.4+), permission requested from a tap, and a visible notification for every push [51].
- Declarative Web Push can open the call link when tapped [52] (inferred).
- The system call screen is documented for native apps through PushKit and CallKit [91] (inferred). For a guest without installation, a messenger message is the ring (inferred).

### Point 5: Handover between phone and PC

- **ICE restart** renews the network path and by default needs no new DTLS association [53]. Use it for Wi-Fi to mobile changes, not for changing devices (inferred).
- **replaceTrack** swaps what an existing sender transmits, so it cannot move the call to another device [54] (inferred). It suits camera or screen switching (inferred).
- **Overlap** is the best fit for changing devices (inferred, untested):
  1. The second device joins with owner authentication.
  2. The guest opens a second peer connection and reuses its local tracks.
  3. The guest swaps video and audio once a frame renders.
  4. The old connection closes.

| Product | Method |
|---|---|
| FaceTime | Switch control on the target device; needs Handoff [58] |
| Google Meet | "Switch here" drops the old device; "Join here too" keeps both [59] |
| Teams | "Transfer to this device"; one transfer per call [60] |
| Zoom | "Switch"; the old device disconnects automatically [61] |
| WhatsApp | Call Transfer, described for group calls [62] |

**Interruption:** No measurements were found. A new connection needs 4 round trips before media [56], or about 400 ms at 100 ms round-trip time, plus signaling, candidate gathering and the first frame (inferred). Overlap should hide most of this (inferred). One user reported several seconds of audio loss when a laptop switched network bands [57].

### Point 6: Security design

- **Media:** DTLS-SRTP is mandatory for every media channel [73]. Someone on the signaling path who can alter fingerprints can still intercept the media [7].
- **Fragment secret:** Browsers do not send the fragment to the web server [74]. Derive a key from it to encrypt and authenticate offer and answer (inferred). Page scripts and anyone holding the full link, including the messenger, can read it [74] (inferred).
- **Short authentication string:** Comparing one derived from both fingerprints can expose a tampering relay (inferred). It does not practically solve a compromised server that delivers the call code [8]. Host the guest page yourself, keep it static and avoid third-party scripts (inferred).
- **IP exposure:** Direct calls reveal each side's IP address [10]. mDNS candidates hide only local addresses [11]. Delay ICE until the owner accepts, and offer a relay-only mode for untrusted guests [10] (inferred).
- **Expiry and reuse:** Signal's links are reusable [75], with creator approval by default [12]. Here, use a fresh secret per call, short expiry, a two-party limit and owner approval for each join (inferred).

### Recommended lean architecture (inferred)

1. **One small EU VPS** with IPv4 and IPv6 hosts the static guest page, a WebSocket relay and eturnal. The third-party alternative is a Durable Object plus Cloudflare TURN.
2. **Link:** the fragment holds a random room ID and secret; the relay sees only ciphertext and stores nothing after expiry.
3. **Owner clients:** a small native Android app for reliable ringing, and a web client with a small notifier on Linux.
4. **Media:** H.264 at 720p30 first, direct when possible, with TURN over UDP and then TLS on 443.
5. **Handover:** a second authenticated connection with a short overlap.
6. **Later experiment:** the WebRTC Direct style link, once audio and video work on a real iPhone.

## Abdeckung

1. What does WebRTC need besides the two peers (signaling, STUN, TURN), and how can signaling for a one-to-one browser call be done with no own server or a minima…: teilweise belegt [1][2][3][4][5][6][9][64][65][66][67][68][69][70][71][72], es fehlt: Audio/video over a browser-synthesized answer: the libp2p spec and the droplet PR show data channels only, and I found no test with media tracks, though my searches did not target this specifically.; The current default enforcement of ufrag/pwd munging in shipping Chromium and any WebKit/Safari restriction: two searches and the roadmap page gave no milestone; this matters little if the v2 no-munging variant is used.; STUN and TURN roles and a reliability and privacy comparison of Nostr, MQTT and BitTorrent relays were not established from fetched pages; not checked: STUN discovers public addresses, TURN relays when direct paths fail, and public relays give no availability guarantee.; not checked: whether RFC 7675 consent freshness lets an ICE-lite media sender work without its own consent checks, which a media prototype must settle.
2. How often do direct WebRTC peer-to-peer connections fail without TURN (published rates, mobile carrier CGNAT, IPv6, Germany), and what is the leanest fallback…: teilweise belegt [14][15][16][17][18][19][20][21][22][23][24][25][26][27][28][87][88][89][90], es fehlt: No direct-connection failure rate for WebRTC in Germany, on mobile CGNAT or over IPv6 was found; the ProbeLab page gives only an overall libp2p figure.; NAT mapping behaviour (endpoint-dependent or not) for Vodafone, O2, 1&1, Telekom and German cable providers was not confirmed; two searches returned mostly forum posts.; Measured CPU and memory use of coturn, eturnal and Rust TURN servers is still missing; one search and the turn-rs README gave none, and eturnal was not checked.; Not checked: Google's public STUN server logging and privacy terms; any STUN operator can see the client's public IP.
3. How does Safari on iPhone (iOS 26 and 27) behave as the guest in a WebRTC call: supported codecs (H.264, HEVC, VP9, AV1) with hardware encode and decode per iP…: teilweise belegt [29][30][31][32][33][34][35][36][37][76][77][78][79][80][81][82][83][84][85][86], es fehlt: The actual send and receive codec list on iOS 26/27 (including H.264 and VP8, and which codecs are offered only with hardware) is unconfirmed: one search found no published iPhone getCapabilities() results, and the provider file read does not show the H.264 or VP8 logic.; Hardware VP9 and AV1 decode for A15 to A18 chips and hardware encode per generation are not established: only the A19 and A20 Pro spec pages were read, and a search returned only unfetched or indirect hits.; WebKit's hardware H.264/HEVC encoding in WebRTC and its resolution and frame-rate limits are unknown: the guessed RTCVideoEncoderH264.mm path returned 404 and no second attempt was made.; getUserMedia maximum resolution, 60 fps availability and camera-switching limits per iPhone were not found; only the generic preset and clamping code was read.
4. How can incoming calls ring the owner on Android (GrapheneOS on Pixel 8 Pro without Google services: UnifiedPush, foreground service, ConnectionService or Core…: teilweise belegt [38][39][40][41][42][43][44][45][46][47][48][49][50][51][52][91][92], es fehlt: No measured comparison of UnifiedPush/ntfy and an own foreground service on GrapheneOS under Doze; the GrapheneOS thread page did not load its posts.; Whether iOS 26/27 web push allows a custom or repeating sound is unresolved: the Apple forum thread returned 429 and the Safari 27.3 post does not mention it (earlier 27.x posts were not read).
5. How can a running one-to-one WebRTC call be moved from phone to PC and back: ICE restart, joining with a second device and replaceTrack or a short three-peer o…: teilweise belegt [53][54][55][56][57][58][59][60][61][62][63][93], es fehlt: No measured interruption for ICE restart, new peer connection setup or overlapping handover; one new search found only estimates.; Current Safari iPhone limits for two simultaneous peer connections and for swapping remote streams were not found; the webrtchacks guide does not address them and is old.; Signal, Telegram and Element Call device switching remain unconfirmed; a Signal search returned nothing relevant, and Telegram and Element Call were not searched.
6. How is a link-based WebRTC call secured end to end: DTLS-SRTP fingerprints in the signaling, secrets in the URL fragment, short authentication strings, IP addr…: belegt [7][8][9][10][11][12][13][64][73][74][75]

## Widersprüche

- Cloudflare's TURN page as read shows only the $0.05 per GB price [23], while its pricing page says the first 1,000 GB per month is free and shared by SFU and TURN [24]; the pricing page is the more specific source.
- An older guide (2018, updated 2019) says Safari has no setSinkId() [93], while WebKit reports speaker selection on iOS since Safari 26.0 [33]; the WebKit source is newer and official.
- The libp2p specification names the Chromium field trial WebRTC-NoSdpMangleUfrag [64], while the libwebrtc roadmap names WebRTC-NoSdpMangleReject [67].
- RFC 9725 calls Trickle ICE and ICE restart RECOMMENDED in one section and OPTIONAL in another [72].
- RFC 8827 requires an out-of-band verification mechanism such as fingerprint or SAS comparison [73], while RFC 8826 says a SAS is no practical solution against a compromised calling service [8]; the two address different attackers.
- Safari 18.0 notes mention hardware AV1 decoding on iPhone 15 Pro [29], while a bug reporter cited for Safari 27.0 places it at A18 and later [34]; the release note itself ranks higher.

## Lücken und nicht Geprüftes

- Point 1 (partly covered): Audio and video over a browser-written answer are unproven, because the sources show data channels only and the searches did not target media tracks specifically.
- Point 1: Whether consent freshness (RFC 7675) allows an ICE-lite media sender without its own consent checks was not checked.
- Point 1: Current enforcement of the credential-modification ban in shipping Chromium, and any Safari equivalent, is unknown because two searches and the roadmap page gave no milestone.
- Point 1: No measured reliability or privacy comparison of Nostr, MQTT and BitTorrent relays was found, so the ranking is judgement; relays probably also see IP addresses and connection times, which was not checked.
- Point 1: How long an offer stored in a link stays usable has no direct source.
- Point 2 (partly covered): No WebRTC failure rate for Germany, mobile CGNAT or IPv6 was found; the libp2p study gives only an overall figure.
- Point 2: NAT mapping behaviour at Telekom, Vodafone, O2, 1&1 and German cable providers is unconfirmed, because two searches returned mostly forum posts.
- Point 2: Measured CPU and memory use of coturn, eturnal and Rust TURN servers is missing; one search and the turn-rs README gave none, and eturnal was not checked.
- Point 2: Logging and privacy terms of Google's public STUN server were not checked; any STUN operator can see the client's public IP address.
- Point 3 (partly covered): The actual send and receive codec list on iOS 26/27, including H.264 and VP8, is unconfirmed because no published iPhone getCapabilities() results were found.
- Point 3: Hardware VP9 and AV1 decoding for A15 to A18 and hardware encoding per generation are not established, because few spec pages were read and they do not describe WebRTC.
- Point 3: WebKit's limits for hardware H.264 and HEVC encoding in WebRTC are unknown because the guessed source file was not found and no second attempt was made.

## Quellen

1. RFC 9429: JavaScript Session Establishment Protocol (JSEP), obsoletes RFC 8829: https://www.rfc-editor.org/rfc/rfc9429.html (Stand 2024-04; abgerufen 2026-12-25)
2. RFC 8445: Interactive Connectivity Establishment (ICE): https://www.rfc-editor.org/rfc/rfc8445.html (ohne Datum; abgerufen 2026-12-25)
3. w3c/webrtc-pc issue 2945: https://api.github.com/repos/w3c/webrtc-pc/issues/2945 (Stand 2024-02-27; abgerufen 2026-12-25)
4. Trystero docs: signaling.md: https://raw.githubusercontent.com/dmotz/trystero/main/docs/signaling.md (ohne Datum; abgerufen 2026-12-25)
5. Cloudflare Durable Objects: Pricing: https://developers.cloudflare.com/durable-objects/platform/pricing/ (Stand 2026-12-23; abgerufen 2026-12-25)
6. RFC 9725: WebRTC-HTTP Ingestion Protocol (WHIP): https://www.rfc-editor.org/rfc/rfc9725.html (Stand 2025-03; abgerufen 2026-12-25)
7. RFC 5763: Framework for Establishing SRTP Security Using DTLS: https://www.rfc-editor.org/rfc/rfc5763.html (ohne Datum; abgerufen 2026-12-25)
8. RFC 8826: Security Considerations for WebRTC: https://www.rfc-editor.org/rfc/rfc8826.html (Stand 2021-01; abgerufen 2026-12-25)
9. Trystero README: https://raw.githubusercontent.com/dmotz/trystero/HEAD/README.md (ohne Datum; abgerufen 2026-12-25)
10. RFC 8827: WebRTC Security Architecture: https://www.rfc-editor.org/rfc/rfc8827.html (Stand 2021-01; abgerufen 2026-12-25)
11. Using Multicast DNS to protect privacy when exposing ICE candidates: https://datatracker.ietf.org/doc/html/draft-ietf-mmusic-mdns-ice-candidates (Stand 2021-12-05; abgerufen 2026-12-25)
12. Improving Private Signal Calls: Call Links & More: https://signal.org/blog/call-links/ (Stand 2024-11-11; abgerufen 2026-12-25)
13. Jitsi Security: https://jitsi.org/security/ (ohne Datum; abgerufen 2026-12-25)
14. WebRTC usage stats (callstats.io on webrtcHacks): https://webrtchacks.com/usage-stats/ (Stand 2016-04-08; abgerufen 2026-12-25)
15. Challenging Tribal Knowledge: Large Scale Measurement Campaign on Decentralized NAT Traversal: https://arxiv.org/html/2510.27500v1 (Stand 2025-10-31; abgerufen 2026-12-25)
16. Telekom: mobiler IPv6-Zugang wird ausgerollt: https://www.iphone-ticker.de/telekom-jeder-5-store-schliesst-mobiler-ipv6-zugang-wird-ausgerollt-152754/ (Stand 2020-01-29; abgerufen 2026-12-25)
17. Internet Society Pulse: Germany: https://pulse.internetsociety.org/en/reports/DE/ (Stand 2026; abgerufen 2026-12-25)
18. coturn security advisories (GitHub API): https://api.github.com/repos/coturn/coturn/security-advisories?per_page=10 (Stand 2026-08-05; abgerufen 2026-12-25)
19. coturn releases (GitHub API): https://api.github.com/repos/coturn/coturn/releases?per_page=3 (Stand 2026-11-19; abgerufen 2026-12-25)
20. eturnal releases (GitHub API): https://api.github.com/repos/processone/eturnal/releases?per_page=3 (Stand 2026-09-17; abgerufen 2026-12-25)
21. eturnal documentation: https://eturnal.net/documentation/ (ohne Datum; abgerufen 2026-12-25)
22. turn-rs releases (GitHub API): https://api.github.com/repos/mycrl/turn-rs/releases?per_page=3 (Stand 2026-12-17; abgerufen 2026-12-25)
23. Cloudflare Realtime TURN: https://developers.cloudflare.com/realtime/turn/ (Stand 2026-09-25; abgerufen 2026-12-25)
24. Cloudflare Realtime SFU pricing: https://developers.cloudflare.com/realtime/sfu/pricing/ (Stand 2026-09-22; abgerufen 2026-12-25)
25. Hetzner Cloud Cost-Optimized: https://www.hetzner.com/cloud/cost-optimized (ohne Datum; abgerufen 2026-12-25)
26. Bitrate Guide for WebRTC Video: https://livekit.com/webrtc/bitrate-guide (ohne Datum; abgerufen 2026-12-25)
27. RFC 8656: TURN: https://www.rfc-editor.org/rfc/rfc8656.html (Stand 2020-02; abgerufen 2026-12-25)
28. STUNTMAN (stunprotocol.org): https://www.stunprotocol.org/ (ohne Datum; abgerufen 2026-12-25)
29. Safari 18 Release Notes: https://developer.apple.com/documentation/safari-release-notes/safari-18-release-notes.md (Stand 2024-09-16; abgerufen 2026-12-25)
30. Safari 27.3 Release Notes: https://developer.apple.com/documentation/safari-release-notes/safari-27_3-release-notes.md (Stand 2026-12-14; abgerufen 2026-12-25)
31. iPhone 17 Pro - Tech Specs: https://support.apple.com/en-us/125090 (ohne Datum; abgerufen 2026-12-25)
32. iPhone 15 - Tech Specs: https://support.apple.com/en-us/111831 (ohne Datum; abgerufen 2026-12-25)
33. WebKit Features in Safari 26.0: https://webkit.org/blog/17333/webkit-features-in-safari-26-0/ (Stand 2025-09-15; abgerufen 2026-12-25)
34. Safari 27 Release Notes: https://developer.apple.com/tutorials/data/documentation/safari-release-notes/safari-27-release-notes.md (Stand 2026-09-14; abgerufen 2026-12-25)
35. Video SDK on iOS Safari: Why the Camera Goes Black Without an Error: https://www.samvyo.com/blog/video-sdk-on-ios-safari-why-the-camera-goes-black-without-an-error (Stand 2026-10; abgerufen 2026-12-25)
36. Bug 319706 - getUserMedia audio permanently fails with NotAllowedError after audiomxd reset on iOS 26: https://bugs.webkit.org/show_bug.cgi?id=319706 (Stand 2026-09-08; abgerufen 2026-12-25)
37. WebKit Bugzilla: open WebRTC bugs matching iOS: https://bugs.webkit.org/rest/bug?component=WebRTC&resolution=---&quicksearch=iOS&chfieldfrom=2025-09-01&include_fields=id,summary,status,creation_time,last_change_time&limit=60 (Stand 2026-12-25; abgerufen 2026-12-25)
38. ntfy docs: Subscribe from your phone: https://docs.ntfy.sh/subscribe/phone/ (ohne Datum; abgerufen 2026-12-25)
39. UnifiedPush Android specification: https://unifiedpush.org/developers/spec/android/ (ohne Datum; abgerufen 2026-12-25)
40. Restrictions on starting a foreground service from the background: https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start (ohne Datum; abgerufen 2026-12-25)
41. Platform power management (AOSP): https://source.android.com/docs/core/power/platform_mgmt (ohne Datum; abgerufen 2026-12-25)
42. Foreground service types: https://developer.android.com/develop/background-work/services/fgs/service-types (ohne Datum; abgerufen 2026-12-25)
43. Core-Telecom: https://developer.android.com/develop/connectivity/telecom/voip-app/telecom (ohne Datum; abgerufen 2026-12-25)
44. Call style notifications: https://developer.android.com/develop/ui/views/notifications/call-style (ohne Datum; abgerufen 2026-12-25)
45. Full-screen intent limits (AOSP): https://source.android.com/docs/core/permissions/fsi-limits (ohne Datum; abgerufen 2026-12-25)
46. Background audio hardening: https://developer.android.com/about/versions/17/changes/bg-audio (ohne Datum; abgerufen 2026-12-25)
47. Desktop Notifications Specification: https://specifications.freedesktop.org/notification/latest-single/ (ohne Datum; abgerufen 2026-12-25)
48. plasma-workspace libnotificationmanager/notification.cpp: https://raw.githubusercontent.com/KDE/plasma-workspace/HEAD/libnotificationmanager/notification.cpp (ohne Datum; abgerufen 2026-12-25)
49. KDE docs: System Notification Settings: https://docs.kde.org/stable_kf6/en/plasma-workspace/kcontrol/notifications/ (ohne Datum; abgerufen 2026-12-25)
50. XDG Desktop Portal: Notification: https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Notification.html (ohne Datum; abgerufen 2026-12-25)
51. Sending web push notifications in web apps and browsers: https://developer.apple.com/tutorials/data/documentation/usernotifications/sending-web-push-notifications-in-web-apps-and-browsers.json (ohne Datum; abgerufen 2026-12-25)
52. Meet Declarative Web Push: https://webkit.org/blog/16535/meet-declarative-web-push/ (Stand 2025-03-27; abgerufen 2026-12-25)
53. RFC 8842: SDP Offer/Answer Considerations for DTLS and TLS: https://www.rfc-editor.org/rfc/rfc8842.txt (ohne Datum; abgerufen 2026-12-25)
54. WebRTC: Real-Time Communication in Browsers: https://www.w3.org/TR/webrtc/ (ohne Datum; abgerufen 2026-12-25)
55. RTCRtpSender: replaceTrack() method: https://developer.mozilla.org/en-US/docs/Web/API/RTCRtpSender/replaceTrack (Stand 2024-07-04; abgerufen 2026-12-25)
56. Internet-Draft: WARP (draft-uberti-tsvwg-warp-00): https://www.ietf.org/archive/id/draft-uberti-tsvwg-warp-00.txt (Stand 2026-07; abgerufen 2026-12-25)
57. public-webrtc-logs, July 2025, message 0064: https://lists.w3.org/Archives/Public/public-webrtc-logs/2025Jul/0064.html (Stand 2025-07-17; abgerufen 2026-12-25)
58. Apple FaceTime User Guide: hand off a FaceTime call: https://support.apple.com/guide/facetime/fctmc88feb83/mac (ohne Datum; abgerufen 2026-12-25)
59. Transfer a meeting between devices - Google Meet Help: https://support.google.com/meet/answer/14762432 (ohne Datum; abgerufen 2026-12-25)
60. Join a Microsoft Teams call on a second device: https://support.microsoft.com/en-us/office/join-a-microsoft-teams-call-on-a-second-device-42ceae44-a470-4c93-9496-f1905c000d82 (ohne Datum; abgerufen 2026-12-25)
61. Transferring meetings and webinars between devices: https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0062024 (ohne Datum; abgerufen 2026-12-25)
62. WhatsApp web calling new features - 9to5Google: https://9to5google.com/2026/07/28/whatsapp-web-calling-new-features/ (Stand 2026-07-28; abgerufen 2026-12-25)
63. MSC2746: Improved Signalling for 1:1 VoIP: https://raw.githubusercontent.com/matrix-org/matrix-spec-proposals/HEAD/proposals/2746-reliable-voip.md (ohne Datum; abgerufen 2026-12-25)
64. libp2p specs: WebRTC Direct: https://github.com/libp2p/specs/blob/master/webrtc/webrtc-direct.md (Stand 2026-06-20; abgerufen 2026-12-25)
65. libp2p specs: WebRTC Direct (raw): https://raw.githubusercontent.com/libp2p/specs/HEAD/webrtc/webrtc-direct.md (Stand 2026-06-20; abgerufen 2026-12-25)
66. PSA: Modification of SDP ufrag and passwd attributes is going away: https://groups.google.com/g/discuss-webrtc/c/PIJZN5MTZF4 (Stand 2025-04-11; abgerufen 2026-12-25)
67. libwebrtc SDP munging deprecation (vendored in Firefox): https://raw.githubusercontent.com/mozilla-firefox/firefox/main/third_party/libwebrtc/g3doc/todo/sdp-munging.md (ohne Datum; abgerufen 2026-12-25)
68. droplet for iPhone, PR #83: https://github.com/Ferinmtk/droplet/pull/83 (Stand 2026-10-09; abgerufen 2026-12-25)
69. RFC 6092: Simple Security in IPv6 Residential CPE: https://www.rfc-editor.org/rfc/rfc6092 (Stand 2011-01; abgerufen 2026-12-25)
70. RFC 8445: ICE: https://www.rfc-editor.org/rfc/rfc8445 (Stand 2018-07; abgerufen 2026-12-25)
71. RFC 8863: ICE PAC: https://www.rfc-editor.org/rfc/rfc8863 (Stand 2021-01; abgerufen 2026-12-25)
72. RFC 9725: WHIP: https://www.rfc-editor.org/rfc/rfc9725 (Stand 2025-03; abgerufen 2026-12-25)
73. RFC 8827: WebRTC Security Architecture: https://www.rfc-editor.org/rfc/rfc8827 (Stand 2021-01; abgerufen 2026-12-25)
74. MDN: URI fragment: https://developer.mozilla.org/en-US/docs/Web/URI/Reference/Fragment (Stand 2026-06-22; abgerufen 2026-12-25)
75. Use Signal's new call links: https://freedom.press/digisec/blog/use-signals-new-call-links/ (Stand 2025-03-03; abgerufen 2026-12-25)
76. LibWebRTCProviderCocoa.cpp: https://raw.githubusercontent.com/WebKit/WebKit/HEAD/Source/WebCore/platform/mediastream/libwebrtc/LibWebRTCProviderCocoa.cpp (ohne Datum; abgerufen 2026-12-25)
77. iPhone 17 - Technical Specifications: https://www.apple.com/iphone-17/specs/ (ohne Datum; abgerufen 2026-12-25)
78. iPhone 18 Pro - Technical Specifications: https://www.apple.com/iphone-18-pro/specs/ (ohne Datum; abgerufen 2026-12-25)
79. Document.cpp: https://raw.githubusercontent.com/WebKit/WebKit/HEAD/Source/WebCore/dom/Document.cpp (ohne Datum; abgerufen 2026-12-25)
80. iOS WebRTC Media Capture should not allow camera capture from background tab: https://bugs.webkit.org/show_bug.cgi?id=172200 (ohne Datum; abgerufen 2026-12-25)
81. WebKit Bug 204681: https://bugs.webkit.org/show_bug.cgi?id=204681 (Stand 2020-03-23; abgerufen 2026-12-25)
82. REGRESSION (iOS 17 Beta): Incoming and outgoing VIDEO is lost when iOS User puts browser in the background: https://bugs.webkit.org/show_bug.cgi?id=259337 (Stand 2024-03-08; abgerufen 2026-12-25)
83. Safari 26.0 Release Notes: https://developer.apple.com/tutorials/data/documentation/safari-release-notes/safari-26-release-notes.md (Stand 2025-09-15; abgerufen 2026-12-25)
84. Safari 27.2 Release Notes: https://developer.apple.com/tutorials/data/documentation/safari-release-notes/safari-27_2-release-notes.md (Stand 2026-10-26; abgerufen 2026-12-25)
85. getUserMedia recurring permissions prompts in standalone when hash changes: https://bugs.webkit.org/show_bug.cgi?id=215884 (Stand 2026-10; abgerufen 2026-12-25)
86. AVVideoCaptureSource.mm: https://raw.githubusercontent.com/WebKit/WebKit/HEAD/Source/WebCore/platform/mediastream/cocoa/AVVideoCaptureSource.mm (ohne Datum; abgerufen 2026-12-25)
87. Large Scale Measurement of NAT Traversal for the Decentralized Web: A Case Study of DCUtR in IPFS: https://probelab.io/publications/large-scale-measurement-of-nat-traversal-for-the-decentralized-web-a-case-study-of-dcutr-in-ipfs/ (Stand 2026-05; abgerufen 2026-12-25)
88. Öffentliche IPv4-Adresse beantragen (5G Router, CGNAT): https://hilfe.o2online.de/packs-optionen-ausland-18/oeffentliche-ipv4-adresse-beantragen-5g-router-cgnat-672045 (Stand 2026-07-14; abgerufen 2026-12-25)
89. Google hits 50% IPv6: https://blog.apnic.net/2026/04/28/google-hits-50-ipv6 (Stand 2026-04-28; abgerufen 2026-12-25)
90. turn-rs README: https://raw.githubusercontent.com/mycrl/turn-rs/HEAD/README.md (ohne Datum; abgerufen 2026-12-25)
91. Responding to VoIP Notifications from PushKit: https://developer.apple.com/documentation/pushkit/responding-to-voip-notifications-from-pushkit.md (ohne Datum; abgerufen 2026-12-25)
92. WebKit Features for Safari 27.3: https://webkit.org/blog/18661/webkit-features-for-safari-27-3/ (Stand 2026-12-14; abgerufen 2026-12-25)
93. Guide to WebRTC with Safari in the Wild: https://webrtchacks.com/guide-to-safari-webrtc/ (Stand 2018-09-07; abgerufen 2026-12-25)

## Methode

- Plan opus/low, 0,11 USD; Tiefe deep vorgegeben
- Recherche: 8 Rechercheure sonnet/medium, 50 Suchen, 209 Runden, 2,85 USD
- Runden: 2, davon Nachrecherche 1 (3 Rechercheure); gelesene Seiten: 121
- Prüfung opus/low, 0,16 USD: The central P1 claim that a link can never work without a return path is only inferred from the general WebRTC model, and the copy-paste timeout rests on one old issue; libp2p's WebRTC Direct design may contradict it for a reachable native caller. For P3, the requested codec matrix per iPhone generation is inferred from two spec pages, and the background camera mute rests on one vendor blog. Nachrecherchen: 2
- Bericht opus/medium, 0,39 USD
- Befunde: 115, davon 92 geprüft, 23 abgeleitet, 0 nicht geprüft; Quellen: 93
- Rohdaten: ~/.cache/claude-research/20261225-190722-goal-a-very-lean-private-app-for-one-to
