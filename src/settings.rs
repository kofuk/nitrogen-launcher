use crate::{Launcher, Preferences, config::Settings};
use anyhow::{Context, Result};
use slint::ComponentHandle;
use std::{fs, io::Write, path::Path};
use toml_edit::{DocumentMut, Item, Value};

impl From<&Settings> for Preferences {
    fn from(settings: &Settings) -> Self {
        Self {
            scale: settings.ui.scale,
            animations: settings.ui.animations,
            sound_effects: settings.ui.sound_effects,
            sound_volume: settings.ui.sound_volume.into(),
            dead_zone: settings.gamepad.dead_zone.into(),
            delay: settings.gamepad.repeat_delay_ms.min(i32::MAX as u32) as i32,
            interval: settings.gamepad.repeat_interval_ms.min(i32::MAX as u32) as i32,
            timeout: settings.launch_timeout.get().min(i32::MAX as u32) as i32,
        }
    }
}

fn replace(item: &mut Item, value: impl Into<Value>) {
    let mut value = value.into();
    if let Some(previous) = item.as_value() {
        *value.decor_mut() = previous.decor().clone();
    }
    *item = Item::Value(value);
}

fn save(path: &Path, old: &Preferences, new: &Preferences) -> Result<Preferences> {
    // Follow a user-managed symlink and replace its target in the same directory.
    let path = path.canonicalize()?;
    let source = fs::read_to_string(&path)?;
    Settings::parse(&source)?;
    let mut doc = source.parse::<DocumentMut>()?;
    if old.scale != new.scale {
        replace(
            &mut doc["ui"]["scale"],
            new.scale.to_string().parse::<f64>()?,
        );
    }
    if old.animations != new.animations {
        replace(&mut doc["ui"]["animations"], new.animations);
    }
    if old.sound_effects != new.sound_effects {
        replace(&mut doc["ui"]["sound_effects"], new.sound_effects);
    }
    if old.sound_volume != new.sound_volume {
        replace(&mut doc["ui"]["sound_volume"], i64::from(new.sound_volume));
    }
    if old.timeout != new.timeout {
        replace(&mut doc["launch_timeout"], i64::from(new.timeout));
    }
    for (key, before, after) in [
        ("dead_zone", old.dead_zone, new.dead_zone),
        ("repeat_delay_ms", old.delay, new.delay),
        ("repeat_interval_ms", old.interval, new.interval),
    ] {
        if before != after {
            replace(&mut doc["gamepad"][key], i64::from(after));
        }
    }
    let text = doc.to_string();
    let settings = Settings::parse(&text)?;
    if text != source {
        let mut tmp = tempfile::NamedTempFile::new_in(
            path.parent().context("Missing configuration directory")?,
        )?;
        tmp.write_all(text.as_bytes())?;
        tmp.as_file()
            .set_permissions(fs::metadata(&path)?.permissions())?;
        tmp.as_file().sync_all()?;
        tmp.persist(path)?;
    }
    Ok((&settings).into())
}

pub fn attach(launcher: &Launcher, settings: &Settings) {
    launcher.set_preferences(settings.into());
    let weak = launcher.as_weak();
    let file = settings.file.clone();
    launcher.on_save_settings(move |new| {
        let weak = weak.clone();
        let Some(ui) = weak.upgrade() else { return };
        let old = ui.get_preferences();
        let file = file.clone();
        std::thread::spawn(move || {
            let result = save(&file, &old, &new);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                ui.set_saving(false);
                match result {
                    Ok(prefs) => {
                        ui.set_preferences(prefs);
                        ui.set_configuring(false);
                    }
                    Err(e) => ui
                        .set_error_message(format!("Cannot save {}: {e:#}", file.display()).into()),
                }
            });
        });
    });
}

#[test]
fn saves_only_edits_and_preserves_comments() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("custom.toml");
    let text = "backend = 'sway'\nlaunch_timeout = 40 # seconds\n";
    fs::write(&path, text)?;
    let old = Preferences::from(&Settings::parse(text)?);
    let new = Preferences {
        scale: 1.25,
        sound_effects: false,
        sound_volume: 35,
        dead_zone: 9000,
        timeout: 55,
        ..old.clone()
    };
    let actual = save(&path, &old, &new)?;
    assert!(!actual.sound_effects);
    assert_eq!(actual.sound_volume, 35);
    assert_eq!(actual.scale, 1.25);
    assert_eq!(actual.dead_zone, 9000);
    assert_eq!(actual.timeout, 55);
    let saved = fs::read_to_string(&path)?;
    assert!(saved.contains("backend = 'sway'"));
    assert!(saved.contains("55 # seconds"));
    fs::write(&path, "invalid = [")?;
    assert!(save(&path, &old, &new).is_err());
    assert_eq!(fs::read_to_string(path)?, "invalid = [");
    Ok(())
}
