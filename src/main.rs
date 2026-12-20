use slint::ComponentHandle;

slint::slint! {
    #[edition = "1.19"]
    import { Launcher } from "ui/main.slint";
    export { Launcher }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let sdl = sdl3::init()?;
    let _gamepads = sdl.gamepad()?;

    slint::BackendSelector::new().select()?;
    slint::set_xdg_app_id("org.kofuk.NitrogenLauncher")?;
    let launcher = Launcher::new()?;
    launcher.set_version(env!("CARGO_PKG_VERSION").into());
    launcher.run()?;
    Ok(())
}
