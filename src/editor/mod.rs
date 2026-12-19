//! Editor window: canvas, drawing gestures, `win.*` actions (tool, undo/redo/copy/save,
//! send to Telegram), autosave on close, keeping the copied screenshot after it. Drawing state lives in `document`.
mod document;
mod panels;
mod style;

use gdk4 as gdk;
use gtk4 as gtk;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use crate::tools::brush::BrushTool;
use crate::tools::rect::RectTool;
use crate::tools::{Annotation, AnnotationItem, TextAnnotation};
use crate::utils;
use document::Document;
use panels::{build_bottom_bar, build_header_menu};
use style::{rgba_from_arr, shared_css};

// Extra window height for the headerbar + toolbar
const WINDOW_HEIGHT_PADDING: i32 = 90;
// Jitter tolerance of a finished brush stroke, screen pixels
const SIMPLIFY_TOLERANCE_PX: f64 = 4.0;
// Opacity of the outline that separates the image from the canvas
const IMAGE_OUTLINE_ALPHA: f64 = 0.25;
// How long the Copy button says "Copied"
const COPIED_FEEDBACK: std::time::Duration = std::time::Duration::from_millis(1500);
// Shade over the part of the image a crop will cut off
const CROP_SHADE_ALPHA: f64 = 0.55;
// Extra mouse buttons that browsers use for Back and Forward
const MOUSE_BACK: u32 = 8;
const MOUSE_FORWARD: u32 = 9;
// Margin of the selection frame around a mark and reach of a press that grabs the
// mark by its line, screen pixels
const SELECTION_PAD_PX: f64 = 6.0;
// A shorter drag of the live mark is the hand shaking during a click, not a move
const MOVE_THRESHOLD_PX: f64 = 3.0;
// Telegram Desktop's desktop file, the same for distro packages and Flatpak
const TELEGRAM_DESKTOP_ID: &str = "org.telegram.desktop.desktop";
// Its icon is a full-color app icon: at the usual 16 px it is hard to make out
const TELEGRAM_ICON_SIZE: i32 = 22;

#[derive(Clone, Copy, PartialEq)]
enum ActiveTool {
    Brush,
    Rect,
    Crop,
    Text,
}

impl ActiveTool {
    /// Target of the `win.tool` action: the tool buttons and shortcuts switch tools through it.
    fn name(self) -> &'static str {
        match self {
            ActiveTool::Brush => "brush",
            ActiveTool::Rect => "rect",
            ActiveTool::Crop => "crop",
            ActiveTool::Text => "text",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        [Self::Brush, Self::Rect, Self::Crop, Self::Text]
            .into_iter()
            .find(|tool| tool.name() == name)
    }
}

struct EditorState {
    doc: Document,
    file_path: PathBuf,
    active_tool: ActiveTool,
    // The drawing tool to return to after a crop: cropping is a one-off step
    last_drawing_tool: ActiveTool,
    brush: BrushTool,
    rect: RectTool,
    // Text being typed: shown on the canvas, added to the document when typing ends
    text_draft: Option<TextAnnotation>,
    // The text being retyped (its id): the draft replaces it when typing ends
    text_target: Option<usize>,
    // The mark added last stays live: it can be moved, removed or retyped until
    // another one is started
    selected: Option<usize>,
    // Drag of the live mark: press point and current point, image coordinates
    moving: Option<((f64, f64), (f64, f64))>,
    // Set zoom; None — the image fits the window
    zoom: Option<f64>,
    // The rect gesture is a Ctrl+drag over an area to zoom into, not a tool's
    zoom_drag: bool,
    // Pointer over the canvas as a point of the visible page: unlike canvas
    // coordinates it stays put while a zoom moves the canvas under a still pointer
    pointer: (f64, f64),
}

impl EditorState {
    /// The point (image coordinates) lies on the image, not on the canvas around it.
    fn image_contains(&self, x: f64, y: f64) -> bool {
        self.doc.crop().contains(x, y)
    }

    /// A drawing gesture is in progress: the button is pressed on the canvas.
    fn is_drawing(&self) -> bool {
        self.brush.current_stroke().is_some() || self.rect.is_active() || self.moving.is_some()
    }

    /// The live mark as it looks now, the drag included; None once it was removed or undone.
    fn live_mark(&self) -> Option<(usize, AnnotationItem)> {
        let id = self.selected?;
        let item = self.doc.annotation(id)?;
        Some(match self.moving {
            Some((from, to)) => (id, item.translated(to.0 - from.0, to.1 - from.1)),
            None => (id, item.clone()),
        })
    }

