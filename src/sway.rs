mod manager;
mod route;
mod steam;
mod store;
#[cfg(test)]
mod testing;
mod tree;
use crate::{
    Card, Launcher,
    library::{Application, Library},
};
use anyhow::Result;
use manager::{Manager, Session, Sessions, WorkspaceState, application};
use slint::ComponentHandle;
use std::{
    path::PathBuf,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use swayipc::{Connection, EventType};

enum Request {
    Refresh,
    Reload(Vec<Application>),
    Launch(String, u32),
    Close(String),
    Focus(String, i64),
    Home,
    Disconnected,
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

pub fn attach(launcher: &Launcher, library: Library, data: std::path::PathBuf) {
    launcher.set_sway(true);
    let (tx, rx) = mpsc::channel();
    let changes = tx.clone();
    let apps = crate::watch::start(library, move |next| {
        let _ = changes.send(Request::Reload(next));
    });
    let launch = tx.clone();
    let ui = launcher.as_weak();
    launcher.on_launch(move |i| {
        if let Some(ui) = ui.upgrade() {
            let _ = launch.send(Request::Launch(
                i.to_string(),
                ui.get_preferences().timeout as u32,
            ));
        }
    });
    let focus = tx.clone();
    launcher.on_focus_window(move |i, key| {
        if let Ok(id) = key.parse() {
            let _ = focus.send(Request::Focus(i.to_string(), id));
        }
    });
    let close = tx.clone();
    launcher.on_close_app(move |i| {
        let _ = close.send(Request::Close(i.to_string()));
    });
    let home = tx.clone();
    launcher.on_home(move || {
        let _ = home.send(Request::Home);
    });
    let worker = Worker {
        manager: Manager::new(apps),
        ui: launcher.as_weak(),
        tx,
        rx,
        data,
    };
    thread::spawn(move || worker.run());
}

/// The launcher window or the request channel is gone.
struct Closed;

struct Worker {
    manager: Manager,
    ui: slint::Weak<Launcher>,
    tx: mpsc::Sender<Request>,
    rx: mpsc::Receiver<Request>,
    data: PathBuf,
}

impl Worker {
    fn run(mut self) {
        loop {
            let result = match connect(self.tx.clone()) {
                Ok(ipc) => self.serve(ipc),
                Err(error) => self.wait_for_sway(error),
            };
            if result.is_err() {
                return;
            }
        }
    }

    fn wait_for_sway(&mut self, error: anyhow::Error) -> Result<(), Closed> {
        let message = format!("Sway unavailable: {error}");
        self.ui
            .upgrade_in_event_loop(move |ui| ui.invoke_show_error(message.into()))
            .map_err(|_| Closed)?;
        thread::sleep(Duration::from_secs(2));
        for request in self.rx.try_iter() {
            if let Request::Reload(next) = request {
                self.manager.reload(next);
            }
        }
        Ok(())
    }

    /// Handle requests until the connection to Sway is lost.
    fn serve(&mut self, mut ipc: Connection) -> Result<(), Closed> {
        let store = store::Store::open(&self.data)
            .map_err(|e| eprintln!("Cannot restore sessions: {e}"))
            .ok();
        self.manager.reset(store);
        let mut changed = true;
        let mut request = Request::Refresh;
        loop {
            match request {
                Request::Disconnected => return Ok(()),
                Request::Reload(next) => {
                    self.manager.reload(next);
                    changed = true;
                    request = Request::Refresh;
                }
                _ => {}
            }
            let status = self.manager.update(&mut ipc, request);
            let wait_for_workspace = matches!(status, Ok(WorkspaceState::Unknown));
            let disconnected = status.as_ref().is_err_and(|e| e.is::<swayipc::Error>());
            changed |= self.manager.prune();
            self.publish(status, changed)?;
            changed = false;
            if disconnected {
                thread::sleep(Duration::from_secs(1));
                return Ok(());
            }
            let deadlines = self.manager.sessions.values().filter_map(|s| s.deadline);
            request = match deadlines.min().filter(|_| !wait_for_workspace) {
                Some(deadline) => self
                    .rx
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .unwrap_or(Request::Refresh),
                None => self.rx.recv().map_err(|_| Closed)?,
            };
        }
    }

    fn publish(&self, status: Result<WorkspaceState>, icons: bool) -> Result<(), Closed> {
        let apps = &self.manager.apps;
        let icons = icons.then(|| crate::icon_paths(apps, &self.data));
        let cards: Vec<_> = apps
            .iter()
            .map(|app| {
                let session = self.manager.sessions.get(&app.id);
                let entries = session.map(|s| {
                    s.windows
                        .iter()
                        .zip(&s.titles)
                        .map(|(id, title)| (id.to_string(), title.clone()))
                        .collect::<Vec<_>>()
                });
                (
                    app.id.clone(),
                    app.name.clone(),
                    entries,
                    session.map_or(0, |s| s.last),
                )
            })
            .collect();
        self.ui
            .upgrade_in_event_loop(move |ui| {
                match status {
                    Ok(state) => ui.set_background_session(!matches!(state, WorkspaceState::Home)),
                    Err(e) => ui.invoke_show_error(format!("{e:#}").into()),
                }
                let model = cards
                    .into_iter()
                    .map(|(id, name, entries, last)| Card {
                        id: id.into(),
                        name: name.into(),
                        running: entries.as_ref().is_some_and(|v| !v.is_empty()),
                        waiting: entries.as_ref().is_some_and(Vec::is_empty),
                        last: last as i32,
                        windows: crate::window_model(entries.unwrap_or_default()),
                    })
                    .collect::<Vec<_>>();
                crate::show_cards(&ui, model, icons);
            })
            .map_err(|_| Closed)
    }
}
