use crate::{
    Launcher,
    cards::{self, AppStatus, SessionStatus},
    library::{self, Application, Library},
};
use slint::ComponentHandle;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[derive(Default)]
pub struct Sessions {
    pub running: HashSet<String>,
    pub active: Option<String>,
}

impl Sessions {
    pub fn launch(&mut self, id: &str) {
        self.running.insert(id.to_owned());
        self.active = Some(id.to_owned());
    }

    pub fn home(&mut self) {
        self.active = None;
    }

    pub fn close(&mut self, id: &str) {
        self.running.remove(id);
        if self.active.as_deref() == Some(id) {
            self.home();
        }
    }
}

#[derive(Default)]
struct Mock {
    apps: Vec<Application>,
    sessions: Sessions,
    last: HashMap<String, usize>,
}

impl Mock {
    fn render(&self, ui: &Launcher, data: &std::path::Path, changed: bool) {
        ui.set_playing(self.sessions.active.is_some());
        let apps = self
            .apps
            .iter()
            .map(|app| AppStatus {
                id: app.id.clone(),
                name: app.name.clone(),
                session: self
                    .sessions
                    .running
                    .contains(&app.id)
                    .then(|| SessionStatus {
                        windows: vec![
                            ("0".into(), app.name.clone()),
                            ("1".into(), format!("{} — 2", app.name)),
                        ],
                        last: self.last.get(&app.id).copied().unwrap_or_default(),
                    }),
            })
            .collect();
        let icons = changed.then(|| cards::icon_paths(&self.apps, data));
        cards::show(ui, apps, icons);
    }
}

#[derive(Clone)]
struct Preview {
    state: Arc<Mutex<Mock>>,
    ui: slint::Weak<Launcher>,
    data: PathBuf,
}

impl Preview {
    fn update(&self, edit: impl FnOnce(&mut Mock) -> bool) {
        if let Some(ui) = self.ui.upgrade() {
            let mut state = self.state.lock().unwrap();
            let changed = edit(&mut state);
            state.render(&ui, &self.data, changed);
        }
    }

    fn reload(&self, next: Vec<Application>) {
        self.update(|state| {
            library::replace(&mut state.apps, next, |id| {
                state.sessions.running.contains(id)
            });
            true
        });
    }
}

pub fn attach(launcher: &Launcher, library: Library, data: PathBuf) {
    let preview = Preview {
        state: Arc::new(Mutex::new(Mock::default())),
        ui: launcher.as_weak(),
        data,
    };
    let watcher = preview.clone();
    let apps = crate::watch::start(library, move |next| {
        let watcher = watcher.clone();
        let _ = slint::invoke_from_event_loop(move || watcher.reload(next));
    });
    preview.reload(apps);
    let launch = preview.clone();
    launcher.on_launch(move |id| {
        launch.update(|state| {
            state.sessions.launch(&id);
            false
        })
    });
    let home = preview.clone();
    launcher.on_home(move || {
        home.update(|state| {
            state.sessions.home();
            false
        })
    });
    let focus = preview.clone();
    launcher.on_focus_window(move |id, key| {
        focus.update(|state| {
            state.last.insert(id.to_string(), usize::from(key == "1"));
            state.sessions.launch(&id);
            false
        })
    });
    launcher.on_close_app(move |id| {
        preview.update(|state| {
            state.last.remove(id.as_str());
            state.sessions.close(&id);
            library::prune(&mut state.apps, |id| state.sessions.running.contains(id))
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Library;

    #[test]
    fn home_preserves_sessions_and_resume_does_not_duplicate() {
        let mut sessions = Sessions::default();
        sessions.launch("one");
        sessions.home();
        assert!(sessions.active.is_none());
        sessions.launch("two");
        sessions.launch("one");
        assert_eq!(sessions.running.len(), 2);
        sessions.close("two");
        assert_eq!(sessions.active.as_deref(), Some("one"));
        sessions.close("one");
        assert!(sessions.active.is_none());
        assert!(sessions.running.is_empty());
    }

    #[test]
    fn validates_fixture_and_rejects_duplicates() {
        let fixture = include_str!("../assets/defaults/applications.toml");
        assert_eq!(Library::parse(fixture).unwrap().applications.len(), 4);
        assert!(Library::parse(&fixture.repeat(2)).is_err());
        assert!(Library::parse("applications = [{id='a', name='A', command=' '}]").is_err());
    }
}
