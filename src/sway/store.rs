use super::{Application, Session, Sessions};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    env, fs,
    os::unix::fs::MetadataExt,
    path::PathBuf,
};

#[derive(Deserialize, Serialize, PartialEq, Default)]
struct Snapshot {
    compositor: String,
    apps: BTreeMap<String, Saved>,
}

#[derive(Deserialize, Serialize, PartialEq)]
struct Saved {
    number: u32,
    windows: Vec<i64>,
}

pub(super) struct Store {
    file: PathBuf,
    snapshot: Snapshot,
}

impl Store {
    pub fn open() -> Result<Self> {
        let dir = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")))
            .context("No data directory")?
            .join("nitrogen-launcher");
        fs::create_dir_all(&dir)?;
        let file = dir.join("sessions.json");
        let socket = env::var_os("SWAYSOCK").context("Missing SWAYSOCK")?;
        let meta = fs::metadata(&socket)?;
        let compositor = format!(
            "{socket:?}:{}:{}:{}",
            meta.ino(),
            meta.ctime(),
            meta.ctime_nsec()
        );
        let snapshot = match fs::read(&file) {
            Ok(data) => serde_json::from_slice::<Snapshot>(&data).unwrap_or_default(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Snapshot::default(),
            Err(e) => return Err(e.into()),
        };
        let snapshot = if snapshot.compositor == compositor {
            snapshot
        } else {
            Snapshot {
                compositor,
                ..Default::default()
            }
        };
        Ok(Self { file, snapshot })
    }

    pub fn restore(&self, apps: &[Application], live: &HashMap<i64, String>) -> Sessions {
        let mut sessions = Sessions::new();
        for (index, app) in apps.iter().enumerate() {
            let Some(saved) = self.snapshot.apps.get(&app.id) else {
                continue;
            };
            let workspace = format!("APP:{}", saved.number);
            if saved.number == 0
                || self
                    .snapshot
                    .apps
                    .values()
                    .filter(|s| s.number == saved.number)
                    .count()
                    != 1
            {
                continue;
            }
            let windows: Vec<_> = saved
                .windows
                .iter()
                .copied()
                .filter(|id| live.get(id) == Some(&workspace))
                .collect();
            if !windows.is_empty() {
                sessions.insert(
                    index,
                    Session {
                        workspace,
                        windows,
                        started: true,
                        deadline: None,
                        preexisting: live.keys().copied().collect(),
                    },
                );
            }
        }
        sessions
    }

    pub fn save(&mut self, apps: &[Application], sessions: &Sessions) -> Result<()> {
        let mut entries = BTreeMap::new();
        for (&index, session) in sessions {
            if !session.windows.is_empty() {
                let number = session
                    .workspace
                    .strip_prefix("APP:")
                    .context("Invalid workspace")?
                    .parse()?;
                entries.insert(
                    apps[index].id.clone(),
                    Saved {
                        number,
                        windows: session.windows.clone(),
                    },
                );
            }
        }
        if self.snapshot.apps != entries {
            let next = Snapshot {
                compositor: self.snapshot.compositor.clone(),
                apps: entries,
            };
            let tmp = self
                .file
                .with_extension(format!("{}.tmp", std::process::id()));
            fs::write(&tmp, serde_json::to_vec(&next)?)?;
            fs::rename(tmp, &self.file)?;
            self.snapshot = next;
        }
        Ok(())
    }
}

#[test]
fn restoration_requires_a_surviving_window_on_the_same_workspace() {
    let apps = crate::library::Library::parse(include_str!("../../dev/fixtures/sway.toml"))
        .unwrap()
        .applications;
    let store = Store {
        file: PathBuf::new(),
        snapshot: Snapshot {
            apps: BTreeMap::from([(
                "foot".into(),
                Saved {
                    number: 1,
                    windows: vec![8],
                },
            )]),
            ..Default::default()
        },
    };
    assert!(
        store
            .restore(
                &apps,
                &HashMap::from([(8, "HOME".into()), (9, "APP:1".into())])
            )
            .is_empty()
    );
    assert_eq!(
        store.restore(&apps, &HashMap::from([(8, "APP:1".into())]))[&0].windows,
        vec![8]
    );
}
