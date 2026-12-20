//! Editor window: canvas, drawing gestures, `win.*` actions (tool, undo/redo/copy/save,
//! send to Telegram), autosave on close. The drawing lives in `document`, the tools and the
//! gesture in progress in `state`.
mod document;
mod panels;
mod state;
mod style;

use gtk4 as gtk;
use gtk4::gdk;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use crate::clipboard;
use crate::config::Config;
use crate::error::{Context, Error, Result};
use crate::geometry::{Point, Rect};
use crate::tools::brush::BrushTool;
use crate::tools::{Annotation, AnnotationItem};
use crate::{files, paths, view};
use document::Document;
use panels::{build_bottom_bar, build_header_menu};
use state::{ActiveTool, EditorState, Effect, Gesture, SELECTION_PAD_PX};
use style::{shared_css, WINDOW_BORDER_WIDTH};

// Opacity of the outline that separates the image from the canvas
const IMAGE_OUTLINE_ALPHA: f64 = 0.25;
// The Copy button, and the check mark it shows for a moment after copying
const COPY_ICON: &str = "edit-copy-symbolic";
const COPIED_ICON: &str = "object-select-symbolic";
// How long the Copy button shows the check mark
const COPIED_FEEDBACK: std::time::Duration = std::time::Duration::from_millis(1500);
// Shade over the part of the image a crop will cut off
const CROP_SHADE_ALPHA: f64 = 0.55;
// Extra mouse buttons that browsers use for Back and Forward
const MOUSE_BACK: u32 = 8;
const MOUSE_FORWARD: u32 = 9;
// Telegram Desktop's desktop file, the same for distro packages and Flatpak
const TELEGRAM_DESKTOP_ID: &str = "org.telegram.desktop.desktop";
// Its icon is a full-color app icon: at the usual 16 px it is hard to make out
const TELEGRAM_ICON_SIZE: i32 = 22;
// An action that outlived its window has nowhere to work
const WINDOW_CLOSED: Error = Error::Message("window closed");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditorOptions {
    copy_on_open: bool,
}

impl EditorOptions {
    pub const fn captured_image() -> Self {
        Self { copy_on_open: true }
    }

    pub const fn existing_image() -> Self {
        Self {
            copy_on_open: false,
        }
    }
}

/// Opens the editor; the error goes to whoever launched it (terminal or toast).
pub fn open_editor(
    app: &libadwaita::Application,
    path: PathBuf,
    options: EditorOptions,
) -> Result<()> {
    let mut file =
        std::fs::File::open(&path).context(format_args!("Couldn't open {}", path.display()))?;
    let surface = cairo::ImageSurface::create_from_png(&mut file)
        .context(format_args!("Couldn't read PNG {}", path.display()))?;
    let (img_w, img_h) = (surface.width(), surface.height());

    let cfg = Config::load();
    let state = Rc::new(RefCell::new(EditorState::new(
        Document::new(surface),
        path.clone(),
        BrushTool::new(cfg.color, cfg.width),
    )));

    let filename = paths::display_title(&path);
    let window = build_window(app, &filename);
    // The border color is a shared setting, so one provider serves every window of the process
    let border_css = shared_css(cfg.border_color);

    // === Header ===
    let window_title = libadwaita::WindowTitle::new(&filename, &format!("{img_w} × {img_h}"));
    window
        .bind_property("title", &window_title, "title")
        .sync_create()
        .build();
    // The label shows the current scale: it explains why small text looks blurry
    // and that a click switches to actual size
    let zoom_label = gtk::Label::builder().width_chars(4).build();
    // Without Telegram Desktop installed there is no button and no action
    let telegram = gio::DesktopAppInfo::new(TELEGRAM_DESKTOP_ID);
    let header = build_header(
        &window_title,
        &zoom_label,
        &build_header_menu(&border_css, &window),
    );

    // === Bottom bar ===
    // The destination buttons are created here and laid out in the bottom bar
    // Only the main action is spelled out. The rest are icons, which keeps the bar
    // short: it sets the narrowest window, and a small screenshot should not open
    // in a much wider one
    let copy_btn = gtk::Button::builder()
        .icon_name(COPY_ICON)
        .tooltip_text("Copy the screenshot with the drawing (Ctrl+C)")
        .action_name("win.copy")
        .build();
    copy_btn.update_property(&[gtk::accessible::Property::Label("Copy")]);
    let copy_close_btn = gtk::Button::builder()
        .label("Copy and Close")
        .tooltip_text("Copy the screenshot with the drawing and close the window (Ctrl+Shift+C)")
        .action_name("win.copy-and-close")
        .css_classes(["suggested-action"])
        .build();
    let board_btn = gtk::Button::builder()
        .icon_name("screen-snipper-board-symbolic")
        .tooltip_text("Add to Board: put the screenshot on the collage board and close this window")
        .build();
    board_btn.update_property(&[gtk::accessible::Property::Label("Add to Board")]);
    let telegram_btn = telegram.as_ref().map(telegram_button);
    let (bottom_bar, mark_options) = build_bottom_bar(
        state.clone(),
        &board_btn,
        telegram_btn.as_ref(),
        &copy_btn,
        &copy_close_btn,
    );

    // === Canvas ===
    let drawing_area = gtk::DrawingArea::new();
    drawing_area.set_vexpand(true);
    drawing_area.set_hexpand(true);
    let (text_entry, text_popover) = build_text_entry(&drawing_area);
    // At a zoom the canvas asks for the zoomed image size and scrolls; when fitting
    // it asks for nothing and fit_transform shrinks the image into the window
    let scroller = gtk::ScrolledWindow::builder().child(&drawing_area).build();
    let toasts = libadwaita::ToastOverlay::new();

    // Weak references: a handler holding its own window or widget forms a cycle
    // that GTK4 does not break on close — in a shared process that leaks the editor
    let editor = Editor {
        state: state.clone(),
        window: window.downgrade(),
        filename: filename.clone(),
        da: drawing_area.downgrade(),
        window_title: window_title.downgrade(),
        zoom_label: zoom_label.downgrade(),
        toasts: toasts.downgrade(),
        copy_btn: copy_btn.downgrade(),
        mark_options: mark_options.downgrade(),
        text_entry: text_entry.downgrade(),
        text_popover: text_popover.downgrade(),
        scroller: scroller.downgrade(),
        copies: Rc::new(std::cell::Cell::new(0)),
        saving: Rc::default(),
        closing: Rc::default(),
    };

    // === Handlers ===
    connect_canvas(&editor, &drawing_area);
    connect_pointer(&editor, &drawing_area);
    connect_text_entry(&editor, &text_entry, &text_popover);
    connect_history_buttons(&window);
    install_actions(&editor, &window, telegram);
    connect_add_to_board(&editor, &board_btn, app);
    connect_autosave(&editor, &window);

    // === Assemble window ===
    let toolbar_view = libadwaita::ToolbarView::builder()
        .bottom_bar_style(libadwaita::ToolbarStyle::Raised)
        .build();
    toolbar_view.add_top_bar(&header);
    toolbar_view.add_bottom_bar(&bottom_bar);
    toolbar_view.set_content(Some(&scroller));
    toasts.set_child(Some(&toolbar_view));

    window.set_content(Some(&toasts));
    // Sized once the bars are in the window, where they can be measured
    let (width, height) = view::initial_window_size(
        (img_w, img_h),
        window_chrome(&header, &bottom_bar),
        smallest_monitor(),
    );
    window.set_default_size(width, height);
    editor.sync();
    window.present();

    if options.copy_on_open {
        let st = state.borrow();
        if let Err(e) = clipboard::copy_surface(st.doc.image(), &window.clipboard()) {
            eprintln!("Failed to copy image on open: {e}");
        }
    }
    Ok(())
}

