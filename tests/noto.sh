#!/usr/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Inside the container: run a command with Noto Sans as the system's font, as on many Linux desktops.
# It is wider than the container's own font, so text which fits there can be cut off with it.
set -euo pipefail

mkdir -p "$HOME/.local/share/fonts"
cp /opt/noto/NotoSans-*.ttf "$HOME/.local/share/fonts/"
fc-cache >/dev/null
# Without this the run would only repeat the one with the container's own font.
[[ $(fc-match system-ui family) == "Noto Sans" ]] || {
    echo "BLOCKED: Noto Sans is not the system's font" >&2
    exit 3
}
exec "$@"
