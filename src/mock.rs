use std::collections::HashSet;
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
    use crate::library::Library;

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
        let fixture = include_str!("../assets/defaults/applications.toml");
        assert_eq!(Library::parse(fixture).unwrap().applications.len(), 4);
        assert!(Library::parse(&fixture.repeat(2)).is_err());
        assert!(Library::parse("applications = [{id='a', name='A', command=' '}]").is_err());
    }
}
