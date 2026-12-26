//! Editor state without widgets: the document, the tool settings and what the pointer
//! and the text entry are in the middle of. The window turns events into calls and
//! applies the returned `Effect`.
use std::path::PathBuf;

use super::document::Document;
use crate::geometry::{Point, Rect};
use crate::tools::{AnnotationItem, Brush, Stroke, TextAnnotation};

// A smaller area is a click without a drag or a flat line, image pixels
const MIN_AREA_SIZE: f64 = 2.0;
// Jitter tolerance of a finished brush stroke, screen pixels
const SIMPLIFY_TOLERANCE_PX: f64 = 4.0;
// Margin of the selection frame around a mark and reach of a press that grabs the
// mark by its line, screen pixels
pub(super) const SELECTION_PAD_PX: f64 = 6.0;
// A shorter drag of the live mark is the hand shaking during a click, not a move
const MOVE_THRESHOLD_PX: f64 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ActiveTool {
    Brush,
    Rect,
    Crop,
    Text,
}

impl ActiveTool {
    /// Target of the `win.tool` action: the tool buttons switch tools through it.
    pub(super) fn name(self) -> &'static str {
        match self {
            ActiveTool::Brush => "brush",
            ActiveTool::Rect => "rect",
            ActiveTool::Crop => "crop",
            ActiveTool::Text => "text",
        }
    }

    pub(super) fn from_name(name: &str) -> Option<Self> {
        [Self::Brush, Self::Rect, Self::Crop, Self::Text]
            .into_iter()
            .find(|tool| tool.name() == name)
    }
}

/// What the pointer or the text entry is in the middle of, one thing at a time.
pub(super) enum Gesture {
    Idle,
    /// The button is down with the brush
    Stroke(Stroke),
    /// The button is down with the rectangle or crop tool
    Area {
        from: Point,
        to: Point,
    },
    /// Ctrl+drag over an area to zoom into, whatever the tool
    ZoomArea {
        from: Point,
        to: Point,
    },
    /// Drag of the live mark: press point and current point, image coordinates
    Moving {
        from: Point,
        to: Point,
    },
    /// Text being typed: shown on the canvas, added to the document when typing ends.
    /// `target` is the text being retyped (its id): the draft replaces it
    Typing {
        draft: TextAnnotation,
        target: Option<usize>,
    },
}

/// What the window does after an event changed the state.
#[derive(Debug, PartialEq)]
pub(super) enum Effect {
    None,
    /// Only the canvas changed
    Redraw,
    /// The document or the live mark changed: the whole window follows
    Sync,
    /// Typing starts: the entry opens at the pointer with this text
    EditText(String),
    /// Zoom into the area, image coordinates
    ZoomTo(Rect),
    /// The image was cropped: back to this drawing tool
    Cropped(ActiveTool),
}

pub(super) struct EditorState {
    pub(super) doc: Document,
    pub(super) file_path: PathBuf,
    pub(super) active_tool: ActiveTool,
    // The drawing tool to return to after a crop: cropping is a one-off step
    last_drawing_tool: ActiveTool,
    pub(super) brush: Brush,
    pub(super) gesture: Gesture,
    // The mark added last stays live until another one is started: it can be removed,
    // a rectangle or text also moved, text also retyped
    selected: Option<usize>,
    // Set zoom; None — the image fits the window
    pub(super) zoom: Option<f64>,
    // Pointer over the canvas as a point of the visible page: unlike canvas
    // coordinates it stays put while a zoom moves the canvas under a still pointer
    pub(super) pointer: Point,
}

impl EditorState {
    pub(super) fn new(doc: Document, file_path: PathBuf, brush: Brush) -> Self {
        Self {
            doc,
            file_path,
            active_tool: ActiveTool::Brush,
            last_drawing_tool: ActiveTool::Brush,
            brush,
            gesture: Gesture::Idle,
            selected: None,
            zoom: None,
            pointer: (0.0, 0.0),
        }
    }

    /// The point (image coordinates) lies on the image, not on the canvas around it.
    fn image_contains(&self, at: Point) -> bool {
        self.doc.crop().contains(at.0, at.1)
    }

