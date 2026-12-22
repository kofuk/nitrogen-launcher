mod config;
mod input;
mod library;
mod mock;
mod motion;
mod settings;
mod sound;
mod sway;
mod watch;
use slint::{ComponentHandle, Model};
use std::{path::PathBuf, rc::Rc};

slint::slint! {
    #[edition = "1.19"]
    import { Launcher, Action, Card, Preferences, Cue, WindowEntry } from "ui/main.slint";
    export { Launcher, Action, Card, Preferences, Cue, WindowEntry }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let paths = config::Paths::discover()?;
    let (settings, library) = paths.load(std::env::args().skip(1))?;
    let sdl = sdl3::init()?;

    slint::BackendSelector::new().select()?;
    slint::set_xdg_app_id("org.kofuk.NitrogenLauncher")?;
    let launcher = Launcher::new()?;
    launcher.set_version(env!("CARGO_PKG_VERSION").into());
    settings::attach(&launcher, &settings);
    if let Err(error) = sound::attach(&sdl, &launcher) {
        eprintln!("Sound effects unavailable: {error}");
    }
    launcher.window().set_fullscreen(settings.fullscreen);
    match settings.backend {
        config::Backend::Sway => {
            sway::attach(&launcher, library, paths.data);
            attach_power(&launcher);
        }
        config::Backend::Mock => mock::attach(&launcher, library, paths.data),
    }
    let _motion = motion::animate(&launcher);
    let _input = input::listen(&sdl, &launcher)?;
    launcher.run()?;
    Ok(())
}

fn window_model(entries: Vec<(String, String)>) -> slint::ModelRc<WindowEntry> {
    Rc::new(slint::VecModel::from(
        entries
            .into_iter()
            .map(|(key, title)| WindowEntry {
                key: key.into(),
                title: title.into(),
            })
            .collect::<Vec<_>>(),
    ))
    .into()
}

fn icon_paths(apps: &[library::Application], data: &std::path::Path) -> Vec<Option<PathBuf>> {
    apps.iter()
        .map(|a| {
            a.icon.as_ref().map(|p| {
                if p.to_string_lossy().starts_with("builtin:") {
                    p.clone()
                } else {
                    data.join(p)
                }
            })
        })
        .collect()
}

fn show_cards(launcher: &Launcher, cards: Vec<Card>, icons: Option<Vec<Option<PathBuf>>>) {
    if let Some(paths) = icons {
        let index = launcher.get_selected() as usize;
        let selected = launcher
            .get_apps()
            .row_data(index)
            .and_then(|old| cards.iter().position(|card| card.id == old.id))
            .unwrap_or_else(|| index.min(cards.len().saturating_sub(1)));
        launcher.invoke_library_selection(selected as i32);
        let icons = paths
            .iter()
            .map(|app| {
                app.as_ref()
                    .and_then(|path| {
                        if let Some(name) = path.to_str().and_then(|p| p.strip_prefix("builtin:")) {
                            return Some(launcher.invoke_builtin_icon(name.into()));
                        }

                        slint::Image::load_from_path(path)
                            .map_err(|_| eprintln!("Cannot load icon {}", path.display()))
                            .ok()
                    })
                    .unwrap_or_else(|| launcher.invoke_builtin_icon("app".into()))
            })
            .collect::<Vec<_>>();
        launcher.set_icons(Rc::new(slint::VecModel::from(icons)).into());
    }
    launcher.set_apps(Rc::new(slint::VecModel::from(cards)).into());
}

fn attach_power(launcher: &Launcher) {
    let ui = launcher.as_weak();
    launcher.on_power_off(move || {
        let ui = ui.clone();
        std::thread::spawn(move || {
            let result = std::process::Command::new("systemctl")
                .args(["--no-ask-password", "poweroff"])
                .output();
            let failure = match result {
                Ok(output) if output.status.success() => None,
                Ok(output) => Some(format!(
                    "{} {}",
                    output.status,
                    String::from_utf8_lossy(&output.stderr).trim()
                )),
                Err(error) => Some(error.to_string()),
            };
            let _ = ui.upgrade_in_event_loop(move |ui| {
                ui.set_power_pending(false);
                if let Some(reason) = failure {
                    ui.set_error_message(format!("Power off failed: {reason}").into());
                }
            });
        });
    });
}