    /// A press at the point grabs the live mark: it lies on a movable mark
    /// (`AnnotationItem::hits`, `AnnotationItem::movable`).
    /// A crop starts anywhere — marks are often right where the crop begins.
    fn grabs_live_mark(&self, x: f64, y: f64, pad: f64) -> bool {
        self.active_tool != ActiveTool::Crop
            && self
                .live_mark()
                .is_some_and(|(_, item)| item.movable() && item.hits(x, y, pad))
    }
}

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
) -> Result<(), String> {
    let surface = std::fs::File::open(&path)
        .map_err(|e| format!("Couldn't open {}: {e}", path.display()))
        .and_then(|mut file| {
            cairo::ImageSurface::create_from_png(&mut file)
                .map_err(|e| format!("Couldn't read PNG {}: {e}", path.display()))
        })?;

    let (img_w, img_h) = (surface.width(), surface.height());

    let cfg = utils::load_config();
    let border_color = rgba_from_arr(cfg.border_color);

    let state = Rc::new(RefCell::new(EditorState {
        doc: Document::new(surface),
        file_path: path.clone(),
        active_tool: ActiveTool::Brush,
        last_drawing_tool: ActiveTool::Brush,
        brush: BrushTool::new(rgba_from_arr(cfg.color), cfg.width),
        rect: RectTool::new(),
        text_draft: None,
        text_target: None,
        selected: None,
        moving: None,
        zoom: None,
        zoom_drag: false,
        pointer: (0.0, 0.0),
    }));

    let filename = utils::display_title(&path);
    let (window_w, window_h) =
        utils::initial_window_size((img_w, img_h), WINDOW_HEIGHT_PADDING, smallest_monitor());

    let window = libadwaita::ApplicationWindow::builder()
        .application(app)
        .title(&filename)
        .default_width(window_w)
        .default_height(window_h)
        .icon_name(utils::APP_ID)
        .build();

    // === Window accent border ===
    // The border color is a shared setting, so one provider serves every window of the process
    window.add_css_class("screen-snipper-bordered");
    let border_css = shared_css(&border_color);

    // === HeaderBar: undo/redo on the left, title with size, menu on the right ===
    let header = libadwaita::HeaderBar::new();
    let window_title = libadwaita::WindowTitle::new(&filename, &format!("{img_w} × {img_h}"));
    window
        .bind_property("title", &window_title, "title")
        .sync_create()
        .build();
    header.set_title_widget(Some(&window_title));
    header.pack_end(&build_header_menu(state.clone(), &border_css, &window));

    // Buttons are created here and laid out in the bottom bar
    // Buttons are bound to window actions: sensitivity and shortcuts
    // (register_accels) belong to the action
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
    // The label shows the current scale: it explains why small text looks blurry
    // and that a click switches to actual size
    let zoom_label = gtk::Label::builder().width_chars(4).build();
    header.pack_end(
        &gtk::ToggleButton::builder()
            .child(&zoom_label)
            .tooltip_text(
                "Fit / Actual Size (Ctrl+0). Ctrl+drag over the screenshot zooms into an area",
            )
            .action_name("win.actual-size")
            .build(),
    );
    // Without Telegram Desktop installed there is no button and no action
    let telegram = gio::DesktopAppInfo::new(TELEGRAM_DESKTOP_ID);
    if let Some(app) = &telegram {
        let image = match app.icon() {
            Some(icon) => gtk::Image::from_gicon(&icon),
            None => gtk::Image::from_icon_name("document-send-symbolic"),
        };
        image.set_pixel_size(TELEGRAM_ICON_SIZE);
        header.pack_end(
            &gtk::Button::builder()
                .child(&image)
                .tooltip_text("Send to Telegram")
                .action_name("win.send-to-telegram")
                .build(),
        );
    }
    let copy_btn = gtk::Button::builder()
        .label("Copy")
        .tooltip_text("Copy the screenshot with the drawing (Ctrl+C)")
        .action_name("win.copy")
        .build();
    let copy_close_btn = gtk::Button::builder()
        .label("Copy and Close")
        .tooltip_text("Copy the screenshot with the drawing and close the window (Ctrl+Shift+C)")
        .action_name("win.copy-and-close")
        .css_classes(["suggested-action"])
        .build();
    let board_btn = gtk::Button::builder()
        .child(
            &libadwaita::ButtonContent::builder()
                .icon_name("screen-snipper-board-symbolic")
                .label("Add to Board")
                .build(),
        )
        .tooltip_text("Put the screenshot on the collage board")
        .build();

    // === Canvas ===
    let drawing_area = gtk::DrawingArea::new();
    drawing_area.set_vexpand(true);
    drawing_area.set_hexpand(true);
    let toasts = libadwaita::ToastOverlay::new();

    // Text is typed in a popover at the click: the entry handles input methods
    // and layouts, the canvas shows the text as it will be drawn
    let text_entry = gtk::Entry::builder()
        .placeholder_text("Text")
        .width_chars(24)
        .build();
    let text_popover = gtk::Popover::builder()
        .child(&text_entry)
        .position(gtk::PositionType::Bottom)
        .build();
    text_popover.set_parent(&drawing_area);
    // A popover is not a child the canvas releases by itself
    {
        let text_popover = text_popover.clone();
        drawing_area.connect_destroy(move |_| text_popover.unparent());
    }

    // At a zoom the canvas asks for the zoomed image size and scrolls; when fitting
    // it asks for nothing and fit_transform shrinks the image into the window
    let scroller = gtk::ScrolledWindow::builder().child(&drawing_area).build();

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
        text_popover: text_popover.downgrade(),
        scroller: scroller.downgrade(),
        copies: Rc::new(std::cell::Cell::new(0)),
    };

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

    {
        let state = state.clone();
        drawing_area.set_draw_func(move |da, cr, _width, _height| {
            let state = state.borrow();

            let (r, g, b) = utils::CANVAS_BG;
            cr.set_source_rgb(r, g, b);
            let _ = cr.paint();

            let crop = state.doc.crop();
            let (img_w, img_h) = (crop.width as f64, crop.height as f64);
            // The same transform as the input uses: the zoom or fitting the window
            let (scale, offset_x, offset_y) = view_transform(&state, da);
            // The monitor scale applies after drawing: on a 2x screen 100% is
            // already an enlargement
            let device_scale = da
                .native()
                .and_then(|native| native.surface())
                .map_or(1.0, |surface| surface.scale());

            cr.save().ok();
            cr.translate(offset_x, offset_y);
            cr.scale(scale, scale);
            // Drawing past the image edge won't reach the file — don't show it on screen either
            cr.rectangle(0.0, 0.0, img_w, img_h);
            cr.clip();

            // A mark being moved or retyped is drawn below in its new form
            let skip = state.text_target.or(state.moving.and(state.selected));
            if let Err(e) = state.doc.paint_except(cr, skip, scale * device_scale > 1.0) {
                eprintln!("Failed to draw: {e}");
            }

            // Preview of the current tool, in the coordinates of the original image
            cr.save().ok();
            cr.translate(-crop.x as f64, -crop.y as f64);
            if let Some(stroke) = state.brush.current_stroke() {
                stroke.draw(cr);
            }
            if let Some(text) = &state.text_draft {
                text.draw(cr);
            }
            if let Some((_, item)) = state.live_mark().filter(|_| state.moving.is_some()) {
                item.draw(cr);
            }
            if let Some(rect) = state
                .rect
                .current_rect(state.brush.color(), state.brush.width())
            {
                if state.zoom_drag {
                    // The area may reach over the background around the image
                    cr.reset_clip();
                    draw_dashed_frame(cr, (rect.x, rect.y, rect.width, rect.height), scale);
                } else if state.active_tool == ActiveTool::Crop {
                    // Shade what will be cut off, outline what stays
                    cr.set_fill_rule(cairo::FillRule::EvenOdd);
                    cr.rectangle(crop.x as f64, crop.y as f64, img_w, img_h);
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
            if let Some((_, item)) = state.live_mark().filter(|_| state.text_target.is_none()) {
                cr.translate(-crop.x as f64, -crop.y as f64);
                cr.reset_clip();
                draw_selection_frame(cr, &item, scale);
            }

            cr.restore().ok();
        });
    }

    // === Mouse events ===
    let press_gesture = gtk::GestureClick::new();
    press_gesture.set_button(1);

    {
        let editor = editor.clone();
        let (text_entry, text_popover) = (text_entry.downgrade(), text_popover.downgrade());
        press_gesture.connect_pressed(move |g, n, x, y| {
            let Some(da) = editor.da.upgrade() else {
                return;
            };
            let mut st = editor.state.borrow_mut();
            let (ix, iy) = screen_to_image(&st, &da, x, y);
            // Ctrl+drag outlines an area to zoom into, whatever the tool
            if g.current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK)
            {
                st.zoom_drag = true;
                st.rect.press(ix, iy);
                return;
            }
            let pad = SELECTION_PAD_PX / view_transform(&st, &da).0;
            // Inside the frame of the live mark a press moves it, a double click
            // on text retypes it
            if st.grabs_live_mark(ix, iy, pad) {
                let retype = match st.live_mark() {
                    Some((id, AnnotationItem::Text(text))) if n == 2 => Some((id, text)),
                    _ => None,
                };
                let (Some((id, text)), Some(entry), Some(popover)) =
                    (retype, text_entry.upgrade(), text_popover.upgrade())
                else {
                    st.moving = Some(((ix, iy), (ix, iy)));
                    return;
                };
                let typed = text.text.clone();
                st.text_draft = Some(text);
                st.text_target = Some(id);
                drop(st);
                editor.sync();
                entry.set_text(&typed);
                popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                popover.popup();
                return;
            }
            // Starting anything else leaves the live mark where it is
            st.selected = None;
            // A press on the background around the image would add an invisible
            // annotation and drop the redo history
            if !st.image_contains(ix, iy) {
                drop(st);
                da.queue_draw();
                return;
            }
            match st.active_tool {
                ActiveTool::Brush => st.brush.press(ix, iy),
                ActiveTool::Rect | ActiveTool::Crop => st.rect.press(ix, iy),
                // The text starts where the button is released
                ActiveTool::Text => {}
            }
            drop(st);
            da.queue_draw();
        });
    }

    {
        let editor = editor.clone();
        let (text_entry, text_popover) = (text_entry.downgrade(), text_popover.downgrade());
        press_gesture.connect_released(move |g, _n, x, y| {
            let Some(da) = editor.da.upgrade() else {
                return;
            };
            let mut st = editor.state.borrow_mut();
            // The release of a double click that opened retyping
            if st.text_draft.is_some() {
                return;
            }
            let straight = g
                .current_event_state()
                .contains(gdk::ModifierType::SHIFT_MASK);
            // Jitter is judged in screen pixels: what is invisible at this scale goes
            let tolerance = SIMPLIFY_TOLERANCE_PX / view_transform(&st, &da).0;
            // The release point ends the gesture: the last motion event may lag behind it
            let (ix, iy) = screen_to_image(&st, &da, x, y);
            if st.zoom_drag {
                st.zoom_drag = false;
                st.rect.motion(ix, iy);
                // A Ctrl+click with a shaking hand is not an area to zoom into
                let scale = view_transform(&st, &da).0;
                let area = st
                    .rect
                    .release_bounds()
                    .filter(|&(_, _, w, h)| w.max(h) * scale >= MOVE_THRESHOLD_PX);
                drop(st);
                match area {
                    Some(area) => editor.zoom_to_area(area),
                    None => da.queue_draw(),
                }
                return;
            }
            if let Some((from, _)) = st.moving {
                st.moving = Some((from, (ix, iy)));
                // A click without a drag changes nothing
                let scale = view_transform(&st, &da).0;
                let dragged = (ix - from.0).hypot(iy - from.1) * scale >= MOVE_THRESHOLD_PX;
                if let Some((id, moved)) = st.live_mark().filter(|_| dragged) {
                    st.doc.change(id, Some(moved));
                }
                st.moving = None;
                drop(st);
                editor.sync();
                return;
            }
            match st.active_tool {
                ActiveTool::Brush => st.brush.motion(ix, iy, straight),
                ActiveTool::Rect | ActiveTool::Crop => st.rect.motion(ix, iy),
                ActiveTool::Text => {}
            }
            let (color, width) = (st.brush.color(), st.brush.width());
            match st.active_tool {
                ActiveTool::Brush => {
                    if let Some(stroke) = st.brush.release(tolerance) {
                        st.selected = Some(st.doc.add(AnnotationItem::Stroke(stroke)));
                    }
                }
                ActiveTool::Rect => {
                    if let Some(rect) = st.rect.release(color, width) {
                        st.selected = Some(st.doc.add(AnnotationItem::Rect(rect)));
                    }
                }
                ActiveTool::Crop => {
                    let cropped = st
                        .rect
                        .release_bounds()
                        .is_some_and(|(x, y, w, h)| st.doc.crop_to(x, y, w, h));
                    if cropped {
                        let tool = st.last_drawing_tool.name();
                        drop(st);
                        // The canvas resizes with the image — its scale changes too
                        editor.sync();
                        da.activate_action("win.tool", Some(&tool.to_variant()))
                            .ok();
                        return;
                    }
                }
                ActiveTool::Text => {
                    let (Some(entry), Some(popover)) =
                        (text_entry.upgrade(), text_popover.upgrade())
                    else {
                        return;
                    };
                    if !st.image_contains(ix, iy) {
                        return;
                    }
                    st.text_draft = Some(TextAnnotation {
                        x: ix,
                        y: iy,
                        text: String::new(),
                        color,
                        size: TextAnnotation::size_for_width(width),
                    });
                    drop(st);
                    // Delete goes to the entry while typing
                    editor.sync();
                    entry.set_text("");
                    popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                    popover.popup();
                    return;
                }
            }
            drop(st);
            editor.sync();
        });
    }

    // Typing: the canvas shows the text as it will be drawn
    {
        let (state, da) = (state.clone(), drawing_area.downgrade());
        text_entry.connect_changed(move |entry| {
            if let Some(draft) = state.borrow_mut().text_draft.as_mut() {
                draft.text = entry.text().to_string();
            }
            if let Some(da) = da.upgrade() {
                da.queue_draw();
            }
        });
    }
    {
        let text_popover = text_popover.downgrade();
        text_entry.connect_activate(move |_| {
            if let Some(popover) = text_popover.upgrade() {
                popover.popdown();
            }
        });
    }
    // Enter, Escape or a click elsewhere end typing; the typed text stays —
    // Undo removes it like any other mark
    {
        let editor = editor.clone();
        text_popover.connect_closed(move |_| {
            let mut st = editor.state.borrow_mut();
            let draft = st.text_draft.take();
            let typed = draft
                .filter(|d| !d.text.trim().is_empty())
                .map(AnnotationItem::Text);
            match (st.text_target.take(), typed) {
                // Retyped: emptied text goes away, unchanged text is not a new step
                (Some(id), typed) => {
                    let unchanged = matches!(
                        (st.doc.annotation(id), &typed),
                        (Some(AnnotationItem::Text(old)), Some(AnnotationItem::Text(new)))
                            if old.text == new.text
                    );
                    if !unchanged {
                        st.doc.change(id, typed);
                    }
                }
                (None, Some(typed)) => st.selected = Some(st.doc.add(typed)),
                (None, None) => {}
            }
            drop(st);
            editor.sync();
        });
    }

    // Forget a cancelled gesture (e.g. claimed by the system), otherwise
    // the unfinished stroke would stay on screen but never reach the file
    {
        let state = state.clone();
        let da = drawing_area.downgrade();
        press_gesture.connect_cancel(move |_g, _seq| {
            let mut st = state.borrow_mut();
            st.brush.cancel();
            st.rect.cancel();
            st.zoom_drag = false;
            st.moving = None;
            drop(st);
            if let Some(da) = da.upgrade() {
                da.queue_draw();
            }
        });
    }

    let motion = gtk::EventControllerMotion::new();
    {
        let state = state.clone();
        let da = drawing_area.downgrade();
        motion.connect_motion(move |ctrl, x, y| {
            let Some(da) = da.upgrade() else { return };
            state.borrow_mut().pointer = canvas_to_page(&da, x, y);
            let (ix, iy) = screen_to_image(&state.borrow(), &da, x, y);
            // Crosshair where a press starts drawing, the usual arrow on the background
            let st = state.borrow();
            let pad = SELECTION_PAD_PX / view_transform(&st, &da).0;
            let cursor = if st.moving.is_some() || st.grabs_live_mark(ix, iy, pad) {
                Some("move")
            } else {
                st.image_contains(ix, iy).then_some(match st.active_tool {
                    ActiveTool::Text => "text",
                    _ => "crosshair",
                })
            };
            drop(st);
            if da.cursor().and_then(|c| c.name()).as_deref() != cursor {
                da.set_cursor_from_name(cursor);
            }
            // Nothing to move without a pressed button — and nothing to redraw
            if !state.borrow().is_drawing() {
                return;
            }
            // Shift draws a straight line from the press point
            let straight = ctrl
                .current_event_state()
                .contains(gdk::ModifierType::SHIFT_MASK);
            let mut st = state.borrow_mut();
            if st.zoom_drag {
                st.rect.motion(ix, iy);
            } else if let Some((from, _)) = st.moving {
                st.moving = Some((from, (ix, iy)));
            } else {
                match st.active_tool {
                    ActiveTool::Brush => st.brush.motion(ix, iy, straight),
                    ActiveTool::Rect | ActiveTool::Crop => st.rect.motion(ix, iy),
                    ActiveTool::Text => {}
                }
            }
            drop(st);
            da.queue_draw();
        });
    }

    drawing_area.add_controller(press_gesture);
    drawing_area.add_controller(motion);

    // === Ctrl+wheel zooms around the pointer; without Ctrl the wheel scrolls ===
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
            let zoom = utils::next_zoom(editor.scale(), dy < 0.0);
            let pointer = editor.state.borrow().pointer;
            editor.zoom_at(zoom, pointer);
            glib::Propagation::Stop
        });
    }
    drawing_area.add_controller(wheel);

    // === Mouse Back / Forward buttons: undo / redo, as browsers go back and forward ===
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

    // === Tool: the tool buttons are bound to it, the choice applies to new marks ===
    let tool = gio::SimpleAction::new_stateful(
        "tool",
        Some(glib::VariantTy::STRING),
        &ActiveTool::Brush.name().to_variant(),
    );
    {
        let state = state.clone();
        tool.connect_change_state(move |action, value| {
            let Some(next) = value
                .and_then(|v| v.get::<String>())
                .and_then(|name| ActiveTool::from_name(&name))
            else {
                return;
            };
            let mut st = state.borrow_mut();
            // Switching mid-gesture would leave its points to another tool
            if st.is_drawing() {
                return;
            }
            if next != ActiveTool::Crop {
                st.last_drawing_tool = next;
            }
            st.active_tool = next;
            action.set_state(&next.name().to_variant());
        });
    }
    window.add_action(&tool);

    // === Window actions: undo/redo, copy, save, delete the live mark ===
    // `win.delete` shares its shortcut with the board's action of the same name
    let actions = [
        ("undo", Action::Undo),
        ("redo", Action::Redo),
        ("copy", Action::Copy),
        ("copy-and-close", Action::CopyAndClose),
        ("save", Action::Save),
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

    // === Fit / actual size: 1 image pixel per screen pixel for fine marks. The state
    // is "not fitting": at any other zoom it is on, and switching it off fits again ===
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

    // === Bottom bar ===
    let bottom_bar = build_bottom_bar(state.clone(), &board_btn, &copy_btn, &copy_close_btn);

    // === "Add to Board": the screenshot with the drawing goes to the board, the editor closes ===
    {
        let (state, app, window) = (state.clone(), app.clone(), window.downgrade());
        board_btn.connect_clicked(move |_| {
            let Some(window) = window.upgrade() else {
                return;
            };
            let surface = state.borrow().doc.render();
            match surface {
                Ok(surface) => {
                    crate::board::add_to_board(&app, surface);
                    window.close();
                }
                Err(e) => eprintln!("Failed to render: {e}"),
            }
        });
    }

    // === Autosave on close ===
    // If saving fails the window stays open, otherwise the drawing would be lost silently
    {
        let editor = editor.clone();
        window.connect_close_request(move |win| {
            editor.finish_text();
            if !editor.state.borrow().doc.is_dirty() {
                return glib::Propagation::Proceed;
            }
            match editor.save() {
                Ok(()) => glib::Propagation::Proceed,
                Err(e) => {
                    confirm_close_unsaved(win, &editor.state, &e);
                    glib::Propagation::Stop
                }
            }
        });
    }

    // === Assemble window ===
    let toolbar_view = libadwaita::ToolbarView::builder()
        .bottom_bar_style(libadwaita::ToolbarStyle::Raised)
        .build();
    toolbar_view.add_top_bar(&header);
    toolbar_view.add_bottom_bar(&bottom_bar);
    toolbar_view.set_content(Some(&scroller));
    toasts.set_child(Some(&toolbar_view));

    window.set_content(Some(&toasts));
    editor.sync();
    window.present();

    if options.copy_on_open {
        let st = state.borrow();
        if let Err(e) = copy_surface_to_clipboard(st.doc.image(), &window.clipboard()) {
            eprintln!("Failed to copy image on open: {e}");
        }
    }
    Ok(())
}

