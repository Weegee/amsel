# Amsel

One-to-one voice and video calls by link. The owner creates a link in a native program, sends it with any messenger, the other person opens it in a browser (Safari on iPhone, Chrome) or in the same program. Audio and video run peer to peer.

- Goals, in this order: works reliably and is trivially simple; best audio and video quality at the lowest bandwidth; lowest CPU, GPU and battery use; no server where that is possible. No group calls, no accounts, no chat.
- Desktop: Rust, Linux, Wayland, PipeWire, VA-API. Android (later): the same Rust core plus MediaCodec, Camera2 and a thin Kotlin UI. Guest: a small static page without third-party scripts.
- Connection: try direct first (address and certificate fingerprint in the link's fragment), then a tiny relay that only passes encrypted connection data. No TURN unless the user decides it.
- Background: `docs/development/konzept.md`, evidence in `docs/development/evidence/`. Statements marked (inferred) there are not proven.
- Separate from Prosopon (web version for FaceTime links): no shared code base, nothing about Apple's service here. Code may be copied from the user's own GPL project `prosopon-native` (media core).
- Public repository Weegee/amsel (since 2026-12-26, by the user): nothing private in files, commits or issues; the user allowed push and release on 2026-12-25. The guest page is also public in Weegee/amsel-guest (https://weegee.github.io/amsel-guest/) and must be updated there whenever it changes. Version 0.5.0, SemVer. The Arch package is built by p94-repo from `make dist` and `packaging/arch/PKGBUILD`. Licence GPL-3.0-or-later.
- Code, commits and commands in English; visible text through gettext in English and German. p94-hig applies to CLI, messages, docs, and later to windows and the guest page; no window or page design before the user has picked a variant.
- Call links, addresses and keys are private: never in logs, commits or test fixtures (use documentation addresses).
- The debug log (`src/debuglog.rs`, template of chezmoi-gui) writes only listed fields of Amsel's own `tracing` events: a new field goes into `FIELDS`, never one which can hold what a person typed, said or was sent. Secrets in its tests are put together while they run.
- Tests use generated pictures and sound only: no real camera or microphone, no window that takes the focus, no system changes.
- The guest page allows only its own script and style, WebAssembly for ML-KEM and one worker out of its own text: run `make page` after every change to `web/index.html`, and `make mlkem` first after a change to `web/mlkem/`.
- Picture and sound are always encrypted from end to end (`core/src/keys.rs`, `core/src/sframe.rs`, the same in `web/index.html`), without a switch or a fallback. `tests/vectors/agreement.json` ties both sides together; a change of the format raises `VERSION` in `core/src/link.rs` and in the page. Design: `docs/development/post-quantum.md`.
- `core/` (`amsel-core`) is the same on every device: no GStreamer, window, PipeWire or gettext in it. What a device brings is `media::Platform`, for Linux in `src/platform.rs`; errors leave the core as `Trouble` and get their words there. After a change in `core/` also run `make check-android` (NDK in its own container). See `docs/development/core.md`.
- Check with `make check`. It builds and tests in a container (`tests/box.sh`, podman), because SteamOS lacks the GStreamer headers; the calls run in real browsers without any network. A crash of the ICE library limits the guest's STUN username to 128 characters, see `core/src/link.rs`.
