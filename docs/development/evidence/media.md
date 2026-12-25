# Lean, low-power WebRTC media stack for Linux and Android calls

Frage: Goal: choose the media stack for a very lean one-to-one video and audio calling app with the lowest power use and the best picture quality, fully hardware accelerated, on Linux (Arch/CachyOS, KDE Plasma 6, Wayland, PipeWire; an Intel Core m laptop of 2015/2016 and an AMD RX 6800 XT desktop, VA-API) and Android 16/17 (Pixel 8 Pro with Tensor G3, GrapheneOS). The other side is often Safari on an iPhone in the browser, so the wire protocol has to be WebRTC. State of late 2026; prefer official docs, release notes, source repositories and measurements. 1. Compare WebRTC stacks for a native client by maturity, licence, binary size, hardware encode and decode through VA-API or Vulkan Video on Linux and MediaCodec on Android, congestion control and echo cancellation: libwebrtc (and Rust or Kotlin bindings, LiveKit's builds), GStreamer webrtcbin and webrtc-rs based plugins, str0m, webrtc-rs, libdatachannel, Pion, WebKitGTK/WPE. 2. Compare with the web approach: Chromium in app mode or an Android WebView or Trusted Web Activity on the same hardware. Is hardware encoding for WebRTC (H.264, HEVC, VP9, AV1) really used by Chromium on Linux with VA-API and in Android WebView or Vanadium, which flags are needed, and are there measurements of the power use of native versus browser video calls. 3. Which codec and settings give the best quality per watt for one-to-one calls between these devices and iPhones: H.264, HEVC, VP9, AV1, hardware against software encoders, 720p, 1080p, 30 and 60 fps, bit rates, Opus settings, content hints, degradation preference. 4. Echo cancellation, noise suppression and automatic gain on Linux with PipeWire (webrtc-audio-processing module) and on Android (platform effects, AAudio, communication mode), quality against the browser's own processing. 5. Zero-copy camera to encoder and decoder to screen: PipeWire camera or V4L2 with DMA-BUF, VA-API, Wayland subsurfaces and overlay planes; Camera2 or CameraX surface input to MediaCodec and SurfaceView on Android. 6. Which existing open source projects already come close (for example MiroTalk P2P, Jami, Linphone, Element Call, Galene, Nextcloud Talk, Signal call links, PeerJS or Trystero based apps, Briar, SimpleX), with activity in 2026, licence, whether a guest can join by link in iPhone Safari without account, peer to peer or through a server, and whether reusing one is better than building.
Stand: 2026-12-25 19:07 (luna), Tiefe deep, 3,52 USD API-Gegenwert, 6 min 16 s

## Kurzantwort

Build lean native clients: GStreamer (webrtcbin/webrtcsink, VA-API H.264, rtpgccbwe, webrtcdsp) on Linux, and libwebrtc with MediaCodec, Camera2 surfaces and SurfaceView on Android (inferred) [4][5][6][7][50][52]. Start with hardware H.264 at 720p30, 1.5 to 2.5 Mbit/s and mono Opus at 28 to 40 kbit/s with FEC, plus a small web guest page for iPhone Safari; no existing project was shown to cover all of this (inferred) [21][22][29][34][35][53]. No source measures native against browser call power or quality per watt on these devices, so the native verdict rests on capabilities and still needs a test on your hardware.

## Ergebnisse

### Recommended stack

| | Linux (Core m, RX 6800 XT) | Android (Pixel 8 Pro) |
|---|---|---|
| Transport | GStreamer webrtcbin/webrtcsink with rtpgccbwe (inferred) [5][6] | libwebrtc (inferred) [4][72] |
| Video codec | H.264 through VA-API (inferred) [5][21][22] | H.264 through MediaCodec, once confirmed on the device (inferred) [4][84] |
| Start settings | 720p30, 1.5–2.5 Mbit/s maximum (inferred) [34] | Same (inferred) [34] |
| Audio | Mono Opus, 28–40 kbit/s, FEC on (inferred) [35] | Same (inferred) [35] |
| Echo cancellation | webrtcdsp or PipeWire echo-cancel, never both (inferred) [7][39] | Platform AEC and NS, with a software switch (inferred) [65][70] |
| Display | Video on its own Wayland subsurface [48] | SurfaceView [52] |

The Linux fallback is LiveKit's Rust SDK, a libwebrtc build with a VA-API path (inferred) [1][77].

### Point 1: WebRTC stacks

| Stack | Maturity and licence | Size found | Hardware video | Congestion control | Echo cancellation |
|---|---|---|---|---|---|
| libwebrtc | BSD-style [4] | Android AAR 15.1 MB (Shiguredo) [3] or 49.3 MB (webrtc-sdk) [79] | Android: MediaCodec [4]. Linux: no VA-API or Vulkan directory upstream (inferred) [76] | GCC (delay- and loss-based) [72], NACK, FEC [73] | AEC3 [74], Android platform effects [75] |
| LiveKit builds | Rust SDK v0.15.0, 2026-12-21 [2]; Kotlin SDK for Android [78] | Not found | VA-API on x86 Linux [1]; README lists H.264/H.265 on AMD [77] | From libwebrtc (inferred) [72] | Software by default on Android (crate 0.8.1) [45] |
| GStreamer | 1.28.10, 2026-12-10 [5]; rsrtp plugin MPL-2.0 [8] | rsrtp plugin about 2.9 MB installed [8] | VA encoders in webrtcsink; Vulkan H.264 encode and AV1/VP9 decode [5] | rtpgccbwe, needs TWCC [6] | webrtcdsp [7] |
| str0m | MIT or Apache-2.0; P2P less tested, Android untested [9] | Not found | None; no encoding or decoding [9] | Bandwidth estimation, TWCC [9] | None (inferred) [9] |
| webrtc-rs | Pre-1.0 alpha; MIT and Apache-2.0 [10] | Not found | Not checked | TWCC, bandwidth estimation, FEC [11] | Not checked |
| libdatachannel | MPL-2.0; Linux and Android [13] | 2.9 MB installed on Arch, without dependencies [80] | Bring your own (inferred) [12] | NACK, REMB and pacing; no estimator documented [12] | Not documented (inferred) [12] |
| Pion | v4.2.30, 2026-12-13 [15] | Not found | Packetizers, not codecs [14] | GCC, TWCC, FlexFEC, jitter buffer [14] | Not checked |
| WebKitGTK/WPE | Not ready: default LibWebRTC planned for 2.56, about March 2027 [16] | Not found | GStreamer hardware codecs planned [16] | Not checked | Not checked |

- The sizes are packages, not what a linked app gains, so they do not rank the stacks.
- With rtpgccbwe, your app must apply the estimated bitrate to the encoder itself [6].
- str0m, libdatachannel, webrtc-rs and Pion leave most media work to you, so they suit a server or data channel better than this client (inferred) [9][12][14].

### Point 2: native versus browser

**Verdict:** go native on Linux; keep the browser as the guest path and as a baseline to measure against (inferred) [17][20][81].

**Chromium on Linux**
- Hardware encoding is off by default; enable it with `--enable-features=AcceleratedVideoEncoder` [17][20].
- VA-API decoding is on by default in VA-API builds [17].
- Chromium's documentation calls VA-API on Linux "not supported", although flags can enable it [20].
- The VA-API encoder accepts H.264, VP8, VP9 and AV1, but not HEVC [18].
- That leaves H.264 as the only one of your four codecs it could hardware-encode on the RX 6800 XT or the Core m (inferred) [18][21][22].
- Even that is doubtful: in a community test on Intel Lunar Lake (Chromium 151, 720p30, flag set), only AV1 reported power-efficient encoding and H.264 did not [81].
- By default the minimum VA-API encode size is 321x241 [19].

**Android browsers**
- Chromium's MediaCodec encoder prefers hardware when it exists and handles H.264, HEVC, VP8, VP9 and AV1 [23].
- H.265 sending depends on `kWebRtcAllowH265Send` and, on Android, `kPlatformHEVCEncoderSupport` [82].
- H.265 has no software fallback [24].
- A Trusted Web Activity runs in the user's browser [25], so it should behave like that browser rather than like WebView (inferred) [25].
- Actual encoder use in WebView and Vanadium is unconfirmed.

**Power measurements found (none answers the question)**

| Measurement | Result | Limit |
|---|---|---|
| Meet and Teams in Chrome, MacBook M4 [26] | 5.30 W and 5.71 W | Browser only |
| FaceTime and WhatsApp desktop apps [27] | No significant difference | Native apps only |
| Muted two-party Meet call on a Mac, 2022 [28] | About 49% to 29% of one CPU after optimisation | CPU load, not watts |
| Open-source AV1 encoder against H.264, Pixel 8 call [32] | 14% more power for AV1 | Codec comparison only |

### Point 3: codec and settings

**Use hardware H.264 by default.** It is mandatory for WebRTC browsers, in Constrained Baseline with packetization-mode 1 [29].

| Codec | Core m | RX 6800 XT | Pixel 8 Pro | iPhone Safari |
|---|---|---|---|---|
| H.264 | Skylake: encode, including low-power. Broadwell: shader-assisted encode, full-feature driver only [21] | Encode and decode [22] | Hardware use in WebRTC unconfirmed | Required by the WebRTC standard [29] |
| HEVC | Skylake: 8-bit decode, shader-assisted encode. Broadwell: none [21] | Encode and decode [22] | Unconfirmed | RTP format since Safari 18 [30] |
| VP9 | None [21] | Decode only [22] | Unconfirmed | Conditional in WebKit [85] |
| AV1 | None [21] | Decode only [22] | Hardware encoder rated to 4K60; unused by apps as of February 2024 [83] | Hardware decode on iPhone 15 Pro [30] |

- **HEVC:** worth trying between the desktop and an iPhone (inferred) [22][30]. In a 4K low-latency test on newer GPUs, AMD hardware HEVC scored roughly 3 or more VMAF points above AMD hardware H.264, without power data [33].
- **AV1:** test it only between the Pixel and recent iPhones; keep it off for the Core m (inferred) [21][30][83]. Meta later reached power similar to H.264 baseline, but with an internal low-complexity encoder [32].
- **Software encoding:** in the same 4K test, hardware H.264 scored higher than x264 [33], so there is no evidence here for preferring software.
- **Bitrate:** 720p30 at 1.5–2.5 Mbit/s is a judgement, not a measured optimum (inferred) [34]. libwebrtc's VP8 simulcast table caps 720p at 2.5 Mbit/s and 1080p at 5 Mbit/s [34].
- **1080p and 60 fps:** offer 1080p30 between strong devices on mains power, and leave 60 fps off until measured (inferred) [22][34].
- **Opus:** 28–40 kbit/s is the sweet spot for fullband speech at 20 ms frames [35]. FEC, DTX and stereo are all off unless requested, so set `useinbandfec=1` [35].
- **Content hint:** `motion` defaults to maintain-framerate, `detail` and `text` to maintain-resolution [36]. Use `motion` for faces, and `balanced` if sharpness suffers (inferred) [36].
- **Safari:** WebKit declares `degradationPreference`, which does not prove its behaviour [37]. Safari 26 removed `fec` and `rtx` from the encoding parameters, so do not rely on them [38].

### Point 4: audio processing

**Linux**
- PipeWire's echo-cancel module uses the WebRTC canceller by default [39] and builds against webrtc-audio-processing 2.x, 1.x or 0.x [40].
- Its defaults are high-pass filter and noise suppression on, gain control off, in 10 ms blocks [41].
- GStreamer's webrtcdsp offers echo cancellation, noise suppression and gain control, and needs a `webrtcechoprobe` on the playback path [7].
- Prefer webrtcdsp for a self-contained app, and PipeWire's module when one canceller should serve several apps (inferred) [7][39].
- A libwebrtc client already runs its own processing, so PipeWire's module on top would process audio twice (inferred) [67].

**Android**
- Capture with VOICE_COMMUNICATION, for which devices should, but need not, provide an AEC [43].
- libwebrtc uses platform AEC and NS by default when available [65], and then switches off its software versions [67].
- Signal's RingRTC also defaults to hardware [69]; the app switches to software when the effect is missing or a remote rule says so [70].
- Chromium requests the platform canceller too, and sets communication mode for processed input [68].
- Some devices insert an AEC by default, so check its state before choosing software [71].

**Against the browser:** no quality comparison was found. Chromium also uses high noise suppression, and uses AGC2 with adaptive gain on desktop only [42]. Expect similar building blocks but different gain behaviour from PipeWire's defaults (inferred) [41][42].

### Point 5: zero-copy video

**Linux**
1. Capture from PipeWire's V4L2 source, which tries to export DMA-BUF and does no pixel-format conversion (inferred) [47].
2. MJPEG passes through still encoded, so a webcam in that mode needs a separate decode step (inferred) [47].
3. Pass frames to the VA-API H.264 encoder; this DMA-BUF import step is unverified.
4. Show decoded video as a dmabuf on its own subsurface, unobstructed and without effects, because KWin requires this for overlay planes [48].
5. Do not count on overlays: in October 2025 they were off by default (`KWIN_USE_OVERLAYS`), with freezes on some AMD GPUs [48].

**Android**
1. Send one Camera2 request to both the preview SurfaceView and the encoder's input surface (inferred) [49][50].
2. Create that surface with `createInputSurface`, after `configure` and before `start` [50].
3. Decode to an output surface and release each frame with `releaseOutputBuffer`, optionally with a timestamp [50].
4. Use SurfaceView, whose buffers SurfaceFlinger composes directly without an extra step [52].
5. Request low-latency decoding where the chip's decoder supports it (Android 11 and later) [51].

### Point 6: existing projects

| Project | Licence, 2026 activity | Safari guest by link, no account | Media path | Verdict |
|---|---|---|---|---|
| Chitchatter | GPL-2.0, December [87] | Yes per README, iOS 17.4+ [86] | P2P, TURN fallback [86] | Best web reuse or fork candidate (inferred) [86] |
| MiroTalk P2P | AGPLv3 [53], December [54] | Browser rooms; iPhone not confirmed [53] | P2P [53] | Interim or reference (inferred) [53] |
| Galene | MIT [55], 1.2.2 in November [56] | iPhone browsers supported [55]; guest access unconfirmed | Server, built-in TURN [55] | Permissive server option (inferred) [55] |
| Nextcloud Talk | AGPL-3.0 [99], December [60] | Browser guest without account [59] | Topology not confirmed | Reuse if you already run Nextcloud (inferred) [59] |
| Element Call | AGPL-3.0 or commercial [58], December [57] | Not confirmed | LiveKit SFU [58] | Too much server for one-to-one (inferred) [58] |
| Jami | GPLv3+ [91], December (Android) [93] | No; Jami Web had no calls in November [92] | P2P [91] | Does not fit (inferred) [92] |
| Linphone (Android) | GPL-3.0 [100], December [61] | Not confirmed | Not checked | Does not fit (inferred) [61] |
| Signal | AGPL-3.0, December [97] | No (inferred) [62] | Not checked | Code reference only (inferred) [70] |
| SimpleX | AGPL-3.0, December [98] | No documented path (inferred) [63] | TURN by default, P2P optional [63] | Does not fit (inferred) [63] |
| Briar | GPL-3.0+, October [95] | No calls documented (inferred) [96] | – | Does not fit (inferred) [96] |
| Trystero | MIT, November [88] | Library | Used by Chitchatter [86] | Possible building block (inferred) [88] |
| PeerJS | MIT, February [89]; last release June 2025 [90] | Library | Not checked | Less active than Trystero (inferred) [88][89] |

**Verdict: build the native clients and reuse the web side.** The web projects provide no native media stack, and the native apps offer no confirmed Safari guest path (inferred) [53][62][86][92]. Hardware encoding was not checked for any project.

### Test before committing

1. On the Pixel, list the encoders libwebrtc offers, because the two readings of its H.264 filter disagree [4][84].
2. Identify the Core m generation: Broadwell encodes H.264 only with the full-feature Intel driver [21].
3. Measure the same 720p30 H.264 call natively and in Chromium on each device, recording watts and the active encoder.

## Abdeckung

1. Compare WebRTC stacks for a native one-to-one calling client on Linux and Android as of late 2026 by maturity, licence, binary size, hardware encode and decode…: teilweise belegt [1][2][3][4][5][6][7][8][9][10][11][12][13][14][15][16][72][73][74][75][76][77][78][79][80], es fehlt: Pacing, TWCC and the jitter buffer in libwebrtc were not checked on a fetched page; the video_coding listing showed no file named for a jitter buffer.; Linked per-ABI binary sizes are still missing for every stack; only the webrtc-sdk AAR and Arch libdatachannel package sizes were obtained.
2. Compare with the web approach (Chromium in app mode on Linux, Android WebView or Trusted Web Activity) on the same hardware (Intel Core m laptop of 2015/2016,…: teilweise belegt [17][18][19][20][21][22][23][24][25][26][27][28][81][82][84], es fehlt: Actual hardware encoder use per codec in Android WebView, Chrome and Vanadium, and Vanadium-specific flags, remain unconfirmed.; No measurement of native against browser video call power was found; a new watts search and a Crossref query returned nothing direct.
3. Which codec and settings give the best quality per watt for one-to-one WebRTC calls between an Intel Core m laptop of 2015/2016, an AMD RX 6800 XT desktop, a P…: teilweise belegt [21][22][29][30][31][32][33][34][35][36][37][38][83][85], es fehlt: Tensor G3 hardware encode for VP9, H.264 and HEVC in WebRTC is unconfirmed by any fetched page; the Android Authority spec page returned 403.; Which codecs iPhone Safari offers for sending and encodes in hardware is unconfirmed; the WebKit source read and one search did not settle it.; No power or quality measurement was found for codecs, 720p against 1080p, or 30 against 60 fps on these devices.
4. How do echo cancellation, noise suppression and automatic gain work on Linux with PipeWire (webrtc-audio-processing module) and on Android 16/17 (platform effe…: teilweise belegt [39][40][41][42][43][44][45][46][65][66][67][68][69][70][71], es fehlt: No quality comparison of platform, PipeWire and browser processing was found in the pages read, and no Pixel 8 Pro, Tensor G3 or GrapheneOS echo evidence; the brief also lists an earlier Pixel 8 search as already tried.; Android 16/17-specific audio changes and AAudio behaviour beyond Chromium's use were not checked.; Linux browser processing (Chromium or Firefox getUserMedia) was not checked, and whether AEC3 or AECM is what libwebrtc's software path runs on Android was not established from source.
5. How is a zero-copy path from camera to encoder and from decoder to screen built: PipeWire camera or V4L2 with DMA-BUF, VA-API, Wayland subsurfaces and overlay…: teilweise belegt [47][48][49][50][51][52], es fehlt: Importing DMA-BUF frames into VA-API, MJPEG decode through VA-API and VA-API format conversion have no fetched source; one search was inconclusive and docs.pipewire.org/page_dma_buf.html returned 404.; CameraX feeding a MediaCodec input surface alongside a preview was not researched; only Camera2 was covered.
6. Which existing open source calling projects already come close (for example MiroTalk P2P, Jami, Linphone, Element Call, Galene, Nextcloud Talk, Signal call lin…: belegt [53][54][55][56][57][58][59][60][61][62][63][64][86][87][88][89][90][91][92][93][94][95][96][97][98][99][100]

## Widersprüche

- Two readings of libwebrtc's Android encoder factory disagree: [4] says any hardware-accelerated encoder is accepted on Android 10 and later, while [84] says VP8, VP9 and H.264 are filtered by vendor prefix and only AV1 and H.265 use the general check, so H.264 on Tensor G3 is uncertain.
- Chromium's documentation says AcceleratedVideoEncoder enables hardware encoding [20], but a lower-ranked community test on Lunar Lake found WebRTC H.264 still not power efficient with that flag [81].
- libwebrtc defaults to hardware echo cancellation on Android when available [65], while LiveKit's Rust crate 0.8.1 defaults to software because it considers hardware unreliable [45]; upstream is preferred here.
- The H.265 intent-to-ship planned WebRTC support for milestone 136 [24], while the encoder factory source is read as keeping H.265 sending disabled unless feature switches are on [82].
- LiveKit's build script points to H.264 only for VA-API [1], while its README lists H.264 and H.265 on AMD under Linux [77].

## Lücken und nicht Geprüftes

- Point 1 (partly covered): pacing, TWCC and the jitter buffer in libwebrtc were not checked on a fetched page; the video_coding listing showed no file named for a jitter buffer.
- Point 1: linked per-ABI binary sizes are missing for every stack; only package sizes were obtained.
- Point 1: the licence of GStreamer core, webrtcbin and webrtcdsp, and MediaCodec encoding in GStreamer on Android, were not confirmed.
- Point 1: interoperability with iPhone Safari was not checked for any stack.
- Point 2 (partly covered): actual hardware encoder use per codec in Android WebView, Chrome and Vanadium, and any Vanadium-specific flags, remain unconfirmed; the source was read but the WebRTC call path was not traced.
- Point 2: no measurement of native against browser call power was found; a watts search and a Crossref query returned nothing direct.
- Point 2: the only Linux WebRTC hardware encoding test is from Lunar Lake, not from a Core m or RX 6800 XT.
- Point 2: Wayland and driver flags for Chromium app mode on KDE were not established, because the Arch wiki denied access and the Chromium documentation extract gave no Wayland guidance.
- Point 3 (partly covered): Tensor G3 hardware encoding of VP9, H.264 and HEVC in WebRTC is unconfirmed by any fetched page; the Android Authority specification page returned 403.
- Point 3: which codecs iPhone Safari offers for sending and encodes in hardware is unconfirmed; the WebKit source and one search did not settle it.
- Point 3: no power or quality measurement was found for hardware codecs, 720p against 1080p, or 30 against 60 fps on these devices.
- Point 3: the RX 6800 XT codec data rests on one Wikipedia page, and whether Broadwell is better served by the older i965 driver was not checked.

## Quellen

1. livekit/rust-sdks webrtc-sys/build.rs: https://raw.githubusercontent.com/livekit/rust-sdks/HEAD/webrtc-sys/build.rs (ohne Datum; abgerufen 2026-12-25)
2. GitHub API: livekit/rust-sdks releases: https://api.github.com/repos/livekit/rust-sdks/releases?per_page=6 (Stand 2026-12-21; abgerufen 2026-12-25)
3. GitHub API: shiguredo-webrtc-build releases: https://api.github.com/repos/shiguredo-webrtc-build/webrtc-build/releases?per_page=1 (Stand 2026-12-16; abgerufen 2026-12-25)
4. HardwareVideoEncoderFactory.java: https://webrtc.googlesource.com/src/+/refs/heads/main/sdk/android/api/org/webrtc/HardwareVideoEncoderFactory.java (ohne Datum; abgerufen 2026-12-25)
5. GStreamer 1.28 release notes: https://gstreamer.freedesktop.org/releases/1.28/ (Stand 2026-12-10; abgerufen 2026-12-25)
6. rtpgccbwe: https://gstreamer.freedesktop.org/documentation/rsrtp/rtpgccbwe.html (ohne Datum; abgerufen 2026-12-25)
7. webrtcdsp: https://gstreamer.freedesktop.org/documentation/webrtcdsp/webrtcdsp.html (ohne Datum; abgerufen 2026-12-25)
8. Arch package search (JSON): https://archlinux.org/packages/search/json/?name=libdatachannel&name=webkitgtk-6.0&name=gst-plugin-webrtc&name=gst-plugins-bad-libs&name=gst-plugin-rswebrtc&name=gst-plugin-rsrtp (Stand 2026-12-08; abgerufen 2026-12-25)
9. str0m README: https://raw.githubusercontent.com/algesten/str0m/HEAD/README.md (ohne Datum; abgerufen 2026-12-25)
10. webrtc-rs/webrtc README: https://raw.githubusercontent.com/webrtc-rs/webrtc/HEAD/README.md (ohne Datum; abgerufen 2026-12-25)
11. webrtc-rs/rtc README: https://raw.githubusercontent.com/webrtc-rs/rtc/HEAD/README.md (ohne Datum; abgerufen 2026-12-25)
12. libdatachannel C API documentation: https://raw.githubusercontent.com/paullouisageneau/libdatachannel/HEAD/DOC.md (ohne Datum; abgerufen 2026-12-25)
13. libdatachannel README: https://raw.githubusercontent.com/paullouisageneau/libdatachannel/HEAD/README.md (ohne Datum; abgerufen 2026-12-25)
14. pion/interceptor README: https://raw.githubusercontent.com/pion/interceptor/HEAD/README.md (ohne Datum; abgerufen 2026-12-25)
15. GitHub API: pion/webrtc latest release: https://api.github.com/repos/pion/webrtc/releases/latest (Stand 2026-12-13; abgerufen 2026-12-25)
16. WPE FAQ: https://wpewebkit.org/about/faq.html (ohne Datum; abgerufen 2026-12-25)
17. media/base/media_switches.cc (Chromium HEAD): https://raw.githubusercontent.com/chromium/chromium/HEAD/media/base/media_switches.cc (ohne Datum; abgerufen 2026-12-25)
18. vaapi_video_encode_accelerator.cc (Chromium HEAD): https://raw.githubusercontent.com/chromium/chromium/HEAD/media/gpu/vaapi/vaapi_video_encode_accelerator.cc (ohne Datum; abgerufen 2026-12-25)
19. vaapi_wrapper.cc (Chromium HEAD): https://raw.githubusercontent.com/chromium/chromium/HEAD/media/gpu/vaapi/vaapi_wrapper.cc (ohne Datum; abgerufen 2026-12-25)
20. VA-API (Chromium docs): https://chromium.googlesource.com/chromium/src/+/HEAD/docs/gpu/vaapi.md (ohne Datum; abgerufen 2026-12-25)
21. Intel Media Driver README: https://raw.githubusercontent.com/intel/media-driver/HEAD/README.md (ohne Datum; abgerufen 2026-12-25)
22. Video Core Next: https://en.wikipedia.org/wiki/Video_Core_Next (ohne Datum; abgerufen 2026-12-25)
23. ndk_video_encode_accelerator.cc (Chromium HEAD): https://raw.githubusercontent.com/chromium/chromium/HEAD/media/gpu/android/ndk_video_encode_accelerator.cc (ohne Datum; abgerufen 2026-12-25)
24. Intent to Ship: H265 (HEVC) codec support in WebRTC: https://groups.google.com/a/chromium.org/g/blink-dev/c/3h8lL8a377c (Stand 2025-03-03; abgerufen 2026-12-25)
25. Trusted Web Activity: https://developer.chrome.com/docs/android/trusted-web-activity (ohne Datum; abgerufen 2026-12-25)
26. Is Google Meet or Microsoft Teams Greener? Measuring the Energy Cost of Video Calls: https://luiscruz.github.io/course_sustainableSE/2026/p1_measuring_software/g20_Teams_vs_Meet_Web.html (Stand 2026; abgerufen 2026-12-25)
27. FaceTime vs WhatsApp video call energy: https://luiscruz.github.io/course_sustainableSE/2026/p1_measuring_software/g6_FaceTime-WhatsApp.html (Stand 2026; abgerufen 2026-12-25)
28. Optimizing WebRTC Power Consumption (Markus Handell): https://webrtchacks.com/optimizing-webrtc-power-consumption-markus-handell/ (Stand 2022-02-22; abgerufen 2026-12-25)
29. RFC 7742: WebRTC Video Processing and Codec Requirements: https://www.rfc-editor.org/rfc/rfc7742.html (Stand 2016-03; abgerufen 2026-12-25)
30. Safari 18 Release Notes: https://developer.apple.com/tutorials/data/documentation/safari-release-notes/safari-18-release-notes.md (Stand 2024-09-16; abgerufen 2026-12-25)
31. WebKit Bugzilla 311593: https://bugs.webkit.org/show_bug.cgi?id=311593 (Stand 2026-05-19; abgerufen 2026-12-25)
32. Adopting AV1 for Real-Time Communication (RTC) at Meta: https://engineering.fb.com/2026/06/22/video-engineering/adopting-av1-for-real-time-communication-rtc-meta/ (Stand 2026-06-22; abgerufen 2026-12-25)
33. Evaluation of GPU Video Encoder for Low-Latency Real-Time 4K UHD Encoding: https://arxiv.org/html/2511.18688v2 (Stand 2025-11; abgerufen 2026-12-25)
34. webrtc video/config/simulcast.cc (mirror): https://raw.githubusercontent.com/webrtc-mirror/webrtc/HEAD/video/config/simulcast.cc (ohne Datum; abgerufen 2026-12-25)
35. RFC 7587: RTP Payload Format for Opus: https://www.rfc-editor.org/rfc/rfc7587.html (Stand 2015-06; abgerufen 2026-12-25)
36. MediaStreamTrack Content Hints: https://www.w3.org/TR/mst-content-hint/ (Stand 2025-09-19; abgerufen 2026-12-25)
37. WebKit RTCRtpSendParameters.idl: https://raw.githubusercontent.com/WebKit/WebKit/HEAD/Source/WebCore/Modules/mediastream/RTCRtpSendParameters.idl (ohne Datum; abgerufen 2026-12-25)
38. Safari 26.0 Release Notes: https://developer.apple.com/tutorials/data/documentation/safari-release-notes/safari-26-release-notes.md (Stand 2025-09-15; abgerufen 2026-12-25)
39. PipeWire: Echo Cancel module: https://docs.pipewire.org/page_module_echo_cancel.html (ohne Datum; abgerufen 2026-12-25)
40. PipeWire meson.build: https://raw.githubusercontent.com/PipeWire/pipewire/HEAD/meson.build (ohne Datum; abgerufen 2026-12-25)
41. aec-webrtc.cpp: https://raw.githubusercontent.com/PipeWire/pipewire/HEAD/spa/plugins/aec/aec-webrtc.cpp (ohne Datum; abgerufen 2026-12-25)
42. chromium media/webrtc/helpers.cc: https://raw.githubusercontent.com/chromium/chromium/HEAD/media/webrtc/helpers.cc (ohne Datum; abgerufen 2026-12-25)
43. Android: pre-processing effects: https://source.android.com/docs/core/audio/implement-pre-processing (ohne Datum; abgerufen 2026-12-25)
44. JavaAudioDeviceModule.java: https://raw.githubusercontent.com/webrtc-sdk/webrtc/HEAD/sdk/android/api/org/webrtc/audio/JavaAudioDeviceModule.java (ohne Datum; abgerufen 2026-12-25)
45. livekit 0.8.1 platform_audio/processing.rs: https://docs.rs/crate/livekit/0.8.1/source/src/platform_audio/processing.rs (ohne Datum; abgerufen 2026-12-25)
46. oboe Definitions.h: https://raw.githubusercontent.com/google/oboe/HEAD/include/oboe/Definitions.h (ohne Datum; abgerufen 2026-12-25)
47. spa/plugins/v4l2/v4l2-utils.c: https://raw.githubusercontent.com/PipeWire/pipewire/HEAD/spa/plugins/v4l2/v4l2-utils.c (ohne Datum; abgerufen 2026-12-25)
48. More KMS offloading, with overlay planes: https://planet.kde.org/xavers-blog-2025-10-23-more-kms-offloading-with-overlay-planes/ (Stand 2025-10-23; abgerufen 2026-12-25)
49. Use multiple camera streams simultaneously: https://developer.android.com/media/camera/camera2/multiple-camera-streams-simultaneously (ohne Datum; abgerufen 2026-12-25)
50. MediaCodec API reference: https://developer.android.com/reference/android/media/MediaCodec (ohne Datum; abgerufen 2026-12-25)
51. Low-latency decoding in MediaCodec: https://source.android.com/docs/core/media/low-latency-media (ohne Datum; abgerufen 2026-12-25)
52. SurfaceView and GLSurfaceView: https://source.android.com/docs/core/graphics/arch-sv-glsv (ohne Datum; abgerufen 2026-12-25)
53. miroslavpejic85/mirotalk: https://github.com/miroslavpejic85/mirotalk (ohne Datum; abgerufen 2026-12-25)
54. GitHub API: mirotalk commits: https://api.github.com/repos/miroslavpejic85/mirotalk/commits?per_page=2 (Stand 2026-12-25; abgerufen 2026-12-25)
55. Galene: https://galene.org/ (ohne Datum; abgerufen 2026-12-25)
56. Galene CHANGES: https://raw.githubusercontent.com/jech/galene/HEAD/CHANGES (Stand 2026-11-09; abgerufen 2026-12-25)
57. GitHub API: element-call releases: https://api.github.com/repos/element-hq/element-call/releases?per_page=2 (Stand 2026-12-17; abgerufen 2026-12-25)
58. element-hq/element-call: https://github.com/element-hq/element-call (ohne Datum; abgerufen 2026-12-25)
59. Join a call or chat as guest: https://docs.nextcloud.com/server/stable/user_manual/en/talk/guest.html (ohne Datum; abgerufen 2026-12-25)
60. GitHub API: spreed releases: https://api.github.com/repos/nextcloud/spreed/releases?per_page=3 (Stand 2026-12-18; abgerufen 2026-12-25)
61. GitHub API: linphone-android releases: https://api.github.com/repos/BelledonneCommunications/linphone-android/releases?per_page=2 (Stand 2026-12-22; abgerufen 2026-12-25)
62. Improving Private Signal Calls: Call Links & More: https://signal.org/blog/call-links/ (Stand 2024-11-11; abgerufen 2026-12-25)
63. SimpleX: Audio and Video Calls: https://raw.githubusercontent.com/simplex-chat/simplex-chat/stable/docs/guide/audio-video-calls.md (ohne Datum; abgerufen 2026-12-25)
64. Jami Web - Second Preview Now Available!: https://jami.net/jami-web-preview-2/ (Stand 2026-11-13; abgerufen 2026-12-25)
65. JavaAudioDeviceModule.java: https://webrtc.googlesource.com/src/+/refs/heads/main/sdk/android/api/org/webrtc/audio/JavaAudioDeviceModule.java (ohne Datum; abgerufen 2026-12-25)
66. WebRtcAudioEffects.java: https://webrtc.googlesource.com/src/+/refs/heads/main/sdk/android/src/java/org/webrtc/audio/WebRtcAudioEffects.java (ohne Datum; abgerufen 2026-12-25)
67. webrtc_voice_engine.cc: https://webrtc.googlesource.com/src/+/refs/heads/main/media/engine/webrtc_voice_engine.cc (ohne Datum; abgerufen 2026-12-25)
68. audio_manager_android.cc: https://raw.githubusercontent.com/chromium/chromium/HEAD/media/audio/android/audio_manager_android.cc (ohne Datum; abgerufen 2026-12-25)
69. AudioConfig.java: https://raw.githubusercontent.com/signalapp/ringrtc/HEAD/src/android/api/org/signal/ringrtc/AudioConfig.java (ohne Datum; abgerufen 2026-12-25)
70. AudioDeviceConfig.kt: https://raw.githubusercontent.com/signalapp/Signal-Android/HEAD/app/src/main/java/org/thoughtcrime/securesms/webrtc/audio/AudioDeviceConfig.kt (ohne Datum; abgerufen 2026-12-25)
71. AcousticEchoCanceler: https://developer.android.com/reference/kotlin/android/media/audiofx/AcousticEchoCanceler (ohne Datum; abgerufen 2026-12-25)
72. modules/congestion_controller/goog_cc - webrtc/src: https://webrtc.googlesource.com/src/+/HEAD/modules/congestion_controller/goog_cc/ (ohne Datum; abgerufen 2026-12-25)
73. modules/video_coding - webrtc/src: https://webrtc.googlesource.com/src/+/HEAD/modules/video_coding/ (ohne Datum; abgerufen 2026-12-25)
74. modules/audio_processing/aec3 - webrtc/src: https://webrtc.googlesource.com/src/+/HEAD/modules/audio_processing/aec3/ (ohne Datum; abgerufen 2026-12-25)
75. WebRtcAudioEffects.java: https://webrtc.googlesource.com/src/+/HEAD/sdk/android/src/java/org/webrtc/audio/WebRtcAudioEffects.java (ohne Datum; abgerufen 2026-12-25)
76. modules/video_coding/codecs - webrtc/src: https://webrtc.googlesource.com/src/+/HEAD/modules/video_coding/codecs/ (ohne Datum; abgerufen 2026-12-25)
77. livekit/rust-sdks README: https://raw.githubusercontent.com/livekit/rust-sdks/HEAD/README.md (ohne Datum; abgerufen 2026-12-25)
78. LiveKit Android Kotlin SDK README: https://raw.githubusercontent.com/livekit/client-sdk-android/HEAD/README.md (ohne Datum; abgerufen 2026-12-25)
79. Maven Central: io/github/webrtc-sdk/android/150.7871.10: https://repo1.maven.org/maven2/io/github/webrtc-sdk/android/150.7871.10/ (Stand 2026-12-08; abgerufen 2026-12-25)
80. Arch package search: libdatachannel: https://archlinux.org/packages/search/json/?name=libdatachannel (Stand 2026-11-10; abgerufen 2026-12-25)
81. omarchy discussion 6251: https://github.com/omacom/omarchy/discussions/6251 (Stand 2026-08-25; abgerufen 2026-12-25)
82. rtc_video_encoder_factory.cc: https://chromium.googlesource.com/chromium/src/+/HEAD/third_party/blink/renderer/platform/peerconnection/rtc_video_encoder_factory.cc (ohne Datum; abgerufen 2026-12-25)
83. Source code confirms Google Tensor G3 as the first smartphone SoC to have hardware-accelerated AV1 encoding support: https://www.notebookcheck.net/Source-code-confirms-Google-Tensor-G3-as-the-first-smartphone-SoC-to-have-hardware-accelerated-AV1-encoding-support.806980.0.html (Stand 2024-02-25; abgerufen 2026-12-25)
84. HardwareVideoEncoderFactory.java: https://webrtc.googlesource.com/src/+/HEAD/sdk/android/api/org/webrtc/HardwareVideoEncoderFactory.java (ohne Datum; abgerufen 2026-12-25)
85. LibWebRTCProviderCocoa.cpp: https://raw.githubusercontent.com/WebKit/WebKit/main/Source/WebCore/platform/mediastream/libwebrtc/LibWebRTCProviderCocoa.cpp (ohne Datum; abgerufen 2026-12-25)
86. Chitchatter README: https://raw.githubusercontent.com/jeremyckahn/chitchatter/HEAD/README.md (ohne Datum; abgerufen 2026-12-25)
87. GitHub API: jeremyckahn/chitchatter: https://api.github.com/repos/jeremyckahn/chitchatter (Stand 2026-12-22; abgerufen 2026-12-25)
88. GitHub API: dmotz/trystero: https://api.github.com/repos/dmotz/trystero (Stand 2026-11-13; abgerufen 2026-12-25)
89. GitHub API: peers/peerjs: https://api.github.com/repos/peers/peerjs (Stand 2026-02-27; abgerufen 2026-12-25)
90. GitHub API: PeerJS releases: https://api.github.com/repos/peers/peerjs/releases?per_page=3 (Stand 2025-06-07; abgerufen 2026-12-25)
91. Jami: https://jami.net/ (ohne Datum; abgerufen 2026-12-25)
92. Presenting Jami: Tim Berners-Lee: https://jami.net/tim-berners-lee/ (Stand 2026-11-17; abgerufen 2026-12-25)
93. F-Droid API: cx.ring: https://f-droid.org/api/v1/packages/cx.ring (Stand 2026-12-18; abgerufen 2026-12-25)
94. Flathub appstream: net.jami.Jami: https://flathub.org/api/v2/appstream/net.jami.Jami (Stand 2026-09-17; abgerufen 2026-12-25)
95. Briar (software) - Wikipedia: https://en.wikipedia.org/wiki/Briar_(software) (ohne Datum; abgerufen 2026-12-25)
96. Briar User Manual: https://briarproject.org/manual/ (ohne Datum; abgerufen 2026-12-25)
97. GitHub API: Signal-Android latest release: https://api.github.com/repos/signalapp/Signal-Android/releases/latest (Stand 2026-12-16; abgerufen 2026-12-25)
98. GitHub API: simplex-chat releases: https://api.github.com/repos/simplex-chat/simplex-chat/releases?per_page=2 (Stand 2026-12-18; abgerufen 2026-12-25)
99. GitHub API: nextcloud/spreed: https://api.github.com/repos/nextcloud/spreed (Stand 2026-12-25; abgerufen 2026-12-25)
100. GitHub API: linphone-android: https://api.github.com/repos/BelledonneCommunications/linphone-android (Stand 2026-12-22; abgerufen 2026-12-25)

## Methode

- Plan opus/low, 0,13 USD; Tiefe deep vorgegeben
- Recherche: 9 Rechercheure sonnet/medium, 43 Suchen, 240 Runden, 2,83 USD; ohne Ergebnis: KWin overlay plane default in current Plasma 6 releases (Budget des Aufrufs erschöpft (mehr mit --budget) (error_max_budget_usd))
- Runden: 2, davon Nachrecherche 1 (4 Rechercheure); gelesene Seiten: 154
- Prüfung opus/low, 0,15 USD: Most weaknesses are missing parts of partial points, which the program already follows up. Two issues remain: the sources conflict on hardware versus software echo cancellation on Android, and the KWin overlay-plane claim rests on one October 2025 post that later Plasma releases may have overtaken. Nachrecherchen: 2
- Bericht opus/medium, 0,42 USD
- Befunde: 119, davon 106 geprüft, 13 abgeleitet, 0 nicht geprüft; Quellen: 100
- Rohdaten: ~/.cache/claude-research/20261225-190722-goal-choose-the-media-stack-for-a-very-l
