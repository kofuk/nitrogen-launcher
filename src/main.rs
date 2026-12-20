mod config;
mod input;
mod library;
mod mock;
mod sway;
use mock::Sessions;
use slint::ComponentHandle;
use std::{cell::RefCell, rc::Rc};

slint::slint! {
    #[edition = "1.19"]
    import { Launcher, Action, Card } from "ui/main.slint";
    export { Launcher, Action, Card }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let paths = config::Paths::discover()?;
    let (settings, library) = paths.load(std::env::args().skip(1))?;
    let sdl = sdl3::init()?;

    slint::BackendSelector::new().select()?;
    slint::set_xdg_app_id("org.kofuk.NitrogenLauncher")?;
    let launcher = Launcher::new()?;
    launcher.set_ui_scale(settings.ui.scale);
    launcher.set_animations(settings.ui.animations);
    launcher.window().set_fullscreen(settings.fullscreen);
    match settings.backend {
        config::Backend::Sway => sway::attach(&launcher, library.applications, paths.data),
        config::Backend::Mock => attach_mock(&launcher, library.applications),
    }
    let _input = input::listen(&sdl, &launcher, settings.gamepad)?;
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