/// The editor window with the accent border.
fn build_window(app: &libadwaita::Application, title: &str) -> libadwaita::ApplicationWindow {
    let window = libadwaita::ApplicationWindow::builder()
        .application(app)
        .title(title)
        .icon_name(crate::APP_ID)
        .build();
    window.add_css_class("screen-snipper-bordered");
    window
}

/// Width and height the window adds around the canvas: the accent border and the
/// two bars. The bars are measured, not guessed: in a window even a few pixels
/// short the screenshot is shrunk to fit, and a shrunk screenshot is blurry.
fn window_chrome(header: &libadwaita::HeaderBar, bottom_bar: &gtk::Box) -> (i32, i32) {
    let border = 2 * WINDOW_BORDER_WIDTH;
    let (_, header_h, _, _) = header.measure(gtk::Orientation::Vertical, -1);
    let (_, bar_h, _, _) = bottom_bar.measure(gtk::Orientation::Vertical, -1);
    (border, header_h + bar_h + border)
}

/// Header bar: undo/redo on the left, the title in the middle, the zoom toggle
/// and the menu on the right. Buttons are bound to window actions:
/// sensitivity and shortcuts (`register_accels`) belong to the action.
fn build_header(
    window_title: &libadwaita::WindowTitle,
    zoom_label: &gtk::Label,
    menu: &gtk::MenuButton,
) -> libadwaita::HeaderBar {
    let header = libadwaita::HeaderBar::new();
    header.set_title_widget(Some(window_title));
    header.pack_end(menu);

    let undo_btn = gtk::Button::builder()
        .icon_name("edit-undo-symbolic")
        .tooltip_text("Undo (Ctrl+Z)")
        .action_name("win.undo")
        .build();
    let redo_btn = gtk::Button::builder()
        .icon_name("edit-redo-symbolic")
        .tooltip_text("Redo (Ctrl+Y / Ctrl+Shift+Z)")
        .action_name("win.redo")
        .build();
    header.pack_start(&undo_btn);
    header.pack_start(&redo_btn);
    header.pack_end(
        &gtk::ToggleButton::builder()
            .child(zoom_label)
            .tooltip_text(
                "Fit / Actual Size (Ctrl+0). Ctrl+drag over the screenshot zooms into an area",
            )
            .action_name("win.actual-size")
            .build(),
    );
    header
}

/// The Telegram button of the bottom bar, with Telegram Desktop's own icon.
fn telegram_button(app: &gio::DesktopAppInfo) -> gtk::Button {
    let image = match app.icon() {
        Some(icon) => gtk::Image::from_gicon(&icon),
        None => gtk::Image::from_icon_name("document-send-symbolic"),
    };
    image.set_pixel_size(TELEGRAM_ICON_SIZE);
    let button = gtk::Button::builder()
        .child(&image)
        .tooltip_text("Send to Telegram")
        .action_name("win.send-to-telegram")
        .build();
    button.update_property(&[gtk::accessible::Property::Label("Send to Telegram")]);
    button
}

/// Text is typed in a popover at the click: the entry handles input methods
/// and layouts, the canvas shows the text as it will be drawn.
fn build_text_entry(drawing_area: &gtk::DrawingArea) -> (gtk::Entry, gtk::Popover) {
    let text_entry = gtk::Entry::builder()
        .placeholder_text("Text")
        .width_chars(24)
        .build();
    let text_popover = gtk::Popover::builder()
        .child(&text_entry)
        .position(gtk::PositionType::Bottom)
        .build();
    text_popover.set_parent(drawing_area);
    // A popover is not a child the canvas releases by itself
    {
        let text_popover = text_popover.clone();
        drawing_area.connect_destroy(move |_| text_popover.unparent());
    }
    (text_entry, text_popover)
}