    /// A drawing gesture is in progress: the button is pressed on the canvas.
    pub(super) fn is_drawing(&self) -> bool {
        matches!(
            self.gesture,
            Gesture::Stroke(_)
                | Gesture::Area { .. }
                | Gesture::ZoomArea { .. }
                | Gesture::Moving { .. }
        )
    }

    /// The live mark as it looks now, the drag included; None once it was removed or undone.
    pub(super) fn live_mark(&self) -> Option<(usize, AnnotationItem)> {
        let id = self.selected?;
        let item = self.doc.annotation(id)?;
        Some(match self.gesture {
            Gesture::Moving { from, to } => (id, item.translated(to.0 - from.0, to.1 - from.1)),
            _ => (id, item.clone()),
        })
    }

    /// The mark the canvas draws itself, in its new form, while it is retyped or moved.
    pub(super) fn hidden_mark(&self) -> Option<usize> {
        match self.gesture {
            Gesture::Typing { target, .. } => target,
            Gesture::Moving { .. } => self.selected,
            _ => None,
        }
    }

    /// A press at the point grabs the live mark (`AnnotationItem::hits`).
    /// A crop starts anywhere — marks are often right where the crop begins.
    fn grabs_live_mark(&self, at: Point, pad: f64) -> bool {
        self.active_tool != ActiveTool::Crop
            && self
                .live_mark()
                .is_some_and(|(_, item)| item.hits(at.0, at.1, pad))
    }

