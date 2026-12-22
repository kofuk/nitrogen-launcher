use serde::Deserialize;
use std::collections::HashSet;

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Quirk {
    Steam,
}

#[derive(Deserialize)]
pub struct Application {
    #[serde(skip)]
    pub retired: bool,
    pub id: String,
    pub name: String,
    pub icon: Option<std::path::PathBuf>,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub quirks: Vec<Quirk>,
    pub fullscreen: Option<bool>,
    pub launch_timeout: Option<std::num::NonZeroU32>,
    pub window_match: Option<WindowMatch>,
}

#[derive(Deserialize)]
pub struct Library {
    #[serde(skip)]
    pub file: std::path::PathBuf,
    #[serde(skip)]
    pub source: String,
    pub applications: Vec<Application>,
}

impl Library {
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let mut library: Self = toml::from_str(text)?;
        let mut ids = HashSet::new();
        for app in &library.applications {
            if [&app.id, &app.name, &app.command]
                .iter()
                .any(|s| s.trim().is_empty())
            {
                anyhow::bail!("Application id, name and command must be non-empty");
            }
            if !ids.insert(&app.id) {
                anyhow::bail!("Duplicate application ID: {}", app.id);
            }
        }
        library.source = text.to_owned();
        Ok(library)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowMatch {
    #[serde(default, deserialize_with = "pattern")]
    app_id: Option<regex::Regex>,
    #[serde(default, deserialize_with = "pattern")]
    class: Option<regex::Regex>,
    #[serde(default, deserialize_with = "pattern")]
    title: Option<regex::Regex>,
}

fn pattern<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<regex::Regex>, D::Error> {
    let text = String::deserialize(input)?;
    if text.is_empty() {
        return Err(serde::de::Error::custom("Empty window match pattern"));
    }
    regex::Regex::new(&text)
        .map(Some)
        .map_err(serde::de::Error::custom)
}

impl WindowMatch {
    pub fn matches(&self, app_id: Option<&str>, class: Option<&str>, title: Option<&str>) -> bool {
        let matches = |pattern: &Option<regex::Regex>, value: Option<&str>| {
            pattern
                .as_ref()
                .zip(value)
                .is_some_and(|(re, s)| re.is_match(s))
        };
        let identity = matches(&self.app_id, app_id) || matches(&self.class, class);
        let title_only = self.app_id.is_none() && self.class.is_none() && self.title.is_some();
        (identity || title_only) && (self.title.is_none() || matches(&self.title, title))
    }
}

// Keep removed entries reachable until their running sessions end.
pub fn replace(
    apps: &mut Vec<Application>,
    mut next: Vec<Application>,
    active: impl Fn(&str) -> bool,
) {
    let ids: HashSet<_> = next.iter().map(|app| app.id.clone()).collect();
    for mut old in apps.drain(..) {
        if !ids.contains(&old.id) && active(&old.id) {
            old.retired = true;
            next.push(old);
        }
    }
    *apps = next;
}

// Drop retired entries whose sessions have ended.
pub fn prune(apps: &mut Vec<Application>, active: impl Fn(&str) -> bool) -> bool {
    let count = apps.len();
    apps.retain(|app| !app.retired || active(&app.id));
    apps.len() != count
}

#[test]
fn updates_keep_removed_entries_until_their_sessions_end() {
    let library = || {
        Library::parse(include_str!("../assets/defaults/applications.toml"))
            .unwrap()
            .applications
    };
    let mut apps = library();
    let id = apps[0].id.clone();
    let active = |other: &str| other == id;
    let mut next = library();
    next.swap(0, 1);
    replace(&mut apps, next, active);
    assert_eq!(apps[1].id, id);
    assert!(!apps.iter().any(|app| app.retired));
    replace(&mut apps, vec![], active);
    assert_eq!(apps.len(), 1);
    assert!(apps[0].id == id && apps[0].retired);
    assert!(!prune(&mut apps, active));
    assert!(prune(&mut apps, |_| false));
    assert!(apps.is_empty());
}

#[test]
fn native_and_xwayland_identifiers_are_alternatives() {
    let rule: WindowMatch = toml::from_str("app_id='^native$'\nclass='^X$'\ntitle='Game'").unwrap();
    assert!(rule.matches(Some("native"), None, Some("Game")));
    assert!(rule.matches(None, Some("X"), Some("Game 2")));
    assert!(!rule.matches(None, Some("X"), Some("Other")));
    assert!(!rule.matches(Some("unrelated"), None, Some("Game")));
    assert!(toml::from_str::<WindowMatch>("class='['").is_err());
}
