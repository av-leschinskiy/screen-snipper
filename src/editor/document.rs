//! Screenshot with a drawing, without GTK: annotations, their later changes and crops,
//! undo/redo history, unsaved-changes mark and the final image.
use std::cell::RefCell;

use crate::tools::{Annotation, AnnotationItem};

/// The kept part of the original screenshot, in its pixels. Annotations stay in
/// the coordinates of the original, so undoing a crop brings everything back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crop {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Crop {
    /// The point (image coordinates) lies inside the kept part.
    pub fn contains(&self, x: f64, y: f64) -> bool {
        (self.x as f64..(self.x + self.width) as f64).contains(&x)
            && (self.y as f64..(self.y + self.height) as f64).contains(&y)
    }
}

/// One step of the history: undo and redo move whole steps.
#[derive(Clone, Debug)]
enum Edit {
    Annotate(AnnotationItem),
    // A new version of the annotation added at history index `target`; None removes it
    Change {
        target: usize,
        item: Option<AnnotationItem>,
    },
    Crop(Crop),
}

pub struct Document {
    image: cairo::ImageSurface,
    history: Vec<Edit>,
    redo_stack: Vec<Edit>,
    // Counts the changes of the history
    revision: u64,
    // The revision the file holds; any other revision is an unsaved drawing
    saved: u64,
    // The picture as the screen last showed it, see `paint_except`
    flat: RefCell<Option<Flat>>,
}

/// The cropped screenshot and its marks in one surface, without the mark `skip`.
struct Flat {
    skip: Option<usize>,
    surface: cairo::ImageSurface,
}

impl Document {
    pub fn new(image: cairo::ImageSurface) -> Self {
        Self {
            image,
            history: Vec::new(),
            redo_stack: Vec::new(),
            revision: 0,
            saved: 0,
            flat: RefCell::new(None),
        }
    }

    /// Original screenshot, without the drawing and the crop.
    pub fn image(&self) -> &cairo::ImageSurface {
        &self.image
    }

    /// The current crop: the latest one in the history, otherwise the whole screenshot.
    pub fn crop(&self) -> Crop {
        self.history
            .iter()
            .rev()
            .find_map(|edit| match edit {
                Edit::Crop(crop) => Some(*crop),
                _ => None,
            })
            .unwrap_or(Crop {
                x: 0,
                y: 0,
                width: self.image.width(),
                height: self.image.height(),
            })
    }

    /// A new annotation drops the redo branch. Returns its id for `annotation` and `change`.
    pub fn add(&mut self, annotation: AnnotationItem) -> usize {
        self.push(Edit::Annotate(annotation));
        self.history.len() - 1
    }

    /// The current version of an annotation; None if it was removed or undone.
    pub fn annotation(&self, id: usize) -> Option<&AnnotationItem> {
        let Some(Edit::Annotate(original)) = self.history.get(id) else {
            return None;
        };
        self.history[id + 1..]
            .iter()
            .rev()
            .find_map(|edit| match edit {
                Edit::Change { target, item } if *target == id => Some(item.as_ref()),
                _ => None,
            })
            .unwrap_or(Some(original))
    }

    /// Replaces an annotation with a new version (moved, retyped), None removes it.
    pub fn change(&mut self, id: usize, item: Option<AnnotationItem>) {
        if self.annotation(id).is_some() {
            self.push(Edit::Change { target: id, item });
        }
    }

    /// Crops to the area (image coordinates) within the current crop. Edges go out
    /// to whole pixels, so nothing selected is lost. False if nothing changed.
    pub fn crop_to(&mut self, x: f64, y: f64, width: f64, height: f64) -> bool {
        let current = self.crop();
        let left = (x.floor() as i32).max(current.x);
        let top = (y.floor() as i32).max(current.y);
        let right = ((x + width).ceil() as i32).min(current.x + current.width);
        let bottom = ((y + height).ceil() as i32).min(current.y + current.height);
        let crop = Crop {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        };
        if crop.width < 1 || crop.height < 1 || crop == current {
            return false;
        }
        self.push(Edit::Crop(crop));
        true
    }

