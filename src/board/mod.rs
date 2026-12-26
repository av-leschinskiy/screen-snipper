//! Collage board: images are pasted from the clipboard (Ctrl+V) and arranged with the mouse;
//! "Combine" merges them into one screenshot and opens it in the editor.
mod canvas;
mod model;
mod render;

use gtk4 as gtk;
use gtk4::prelude::*;
use gtk4::{gdk, gio, glib};
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use crate::editor::{self, EditorOptions};
use crate::help::keys;
use crate::{clipboard, files, paths, Result};
use canvas::Canvas;

const DEFAULT_WIDTH: i32 = 1400;
const DEFAULT_HEIGHT: i32 = 900;

thread_local! {
    // The open board of the process; its window handlers own the canvas
    static OPEN: RefCell<Option<(glib::WeakRef<libadwaita::ApplicationWindow>, Weak<Canvas>)>> =
        const { RefCell::new(None) };
}

/// Puts an image on the board, opening it if needed.
pub fn add_to_board(app: &libadwaita::Application, surface: cairo::ImageSurface) {
    open_board(app).add_fragment(surface);
}

/// Raises the open board or opens a new one; returns its canvas.
pub fn open_board(app: &libadwaita::Application) -> Rc<Canvas> {
    let open = OPEN.with_borrow(|o| {
        o.as_ref()
            .and_then(|(w, c)| Some((w.upgrade()?, c.upgrade()?)))
    });
    if let Some((window, canvas)) = open {
        window.present();
        return canvas;
    }
    build_window(app)
}

fn build_window(app: &libadwaita::Application) -> Rc<Canvas> {
    let window = libadwaita::ApplicationWindow::builder()
        .application(app)
        .title("Board")
        .default_width(DEFAULT_WIDTH)
        .default_height(DEFAULT_HEIGHT)
        .build();

    let toasts = libadwaita::ToastOverlay::new();
    let canvas = Canvas::new();

    // === Header buttons: bound to the actions, which switch them on and off ===
    let paste_btn = gtk::Button::builder()
        .icon_name("edit-paste-symbolic")
        .tooltip_text(format!(
            "Paste an image from the clipboard ({})",
            keys("win.paste")
        ))
        .action_name("win.paste")
        .build();
    paste_btn.update_property(&[gtk::accessible::Property::Label("Paste")]);
    let delete_btn = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text(format!(
            "Remove the selected piece ({})",
            keys("win.delete")
        ))
        .action_name("win.delete")
        .build();
    delete_btn.update_property(&[gtk::accessible::Property::Label("Remove")]);
    let combine_btn = gtk::Button::builder()
        .label("Combine")
        .tooltip_text("Merge into one screenshot and open it in the editor")
        .action_name("win.combine")
        .css_classes(["suggested-action"])
        .build();

    // === Actions: paste, remove the selected piece, combine ===
    let combine_action = gio::SimpleAction::new("combine", None);
    {
        let (app, canvas, window, toasts) = (
            app.downgrade(),
            Rc::downgrade(&canvas),
            window.downgrade(),
            toasts.downgrade(),
        );
        combine_action.connect_activate(move |_, _| {
            if let (Some(app), Some(canvas), Some(window), Some(toasts)) = (
                app.upgrade(),
                canvas.upgrade(),
                window.upgrade(),
                toasts.upgrade(),
            ) {
                combine(&app, &canvas, &window, &toasts);
            }
        });
    }
    window.add_action(&combine_action);
    let paste_action = gio::SimpleAction::new("paste", None);
    {
        let (canvas, window, toasts) = (canvas.clone(), window.downgrade(), toasts.downgrade());
        paste_action.connect_activate(move |_, _| {
            if let (Some(window), Some(toasts)) = (window.upgrade(), toasts.upgrade()) {
                paste(&canvas, &window.clipboard(), toasts);
            }
        });
    }
    window.add_action(&paste_action);
    let delete_action = gio::SimpleAction::new("delete", None);
    {
        let canvas = canvas.clone();
        delete_action.connect_activate(move |_, _| canvas.remove_selected());
    }
    window.add_action(&delete_action);
    // An empty board has nothing to combine, and without a selected piece there is
    // nothing to remove
    {
        let window = window.downgrade();
        canvas.connect_changed(move |canvas| {
            let Some(window) = window.upgrade() else {
                return;
            };
            for (name, enabled) in [
                ("combine", !canvas.is_empty()),
                ("delete", canvas.has_selection()),
            ] {
                if let Some(action) = window
                    .lookup_action(name)
                    .and_downcast::<gio::SimpleAction>()
                {
                    action.set_enabled(enabled);
                }
            }
        });
    }

    // A non-empty board asks before closing
    {
        let canvas = canvas.clone();
        window.connect_close_request(move |win| {
            if canvas.is_empty() {
                return glib::Propagation::Proceed;
            }
            let dialog = libadwaita::AlertDialog::new(
                Some("Discard Board?"),
                Some("Pasted images will be lost."),
            );
            dialog.add_responses(&[("cancel", "Cancel"), ("discard", "Discard")]);
            dialog.set_response_appearance("discard", libadwaita::ResponseAppearance::Destructive);
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");
            let win_ref = win.downgrade();
            dialog.choose(win, gio::Cancellable::NONE, move |response| {
                // `close` would ask again
                if let (Some(win), "discard") = (win_ref.upgrade(), response.as_str()) {
                    win.destroy();
                }
            });
            glib::Propagation::Stop
        });
    }

    let header = libadwaita::HeaderBar::new();
    header.pack_start(&paste_btn);
    header.pack_start(&delete_btn);
    header.pack_end(&combine_btn);
    let toolbar_view = libadwaita::ToolbarView::new();
    toolbar_view.add_top_bar(&header);
    toolbar_view.set_content(Some(&canvas.widget));
    toasts.set_child(Some(&toolbar_view));
    window.set_content(Some(&toasts));
    window.present();
    OPEN.set(Some((window.downgrade(), Rc::downgrade(&canvas))));
    canvas
}

