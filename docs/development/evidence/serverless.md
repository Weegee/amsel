# Serverless one-to-one video calls: native app to browser by link

Frage: Goal: a one-to-one audio and video call app where the caller creates one link in a native app (Android 16/17 on a Pixel 8 Pro, or Linux), sends it by any messenger, and the guest only opens it in a browser (Safari on iPhone with iOS 26 or 27, Chrome on Android or Windows). It must work without any intermediate server if that is technically possible, with the lowest bandwidth at the best quality. Calls are strictly one to one. State of late 2026; prefer RFCs, W3C and IETF drafts, source repositories, browser bug trackers, carrier and router documentation, measurements. 1. Connecting a browser to a native WebRTC peer with NO signaling channel at all: the libp2p "WebRTC Direct" method (address, port and certificate hash in the link, SDP munging of ufrag and password, the native side accepts unknown STUN requests). Does it work today in Safari on iOS, Chrome and Firefox, also with audio and video tracks instead of data channels, and which native stacks support it (str0m, Pion, webrtc-rs, libdatachannel, libwebrtc)? Have browsers restricted ufrag munging in 2025 or 2026? 2. When is the caller's device reachable from outside without a server: IPv6 at home behind a FRITZ!Box or similar router (firewall pinholes by PCP or UPnP IGDv2), IPv4 port mapping, DS-Lite; inbound IPv6 on German mobile networks (Telekom, Vodafone, O2) and in foreign ones; UDP through carrier firewalls. How can the app find out its own public address without a STUN server? 3. The guest page needs a secure context for camera and microphone: can it come without a server (data or blob URL, a file, a certificate for an IP address, a page served by the caller's device), or is a static host (GitHub Pages, own domain) the necessary minimum, and what does that host learn if all secrets are in the URL fragment? 4. If strictly serverless fails for some networks, which smallest helper only introduces the peers and never sees media or content (public STUN, Mainline DHT, Nostr relays, MQTT brokers, a tiny own relay)? State for each what it sees and how reliable it is. 5. Best perceived video quality at minimal bandwidth for a talking head in real time: AV1, HEVC, VP9 and H.264 hardware and software encoders at 100 to 1500 kbit/s, 540p, 720p, 1080p, published VMAF or MOS or BD-rate results for real-time presets, scalable modes, long-term references, screen content excluded; what FaceTime, WhatsApp, Signal and Google Meet use and at which rates. 6. Best voice quality at minimal bandwidth: Opus 1.5 and 1.6 (deep packet loss concealment, DRED, low-bit-rate speech enhancement, bandwidth extension), DTX, frame sizes, header overhead, what browsers including Safari support, against neural codecs; and which bandwidth estimation (GCC, L4S, SCReAM) keeps latency low.
Stand: 2026-12-25 19:10 (luna), Tiefe deep, 3,57 USD API-Gegenwert, 6 min 30 s

## Kurzantwort

A call with no signaling server is feasible only when the caller has a reachable address, in practice home IPv6 with an opened firewall port; munging-free browser-to-native connections are shown for Chrome and, in one project's test, Safari on an iPhone, but only with data channels, not audio or video [5][13][63]. Plan on a static HTTPS page (it sees the visitor's IP, not the URL fragment) plus a fallback introducer such as a tiny own relay or several Nostr relays carrying encrypted offers; mobile callers will probably need it, and some NAT pairs fail without a media relay [17][27][28][30][36] (inferred). Use AV1 with H.264 fallback at roughly 400 to 1,500 kbit/s for 540p to 720p, Opus at about 9 to 20 kbit/s in 40 to 60 ms frames, and the browser's built-in GCC; published measurements support the direction of these choices, not an exact optimum [37][50][55][58][73] (inferred).

## Ergebnisse

### Verdict by network and browser

| Caller's network | Call without any introducer |
|---|---|
| Home IPv6, firewall port opened | Feasible if the guest also has IPv6 [13][15] (inferred) |
| Home with real public IPv4 and port mapping | Feasible [11][12] (inferred) |
| DS-Lite | IPv4 only if the provider supports PCP; otherwise IPv6 only [15] |
| German consumer mobile network | Do not rely on it: forum statements say inbound IPv6 is blocked [17] |

| Guest browser | Evidence for a munging-free connection to a native peer |
|---|---|
| Chrome | Manual test with Chrome for Testing 150 succeeded with munging disabled [63] |
| Safari on iPhone | One project reports an iPhone 16 reaching an Android app over home Wi-Fi, iOS version not stated [5] |
| Firefox | The same project reports that it dials, version not stated [5] |

All of this evidence concerns data channels. No working audio or video example was found.

### Point 1: No signaling channel

