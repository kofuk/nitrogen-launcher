//! Keep application sessions in step with Sway and carry out launcher requests.
use super::{Request, route, steam::SteamInput, store::Store, tree};
use crate::library::{self, Application};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    process::Command,
    thread,
    time::{Duration, Instant},
};
use swayipc::{Connection, Node, Workspace};

pub(super) struct Session {
    pub workspace: String,
    pub windows: Vec<i64>,
    pub titles: Vec<String>,
    pub last: usize,
    pub deadline: Option<Instant>,
    pub started: bool,
    pub preexisting: HashSet<i64>,
}

// Active sessions, keyed by application ID.
pub(super) type Sessions = HashMap<String, Session>;

pub(super) fn application<'a>(apps: &'a [Application], id: &str) -> Option<&'a Application> {
    apps.iter().find(|app| app.id == id)
}

pub(super) enum WorkspaceState {
    Home,
    Background,
    Unknown,
}

/// The outcome of a completed update, including failures to show to the user.
pub(super) struct Update {
    pub state: WorkspaceState,
    pub errors: Vec<String>,
}

/// The compositor state that one update works from.
struct View<'a> {
    focused: &'a str,
    workspaces: &'a [Workspace],
    tree: &'a Node,
    windows: Vec<(&'a str, &'a Node)>,
}

pub(super) struct Manager {
    pub apps: Vec<Application>,
    pub sessions: Sessions,
    store: Option<Store>,
    restore: bool,
    steam: SteamInput,
}

impl Manager {
    pub fn new(apps: Vec<Application>) -> Self {
        Self {
            apps,
            sessions: Sessions::new(),
            store: None,
            restore: false,
            steam: SteamInput::default(),
        }
    }

    /// Forget sessions from the previous connection and restore them on the next update.
    pub fn reset(&mut self, store: Option<Store>) {
        self.sessions.clear();
        self.store = store;
        self.restore = true;
    }

    pub fn reload(&mut self, next: Vec<Application>) {
        library::replace(&mut self.apps, next, |id| self.sessions.contains_key(id));
    }

    /// Drop applications removed from the library once their sessions end.
    pub fn prune(&mut self) -> bool {
        library::prune(&mut self.apps, |id| self.sessions.contains_key(id))
    }

    pub fn update(&mut self, ipc: &mut Connection, request: Request) -> Result<Update> {
        let workspaces = ipc.get_workspaces()?;
        let Some(focused) = active_workspace(
            workspaces
                .iter()
                .map(|w| (w.name.as_str(), w.focused, w.visible)),
        ) else {
            if matches!(request, Request::Home) {
                run(ipc, "workspace HOME")?;
            }
            // Wait for a workspace event without overwriting the session cache.
            return Ok(Update {
                state: WorkspaceState::Unknown,
                errors: Vec::new(),
            });
        };
        let tree = ipc.get_tree()?;
        let view = View {
            focused,
            workspaces: &workspaces,
            windows: tree::windows(&tree),
            tree: &tree,
        };
        self.sync(ipc, &view)?;
        self.steam.sync(focused, &self.apps, &self.sessions);
        let mut errors = self.expire(ipc, focused)?;
        // Timeouts belong to other sessions, so report them only after handling the request.
        match self.handle(ipc, &view, request) {
            // The caller reconnects when it receives an IPC error.
            Err(error) if error.is::<swayipc::Error>() => return Err(error),
            Err(error) => errors.push(format!("{error:#}")),
            Ok(()) => {}
        }
        if let Some(store) = &mut self.store
            && let Err(e) = store.save(&self.sessions)
        {
            eprintln!("Cannot save sessions: {e}");
            self.store = None;
        }
        let state = if focused == "HOME" {
            WorkspaceState::Home
        } else {
            WorkspaceState::Background
        };
        Ok(Update { state, errors })
    }

