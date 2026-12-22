//! Present applications from either backend in the launcher window.
use crate::{Card, Launcher, WindowEntry, library::Application};
use slint::{Image, Model, ModelRc, VecModel};
use std::path::{Path, PathBuf};

/// An application and its session, in a form that can cross threads.
pub struct AppStatus {
    pub id: String,
    pub name: String,
    pub session: Option<SessionStatus>,
}

#[derive(Default)]
pub struct SessionStatus {
    /// Window keys and titles. Empty while the application is starting or closing.
    pub windows: Vec<(String, String)>,
    /// Position of the window that had focus last.
    pub last: usize,
}

impl From<AppStatus> for Card {
    fn from(app: AppStatus) -> Self {
        let active = app.session.is_some();
        let session = app.session.unwrap_or_default();
        let running = !session.windows.is_empty();
        Self {
            id: app.id.into(),
            name: app.name.into(),
            running,
            waiting: active && !running,
            last: session.last as i32,
            windows: model(session.windows.into_iter().map(|(key, title)| WindowEntry {
                key: key.into(),
                title: title.into(),
            })),
        }
    }
}

fn model<T: Clone + 'static>(items: impl Iterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from_iter(items))
}

/// Resolve each application's icon to a `builtin:` name or a file below `data`.
pub fn icon_paths(apps: &[Application], data: &Path) -> Vec<Option<PathBuf>> {
    apps.iter()
        .map(|app| {
            app.icon.as_ref().map(|path| {
                if path.to_string_lossy().starts_with("builtin:") {
                    path.clone()
                } else {
                    data.join(path)
                }
            })
        })
        .collect()
}

/// Update the application list. Pass `icons` only when the library itself changed.
pub fn show(launcher: &Launcher, apps: Vec<AppStatus>, icons: Option<Vec<Option<PathBuf>>>) {
    let cards: Vec<Card> = apps.into_iter().map(Into::into).collect();
    if let Some(paths) = icons {
        // Follow the selected application if it moved.
        let index = launcher.get_selected() as usize;
        let selected = launcher
            .get_apps()
            .row_data(index)
            .and_then(|old| cards.iter().position(|card| card.id == old.id))
            .unwrap_or_else(|| index.min(cards.len().saturating_sub(1)));
        launcher.invoke_library_selection(selected as i32);
        let icons = paths
            .iter()
            .map(|path| load_icon(launcher, path.as_deref()));
        launcher.set_icons(model(icons));
    }
    launcher.set_apps(model(cards.into_iter()));
}

fn load_icon(launcher: &Launcher, path: Option<&Path>) -> Image {
    let builtin = |name: &str| launcher.invoke_builtin_icon(name.into());
    let Some(path) = path else {
        return builtin("app");
    };
    if let Some(name) = path.to_str().and_then(|p| p.strip_prefix("builtin:")) {
        return builtin(name);
    }
    Image::load_from_path(path).unwrap_or_else(|_| {
        eprintln!("Cannot load icon {}", path.display());
        builtin("app")
    })
}