    /// Cursor over the point: "move" where a press grabs the live mark, a crosshair
    /// (a text cursor) where it starts a mark, None — the usual arrow on the background.
    /// `scale` — screen pixels per image pixel.
    pub(super) fn cursor(&self, at: Point, scale: f64) -> Option<&'static str> {
        if matches!(self.gesture, Gesture::Moving { .. })
            || self.grabs_live_mark(at, SELECTION_PAD_PX / scale)
        {
            Some("move")
        } else {
            self.image_contains(at).then_some(match self.active_tool {
                ActiveTool::Text => "text",
                _ => "crosshair",
            })
        }
    }

    /// The button goes down at the point (image coordinates).
    pub(super) fn press(
        &mut self,
        at: Point,
        scale: f64,
        zoom_area: bool,
        double_click: bool,
    ) -> Effect {
        // The entry has the input while text is typed
        if matches!(self.gesture, Gesture::Typing { .. }) {
            return Effect::None;
        }
        if zoom_area {
            self.gesture = Gesture::ZoomArea { from: at, to: at };
            return Effect::None;
        }
        // On the live mark a press moves it, a double click on text retypes it
        if self.grabs_live_mark(at, SELECTION_PAD_PX / scale) {
            return match self.live_mark() {
                Some((id, AnnotationItem::Text(text))) if double_click => {
                    let typed = text.text.clone();
                    self.gesture = Gesture::Typing {
                        draft: text,
                        target: Some(id),
                    };
                    Effect::EditText(typed)
                }
                _ => {
                    self.gesture = Gesture::Moving { from: at, to: at };
                    Effect::None
                }
            };
        }
        // Starting anything else leaves the live mark where it is
        self.selected = None;
        // A press on the background around the image would add an invisible
        // annotation and drop the redo history
        if self.image_contains(at) {
            match self.active_tool {
                ActiveTool::Brush => {
                    self.gesture = Gesture::Stroke(self.brush.stroke(at));
                }
                ActiveTool::Rect | ActiveTool::Crop => {
                    self.gesture = Gesture::Area { from: at, to: at };
                }
                // The text starts where the button is released
                ActiveTool::Text => {}
            }
        }
        Effect::Redraw
    }

    /// The pointer moves to the point; false — no gesture follows it, nothing to redraw.
    /// `straight` — the brush draws a line from the press point (Shift).
    pub(super) fn drag(&mut self, at: Point, straight: bool) -> bool {
        match &mut self.gesture {
            Gesture::Idle | Gesture::Typing { .. } => return false,
            Gesture::Area { to, .. }
            | Gesture::ZoomArea { to, .. }
            | Gesture::Moving { to, .. } => *to = at,
            Gesture::Stroke(stroke) => stroke.extend_to(at, straight),
        }
        true
    }

    /// The button goes up at the point, which ends the gesture: the last motion
    /// event may lag behind it.
    pub(super) fn release(&mut self, at: Point, scale: f64, straight: bool) -> Effect {
        match std::mem::replace(&mut self.gesture, Gesture::Idle) {
            // The release of the double click that opened retyping
            typing @ Gesture::Typing { .. } => {
                self.gesture = typing;
                Effect::None
            }
            Gesture::ZoomArea { from, .. } => {
                // A Ctrl+click with a shaking hand is not an area to zoom into
                let area = dragged_area(from, at)
                    .filter(|area| area.w.max(area.h) * scale >= MOVE_THRESHOLD_PX);
                area.map_or(Effect::Redraw, Effect::ZoomTo)
            }
            Gesture::Moving { from, .. } => {
                self.gesture = Gesture::Moving { from, to: at };
                let moved = self.live_mark();
                self.gesture = Gesture::Idle;
                // A click without a drag changes nothing
                let dragged = (at.0 - from.0).hypot(at.1 - from.1) * scale >= MOVE_THRESHOLD_PX;
                if let Some((id, moved)) = moved.filter(|_| dragged) {
                    self.doc.change(id, Some(moved));
                }
                Effect::Sync
            }
            Gesture::Stroke(mut stroke) => {
                stroke.extend_to(at, straight);
                // Jitter is judged in screen pixels: what is invisible at this scale goes
                stroke.finish(SIMPLIFY_TOLERANCE_PX / scale);
                self.selected = Some(self.doc.add(AnnotationItem::Stroke(stroke)));
                Effect::Sync
            }
            Gesture::Area { from, .. } => {
                let area = dragged_area(from, at);
                if self.active_tool == ActiveTool::Crop {
                    if area.is_some_and(|area| self.doc.crop_to(area)) {
                        return Effect::Cropped(self.last_drawing_tool);
                    }
                } else if let Some(area) = area {
                    let rect = AnnotationItem::Rect(self.brush.outline(area));
                    self.selected = Some(self.doc.add(rect));
                }
                Effect::Sync
            }
            // The text starts where the button is released
            Gesture::Idle if self.active_tool == ActiveTool::Text => {
                if !self.image_contains(at) {
                    return Effect::None;
                }
                self.gesture = Gesture::Typing {
                    draft: TextAnnotation {
                        x: at.0,
                        y: at.1,
                        text: String::new(),
                        color: self.brush.color,
                        size: TextAnnotation::size_for_width(self.brush.width),
                    },
                    target: None,
                };
                Effect::EditText(String::new())
            }
            Gesture::Idle => Effect::Sync,
        }
    }

    /// Forgets a cancelled gesture (e.g. claimed by the system), otherwise the
    /// unfinished stroke would stay on screen but never reach the file. Typed text stays.
    pub(super) fn cancel(&mut self) {
        if self.is_drawing() {
            self.gesture = Gesture::Idle;
        }
    }

    /// The entry's text changed: the draft on the canvas follows it.
    pub(super) fn set_typed_text(&mut self, text: &str) {
        if let Gesture::Typing { draft, .. } = &mut self.gesture {
            draft.text = text.to_string();
        }
    }

    /// Typing ended: the typed text becomes a step of the history, so Undo removes it
    /// like any other mark.
    pub(super) fn commit_text(&mut self) {
        let (draft, target) = match std::mem::replace(&mut self.gesture, Gesture::Idle) {
            Gesture::Typing { draft, target } => (draft, target),
            other => {
                self.gesture = other;
                return;
            }
        };
        let typed = Some(draft)
            .filter(|d| !d.text.trim().is_empty())
            .map(AnnotationItem::Text);
        match (target, typed) {
            // Retyped: emptied text goes away, unchanged text is not a new step
            (Some(id), typed) => {
                let unchanged = matches!(
                    (self.doc.annotation(id), &typed),
                    (Some(AnnotationItem::Text(old)), Some(AnnotationItem::Text(new)))
                        if old.text == new.text
                );
                if !unchanged {
                    self.doc.change(id, typed);
                }
            }
            (None, Some(typed)) => self.selected = Some(self.doc.add(typed)),
            (None, None) => {}
        }
    }

    /// Switches the tool for new marks; false mid-gesture — switching would leave
    /// its points to another tool.
    pub(super) fn set_tool(&mut self, tool: ActiveTool) -> bool {
        if self.is_drawing() {
            return false;
        }
        if tool != ActiveTool::Crop {
            self.last_drawing_tool = tool;
        }
        self.active_tool = tool;
        true
    }

    /// There is a live mark to remove; while text is typed Delete belongs to the entry.
    pub(super) fn can_delete(&self) -> bool {
        !matches!(self.gesture, Gesture::Typing { .. }) && self.live_mark().is_some()
    }

    /// Removes the live mark.
    pub(super) fn delete_selected(&mut self) {
        if let Some(id) = self.selected.take() {
            self.doc.change(id, None);
        }
    }
}

