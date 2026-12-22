mod cards;
mod config;
mod input;
mod library;
mod mock;
mod motion;
mod power;
mod settings;
mod sound;
mod sway;
mod toasts;
mod watch;
use slint::ComponentHandle;

slint::slint! {
    #[edition = "1.19"]
    import { Launcher, Action, Card, Preferences, Cue, Slide, Toast, WindowEntry } from "ui/main.slint";
    export { Launcher, Action, Card, Preferences, Cue, Slide, Toast, WindowEntry }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let paths = config::Paths::discover()?;
    let (settings, library) = paths.load(config::Args::parse(std::env::args().skip(1))?)?;
    let sdl = sdl3::init()?;

    slint::BackendSelector::new().select()?;
    slint::set_xdg_app_id("org.kofuk.NitrogenLauncher")?;
    let launcher = Launcher::new()?;
    launcher.set_version(env!("CARGO_PKG_VERSION").into());
    toasts::attach(&launcher);
    settings::attach(&launcher, &settings);
    if let Err(error) = sound::attach(&sdl, &launcher) {
        eprintln!("Sound effects unavailable: {error}");
    }
    launcher.window().set_fullscreen(settings.fullscreen);
    match settings.backend {
        config::Backend::Sway => {
            sway::attach(&launcher, library, paths.data);
            power::attach(&launcher);
        }
        config::Backend::Mock => mock::attach(&launcher, library, paths.data),
    }
    let _motion = motion::animate(&launcher);
    let _input = input::listen(&sdl, &launcher)?;
    launcher.run()?;
    Ok(())
}