    /// Assign windows to sessions and refresh what is known about each session.
    fn sync(&mut self, ipc: &mut Connection, view: &View) -> Result<()> {
        if self.restore {
            if let Some(store) = &self.store {
                let locations = view
                    .windows
                    .iter()
                    .map(|(ws, node)| (node.id, ws.to_string()))
                    .collect();
                self.sessions = store.restore(&self.apps, &locations);
            }
            self.restore = false;
        }
        let route::Routes { mut settled, moves } =
            route::plan(&self.apps, &self.sessions, &view.windows);
        for route::Move { window, from, to } in moves {
            // Sway rechecks the source workspace when it runs the command.
            run(
                ipc,
                &format!(
                    "{} move container to workspace {to}",
                    selector(window, from)
                ),
            )?;
        }
        for (id, session) in &mut self.sessions {
            let windows = settled.remove(id).unwrap_or_default();
            if windows.is_empty() {
                session
                    .deadline
                    .get_or_insert_with(|| Instant::now() + Duration::from_secs(5));
            } else {
                let fullscreen = application(&self.apps, id).and_then(|app| app.fullscreen);
                if !session.started && fullscreen.unwrap_or(true) {
                    let target = selector(windows[0], &session.workspace);
                    run(ipc, &format!("{target} fullscreen enable"))?;
                }
                session.started = true;
                session.deadline = None;
            }
            session.last = tree::last_window(view.tree, &windows).unwrap_or_default();
            session.titles = windows
                .iter()
                .filter_map(|id| view.windows.iter().find(|(_, node)| node.id == *id))
                .map(|(_, node)| tree::window_title(node))
                .collect();
            session.windows = windows;
        }
        Ok(())
    }

    /// End sessions that stayed without windows too long. Returns the launches that timed out.
    fn expire(&mut self, ipc: &mut Connection, focused: &str) -> Result<Vec<String>> {
        let now = Instant::now();
        let expired: Vec<_> = self
            .sessions
            .extract_if(|_, session| session.deadline.is_some_and(|deadline| now >= deadline))
            .collect();
        let mut errors = Vec::new();
        for (id, session) in expired {
            if focused == session.workspace {
                run(ipc, "workspace HOME")?;
            }
            if !session.started {
                let name = application(&self.apps, &id).map_or(&id, |app| &app.name);
                errors.push(format!("Timed out waiting for {name}"));
            }
        }
        Ok(errors)
    }

