mod steam;
mod store;
use crate::{Card, Launcher, library::Application};
use anyhow::{Context, Result, ensure};
use slint::ComponentHandle;
use std::collections::HashSet;
use std::{
    collections::HashMap,
    process::Command,
    rc::Rc,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use swayipc::{Connection, EventType, Node, NodeType};

enum Request {
    Refresh,
    Launch(usize, u32),
    Close(usize),
    Focus(usize, i64),
    Home,
    Disconnected,
}

struct Session {
    workspace: String,
    windows: Vec<i64>,
    titles: Vec<String>,
    last: usize,
    deadline: Option<Instant>,
    started: bool,
    preexisting: HashSet<i64>,
}

fn run(ipc: &mut Connection, command: &str) -> Result<()> {
    for result in ipc.run_command(command)? {
        result?;
    }
    Ok(())
}

fn collect<'a>(node: &'a Node, workspace: Option<&'a str>, result: &mut Vec<(&'a str, &'a Node)>) {
    let workspace = if node.node_type == NodeType::Workspace {
        node.name.as_deref()
    } else {
        workspace
    };
    if let Some(name) = workspace
        && (node.pid.is_some() || node.window.is_some() || node.app_id.is_some())
        && node.app_id.as_deref() != Some("org.kofuk.NitrogenLauncher")
        && node.nodes.is_empty()
        && node.floating_nodes.is_empty()
    {
        result.push((name, node));
    }
    for child in node.nodes.iter().chain(&node.floating_nodes) {
        collect(child, workspace, result);
    }
}

fn route(
    ipc: &mut Connection,
    apps: &[Application],
    sessions: &Sessions,
    windows: &[(&str, &Node)],
) -> Result<HashMap<usize, Vec<i64>>> {
    let mut grouped = HashMap::<usize, Vec<i64>>::new();
    for &(source, node) in windows {
        let local = sessions
            .iter()
            .find(|(_, s)| s.workspace == source)
            .map(|(&i, _)| i);
        if local.is_none() && source != "HOME" {
            continue;
        }
        let mut matches = apps
            .iter()
            .enumerate()
            .filter(|(_, app)| {
                app.window_match.as_ref().is_some_and(|rule| {
                    rule.matches(
                        node.app_id.as_deref(),
                        node.window_properties
                            .as_ref()
                            .and_then(|p| p.class.as_deref()),
                        node.name.as_deref(),
                    )
                })
            })
            .map(|(i, _)| i);
        let explicit = matches.next();
        if matches.next().is_some() {
            continue;
        }
        let Some(index) = explicit.or(local) else {
            continue;
        };
        let Some(session) = sessions.get(&index) else {
            continue;
        };
        if explicit.is_none() && apps[index].window_match.is_some() {
            continue;
        }
        if local == Some(index) {
            grouped.entry(index).or_default().push(node.id);
        } else if !session.preexisting.contains(&node.id)
            && !sessions.values().any(|s| s.windows.contains(&node.id))
        {
            // Both workspace names are generated internally. Recheck the source at execution time.
            run(
                ipc,
                &format!(
                    "[con_id={} workspace=\"^{}$\"] move container to workspace {}",
                    node.id, source, session.workspace
                ),
            )?;
        }
    }
    Ok(grouped)
}
// Sway keeps a focus stack for each container, including inactive workspaces.
fn last_window(node: &Node, ids: &[i64]) -> Option<usize> {
    if let Some(index) = ids.iter().position(|id| *id == node.id) {
        return Some(index);
    }
    node.focus.iter().find_map(|id| {
        node.nodes
            .iter()
            .chain(&node.floating_nodes)
            .find(|child| child.id == *id)
            .and_then(|child| last_window(child, ids))
    })
}

fn window_title(node: &Node) -> String {
    [
        node.name.as_deref(),
        node.app_id.as_deref(),
        node.window_properties
            .as_ref()
            .and_then(|p| p.class.as_deref()),
    ]
    .into_iter()
    .flatten()
    .map(str::trim)
    .find(|s| !s.is_empty())
    .map(str::to_owned)
    .unwrap_or_else(|| format!("#{}", node.id))
}

fn focus_command(session: &Session, id: i64, fullscreen: Option<i64>) -> Result<String> {
    ensure!(
        session.windows.contains(&id),
        "The selected window is no longer available."
    );
    let selector = format!("[con_id={id} workspace=\"^{}$\"]", session.workspace);
    if let Some(previous) = fullscreen
        && previous != id
    {
        ensure!(
            session.windows.contains(&previous),
            "Another application is in fullscreen."
        );
        // Sway transfers workspace fullscreen to the new container.
        return Ok(format!("{selector} fullscreen enable; {selector} focus"));
    }
    Ok(format!("{selector} focus"))
}

