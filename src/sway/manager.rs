//! Keep application sessions in step with Sway and carry out launcher requests.
use super::{Request, route, steam::SteamInput, store::Store, tree};
use crate::library::{self, Application};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    process::{Command, ExitStatus},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use swayipc::{Connection, Node, Workspace};

/// How long a session can stay without windows, for example between a splash screen and a game.
const GRACE: Duration = Duration::from_secs(5);
/// The same limit while the launched process is still running.
const LINGER: Duration = Duration::from_secs(120);

#[derive(Default)]
pub(super) struct Session {
    pub workspace: String,
    pub windows: Vec<i64>,
    pub titles: Vec<String>,
    pub last: usize,
    /// When to report a slow launch, or to end a session whose windows are gone.
    pub deadline: Option<Instant>,
    /// Whether a window has opened. Until then the session waits without a time limit.
    pub started: bool,
    pub preexisting: HashSet<i64>,
    /// The launched process while it runs. It can hand over to another one and exit.
    pub process: Option<u32>,
    /// Whether the session outlived `GRACE` because its process is still running.
    pub lingering: bool,
    /// Why the process failed before opening a window.
    pub failure: Option<String>,
    /// Bring the application to the front once it opens, unless the user moves on.
    pub resume: bool,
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

/// The outcome of a completed update, including messages to show to the user.
pub(super) struct Update {
    pub state: WorkspaceState,
    pub errors: Vec<String>,
    pub notices: Vec<String>,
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
    /// Reports when launched processes exit.
    events: mpsc::Sender<Request>,
}

impl Manager {
    pub fn new(apps: Vec<Application>, events: mpsc::Sender<Request>) -> Self {
        Self {
            apps,
            sessions: Sessions::new(),
            store: None,
            restore: false,
            steam: SteamInput::default(),
            events,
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
        // Record this before anything can postpone the request.
        if let Request::Exited(process, status) = &request {
            self.record_exit(*process, *status);
        }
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
                notices: Vec::new(),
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
        let (mut errors, notices) = self.expire(ipc, focused)?;
        // These belong to other sessions, so report them only after handling the request.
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
        Ok(Update {
            state,
            errors,
            notices,
        })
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
            if view.focused != "HOME" {
                session.resume = false;
            }
            if windows.is_empty() {
                if session.started {
                    session
                        .deadline
                        .get_or_insert_with(|| Instant::now() + GRACE);
                }
            } else {
                let fullscreen = application(&self.apps, id).and_then(|app| app.fullscreen);
                if !session.started && fullscreen.unwrap_or(true) {
                    let target = selector(windows[0], &session.workspace);
                    run(ipc, &format!("{target} fullscreen enable"))?;
                }
                session.started = true;
                session.lingering = false;
                session.deadline = None;
                if std::mem::take(&mut session.resume) {
                    run(ipc, &format!("workspace {}", session.workspace))?;
                }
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

    fn record_exit(&mut self, process: u32, status: ExitStatus) {
        let Some(session) = self
            .sessions
            .values_mut()
            .find(|session| session.process == Some(process))
        else {
            return;
        };
        session.process = None;
        if session.started {
            // Only another process can open a window now, so stop lingering.
            let limit = Instant::now() + GRACE;
            session.deadline = session.deadline.map(|deadline| deadline.min(limit));
        } else if !status.success() {
            // A process that succeeds may have asked another one to open the window.
            session.failure = Some(status.to_string());
        }
    }

    /// End failed launches and sessions whose windows are gone, and report slow launches.
    fn expire(
        &mut self,
        ipc: &mut Connection,
        focused: &str,
    ) -> Result<(Vec<String>, Vec<String>)> {
        let now = Instant::now();
        let due = |session: &Session| session.deadline.is_some_and(|deadline| now >= deadline);
        let name = |id: &str| {
            application(&self.apps, id)
                .map_or(id, |app| &app.name)
                .to_owned()
        };
        let mut errors = Vec::new();
        let mut notices = Vec::new();
        let mut leave = false;
        self.sessions.retain(|id, session| {
            let front = focused == session.workspace;
            if session.started {
                if !due(session) {
                    return true;
                }
                leave |= front;
                if session.process.is_none() || session.lingering {
                    return false;
                }
                session.lingering = true;
                session.resume = front;
                session.deadline = Some(now + LINGER);
                return true;
            }
            if let Some(status) = &session.failure {
                errors.push(format!(
                    "{} exited before opening a window ({status})",
                    name(id)
                ));
                leave |= front;
                return false;
            }
            if due(session) {
                session.deadline = None;
                session.resume = front;
                notices.push(format!("{} is still starting", name(id)));
                leave |= front;
            }
            true
        });
        // Messages are only visible on the launcher.
        if leave {
            run(ipc, "workspace HOME")?;
        }
        Ok((errors, notices))
    }

    fn handle(&mut self, ipc: &mut Connection, view: &View, request: Request) -> Result<()> {
        if matches!(request, Request::Home) {
            return run(ipc, "workspace HOME");
        }
        // The launcher only accepts other input while it is in front.
        if view.focused != "HOME" {
            return Ok(());
        }
        if matches!(request, Request::Launch(..) | Request::Focus(..)) {
            for session in self.sessions.values_mut() {
                session.resume = false;
            }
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
                    let mut session = launch(ipc, app, workspace, timeout, &self.events)?;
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
                    // There is nothing to close yet, so only stop waiting.
                    if session.windows.is_empty() {
                        self.sessions.remove(&id);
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
    events: &mpsc::Sender<Request>,
) -> Result<Session> {
    run(ipc, &format!("workspace {workspace}"))?;
    let mut child = match Command::new(&app.command).args(&app.args).spawn() {
        Ok(child) => child,
        Err(error) => {
            run(ipc, "workspace HOME")?;
            return Err(error).with_context(|| format!("Cannot launch {}", app.name));
        }
    };
    let process = child.id();
    let events = events.clone();
    thread::spawn(move || {
        if let Ok(status) = child.wait() {
            let _ = events.send(Request::Exited(process, status));
        }
    });
    let wait = app.launch_timeout.map_or(timeout, |n| n.get());
    Ok(Session {
        workspace,
        deadline: Some(Instant::now() + Duration::from_secs(wait.into())),
        process: Some(process),
        ..Default::default()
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

    fn manager(commands: &[(&str, &str)]) -> Result<(Manager, mpsc::Receiver<Request>)> {
        let library: String = commands
            .iter()
            .map(|(id, command)| {
                format!("[[applications]]\nid = '{id}'\nname = '{id}'\ncommand = '{command}'\n")
            })
            .collect();
        let (tx, rx) = mpsc::channel();
        let apps = Library::parse(&library)?.applications;
        Ok((Manager::new(apps, tx), rx))
    }

    fn waiting(number: u32, process: u32) -> Session {
        Session {
            started: false,
            process: Some(process),
            ..session(number, vec![])
        }
    }

    fn exited(process: u32, code: i32) -> Request {
        use std::os::unix::process::ExitStatusExt;
        Request::Exited(process, ExitStatus::from_raw(code << 8))
    }

    #[test]
    fn slow_launches_are_reported_once_and_keep_waiting() -> Result<()> {
        let (mut ipc, commands) = fake_sway()?;
        let (mut manager, _events) = manager(&[("slow", "true")])?;
        let mut session = waiting(1, 10);
        session.deadline = Some(Instant::now());
        manager.sessions.insert("slow".into(), session);
        let update = manager.update(&mut ipc, Request::Refresh)?;
        assert_eq!(update.notices, ["slow is still starting"]);
        assert!(update.errors.is_empty());
        assert!(manager.sessions["slow"].deadline.is_none());
        let update = manager.update(&mut ipc, exited(10, 0))?;
        assert!(update.notices.is_empty() && update.errors.is_empty());
        assert!(manager.sessions.contains_key("slow"));
        manager.update(&mut ipc, Request::Close("slow".into()))?;
        assert!(manager.sessions.is_empty());
        assert!(commands.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn failed_processes_end_only_their_own_launch() -> Result<()> {
        let (mut ipc, _commands) = fake_sway()?;
        let (mut manager, _events) = manager(&[("bad", "true"), ("other", "true")])?;
        manager.sessions.insert("bad".into(), waiting(1, 10));
        manager.sessions.insert("other".into(), waiting(2, 20));
        assert!(manager.update(&mut ipc, exited(99, 1))?.errors.is_empty());
        assert_eq!(
            manager.update(&mut ipc, exited(10, 1))?.errors,
            ["bad exited before opening a window (exit status: 1)"]
        );
        assert_eq!(manager.sessions.len(), 1);
        assert!(manager.sessions.contains_key("other"));
        Ok(())
    }

    #[test]
    fn sessions_without_windows_linger_while_their_process_runs() -> Result<()> {
        let (mut ipc, _commands) = fake_sway()?;
        let (mut manager, _events) = manager(&[("app", "true"), ("gone", "true")])?;
        let now = Instant::now();
        let closed = |number, process| Session {
            deadline: Some(now),
            process,
            ..session(number, vec![])
        };
        manager.sessions.insert("app".into(), closed(1, Some(10)));
        manager.sessions.insert("gone".into(), closed(2, None));
        manager.update(&mut ipc, Request::Refresh)?;
        assert!(!manager.sessions.contains_key("gone"));
        let deadline = |manager: &Manager| manager.sessions["app"].deadline.unwrap();
        assert!(deadline(&manager) > now + GRACE * 2);
        manager.update(&mut ipc, exited(10, 0))?;
        assert!(deadline(&manager) < now + GRACE * 2);
        manager.sessions.get_mut("app").unwrap().deadline = Some(now);
        assert!(
            manager
                .update(&mut ipc, Request::Refresh)?
                .errors
                .is_empty()
        );
        assert!(manager.sessions.is_empty());
        Ok(())
    }

    #[test]
    fn launches_report_their_exit_status() -> Result<()> {
        let (mut ipc, commands) = fake_sway()?;
        let (mut manager, events) = manager(&[("fails", "false")])?;
        manager.update(&mut ipc, Request::Launch("fails".into(), 30))?;
        assert_eq!(commands.try_recv()?, "workspace APP:1");
        assert!(manager.sessions["fails"].deadline.is_some());
        let exit = events.recv_timeout(Duration::from_secs(3))?;
        assert_eq!(manager.update(&mut ipc, exit)?.errors.len(), 1);
        assert!(manager.sessions.is_empty());
        Ok(())
    }

    #[test]
    fn messages_about_other_launches_do_not_discard_requests() -> Result<()> {
        for (id, launched) in [("next", true), ("broken", false)] {
            let (mut ipc, commands) = fake_sway()?;
            let (mut manager, _events) = manager(&[
                ("slow", "true"),
                ("stuck", "true"),
                ("next", "true"),
                ("broken", "/nonexistent/command"),
            ])?;
            for (number, id) in [(1, "slow"), (2, "stuck")] {
                let mut session = waiting(number, number);
                session.failure = Some("exit status: 1".into());
                manager.sessions.insert(id.into(), session);
            }
            let errors = manager
                .update(&mut ipc, Request::Launch(id.into(), 30))?
                .errors;
            assert_eq!(errors.len(), if launched { 2 } else { 3 });
            assert_eq!(
                errors.iter().any(|e| e.starts_with("Cannot launch broken")),
                !launched
            );
            assert_eq!(commands.try_recv()?, "workspace APP:1");
            assert_eq!(manager.sessions.len(), usize::from(launched));
            assert_eq!(manager.sessions.contains_key("next"), launched);
        }
        Ok(())
    }
}
