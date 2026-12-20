# Nitrogen Launcher

A controller-oriented Linux game launcher for Sway and Wayland.
The Wayland application ID is `org.kofuk.NitrogenLauncher`.
The current development preview opens a Slint window and initializes the
SDL3 gamepad subsystem. Game launching and controller navigation are pending.

## Development in Codespaces

Rebuild the dev container after changing its image. The container starts a
1920×1080 headless Sway session with WayVNC and noVNC. Keep port 6080 private.
Open its forwarded URL with the path `/vnc.html?autoconnect=1&resize=scale`.
The VNC server on port 5900 only needs to be reachable inside the container.

From a Bash terminal at the repository root:

```bash
source .devcontainer/env.sh
cargo run --locked
```

The environment script connects the terminal to the development desktop.
SDL3 is compiled from the locked source dependency with CMake and linked
statically. The first build can take several minutes. Slint uses Wayland
and software rendering. Mark translatable UI strings with `@tr`.

Use Super+Escape to return to HOME, Super+Enter to open foot, and
Super+Shift+Q to close the focused window.

To inspect the desktop or capture the current frame:

```bash
swaymsg -t get_outputs
grim /tmp/nitrogen.png
```

If the desktop is unavailable, run `bash .devcontainer/start-desktop.sh`,
inspect `/tmp/nitrogen-runtime-$(id -u)/desktop.log`, then source the
environment script again.

## Checks

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```
