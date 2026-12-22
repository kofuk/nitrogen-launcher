use crate::{Launcher, Toast};
use slint::{Model, ModelRc, VecModel};
use std::rc::Rc;

const LIMIT: usize = 5;

/// Notifications, newest first.
#[derive(Clone, Default)]
struct Toasts(Rc<VecModel<Toast>>);

impl Toasts {
    fn position(&self, matches: impl Fn(&Toast) -> bool) -> Option<usize> {
        self.0.iter().position(|toast| matches(&toast))
    }

    fn show(&self, message: slint::SharedString, notice: bool) {
        // Repeated errors, such as failed reconnections, extend the existing toast.
        if let Some(index) = self.position(|toast| toast.message == message) {
            let mut toast = self.0.row_data(index).unwrap();
            toast.revision += 1;
            self.0.set_row_data(index, toast);
            return;
        }
        let id = self.0.iter().map(|toast| toast.id).max().unwrap_or(0) + 1;
        self.0.insert(
            0,
            Toast {
                id,
                message,
                notice,
                revision: 0,
            },
        );
        if self.0.row_count() > LIMIT {
            self.0.remove(LIMIT);
        }
    }

    fn remove(&self, id: i32) {
        if let Some(index) = self.position(|toast| toast.id == id) {
            self.0.remove(index);
        }
    }
}

pub fn attach(launcher: &Launcher) {
    let toasts = Toasts::default();
    let removed = toasts.clone();
    launcher.on_toast_closed(move |id| removed.remove(id));
    launcher.set_toasts(ModelRc::from(toasts.0.clone()));
    let notices = toasts.clone();
    launcher.on_show_notice(move |message| notices.show(message, true));
    launcher.on_show_error(move |message| toasts.show(message, false));
}

#[test]
fn toasts_stack_without_duplicates_up_to_a_limit() {
    let toasts = Toasts::default();
    let messages = || -> Vec<_> { toasts.0.iter().map(|t| t.message.to_string()).collect() };
    toasts.show("a".into(), false);
    toasts.show("b".into(), false);
    toasts.show("a".into(), false);
    assert_eq!(messages(), ["b", "a"]);
    assert_eq!(toasts.0.row_data(1).unwrap().revision, 1);
    toasts.remove(toasts.0.row_data(1).unwrap().id);
    assert_eq!(messages(), ["b"]);
    for message in ["c", "d", "e", "f", "g"] {
        toasts.show(message.into(), false);
    }
    assert_eq!(messages(), ["g", "f", "e", "d", "c"]);
}
