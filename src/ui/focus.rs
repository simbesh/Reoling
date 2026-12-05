//! Focus shared with network readers, including focus in transient dialogs.
use gtk4::prelude::*;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, OnceLock};

pub(super) fn state() -> Arc<AtomicBool> {
    static FOCUSED: OnceLock<Arc<AtomicBool>> = OnceLock::new();
    Arc::clone(FOCUSED.get_or_init(|| Arc::new(AtomicBool::new(false))))
}

fn refresh() {
    let windows = gtk4::Window::toplevels();
    let focused = (0..windows.n_items()).any(|i| {
        windows.item(i).and_downcast::<gtk4::Window>().is_some_and(|w| w.is_active())
    });
    state().store(focused, Ordering::Relaxed);
}

pub(super) fn install() {
    let windows = gtk4::Window::toplevels();
    for i in 0..windows.n_items() {
        if let Some(window) = windows.item(i).and_downcast::<gtk4::Window>() {
            window.connect_is_active_notify(|_| refresh());
        }
    }
    windows.connect_items_changed(|windows, position, _, added| {
        for i in position..position + added {
            if let Some(window) = windows.item(i).and_downcast::<gtk4::Window>() {
                window.connect_is_active_notify(|_| refresh());
            }
        }
        refresh();
    });
    refresh();
}
