use serde::Deserialize;
use std::collections::HashSet;

#[derive(Deserialize)]
pub struct Application {
    pub id: String,
    pub name: String,
    pub command: String,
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

#[derive(Default)]
pub struct Sessions {
    pub running: HashSet<String>,
    pub active: Option<String>,
}

impl Sessions {
    pub fn launch(&mut self, id: &str) {
        self.running.insert(id.to_owned());
        self.active = Some(id.to_owned());
    }

    pub fn home(&mut self) {
        self.active = None;
    }

    pub fn close(&mut self, id: &str) {
        self.running.remove(id);
        if self.active.as_deref() == Some(id) {
            self.home();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_preserves_sessions_and_resume_does_not_duplicate() {
        let mut sessions = Sessions::default();
        sessions.launch("one");
        sessions.home();
        assert!(sessions.active.is_none());
        sessions.launch("two");
        sessions.launch("one");
        assert_eq!(sessions.running.len(), 2);
        sessions.close("two");
        assert_eq!(sessions.active.as_deref(), Some("one"));
        sessions.close("one");
        assert!(sessions.active.is_none());
        assert!(sessions.running.is_empty());
    }

    #[test]
    fn validates_fixture_and_rejects_duplicates() {
        let fixture = include_str!("../dev/fixtures/applications.toml");
        assert_eq!(Library::parse(fixture).unwrap().applications.len(), 4);
        assert!(Library::parse(&fixture.repeat(2)).is_err());
        assert!(Library::parse("applications = [{id='a', name='A', command=' '}]").is_err());
    }
}
