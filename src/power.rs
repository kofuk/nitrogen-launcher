use crate::Launcher;
use slint::ComponentHandle;
use std::{process::Command, thread};

pub fn attach(launcher: &Launcher) {
    let ui = launcher.as_weak();
    launcher.on_power_off(move || {
        let ui = ui.clone();
        thread::spawn(move || {
            let result = Command::new("systemctl")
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
                    ui.invoke_show_error(format!("Power off failed: {reason}").into());
                }
            });
        });
    });
}
