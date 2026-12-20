mod input;
mod library;
mod mock;
mod sway;
use library::Library;
use mock::Sessions;
use slint::ComponentHandle;
use std::{cell::RefCell, rc::Rc};

slint::slint! {
    #[edition = "1.19"]
    import { Launcher, Action, Card } from "ui/main.slint";
    export { Launcher, Action, Card }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let sdl = sdl3::init()?;

    slint::BackendSelector::new().select()?;
    slint::set_xdg_app_id("org.kofuk.NitrogenLauncher")?;
    let launcher = Launcher::new()?;
    let mut args = std::env::args().skip(1);
    let mut config = None;
    let mut real = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--backend" => real = match args.next().as_deref() {
                Some("mock") => false,
                Some("sway") => true,
                _ => return Err("Expected mock or sway".into()),
            },
            "--windowed" => launcher.window().set_fullscreen(false),
            "--fullscreen" => launcher.window().set_fullscreen(true),
            "--applications" => config = Some(args.next().ok_or("Missing applications file")?),
            _ => return Err("Usage: nitrogen-launcher [--backend mock|sway] [--windowed|--fullscreen] [--applications PATH]".into()),
        }
    }
    let text = match config {
        Some(path) => std::fs::read_to_string(path)?,
        None => include_str!("../dev/fixtures/applications.toml").to_owned(),
    };
    let apps = Library::parse(&text)?.applications;
    if real {
        sway::attach(&launcher, apps);
    } else {
        attach_mock(&launcher, apps);
    }
    let _input = input::listen(&sdl, &launcher)?;
    launcher.run()?;
    Ok(())
}

fn attach_mock(launcher: &Launcher, apps: Vec<library::Application>) {
    let apps = Rc::new(apps);
    let sessions = Rc::new(RefCell::new(Sessions::default()));
    let ui = launcher.as_weak();
    let refresh = {
        let apps = apps.clone();
        let sessions = sessions.clone();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let state = sessions.borrow();
            ui.set_playing(state.active.is_some());
            ui.set_apps(
                Rc::new(slint::VecModel::from(
                    apps.iter()
                        .map(|a| Card {
                            name: a.name.as_str().into(),
                            running: state.running.contains(&a.id),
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
    launcher.on_close_app(move |i| {
        sessions.borrow_mut().close(&apps[i as usize].id);
        refresh();
    });
}