    fn push(&mut self, edit: Edit) {
        self.redo_stack.clear();
        self.history.push(edit);
        self.changed();
    }

    pub fn undo(&mut self) {
        if move_last(&mut self.history, &mut self.redo_stack) {
            self.changed();
        }
    }

    pub fn redo(&mut self) {
        if move_last(&mut self.redo_stack, &mut self.history) {
            self.changed();
        }
    }

    /// The history changed: the file and the flattened picture are out of date.
    fn changed(&mut self) {
        self.revision += 1;
        self.flat.take();
    }

    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved
    }

    /// Names the drawing as it is now, for `mark_saved` once it is in the file.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The file now holds the drawing as it was at `revision`. Changes made while the
    /// file was being written stay unsaved.
    pub fn mark_saved(&mut self, revision: u64) {
        self.saved = revision;
    }

    /// Changes were saved or deliberately discarded.
    pub fn mark_clean(&mut self) {
        self.saved = self.revision;
    }

    /// Paints the cropped screenshot with annotations for the screen; (0, 0) is the crop
    /// corner, 1:1. Leaves out one annotation: the window draws it itself while it is
    /// being moved or retyped. `pixelated` — the screenshot is enlarged on screen and
    /// shows its pixels instead of blurring them.
    ///
    /// Not enlarged, the marks come from one surface kept until the drawing changes, so
    /// a redraw costs the same however many marks there are. Enlarged, they are drawn
    /// as shapes every time and stay sharp.
    pub fn paint_except(
        &self,
        cr: &cairo::Context,
        skip: Option<usize>,
        pixelated: bool,
    ) -> Result<(), cairo::Error> {
        if pixelated || !self.has_marks_except(skip) {
            // No use for an image-sized surface here: don't keep one
            self.flat.take();
            return self.paint_shapes(cr, skip, pixelated);
        }
        let flat = self.flattened(skip)?;
        cr.save()?;
        cr.set_source_surface(&flat, 0.0, 0.0)?;
        cr.paint()?;
        cr.restore()?;
        cr.status()
    }

    fn has_marks_except(&self, skip: Option<usize>) -> bool {
        (0..self.history.len()).any(|id| Some(id) != skip && self.annotation(id).is_some())
    }

    /// The kept flattened picture; drawn anew after a change or for another `skip`.
    fn flattened(&self, skip: Option<usize>) -> Result<cairo::ImageSurface, cairo::Error> {
        let mut flat = self.flat.borrow_mut();
        if let Some(flat) = flat.as_ref().filter(|flat| flat.skip == skip) {
            return Ok(flat.surface.clone());
        }
        let surface = self.flatten(skip)?;
        *flat = Some(Flat {
            skip,
            surface: surface.clone(),
        });
        Ok(surface)
    }

    /// A new surface with the cropped screenshot and its marks.
    fn flatten(&self, skip: Option<usize>) -> Result<cairo::ImageSurface, cairo::Error> {
        let crop = self.crop();
        let result = cairo::ImageSurface::create(cairo::Format::ARgb32, crop.width, crop.height)?;
        let cr = cairo::Context::new(&result)?;
        self.paint_shapes(&cr, skip, false)?;
        drop(cr);
        Ok(result)
    }

    /// Draws the screenshot and every mark as a shape. Drawing errors accumulate in the
    /// context — without a status check the result could silently lose part of the drawing.
    fn paint_shapes(
        &self,
        cr: &cairo::Context,
        skip: Option<usize>,
        pixelated: bool,
    ) -> Result<(), cairo::Error> {
        let crop = self.crop();
        cr.save()?;
        cr.translate(-crop.x as f64, -crop.y as f64);
        cr.set_source_surface(&self.image, 0.0, 0.0)?;
        if pixelated {
            cr.source().set_filter(cairo::Filter::Nearest);
        }
        cr.paint()?;
        for id in 0..self.history.len() {
            if Some(id) == skip {
                continue;
            }
            if let Some(annotation) = self.annotation(id) {
                annotation.draw(cr);
            }
        }
        cr.restore()?;
        cr.status()
    }

    /// Final image: the cropped screenshot with the drawing.
    /// Always drawn anew, so the file never depends on what the screen kept.
    pub fn render(&self) -> Result<cairo::ImageSurface, cairo::Error> {
        self.flatten(None)
    }
}

