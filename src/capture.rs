//! Capture: a screenshot taken via the XDG Desktop Portal is copied to the screenshots folder and opened in the editor.
use gtk4::glib;
use std::path::PathBuf;

use crate::{files, paths};

/// Runs the capture flow: GNOME screenshot dialog → copy into our folder → on_done(path).
pub fn start_capture(app: &libadwaita::Application, on_done: impl Fn(PathBuf) + 'static) {
    let app = app.clone();
    let hold_guard = gio::prelude::ApplicationExtManual::hold(&app);
    glib::spawn_future_local(async move {
        match take_portal_screenshot().await {
            Ok(uri) => {
                let source_path = uri_to_path(&uri);

                // Copy into our folder with our name format. The portal file stays as the
                // untouched original: the editor saves the drawing and crop into our copy,
                // and a botched edit can start over from the original
                match paths::new_screenshot_path() {
                    Ok(dest_path) => {
                        if let Err(e) = files::copy_file(&source_path, &dest_path) {
                            eprintln!("Failed to copy screenshot: {e}");
                            return;
                        }
                        on_done(dest_path);
                    }
                    Err(e) => eprintln!("Failed to create screenshot path: {e}"),
                }
                // Drop the hold AFTER on_done — the editor window already exists and holds the app
                drop(hold_guard);
            }
            Err(e) => {
                // With no windows the app exits by itself; quit() would also close other windows (the board)
                eprintln!("Portal screenshot cancelled or failed: {e}");
                drop(hold_guard);
            }
        }
    });
}

async fn take_portal_screenshot() -> Result<String, Box<dyn std::error::Error>> {
    use ashpd::desktop::screenshot::Screenshot;

    let response = Screenshot::request()
        .interactive(true)
        .send()
        .await?
        .response()?;
    Ok(response.uri().to_string())
}

fn uri_to_path(uri: &str) -> PathBuf {
    if let Ok(url) = url::Url::parse(uri) {
        if let Ok(path) = url.to_file_path() {
            return path;
        }
    }
    PathBuf::from(uri)
}
