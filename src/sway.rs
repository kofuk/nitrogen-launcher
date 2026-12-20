use crate::{Card, Launcher, library::Application};
use anyhow::{Context, Result, ensure};
use slint::ComponentHandle;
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
    Launch(usize),
    Close(usize),
    Home,
    Disconnected,
}

struct Session {
    workspace: String,
    windows: Vec<i64>,
    deadline: Option<Instant>,
    started: bool,
}

fn run(ipc: &mut Connection, command: &str) -> Result<()> {
    for result in ipc.run_command(command)? {
        result?;
    }
    Ok(())
}

fn collect(node: &Node, workspace: &str, inside: bool, result: &mut Vec<i64>) {
    if node.node_type == NodeType::Workspace && node.name.as_deref() != Some(workspace) {
        return;
    }
    let inside = inside || node.node_type == NodeType::Workspace;
    if inside
        && (node.pid.is_some() || node.window.is_some() || node.app_id.is_some())
        && node.app_id.as_deref() != Some("org.kofuk.NitrogenLauncher")
        && node.nodes.is_empty()
        && node.floating_nodes.is_empty()
    {
        result.push(node.id);
    }
    for child in node.nodes.iter().chain(&node.floating_nodes) {
        collect(child, workspace, inside, result);
    }
}

fn next_workspace<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let used: std::collections::HashSet<_> = names.collect();
    (1..)
        .map(|n| format!("APP:{n}"))
        .find(|name| !used.contains(name.as_str()))
        .unwrap()
}

fn launch(ipc: &mut Connection, app: &Application, workspace: &str) -> Result<Session> {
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
        deadline: Some(
            Instant::now() + Duration::from_secs(app.launch_timeout.unwrap_or(30).into()),
        ),
        started: false,
    })
}

type Sessions = HashMap<usize, Session>;

fn update(
    ipc: &mut Connection,
    apps: &[Application],
    sessions: &mut Sessions,
    request: Request,
) -> Result<bool> {
    let workspaces = ipc.get_workspaces()?;
    let focused = workspaces
        .iter()
        .find(|w| w.focused)
        .context("No focused workspace")?;
    let tree = ipc.get_tree()?;
    let now = Instant::now();
    let mut expired = Vec::new();
    for (&index, session) in sessions.iter_mut() {
        let mut windows = Vec::new();
        collect(&tree, &session.workspace, false, &mut windows);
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
        session.windows = windows;
    }
    for index in expired {
        let session = sessions.remove(&index).unwrap();
        if focused.name == session.workspace {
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
        Request::Launch(i) if focused.name == "HOME" => {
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
                sessions.insert(i, launch(ipc, &apps[i], &workspace)?);
            }
        }
        Request::Close(i) if focused.name == "HOME" => {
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
    Ok(focused.name != "HOME")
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

pub fn attach(launcher: &Launcher, apps: Vec<Application>) {
    launcher.set_sway(true);
    let (tx, rx) = mpsc::channel();
    let launch = tx.clone();
    launcher.on_launch(move |i| {
        let _ = launch.send(Request::Launch(i as usize));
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
            let mut request = Request::Refresh;
            loop {
                if matches!(request, Request::Disconnected) {
                    break;
                }
                let status = update(&mut ipc, &apps, &mut sessions, request);
                let disconnected = status.as_ref().is_err_and(|e| e.is::<swayipc::Error>());
                let cards: Vec<_> = apps
                    .iter()
                    .enumerate()
                    .map(|(i, app)| {
                        let count = sessions.get(&i).map(|s| s.windows.len());
                        (app.name.clone(), count)
                    })
                    .collect();
                if ui
                    .upgrade_in_event_loop(move |ui| {
                        match status {
                            Ok(background) => ui.set_background_session(background),
                            Err(e) => ui.set_error_message(format!("{e:#}").into()),
                        }
                        let model = cards
                            .into_iter()
                            .map(|(name, count)| Card {
                                name: name.into(),
                                running: count.is_some_and(|n| n > 0),
                                waiting: count == Some(0),
                                windows: count.unwrap_or_default() as i32,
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
                request = match sessions.values().filter_map(|s| s.deadline).min() {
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
