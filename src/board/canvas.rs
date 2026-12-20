//! Board canvas widget: draws the model, selects and drags pieces.
use gtk4 as gtk;
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::model::Collage;
use super::render::{self, MARGIN};
use crate::view::{fit_transform, View, CANVAS_BG};
// Outline of the selected fragment
const SELECTION_RGB: (f64, f64, f64) = (0.21, 0.52, 0.89);
// Snap radius in screen pixels
const SNAP_RADIUS_PX: f64 = 8.0;
// Margin around the "paper" in the window, screen pixels
const VIEW_PADDING_PX: f64 = 24.0;

/// Dragging. The projection is frozen for the gesture — otherwise the bounding box
/// changes under the cursor and the fragment "drifts".
#[derive(Clone, Copy)]
struct Drag {
    view: View,
    grab_dx: f64,
    grab_dy: f64,
}

/// Collage-to-screen placement: the paper with its margins fitted into the window,
/// with padding around it.
fn compute_view(collage: &Collage, w: f64, h: f64) -> Option<View> {
    let b = collage.bounds()?;
    let pad = VIEW_PADDING_PX;
    let fit = fit_transform(
        b.w + 2.0 * MARGIN,
        b.h + 2.0 * MARGIN,
        (w - 2.0 * pad).max(1.0),
        (h - 2.0 * pad).max(1.0),
    );
    Some(View {
        scale: fit.scale,
        offset: (fit.offset.0 + pad, fit.offset.1 + pad),
        origin: (b.x - MARGIN, b.y - MARGIN),
    })
}

/// What the window does when the pieces or the selection change.
type Changed = Box<dyn Fn(&Canvas)>;

pub struct Canvas {
    pub widget: gtk::Stack,
    area: gtk::DrawingArea,
    collage: RefCell<Collage>,
    drag: Cell<Option<Drag>>,
    // Told about every change of the pieces or the selection
    changed: RefCell<Option<Changed>>,
}

impl Canvas {
    pub fn new() -> Rc<Self> {
        let area = gtk::DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .build();
        let empty = libadwaita::StatusPage::builder()
            .icon_name("screen-snipper-board-symbolic")
            .title("Board Is Empty")
            .description(
                "Click “Add to Board” in a screenshot window or paste an image with Ctrl+V",
            )
            .build();
        let widget = gtk::Stack::builder().vexpand(true).build();
        widget.add_named(&empty, Some("empty"));
        widget.add_named(&area, Some("canvas"));

        let canvas = Rc::new(Self {
            widget,
            area,
            collage: RefCell::new(Collage::default()),
            drag: Cell::new(None),
            changed: RefCell::new(None),
        });
        canvas.connect_handlers();
        canvas.refresh();
        canvas
    }

    fn connect_handlers(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.area.set_draw_func(move |_, cr, w, h| {
            if let Some(c) = weak.upgrade() {
                c.draw(cr, w as f64, h as f64);
            }
        });

        let drag = gtk::GestureDrag::new();
        let weak = Rc::downgrade(self);
        drag.connect_drag_begin(move |_, x, y| {
            if let Some(c) = weak.upgrade() {
                c.drag_begin(x, y);
            }
        });
        let weak = Rc::downgrade(self);
        drag.connect_drag_update(move |g, dx, dy| {
            if let (Some(c), Some((sx, sy))) = (weak.upgrade(), g.start_point()) {
                c.drag_update(sx + dx, sy + dy);
            }
        });
        let weak = Rc::downgrade(self);
        drag.connect_drag_end(move |_, _, _| {
            if let Some(c) = weak.upgrade() {
                c.drag.set(None);
                c.area.queue_draw();
            }
        });
        self.area.add_controller(drag);
    }

