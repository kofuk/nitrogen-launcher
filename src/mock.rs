use std::collections::HashSet;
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

use crate::{
    Card, Launcher,
    library::{self, Application, Library},
};
use slint::ComponentHandle;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[derive(Default)]
struct Mock {
    apps: Vec<Application>,
    sessions: Sessions,
    last: HashMap<String, i32>,
}

impl Mock {
    fn render(&self, ui: &Launcher, data: &std::path::Path, changed: bool) {
        ui.set_playing(self.sessions.active.is_some());
        let cards = self
            .apps
            .iter()
            .map(|a| Card {
                id: a.id.as_str().into(),
                name: a.name.as_str().into(),
                running: self.sessions.running.contains(&a.id),
                last: self.last.get(&a.id).copied().unwrap_or_default(),
                windows: crate::window_model(vec![
                    ("0".into(), a.name.clone()),
                    ("1".into(), format!("{} — 2", a.name)),
                ]),
                ..Default::default()
            })
            .collect();
        crate::show_cards(
            ui,
            cards,
            changed.then(|| crate::icon_paths(&self.apps, data)),
        );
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
            state.last.insert(id.to_string(), i32::from(key == "1"));
            state.sessions.launch(&id);
            false
        })
    });
    launcher.on_close_app(move |id| {
        preview.update(|state| {
            state.last.remove(id.as_str());
            state.sessions.close(&id);
            let count = state.apps.len();
            state.apps.retain(|a| !a.retired || a.id != id.as_str());
            state.apps.len() != count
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