/// Reads an image from the clipboard and puts it on the board.
fn paste(canvas: &Rc<Canvas>, clipboard: &gdk::Clipboard, toasts: libadwaita::ToastOverlay) {
    let (canvas, clipboard) = (canvas.clone(), clipboard.clone());
    glib::spawn_future_local(async move {
        match read_image(&clipboard).await {
            Ok(surface) => canvas.add_fragment(surface),
            Err(e) => toasts.add_toast(libadwaita::Toast::new(&format!("Couldn't paste: {e}"))),
        }
    });
}

async fn read_image(clipboard: &gdk::Clipboard) -> Result<cairo::ImageSurface> {
    match clipboard.read_texture_future().await {
        Ok(Some(texture)) => clipboard::texture_to_surface(&texture),
        Err(e)
            if !e.matches(gio::IOErrorEnum::NotFound)
                && !e.matches(gio::IOErrorEnum::NotSupported) =>
        {
            Err(e.into())
        }
        // GDK answers with these errors when nothing or no image was copied
        _ => Err("no image in the clipboard".into()),
    }
}

/// Renders the collage into a new screenshot file.
fn save_collage(canvas: &Canvas) -> Result<PathBuf> {
    let surface = canvas.render()?;
    let path = paths::new_screenshot_path()?;
    files::save_png(&surface, &path)?;
    Ok(path)
}

/// "Combine": new screenshot → editor (with auto-copy) → the board closes.
fn combine(
    app: &libadwaita::Application,
    canvas: &Canvas,
    window: &libadwaita::ApplicationWindow,
    toasts: &libadwaita::ToastOverlay,
) {
    match save_collage(canvas) {
        Ok(path) => {
            if let Err(e) = editor::open_editor(app, path, EditorOptions::captured_image()) {
                toasts.add_toast(libadwaita::Toast::new(&e.to_string()));
                return;
            }
            // The pieces are in the new screenshot: nothing to ask about
            window.destroy();
        }
        Err(e) => toasts.add_toast(libadwaita::Toast::new(&format!(
            "Couldn't save the collage: {e}"
        ))),
    }
}
