use serde::Deserialize;
use std::collections::HashSet;

#[derive(Deserialize)]
pub struct Application {
    pub id: String,
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub fullscreen: Option<bool>,
    pub launch_timeout: Option<u32>,
}

#[derive(Deserialize)]
pub struct Library {
    pub applications: Vec<Application>,
}

impl Library {
    pub fn parse(text: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let library: Self = toml::from_str(text)?;
        let mut ids = HashSet::new();
        for app in &library.applications {
            if [&app.id, &app.name, &app.command]
                .iter()
                .any(|s| s.trim().is_empty())
            {
                return Err("Application id, name and command must be non-empty".into());
            }
            if !ids.insert(&app.id) {
                return Err(format!("Duplicate application ID: {}", app.id).into());
            }
        }
        Ok(library)
    }
}
