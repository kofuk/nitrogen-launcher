//! Decide which session each window belongs to, without talking to Sway.
use super::{Application, Sessions, application, tree};
use std::collections::HashMap;
use swayipc::Node;

#[derive(Debug, PartialEq)]
pub(super) struct Move<'a> {
    pub window: i64,
    pub from: &'a str,
    pub to: &'a str,
}

#[derive(Default)]
pub(super) struct Routes<'a> {
    /// Windows already on their session's workspace, keyed by application ID.
    pub settled: HashMap<String, Vec<i64>>,
    /// Windows that belong to a session on another workspace.
    pub moves: Vec<Move<'a>>,
}

pub(super) fn plan<'a>(
    apps: &'a [Application],
    sessions: &'a Sessions,
    windows: &[(&'a str, &Node)],
) -> Routes<'a> {
    let mut routes = Routes::default();
    for &(source, node) in windows {
        let local = sessions
            .iter()
            .find(|(_, s)| s.workspace == source)
            .map(|(id, _)| id.as_str());
        if local.is_none() && source != "HOME" {
            continue;
        }
        let mut matches = apps.iter().filter(|app| {
            app.window_match.as_ref().is_some_and(|rule| {
                rule.matches(
                    node.app_id.as_deref(),
                    tree::class(node),
                    node.name.as_deref(),
                )
            })
        });
        let explicit = matches.next();
        // Leave a window alone when several rules claim it.
        if matches.next().is_some() {
            continue;
        }
        // A late window opens on whichever workspace is in front. Claim it from HOME only
        // when a single session is waiting, because nothing else identifies its owner.
        let waiting = || {
            let mut waiting = sessions.iter().filter(|(_, s)| s.windows.is_empty());
            let (id, _) = waiting.next()?;
            waiting.next().is_none().then_some(id.as_str())
        };
        let Some(app) = explicit.or_else(|| application(apps, local.or_else(waiting)?)) else {
            continue;
        };
        let Some(session) = sessions.get(&app.id) else {
            continue;
        };
        if explicit.is_none() && app.window_match.is_some() {
            continue;
        }
        if local == Some(app.id.as_str()) {
            routes
                .settled
                .entry(app.id.clone())
                .or_default()
                .push(node.id);
        } else if !session.preexisting.contains(&node.id)
            && !sessions.values().any(|s| s.windows.contains(&node.id))
        {
            routes.moves.push(Move {
                window: node.id,
                from: source,
                to: &session.workspace,
            });
        }
    }
    routes
}

#[cfg(test)]
mod tests {
    use super::super::{
        Session,
        testing::{session, window},
    };
    use super::*;
    use crate::library::Library;
    use serde_json::json;

    fn sessions(entries: impl IntoIterator<Item = (&'static str, Session)>) -> Sessions {
        entries
            .into_iter()
            .map(|(id, session)| (id.to_owned(), session))
            .collect()
    }

    // Settled windows by application, and moves as (window, from, to).
    type Outcome = (Vec<(String, Vec<i64>)>, Vec<(i64, String, String)>);

    fn check(sessions: &Sessions, window_id: i64, workspace: &str, app_id: &str) -> Outcome {
        let apps = Library::parse(
            "applications = [
                { id = 'plain', name = 'Plain', command = 'x' },
                { id = 'game', name = 'Game', command = 'x', window_match = { app_id = '^game' } },
                { id = 'rival', name = 'Rival', command = 'x', window_match = { app_id = 'both$' } },
            ]",
        )
        .unwrap()
        .applications;
        let node = serde_json::from_value(window(window_id, json!({ "app_id": app_id }))).unwrap();
        let windows = [(workspace, &node)];
        let routes = plan(&apps, sessions, &windows);
        let settled = routes.settled.into_iter();
        let moves = routes.moves.into_iter();
        (
            settled.collect(),
            moves
                .map(|m| (m.window, m.from.to_owned(), m.to.to_owned()))
                .collect(),
        )
    }

    #[test]
    fn windows_settle_on_their_own_workspace() {
        let sessions = sessions([("plain", session(1, vec![])), ("game", session(2, vec![]))]);
        let settled = |id: &str| (vec![(id.to_owned(), vec![9])], vec![]);
        assert_eq!(check(&sessions, 9, "APP:1", "anything"), settled("plain"));
        assert_eq!(check(&sessions, 9, "APP:2", "game"), settled("game"));
        // An explicit rule excludes everything it does not match.
        assert_eq!(check(&sessions, 9, "APP:2", "splash"), (vec![], vec![]));
    }

    #[test]
    fn matching_windows_move_from_home_or_another_session() {
        let sessions = sessions([("plain", session(1, vec![])), ("game", session(2, vec![]))]);
        for source in ["HOME", "APP:1"] {
            assert_eq!(
                check(&sessions, 9, source, "game"),
                (vec![], vec![(9, source.into(), "APP:2".into())])
            );
        }
    }

    #[test]
    fn late_windows_on_home_join_the_only_waiting_session() {
        let waiting = |number| Session {
            started: false,
            ..session(number, vec![])
        };
        let mut sessions = sessions([("plain", waiting(1)), ("game", session(2, vec![7]))]);
        let moved = |source: &str| (vec![], vec![(9, source.to_owned(), "APP:1".to_owned())]);
        assert_eq!(check(&sessions, 9, "HOME", "anything"), moved("HOME"));
        assert_eq!(check(&sessions, 9, "DEV", "anything"), (vec![], vec![]));
        sessions.get_mut("plain").unwrap().preexisting.insert(5);
        assert_eq!(check(&sessions, 5, "HOME", "anything"), (vec![], vec![]));
        // Another waiting launch makes the owner ambiguous.
        sessions.insert("rival".into(), waiting(3));
        assert_eq!(check(&sessions, 9, "HOME", "anything"), (vec![], vec![]));
    }

    #[test]
    fn unrelated_ambiguous_and_owned_windows_stay_put() {
        let mut old = session(2, vec![]);
        old.preexisting.insert(5);
        let sessions = sessions([("plain", session(1, vec![6])), ("game", old)]);
        for (id, workspace, app_id) in [
            (9, "HOME", "anything"),
            (9, "DEV", "game"),
            (9, "HOME", "game-both"),
            (9, "HOME", "both"),
            (5, "HOME", "game"),
            (6, "HOME", "game"),
        ] {
            assert_eq!(
                check(&sessions, id, workspace, app_id),
                (vec![], vec![]),
                "{id} {workspace} {app_id}"
            );
        }
    }
}
