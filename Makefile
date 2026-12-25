# SPDX-License-Identifier: GPL-3.0-or-later
PREFIX ?= $(HOME)/.local
BINDIR = $(PREFIX)/bin
JOBS ?= 4
CARGO = cargo
BOX = tests/box.sh

.PHONY: build install uninstall check check-unit check-text

build:
	$(CARGO) build --release --locked -j$(JOBS)

install: build
	install -Dm755 target/release/lalia $(BINDIR)/lalia

uninstall:
	rm -f $(BINDIR)/lalia

# Everything below runs in a container and needs nothing but podman and make on this computer.
check: check-unit check-text

check-unit:
	$(BOX) online cargo fetch --locked
	$(BOX) offline cargo test --release --locked --offline -j$(JOBS)

check-text: check-unit
	$(BOX) offline cargo fmt --check
	$(BOX) offline cargo clippy --release --locked --offline -j$(JOBS) --all-targets -- -D warnings
	$(BOX) offline shellcheck tests/box.sh