/// Moves the last element; false if there was nothing to move.
fn move_last(from: &mut Vec<Edit>, to: &mut Vec<Edit>) -> bool {
    from.pop().map(|item| to.push(item)).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;
    use crate::tools::RectAnnotation;

    fn white(w: i32, h: i32) -> cairo::ImageSurface {
        let s = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).unwrap();
        let cr = cairo::Context::new(&s).unwrap();
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.paint().unwrap();
        drop(cr);
        s
    }

    /// Marker rectangle: x tells annotations apart in the history.
    fn rect(x: f64) -> AnnotationItem {
        AnnotationItem::Rect(RectAnnotation {
            x,
            y: 2.0,
            width: 4.0,
            height: 4.0,
            color: Color::new(1.0, 0.0, 0.0, 1.0),
            line_width: 2.0,
        })
    }

    fn xs(doc: &Document) -> Vec<f64> {
        doc.history
            .iter()
            .map(|edit| match edit {
                Edit::Annotate(AnnotationItem::Rect(r)) => r.x,
                _ => unreachable!(),
            })
            .collect()
    }

    /// ARGB32 little-endian pixel: [B, G, R, A].
    fn pixel(s: &mut cairo::ImageSurface, x: i32, y: i32) -> [u8; 4] {
        let stride = s.stride() as usize;
        let data = s.data().unwrap();
        let i = y as usize * stride + x as usize * 4;
        [data[i], data[i + 1], data[i + 2], data[i + 3]]
    }

    #[test]
    fn test_undo_redo_order() {
        let mut doc = Document::new(white(10, 10));
        assert!(!doc.can_undo() && !doc.can_redo());
        doc.add(rect(1.0));
        doc.add(rect(2.0));
        doc.add(rect(3.0));
        doc.undo();
        doc.undo();
        assert_eq!(xs(&doc), [1.0]);
        assert!(doc.can_redo());
        doc.redo();
        assert_eq!(xs(&doc), [1.0, 2.0]);
        doc.redo();
        assert_eq!(xs(&doc), [1.0, 2.0, 3.0]);
        assert!(!doc.can_redo());
    }

    #[test]
    fn test_add_clears_redo() {
        let mut doc = Document::new(white(10, 10));
        doc.add(rect(1.0));
        doc.undo();
        doc.add(rect(3.0));
        assert!(!doc.can_redo());
        assert_eq!(xs(&doc), [3.0]);
    }

    #[test]
    fn test_dirty_tracks_changes_since_save() {
        let mut doc = Document::new(white(10, 10));
        assert!(!doc.is_dirty());
        doc.add(rect(1.0));
        assert!(doc.is_dirty());
        doc.mark_clean();
        // An empty redo changes nothing
        doc.redo();
        assert!(!doc.is_dirty());
        // Undo after saving is a change relative to the file again
        doc.undo();
        assert!(doc.is_dirty());
        // An empty undo changes nothing either
        doc.mark_clean();
        doc.undo();
        assert!(!doc.is_dirty());
        // Redo after saving is a change
        doc.redo();
        assert!(doc.is_dirty());
    }

    #[test]
    fn test_render_draws_annotations_over_image() {
        let mut doc = Document::new(white(10, 10));
        doc.add(rect(2.0));
        let mut out = doc.render().unwrap();
        // The left side of the outline (x=2, 2px line) is red, the center is white
        assert_eq!(pixel(&mut out, 2, 4), [0, 0, 255, 255]);
        assert_eq!(pixel(&mut out, 4, 4), [255, 255, 255, 255]);
        // The original screenshot is untouched
        doc.undo();
        let mut out = doc.render().unwrap();
        assert_eq!(pixel(&mut out, 2, 4), [255, 255, 255, 255]);
    }

    #[test]
    fn test_crop_renders_the_area_with_shifted_annotations() {
        let mut doc = Document::new(white(10, 10));
        doc.add(rect(2.0));
        // Fractional edges go out to whole pixels: x 1..9, y 1..9
        assert!(doc.crop_to(1.5, 1.2, 7.0, 7.5));
        let mut out = doc.render().unwrap();
        assert_eq!((out.width(), out.height()), (8, 8));
        // The outline at x=2 of the original is at x=1 of the crop
        assert_eq!(pixel(&mut out, 1, 3), [0, 0, 255, 255]);
        assert_eq!(pixel(&mut out, 3, 3), [255, 255, 255, 255]);
    }

    #[test]
    fn test_crop_is_undone_like_a_drawing() {
        let mut doc = Document::new(white(10, 10));
        doc.crop_to(0.0, 0.0, 5.0, 5.0);
        doc.mark_clean();
        doc.undo();
        assert!(doc.is_dirty());
        assert_eq!(doc.render().unwrap().width(), 10);
        doc.redo();
        assert_eq!(doc.render().unwrap().width(), 5);
    }

    #[test]
    fn test_crop_stays_within_the_previous_crop() {
        let mut doc = Document::new(white(10, 10));
        doc.crop_to(2.0, 2.0, 6.0, 6.0);
        doc.crop_to(0.0, 4.0, 20.0, 20.0);
        assert_eq!(
            doc.crop(),
            Crop {
                x: 2,
                y: 4,
                width: 6,
                height: 4
            }
        );
        // Outside the current crop or the same area — nothing to do
        assert!(!doc.crop_to(0.0, 0.0, 1.0, 1.0));
        assert!(!doc.crop_to(2.0, 4.0, 6.0, 4.0));
        assert!(!doc.can_redo() && doc.can_undo());
    }

    #[test]
    fn test_mixed_history_undoes_step_by_step() {
        let mut doc = Document::new(white(10, 10));
        let size = |doc: &Document| (doc.crop().width, doc.crop().height);
        doc.add(rect(1.0));
        doc.crop_to(0.0, 0.0, 8.0, 8.0);
        doc.add(rect(2.0));
        doc.crop_to(0.0, 0.0, 6.0, 8.0);
        doc.undo();
        assert_eq!(size(&doc), (8, 8));
        doc.undo();
        assert_eq!(size(&doc), (8, 8));
        doc.undo();
        assert_eq!(size(&doc), (10, 10));
        doc.redo();
        doc.redo();
        doc.redo();
        assert_eq!(size(&doc), (6, 8));
        // A rejected crop keeps the redo branch and the saved state
        doc.undo();
        doc.mark_clean();
        assert!(!doc.crop_to(0.0, 0.0, 8.0, 8.0));
        assert!(doc.can_redo() && !doc.is_dirty());
    }

    #[test]
    fn test_change_moves_and_removes_an_annotation() {
        let mut doc = Document::new(white(10, 10));
        let id = doc.add(rect(2.0));
        doc.change(id, Some(rect(5.0)));
        let mut out = doc.render().unwrap();
        assert_eq!(pixel(&mut out, 2, 4), [255, 255, 255, 255]);
        assert_eq!(pixel(&mut out, 5, 4), [0, 0, 255, 255]);
        doc.change(id, None);
        assert!(doc.annotation(id).is_none());
        // A removed annotation can't be changed again
        doc.change(id, Some(rect(1.0)));
        assert!(doc.annotation(id).is_none());
        // Undo goes back through the versions
        doc.undo();
        assert!(matches!(doc.annotation(id), Some(AnnotationItem::Rect(r)) if r.x == 5.0));
        doc.undo();
        assert!(matches!(doc.annotation(id), Some(AnnotationItem::Rect(r)) if r.x == 2.0));
        doc.undo();
        assert!(doc.annotation(id).is_none());
    }

    #[test]
    fn test_paint_except_leaves_out_one_annotation() {
        let mut doc = Document::new(white(10, 10));
        let id = doc.add(rect(2.0));
        let mut out = cairo::ImageSurface::create(cairo::Format::ARgb32, 10, 10).unwrap();
        let cr = cairo::Context::new(&out).unwrap();
        doc.paint_except(&cr, Some(id), false).unwrap();
        drop(cr);
        assert_eq!(pixel(&mut out, 2, 4), [255, 255, 255, 255]);
    }

    /// What the screen shows at 1:1: `paint_except` on a surface of the crop's size.
    fn screen(doc: &Document, skip: Option<usize>, pixelated: bool) -> Vec<u8> {
        let crop = doc.crop();
        let s =
            cairo::ImageSurface::create(cairo::Format::ARgb32, crop.width, crop.height).unwrap();
        let cr = cairo::Context::new(&s).unwrap();
        doc.paint_except(&cr, skip, pixelated).unwrap();
        drop(cr);
        bytes(&s)
    }

    fn bytes(s: &cairo::ImageSurface) -> Vec<u8> {
        let mut out = Vec::new();
        s.with_data(|data| out.extend_from_slice(data)).unwrap();
        out
    }

    #[test]
    fn test_screen_shows_what_render_saves_after_every_change() {
        let mut doc = Document::new(white(10, 10));
        let same = |doc: &Document| screen(doc, None, false) == bytes(&doc.render().unwrap());
        assert!(same(&doc));
        let id = doc.add(rect(2.0));
        assert!(same(&doc));
        // A second redraw comes from the kept picture
        assert!(same(&doc));
        doc.add(rect(4.0));
        assert!(same(&doc));
        doc.change(id, Some(rect(1.0)));
        assert!(same(&doc));
        doc.crop_to(1.0, 1.0, 8.0, 8.0);
        assert!(same(&doc));
        doc.undo();
        assert!(same(&doc));
        doc.redo();
        assert!(same(&doc));
    }

    #[test]
    fn test_screen_leaves_out_the_hidden_mark() {
        let mut doc = Document::new(white(10, 10));
        doc.add(rect(1.0));
        let moved = doc.add(rect(5.0));
        let all = screen(&doc, None, false);
        let without = screen(&doc, Some(moved), false);
        assert_ne!(all, without);
        // The same as if the mark was never drawn
        doc.undo();
        assert_eq!(without, screen(&doc, None, false));
        // Back to all marks: the picture kept for the hidden mark is not reused
        doc.redo();
        assert_eq!(all, screen(&doc, None, false));
    }

    #[test]
    fn test_flat_picture_is_kept_only_while_it_is_used() {
        let kept = |doc: &Document| doc.flat.borrow().as_ref().map(|flat| flat.surface.clone());
        let mut doc = Document::new(white(10, 10));
        // Nothing to flatten without marks
        screen(&doc, None, false);
        assert!(kept(&doc).is_none());
        let id = doc.add(rect(2.0));
        screen(&doc, None, false);
        let first = kept(&doc).unwrap();
        // The next redraw reuses the surface
        screen(&doc, None, false);
        assert_eq!(kept(&doc).unwrap().to_raw_none(), first.to_raw_none());
        // The only mark is hidden: again nothing to flatten
        screen(&doc, Some(id), false);
        assert!(kept(&doc).is_none());
        // A change drops it
        screen(&doc, None, false);
        doc.add(rect(4.0));
        assert!(kept(&doc).is_none());
        // Enlarged, the marks are drawn as shapes
        screen(&doc, None, false);
        screen(&doc, None, true);
        assert!(kept(&doc).is_none());
    }

    #[test]
    fn test_render_gives_a_surface_of_its_own() {
        let mut doc = Document::new(white(10, 10));
        doc.add(rect(2.0));
        screen(&doc, None, false);
        let mut out = doc.render().unwrap();
        // Exclusive access fails on a surface shared with the kept picture
        assert!(out.data().is_ok());
    }

    #[test]
    fn test_changes_made_during_a_save_stay_unsaved() {
        let mut doc = Document::new(white(10, 10));
        doc.add(rect(1.0));
        // The save takes the picture, then the user draws on while the file is written
        let written = doc.revision();
        doc.add(rect(3.0));
        doc.mark_saved(written);
        assert!(doc.is_dirty());
        // The next save catches up
        doc.mark_saved(doc.revision());
        assert!(!doc.is_dirty());
        // Undo takes the drawing away from what the file holds
        doc.undo();
        assert!(doc.is_dirty());
    }
}
