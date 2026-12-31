# SPDX-License-Identifier: GPL-3.0-or-later
PREFIX ?= $(HOME)/.local
DESTDIR ?=
VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
# Release date of this version, so that the tarball does not depend on the day it is built.
RELEASED = $(shell sed -n 's/^\#\# $(VERSION) (\(.*\))$$/\1/p' CHANGELOG.md)
# What the release tarball holds. Not packaging/: its PKGBUILD pins the hash of this tarball.
DIST_PATHS = Cargo.lock Cargo.toml CHANGELOG.md LICENSE Makefile README.de.md README.md core data docs/de/troubles.md docs/development/design.md docs/troubles.md firewall fonts po relay src tests/vectors web
BINDIR = $(PREFIX)/bin
FONTDIR = $(PREFIX)/share/amsel/fonts
ICONDIR = $(PREFIX)/share/icons/hicolor/scalable/apps
DARKICONDIR = $(PREFIX)/share/icons/breeze-dark/apps/48
MODIR = $(PREFIX)/share/locale/de/LC_MESSAGES
APPDIR = $(PREFIX)/share/applications
MANDIR = $(PREFIX)/share/man
LIBDIR = $(PREFIX)/lib
POLKITDIR = $(PREFIX)/share/polkit-1/actions
# Containers of the checks side by side, and jobs of the compiler in them. Without JOBS from the
# caller the compiler takes as many as claude-jobs allows, where that is installed.
ifeq ($(origin JOBS),undefined)
CARGO_JOBS ?= $(or $(shell claude-jobs --no-load --mem=1 --max=6 2>/dev/null),$(JOBS))
endif
JOBS ?= 4
CARGO_JOBS ?= $(JOBS)
CARGO = cargo
BOX = tests/box.sh
FUZZ_SECONDS ?= 60
FUZZ_TARGET = x86_64-unknown-linux-gnu
# Coverage for libFuzzer with the stable compiler.
FUZZ_FLAGS = --cfg fuzzing -Cpasses=sancov-module -Cllvm-args=-sanitizer-coverage-level=4 \
	-Cllvm-args=-sanitizer-coverage-inline-8bit-counters -Cllvm-args=-sanitizer-coverage-pc-table \
	-Cllvm-args=-sanitizer-coverage-trace-compares -Ccodegen-units=1 -Cdebug-assertions
# The container's gettext 0.23 does not know Rust; its C parser finds the same string literals
# and only complains about lifetimes.
XGETTEXT = xgettext -L C --from-code=UTF-8 --keyword=gettext --keyword=pgettext:1c,2 \
	--add-comments=Translators --package-name=amsel src/contactcmd.rs src/health.rs src/logcmd.rs src/recordcmd.rs src/main.rs src/platform.rs src/relaycmd.rs src/view/tree.rs \
	src/contactwindow.rs src/relaywindow.rs src/sheet.rs src/view.rs src/view/contacts.rs src/view/servers.rs src/window.rs \
	src/firewall.rs src/font.rs relay/src/main.rs -

.PHONY: check-a11y build relay install uninstall check check-unit check-man check-text check-call check-binaries check-side check-views check-contacts check-outside check-window check-troubles check-calm check-browsers check-deps check-android apk check-apk fuzz page mlkem measure listening pot install-files dist

build:
	$(CARGO) build --release --locked -j$(JOBS)

# The program for a computer with a public address, see docs/outside.md.
relay:
	$(CARGO) build --release --locked -j$(JOBS) -p amsel-relay

install: build install-files