/// The dragged area; None for a click without a drag or a flat line.
fn dragged_area(from: Point, to: Point) -> Option<Rect> {
    Some(Rect::from_corners(from, to)).filter(|a| a.w >= MIN_AREA_SIZE && a.h >= MIN_AREA_SIZE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;

    /// A 100×80 image with the brush tool, at 1:1.
    fn state() -> EditorState {
        let image = cairo::ImageSurface::create(cairo::Format::ARgb32, 100, 80).unwrap();
        EditorState::new(
            Document::new(image),
            PathBuf::from("/x/a.png"),
            Brush {
                color: Color::new(1.0, 0.0, 0.0, 1.0),
                width: 2.0,
            },
        )
    }

    /// Press, move and release with the current tool.
    fn drag(st: &mut EditorState, from: Point, to: Point) -> Effect {
        st.press(from, 1.0, false, false);
        st.drag(to, false);
        st.release(to, 1.0, false)
    }

    /// Clicks with the text tool and types into the entry.
    fn type_text(st: &mut EditorState, at: Point, text: &str) {
        st.set_tool(ActiveTool::Text);
        drag(st, at, at);
        st.set_typed_text(text);
        st.commit_text();
    }

    fn live_text(st: &EditorState) -> Option<String> {
        match st.live_mark() {
            Some((_, AnnotationItem::Text(t))) => Some(t.text),
            _ => None,
        }
    }

    #[test]
    fn test_brush_gesture_adds_a_live_stroke() {
        let mut st = state();
        assert_eq!(st.press((10.0, 10.0), 1.0, false, false), Effect::Redraw);
        assert!(st.is_drawing());
        assert!(st.drag((40.0, 30.0), false));
        // The release point ends the stroke
        assert_eq!(st.release((60.0, 50.0), 1.0, false), Effect::Sync);
        assert!(!st.is_drawing());
        assert!(matches!(
            st.live_mark(),
            Some((0, AnnotationItem::Stroke(s))) if s.points.last() == Some(&(60.0, 50.0))
        ));
    }

    fn live_stroke(st: &EditorState) -> Stroke {
        match st.live_mark() {
            Some((_, AnnotationItem::Stroke(stroke))) => stroke,
            _ => panic!("the live mark is not a stroke"),
        }
    }

    #[test]
    fn test_finished_stroke_loses_jitter_and_keeps_the_brush() {
        let mut st = state();
        st.brush.color = Color::new(0.0, 1.0, 0.0, 1.0);
        st.brush.width = 5.0;
        st.press((10.0, 20.0), 1.0, false, false);
        st.drag((30.0, 40.0), false);
        st.release((50.0, 60.0), 1.0, false);
        let stroke = live_stroke(&st);
        // The middle point lies on the line
        assert_eq!(stroke.points, [(10.0, 20.0), (50.0, 60.0)]);
        assert!(stroke.smooth);
        assert_eq!((stroke.color, stroke.width), (st.brush.color, 5.0));
    }

    #[test]
    fn test_straight_stroke_keeps_only_its_ends() {
        let mut st = state();
        st.press((0.0, 0.0), 1.0, false, false);
        st.drag((5.0, 29.0), false);
        st.drag((10.0, 3.0), true);
        st.release((60.0, 4.0), 1.0, true);
        assert_eq!(live_stroke(&st).points, [(0.0, 0.0), (60.0, 4.0)]);
    }

    #[test]
    fn test_click_leaves_a_dot_but_no_rectangle() {
        let mut st = state();
        drag(&mut st, (10.0, 20.0), (10.0, 20.0));
        assert_eq!(live_stroke(&st).points.first(), Some(&(10.0, 20.0)));
        st.set_tool(ActiveTool::Rect);
        drag(&mut st, (10.0, 20.0), (10.0, 20.0));
        assert!(st.live_mark().is_none());
        // Neither does a flat line
        drag(&mut st, (10.0, 20.0), (90.0, 20.5));
        assert!(st.live_mark().is_none());
    }

    #[test]
    fn test_press_on_the_background_starts_nothing() {
        let mut st = state();
        drag(&mut st, (10.0, 10.0), (30.0, 30.0));
        assert_eq!(st.press((-5.0, 10.0), 1.0, false, false), Effect::Redraw);
        assert!(!st.is_drawing());
        assert!(!st.drag((20.0, 20.0), false));
        st.release((20.0, 20.0), 1.0, false);
        // The first stroke is no longer live and no second one was added
        assert!(st.live_mark().is_none());
        st.doc.undo();
        assert!(!st.doc.can_undo());
    }

    #[test]
    fn test_live_rect_is_moved_by_its_outline() {
        let mut st = state();
        st.set_tool(ActiveTool::Rect);
        drag(&mut st, (10.0, 10.0), (50.0, 40.0));
        assert_eq!(st.cursor((10.0, 25.0), 1.0), Some("move"));
        assert_eq!(st.cursor((30.0, 25.0), 1.0), Some("crosshair"));
        assert_eq!(st.cursor((-30.0, 25.0), 1.0), None);

        assert_eq!(st.press((10.0, 25.0), 1.0, false, false), Effect::None);
        assert!(st.is_drawing());
        assert!(st.drag((15.0, 30.0), false));
        assert_eq!(st.hidden_mark(), Some(0));
        assert_eq!(st.release((20.0, 35.0), 1.0, false), Effect::Sync);
        assert_eq!(st.hidden_mark(), None);
        assert!(matches!(
            st.live_mark(),
            Some((0, AnnotationItem::Rect(r))) if (r.rect.x, r.rect.y) == (20.0, 20.0)
        ));

        // A click with a shaking hand is not a move
        st.doc.mark_clean();
        st.press((20.0, 30.0), 1.0, false, false);
        st.release((21.0, 30.0), 1.0, false);
        assert!(!st.doc.is_dirty());
        // At half scale the same two screen pixels are four image pixels
        st.press((20.0, 30.0), 0.5, false, false);
        st.release((24.0, 30.0), 0.5, false);
        assert!(!st.doc.is_dirty());
    }

    #[test]
    fn test_ctrl_drag_asks_for_a_zoom_and_draws_nothing() {
        let mut st = state();
        st.set_tool(ActiveTool::Rect);
        assert_eq!(st.press((10.0, 10.0), 1.0, true, false), Effect::None);
        assert!(st.drag((30.0, 20.0), false));
        assert_eq!(
            st.release((50.0, 40.0), 1.0, false),
            Effect::ZoomTo(Rect {
                x: 10.0,
                y: 10.0,
                w: 40.0,
                h: 30.0
            })
        );
        assert!(!st.is_drawing() && !st.doc.can_undo());
        // A Ctrl+click is not an area
        st.press((10.0, 10.0), 1.0, true, false);
        assert_eq!(st.release((12.5, 12.5), 1.0, false), Effect::Redraw);
        assert!(!st.is_drawing());
    }

    #[test]
    fn test_crop_returns_to_the_last_drawing_tool() {
        let mut st = state();
        st.set_tool(ActiveTool::Rect);
        st.set_tool(ActiveTool::Crop);
        assert_eq!(
            drag(&mut st, (10.0, 10.0), (50.0, 40.0)),
            Effect::Cropped(ActiveTool::Rect)
        );
        assert_eq!((st.doc.crop().width, st.doc.crop().height), (40, 30));
        assert!(!st.is_drawing());
        // A click is not a crop
        assert_eq!(drag(&mut st, (20.0, 20.0), (20.0, 20.0)), Effect::Sync);
        assert_eq!(st.doc.crop().width, 40);
    }

    #[test]
    fn test_text_starts_at_the_release_and_joins_the_document_when_typed() {
        let mut st = state();
        st.set_tool(ActiveTool::Text);
        assert_eq!(st.press((20.0, 20.0), 1.0, false, false), Effect::Redraw);
        assert!(!st.is_drawing());
        assert_eq!(
            st.release((20.0, 20.0), 1.0, false),
            Effect::EditText(String::new())
        );
        st.set_typed_text("Hi");
        assert!(!st.doc.can_undo());
        st.commit_text();
        assert_eq!(live_text(&st).as_deref(), Some("Hi"));

        // Blank text adds nothing, and neither does a click on the background
        type_text(&mut st, (80.0, 70.0), "  ");
        assert_eq!(st.release((-5.0, 20.0), 1.0, false), Effect::None);
        st.commit_text();
        st.doc.undo();
        assert!(!st.doc.can_undo());
    }

    #[test]
    fn test_double_click_retypes_the_live_text() {
        let mut st = state();
        type_text(&mut st, (20.0, 20.0), "Hi");
        let retype = |st: &mut EditorState, text: &str| {
            let effect = st.press((25.0, 20.0), 1.0, false, true);
            // The release of the double click leaves the typing alone
            assert_eq!(st.release((25.0, 20.0), 1.0, false), Effect::None);
            assert_eq!(st.hidden_mark(), Some(0));
            assert!(!st.can_delete());
            st.set_typed_text(text);
            st.commit_text();
            effect
        };

        // Unchanged text is not a new step
        st.doc.mark_clean();
        assert_eq!(retype(&mut st, "Hi"), Effect::EditText("Hi".to_string()));
        assert!(!st.doc.is_dirty());

        assert_eq!(retype(&mut st, "Bye"), Effect::EditText("Hi".to_string()));
        assert_eq!(live_text(&st).as_deref(), Some("Bye"));
        assert!(st.can_delete());

        // Emptied text goes away, Undo brings it back
        retype(&mut st, "");
        assert!(st.doc.annotation(0).is_none());
        st.doc.undo();
        assert!(st.doc.annotation(0).is_some());
    }

    #[test]
    fn test_tool_switch_waits_for_the_gesture_and_cancel_ends_it() {
        let mut st = state();
        st.press((10.0, 10.0), 1.0, false, false);
        assert!(!st.set_tool(ActiveTool::Rect));
        assert_eq!(st.active_tool, ActiveTool::Brush);
        st.cancel();
        assert!(!st.is_drawing());
        assert!(st.set_tool(ActiveTool::Rect));
        // Nothing reached the document
        assert_eq!(st.release((30.0, 30.0), 1.0, false), Effect::Sync);
        assert!(!st.doc.can_undo());
    }

    #[test]
    fn test_cancelled_click_keeps_the_typed_text() {
        let mut st = state();
        st.set_tool(ActiveTool::Text);
        st.release((20.0, 20.0), 1.0, false);
        st.cancel();
        st.set_typed_text("Hi");
        st.commit_text();
        assert_eq!(live_text(&st).as_deref(), Some("Hi"));
    }

    #[test]
    fn test_delete_removes_the_live_mark() {
        let mut st = state();
        assert!(!st.can_delete());
        st.set_tool(ActiveTool::Rect);
        drag(&mut st, (10.0, 10.0), (50.0, 40.0));
        assert!(st.can_delete());
        st.delete_selected();
        assert!(!st.can_delete());
        assert!(st.doc.annotation(0).is_none());
        st.doc.undo();
        assert!(st.doc.annotation(0).is_some());
    }
}
