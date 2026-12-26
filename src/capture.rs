//! Capture: a screenshot taken via the XDG Desktop Portal is copied to the screenshots folder and opened in the editor.
use futures_channel::oneshot;
use gtk4::prelude::*;
use gtk4::{gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::editor::{self, EditorOptions};
use crate::report::report;
use crate::{files, paths, Result};

/// Runs the capture flow: GNOME screenshot dialog → copy into our folder → editor.
pub fn start_capture(app: &libadwaita::Application) {
    // Held until the editor window is open, which then holds the app itself.
    // After a failure the app has no windows and exits by itself; quit() would also
    // close other windows (the board)
    let hold_guard = gio::prelude::ApplicationExtManual::hold(app);
    let app = app.clone();
    glib::spawn_future_local(async move {
        if let Err(e) = capture_and_edit(&app).await {
            report("Couldn't take a screenshot", &e);
        }
        drop(hold_guard);
    });
}

async fn capture_and_edit(app: &libadwaita::Application) -> Result<()> {
    thread_local!(static LAST_PICTURE: RefCell<PathBuf> = RefCell::default());

    let Some(original) = take_portal_screenshot().await? else {
        return Ok(());
    };
    // GNOME answers every waiting request with the same picture: after a double press of
    // the shortcut one of them opens it
    if LAST_PICTURE.replace(original.clone()) == original {
        return Ok(());
    }
    // The portal file stays as the untouched original: the editor saves the drawing and
    // crop into our copy, and a botched edit can start over from the original
    let path = copy_to_our_folder(&original).map_err(|e| format!("couldn't save it: {e}"))?;
    editor::open_editor(app, path, EditorOptions::captured_image())
}

fn copy_to_our_folder(original: &Path) -> std::io::Result<PathBuf> {
    let path = paths::new_screenshot_path()?;
    files::copy_file(original, &path)?;
    Ok(path)
}

/// The file the portal saved the screenshot to; None if the user closed the overlay.
async fn take_portal_screenshot() -> Result<Option<PathBuf>> {
    const PORTAL: &str = "org.freedesktop.portal.Desktop";

    let bus = gio::bus_get_future(gio::BusType::Session).await?;
    let sender = bus.unique_name().ok_or("no name on the session bus")?;
    let token = format!("snipper{}", glib::random_int());
    let options = HashMap::from([
        ("handle_token", token.to_variant()),
        ("interactive", true.to_variant()),
    ]);

    // The call returns at once, and the answer comes later as a signal. Subscribed before
    // the call, we cannot miss it
    let (send, answer) = oneshot::channel();
    let send = Cell::new(Some(send));
    let subscription = bus.signal_subscribe(
        Some(PORTAL),
        Some("org.freedesktop.portal.Request"),
        Some("Response"),
        Some(&request_path(&sender, &token)),
        None,
        gio::DBusSignalFlags::NONE,
        move |_, _, _, _, _, parameters| {
            if let Some(send) = send.take() {
                let _ = send.send(parameters.clone());
            }
        },
    );
    let answer: Result<glib::Variant> = async {
        let no_parent_window = "";
        bus.call_future(
            Some(PORTAL),
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Screenshot",
            "Screenshot",
            Some(&(no_parent_window, options).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            -1,
        )
        .await
        .map_err(|mut e| {
            // The D-Bus name of the error would fill the visible line of a notification
            gio::DBusError::strip_remote_error(&mut e);
            e
        })?;
        Ok(answer.await?)
    }
    .await;
    bus.signal_unsubscribe(subscription);
    screenshot_file(&answer?)
}

/// The object the portal creates for a request: its path follows from the caller's
/// name on the bus and the token the caller chose.
fn request_path(sender: &str, token: &str) -> String {
    let sender = sender.trim_start_matches(':').replace('.', "_");
    format!("/org/freedesktop/portal/desktop/request/{sender}/{token}")
}

/// Reads the portal's answer: a response code and the results.
fn screenshot_file(answer: &glib::Variant) -> Result<Option<PathBuf>> {
    let (code, results) = answer
        .get::<(u32, glib::VariantDict)>()
        .ok_or("the portal gave an unknown answer")?;
    // 1 is cancelled, 2 is other. GNOME answers 2 when the overlay is closed, and also
    // when it could not save the file; only its own journal tells the two apart
    if code != 0 {
        return Ok(None);
    }
    let uri = results
        .lookup::<String>("uri")?
        .ok_or("the portal returned no file")?;
    let (path, _host) = glib::filename_from_uri(&uri)?;
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(code: u32, uri: &str) -> glib::Variant {
        (code, HashMap::from([("uri", uri.to_variant())])).to_variant()
    }

    #[test]
    fn test_request_path_follows_the_name_on_the_bus() {
        assert_eq!(
            request_path(":1.42", "snipper7"),
            "/org/freedesktop/portal/desktop/request/1_42/snipper7"
        );
    }

    #[test]
    fn test_answer_names_the_file() {
        let answer = answer(0, "file:///home/me/Pictures/Screenshot%20from%202026.png");
        assert_eq!(
            screenshot_file(&answer).unwrap(),
            Some(PathBuf::from("/home/me/Pictures/Screenshot from 2026.png"))
        );
    }

    #[test]
    fn test_closed_overlay_is_not_a_failure() {
        for code in [1u32, 2] {
            let answer = (code, HashMap::<String, glib::Variant>::new()).to_variant();
            assert_eq!(screenshot_file(&answer).unwrap(), None);
        }
    }

    #[test]
    fn test_answer_without_a_local_file_is_a_failure() {
        let nothing = (0u32, HashMap::<String, glib::Variant>::new()).to_variant();
        assert!(screenshot_file(&nothing).is_err());
        assert!(screenshot_file(&answer(0, "https://example.org/a.png")).is_err());
        assert!(screenshot_file(&"done".to_variant()).is_err());
    }
}