    fn draw(&self, cr: &cairo::Context, w: f64, h: f64) {
        cr.set_source_rgb(CANVAS_BG.0, CANVAS_BG.1, CANVAS_BG.2);
        let _ = cr.paint();
        let collage = self.collage.borrow();
        let Some(view) = self
            .drag
            .get()
            .map(|d| d.view)
            .or_else(|| compute_view(&collage, w, h))
        else {
            return;
        };

        cr.save().ok();
        cr.translate(view.offset.0, view.offset.1);
        cr.scale(view.scale, view.scale);
        cr.translate(-view.origin.0, -view.origin.1);

        // White "paper" — exactly what ends up in the final file
        if let Some(b) = collage.bounds() {
            cr.set_source_rgb(1.0, 1.0, 1.0);
            cr.rectangle(
                b.x - MARGIN,
                b.y - MARGIN,
                b.w + 2.0 * MARGIN,
                b.h + 2.0 * MARGIN,
            );
            let _ = cr.fill();
        }
        if let Err(e) = render::paint_fragments(cr, &collage) {
            eprintln!("Failed to draw collage: {e}");
        }
        if let Some(r) = collage.selected().map(|i| collage.fragments()[i].rect()) {
            cr.set_source_rgb(SELECTION_RGB.0, SELECTION_RGB.1, SELECTION_RGB.2);
            cr.set_line_width(2.0 / view.scale);
            cr.rectangle(r.x, r.y, r.w, r.h);
            let _ = cr.stroke();
        }
        cr.restore().ok();
    }

    fn drag_begin(&self, x: f64, y: f64) {
        let Some(view) = compute_view(
            &self.collage.borrow(),
            self.area.width() as f64,
            self.area.height() as f64,
        ) else {
            return;
        };
        let (cx, cy) = view.to_content((x, y));
        let mut collage = self.collage.borrow_mut();
        let hit = collage.hit_test(cx, cy);
        // select raises the piece to the top — take the index after it
        collage.select(hit);
        self.drag.set(collage.selected().map(|i| {
            let f = &collage.fragments()[i];
            Drag {
                view,
                grab_dx: f.x - cx,
                grab_dy: f.y - cy,
            }
        }));
        drop(collage);
        self.refresh();
    }

    fn drag_update(&self, x: f64, y: f64) {
        let Some(d) = self.drag.get() else { return };
        let (cx, cy) = d.view.to_content((x, y));
        self.collage.borrow_mut().move_selected(
            cx + d.grab_dx,
            cy + d.grab_dy,
            SNAP_RADIUS_PX / d.view.scale,
        );
        self.area.queue_draw();
    }

    /// Syncs the page (empty/canvas) and redraw with the model, and tells the window.
    fn refresh(&self) {
        self.widget
            .set_visible_child_name(if self.is_empty() { "empty" } else { "canvas" });
        self.area.queue_draw();
        if let Some(changed) = &*self.changed.borrow() {
            changed(self);
        }
    }

    /// Calls `f` now and after every change of the pieces or the selection.
    pub fn connect_changed(&self, f: impl Fn(&Canvas) + 'static) {
        f(self);
        self.changed.replace(Some(Box::new(f)));
    }

    // Pasting and removing change the selection — a gesture in progress loses its meaning
    pub fn add_fragment(&self, surface: cairo::ImageSurface) {
        self.drag.set(None);
        self.collage.borrow_mut().add(surface);
        self.refresh();
    }

    pub fn remove_selected(&self) {
        self.drag.set(None);
        self.collage.borrow_mut().remove_selected();
        self.refresh();
    }

    pub fn is_empty(&self) -> bool {
        self.collage.borrow().is_empty()
    }

    pub fn has_selection(&self) -> bool {
        self.collage.borrow().selected().is_some()
    }

    pub fn render(&self) -> Result<cairo::ImageSurface, cairo::Error> {
        render::render(&self.collage.borrow())
    }

    pub fn clear(&self) {
        self.collage.borrow_mut().clear();
        self.drag.set(None);
        self.refresh();
    }
}