- **Avoid v1.** The browser sets one string as ufrag and password and munges its local offer, which the WebRTC specification disallows [1].
- **Use v2.** The browser leaves its offer untouched and carries its own ICE password inside the server ufrag of the remote answer; the native side recovers it from the STUN username [1].
- **Browser restriction.** Chrome announced in April 2025 that ufrag and password modification is going away, without dates [2]. The libwebrtc check makes `setLocalDescription` reject such changes, behind a trial that was off by default at first [68]. In December 2026 Chromium was described as rolling the trial out [4]. No stable milestone was confirmed.
- **Authentication.** The native side cannot know the browser's certificate fingerprint, so it must disable that check and authenticate afterwards; libp2p uses a Noise handshake over a data channel [1]. Your app needs an equivalent, such as a link secret bound to the connection (inferred).
- **Audio and video.** This looks possible, because the browser writes the remote description itself and str0m can declare media without SDP [7] (inferred). Prototype it first.

| Native stack | State |
|---|---|
| str0m | Fingerprint check can be disabled, with ICE-lite and fixed credentials [6]; the listener reached by Safari uses str0m 0.25 [5]. No unknown-ufrag hook was confirmed in its source |
| Pion | Offers the needed switches [8]; go-libp2p's Pion-based mux handles unknown binding requests [66], and v0.49.0 ships v2 [61] |
| libdatachannel | Can disable the fingerprint check [10] and has an unhandled-STUN callback [67]; js-libp2p's listener uses node-datachannel [63] |
| webrtc-rs 0.13 | Has the basic switches [9]; no unknown-ufrag hook confirmed |
| libwebrtc | Not checked as a listener |

rust-libp2p's v2 server support is still an open PR [65].

### Point 2: Reachability of the caller

- **IPv6 at home.** Residential gateways are expected to drop unsolicited inbound traffic by default, while offering applications a way to request it [13]. PCP controls both IPv4 NAT and IPv6 firewalls, with the default router as server [11].
- **Router support varies.** AVM documents UPnP IGD v1 and v2 [16]. miniupnpd supports IGDv2 with IPv6 firewall control but leaves IGDv2 off by default [14]. Offer manual port-opening instructions as a fallback (inferred).
- **DS-Lite.** An IPv4-only guest cannot reach an IPv6-only caller directly [15] (inferred).
- **German mobile networks.** An O2 forum contributor says nearly all private tariffs block inbound IPv6, with a Telekom business option (APN festip.telekom) as the exception [17]. A moderator gave a similar general statement [17]. No official carrier statement or measurement was found.
- **Foreign mobile networks.** The only evidence is a 2016 blog post about one unnamed network that blocked inbound IPv6 [18].
- **Why the link alone cannot fix this.** Hole punching needs the guest's address, which a one-way link cannot return to the caller (inferred).
- **Finding the own address without STUN.** Android exposes the link's addresses through LinkProperties, including a global IPv6 address [20] (inferred). NAT-PMP returns the router's external IPv4 address, which may itself be behind another NAT [12]. AVM allows WAN information to be read over UPnP without authentication [16].
- **Android 17.** Apps targeting it need the local network permission to talk to the router [19] (inferred).

### Point 3: The guest page

A static HTTPS host is the practical minimum (inferred).

| Option | Result |
|---|---|
| `data:` or `blob:` typed or without origin | Cannot call getUserMedia [21]; Chrome also blocks links to `data:` pages [23] |
| `file:` | Potentially trustworthy in the W3C draft [22], and WebKit patched its origin check in 2021 [70]; opening one from a messenger is untested |
| Page served by the caller with an IP certificate | Let's Encrypt issues these for 160 hours [24]; validation needs port 80 or 443 reachable from the internet [25][26] (inferred) |
| GitHub Pages or own domain | Works as a normal HTTPS origin (inferred) |

- **What the host sees.** The fragment is handled only by the browser and is not sent in the request [27]. GitHub Pages logs and stores every visitor's IP address [28].
- **Remaining trust.** The host delivers the code that reads the fragment, so a compromised host could steal the secrets (inferred). An own domain with a small, auditable page limits this to infrastructure you control (inferred).

### Point 4: Smallest introducer

| Helper | What it sees | Reliability and fit |
|---|---|---|
| Public STUN | Client's public IP and port; cannot pass offers [29] (inferred) | Only an address aid; no availability figure found |
| Mainline DHT | Announcer's IP and port [32] | UDP-based, so unusable directly from a browser [32] (inferred); items may expire after 2 hours [33] |
| Nostr relays | Pubkey, timestamp, tags and content [34] (inferred) | Usable over WebSocket [34]; in late 2023 half were up over 99% of the time, but about 20% were down over 40% of the time [71] |
| Public MQTT brokers | Messages, which others may also read [35] | Test services; Mosquitto warns against relying on its broker [35] |
| Tiny own relay | Peers' public endpoints, and private ones if registered [30] | Depends on your own hosting (inferred) |

