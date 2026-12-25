# SPDX-License-Identifier: GPL-3.0-or-later
PREFIX ?= $(HOME)/.local
BINDIR = $(PREFIX)/bin
MODIR = $(PREFIX)/share/locale/de/LC_MESSAGES
JOBS ?= 4
CARGO = cargo
BOX = tests/box.sh
# The container's gettext 0.23 does not know Rust; its C parser finds the same string literals
# and only complains about lifetimes.
XGETTEXT = xgettext -L C --from-code=UTF-8 --keyword=gettext --keyword=pgettext:1c,2 \
	--add-comments=Translators --package-name=lalia src/main.rs src/net.rs

.PHONY: build install uninstall check check-unit check-text check-call check-browsers pot

build:
	$(CARGO) build --release --locked -j$(JOBS)

install: build
	install -Dm755 target/release/lalia $(BINDIR)/lalia
	install -d $(MODIR)
	msgfmt --check -o $(MODIR)/lalia.mo po/de.po

uninstall:
	rm -f $(BINDIR)/lalia $(MODIR)/lalia.mo

# Everything below runs in a container and needs nothing but podman and make on this computer.
check: check-unit check-text check-call check-browsers

check-unit:
	$(BOX) online cargo fetch --locked
	$(BOX) offline cargo test --release --locked --offline -j$(JOBS)

check-text: check-unit
	$(BOX) offline cargo fmt --check
	$(BOX) offline cargo clippy --release --locked --offline -j$(JOBS) --all-targets -- -D warnings
	$(BOX) offline shellcheck tests/box.sh tests/net.sh
	$(BOX) offline msgfmt --check -o /dev/null po/de.po
	$(BOX) offline sh -c '$(XGETTEXT) -o /tmp/lalia.pot 2>/tmp/xgettext.log || { cat /tmp/xgettext.log; exit 1; }; msgcmp po/de.po /tmp/lalia.pot'

# The calls are measured, so nothing else may run beside them.
check-call: check-text
	$(BOX) offline cargo build --release --locked --offline -j$(JOBS)
	$(BOX) offline python3 tests/test_page.py
	$(BOX) offline bash -c '. tests/net.sh && python3 tests/call.py chromium-540 chromium-720'

# Not measured, so these two may run side by side.
check-browsers: check-call
	$(MAKE) -j2 check-firefox check-webkit

check-firefox check-webkit: check-%:
	$(BOX) offline bash -c '. tests/net.sh && python3 tests/call.py $*'

pot:
	$(XGETTEXT) -o po/lalia.pot
