#!/usr/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Puts the program together with another window: everything from src/ as it is, except window.rs.
#   tools/window-trial/stage.sh wayland|slint
# The result lies in target/window-trial/NAME and is built like the program itself.
set -euo pipefail
case ${1:-} in
wayland) dependencies='pangocairo = "0.22"
svgtypes = "0.16"
calloop = "0.14"
calloop-wayland-source = "0.4"' ;;
slint) dependencies='raw-window-handle = "0.6"
slint = { version = "=1.18.1", default-features = false, features = ["std", "compat-1-2", "backend-winit-wayland", "renderer-femtovg", "raw-window-handle-06"] }

[build-dependencies]
slint-build = "=1.18.1"' ;;
*)
    echo "Usage: tools/window-trial/stage.sh wayland|slint" >&2
    exit 2
    ;;
esac
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
to=target/window-trial/$1
rm -rf "$to/src"
mkdir -p "$to/src"
# Links, so that nothing is copied and a change in src/ counts at once.
for file in src/*.rs; do
    [[ $file == src/window.rs ]] || ln -s "../../../../$file" "$to/src/"
done
trial=../../../../tools/window-trial
ln -s "$trial/$1.rs" "$to/src/window.rs"
ln -s "$trial/common.rs" "$trial/layers.rs" "$to/src/"
if [[ $1 == slint ]]; then
    ln -s "$trial/call.slint" "$to/src/"
    printf 'fn main() {\n    slint_build::compile("src/call.slint").expect("call.slint");\n}\n' >"$to/build.rs"
fi
# The same versions of everything the program has already.
[[ -e $to/Cargo.lock ]] || cp Cargo.lock "$to/"
{
    sed -e "s/^name = \"amsel\"/name = \"amsel-$1\"/" -e '/^gtk = /d' -e '/^\[lints/,/^$/d' \
        -e 's|path = "core"|path = "../../../core"|' \
        -e '/^\[profile/,$d' Cargo.toml
    cat <<END
smithay-client-toolkit = { version = "0.21", features = ["system"] }
wayland-backend = { version = "0.3", features = ["client_system"] }
wayland-client = "0.31"
wayland-protocols = { version = "0.32", features = ["client", "staging"] }
$dependencies

[profile.release]
lto = "thin"

[workspace]
END
} >"$to/Cargo.toml"
