use crate::library::Library;
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::{
    env, fs,
    io::{ErrorKind, Write},
    num::NonZeroU32,
    path::{Path, PathBuf},
};

const SETTINGS: &str = include_str!("../assets/defaults/config.toml");
const APPLICATIONS: &str = include_str!("../assets/defaults/applications.toml");

#[derive(Deserialize, Default, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    #[default]
    Mock,
    Sway,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    #[serde(skip)]
    pub file: PathBuf,
    pub backend: Backend,
    pub fullscreen: bool,
    pub launch_timeout: NonZeroU32,
    pub ui: Ui,
    pub gamepad: Gamepad,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            file: PathBuf::new(),
            backend: Backend::Mock,
            fullscreen: false,
            launch_timeout: NonZeroU32::new(30).unwrap(),
            ui: Ui::default(),
            gamepad: Gamepad::default(),
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Ui {
    pub scale: f32,
    pub animations: bool,
    pub sound_effects: bool,
    pub sound_volume: u8,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            scale: 1.0,
            animations: true,
            sound_effects: true,
            sound_volume: 50,
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Gamepad {
    pub dead_zone: i16,
    pub repeat_delay_ms: u32,
    pub repeat_interval_ms: u32,
}

impl Default for Gamepad {
    fn default() -> Self {
        Self {
            dead_zone: 16000,
            repeat_delay_ms: 230,
            repeat_interval_ms: 90,
        }
    }
}

impl Settings {
    pub(crate) fn parse(text: &str) -> Result<Self> {
        let settings: Self = toml::from_str(text)?;
        ensure!(
            settings.ui.sound_volume <= 100,
            "ui.sound_volume must be between 0 and 100"
        );
        ensure!(
            (0.5..=2.0).contains(&settings.ui.scale),
            "ui.scale must be between 0.5 and 2.0"
        );
        ensure!(
            (0..i16::MAX).contains(&settings.gamepad.dead_zone),
            "gamepad.dead_zone must be between 0 and 32766"
        );
        ensure!(
            settings.gamepad.repeat_interval_ms > 0,
            "gamepad.repeat_interval_ms must be positive"
        );
        Ok(settings)
    }
}

/// Command-line options, which take precedence over the configuration file.
#[derive(Default)]
pub struct Args {
    config: Option<PathBuf>,
    applications: Option<PathBuf>,
    backend: Option<Backend>,
    fullscreen: Option<bool>,
}

impl Args {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self> {
        let mut parsed = Self::default();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--config" => {
                    parsed.config = Some(args.next().context("Missing configuration file")?.into())
                }
                "--applications" => {
                    parsed.applications =
                        Some(args.next().context("Missing applications file")?.into())
                }
                "--backend" => {
                    parsed.backend = Some(match args.next().as_deref() {
                        Some("mock") => Backend::Mock,
                        Some("sway") => Backend::Sway,
                        _ => bail!("Expected mock or sway"),
                    })
                }
                "--fullscreen" => parsed.fullscreen = Some(true),
                "--windowed" => parsed.fullscreen = Some(false),
                _ => bail!("Unknown argument: {arg}"),
            }
        }
        Ok(parsed)
    }
}

pub struct Paths {
    pub config: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
}

fn base(value: Option<PathBuf>, home: Option<&Path>, fallback: &str) -> Result<PathBuf> {
    let root = value
        .filter(|p| p.is_absolute())
        .or_else(|| home.filter(|h| h.is_absolute()).map(|h| h.join(fallback)))
        .context("Missing absolute HOME or XDG directory")?;
    Ok(root.join("nitrogen-launcher"))
}

impl Paths {
    pub fn discover() -> Result<Self> {
        let home = env::var_os("HOME").map(PathBuf::from);
        let resolve = |key: &str, fallback| {
            base(
                env::var_os(key).map(PathBuf::from),
                home.as_deref(),
                fallback,
            )
        };
        Ok(Self {
            config: resolve("XDG_CONFIG_HOME", ".config")?,
            data: resolve("XDG_DATA_HOME", ".local/share")?,
            cache: resolve("XDG_CACHE_HOME", ".cache")?,
        })
    }

