use crate::{Action, Launcher};
use sdl3::{
    event::Event,
    gamepad::{Axis, Button},
};
use slint::{ComponentHandle, Timer, TimerMode};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

fn direction(dead_zone: i16, y: i16, up: bool, down: bool) -> Option<Action> {
    if up || y < -dead_zone {
        Some(Action::Up)
    } else if down || y > dead_zone {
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
    // Handle the first press synchronously so taps shorter than a frame still register.
    let keyboard = Rc::new(Cell::new(None::<(Action, Instant)>));
    let key = keyboard.clone();
    let weak = launcher.as_weak();
    launcher.on_direction_key(move |action, pressed| {
        if pressed {
            if let Some(ui) = weak.upgrade() {
                let delay = Duration::from_millis(ui.get_preferences().delay as u64);
                key.set(Some((action, Instant::now() + delay)));
                ui.invoke_dispatch(action);
            }
        } else if key.get().is_some_and(|(held, _)| held == action) {
            key.set(None);
        }
    });
    let key = keyboard.clone();
    launcher.on_clear_keys(move || key.set(None));
    let mut held = None;
    let mut repeat_at = Instant::now();
    let ui = launcher.as_weak();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(16), move || {
        let Some(ui) = ui.upgrade() else { return };
        for event in events.poll_iter() {
            match event {
                // SDL reports SIGINT and SIGTERM as quit events.
                Event::Quit { .. } => {
                    let _ = slint::quit_event_loop();
                }
                Event::GamepadAdded { .. } | Event::GamepadRemoved { .. } => rescan = true,
                Event::GamepadButtonDown { button, .. } => ui.invoke_dispatch(match button {
                    Button::South => Action::Confirm,
                    Button::East => Action::Back,
                    Button::West => Action::Close,
                    Button::Start => Action::Menu,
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
        let settings = ui.get_preferences();
        let current = pads.iter().find_map(|pad| {
            let x = pad.axis(Axis::LeftX);
            let horizontal = x.unsigned_abs() > pad.axis(Axis::LeftY).unsigned_abs();
            if pad.button(Button::DPadLeft) || (horizontal && i32::from(x) < -settings.dead_zone) {
                return Some(Action::Left);
            }
            if pad.button(Button::DPadRight) || (horizontal && i32::from(x) > settings.dead_zone) {
                return Some(Action::Right);
            }
            direction(
                settings.dead_zone as i16,
                pad.axis(Axis::LeftY),
                pad.button(Button::DPadUp),
                pad.button(Button::DPadDown),
            )
        });
        let now = Instant::now();
        if let Some((action, next)) = keyboard.get()
            && now >= next
        {
            keyboard.set(Some((
                action,
                now + Duration::from_millis(settings.interval as u64),
            )));
            ui.invoke_dispatch(action);
        }
        if let Some(action) = current
            && (held != current || now >= repeat_at)
        {
            ui.invoke_dispatch(action);
            repeat_at = now
                + Duration::from_millis(if held == current {
                    settings.interval as u64
                } else {
                    settings.delay as u64
                });
        }
        held = current;
    });
    Ok(timer)
}

#[test]
fn stick_dead_zone_and_dpad() {
    assert_eq!(direction(16000, 15000, false, false), None);
    assert_eq!(direction(16000, i16::MIN, false, false), Some(Action::Up));
    assert_eq!(direction(16000, i16::MAX, false, false), Some(Action::Down));
    assert_eq!(direction(16000, 0, true, false), Some(Action::Up));
}
