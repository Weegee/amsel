# SPDX-License-Identifier: GPL-3.0-or-later
PREFIX ?= $(HOME)/.local
BINDIR = $(PREFIX)/bin
ICONDIR = $(PREFIX)/share/icons/hicolor/scalable/apps
DARKICONDIR = $(PREFIX)/share/icons/breeze-dark/apps/48
MODIR = $(PREFIX)/share/locale/de/LC_MESSAGES
JOBS ?= 4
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
	--add-comments=Translators --package-name=amsel src/main.rs src/net.rs

.PHONY: build install uninstall check check-unit check-text check-call check-browsers check-deps fuzz page mlkem measure pot

build:
	$(CARGO) build --release --locked -j$(JOBS)

install: build
	install -Dm755 target/release/amsel $(BINDIR)/amsel
	install -Dm644 data/amsel.svg $(ICONDIR)/amsel.svg
	install -Dm644 data/amsel-dark.svg $(DARKICONDIR)/amsel.svg
	install -d $(MODIR)
	msgfmt --check -o $(MODIR)/amsel.mo po/de.po

uninstall:
	rm -f $(BINDIR)/amsel $(MODIR)/amsel.mo $(ICONDIR)/amsel.svg $(DARKICONDIR)/amsel.svg

# Everything below runs in a container and needs nothing but podman and make on this computer.
check: check-deps check-unit check-text check-call check-browsers

# Known vulnerabilities, licences and sources of the dependencies; needs the network.
check-deps:
	$(BOX) online tests/deps.sh

# Not part of check. Finds are kept in target/fuzz/ and never committed.
fuzz:
	$(BOX) online cargo fetch --locked --manifest-path fuzz/Cargo.toml
	$(BOX) offline env RUSTFLAGS='$(FUZZ_FLAGS)' cargo build --release --locked --offline -j$(JOBS) \
		--manifest-path fuzz/Cargo.toml --target $(FUZZ_TARGET) --target-dir target/box/fuzz
	$(BOX) offline sh -c 'set -e; for name in first_packet signed_packet; do \
		mkdir -p target/fuzz/$$name; \
		target/box/fuzz/$(FUZZ_TARGET)/release/$$name -max_total_time=$(FUZZ_SECONDS) -max_len=600 \
			-artifact_prefix=target/fuzz/ target/fuzz/$$name; done'

check-unit:
	$(BOX) online cargo fetch --locked
	$(BOX) offline cargo test --release --locked --offline -j$(JOBS)

check-text: check-unit
	$(BOX) offline python3 tools/page-policy.py --check
	$(BOX) offline python3 tools/build-mlkem.py --check
	$(BOX) offline cargo fmt --check
	$(BOX) offline cargo clippy --release --locked --offline -j$(JOBS) --all-targets -- -D warnings
	$(BOX) offline shellcheck tests/box.sh tests/net.sh tests/deps.sh
	$(BOX) offline msgfmt --check -o /dev/null po/de.po
	$(BOX) offline sh -c '$(XGETTEXT) -o /tmp/amsel.pot 2>/tmp/xgettext.log || { cat /tmp/xgettext.log; exit 1; }; msgcmp po/de.po /tmp/amsel.pot'

# The calls are measured, so nothing else may run beside them.
check-call: check-text
	$(BOX) offline cargo build --release --locked --offline -j$(JOBS)
	$(BOX) offline python3 tests/test_page.py
	$(BOX) offline python3 tools/render-views.py --check
	$(BOX) offline bash -c '. tests/net.sh && python3 tests/call.py chromium-540 chromium-720'

# Not measured, so these two may run side by side.
check-browsers: check-call
	$(MAKE) -j2 check-firefox check-webkit

check-firefox check-webkit: check-%:
	$(BOX) offline bash -c '. tests/net.sh && python3 tests/call.py $*'

# Three runs each with mean and spread; compare two states with tests/compare.py. Run nothing else.
measure:
	$(BOX) offline cargo build --release --locked --offline -j$(JOBS)
	$(BOX) offline bash -c '. tests/net.sh && python3 tests/call.py --runs 3 chromium-540 chromium-720 && \
		python3 tests/call.py --plain --runs 3 chromium-540'

# After a change to web/mlkem/ or to mlkem-native in tests/Containerfile; then “make page”.
mlkem:
	$(BOX) offline python3 tools/build-mlkem.py

# After every change to web/index.html.
page:
	python3 tools/page-policy.py

pot:
	$(XGETTEXT) -o po/amsel.pot
