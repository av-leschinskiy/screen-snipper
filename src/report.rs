//! Failures of work that belongs to no window: a capture, the guide, the settings.
use gtk4::prelude::*;
use gtk4::{self as gtk, gio};
use libadwaita::prelude::AdwApplicationWindowExt;

/// Shows the failure in the window the user is in, or else as a system notification:
/// the application starts from a keyboard shortcut, where nobody sees stderr.
pub fn report(what: &str, error: &dyn std::fmt::Display) {
    eprintln!("{what}: {error}");
    let Some(app) = gio::Application::default() else {
        return;
    };
    // The content of both the editor and the board window is a toast overlay
    let toasts = app
        .downcast_ref::<gtk::Application>()
        .and_then(|app| app.active_window())
        .filter(|window| window.is_active())
        .and_downcast::<libadwaita::ApplicationWindow>()
        .and_then(|window| window.content())
        .and_downcast::<libadwaita::ToastOverlay>();
    match toasts {
        Some(toasts) => toasts.add_toast(libadwaita::Toast::new(&format!("{what}: {error}"))),
        None => {
            let notification = gio::Notification::new(what);
            notification.set_body(Some(&error.to_string()));
            app.send_notification(None, &notification);
        }
    }
}
