# Nitrogen Launcher

A controller-oriented Linux game launcher for Sway and Wayland.
The Wayland application ID is `org.kofuk.NitrogenLauncher`.
The default mock backend simulates sessions without executing commands.
Select the Sway backend to launch real applications.

## Try the mock launcher

The default library is embedded from `dev/fixtures/applications.toml`.
To try your own library, supply a TOML file with an `[[applications]]`
table for each entry. Each entry needs a unique string ID (`id`), a
display name (`name`) and a `command`. The mock backend never runs this command.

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

## Try real applications on Sway

From the development desktop environment described above, run:

```bash
cargo run --locked -- --backend sway --fullscreen --applications dev/fixtures/sway.toml
```

Start on the HOME workspace. Select Terminal and press Enter to open foot.
Return with Super+Escape, then press Enter to resume the existing workspace.
Delete followed by Enter requests closure of the session's windows.
In a separate terminal with the same environment, `swaymsg 'workspace HOME'`
also works if the browser intercepts Super+Escape.

Only use trusted TOML files. The Sway backend executes each selected
`command` directly with its optional `args` array. The first window defaults
to fullscreen. Use `fullscreen = false` to leave its state unchanged.
`launch_timeout` defaults to 30 seconds.

### Window ownership

The launcher allocates a free `APP:<number>` workspace per session.
By default, all application windows there can be closed together.
Keep unrelated windows on a separate workspace.

For a stricter rule, add a table immediately after the application entry.
For example, the foot fixture sets its own Wayland application ID.

```toml
[applications.window_match]
app_id = "^nitrogen-test$"
```

Patterns use Rust regular expressions. Either `app_id` (Wayland) or `class`
(XWayland) can identify a window. If present, `title` must also match.
Use specific patterns. A title alone can match unrelated applications.

With a rule, only matching windows are managed. A new matching window on
HOME or another managed workspace can move to the application's workspace.
Windows that predate the launch are never moved by this rule. Conflicting
matches are excluded from automatic moves and close requests.

### Restarting the launcher

Live sessions are saved in `$XDG_DATA_HOME/nitrogen-launcher/sessions.json`
(default `~/.local/share/nitrogen-launcher/sessions.json`). Keep application
IDs stable. On restart the launcher checks the Sway socket identity and
requires at least one saved window ID on the original workspace. Launches
still waiting for their first window are not restored.

## Checks

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```
