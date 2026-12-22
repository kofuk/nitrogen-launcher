# Nitrogen Launcher

A controller-oriented Linux game launcher for Sway and Wayland.
The Wayland application ID is `org.kofuk.NitrogenLauncher`.
The default mock backend simulates sessions without executing commands.
Select the Sway backend to launch real applications.

## Configuration

On startup, Nitrogen Launcher creates missing files from the embedded
[settings](assets/defaults/config.toml) and [application library](assets/defaults/applications.toml).
Existing files are preserved. Restart the launcher after editing the files by hand.

| Location | Contents |
| --- | --- |
| `~/.config/nitrogen-launcher/` | `config.toml` and `applications.toml` |
| `~/.local/share/nitrogen-launcher/` | `icons/`, `covers/` and Sway session data |
| `~/.cache/nitrogen-launcher/` | `images/` |

Absolute `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_CACHE_HOME` values
replace the corresponding base directories. The cover and image directories
are reserved for future use.

To start the real launcher with `exec nitrogen-launcher` in Sway,
edit `config.toml`:

```toml
backend = "sway"
fullscreen = true
launch_timeout = 30

[ui]
scale = 1.25
animations = true

[gamepad]
dead_zone = 16000
repeat_delay_ms = 230
repeat_interval_ms = 90
```

Omitted keys use defaults. UI scale ranges from 0.5 to 2.0. The dead zone
uses SDL stick units from 0 to 32766. Set a positive repeat interval.
`launch_timeout` is in seconds and must be positive. It sets when a slow
launch is reported and does not end the launch.

In `applications.toml`, use one `[[applications]]` table per entry, with a
unique string `id`, a display `name` and a `command`. Use `applications = []`
for an empty library.

Both backends reload the application list automatically when you save
`applications.toml` or the file supplied with `--applications`. If a save
contains invalid TOML or duplicate IDs, the launcher logs the error to
standard error and keeps the last valid list. Save again to retry.

Keep the same `id` when renaming or reordering an app to preserve its
selection and running session. Changes to the launch command take effect
on the next launch. Removing a running app keeps it at the end of the
list until its session ends. Changing its ID counts as removing the old
entry and adding a new one.

### Sound output

SDL3 detects audio backends when compiling. On Debian or Ubuntu install
the headers on the build machine before building the executable.
For an existing release build, refresh the SDL3 build cache too.

```bash
sudo apt install libasound2-dev libpulse-dev libpipewire-0.3-dev
cargo clean --release -p sdl3-sys
cargo build --release --locked
```

Launch from a terminal inside the same Sway session to see the compiled
drivers and the driver SDL selected on standard error. A build with only
`disk` and `dummy` cannot play through speakers. If device initialization
fails, the launcher continues silently. The host needs a working audio
output for the logged-in user. The noVNC preview does not carry audio.

### Settings screen

Open **Settings** from Home with Start, Tab or the gear button.
Use up and down to center a row, then left and right to adjust its value.
The final row shows the current launcher version and is read-only.
The left stick and D-pad both work. Click a row to center it or click
the minus and plus buttons to adjust a number. Click the Animations switch
to toggle it, or press left for Off and right for On.

**Sound effects** controls navigation, confirmation and cancellation sounds
on Home and in Settings. **Sound volume** adjusts only these effects in
5% steps. Changes are audible while editing. The defaults are
`sound_effects = true` and `sound_volume = 50` in the `[ui]` table.

**Save** (A or Enter) applies changes immediately and updates the active
configuration file, including a path supplied with `--config`. **Cancel**
(B or Escape) discards edits. Backend and fullscreen are startup options.
**Slow launch notice** sets the default `launch_timeout` for future launches.
Applications can specify their own value.

### Application icons

Set the optional `icon` field in `applications.toml`. Built-in choices are
`builtin:gamepad`, `builtin:library`, `builtin:browser`, `builtin:terminal`
and `builtin:app`. You can also specify an absolute path or a path relative
to the Nitrogen Launcher data directory. For example, place a PNG at
`~/.local/share/nitrogen-launcher/icons/terminal.png` and use this entry:

```toml
[[applications]]
id = "terminal"
name = "Terminal"
command = "foot"
icon = "icons/terminal.png"
```

Missing or unreadable images fall back to the built-in application icon.
Existing libraries can opt into the bundled icons by adding the same
`icon` fields as the [default library](assets/defaults/applications.toml).

## Sway session example

[config/sway.conf](config/sway.conf) is a standalone example for a dedicated
gaming session. The [development configuration](.devcontainer/sway.conf)
starts the remote desktop services separately in Codespaces.