- **Recommendation.** Use a tiny own WebSocket relay, or several Nostr relays in parallel, with offers encrypted by a key from the fragment (inferred). Trystero shows this pattern: it encrypts offers with AES-256-GCM and sends no app data through relays once peers connect [36].
- **Limit.** Hole punching works only behind NATs with endpoint-independent mapping; other pairs need relaying [30]. A large libp2p study (not WebRTC) measured about 70% success for the hole-punching stage [31]. For the rest, the choice is a failed call or a TURN server that forwards encrypted media (inferred).

### Point 5: Video

**Codec choice:** AV1 where the sender encodes it in real time and the receiver decodes it, HEVC where both ends have hardware support, and H.264 as fallback [37][42] (inferred).

- **Meta calls:** AV1 needed at least 20% less bitrate than H.264 [37].
- **Mostly talking heads, 360p:** SVT-AV1 preset 9 saved up to 35% against OpenH264, by Y-PSNR [40].
- **Chrome desktop calls:** AV1 at speed 10 gave 12% better quality than VP9 at equal bandwidth [39].
- **2020 study, 1080p, 800 to 10,000 kbit/s, not conferencing:** by VMAF BD-rate, x265 superfast beat real-time libaom by 11 to 19%. VP9 trailed libaom by 9 to 13%, x264 medium by 18% and OpenH264 by 57 to 64% [72].
- **Cost on phones:** Meta's 2024 test saw about three times H.264's encoder CPU use and 5 to 6% more battery use [38].

**Device support**

- The Pixel 8 Pro's Tensor G3 has a hardware AV1 encoder, but in early 2024 no application used it [44].
- Safari reports WebRTC AV1 decoding only on A18+ and M3+ devices [43].
- Chrome 136 added WebRTC HEVC only where device and OS provide it, without software fallback; Safari had already shipped it [42].

**Starting bitrates.** These are libwebrtc's default AV1 limits, not perceptual optima [73].

| Resolution | Minimum start | Maximum |
|---|---|---|
| 360p | 256 kbit/s | 512 kbit/s |
| 540p | 384 kbit/s | 1,024 kbit/s |
| 720p | 576 kbit/s | 1,536 kbit/s |
| 1080p | 1,000 kbit/s | 3,700 kbit/s |

H.264 falls back to higher start thresholds: 500, 900 and 2,000 kbit/s for 540p, 720p and 1080p [73]. For this app, 540p at 400 to 800 kbit/s is a sensible default, 720p above that, and 360p below (inferred). Meta says good quality below 100 kbit/s remains hard [37].

**Layers and loss recovery.** Meta uses two temporal layers and long-term references for AV1 [37]. Its long-term-reference recovery cut key frames under loss by nearly 20%, with recovery frames 40 to 50% smaller than key frames [74]. WebRTC's SVC draft limits H.264 and H.265 to temporal modes such as L1T2 [45].

**What other apps use**