/// The canvas draws the state and ends typing when its size changes.
fn connect_canvas(editor: &Editor, drawing_area: &gtk::DrawingArea) {
    {
        let editor = editor.clone();
        // The image moves with a new size, the popover would stay behind: typing ends.
        // "resize" comes on every allocation, opening the popover included, so only
        // a real change of size counts
        let last_size = std::cell::Cell::new((0, 0));
        drawing_area.connect_resize(move |_, width, height| {
            if last_size.replace((width, height)) != (width, height) {
                editor.finish_text();
            }
            editor.update_zoom_label();
        });
    }

    let state = editor.state.clone();
    drawing_area.set_draw_func(move |da, cr, _width, _height| {
        draw_canvas(cr, &state.borrow(), da);
    });
}

/// The canvas: background, the screenshot with its marks, the gesture in progress,
/// the frame of the live mark.
fn draw_canvas(cr: &cairo::Context, state: &EditorState, da: &gtk::DrawingArea) {
    let (r, g, b) = view::CANVAS_BG;
    cr.set_source_rgb(r, g, b);
    let _ = cr.paint();

    let crop = state.doc.crop();
    let (img_w, img_h) = (crop.width as f64, crop.height as f64);
    // The same transform as the input uses: the zoom or fitting the window
    let view::View { scale, offset, .. } = view_transform(state, da);
    // The monitor scale applies after drawing: on a 2x screen 100% is
    // already an enlargement
    let device_scale = da
        .native()
        .and_then(|native| native.surface())
        .map_or(1.0, |surface| surface.scale());

    cr.save().ok();
    cr.translate(offset.0, offset.1);
    cr.scale(scale, scale);
    // Drawing past the image edge won't reach the file — don't show it on screen either
    cr.rectangle(0.0, 0.0, img_w, img_h);
    cr.clip();

    // A mark being moved or retyped is drawn below in its new form
    let skip = state.hidden_mark();
    if let Err(e) = state.doc.paint_except(cr, skip, scale * device_scale > 1.0) {
        eprintln!("Failed to draw: {e}");
    }
    draw_gesture(cr, state, scale);

    // A thin light outline along the image edge, on top: a dark screenshot
    // would otherwise merge with the dark canvas. Inside the image, so it
    // stays visible when the image fills the canvas
    let px = 1.0 / scale;
    cr.set_source_rgba(1.0, 1.0, 1.0, IMAGE_OUTLINE_ALPHA);
    cr.set_line_width(px);
    cr.rectangle(px / 2.0, px / 2.0, img_w - px, img_h - px);
    let _ = cr.stroke();

    // The frame is not clipped to the image: a mark dragged off it stays
    // visible, so it can be dragged back or deleted. While retyping, the
    // popover marks the text
    let retyping = matches!(
        state.gesture,
        Gesture::Typing {
            target: Some(_),
            ..
        }
    );
    if let Some((_, item)) = state.live_mark().filter(|_| !retyping) {
        cr.translate(-crop.x as f64, -crop.y as f64);
        cr.reset_clip();
        draw_selection_frame(cr, &item, scale);
    }

    cr.restore().ok();
}

/// Preview of the gesture in progress: the unfinished stroke, the typed text, the
/// mark being moved, the rectangle, crop or zoom area. `cr` is at the crop corner;
/// the marks are in the coordinates of the original image.
fn draw_gesture(cr: &cairo::Context, state: &EditorState, scale: f64) {
    let crop = state.doc.crop();
    cr.save().ok();
    cr.translate(-crop.x as f64, -crop.y as f64);
    if let Some(stroke) = state.brush.current_stroke() {
        stroke.draw(cr);
    }
    if let Gesture::Typing { draft, .. } = &state.gesture {
        draft.draw(cr);
    }
    if let (Gesture::Moving { .. }, Some((_, item))) = (&state.gesture, state.live_mark()) {
        item.draw(cr);
    }
    if let Some(rect) = state
        .rect
        .current_rect(state.brush.color(), state.brush.width())
    {
        if matches!(state.gesture, Gesture::ZoomArea) {
            // The area may reach over the background around the image
            cr.reset_clip();
            draw_dashed_frame(cr, rect.outline(), scale);
        } else if state.active_tool == ActiveTool::Crop {
            // Shade what will be cut off, outline what stays
            cr.set_fill_rule(cairo::FillRule::EvenOdd);
            cr.rectangle(
                crop.x as f64,
                crop.y as f64,
                crop.width as f64,
                crop.height as f64,
            );
            cr.rectangle(rect.x, rect.y, rect.width, rect.height);
            cr.set_source_rgba(0.0, 0.0, 0.0, CROP_SHADE_ALPHA);
            let _ = cr.fill();
            cr.set_source_rgb(1.0, 1.0, 1.0);
            cr.set_line_width(1.0 / scale);
            cr.rectangle(rect.x, rect.y, rect.width, rect.height);
            let _ = cr.stroke();
        } else {
            rect.draw(cr);
        }
    }
    cr.restore().ok();
}