fn fullscreen_window(node: &Node, workspace: &str, inside: bool) -> Option<i64> {
    let inside = inside
        || (node.node_type == NodeType::Workspace && node.name.as_deref() == Some(workspace));
    if node.node_type != NodeType::Workspace
        && (node.fullscreen_mode == Some(2) || (inside && node.fullscreen_mode == Some(1)))
    {
        return Some(node.id);
    }
    node.nodes
        .iter()
        .chain(&node.floating_nodes)
        .find_map(|child| fullscreen_window(child, workspace, inside))
}

fn next_workspace<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let used: std::collections::HashSet<_> = names.collect();
    (1..)
        .map(|n| format!("APP:{n}"))
        .find(|name| !used.contains(name.as_str()))
        .unwrap()
}

fn launch(
    ipc: &mut Connection,
    app: &Application,
    workspace: &str,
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
        workspace: workspace.into(),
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

type Sessions = HashMap<usize, Session>;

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

enum WorkspaceState {
    Home,
    Background,
    Unknown,
}

fn update(
    ipc: &mut Connection,
    apps: &[Application],
    sessions: &mut Sessions,
    request: Request,
    store: &mut Option<store::Store>,
    restore: &mut bool,
    steam: &mut steam::SteamInput,
) -> Result<WorkspaceState> {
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
        return Ok(WorkspaceState::Unknown);
    };
    let tree = ipc.get_tree()?;
    let mut live = Vec::new();
    collect(&tree, None, &mut live);
    if *restore {
        if let Some(store) = store {
            let locations = live
                .iter()
                .map(|(ws, node)| (node.id, ws.to_string()))
                .collect();
            *sessions = store.restore(apps, &locations);
        }
        *restore = false;
    }
    let mut grouped = route(ipc, apps, sessions, &live)?;
    let now = Instant::now();
    let mut expired = Vec::new();
    for (&index, session) in sessions.iter_mut() {
        let windows = grouped.remove(&index).unwrap_or_default();
        if windows.is_empty() {
            let deadline = session.deadline.get_or_insert(now + Duration::from_secs(5));
            if now >= *deadline {
                expired.push(index);
            }
        } else {
            if !session.started && apps[index].fullscreen.unwrap_or(true) {
                run(
                    ipc,
                    &format!(
                        "[con_id={} workspace=\"^{}$\"] fullscreen enable",
                        windows[0], session.workspace
                    ),
                )?;
            }
            session.started = true;
            session.deadline = None;
        }
        session.last = last_window(&tree, &windows).unwrap_or_default();
        session.titles = windows
            .iter()
            .filter_map(|id| {
                live.iter()
                    .find(|(_, n)| n.id == *id)
                    .map(|(_, n)| window_title(n))
            })
            .collect();
        session.windows = windows;
    }
    steam.sync(focused, apps, sessions);
    for index in expired {
        let session = sessions.remove(&index).unwrap();
        if focused == session.workspace {
            run(ipc, "workspace HOME")?;
        }
        ensure!(
            session.started,
            "Timed out waiting for {}",
            apps[index].name
        );
    }
    match request {
        Request::Home => run(ipc, "workspace HOME")?,
        Request::Launch(i, timeout) if focused == "HOME" => {
            if let Some(session) = sessions.get(&i) {
                if !session.windows.is_empty() {
                    run(ipc, &format!("workspace {}", session.workspace))?;
                }
            } else {
                let workspace = next_workspace(
                    workspaces
                        .iter()
                        .map(|w| w.name.as_str())
                        .chain(sessions.values().map(|s| s.workspace.as_str())),
                );
                let mut session = launch(ipc, &apps[i], &workspace, timeout)?;
                session.preexisting = live.iter().map(|(_, node)| node.id).collect();
                sessions.insert(i, session);
            }
        }
        Request::Focus(i, id) if focused == "HOME" => {
            let session = sessions
                .get(&i)
                .context("The selected session is no longer available.")?;
            let fullscreen = fullscreen_window(&tree, &session.workspace, false);
            run(ipc, &focus_command(session, id, fullscreen)?)?;
        }
        Request::Close(i) if focused == "HOME" => {
            if let Some(session) = sessions.get(&i) {
                for id in &session.windows {
                    run(
                        ipc,
                        &format!("[con_id={id} workspace=\"^{}$\"] kill", session.workspace),
                    )?;
                }
            }
        }
        _ => {}
    }
    if let Some(cache) = store
        && let Err(e) = cache.save(apps, sessions)
    {
        eprintln!("Cannot save sessions: {e}");
        *store = None;
    }
    Ok(if focused == "HOME" {
        WorkspaceState::Home
    } else {
        WorkspaceState::Background
    })
}

