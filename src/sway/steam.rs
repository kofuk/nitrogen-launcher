use super::{Application, Sessions, application};
use crate::library::Quirk;
use std::{process::Command, sync::mpsc, thread};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Desktop,
    Automatic,
}

impl Mode {
    fn url(self) -> &'static str {
        match self {
            Self::Desktop => "steam://forceinputappid/413080",
            Self::Automatic => "steam://forceinputappid/0",
        }
    }
}

// Steam Input is client-wide, even when several library entries use Steam.
#[derive(Default)]
pub(super) struct SteamInput {
    requested: Option<Mode>,
    tx: Option<mpsc::Sender<Option<Mode>>>,
}

impl SteamInput {
    pub(super) fn sync(&mut self, focused: &str, apps: &[Application], sessions: &Sessions) {
        let mut workspaces = sessions
            .iter()
            .filter_map(|(id, session)| {
                (application(apps, id).is_some_and(|app| app.quirks.contains(&Quirk::Steam))
                    && !session.windows.is_empty())
                .then_some(session.workspace.as_str())
            })
            .peekable();
        let next = if workspaces.peek().is_none() {
            // Cancel queued commands. Invoking Steam now could start a new client.
            None
        } else if workspaces.any(|name| name == focused) {
            Some(Mode::Automatic)
        } else {
            Some(Mode::Desktop)
        };
        if self.requested != next {
            self.requested = next;
            let _ = self.tx.get_or_insert_with(start_worker).send(next);
        }
    }
}

// Serialize URL requests without blocking the Sway or Slint event loops.
fn start_worker() -> mpsc::Sender<Option<Mode>> {
    let (tx, rx) = mpsc::channel::<Option<Mode>>();
    thread::spawn(move || {
        let mut needs_reset = false;
        while let Ok(mut pending) = rx.recv() {
            for newer in rx.try_iter() {
                pending = newer;
            }
            let Some(mode) = pending else { continue };
            if mode == Mode::Automatic && !needs_reset {
                continue;
            }
            match Command::new("steam").arg(mode.url()).status() {
                Ok(status) if status.success() => needs_reset = mode == Mode::Desktop,
                Ok(status) => eprintln!("Steam Input request {mode:?} failed: {status}"),
                Err(error) => eprintln!("Cannot send Steam Input request {mode:?}: {error}"),
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{library::Library, sway::Session};

    #[test]
    fn only_marked_sessions_with_windows_follow_focus() {
        let config = r#"
            [[applications]]
            id = "steam"
            name = "Unmarked"
            command = "steam"
            [[applications]]
            id = "client"
            name = "Marked"
            command = "steam"
            quirks = ["steam"]
        "#;
        let apps = Library::parse(config).unwrap().applications;
        assert!(
            Library::parse(&config.replace("quirks = [\"steam\"]", "quirks = [\"unknown\"]"))
                .is_err()
        );
        let (tx, rx) = mpsc::channel();
        let mut input = SteamInput {
            requested: None,
            tx: Some(tx),
        };
        let mut sessions = Sessions::new();
        let session = |number, windows| Session {
            workspace: format!("APP:{number}"),
            windows,
            titles: Vec::new(),
            last: 0,
            deadline: None,
            started: true,
            preexisting: Default::default(),
        };
        sessions.insert("steam".into(), session(1, vec![11]));
        sessions.insert("client".into(), session(2, vec![]));
        input.sync("HOME", &apps, &sessions);
        assert!(rx.try_recv().is_err());
        sessions.get_mut("client").unwrap().windows.push(22);
        for workspace in ["APP:1", "DEV", "HOME", "APP:2", "APP:2", "DEV", "APP:2"] {
            input.sync(workspace, &apps, &sessions);
        }
        let urls: Vec<_> = rx.try_iter().flatten().map(Mode::url).collect();
        assert_eq!(
            urls,
            [
                "steam://forceinputappid/413080",
                "steam://forceinputappid/0",
                "steam://forceinputappid/413080",
                "steam://forceinputappid/0"
            ]
        );
        sessions.remove("client");
        input.sync("HOME", &apps, &sessions);
        assert_eq!(rx.try_recv(), Ok(None));
    }
}