1. Put `nitrogen-launcher` on the session's `PATH`.
2. Set `backend = "sway"` in `config.toml` and register your applications.
3. From a local console, start Sway with the example configuration.
   To keep it as your default, review it alongside your existing Sway
   configuration before installing it.

```bash
sway --validate --config "$PWD/config/sway.conf"
sway --config "$PWD/config/sway.conf"
```

The example starts Nitrogen Launcher fullscreen on HOME. This Sway rule
overrides the launcher's windowed preference. Super+Escape returns to HOME.
Super+Enter opens the optional foot terminal on DEV. Super+Shift+Q closes
the focused window directly, including the launcher if it has focus.

## Try the mock launcher

Command-line options override file settings for one run. Use `--config PATH`
and `--applications PATH` to read alternate files, or `--windowed` to
override fullscreen mode. The mock backend never executes commands.

```bash
cargo run --locked -- --backend mock --fullscreen
```

| Action | Keyboard | Xbox controller |
| --- | --- | --- |
| Select an application | Left / Right | Left stick or D-pad |
| Settings | Tab or Up then Enter | Start or Up then A |
| Power off | Up, Left, Enter | Up, Left, A |
| Launch, open actions or confirm | Enter | A |
| Return home or cancel | Home / Escape | Guide / B |
| Request close | Delete | X |

The selection frame stays in the center. Click a side icon to center it
or click the center icon to confirm. Selecting a running app opens a menu
with Resume, Close and Cancel. Close requires confirmation and applies to
all managed windows in that session.

When a session has multiple windows, choose **Windows (N)** to see their
titles. The most recently focused window is selected initially. Move up
or down, then press A or Enter to focus a window. B or Escape returns to
the app menu. Reopen the list to refresh it after windows open or close.
If another managed window is fullscreen, the selected window takes its
place in fullscreen. Otherwise only focus changes. Resume still switches
directly to the workspace. Mock sessions provide two sample windows.

The power button to the left of Settings opens a centered dialog with
Cancel selected. Move right and confirm to shut down the entire machine, including
running games. The Sway backend calls `systemctl --no-ask-password poweroff`
with the current user permissions. Mock mode never requests shutdown.

The arrow keys and gamepad share the repeat delay and interval. Existing
configuration files keep their values. New installations use 230 ms and
90 ms. Icons slide in from the right at
startup and whenever you return to Home. Turning off animations makes
navigation immediate and skips the entrance.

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
Return with Super+Escape, press Enter to open the menu, then confirm Resume.
Delete followed by Enter requests closure of the session's windows.
In a separate terminal with the same environment, `swaymsg 'workspace HOME'`
also works if the browser intercepts Super+Escape.

Only use trusted TOML files. The Sway backend executes each selected
`command` directly with its optional `args` array. The first window defaults
to fullscreen. Use `fullscreen = false` to leave its state unchanged.

### Slow launches

A launch waits for its first window without a time limit. If none opens within
`launch_timeout` (30 seconds by default), the launcher returns to Home, shows a
notice, and keeps waiting. The application comes to the front when its window
opens, unless you have opened something else in the meantime.

If the launched process exits with an error first, the launch fails
immediately. A successful exit does not end it, because commands such as
`steam` can hand over to a process that is already running.

To give up, select the waiting application and choose **Stop waiting**. This
does not stop the process.

When all windows of a running application close, the launcher returns to Home
after five seconds. If the launched process is still running, the session waits
for another window for up to two more minutes. This covers applications that
close a splash screen or launcher window long before the game appears.

A window opens on the workspace in front at that moment. When exactly one
session is waiting, the launcher moves a new window from HOME to that
application. If you often start several applications at once, or switch to
another one while waiting, add a `window_match` rule.

### Steam Big Picture input

If Big Picture responds to the controller behind Home, opt in per application
in `applications.toml`. Put `quirks` before any `[applications.window_match]`
table.

```toml
[[applications]]
id = "steam"
name = "Steam"
command = "steam"
args = ["steam://open/bigpicture"]
quirks = ["steam"]
```

While a marked session has managed windows, focusing any workspace outside
the marked sessions requests the Steam desktop layout
(`steam://forceinputappid/413080`). Moving between background destinations
such as HOME and another game does not repeat the request. Returning to
any marked workspace restores automatic selection
(`steam://forceinputappid/0`). This affects the whole Steam client
and requires the native `steam` command on PATH. Mock mode sends no URLs.

This workaround changes Steam Input layouts. Desktop bindings can still send
mouse or keyboard events, and games reading raw controller input may still
respond. If the launcher exits while the layout is pinned, run
`steam steam://forceinputappid/0` with Steam open to reset it.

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