/// Saving on close failed: keep the window or close it, discarding the drawing.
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

fn confirm_close_unsaved(
    window: &libadwaita::ApplicationWindow,
    state: &Rc<RefCell<EditorState>>,
    error: &str,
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
    text_popover: glib::WeakRef<gtk::Popover>,
    scroller: glib::WeakRef<gtk::ScrolledWindow>,
    // Successful copies so far: only the latest one's timer restores the label
    copies: Rc<std::cell::Cell<u32>>,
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
            Action::ZoomIn | Action::ZoomOut => {
                // set_zoom brings the window in line itself
                let zoom = utils::next_zoom(self.scale(), matches!(action, Action::ZoomIn));
                self.set_zoom(Some(zoom), None);
                return;
            }
            Action::Delete => {
                let mut st = self.state.borrow_mut();
                if st.is_drawing() {
                    return;
                }
                if let Some(id) = st.selected.take() {
                    st.doc.change(id, None);
                }
            }
            Action::Save => match self.save() {
                Ok(()) => self.toast("Saved"),
                Err(e) => self.toast(&format!("Couldn't save: {e}")),
            },
            Action::SendToTelegram(app) => {
                if let Err(e) = self.send_to_telegram(&app) {
                    self.toast(&format!("Couldn't send to Telegram: {e}"));
                }
            }
        }
        self.sync();
    }

    /// Copies the screenshot with the drawing; false if it couldn't, with a toast.
    fn copy(&self) -> bool {
        let copied = self
            .state
            .borrow()
            .doc
            .render()
            .map_err(|e| e.to_string())
            .and_then(|surface| {
                let window = self.window.upgrade().ok_or("window closed")?;
                copy_surface_to_clipboard(&surface, &window.clipboard()).map_err(|e| e.to_string())
            });
        match copied {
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

    /// Saves the screenshot with the drawing to its file.
    fn save(&self) -> Result<(), String> {
        self.finish_text();
        let mut st = self.state.borrow_mut();
        // An unfinished stroke would not reach the file
        if st.is_drawing() {
            return Err("release the mouse button first".to_string());
        }
        let surface = st.doc.render().map_err(|e| e.to_string())?;
        utils::save_png(&surface, &st.file_path).map_err(|e| e.to_string())?;
        st.doc.mark_clean();
        Ok(())
    }

    /// Opens Telegram's chat picker with the screenshot file. Telegram reads the file
    /// itself, so the drawing is saved into it first.
    fn send_to_telegram(&self, app: &gio::DesktopAppInfo) -> Result<(), String> {
        self.finish_text();
        if self.state.borrow().doc.is_dirty() {
            self.save()?;
        }
        let file = gio::File::for_path(&self.state.borrow().file_path);
        // A launch with only local files is a "send files" launch for Telegram; the
        // display's context hands it the activation token so its window gets focus
        let window = self.window.upgrade().ok_or("window closed")?;
        app.launch(
            &[file],
            Some(&WidgetExt::display(&window).app_launch_context()),
        )
        .map_err(|e| e.to_string())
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
        // Delete belongs to the entry while text is typed
        let can_delete = st.text_draft.is_none() && st.live_mark().is_some();
        for (name, enabled) in [
            ("undo", st.doc.can_undo()),
            ("redo", st.doc.can_redo()),
            ("delete", can_delete),
        ] {
            if let Some(action) = window
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            {
                action.set_enabled(enabled);
            }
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
            .map_or(1.0, |da| view_transform(&self.state.borrow(), &da).0)
    }

    /// Zooms so that the area (image coordinates) fills the window, centered.
    fn zoom_to_area(&self, (x, y, w, h): (f64, f64, f64, f64)) {
        let Some(scroller) = self.scroller.upgrade() else {
            return;
        };
        let (page_w, page_h) = (
            scroller.hadjustment().page_size(),
            scroller.vadjustment().page_size(),
        );
        let zoom = utils::zoom_for_area(w, h, page_w, page_h);
        let middle = (page_w / 2.0, page_h / 2.0);
        self.set_zoom(Some(zoom), Some(((x + w / 2.0, y + h / 2.0), middle)));
    }

    /// Zooms keeping the image point under a point of the visible page where it is.
    fn zoom_at(&self, zoom: f64, (x, y): (f64, f64)) {
        let (Some(da), Some(scroller)) = (self.da.upgrade(), self.scroller.upgrade()) else {
            return;
        };
        let (hadj, vadj) = (scroller.hadjustment(), scroller.vadjustment());
        let point = screen_to_image(
            &self.state.borrow(),
            &da,
            x + hadj.value(),
            y + vadj.value(),
        );
        self.set_zoom(Some(zoom), Some((point, (x, y))));
    }

    /// Sets the zoom (None — fit the window) and puts an image point at a point of
    /// the visible page: `focus` = (image point, page point). By default the image
    /// point now in the middle of the window stays there.
    fn set_zoom(&self, zoom: Option<f64>, focus: Option<((f64, f64), (f64, f64))>) {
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
        let ((cx, cy), (px, py)) = focus.unwrap_or_else(|| {
            let middle = (page_w / 2.0, page_h / 2.0);
            let point = screen_to_image(&st, &da, hadj.value() + middle.0, vadj.value() + middle.1);
            (point, middle)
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
                    utils::scroll_for_anchor(position, zoom, size as f64, page, on_page);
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
        btn.set_label("Copied");
        let copy = self.copies.get() + 1;
        self.copies.set(copy);
        let (btn, copies) = (btn.downgrade(), self.copies.clone());
        glib::timeout_add_local_once(COPIED_FEEDBACK, move || {
            if let (Some(btn), true) = (btn.upgrade(), copies.get() == copy) {
                btn.set_label("Copy");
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
    let (x, y, w, h) = item.bounds();
    let pad = SELECTION_PAD_PX / scale;
    draw_dashed_frame(cr, (x - pad, y - pad, w + 2.0 * pad, h + 2.0 * pad), scale);
}

/// A 1px dashed rectangle (x, y, w, h) at any scale. Light and dark dashes
/// alternate so the frame shows on any screenshot.
fn draw_dashed_frame(cr: &cairo::Context, (x, y, w, h): (f64, f64, f64, f64), scale: f64) {
    let px = 1.0 / scale;
    cr.save().ok();
    cr.rectangle(x, y, w, h);
    cr.set_line_width(px);
    for (shade, offset) in [(0.0, 0.0), (1.0, 4.0)] {
        cr.set_source_rgb(shade, shade, shade);
        cr.set_dash(&[4.0 * px, 4.0 * px], offset * px);
        let _ = cr.stroke_preserve();
    }
    cr.new_path();
    cr.restore().ok();
}

/// Scale and offset of the image on the canvas: the set zoom or fitting the window.
/// Counted from the visible page, not the canvas allocation: right after a zoom
/// change the canvas still has its old size until the next layout.
fn view_transform(state: &EditorState, da: &gtk::DrawingArea) -> (f64, f64, f64) {
    let crop = state.doc.crop();
    let (w, h) = (crop.width as f64, crop.height as f64);
    // The canvas sits in a viewport the size of the visible page
    let page = da.parent().unwrap_or_else(|| da.clone().upcast());
    let (page_w, page_h) = (page.width() as f64, page.height() as f64);
    match state.zoom {
        Some(zoom) => utils::zoom_transform(w, h, zoom, page_w, page_h),
        None => utils::fit_transform(w, h, page_w, page_h),
    }
}

/// Canvas point → point of the visible page.
fn canvas_to_page(da: &gtk::DrawingArea, x: f64, y: f64) -> (f64, f64) {
    da.parent()
        .and_then(|page| da.compute_point(&page, &gtk::graphene::Point::new(x as f32, y as f32)))
        .map_or((x, y), |p| (p.x() as f64, p.y() as f64))
}

/// Canvas point → coordinates of the original image (annotations live in them).
fn screen_to_image(state: &EditorState, da: &gtk::DrawingArea, x: f64, y: f64) -> (f64, f64) {
    let (scale, offset_x, offset_y) = view_transform(state, da);
    let crop = state.doc.crop();
    (
        (x - offset_x) / scale + crop.x as f64,
        (y - offset_y) / scale + crop.y as f64,
    )
}

/// Copies surface pixels into a texture without PNG encoding. Cairo ARGB32
/// on little-endian is exactly B8G8R8A8 premultiplied, RGB24 (PNG without alpha) is
/// B8G8R8X8; the reverse conversion is `board::texture_to_surface`.
fn surface_to_texture(surface: &cairo::ImageSurface) -> Result<gdk::Texture, cairo::BorrowError> {
    let format = match surface.format() {
        cairo::Format::Rgb24 => gdk::MemoryFormat::B8g8r8x8,
        _ => gdk::MemoryFormat::B8g8r8a8Premultiplied,
    };
    let mut texture = None;
    surface.with_data(|data| {
        texture = Some(gdk::MemoryTexture::new(
            surface.width(),
            surface.height(),
            format,
            &glib::Bytes::from(data),
            surface.stride() as usize,
        ));
    })?;
    Ok(texture
        .expect("with_data calls the closure on success")
        .upcast())
}

fn copy_surface_to_clipboard(
    surface: &cairo::ImageSurface,
    clipboard: &gdk::Clipboard,
) -> Result<(), cairo::BorrowError> {
    let texture = surface_to_texture(surface)?;
    clipboard.set_texture(&texture);
    hold_while_clipboard_is_ours(clipboard);
    Ok(())
}

thread_local! {
    // The hold of the app while the clipboard holds its copy, and the handler that
    // ends it; one for all copies — they end together when another app copies
    static CLIPBOARD_HOLD: RefCell<Option<(gio::ApplicationHoldGuard, glib::SignalHandlerId)>> =
        const { RefCell::new(None) };
}

/// On Wayland the copied screenshot lives in this process: closing the last window
/// would quit it and empty the clipboard. The app stays up without windows until
/// another app takes the clipboard.
fn hold_while_clipboard_is_ours(clipboard: &gdk::Clipboard) {
    if CLIPBOARD_HOLD.with_borrow(Option::is_some) {
        return;
    }
    let Some(app) = gio::Application::default() else {
        return;
    };
    let handler = clipboard.connect_changed(|clipboard| {
        if clipboard.is_local() {
            return;
        }
        if let Some((_hold, handler)) = CLIPBOARD_HOLD.take() {
            clipboard.disconnect(handler);
        }
    });
    CLIPBOARD_HOLD.set(Some((app.hold(), handler)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_to_texture_preserves_dimensions_and_pixels() {
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 17, 23).unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        cr.set_source_rgba(1.0, 0.0, 0.0, 0.5);
        cr.paint().unwrap();
        // Last row in another color — checks the stride
        cr.set_operator(cairo::Operator::Source);
        cr.set_source_rgb(0.0, 0.0, 1.0);
        cr.rectangle(0.0, 22.0, 17.0, 1.0);
        cr.fill().unwrap();
        drop(cr);

        let texture = surface_to_texture(&surface).unwrap();

        assert_eq!(texture.width(), 17);
        assert_eq!(texture.height(), 23);
        // Default download is B8G8R8A8 premultiplied: semi-transparent red
        let mut pixels = vec![0u8; 17 * 23 * 4];
        texture.download(&mut pixels, 17 * 4);
        assert_eq!(&pixels[0..4], &[0, 0, 128, 128]);
        let last_row = 22 * 17 * 4;
        assert_eq!(&pixels[last_row..last_row + 4], &[255, 0, 0, 255]);
    }

    #[test]
    fn surface_to_texture_treats_rgb24_as_opaque() {
        let surface = cairo::ImageSurface::create(cairo::Format::Rgb24, 2, 2).unwrap();
        let texture = surface_to_texture(&surface).unwrap();
        let mut pixels = vec![0u8; 2 * 2 * 4];
        texture.download(&mut pixels, 2 * 4);
        assert_eq!(&pixels[0..4], &[0, 0, 0, 255]);
    }
}