/// Pointer on the canvas: the left button draws, moves the live mark or outlines an
/// area to zoom into (`EditorState::press`), Ctrl+wheel zooms.
fn connect_pointer(editor: &Editor, drawing_area: &gtk::DrawingArea) {
    let press_gesture = gtk::GestureClick::new();
    press_gesture.set_button(1);

    {
        let editor = editor.clone();
        press_gesture.connect_pressed(move |g, n, x, y| {
            let Some(da) = editor.da.upgrade() else {
                return;
            };
            // Ctrl+drag outlines an area to zoom into
            let zoom_area = g
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK);
            let effect = {
                let mut st = editor.state.borrow_mut();
                let at = screen_to_image(&st, &da, x, y);
                let scale = view_transform(&st, &da).scale;
                st.press(at, scale, zoom_area, n == 2)
            };
            editor.apply(effect, (x, y));
        });
    }

    {
        let editor = editor.clone();
        press_gesture.connect_released(move |g, _n, x, y| {
            let Some(da) = editor.da.upgrade() else {
                return;
            };
            let straight = g
                .current_event_state()
                .contains(gdk::ModifierType::SHIFT_MASK);
            let effect = {
                let mut st = editor.state.borrow_mut();
                let at = screen_to_image(&st, &da, x, y);
                let scale = view_transform(&st, &da).scale;
                st.release(at, scale, straight)
            };
            editor.apply(effect, (x, y));
        });
    }

    {
        let editor = editor.clone();
        press_gesture.connect_cancel(move |_g, _seq| {
            editor.state.borrow_mut().cancel();
            if let Some(da) = editor.da.upgrade() {
                da.queue_draw();
            }
        });
    }

    let motion = gtk::EventControllerMotion::new();
    {
        let editor = editor.clone();
        motion.connect_motion(move |ctrl, x, y| {
            let Some(da) = editor.da.upgrade() else {
                return;
            };
            // Shift draws a straight line from the press point
            let straight = ctrl
                .current_event_state()
                .contains(gdk::ModifierType::SHIFT_MASK);
            let mut st = editor.state.borrow_mut();
            st.pointer = canvas_to_page(&da, x, y);
            let at = screen_to_image(&st, &da, x, y);
            let cursor = st.cursor(at, view_transform(&st, &da).scale);
            let redraw = st.drag(at, straight);
            drop(st);
            if da.cursor().and_then(|c| c.name()).as_deref() != cursor {
                da.set_cursor_from_name(cursor);
            }
            if redraw {
                da.queue_draw();
            }
        });
    }

    // Ctrl+wheel zooms around the pointer; without Ctrl the wheel scrolls
    let wheel = gtk::EventControllerScroll::new(
        gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
    );
    {
        let editor = editor.clone();
        wheel.connect_scroll(move |ctrl, _dx, dy| {
            if dy == 0.0
                || !ctrl
                    .current_event_state()
                    .contains(gdk::ModifierType::CONTROL_MASK)
            {
                return glib::Propagation::Proceed;
            }
            let zoom = view::next_zoom(editor.scale(), dy < 0.0);
            let pointer = editor.state.borrow().pointer;
            editor.zoom_at(zoom, pointer);
            glib::Propagation::Stop
        });
    }

    drawing_area.add_controller(press_gesture);
    drawing_area.add_controller(motion);
    drawing_area.add_controller(wheel);
}

/// Typing: the canvas shows the text as it will be drawn. Enter, Escape or a click
/// elsewhere end typing; the typed text stays — Undo removes it like any other mark.
fn connect_text_entry(editor: &Editor, text_entry: &gtk::Entry, text_popover: &gtk::Popover) {
    {
        let editor = editor.clone();
        text_entry.connect_changed(move |entry| {
            editor.state.borrow_mut().set_typed_text(&entry.text());
            if let Some(da) = editor.da.upgrade() {
                da.queue_draw();
            }
        });
    }
    {
        let editor = editor.clone();
        text_entry.connect_activate(move |_| editor.finish_text());
    }
    {
        let editor = editor.clone();
        text_popover.connect_closed(move |_| {
            editor.state.borrow_mut().commit_text();
            editor.sync();
        });
    }
}

/// Mouse Back / Forward buttons: undo / redo, as browsers go back and forward.
fn connect_history_buttons(window: &libadwaita::ApplicationWindow) {
    let history_buttons = gtk::GestureClick::builder().button(0).build();
    history_buttons.connect_pressed(|g, _n, _x, _y| {
        let action = match g.current_button() {
            MOUSE_BACK => "win.undo",
            MOUSE_FORWARD => "win.redo",
            _ => return,
        };
        if let Some(widget) = g.widget() {
            widget.activate_action(action, None).ok();
        }
    });
    window.add_controller(history_buttons);
}

