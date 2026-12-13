use crate::{
    document::{self, Document, Fonts, Mark, Snapshot, TextNote},
    steps::Step,
    stroke_preview,
};
use image::RgbaImage;
use std::sync::{Arc, Mutex};

/// Only document annotations cross to the encoder: editor handles, selection
/// borders and the toolbar stay on the excluded Windows overlay.
#[derive(Clone)]
pub struct Scene {
    fonts: Arc<Fonts>,
    crop: [u32; 4],
    latest: Arc<Mutex<Arc<Snapshot>>>,
}
impl Scene {
    pub fn new(fonts: Arc<Fonts>, document: &Document, crop: [u32; 4]) -> Self {
        Self {
            fonts,
            crop,
            latest: Arc::new(Mutex::new(Arc::new(document.snapshot()))),
        }
    }

    pub fn update(&self, document: &Document) {
        let mut latest = self.latest.lock().unwrap();
        if document.marks == latest.marks
            && document.steps == latest.steps
            && document
                .notes
                .iter()
                .filter(|note| !note.is_empty())
                .eq(latest.notes.iter())
        {
            return;
        }
        *latest = Arc::new(document.snapshot());
    }
}

struct MarkCache {
    mark: Mark,
    raster: stroke_preview::Raster,
}
struct NoteCache {
    style: TextNote,
    image: RgbaImage,
}
struct StepCache {
    style: Step,
    number: usize,
    image: RgbaImage,
}

pub struct Renderer {
    scene: Scene,
    snapshot: Option<Arc<Snapshot>>,
    marks: Vec<MarkCache>,
    notes: Vec<NoteCache>,
    steps: Vec<StepCache>,
    overlay: RgbaImage,
    empty: bool,
}
impl Renderer {
    pub fn new(scene: Scene) -> Self {
        let overlay = RgbaImage::new(scene.crop[2], scene.crop[3]);
        Self {
            scene,
            snapshot: None,
            marks: Vec::new(),
            notes: Vec::new(),
            steps: Vec::new(),
            overlay,
            empty: true,
        }
    }

    pub fn move_crop(&mut self, origin: [u32; 2]) {
        if self.scene.crop[..2] != origin {
            self.scene.crop[..2].copy_from_slice(&origin);
            self.snapshot = None;
        }
    }

    fn refresh(&mut self) {
        let snapshot = self.scene.latest.lock().unwrap().clone();
        if self
            .snapshot
            .as_ref()
            .is_some_and(|previous| Arc::ptr_eq(previous, &snapshot))
        {
            return;
        }
        self.overlay.as_mut().fill(0);
        let [crop_x, crop_y, _, _] = self.scene.crop;
        let mut paint = |image: &RgbaImage, origin: [f32; 2]| {
            document::composite(
                &mut self.overlay,
                image,
                origin[0].round() as i64 - crop_x as i64,
                origin[1].round() as i64 - crop_y as i64,
            );
        };
        self.marks.truncate(snapshot.marks.len());
        for (index, mark) in snapshot.marks.iter().enumerate() {
            if let Some(cache) = self.marks.get_mut(index) {
                if cache.mark != *mark {
                    cache.raster.update(&cache.mark, mark);
                    cache.mark = mark.clone();
                }
            } else {
                self.marks.push(MarkCache {
                    mark: mark.clone(),
                    raster: stroke_preview::Raster::new(mark),
                });
            }
            let cache = &self.marks[index];
            paint(&cache.raster.image, cache.raster.origin);
        }
        self.notes.truncate(snapshot.notes.len());
        for (index, note) in snapshot.notes.iter().enumerate() {
            let mut style = note.clone();
            style.x = 0.0;
            style.y = 0.0;
            if let Some(cache) = self.notes.get_mut(index) {
                if cache.style != style {
                    cache.image = style.rasterize(&self.scene.fonts);
                    cache.style = style;
                }
            } else {
                self.notes.push(NoteCache {
                    image: style.rasterize(&self.scene.fonts),
                    style,
                });
            }
            paint(&self.notes[index].image, [note.x, note.y]);
        }
        self.steps.truncate(snapshot.steps.len());
        for (index, step) in snapshot.steps.iter().enumerate() {
            let mut style = step.clone();
            style.center = [0.0; 2];
            let number = index + 1;
            if let Some(cache) = self.steps.get_mut(index) {
                if cache.style != style || cache.number != number {
                    cache.image = style.rasterize(number, &self.scene.fonts);
                    cache.style = style;
                    cache.number = number;
                }
            } else {
                self.steps.push(StepCache {
                    image: style.rasterize(number, &self.scene.fonts),
                    style,
                    number,
                });
            }
            let image = &self.steps[index].image;
            paint(image, step.origin([image.width(), image.height()]));
        }
        self.empty =
            snapshot.marks.is_empty() && snapshot.notes.is_empty() && snapshot.steps.is_empty();
        self.snapshot = Some(snapshot);
    }

