mod config;
mod input;
mod library;
mod mock;
mod motion;
mod settings;
mod sound;
mod sway;
use mock::Sessions;
use slint::ComponentHandle;
use std::{cell::RefCell, rc::Rc};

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
    let icons = library
        .applications
        .iter()
        .map(|app| {
            app.icon
                .as_ref()
                .and_then(|path| {
                    if let Some(name) = path.to_str().and_then(|p| p.strip_prefix("builtin:")) {
                        return Some(launcher.invoke_builtin_icon(name.into()));
                    }
                    let path = paths.data.join(path);
                    slint::Image::load_from_path(&path)
                        .map_err(|_| eprintln!("Cannot load icon {}", path.display()))
                        .ok()
                })
                .unwrap_or_else(|| launcher.invoke_builtin_icon("app".into()))
        })
        .collect::<Vec<_>>();
    launcher.set_icons(Rc::new(slint::VecModel::from(icons)).into());
    launcher.window().set_fullscreen(settings.fullscreen);
    match settings.backend {
        config::Backend::Sway => {
            sway::attach(&launcher, library.applications, paths.data);
            attach_power(&launcher);
        }
        config::Backend::Mock => attach_mock(&launcher, library.applications),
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

fn attach_mock(launcher: &Launcher, apps: Vec<library::Application>) {
    let apps = Rc::new(apps);
    let sessions = Rc::new(RefCell::new(Sessions::default()));
    let ui = launcher.as_weak();
    let last = Rc::new(RefCell::new(vec![0; apps.len()]));
    let refresh = {
        let last = last.clone();
        let apps = apps.clone();
        let sessions = sessions.clone();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let state = sessions.borrow();
            ui.set_playing(state.active.is_some());
            ui.set_apps(
                Rc::new(slint::VecModel::from(
                    apps.iter()
                        .enumerate()
                        .map(|(i, a)| Card {
                            name: a.name.as_str().into(),
                            running: state.running.contains(&a.id),
                            last: last.borrow()[i],
                            windows: window_model(vec![
                                ("0".into(), a.name.clone()),
                                ("1".into(), format!("{} — 2", a.name)),
                            ]),
                            ..Default::default()
                        })
                        .collect::<Vec<_>>(),
                ))
                .into(),
            );
        }
    };
    refresh();
    {
        let (apps, sessions, refresh) = (apps.clone(), sessions.clone(), refresh.clone());
        launcher.on_launch(move |i| {
            sessions.borrow_mut().launch(&apps[i as usize].id);
            refresh();
        });
    }
    {
        let (sessions, refresh) = (sessions.clone(), refresh.clone());
        launcher.on_home(move || {
            sessions.borrow_mut().home();
            refresh();
        });
    }
    {
        let (apps, sessions, refresh) = (apps.clone(), sessions.clone(), refresh.clone());
        let last = last.clone();
        launcher.on_focus_window(move |i, key| {
            last.borrow_mut()[i as usize] = i32::from(key == "1");
            sessions.borrow_mut().launch(&apps[i as usize].id);
            refresh();
        });
    }
    launcher.on_close_app(move |i| {
        last.borrow_mut()[i as usize] = 0;
        sessions.borrow_mut().close(&apps[i as usize].id);
        refresh();
    });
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