/// Window actions (`win.*`): the tool, undo/redo, copy, save, showing the file and
/// copying its path, delete the live mark, zoom, and sending to Telegram when it is
/// installed.
fn install_actions(
    editor: &Editor,
    window: &libadwaita::ApplicationWindow,
    telegram: Option<gio::DesktopAppInfo>,
) {
    // The tool buttons are bound to the tool action, the choice applies to new marks
    let tool = gio::SimpleAction::new_stateful(
        "tool",
        Some(glib::VariantTy::STRING),
        &ActiveTool::Brush.name().to_variant(),
    );
    {
        let editor = editor.clone();
        tool.connect_change_state(move |action, value| {
            let Some(next) = value
                .and_then(|v| v.get::<String>())
                .and_then(|name| ActiveTool::from_name(&name))
            else {
                return;
            };
            let switched = editor.state.borrow_mut().set_tool(next);
            if switched {
                action.set_state(&next.name().to_variant());
                // The color and width follow the tool
                editor.sync();
            }
        });
    }
    window.add_action(&tool);

    // `win.delete` shares its shortcut with the board's action of the same name
    let actions = [
        ("undo", Action::Undo),
        ("redo", Action::Redo),
        ("copy", Action::Copy),
        ("copy-and-close", Action::CopyAndClose),
        ("save", Action::Save),
        ("show-in-files", Action::ShowInFiles),
        ("copy-path", Action::CopyPath),
        ("delete", Action::Delete),
        ("zoom-in", Action::ZoomIn),
        ("zoom-out", Action::ZoomOut),
    ];
    let actions = actions
        .into_iter()
        .chain(telegram.map(|app| ("send-to-telegram", Action::SendToTelegram(app))));
    for (name, action) in actions {
        let simple = gio::SimpleAction::new(name, None);
        let editor = editor.clone();
        simple.connect_activate(move |_, _| editor.run(action.clone()));
        window.add_action(&simple);
    }

    // Fit / actual size: 1 image pixel per screen pixel for fine marks. The state
    // is "not fitting": at any other zoom it is on, and switching it off fits again
    let actual_size = gio::SimpleAction::new_stateful("actual-size", None, &false.to_variant());
    {
        let editor = editor.clone();
        actual_size.connect_change_state(move |_, value| {
            if let Some(on) = value.and_then(|v| v.get::<bool>()) {
                editor.set_zoom(on.then_some(1.0), None);
            }
        });
    }
    window.add_action(&actual_size);
}

/// "Add to Board": the screenshot with the drawing goes to the board, the editor closes.
fn connect_add_to_board(editor: &Editor, board_btn: &gtk::Button, app: &libadwaita::Application) {
    let (editor, app) = (editor.clone(), app.clone());
    board_btn.connect_clicked(move |_| {
        let Some(window) = editor.window.upgrade() else {
            return;
        };
        let surface = editor.state.borrow().doc.render();
        match surface {
            Ok(surface) => {
                crate::board::add_to_board(&app, surface);
                window.close();
            }
            Err(e) => eprintln!("Failed to render: {e}"),
        }
    });
}

/// Autosave on close. The window hides at once and goes away when the file is written.
/// If saving fails the window comes back, otherwise the drawing would be lost silently.
fn connect_autosave(editor: &Editor, window: &libadwaita::ApplicationWindow) {
    let editor = editor.clone();
    window.connect_close_request(move |win| {
        editor.finish_text();
        if !editor.state.borrow().doc.is_dirty() {
            return glib::Propagation::Proceed;
        }
        // A second request while the first one is saving has nothing to add
        if !editor.closing.replace(true) {
            // Hidden, the window still keeps the application running. A stroke in
            // progress stops the save at once, so the window stays for the dialog
            if !editor.state.borrow().is_drawing() {
                win.set_visible(false);
            }
            let (editor, win) = (editor.clone(), win.downgrade());
            glib::spawn_future_local(async move {
                let saved = editor.save().await;
                editor.closing.set(false);
                let Some(win) = win.upgrade() else {
                    return;
                };
                match saved {
                    Ok(()) => win.destroy(),
                    Err(e) => {
                        win.present();
                        confirm_close_unsaved(&win, &editor.state, &e);
                    }
                }
            });
        }
        glib::Propagation::Stop
    });
}

/// Logical size of the smallest monitor: the window isn't on a monitor before it is shown,
/// and the smallest one is where it could get too large.
fn smallest_monitor() -> Option<(i32, i32)> {
    let monitors = gdk::Display::default()?.monitors();
    (0..monitors.n_items())
        .filter_map(|i| monitors.item(i).and_downcast::<gdk::Monitor>())
        .map(|monitor| monitor.geometry())
        .map(|rect| (rect.width(), rect.height()))
        .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1)))
}