- **Google Meet:** up to 1.7 Mbit/s for 720p and 3.6 Mbit/s for 1080p, not labelled as one-to-one [46]. In 2023 it used AV1 before a second person joined, then VP9 [75].
- **Meta (WhatsApp's owner):** 10 to 400 kbit/s is typical across its real-time products [37]; no WhatsApp-specific rate was found.
- **FaceTime:** H.265 since the iPhone 6 in 2014, rate unknown [48].
- **Signal:** one-to-one settings not found.

### Point 6: Voice and bandwidth estimation

**Settings** (engineering judgement, inferred)

- **Browser to native app:** Opus at 9 to 12 kbit/s, 40 to 60 ms frames, DTX and in-band FEC on, with libopus 1.6 enhancement in the app.
- **Native app to browser:** Opus at 16 to 20 kbit/s, the range RFC 7587 suggests for wideband speech [55].

**Evidence**

- In an IETF draft's listening test, Opus 1.5.2 at 9 kbit/s scored 56.2 plain, 70.2 with LACE and 85.4 with NoLACE; plain 6 kbit/s scored 24.0 [51].
- Opus 1.6 bandwidth extension with NoLACE at 9 kbit/s is reported to match Opus 1.4 fullband at 18 kbit/s, and it also works on speech from older encoders [50].
- Deep loss concealment is decoder-only and has no compatibility implications [49].
- DRED costs about 12 to 32 kbit/s for one second of redundancy, so it buys resilience, not savings [49]. DRED data is not usable between versions 1.5 and 1.6 [50].

**Header overhead** with AES-GCM SRTP, excluding extensions and RTCP [56] (inferred):

| Frame | IPv4 | IPv6 |
|---|---|---|
| 20 ms | 22.4 kbit/s | 30.4 kbit/s |
| 40 ms | 11.2 kbit/s | 15.2 kbit/s |
| 60 ms | 7.5 kbit/s | 10.1 kbit/s |

Longer frames therefore save more than most codec changes, but add delay (inferred).

**Browser support.** libwebrtc's encoder honours ptime, DTX, FEC and maximum bitrate, supports 10 to 60 ms frames, and has no DRED configuration [53]. A libwebrtc developer said in May 2026 there were no immediate plans for the neural extensions [52]. Firefox's related bug is still open [54]. Safari's behaviour is unconfirmed.

**Other codecs.** Meta reports a POLQA score of 3.9 for MLow against 1.89 for Opus at 6 kbit/s, a vendor metric that names no Opus version [57]. No usable comparison with Lyra, EnCodec or Mimi was found.

**Bandwidth estimation**

- Use the browser's built-in GCC and test L4S only as an option (inferred).
- In a libwebrtc study under heavy competing traffic, an L4S controller cut p95 queueing delay from 27.4 to 7.4 ms on DualPI2, but raised it from 24.9 to 34.9 ms on plain FQ-CoDel [58].
- SCReAM V2 adds L4S support [60]. libwebrtc now contains a SCReAM directory, but nothing shows it enabled in a browser [59].

## Abdeckung

1. Connecting a browser to a native WebRTC peer with no signaling channel, using the libp2p WebRTC Direct method (address, port and certificate hash in the link,…: teilweise belegt [1][2][3][4][5][6][7][8][9][10][61][62][63][64][65][66][67][68][69], es fehlt: Safari on iOS 26/27: I read no v2 test on a real device or a Playwright WebKit build; one targeted search found nothing and the termenbox issue returned 404.; Firefox: I read no v2 result with a version; the go and js PR pages report none, and one targeted search found nothing.; str0m and webrtc-rs: I confirmed no unknown-ufrag hook for either from a fetched page; one search only gave leads.; libwebrtc as the native listener: not checked.
2. When is a caller's device (Android 16/17 on a Pixel 8 Pro, or Linux) reachable from outside without a server: IPv6 at home behind a FRITZ!Box or similar router…: teilweise belegt [11][12][13][14][15][16][17][18][19][20], es fehlt: FRITZ!Box PCP and AddPinhole behaviour, per-device settings and defaults are not confirmed from a read page; search snippets indicate a per-device 'independent port sharing' option for UPnP/PCP, but the AVM help page returned 500 and the knowledge-base page was wrong content or redirected.; The UPnP IGDv2 AddPinhole restrictions (who may open which port, lease limits) were not read, and RFC 6970 (UPnP IGD to PCP) and RFC 6333 (DS-Lite) were not fetched.; Support and defaults of common non-FRITZ!Box routers (Speedport, Vodafone Station, OpenWrt and others) were not established.; No current evidence on named foreign carriers; the only page read is a 2016 blog with no operator named, and one search for US and Indian carriers found mostly old posts.
3. The guest web page needs a secure context for camera and microphone: can it come without a server (data or blob URL, a file, a certificate for an IP address, a…: teilweise belegt [21][22][23][24][25][26][27][28][70], es fehlt: Whether a file: or blob: page sent by messenger opens with camera access in iOS 26/27 Safari or Android Chrome is unconfirmed; the 2021 WebKit fix does not show current messenger or Files preview behaviour, so test on devices.; Whether messenger preview fetchers or browser history expose the fragment was not established by a read page (one search on previews); not checked: the full URL including the fragment is kept in history, and history.replaceState can reduce that.
4. If strictly serverless WebRTC calling fails for some networks, which smallest helper only introduces the peers and never sees media or content (public STUN, Ma…: belegt [29][30][31][32][33][34][35][36][71]
5. Best perceived real-time talking-head video quality at minimal bandwidth: AV1, HEVC, VP9 and H.264 hardware and software encoders at 100 to 1500 kbit/s, 540p,…: teilweise belegt [37][38][39][40][41][42][43][44][45][46][47][48][72][73][74][75], es fehlt: No results for hardware HEVC, AV1, VP9 or H.264 at 100-1500 kbit/s, or for any encoder on talking-head content at 540p or 720p; the 2020 study is 1080p non-conferencing, and the GPU study (arXiv 2511.18688) is 4K at 10-50 Mbps.; No x265, x264, libvpx or Android MediaCodec settings were established; the libwebrtc table is a default rate limit, not a perceptual optimum.; No measured cost or gain of L1T2 or L1T3 in one-to-one calls, and no bitrate overhead of long-term references; Meta also reported an approximately 2% no-video-rate regression in A/B tests.; Current FaceTime, WhatsApp and Signal codecs and rates were not established (FaceTime search found only old material; RingRTC call.rs has no video constants; GitHub code search returned 401), and Meet's current one-to-one rates were not found (codec guide returned 404).
6. Best real-time voice quality at minimal bandwidth: Opus 1.5 and 1.6 (deep packet loss concealment, DRED, low-bit-rate speech enhancement, bandwidth extension),…: teilweise belegt [49][50][51][52][53][54][55][56][57][58][59][60], es fehlt: Safari on iOS 26/27: its Opus DTX, in-band FEC, ptime and DRED behaviour is unconfirmed; one search and reads of WebKit's vendored Opus tree (which has a dnn directory) and README.chromium showed no enabled features or release number.; Chrome and Firefox actual negotiation of DTX, FEC and ptime 40 to 120 ms was not tested or documented per browser; only libwebrtc encoder source was read, and nothing on Firefox's DTX or ptime.; No listening-test or real-time browser feasibility data for Lyra, EnCodec or Mimi from a fetched page; two searches found only separate studies and a secondary blog.; CPU cost and a numeric quality score for Opus 1.6 bandwidth extension, and a numeric quality gain for deep PLC and DRED under loss, are not in the text of the release pages read.

## Widersprüche

- The libp2p spec says the ban on ufrag munging is not enforced by the major browsers [1], while a rust-libp2p PR says Chromium is rolling out a trial that enforces it [4]; both hold if the trial reaches only some users.
- One SDK project reports Safari on an iPhone 16 connecting without local munging [5], but a separate check of the libp2p v2 implementations found a versioned real-browser result only for Chrome [63].
- The W3C draft rates file: origins as potentially trustworthy [22] and WebKit patched its origin check in 2021 [70], but no source confirms camera access for a file opened from a messenger.
- The 2020 VMAF study puts x265 superfast ahead of real-time libaom AV1 [72], whereas this report prefers AV1 based on newer comparisons that do not include HEVC [37][39][40].
- The SCReAM README says it is not incorporated into WebRTC [60], but the libwebrtc source tree now contains a scream directory [59]; the source tree is the better evidence.

## Lücken und nicht Geprüftes

- Point 1 (partial): no working example of audio or video tracks over a signaling-free connection was found in any browser; searches returned only data channel projects.
- Point 1 (partial): Safari on iOS 26/27 and Firefox have no v2 result with a stated version; targeted searches found nothing and one issue page returned 404.
- Point 1 (partial): no unknown-ufrag hook was confirmed for str0m or webrtc-rs from a fetched page, and libwebrtc as native listener was not checked.
- Point 1: no stable milestone or rollout share for Chrome's munging restriction was confirmed, and no Firefox or WebKit plans were found (WebKit was not searched specifically).
- Point 2 (partial): FRITZ!Box PCP and AddPinhole behaviour, per-device settings and defaults are unconfirmed because the AVM help page failed and the knowledge-base page had the wrong content or redirected.
- Point 2 (partial): the UPnP IGDv2 AddPinhole restrictions, RFC 6970 and RFC 6333 were not read.
- Point 2 (partial): support and defaults of Speedport, Vodafone Station, OpenWrt and other routers were not established.
- Point 2 (partial): inbound IPv6 on Telekom, Vodafone and O2 rests on one forum thread; the Vodafone thread returned 403 and a follow-up run stopped when its budget ran out.
- Point 2 (partial): there is no current evidence on named foreign carriers; one search found mostly old posts.
- Point 2: actual UDP timeouts and filtering in carrier firewalls were not found, and address discovery on Linux was not checked.
- Point 3 (partial): whether a file: or blob: page sent by messenger opens with camera access in iOS 26/27 Safari or Android Chrome is unconfirmed and needs device tests.
- Point 3 (partial): whether messenger previews or browser history expose the fragment was not established; only one search on previews was run.

## Quellen

1. libp2p specs: WebRTC Direct: https://raw.githubusercontent.com/libp2p/specs/HEAD/webrtc/webrtc-direct.md (Stand 2026-06-20; abgerufen 2026-12-25)
2. PSA: Modification of SDP "ufrag" and "passwd" attributes is going away: https://groups.google.com/g/discuss-webrtc/c/PIJZN5MTZF4 (Stand 2025-04-11; abgerufen 2026-12-25)
3. libwebrtc g3doc/todo/sdp-munging.md: https://searchfox.org/firefox-main/source/third_party/libwebrtc/g3doc/todo/sdp-munging.md (Stand 2026-12-24; abgerufen 2026-12-25)
4. GitHub issue search: NoSdpMangleUfrag (rust-libp2p PR #6841): https://api.github.com/search/issues?q=NoSdpMangleUfrag&per_page=15&sort=updated (Stand 2026-12-03; abgerufen 2026-12-25)
5. offline-protocol-sdk PR #766: a browser dials a native device from a code it shows (webrtc direct): https://api.github.com/repos/Offline-Protocol/offline-protocol-sdk/pulls/766 (Stand 2026-11; abgerufen 2026-12-25)
6. str0m src/config.rs: https://raw.githubusercontent.com/algesten/str0m/HEAD/src/config.rs (ohne Datum; abgerufen 2026-12-25)
7. str0m src/change/direct.rs: https://raw.githubusercontent.com/algesten/str0m/HEAD/src/change/direct.rs (ohne Datum; abgerufen 2026-12-25)
8. pion/webrtc settingengine.go: https://raw.githubusercontent.com/pion/webrtc/HEAD/settingengine.go (ohne Datum; abgerufen 2026-12-25)
9. webrtc-rs v0.13.0 setting_engine: https://raw.githubusercontent.com/webrtc-rs/webrtc/v0.13.0/webrtc/src/api/setting_engine/mod.rs (ohne Datum; abgerufen 2026-12-25)
10. libdatachannel rtc/configuration.hpp: https://raw.githubusercontent.com/paullouisageneau/libdatachannel/HEAD/include/rtc/configuration.hpp (ohne Datum; abgerufen 2026-12-25)
11. RFC 6887: Port Control Protocol (PCP): https://www.rfc-editor.org/rfc/rfc6887.html (Stand 2013-04; abgerufen 2026-12-25)
12. RFC 6886: NAT Port Mapping Protocol (NAT-PMP): https://www.rfc-editor.org/rfc/rfc6886.html (Stand 2013-04; abgerufen 2026-12-25)
13. RFC 6092: Recommended Simple Security Capabilities in CPE for Residential IPv6: https://www.rfc-editor.org/rfc/rfc6092.html (Stand 2011-01; abgerufen 2026-12-25)
14. miniupnpd README: https://raw.githubusercontent.com/miniupnp/miniupnp/HEAD/miniupnpd/README (ohne Datum; abgerufen 2026-12-25)
15. Was ist DS-Lite und wie funktioniert es?: https://fritz.com/apps/knowledge-base/FRITZ-Box-7590/1611_Was-ist-DS-Lite-und-wie-funktioniert-es?market=de-de (ohne Datum; abgerufen 2026-12-25)
16. AVM interface documentation (IPv6 / UPnP): https://fritz.com/fileadmin/user_upload/Global/Service/Schnittstellen/IPv6_Technical_Note_de.pdf (ohne Datum; abgerufen 2026-12-25)
17. Erlaubt O2 in seinem LTE-Netz unaufgeforderte eingehende IPv6-Verbindungen?: https://hilfe.o2online.de/mobilfunkdienste-telefonie-internet-messaging-mehr-22/erlaubt-o2-in-seinem-lte-netz-unaufgeforderte-eingehende-ipv6-verbindungen-zu-global-routbaren-ipv6-adressen-die-kundengeraeten-zugewiesen-sind-677460 (Stand 2026-11; abgerufen 2026-12-25)
18. blog.wirelessmoves.com post on mobile IPv6: https://blog.wirelessmoves.com/?p=5737 (Stand 2016-03; abgerufen 2026-12-25)
19. Local network permission: https://developer.android.com/privacy-and-security/local-network-permission (ohne Datum; abgerufen 2026-12-25)
20. LinkProperties | Android Developers: https://developer.android.com/reference/android/net/LinkProperties (ohne Datum; abgerufen 2026-12-25)
21. MediaDevices: getUserMedia() - MDN: https://developer.mozilla.org/en-US/docs/Web/API/MediaDevices/getUserMedia (Stand 2025-11-30; abgerufen 2026-12-25)
22. Secure Contexts (Editor's Draft): https://w3c.github.io/webappsec-secure-contexts/ (Stand 2023-11-10; abgerufen 2026-12-25)
23. Deprecations and removals in Chrome 60: https://developer.chrome.com/blog/chrome-60-deprecations.md (ohne Datum; abgerufen 2026-12-25)
24. 6-day and IP Address Certificates are Generally Available: https://letsencrypt.org/2026/01/15/6day-and-ip-general-availability (Stand 2026-03-11; abgerufen 2026-12-25)
25. RFC 8738: ACME IP Identifier Validation Extension: https://www.rfc-editor.org/rfc/rfc8738.html (Stand 2020-02; abgerufen 2026-12-25)
26. Challenge Types - Let's Encrypt: https://letsencrypt.org/docs/challenge-types/ (Stand 2026-02-12; abgerufen 2026-12-25)
27. RFC 3986: URI Generic Syntax, section 3.5: https://www.rfc-editor.org/rfc/rfc3986.html#section-3.5 (Stand 2005-01; abgerufen 2026-12-25)
28. What is GitHub Pages?: https://docs.github.com/en/pages/getting-started-with-github-pages/what-is-github-pages (ohne Datum; abgerufen 2026-12-25)
29. RFC 8489: Session Traversal Utilities for NAT (STUN): https://www.rfc-editor.org/rfc/rfc8489.html#section-2 (Stand 2020-02; abgerufen 2026-12-25)
30. RFC 5128: State of P2P Communication across NATs: https://www.rfc-editor.org/rfc/rfc5128.html (Stand 2008-03; abgerufen 2026-12-25)
31. Challenging Tribal Knowledge: Large Scale Measurement Campaign on Decentralized NAT Traversal: https://arxiv.org/html/2510.27500v1 (Stand 2025-10; abgerufen 2026-12-25)
32. BEP 5: DHT Protocol: https://www.bittorrent.org/beps/bep_0005.html (ohne Datum; abgerufen 2026-12-25)
33. BEP 44: Storing arbitrary data in the DHT: https://www.bittorrent.org/beps/bep_0044.html (Stand 2017-02; abgerufen 2026-12-25)
34. NIP-01: Basic protocol flow description: https://raw.githubusercontent.com/nostr-protocol/nips/HEAD/01.md (ohne Datum; abgerufen 2026-12-25)
35. test.mosquitto.org: https://test.mosquitto.org/ (ohne Datum; abgerufen 2026-12-25)
36. Trystero README: https://raw.githubusercontent.com/dmotz/trystero/HEAD/README.md (ohne Datum; abgerufen 2026-12-25)
37. Adopting AV1 for Real-Time Communication (RTC) at Meta: https://engineering.fb.com/2026/06/22/video-engineering/adopting-av1-for-real-time-communication-rtc-meta/ (Stand 2026-06-22; abgerufen 2026-12-25)
38. Better video for mobile RTC with AV1 and HD: https://engineering.fb.com/2024/03/20/video-engineering/mobile-rtc-video-av1-hd/ (Stand 2024-03-20; abgerufen 2026-12-25)
39. Improved video calling with faster AV1 encoding: https://developer.chrome.com/blog/av1 (ohne Datum; abgerufen 2026-12-25)
40. VC-1K: A Diverse Video Test Set for Real-Time Communication: https://arxiv.org/html/2611.00192 (Stand 2026-10-30; abgerufen 2026-12-25)
41. Evaluation of Hardware-based Video Encoders on Modern GPUs for UHD Live-Streaming: https://arxiv.org/html/2511.18686v1 (Stand 2025-11; abgerufen 2026-12-25)
42. Intent to Ship: H265 (HEVC) codec support in WebRTC: https://groups.google.com/a/chromium.org/g/blink-dev/c/3h8lL8a377c (Stand 2025-03-03; abgerufen 2026-12-25)
43. WebKit Bug 311593: https://bugs.webkit.org/show_bug.cgi?id=311593 (Stand 2026-05-19; abgerufen 2026-12-25)
44. Source code confirms Google Tensor G3 as the first smartphone SoC to have hardware-accelerated AV1 encoding support: https://www.notebookcheck.net/Source-code-confirms-Google-Tensor-G3-as-the-first-smartphone-SoC-to-have-hardware-accelerated-AV1-encoding-support.806980.0.html (Stand 2024-02-25; abgerufen 2026-12-25)
45. Scalable Video Coding (SVC) Extension for WebRTC: https://www.w3.org/TR/webrtc-svc/ (Stand 2026-09-14; abgerufen 2026-12-25)
46. Prepare your network for Meet meetings & live streams: https://knowledge.workspace.google.com/admin/meet/prepare-your-network-for-meet-meetings-and-live-streams?hl=en (Stand 2026-12-17; abgerufen 2026-12-25)
47. ringrtc call_manager.rs: https://raw.githubusercontent.com/signalapp/ringrtc/HEAD/src/rust/src/core/call_manager.rs (ohne Datum; abgerufen 2026-12-25)
48. Apple Supports H.265, But So Far Only in FaceTime on an iPhone 6: https://www.streamingmedia.com/Articles/News/Online-Video-News/Apple-Supports-H.265-But-So-Far-Only-in-FaceTime-on-an-iPhone-6-100392.aspx (Stand 2014-11-05; abgerufen 2026-12-25)
49. Opus 1.5 Released: https://opus-codec.org/demo/opus-1.5/ (Stand 2024-03-04; abgerufen 2026-12-25)
50. Opus 1.6 Released: https://opus-codec.org/demo/opus-1.6/ (Stand 2025-12-15; abgerufen 2026-12-25)
51. Test Battery for Opus ML Codec Extensions: https://www.ietf.org/archive/id/draft-lechler-mlcodec-test-battery-00.html (Stand 2025-07-20; abgerufen 2026-12-25)
52. Support for newer features of Opus audio codec: https://groups.google.com/g/discuss-webrtc/c/dgOqXzxKpLo (Stand 2026-05-05; abgerufen 2026-12-25)
53. libwebrtc audio_encoder_opus.cc: https://webrtc.googlesource.com/src/+/refs/heads/main/modules/audio_coding/codecs/opus/audio_encoder_opus.cc?format=TEXT (ohne Datum; abgerufen 2026-12-25)
54. Mozilla Bug 1886010: https://bugzilla.mozilla.org/rest/bug/1886010 (Stand 2026-06-18; abgerufen 2026-12-25)
55. RFC 7587: RTP Payload Format for the Opus Speech and Audio Codec: https://www.rfc-editor.org/rfc/rfc7587.txt (Stand 2015-06; abgerufen 2026-12-25)
56. RFC 7714: AES-GCM Authenticated Encryption in SRTP: https://www.rfc-editor.org/rfc/rfc7714.txt (Stand 2015-12; abgerufen 2026-12-25)
57. MLow: Meta's low bitrate audio codec: https://engineering.fb.com/2024/06/13/web/mlow-metas-low-bitrate-audio-codec/ (Stand 2024-06-13; abgerufen 2026-12-25)
58. An Empirical Measurement Study of ECN and L4S for WebRTC: https://arxiv.org/html/2612.09183 (Stand 2026-12; abgerufen 2026-12-25)
59. libwebrtc modules/congestion_controller: https://webrtc.googlesource.com/src/+/refs/heads/main/modules/congestion_controller/ (ohne Datum; abgerufen 2026-12-25)
60. EricssonResearch/scream README: https://raw.githubusercontent.com/EricssonResearch/scream/HEAD/README.md (Stand 2026-11-17; abgerufen 2026-12-25)
61. go-libp2p release v0.49.0: https://api.github.com/repos/libp2p/go-libp2p/releases/tags/v0.49.0 (Stand 2026-07-28; abgerufen 2026-12-25)
62. @libp2p/webrtc CHANGELOG: https://raw.githubusercontent.com/libp2p/js-libp2p/HEAD/packages/transport-webrtc/CHANGELOG.md (Stand 2026-10-10; abgerufen 2026-12-25)
63. feat: webrtc-direct-v2 (#3480): https://github.com/libp2p/js-libp2p/pull/3480 (Stand 2026-10-03; abgerufen 2026-12-25)
64. js-libp2p CI workflow main.yml: https://raw.githubusercontent.com/libp2p/js-libp2p/HEAD/.github/workflows/main.yml (ohne Datum; abgerufen 2026-12-25)
65. feat(webrtc): accept webrtc-direct v2 on the server (#6841): https://github.com/libp2p/rust-libp2p/pull/6841 (ohne Datum; abgerufen 2026-12-25)
66. go-libp2p udpmux/mux.go: https://raw.githubusercontent.com/libp2p/go-libp2p/HEAD/p2p/transport/webrtc/udpmux/mux.go (ohne Datum; abgerufen 2026-12-25)
67. libdatachannel iceudpmuxlistener.hpp: https://raw.githubusercontent.com/paullouisageneau/libdatachannel/HEAD/include/rtc/iceudpmuxlistener.hpp (ohne Datum; abgerufen 2026-12-25)
68. Disallow SDP munging if it modifies the ICE ufrag: https://webrtc.googlesource.com/src.git/+/72d6d748ddbe5d7f63ba5f2dd1ce195a342c0a12%5E%21/ (Stand 2025-04-11; abgerufen 2026-12-25)
69. go-libp2p issue #3602: https://github.com/libp2p/go-libp2p/issues/3602 (Stand 2026-11-29; abgerufen 2026-12-25)
70. WebKit Bug 220184: https://bugs.webkit.org/show_bug.cgi?id=220184 (Stand 2021-01; abgerufen 2026-12-25)
71. Nostr relay availability study (arXiv 2402.05709v2): https://arxiv.org/html/2402.05709v2 (Stand 2025-09; abgerufen 2026-12-25)
72. Real-time video codec comparison (arXiv 2009.14165): https://ar5iv.labs.arxiv.org/html/2009.14165 (Stand 2020-08; abgerufen 2026-12-25)
73. libwebrtc encoder_info_settings.cc: https://webrtc.googlesource.com/src/+/refs/heads/main/rtc_base/experiments/encoder_info_settings.cc (ohne Datum; abgerufen 2026-12-25)
74. Enhancing Video Network Resiliency With LTR and RS Code: https://atscaleconference.com/enhancing-video-network-resiliency-with-ltr-and-rs-code/ (Stand 2024-03-20; abgerufen 2026-12-25)
75. The hidden AV1 gift in Google Meet: https://webrtchacks.com/the-hidden-av1-gift-in-google-meet/ (Stand 2023-12-19; abgerufen 2026-12-25)

## Methode

- Plan opus/low, 0,13 USD; Tiefe deep vorgegeben
- Recherche: 9 Rechercheure sonnet/medium, 55 Suchen, 214 Runden, 2,88 USD; ohne Ergebnis: Inbound IPv6 on Telekom, Vodafone and O2 mobile networks in Germany (Budget des Aufrufs erschöpft (mehr mit --budget) (error_max_budget_usd)); SCReAM and L4S status in libwebrtc and shipping browsers (Budget des Aufrufs erschöpft (mehr mit --budget) (error_max_budget_usd))
- Runden: 2, davon Nachrecherche 1 (4 Rechercheure); gelesene Seiten: 116
- Prüfung opus/low, 0,17 USD: Three decision-critical claims are weak or contradictory: munging-free WebRTC Direct v2 working in real browsers rests on one project's PR, blocked inbound IPv6 on German mobile networks rests on one forum thread, and sources conflict on whether SCReAM/L4S is in libwebrtc and usable in browsers. The other open items are already listed as missing parts of their points. Nachrecherchen: 3
- Bericht opus/medium, 0,39 USD
- Befunde: 100, davon 84 geprüft, 16 abgeleitet, 0 nicht geprüft; Quellen: 75
- Rohdaten: ~/.cache/claude-research/20261225-191008-goal-a-one-to-one-audio-and-video-call-a