# Installs what is already built; packages set DESTDIR and PREFIX=/usr. What concerns the firewall opens
# nothing by itself. It needs root and a folder polkit knows, so it is left out below a home folder.
install-files:
	install -Dm755 target/release/amsel $(DESTDIR)$(BINDIR)/amsel
	install -Dm644 -t $(DESTDIR)$(FONTDIR) fonts/font/*.ttf fonts/font/*.otf fonts/raw/*.txt
	install -Dm644 data/io.github.Weegee.Amsel.desktop $(DESTDIR)$(APPDIR)/io.github.Weegee.Amsel.desktop
	install -Dm644 data/amsel.svg $(DESTDIR)$(ICONDIR)/amsel.svg
	install -Dm644 data/amsel-dark.svg $(DESTDIR)$(DARKICONDIR)/amsel.svg
ifneq ($(filter /usr /usr/local,$(PREFIX)),)
	install -Dm755 target/release/amsel-firewall $(DESTDIR)$(LIBDIR)/amsel/amsel-firewall
	install -d $(DESTDIR)$(POLKITDIR)
	sed 's|@LIBDIR@|$(LIBDIR)|' data/io.github.weegee.amsel.policy >$(DESTDIR)$(POLKITDIR)/io.github.weegee.amsel.policy
	chmod 644 $(DESTDIR)$(POLKITDIR)/io.github.weegee.amsel.policy
	install -Dm644 data/amsel.ufw $(DESTDIR)/etc/ufw/applications.d/amsel
	install -Dm644 data/amsel-firewalld.xml $(DESTDIR)$(LIBDIR)/firewalld/services/amsel.xml
endif
	install -d $(DESTDIR)$(MODIR)
	msgfmt --check -o $(DESTDIR)$(MODIR)/amsel.mo po/de.po
	install -d $(DESTDIR)$(MANDIR)/man1 $(DESTDIR)$(MANDIR)/de/man1
	sed 's/@VERSION@/$(VERSION)/' data/amsel.1 >$(DESTDIR)$(MANDIR)/man1/amsel.1
	sed 's/@VERSION@/$(VERSION)/' data/amsel.de.1 >$(DESTDIR)$(MANDIR)/de/man1/amsel.1
	chmod 644 $(DESTDIR)$(MANDIR)/man1/amsel.1 $(DESTDIR)$(MANDIR)/de/man1/amsel.1

# Tarball of the last commit for the Arch package, the same bytes every time.
dist:
	@test -n "$(RELEASED)" || { echo "make: error: CHANGELOG.md has no date for $(VERSION)" >&2; exit 1; }
	@mkdir -p dist
	@git -c tar.umask=0022 archive --format=tar --prefix=amsel-$(VERSION)/ --mtime="$(RELEASED) 00:00:00 +0000" \
		-o dist/amsel-$(VERSION).tar 'HEAD^{tree}' -- $(DIST_PATHS)
	@cd dist && sha256sum amsel-$(VERSION).tar | tee amsel-$(VERSION).tar.sha256

uninstall:
ifneq ($(filter /usr /usr/local,$(PREFIX)),)
	rm -f $(LIBDIR)/amsel/amsel-firewall $(POLKITDIR)/io.github.weegee.amsel.policy /etc/ufw/applications.d/amsel $(LIBDIR)/firewalld/services/amsel.xml
endif
	rm -f $(BINDIR)/amsel $(MODIR)/amsel.mo $(ICONDIR)/amsel.svg $(DARKICONDIR)/amsel.svg $(APPDIR)/io.github.Weegee.Amsel.desktop
	rm -f $(MANDIR)/man1/amsel.1 $(MANDIR)/de/man1/amsel.1
	rm -f $(addprefix $(FONTDIR)/,$(notdir $(wildcard fonts/font/*.ttf fonts/font/*.otf fonts/raw/*.txt)))

# Everything below runs in a container and needs nothing but podman and make on this computer.
# The measured calls come first and alone. The rest waits for events and then runs side by side,
# JOBS containers at a time. “-l” lifts a load limit from MAKEFLAGS: these containers mostly wait, and
# with such a limit a busy computer would run them one by one.
check: check-deps check-call
	$(MAKE) -j$(JOBS) -l -Otarget check-side
	tests/cache.sh keep

# Built dependencies of an earlier check, for a fresh work folder: see tests/cache.sh.
.PHONY: cache-fill
cache-fill:
	tests/cache.sh fill

# Known vulnerabilities, licences and sources of the dependencies; needs the network.
check-deps: cache-fill
	$(BOX) online tests/deps.sh

# Not part of check, for its own container of 5 GB. Run it after every change in core/.
check-android:
	AMSEL_BOX=android $(BOX) online cargo fetch --locked
	AMSEL_BOX=android $(BOX) offline env JOBS=$(JOBS) tests/android.sh

# The Android app, unsigned: target/android/app/outputs/apk/release/. Its container takes 10 GB.
apk:
	AMSEL_BOX=apk $(BOX) online env JOBS=$(JOBS) tests/apk.sh build

# Not part of check. Builds, then starts the app in an emulator, which needs /dev/kvm, and makes
# calls with the program and a browser. APP_CASES="NAME..." runs only these cases of the calls, so
# that two work folders can share the work; without it all of them run.
check-apk: apk
	$(BOX) online cargo fetch --locked
	$(BOX) offline cargo build --release --locked --offline -j$(JOBS)
	tests/app-call.sh $(APP_CASES)

# Not part of check. Finds are kept in target/fuzz/ and never committed.
fuzz:
	$(BOX) online cargo fetch --locked --manifest-path fuzz/Cargo.toml
	$(BOX) offline env RUSTFLAGS='$(FUZZ_FLAGS)' cargo build --release --locked --offline -j$(JOBS) \
		--manifest-path fuzz/Cargo.toml --target $(FUZZ_TARGET) --target-dir target/box/fuzz
	$(BOX) offline sh -c 'set -e; for name in first_packet signed_packet; do \
		mkdir -p target/fuzz/$$name; \
		target/box/fuzz/$(FUZZ_TARGET)/release/$$name -max_total_time=$(FUZZ_SECONDS) -max_len=600 \
			-artifact_prefix=target/fuzz/ target/fuzz/$$name; done'

# The same code as in the release, but without LTO: linking every test program with it took several
# minutes. The calls below and the package test the program with LTO.
check-unit: cache-fill
	$(BOX) online cargo fetch --locked
	$(BOX) offline env CARGO_PROFILE_RELEASE_LTO=off cargo test --release --locked --offline -j$(CARGO_JOBS) --workspace

check-text: check-unit
	$(BOX) offline python3 tools/build-troubles.py --check
	$(BOX) offline python3 tools/page-policy.py --check
	$(BOX) offline python3 tools/build-mlkem.py --check
	$(BOX) offline python3 tools/app-colours.py --check
	$(BOX) offline cargo fmt --all --check
	$(BOX) offline cargo clippy --release --locked --offline -j$(CARGO_JOBS) --workspace --all-targets -- -D warnings
	$(BOX) online cargo fetch --locked --manifest-path fuzz/Cargo.toml
	$(BOX) offline env RUSTFLAGS="--cfg fuzzing" cargo check --locked --offline -j$(CARGO_JOBS) --manifest-path fuzz/Cargo.toml --target-dir target/box/fuzz
	$(BOX) offline shellcheck tests/box.sh tests/android.sh tests/apk.sh tests/app-call.sh tools/sign-apk.sh tests/net.sh tests/deps.sh tests/noto.sh tests/cache.sh tests/cache-test.sh
	$(BOX) offline tests/cache-test.sh
	$(BOX) offline msgfmt --check -o /dev/null po/de.po
	$(BOX) offline sh -c 'python3 tools/build-troubles.py --strings | $(XGETTEXT) -o /tmp/amsel.pot 2>/tmp/xgettext.log || { cat /tmp/xgettext.log; exit 1; }; msgcmp po/de.po /tmp/amsel.pot'

# The calls are measured, so nothing else may run beside them.
check-call: check-text
	$(BOX) offline cargo build --release --locked --offline -j$(CARGO_JOBS)
	$(BOX) offline bash -c '. tests/net.sh && python3 tests/call.py chromium-540 chromium-720 moved'

# What the checks below run. Built once, before the first of them, and not changed while they run.
check-binaries: cache-fill
	$(BOX) online cargo fetch --locked
	$(BOX) offline cargo build --release --locked --offline -j$(CARGO_JOBS) --workspace
	$(BOX) offline cargo build --release --locked --offline -j$(CARGO_JOBS) -p amsel-core --example visit

# The guest page: what it does, and every view of it with both fonts.
check-views: check-page check-page-views check-page-noto

check-page: check-binaries
	$(BOX) offline bash -c '. tests/net.sh && python3 tests/test_page.py'

check-page-views: check-binaries
	$(BOX) offline env JOBS=$(JOBS) python3 tools/render-views.py --check

check-page-noto: check-binaries
	$(BOX) offline env JOBS=$(JOBS) tests/noto.sh python3 tools/render-views.py --check

# Program and app become contacts of each other and call.
check-contacts: check-binaries
	$(BOX) offline bash -c '. tests/net.sh && python3 tests/contacts.py'

# The man pages name every command and option of the help.
check-man: check-binaries
	$(BOX) offline python3 tests/man.py

# The window as a screen reader finds and works it, over the AT-SPI bus.
check-a11y: check-binaries
	$(BOX) offline bash -c '. tests/net.sh && dbus-run-session -- python3 tests/test_a11y.py'

# Calls through firewalls and routers, in networks which exist only inside the container.
check-outside: check-binaries
	$(BOX) networks python3 tests/outside.py

# A call through the window, on a screen and with sound devices which do not exist. One container for
# each entry of THEMES in tests/window.py, read from there so that a new one cannot be left out. Should
# the line change its form, window.py gets a name it does not know and runs all of them in one.
THEMES := $(or $(shell sed -n 's/^THEMES = (\(.*\))$$/\1/p' tests/window.py | tr -d '",'),all)
check-window: $(THEMES:%=check-window-%)
$(THEMES:%=check-window-%): check-window-%: check-binaries
	$(BOX) offline bash -c '. tests/net.sh && python3 tests/window.py $*'

# Devices, pictures and network fail one by one.
TROUBLES = troubles devices faults interrupted unheard
check-troubles: $(TROUBLES:%=check-trouble-%)

$(TROUBLES:%=check-trouble-%): check-trouble-%: check-binaries
	$(BOX) offline bash -c '. tests/net.sh && python3 tests/call.py $*'

# Not part of check: half an hour in which no trouble may be reported. Run it after a change to the rules.
check-calm:
	$(BOX) offline cargo build --release --locked --offline -j$(JOBS)
	$(BOX) offline bash -c '. tests/net.sh && python3 tests/call.py calm'

check-browsers: check-firefox check-webkit

check-firefox check-webkit: check-%: check-binaries
	$(BOX) offline bash -c '. tests/net.sh && python3 tests/call.py $*'

# Everything which is not measured. The long ones first, so that none of them starts last.
check-side: check-troubles check-window check-a11y check-page-views check-page-noto check-page check-contacts check-outside check-browsers check-man

# Three runs each with mean and spread; compare two states with tests/compare.py. Run nothing else.
measure:
	$(BOX) offline cargo build --release --locked --offline -j$(JOBS)
	$(BOX) offline bash -c '. tests/net.sh && python3 tests/call.py --runs 3 chromium-540 chromium-720 && \
		python3 tests/call.py --plain --runs 3 chromium-540'

# Sound pairs for the blind comparison of the noise removal, in target/listening/. Fetches 171 MB once.
RECORDINGS = https://datashare.ed.ac.uk/server/api/core/bitstreams
listening:
	$(BOX) online sh -c 'set -e; cargo fetch --locked; mkdir -p target/recordings; cd target/recordings; \
		test -e noisy.zip || { curl -fsSLo part $(RECORDINGS)/13c1bfbf-14a6-41db-9b41-8f7310f01ad5/content; mv part noisy.zip; }; \
		test -e logs.zip || { curl -fsSLo part $(RECORDINGS)/11185dc8-9cf1-405b-b858-35bd6a04aedd/content; mv part logs.zip; }'
	$(BOX) offline cargo build --release --locked --offline -j$(JOBS) -p amsel-core --example speech
	$(BOX) offline python3 tools/listening-test.py target/box/target/release/examples/speech \
		target/recordings/noisy.zip target/recordings/logs.zip target/listening

# After a change to web/mlkem/ or to mlkem-native in tests/Containerfile; then “make page”.
mlkem:
	$(BOX) offline python3 tools/build-mlkem.py

# After every change to web/index.html, core/troubles.json or its words in po/de.po.
page:
	python3 tools/build-troubles.py
	python3 tools/page-policy.py

pot:
	python3 tools/build-troubles.py --strings | $(XGETTEXT) -o po/amsel.pot