fn connect(tx: mpsc::Sender<Request>) -> Result<Connection> {
    let events = Connection::new()?.subscribe([
        EventType::Window,
        EventType::Workspace,
        EventType::Shutdown,
    ])?;
    let ipc = Connection::new()?;
    thread::spawn(move || {
        for event in events {
            if event.is_err() || tx.send(Request::Refresh).is_err() {
                break;
            }
        }
        let _ = tx.send(Request::Disconnected);
    });
    Ok(ipc)
}

pub fn attach(launcher: &Launcher, apps: Vec<Application>, data: std::path::PathBuf) {
    launcher.set_sway(true);
    let (tx, rx) = mpsc::channel();
    let launch = tx.clone();
    let ui = launcher.as_weak();
    launcher.on_launch(move |i| {
        if let Some(ui) = ui.upgrade() {
            let _ = launch.send(Request::Launch(
                i as usize,
                ui.get_preferences().timeout as u32,
            ));
        }
    });
    let focus = tx.clone();
    launcher.on_focus_window(move |i, key| {
        if let Ok(id) = key.parse() {
            let _ = focus.send(Request::Focus(i as usize, id));
        }
    });
    let close = tx.clone();
    launcher.on_close_app(move |i| {
        let _ = close.send(Request::Close(i as usize));
    });
    let home = tx.clone();
    launcher.on_home(move || {
        let _ = home.send(Request::Home);
    });
    let ui = launcher.as_weak();
    thread::spawn(move || {
        let mut sessions = Sessions::new();
        let mut steam = steam::SteamInput::default();
        loop {
            let mut ipc = match connect(tx.clone()) {
                Ok(ipc) => ipc,
                Err(e) => {
                    let message = format!("Sway unavailable: {e}");
                    if ui
                        .upgrade_in_event_loop(move |ui| ui.set_error_message(message.into()))
                        .is_err()
                    {
                        return;
                    }
                    thread::sleep(Duration::from_secs(2));
                    while rx.try_recv().is_ok() {}
                    continue;
                }
            };
            let mut store = store::Store::open(&data)
                .map_err(|e| eprintln!("Cannot restore sessions: {e}"))
                .ok();
            let mut restore = true;
            sessions.clear();
            let mut request = Request::Refresh;
            loop {
                if matches!(request, Request::Disconnected) {
                    break;
                }
                let status = update(
                    &mut ipc,
                    &apps,
                    &mut sessions,
                    request,
                    &mut store,
                    &mut restore,
                    &mut steam,
                );
                let wait_for_workspace = matches!(status, Ok(WorkspaceState::Unknown));
                let disconnected = status.as_ref().is_err_and(|e| e.is::<swayipc::Error>());
                let cards: Vec<_> = apps
                    .iter()
                    .enumerate()
                    .map(|(i, app)| {
                        let session = sessions.get(&i);
                        let entries = session.map(|s| {
                            s.windows
                                .iter()
                                .zip(&s.titles)
                                .map(|(id, title)| (id.to_string(), title.clone()))
                                .collect::<Vec<_>>()
                        });
                        (app.name.clone(), entries, session.map_or(0, |s| s.last))
                    })
                    .collect();
                if ui
                    .upgrade_in_event_loop(move |ui| {
                        match status {
                            Ok(state) => {
                                ui.set_background_session(!matches!(state, WorkspaceState::Home))
                            }
                            Err(e) => ui.set_error_message(format!("{e:#}").into()),
                        }
                        let model = cards
                            .into_iter()
                            .map(|(name, entries, last)| Card {
                                name: name.into(),
                                running: entries.as_ref().is_some_and(|v| !v.is_empty()),
                                waiting: entries.as_ref().is_some_and(Vec::is_empty),
                                last: last as i32,
                                windows: crate::window_model(entries.unwrap_or_default()),
                            })
                            .collect::<Vec<_>>();
                        ui.set_apps(Rc::new(slint::VecModel::from(model)).into());
                    })
                    .is_err()
                {
                    return;
                }
                if disconnected {
                    thread::sleep(Duration::from_secs(1));
                    break;
                }
                let deadline = if wait_for_workspace {
                    None
                } else {
                    sessions.values().filter_map(|s| s.deadline).min()
                };
                request = match deadline {
                    Some(deadline) => rx
                        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                        .unwrap_or(Request::Refresh),
                    None => match rx.recv() {
                        Ok(request) => request,
                        Err(_) => return,
                    },
                };
            }
        }
    });
}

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
    let session = Session {
        workspace: "APP:7".into(),
        windows: vec![9, 10],
        titles: vec!["Store".into(), "Game".into()],
        last: 0,
        deadline: None,
        started: true,
        preexisting: HashSet::new(),
    };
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
