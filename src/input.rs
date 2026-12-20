use crate::{Action, Launcher};
use sdl3::{
    event::Event,
    gamepad::{Axis, Button},
};
use slint::{ComponentHandle, Timer, TimerMode};
use std::time::{Duration, Instant};

fn direction(y: i16, up: bool, down: bool) -> Option<Action> {
    if up || y < -16000 {
        Some(Action::Up)
    } else if down || y > 16000 {
        Some(Action::Down)
    } else {
        None
    }
}

pub fn listen(sdl: &sdl3::Sdl, launcher: &Launcher) -> Result<Timer, sdl3::Error> {
    let subsystem = sdl.gamepad()?;
    let mut events = sdl.event_pump()?;
    let mut pads = Vec::new();
    let mut rescan = true;
    let mut held = None;
    let mut repeat_at = Instant::now();
    let ui = launcher.as_weak();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(16), move || {
        let Some(ui) = ui.upgrade() else { return };
        for event in events.poll_iter() {
            match event {
                Event::GamepadAdded { .. } | Event::GamepadRemoved { .. } => rescan = true,
                Event::GamepadButtonDown { button, .. } => ui.invoke_dispatch(match button {
                    Button::South => Action::Confirm,
                    Button::East => Action::Back,
                    Button::West => Action::Close,
                    Button::Guide => Action::Home,
                    _ => continue,
                }),
                _ => {}
            }
        }
        if rescan {
            pads = subsystem
                .gamepads()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|id| subsystem.open(id).ok())
                .collect();
            rescan = false;
        }
        let current = pads.iter().find_map(|pad| {
            direction(
                pad.axis(Axis::LeftY),
                pad.button(Button::DPadUp),
                pad.button(Button::DPadDown),
            )
        });
        let now = Instant::now();
        if let Some(action) = current
            && (held != current || now >= repeat_at)
        {
            ui.invoke_dispatch(action);
            repeat_at = now + Duration::from_millis(if held == current { 110 } else { 400 });
        }
        held = current;
    });
    Ok(timer)
}

#[test]
fn stick_dead_zone_and_dpad() {
    assert_eq!(direction(15000, false, false), None);
    assert_eq!(direction(i16::MIN, false, false), Some(Action::Up));
    assert_eq!(direction(i16::MAX, false, false), Some(Action::Down));
    assert_eq!(direction(0, true, false), Some(Action::Up));
}