    fn initialize(&self) -> Result<()> {
        for dir in [
            &self.config,
            &self.data.join("covers"),
            &self.data.join("icons"),
            &self.cache.join("images"),
        ] {
            fs::create_dir_all(dir).with_context(|| format!("Cannot create {}", dir.display()))?;
        }
        for (name, text) in [
            ("config.toml", SETTINGS),
            ("applications.toml", APPLICATIONS),
        ] {
            let path = self.config.join(name);
            match fs::File::create_new(&path) {
                Ok(mut file) => file
                    .write_all(text.as_bytes())
                    .with_context(|| format!("Cannot write {}", path.display()))?,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => {
                    return Err(e).with_context(|| format!("Cannot create {}", path.display()));
                }
            }
        }
        Ok(())
    }

    pub fn load(&self, args: Args) -> Result<(Settings, Library)> {
        let config = args
            .config
            .unwrap_or_else(|| self.config.join("config.toml"));
        let applications = args
            .applications
            .unwrap_or_else(|| self.config.join("applications.toml"));
        self.initialize()?;
        let read = |path: &Path| {
            fs::read_to_string(path).with_context(|| format!("Cannot read {}", path.display()))
        };
        let mut settings = Settings::parse(&read(&config)?)
            .with_context(|| format!("Invalid configuration in {}", config.display()))?;
        if let Some(value) = args.backend {
            settings.backend = value;
        }
        if let Some(value) = args.fullscreen {
            settings.fullscreen = value;
        }
        settings.file = config;
        let mut library = Library::parse(&read(&applications)?)
            .with_context(|| format!("Invalid library in {}", applications.display()))?;
        library.file = applications;
        Ok((settings, library))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(root: &Path) -> Paths {
        Paths {
            config: root.join("config"),
            data: root.join("data"),
            cache: root.join("cache"),
        }
    }

    #[test]
    fn only_absolute_xdg_paths_override_home() {
        let home = Some(Path::new("/home/test"));
        for value in [None, Some("".into()), Some("relative".into())] {
            assert_eq!(
                base(value, home, ".config").unwrap(),
                Path::new("/home/test/.config/nitrogen-launcher")
            );
        }
        assert_eq!(
            base(Some("/other".into()), None, ".config").unwrap(),
            Path::new("/other/nitrogen-launcher")
        );
        assert!(base(None, None, ".config").is_err());
    }

    #[test]
    fn initializes_once_and_preserves_customizations() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let paths = paths(dir.path());
        let (defaults, library) = paths.load(Args::default())?;
        assert_eq!(defaults.backend, Backend::Mock);
        assert!(!library.applications.is_empty());
        assert!(paths.data.join("covers").is_dir());
        assert!(paths.cache.join("images").is_dir());
        let config = paths.config.join("config.toml");
        let apps = paths.config.join("applications.toml");
        let custom = "backend='sway'\nfullscreen=true\nlaunch_timeout=60\n[gamepad]\ndead_zone=42";
        fs::write(&config, custom)?;
        fs::write(
            &apps,
            "[[applications]]\nid='a'\nname='A'\ncommand='foo'\n[[applications]]\nid='b'\nname='B'\ncommand='bar'\nlaunch_timeout=5",
        )?;
        let (settings, library) = paths.load(Args::parse(
            ["--backend", "mock", "--windowed"]
                .into_iter()
                .map(String::from),
        )?)?;
        assert_eq!(settings.backend, Backend::Mock);
        assert!(!settings.fullscreen);
        assert_eq!(settings.gamepad.dead_zone, 42);
        assert_eq!(settings.gamepad.repeat_interval_ms, 90);
        assert_eq!(
            library.applications[0]
                .launch_timeout
                .unwrap_or(settings.launch_timeout)
                .get(),
            60
        );
        assert_eq!(library.applications[1].launch_timeout.unwrap().get(), 5);
        assert_eq!(fs::read_to_string(&config)?, custom);
        fs::write(&config, "backend='invalid'")?;
        assert!(paths.load(Args::default()).is_err());
        assert_eq!(fs::read_to_string(config)?, "backend='invalid'");
        Ok(())
    }

    #[test]
    fn rejects_invalid_settings() {
        for text in [
            "launch_timeout=0",
            "ui.scale=nan",
            "gamepad.dead_zone=-1",
            "gamepad.repeat_interval_ms=0",
            "fullscren=true",
        ] {
            assert!(Settings::parse(text).is_err(), "{text}");
        }
    }
}
