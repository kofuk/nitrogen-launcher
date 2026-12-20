#!/usr/bin/env bash
set -euo pipefail

config_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
export XDG_RUNTIME_DIR="/tmp/nitrogen-runtime-$(id -u)"
mkdir -p "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"

# Software rendering lets Sway run without a GPU or a privileged container.
export WLR_BACKENDS=headless
export WLR_HEADLESS_OUTPUTS=1
export LIBGL_ALWAYS_SOFTWARE=1
export SLINT_BACKEND=winit-software
export WLR_LIBINPUT_NO_DEVICES=1
export WLR_RENDERER=pixman
export XDG_CURRENT_DESKTOP=sway

# Keep repeated postStart/manual calls from creating another desktop.
nohup flock --nonblock --close "$XDG_RUNTIME_DIR/desktop.lock" \
    dbus-run-session -- sway --config "$config_dir/sway.conf" \
    >>"$XDG_RUNTIME_DIR/desktop.log" 2>&1 </dev/null &

echo "Desktop startup requested. Log: $XDG_RUNTIME_DIR/desktop.log"
