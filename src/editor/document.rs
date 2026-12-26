//! Screenshot with a drawing, without GTK: annotations, their later changes and crops,
//! undo/redo history, unsaved-changes mark and the final image.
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
}

impl Document {
    pub fn new(image: cairo::ImageSurface) -> Self {
        Self {
            image,
            history: Vec::new(),
            redo_stack: Vec::new(),
            revision: 0,
            saved: 0,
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

    fn changed(&mut self) {
        self.revision += 1;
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

    /// Paints the cropped screenshot with its annotations; (0, 0) is the crop corner,
    /// 1:1. Leaves out the annotation `skip`: the window draws it itself while it is
    /// being moved or retyped. `pixelated` — the screenshot is enlarged on screen and
    /// shows its pixels instead of blurring them. Drawing errors accumulate in the
    /// context — without a status check the result could silently lose part of the drawing.
    pub fn paint(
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
    pub fn render(&self) -> Result<cairo::ImageSurface, cairo::Error> {
        let crop = self.crop();
        let result = cairo::ImageSurface::create(cairo::Format::ARgb32, crop.width, crop.height)?;
        let cr = cairo::Context::new(&result)?;
        self.paint(&cr, None, false)?;
        drop(cr);
        Ok(result)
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
    fn test_paint_leaves_out_one_annotation() {
        let mut doc = Document::new(white(10, 10));
        let id = doc.add(rect(2.0));
        let mut out = cairo::ImageSurface::create(cairo::Format::ARgb32, 10, 10).unwrap();
        let cr = cairo::Context::new(&out).unwrap();
        doc.paint(&cr, Some(id), false).unwrap();
        drop(cr);
        assert_eq!(pixel(&mut out, 2, 4), [255, 255, 255, 255]);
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