    fn handle(&mut self, ipc: &mut Connection, view: &View, request: Request) -> Result<()> {
        if matches!(request, Request::Home) {
            return run(ipc, "workspace HOME");
        }
        // The launcher only accepts other input while it is in front.
        if view.focused != "HOME" {
            return Ok(());
        }
        let registered =
            |id: &str| application(&self.apps, id).context("Application no longer registered");
        match request {
            Request::Launch(id, timeout) => {
                let app = registered(&id)?;
                if let Some(session) = self.sessions.get(&id) {
                    if !session.windows.is_empty() {
                        run(ipc, &format!("workspace {}", session.workspace))?;
                    }
                } else {
                    ensure!(!app.retired, "Application no longer registered");
                    let used = view.workspaces.iter().map(|w| w.name.as_str());
                    let pending = self.sessions.values().map(|s| s.workspace.as_str());
                    let workspace = next_workspace(used.chain(pending));
                    let mut session = launch(ipc, app, workspace, timeout)?;
                    session.preexisting = view.windows.iter().map(|(_, node)| node.id).collect();
                    self.sessions.insert(id, session);
                }
            }
            Request::Focus(app, window) => {
                registered(&app)?;
                let session = self
                    .sessions
                    .get(&app)
                    .context("The selected session is no longer available.")?;
                let fullscreen = tree::fullscreen_window(view.tree, &session.workspace);
                run(ipc, &focus_command(session, window, fullscreen)?)?;
            }
            Request::Close(id) => {
                registered(&id)?;
                if let Some(session) = self.sessions.get(&id) {
                    for window in &session.windows {
                        let target = selector(*window, &session.workspace);
                        run(ipc, &format!("{target} kill"))?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn run(ipc: &mut Connection, command: &str) -> Result<()> {
    for result in ipc.run_command(command)? {
        result?;
    }
    Ok(())
}

// Workspace names are generated internally, so they need no escaping.
fn selector(window: i64, workspace: &str) -> String {
    format!("[con_id={window} workspace=\"^{workspace}$\"]")
}

fn focus_command(session: &Session, id: i64, fullscreen: Option<i64>) -> Result<String> {
    ensure!(
        session.windows.contains(&id),
        "The selected window is no longer available."
    );
    let target = selector(id, &session.workspace);
    if let Some(previous) = fullscreen
        && previous != id
    {
        ensure!(
            session.windows.contains(&previous),
            "Another application is in fullscreen."
        );
        // Sway transfers workspace fullscreen to the new container.
        return Ok(format!("{target} fullscreen enable; {target} focus"));
    }
    Ok(format!("{target} focus"))
}

fn next_workspace<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let used: HashSet<_> = names.collect();
    (1..)
        .map(|n| format!("APP:{n}"))
        .find(|name| !used.contains(name.as_str()))
        .unwrap()
}

fn launch(
    ipc: &mut Connection,
    app: &Application,
    workspace: String,
    timeout: u32,
) -> Result<Session> {
    run(ipc, &format!("workspace {workspace}"))?;
    let mut child = match Command::new(&app.command).args(&app.args).spawn() {
        Ok(child) => child,
        Err(error) => {
            run(ipc, "workspace HOME")?;
            return Err(error).with_context(|| format!("Cannot launch {}", app.name));
        }
    };
    // A launcher process can exit before its actual game opens a window.
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(Session {
        workspace,
        windows: Vec::new(),
        titles: Vec::new(),
        last: 0,
        deadline: Some(
            Instant::now()
                + Duration::from_secs(app.launch_timeout.map_or(timeout, |n| n.get()).into()),
        ),
        started: false,
        preexisting: HashSet::new(),
    })
}

// During startup Sway can report a visible workspace before assigning focus.
fn active_workspace<'a>(
    workspaces: impl Iterator<Item = (&'a str, bool, bool)>,
) -> Option<&'a str> {
    let mut visible = None;
    let mut ambiguous = false;
    for (name, focused, shown) in workspaces {
        if focused {
            return Some(name);
        }
        if shown && visible.replace(name).is_some() {
            ambiguous = true;
        }
    }
    if ambiguous { None } else { visible }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{fake_sway, session};
    use super::*;
    use crate::library::Library;

    #[test]
    fn skips_existing_and_pending_workspaces() {
        assert_eq!(
            next_workspace(["HOME", "APP:1", "APP:3", "DEV"].into_iter()),
            "APP:2"
        );
        assert_eq!(next_workspace(["HOME", "APP:10"].into_iter()), "APP:1");
    }

    #[test]
    fn workspace_focus_during_startup() {
        let home = ("HOME", false, true);
        let game = ("APP:1", false, true);
        let hidden = ("DEV", false, false);
        assert_eq!(active_workspace([].into_iter()), None);
        assert_eq!(active_workspace([hidden].into_iter()), None);
        assert_eq!(active_workspace([home, hidden].into_iter()), Some("HOME"));
        assert_eq!(active_workspace([hidden, game].into_iter()), Some("APP:1"));
        assert_eq!(active_workspace([home, game].into_iter()), None);
        assert_eq!(
            active_workspace([home, ("APP:1", true, true)].into_iter()),
            Some("APP:1")
        );
    }

    #[test]
    fn focus_is_scoped_to_live_session_windows() {
        let session = session(7, vec![9, 10]);
        let target = r#"[con_id=10 workspace="^APP:7$"]"#;
        for fullscreen in [None, Some(10)] {
            assert_eq!(
                focus_command(&session, 10, fullscreen).unwrap(),
                format!("{target} focus")
            );
        }
        assert_eq!(
            focus_command(&session, 10, Some(9)).unwrap(),
            format!("{target} fullscreen enable; {target} focus")
        );
        assert!(focus_command(&session, 11, Some(9)).is_err());
        assert!(focus_command(&session, 10, Some(11)).is_err());
    }

    #[test]
    fn launch_timeouts_do_not_discard_requests() -> Result<()> {
        let app = |id: &str, command: &str| {
            format!("[[applications]]\nid = '{id}'\nname = '{id}'\ncommand = '{command}'\n")
        };
        let library = [
            app("slow", "true"),
            app("stuck", "true"),
            app("next", "true"),
            app("broken", "/nonexistent/command"),
        ]
        .concat();
        let waiting = |number| Session {
            deadline: Some(Instant::now()),
            started: false,
            ..session(number, vec![])
        };
        for (id, launched) in [("next", true), ("broken", false)] {
            let (mut ipc, commands) = fake_sway()?;
            let mut manager = Manager::new(Library::parse(&library)?.applications);
            manager.sessions.insert("slow".into(), waiting(1));
            manager.sessions.insert("stuck".into(), waiting(2));
            let mut errors = manager
                .update(&mut ipc, Request::Launch(id.into(), 30))?
                .errors;
            assert_eq!(
                errors
                    .pop_if(|error| error.starts_with("Cannot launch broken"))
                    .is_none(),
                launched
            );
            errors.sort();
            assert_eq!(
                errors,
                ["Timed out waiting for slow", "Timed out waiting for stuck"]
            );
            assert_eq!(
                commands.try_iter().next().as_deref(),
                Some("workspace APP:1")
            );
            assert_eq!(manager.sessions.len(), usize::from(launched));
            assert_eq!(manager.sessions.contains_key("next"), launched);
        }
        Ok(())
    }
}