/// Saving on close failed: keep the window or close it, discarding the drawing.
fn confirm_close_unsaved(
    window: &libadwaita::ApplicationWindow,
    state: &Rc<RefCell<EditorState>>,
    error: &Error,
) {
    let dialog = libadwaita::AlertDialog::new(
        Some("Couldn't Save Drawing"),
        Some(&format!(
            "{error}\n\nCopy the screenshot to the clipboard or close without saving."
        )),
    );
    dialog.add_responses(&[("cancel", "Keep Open"), ("discard", "Close Without Saving")]);
    dialog.set_response_appearance("discard", libadwaita::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let (state, win) = (state.clone(), window.downgrade());
    dialog.choose(window, gio::Cancellable::NONE, move |response| {
        if response != "discard" {
            return;
        }
        // Without changes, closing proceeds without saving
        state.borrow_mut().doc.mark_clean();
        if let Some(win) = win.upgrade() {
            win.close();
        }
    });
}

/// Shortcuts for the editor actions; the actions belong to each window (`win.*`).
pub fn register_accels(app: &libadwaita::Application) {
    app.set_accels_for_action("win.undo", &["<Control>z"]);
    // GTK matches shortcuts against the Latin layout, but with Shift only in the
    // current one, so Ctrl+Shift+Z in the Russian layout is a separate entry
    app.set_accels_for_action(
        "win.redo",
        &[
            "<Control><Shift>z",
            "<Control><Shift>Cyrillic_ya",
            "<Control>y",
        ],
    );
    app.set_accels_for_action("win.copy", &["<Control>c"]);
    app.set_accels_for_action(
        "win.copy-and-close",
        &["<Control><Shift>c", "<Control><Shift>Cyrillic_es"],
    );
    app.set_accels_for_action("win.save", &["<Control>s"]);
    app.set_accels_for_action("win.actual-size", &["<Control>0"]);
    app.set_accels_for_action(
        "win.zoom-in",
        &["<Control>plus", "<Control>equal", "<Control>KP_Add"],
    );
    app.set_accels_for_action("win.zoom-out", &["<Control>minus", "<Control>KP_Subtract"]);
}

#[derive(Clone)]
enum Action {
    Undo,
    Redo,
    Copy,
    CopyAndClose,
    Save,
    ShowInFiles,
    CopyPath,
    Delete,
    ZoomIn,
    ZoomOut,
    /// Telegram Desktop, found when the window was created
    SendToTelegram(gio::DesktopAppInfo),
}

/// Editor window for handlers; widgets as weak references (see where it is created).
#[derive(Clone)]
struct Editor {
    state: Rc<RefCell<EditorState>>,
    window: glib::WeakRef<libadwaita::ApplicationWindow>,
    filename: String,
    da: glib::WeakRef<gtk::DrawingArea>,
    window_title: glib::WeakRef<libadwaita::WindowTitle>,
    zoom_label: glib::WeakRef<gtk::Label>,
    toasts: glib::WeakRef<libadwaita::ToastOverlay>,
    copy_btn: glib::WeakRef<gtk::Button>,
    mark_options: glib::WeakRef<gtk::Box>,
    text_entry: glib::WeakRef<gtk::Entry>,
    text_popover: glib::WeakRef<gtk::Popover>,
    scroller: glib::WeakRef<gtk::ScrolledWindow>,
    // Successful copies so far: only the latest one's timer restores the label
    copies: Rc<std::cell::Cell<u32>>,
    // Held by the save in progress: saves take turns, so an earlier picture never
    // lands in the file after a later one
    saving: Rc<tokio::sync::Mutex<()>>,
    // The window is hidden while its drawing is saved before it closes
    closing: Rc<std::cell::Cell<bool>>,
}

impl Editor {
    fn run(&self, action: Action) {
        match action {
            // Undoing a crop mid-gesture would move the image under the gesture's points
            Action::Undo | Action::Redo if self.state.borrow().is_drawing() => return,
            // Typed text becomes a step of the history first, so Undo removes it
            Action::Undo => {
                self.finish_text();
                self.state.borrow_mut().doc.undo()
            }
            Action::Redo => {
                self.finish_text();
                self.state.borrow_mut().doc.redo()
            }
            Action::Copy => {
                self.copy();
                // State hasn't changed — no need to sync the window
                return;
            }
            Action::CopyAndClose => {
                // Typed text goes into the copy, not only into the file on close
                self.finish_text();
                if self.copy() {
                    if let Some(window) = self.window.upgrade() {
                        window.close();
                    }
                }
                return;
            }
            Action::ShowInFiles => {
                self.show_in_files();
                return;
            }
            Action::CopyPath => {
                if let Some(window) = self.window.upgrade() {
                    let path = self.state.borrow().file_path.to_string_lossy().into_owned();
                    window.clipboard().set_text(&path);
                    self.toast("File path copied");
                }
                return;
            }
            Action::ZoomIn | Action::ZoomOut => {
                // set_zoom brings the window in line itself
                let zoom = view::next_zoom(self.scale(), matches!(action, Action::ZoomIn));
                self.set_zoom(Some(zoom), None);
                return;
            }
            Action::Delete => {
                let mut st = self.state.borrow_mut();
                if st.is_drawing() {
                    return;
                }
                st.delete_selected();
            }
            Action::Save => {
                let editor = self.clone();
                glib::spawn_future_local(async move {
                    match editor.save().await {
                        Ok(()) => editor.toast("Saved"),
                        Err(e) => editor.toast(&format!("Couldn't save: {e}")),
                    }
                    // The title loses its unsaved mark
                    editor.sync();
                });
            }
            Action::SendToTelegram(app) => {
                let editor = self.clone();
                glib::spawn_future_local(async move {
                    if let Err(e) = editor.send_to_telegram(&app).await {
                        editor.toast(&format!("Couldn't send to Telegram: {e}"));
                    }
                    editor.sync();
                });
            }
        }
        self.sync();
    }

    /// Does what a pointer event asks of the window. `(x, y)` — the event's point
    /// on the canvas, where the text entry opens.
    fn apply(&self, effect: Effect, (x, y): Point) {
        match effect {
            Effect::None => {}
            Effect::Redraw => {
                if let Some(da) = self.da.upgrade() {
                    da.queue_draw();
                }
            }
            Effect::Sync => self.sync(),
            Effect::ZoomTo(area) => self.zoom_to_area(area),
            Effect::Cropped(tool) => {
                // The canvas resizes with the image — its scale changes too
                self.sync();
                if let Some(da) = self.da.upgrade() {
                    da.activate_action("win.tool", Some(&tool.name().to_variant()))
                        .ok();
                }
            }
            Effect::EditText(text) => {
                // Delete goes to the entry while typing
                self.sync();
                let (Some(entry), Some(popover)) =
                    (self.text_entry.upgrade(), self.text_popover.upgrade())
                else {
                    return;
                };
                entry.set_text(&text);
                popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                popover.popup();
            }
        }
    }

    /// Opens the file manager with the screenshot file selected.
    fn show_in_files(&self) {
        let file = gio::File::for_path(&self.state.borrow().file_path);
        let editor = self.clone();
        gtk::FileLauncher::new(Some(&file)).open_containing_folder(
            self.window.upgrade().as_ref(),
            gio::Cancellable::NONE,
            move |result| {
                if let Err(e) = result {
                    editor.toast(&format!("Couldn't show the file: {e}"));
                }
            },
        );
    }

    /// Copies the screenshot with the drawing; false if it couldn't, with a toast.
    fn copy(&self) -> bool {
        match self.copy_to_clipboard() {
            Ok(()) => {
                self.show_copied();
                true
            }
            Err(e) => {
                self.toast(&format!("Couldn't copy: {e}"));
                false
            }
        }
    }

    fn copy_to_clipboard(&self) -> Result<()> {
        let surface = self.state.borrow().doc.render()?;
        let window = self.window.upgrade().ok_or(WINDOW_CLOSED)?;
        clipboard::copy_surface(&surface, &window.clipboard())?;
        Ok(())
    }

    /// Saves the screenshot with the drawing to its file. The picture is drawn here;
    /// encoding and writing the PNG, the slow part, run on a worker thread, so the
    /// windows stay responsive.
    async fn save(&self) -> Result<()> {
        let _turn = self.saving.lock().await;
        self.finish_text();
        let (pixels, path, revision) = {
            let st = self.state.borrow();
            // An unfinished stroke would not reach the file
            if st.is_drawing() {
                return Err(Error::Message("release the mouse button first"));
            }
            // Only the pixels can cross to another thread
            let pixels = st.doc.render()?.take_data()?;
            (pixels, st.file_path.clone(), st.doc.revision())
        };
        gio::spawn_blocking(move || files::save_png(&pixels.into_inner(), &path))
            .await
            .map_err(|_| Error::Message("the save stopped unexpectedly"))??;
        self.state.borrow_mut().doc.mark_saved(revision);
        Ok(())
    }

    /// Opens Telegram's chat picker with the screenshot file. Telegram reads the file
    /// itself, so the drawing is saved into it first.
    async fn send_to_telegram(&self, app: &gio::DesktopAppInfo) -> Result<()> {
        self.finish_text();
        let unsaved = self.state.borrow().doc.is_dirty();
        if unsaved {
            self.save().await?;
        }
        let file = gio::File::for_path(&self.state.borrow().file_path);
        // A launch with only local files is a "send files" launch for Telegram; the
        // display's context hands it the activation token so its window gets focus
        let window = self.window.upgrade().ok_or(WINDOW_CLOSED)?;
        app.launch(
            &[file],
            Some(&WidgetExt::display(&window).app_launch_context()),
        )?;
        Ok(())
    }

    /// Ends typing: closing the popover adds the typed text to the document, so a
    /// save or close right after includes it.
    fn finish_text(&self) {
        if let Some(popover) = self.text_popover.upgrade() {
            popover.popdown();
        }
    }

    /// Brings the window in line with the state: undo/redo sensitivity, unsaved mark,
    /// image size, canvas.
    fn sync(&self) {
        let (Some(window), Some(da)) = (self.window.upgrade(), self.da.upgrade()) else {
            return;
        };
        let st = self.state.borrow();
        let crop = st.doc.crop();
        if let Some(title) = self.window_title.upgrade() {
            title.set_subtitle(&format!("{} × {}", crop.width, crop.height));
        }
        // At a zoom the canvas asks for the zoomed image size and scrolls; when
        // fitting it asks for nothing and fit_transform shrinks the image into the window
        let zoomed = |size: i32| st.zoom.map_or(0, |z| (size as f64 * z).ceil() as i32);
        da.set_content_width(zoomed(crop.width));
        da.set_content_height(zoomed(crop.height));
        for (name, enabled) in [
            ("undo", st.doc.can_undo()),
            ("redo", st.doc.can_redo()),
            ("delete", st.can_delete()),
        ] {
            if let Some(action) = window
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            {
                action.set_enabled(enabled);
            }
        }
        if let Some(options) = self.mark_options.upgrade() {
            // Crop draws nothing, so the color and width have nothing to apply to
            options.set_sensitive(st.active_tool != ActiveTool::Crop);
        }
        window.set_title(Some(&if st.doc.is_dirty() {
            format!("{} •", self.filename)
        } else {
            self.filename.clone()
        }));
        drop(st);
        self.update_zoom_label();
        da.queue_draw();
    }

    /// The label shows the current scale.
    fn update_zoom_label(&self) {
        if let Some(label) = self.zoom_label.upgrade() {
            label.set_label(&format!("{}%", (self.scale() * 100.0).round()));
        }
    }

    /// Current scale of the image on the canvas.
    fn scale(&self) -> f64 {
        self.da
            .upgrade()
            .map_or(1.0, |da| view_transform(&self.state.borrow(), &da).scale)
    }

    /// Zooms so that the area (image coordinates) fills the window, centered.
    fn zoom_to_area(&self, area: Rect) {
        let Some(scroller) = self.scroller.upgrade() else {
            return;
        };
        let (page_w, page_h) = (
            scroller.hadjustment().page_size(),
            scroller.vadjustment().page_size(),
        );
        let zoom = view::zoom_for_area(area.w, area.h, page_w, page_h);
        let anchor = Anchor {
            image: area.center(),
            page: (page_w / 2.0, page_h / 2.0),
        };
        self.set_zoom(Some(zoom), Some(anchor));
    }

    /// Zooms keeping the image point under a point of the visible page where it is.
    fn zoom_at(&self, zoom: f64, (x, y): Point) {
        let (Some(da), Some(scroller)) = (self.da.upgrade(), self.scroller.upgrade()) else {
            return;
        };
        let (hadj, vadj) = (scroller.hadjustment(), scroller.vadjustment());
        let image = screen_to_image(
            &self.state.borrow(),
            &da,
            x + hadj.value(),
            y + vadj.value(),
        );
        self.set_zoom(
            Some(zoom),
            Some(Anchor {
                image,
                page: (x, y),
            }),
        );
    }

    /// Sets the zoom (None — fit the window) and puts the anchor's image point at its
    /// point of the visible page. By default the image point now in the middle of the
    /// window stays there.
    fn set_zoom(&self, zoom: Option<f64>, anchor: Option<Anchor>) {
        // The text popover points at the canvas spot of the old zoom
        self.finish_text();
        let (Some(window), Some(da), Some(scroller)) = (
            self.window.upgrade(),
            self.da.upgrade(),
            self.scroller.upgrade(),
        ) else {
            return;
        };
        let mut st = self.state.borrow_mut();
        // The gesture's points are in image coordinates of the old scale
        if st.is_drawing() {
            return;
        }
        let (hadj, vadj) = (scroller.hadjustment(), scroller.vadjustment());
        let (page_w, page_h) = (hadj.page_size(), vadj.page_size());
        let Anchor {
            image: (cx, cy),
            page: (px, py),
        } = anchor.unwrap_or_else(|| {
            let middle = (page_w / 2.0, page_h / 2.0);
            let image = screen_to_image(&st, &da, hadj.value() + middle.0, vadj.value() + middle.1);
            Anchor {
                image,
                page: middle,
            }
        });
        let crop = st.doc.crop();
        st.zoom = zoom;
        drop(st);
        // The viewport places the canvas by the scroll it finds at the next layout:
        // set it now, for the new canvas size, and the first frame already shows
        // the point in its place. When fitting there is nothing to scroll
        if let Some(zoom) = zoom {
            let axes = [
                (&hadj, cx - crop.x as f64, crop.width, px),
                (&vadj, cy - crop.y as f64, crop.height, py),
            ];
            for (adj, position, size, on_page) in axes {
                let page = adj.page_size();
                let (canvas, value) =
                    view::scroll_for_anchor(position, zoom, size as f64, page, on_page);
                adj.configure(value, 0.0, canvas, page * 0.1, page * 0.9, page);
            }
        }
        if let Some(action) = window
            .lookup_action("actual-size")
            .and_downcast::<gio::SimpleAction>()
        {
            action.set_state(&zoom.is_some().to_variant());
        }
        self.sync();
    }

    /// The Copy button itself confirms the copy for a moment — the result is
    /// right where the user looks.
    fn show_copied(&self) {
        let Some(btn) = self.copy_btn.upgrade() else {
            return;
        };
        btn.set_icon_name(COPIED_ICON);
        let copy = self.copies.get() + 1;
        self.copies.set(copy);
        let (btn, copies) = (btn.downgrade(), self.copies.clone());
        glib::timeout_add_local_once(COPIED_FEEDBACK, move || {
            if let (Some(btn), true) = (btn.upgrade(), copies.get() == copy) {
                btn.set_icon_name(COPY_ICON);
            }
        });
    }

    fn toast(&self, text: &str) {
        if let Some(toasts) = self.toasts.upgrade() {
            toasts.add_toast(libadwaita::Toast::new(text));
        }
    }
}

/// Dashed frame around the live mark: shows which mark a drag would move.
fn draw_selection_frame(cr: &cairo::Context, item: &AnnotationItem, scale: f64) {
    let frame = item.bounds().expanded(SELECTION_PAD_PX / scale);
    draw_dashed_frame(cr, frame, scale);
}

/// A 1px dashed rectangle at any scale. Light and dark dashes alternate so the
/// frame shows on any screenshot.
fn draw_dashed_frame(cr: &cairo::Context, frame: Rect, scale: f64) {
    let px = 1.0 / scale;
    cr.save().ok();
    cr.rectangle(frame.x, frame.y, frame.w, frame.h);
    cr.set_line_width(px);
    for (shade, offset) in [(0.0, 0.0), (1.0, 4.0)] {
        cr.set_source_rgb(shade, shade, shade);
        cr.set_dash(&[4.0 * px, 4.0 * px], offset * px);
        let _ = cr.stroke_preserve();
    }
    cr.new_path();
    cr.restore().ok();
}

/// An image point and the point of the visible page where a zoom puts it.
struct Anchor {
    image: Point,
    page: Point,
}

/// Placement of the image (in the coordinates of the original) on the canvas: the
/// set zoom or fitting the window. Counted from the visible page, not the canvas
/// allocation: right after a zoom change the canvas still has its old size until
/// the next layout.
fn view_transform(state: &EditorState, da: &gtk::DrawingArea) -> view::View {
    let crop = state.doc.crop();
    let (w, h) = (crop.width as f64, crop.height as f64);
    // The canvas sits in a viewport the size of the visible page
    let page = da.parent().unwrap_or_else(|| da.clone().upcast());
    let (page_w, page_h) = (page.width() as f64, page.height() as f64);
    let placed = match state.zoom {
        Some(zoom) => view::zoom_transform(w, h, zoom, page_w, page_h),
        None => view::fit_transform(w, h, page_w, page_h),
    };
    placed.with_origin((crop.x as f64, crop.y as f64))
}

/// Canvas point → point of the visible page.
fn canvas_to_page(da: &gtk::DrawingArea, x: f64, y: f64) -> Point {
    da.parent()
        .and_then(|page| da.compute_point(&page, &gtk::graphene::Point::new(x as f32, y as f32)))
        .map_or((x, y), |p| (p.x() as f64, p.y() as f64))
}

/// Canvas point → coordinates of the original image (annotations live in them).
fn screen_to_image(state: &EditorState, da: &gtk::DrawingArea, x: f64, y: f64) -> Point {
    view_transform(state, da).to_content((x, y))
}
