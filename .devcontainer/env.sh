# Source this file in the Bash terminal that runs Cargo.
export XDG_RUNTIME_DIR="/tmp/nitrogen-runtime-$(id -u)"
export LIBGL_ALWAYS_SOFTWARE=1
export SLINT_BACKEND=winit-software
export XDG_CURRENT_DESKTOP=sway

# Read values as data, without evaluating shell code.
if ! mapfile -t session < "$XDG_RUNTIME_DIR/session" ||
    [[ ! -S "$XDG_RUNTIME_DIR/${session[0]:-}" || ! -S ${session[1]:-} || -z ${session[2]:-} ]]; then
    echo "Desktop unavailable. Check $XDG_RUNTIME_DIR/desktop.log." >&2
    return 1
fi
export WAYLAND_DISPLAY="${session[0]}"
export SWAYSOCK="${session[1]}"
export DBUS_SESSION_BUS_ADDRESS="${session[2]}"
unset session
