# Nitrogen Launcher

A controller-oriented Linux game launcher for Sway and Wayland.
The Wayland application ID is `org.kofuk.NitrogenLauncher`.
The Home screen currently uses mock sessions. Launching an application
simulates a workspace switch and never executes the configured command.

## Try the mock launcher

The default library is embedded from `dev/fixtures/applications.toml`.
To try your own library, supply a TOML file with an `[[applications]]`
table for each entry. Each entry needs a unique string ID (`id`), a
display name (`name`) and a `command`. Other fields are currently ignored.

```bash
cargo run --locked -- --backend mock --fullscreen --applications dev/fixtures/applications.toml
```

| Action | Keyboard | Xbox controller |
| --- | --- | --- |
| Select | Up / Down | Left stick or D-pad |
| Launch, resume or confirm | Enter | A |
| Return home or cancel | Home / Escape | Guide / B |
| Request close | Delete | X |

Returning home preserves mock sessions until you close them or exit.
The controller must be available to SDL3 on the host running the launcher.
Use the keyboard over noVNC.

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