    pub fn composite(&mut self, bgra: &mut [u8], frame_width: u32) {
        self.refresh();
        if self.empty {
            return;
        }
        for (x, y, pixel) in self.overlay.enumerate_pixels() {
            let alpha = pixel[3] as u32;
            if alpha == 0 {
                continue;
            }
            let offset = ((y * frame_width + x) * 4) as usize;
            for channel in 0..3 {
                let value = pixel[2 - channel] as u32 * alpha
                    + bgra[offset + channel] as u32 * (255 - alpha);
                bgra[offset + channel] = ((value + 127) / 255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{MarkKind, TextNote};

    #[test]
    fn panning_the_recording_repositions_the_composited_annotations_without_changing_the_document()
    {
        let fonts = Arc::new(Fonts::load().unwrap());
        let mut document = Document::new(RgbaImage::from_pixel(
            320,
            240,
            image::Rgba([50, 70, 90, 255]),
        ));
        document.steps.push(Step {
            center: [140.0, 100.0],
            diameter: 36.0,
            color: [244, 37, 48, 255],
        });
        let scene = Scene::new(fonts.clone(), &document, [20, 30, 160, 120]);
        let mut renderer = Renderer::new(scene);
        let expected = document.flatten(&fonts);
        for [x, y] in [[20, 30], [80, 60], [0, 0], [80, 60]] {
            renderer.move_crop([x, y]);
            let mut pixels = [90, 70, 50, 255].repeat(160 * 120);
            renderer.composite(&mut pixels, 160);
            for (index, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
                let source = expected.get_pixel(x + index as u32 % 160, y + index as u32 / 160);
                assert_eq!(*pixel, [source[2], source[1], source[0], 255]);
            }
        }
        assert_eq!(document.steps[0].center, [140.0, 100.0]);
    }

    #[test]
    fn video_annotations_match_export_follow_edits_and_clear_without_stale_pixels() {
        let fonts = Arc::new(Fonts::load().unwrap());
        let mut document = Document::new(RgbaImage::from_pixel(
            320,
            240,
            image::Rgba([50, 70, 90, 255]),
        ));
        document.marks.push(Mark {
            kind: MarkKind::Highlighter,
            points: vec![[15.0, 35.0], [95.0, 65.0]],
            width: 18.0,
            color: [255, 230, 0, 75],
        });
        document.notes.push(TextNote {
            x: 60.0,
            y: 50.0,
            text: "Video".into(),
            background: None,
            ..Default::default()
        });
        document.steps.push(Step {
            center: [130.0, 100.0],
            diameter: 36.0,
            color: [244, 37, 48, 255],
        });
        let crop = [20, 30, 201, 151];
        let scene = Scene::new(fonts.clone(), &document, crop);
        let mut renderer = Renderer::new(scene.clone());
        for action in 0..5 {
            if action == 1 {
                document.marks[0]
                    .points
                    .extend([[100.0, 70.0], [160.0, 80.0]]);
                document.notes[0].text = "Edited".into();
            }
            if action == 2 {
                document.steps[0].center = [170.0, 130.0];
                document.notes[0].x += 40.0;
            }
            if action == 3 {
                document.checkpoint(document.snapshot());
                document.marks.clear();
                document.notes.clear();
                document.steps.clear();
            }
            if action == 4 {
                document.undo();
            }
            scene.update(&document);
            let mut pixels = [90, 70, 50, 255].repeat(202 * 152);
            renderer.composite(&mut pixels, 202);
            let expected = document.flatten(&fonts);
            for y in 0..151 {
                for x in 0..201 {
                    let expected = expected.get_pixel(x + crop[0], y + crop[1]);
                    let offset = ((y * 202 + x) * 4) as usize;
                    for channel in 0..3 {
                        assert!(
                            pixels[offset + channel].abs_diff(expected[2 - channel]) <= 1,
                            "Video/export mismatch after action {action} at {x},{y}"
                        );
                    }
                }
            }
            assert_eq!(
                &pixels[201 * 4..202 * 4],
                &[90, 70, 50, 255],
                "Do not draw into MP4 padding"
            );
            let before = scene.latest.lock().unwrap().clone();
            scene.update(&document);
            assert!(
                Arc::ptr_eq(&before, &scene.latest.lock().unwrap()),
                "Unchanged frames must reuse the annotation snapshot"
            );
        }
    }
}
