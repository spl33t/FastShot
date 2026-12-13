use crate::steps::Step;
use ab_glyph::{Font, FontArc, PxScale, ScaleFont, point};
use anyhow::{Context, Result, bail};
use image::{Rgba, RgbaImage};
use std::path::PathBuf;

pub struct FontFace {
    pub name: &'static str,
    pub regular: FontArc,
    pub bold: FontArc,
    pub bytes: Vec<u8>,
    pub bold_bytes: Vec<u8>,
}

pub struct Fonts(pub Vec<FontFace>);

impl Fonts {
    pub fn load() -> Result<Self> {
        let directory =
            PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into())).join("Fonts");
        let mut faces = Vec::new();
        for (name, regular, bold) in [
            ("Segoe UI", "segoeui.ttf", "segoeuib.ttf"),
            ("Arial", "arial.ttf", "arialbd.ttf"),
            ("Consolas", "consola.ttf", "consolab.ttf"),
        ] {
            let Ok(bytes) = std::fs::read(directory.join(regular)) else {
                continue;
            };
            let font =
                FontArc::try_from_vec(bytes.clone()).context("Не удалось прочитать шрифт")?;
            let bold_bytes = std::fs::read(directory.join(bold)).unwrap_or_else(|_| bytes.clone());
            let bold = FontArc::try_from_vec(bold_bytes.clone())
                .ok()
                .unwrap_or_else(|| font.clone());
            faces.push(FontFace {
                name,
                regular: font,
                bold,
                bytes,
                bold_bytes,
            });
        }
        if faces.is_empty() {
            bail!("Не найдены системные шрифты Segoe UI, Arial или Consolas")
        }
        Ok(Self(faces))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Alignment {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, PartialEq)]
pub struct TextNote {
    pub x: f32,
    pub y: f32,
    pub text: String,
    pub font: usize,
    pub size: f32,
    pub bold: bool,
    pub color: [u8; 4],
    pub background: Option<[u8; 4]>,
    pub align: Alignment,
    /// Optional text-box dimensions in screenshot pixels. Text wraps to this width.
    pub box_size: Option<[f32; 2]>,
}

impl Default for TextNote {
    fn default() -> Self {
        Self {
            x: 24.0,
            y: 24.0,
            text: "Новая надпись".into(),
            font: 0,
            size: 32.0,
            bold: false,
            color: [255, 255, 255, 255],
            background: Some([28, 33, 45, 230]),
            align: Alignment::Left,
            box_size: None,
        }
    }
}

fn blend(destination: &mut Rgba<u8>, source: [u8; 4], coverage: f32) {
    let alpha = source[3] as f32 / 255.0 * coverage;
    let previous_alpha = destination[3] as f32 / 255.0;
    let combined_alpha = alpha + previous_alpha * (1.0 - alpha);
    if combined_alpha <= 0.0 {
        return;
    }
    for channel in 0..3 {
        destination[channel] = ((source[channel] as f32 * alpha
            + destination[channel] as f32 * previous_alpha * (1.0 - alpha))
            / combined_alpha)
            .round()
            .clamp(0.0, 255.0) as u8;
    }
    destination[3] = (combined_alpha * 255.0).round() as u8;
}

pub fn composite(destination: &mut RgbaImage, source: &RgbaImage, x: i64, y: i64) {
    let left = x.max(0).min(destination.width() as i64);
    let top = y.max(0).min(destination.height() as i64);
    let right = (x + source.width() as i64).clamp(0, destination.width() as i64);
    let bottom = (y + source.height() as i64).clamp(0, destination.height() as i64);
    for py in top..bottom {
        for px in left..right {
            let source = source.get_pixel((px - x) as u32, (py - y) as u32);
            if source[3] != 0 {
                blend(
                    destination.get_pixel_mut(px as u32, py as u32),
                    source.0,
                    1.0,
                );
            }
        }
    }
}

fn wrapped_lines(
    text: &str,
    width: Option<f32>,
    advance: impl Fn(Option<char>, char) -> f32,
) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        if lines.len() >= 100 {
            break;
        }
        let Some(width) = width else {
            lines.push(paragraph.to_owned());
            continue;
        };
        let chars: Vec<_> = paragraph.chars().filter(|c| *c != '\r').collect();
        if chars.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut start = 0;
        while start < chars.len() && lines.len() < 100 {
            let mut end = start;
            let mut measured = 0.0;
            let mut previous = None;
            let mut word_break = None;
            let mut saw_text = false;
            while end < chars.len() {
                let character = chars[end];
                let next = measured + advance(previous, character);
                if next > width && end > start {
                    break;
                }
                measured = next;
                end += 1;
                if character.is_whitespace() && saw_text {
                    word_break = Some(end);
                }
                saw_text |= !character.is_whitespace();
                previous = Some(character);
            }
            if end < chars.len()
                && let Some(boundary) = word_break
            {
                end = boundary;
            }
            lines.push(chars[start..end].iter().collect());
            start = end;
            if start < chars.len() {
                while start < chars.len() && chars[start].is_whitespace() {
                    start += 1;
                }
            }
        }
    }
    lines
}

impl TextNote {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// Preview and export share this exact raster, including antialiasing and line layout.
    pub fn rasterize(&self, fonts: &Fonts) -> RgbaImage {
        let face = &fonts.0[self.font.min(fonts.0.len() - 1)];
        let font = if self.bold { &face.bold } else { &face.regular };
        let scaled = font.as_scaled(PxScale::from(self.size.clamp(8.0, 160.0)));
        let padding = (self.size * 0.2).ceil().max(4.0);
        let line_height = (scaled.height() + scaled.line_gap()).ceil().max(1.0);
        // Avoid unbounded texture allocation for text pasted from a large document.
        let text: String = self.text.chars().take(16_000).collect();
        let requested_width = self.box_size.map(|size| size[0].clamp(8.0, 8192.0));
        let lines = wrapped_lines(
            &text,
            requested_width.map(|width| (width - padding * 2.0).max(1.0)),
            |previous, character| {
                let id = scaled.glyph_id(character);
                scaled.h_advance(id)
                    + previous
                        .map(|previous| scaled.kern(scaled.glyph_id(previous), id))
                        .unwrap_or(0.0)
            },
        );
        let widths: Vec<f32> = lines
            .iter()
            .map(|line| {
                let mut width = 0.0;
                let mut previous = None;
                for character in line.chars().filter(|c| *c != '\r') {
                    let id = scaled.glyph_id(character);
                    if let Some(previous) = previous {
                        width += scaled.kern(previous, id);
                    }
                    width += scaled.h_advance(id);
                    previous = Some(id);
                }
                width
            })
            .collect();
        let text_width = widths.iter().copied().fold(0.0_f32, f32::max);
        let width = requested_width
            .map(|width| width.ceil() as u32)
            .unwrap_or_else(|| (text_width + padding * 2.0).ceil() as u32)
            .clamp(8, 8192);
        let content_height = lines.len() as f32 * line_height + padding * 2.0;
        let height = self
            .box_size
            .map(|size| size[1].max(content_height))
            .unwrap_or(content_height)
            .ceil()
            .clamp(8.0, 8192.0) as u32;
        let alignment_width = requested_width
            .map(|width| (width - padding * 2.0).max(0.0))
            .unwrap_or(text_width);
        let mut image =
            RgbaImage::from_pixel(width, height, Rgba(self.background.unwrap_or([0; 4])));
        for (line_index, line) in lines.iter().enumerate() {
            let mut x = padding
                + match self.align {
                    Alignment::Left => 0.0,
                    Alignment::Center => (alignment_width - widths[line_index]) * 0.5,
                    Alignment::Right => alignment_width - widths[line_index],
                };
            let baseline = padding + scaled.ascent() + line_index as f32 * line_height;
            let mut previous = None;
            for character in line.chars().filter(|c| *c != '\r') {
                let id = scaled.glyph_id(character);
                if let Some(previous) = previous {
                    x += scaled.kern(previous, id);
                }
                let glyph = id.with_scale_and_position(scaled.scale(), point(x, baseline));
                if let Some(outlined) = font.outline_glyph(glyph) {
                    let bounds = outlined.px_bounds();
                    outlined.draw(|gx, gy, coverage| {
                        let px = bounds.min.x as i32 + gx as i32;
                        let py = bounds.min.y as i32 + gy as i32;
                        if px >= 0 && py >= 0 && px < width as i32 && py < height as i32 {
                            blend(
                                image.get_pixel_mut(px as u32, py as u32),
                                self.color,
                                coverage,
                            );
                        }
                    });
                }
                x += scaled.h_advance(id);
                previous = Some(id);
            }
        }
        image
    }
}

pub struct Document {
    pub base: RgbaImage,
    pub notes: Vec<TextNote>,
    pub marks: Vec<Mark>,
    pub steps: Vec<Step>,
    pub undo: Vec<Snapshot>,
    pub redo: Vec<Snapshot>,
}

#[derive(Clone, PartialEq)]
pub struct Snapshot {
    pub notes: Vec<TextNote>,
    pub marks: Vec<Mark>,
    pub steps: Vec<Step>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MarkKind {
    Pen,
    Line,
    Arrow,
    Rectangle,
    Highlighter,
}

#[derive(Clone, PartialEq)]
pub struct Mark {
    pub kind: MarkKind,
    pub points: Vec<[f32; 2]>,
    pub width: f32,
    pub color: [u8; 4],
}

impl Mark {
    pub(crate) fn raster_bounds(&self) -> ([f32; 2], [u32; 2]) {
        if self.points.is_empty() {
            return ([0.0; 2], [1, 1]);
        }
        let padding = self.width.max(18.0) * 2.0;
        let min_x = self
            .points
            .iter()
            .map(|p| p[0])
            .fold(f32::INFINITY, f32::min)
            .floor()
            - padding;
        let min_y = self
            .points
            .iter()
            .map(|p| p[1])
            .fold(f32::INFINITY, f32::min)
            .floor()
            - padding;
        let max_x = self
            .points
            .iter()
            .map(|p| p[0])
            .fold(f32::NEG_INFINITY, f32::max)
            .ceil()
            + padding;
        let max_y = self
            .points
            .iter()
            .map(|p| p[1])
            .fold(f32::NEG_INFINITY, f32::max)
            .ceil()
            + padding;
        (
            [min_x, min_y],
            [
                (max_x - min_x).clamp(1.0, 16384.0) as u32,
                (max_y - min_y).clamp(1.0, 16384.0) as u32,
            ],
        )
    }

    pub fn rasterize(&self) -> (RgbaImage, [f32; 2]) {
        let ([min_x, min_y], [width, height]) = self.raster_bounds();
        let mut raster = RgbaImage::new(width, height);
        if self.points.is_empty() {
            return (raster, [min_x, min_y]);
        }
        let points: Vec<_> = self
            .points
            .iter()
            .map(|p| [p[0] - min_x, p[1] - min_y])
            .collect();
        let a = points[0];
        let b = *points.last().unwrap();
        let mut segments = Vec::new();
        match self.kind {
            MarkKind::Pen | MarkKind::Highlighter => {
                if points.len() == 1 {
                    segments.push((a, a));
                }
                for pair in points.windows(2) {
                    segments.push((pair[0], pair[1]));
                }
            }
            MarkKind::Line => segments.push((a, b)),
            MarkKind::Arrow => {
                segments.push((a, b));
                let angle = (b[1] - a[1]).atan2(b[0] - a[0]);
                let length = (self.width * 4.0).max(15.0);
                for delta in [-0.5_f32, 0.5_f32] {
                    segments.push((
                        b,
                        [
                            b[0] - length * (angle + delta).cos(),
                            b[1] - length * (angle + delta).sin(),
                        ],
                    ));
                }
            }
            MarkKind::Rectangle => {
                let c = [b[0], a[1]];
                let d = [a[0], b[1]];
                segments.extend([(a, c), (c, b), (b, d), (d, a)]);
            }
        }
        for (start, end) in segments {
            draw_segment(
                &mut raster,
                start,
                end,
                self.width,
                self.color,
                self.kind == MarkKind::Highlighter,
            );
        }
        (raster, [min_x, min_y])
    }
}

pub(crate) fn draw_segment(
    image: &mut RgbaImage,
    a: [f32; 2],
    b: [f32; 2],
    width: f32,
    color: [u8; 4],
    merge_coverage: bool,
) {
    let radius = width * 0.5;
    let left = (a[0].min(b[0]) - radius - 1.0).floor().max(0.0) as u32;
    let top = (a[1].min(b[1]) - radius - 1.0).floor().max(0.0) as u32;
    let right = (a[0].max(b[0]) + radius + 1.0)
        .ceil()
        .min(image.width() as f32) as u32;
    let bottom = (a[1].max(b[1]) + radius + 1.0)
        .ceil()
        .min(image.height() as f32) as u32;
    if left >= right || top >= bottom {
        return;
    }
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let length2 = dx * dx + dy * dy;
    for y in top..bottom {
        // Only visit the narrow strip around a diagonal, not its whole bounding box.
        // Use a conservative vertical band; the original distance test still decides coverage.
        let (row_left, row_right) = if dy.abs() > 0.00001 {
            let band = radius + 1.0;
            let first = ((y as f32 + 0.5 - band - a[1]) / dy).clamp(0.0, 1.0);
            let last = ((y as f32 + 0.5 + band - a[1]) / dy).clamp(0.0, 1.0);
            let x1 = a[0] + first * dx;
            let x2 = a[0] + last * dx;
            (
                ((x1.min(x2) - band).floor().max(left as f32) as u32).min(right),
                ((x1.max(x2) + band).ceil().min(right as f32) as u32).max(left),
            )
        } else {
            (left, right)
        };
        for x in row_left..row_right {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let t = if length2 > 0.0 {
                (((px - a[0]) * dx + (py - a[1]) * dy) / length2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let distance = ((px - a[0] - t * dx).powi(2) + (py - a[1] - t * dy).powi(2)).sqrt();
            let coverage = (radius + 0.5 - distance).clamp(0.0, 1.0);
            if coverage > 0.0 {
                let pixel = image.get_pixel_mut(x, y);
                if merge_coverage {
                    // A marker gesture is one translucent stroke. Joining its
                    // segments must not build up opacity at every sampled point.
                    let alpha = (color[3] as f32 * coverage).round() as u8;
                    if alpha > pixel[3] {
                        *pixel = Rgba([color[0], color[1], color[2], alpha]);
                    }
                } else {
                    blend(pixel, color, coverage);
                }
            }
        }
    }
}

impl Document {
    pub fn new(base: RgbaImage) -> Self {
        Self {
            base,
            notes: Vec::new(),
            marks: Vec::new(),
            steps: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            // An empty field is an editing draft, not a document layer.
            notes: self
                .notes
                .iter()
                .filter(|note| !note.is_empty())
                .cloned()
                .collect(),
            marks: self.marks.clone(),
            steps: self.steps.clone(),
        }
    }

    /// Build an undo entry only after a note edit occurs. Unchanged editor
    /// frames need not clone every existing stroke to compare two snapshots.
    pub fn snapshot_with_note(&self, index: usize, previous: &TextNote) -> Snapshot {
        Snapshot {
            notes: self
                .notes
                .iter()
                .enumerate()
                .map(|(position, note)| if position == index { previous } else { note })
                .filter(|note| !note.is_empty())
                .cloned()
                .collect(),
            marks: self.marks.clone(),
            steps: self.steps.clone(),
        }
    }

    pub fn checkpoint(&mut self, before: Snapshot) {
        self.undo.push(before);
        if self.undo.len() > 100 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self) {
        if let Some(previous) = self.undo.pop() {
            self.redo.push(self.snapshot());
            self.notes = previous.notes;
            self.marks = previous.marks;
            self.steps = previous.steps;
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(self.snapshot());
            self.notes = next.notes;
            self.marks = next.marks;
            self.steps = next.steps;
        }
    }

    pub fn flatten(&self, fonts: &Fonts) -> RgbaImage {
        self.flatten_over(self.base.clone(), fonts)
    }

    pub fn flatten_over(&self, mut output: RgbaImage, fonts: &Fonts) -> RgbaImage {
        for mark in &self.marks {
            let (raster, origin) = mark.rasterize();
            composite(
                &mut output,
                &raster,
                origin[0].round() as i64,
                origin[1].round() as i64,
            );
        }
        for note in self.notes.iter().filter(|note| !note.is_empty()) {
            composite(
                &mut output,
                &note.rasterize(fonts),
                note.x.round() as i64,
                note.y.round() as i64,
            );
        }
        for (index, step) in self.steps.iter().enumerate() {
            let raster = step.rasterize(index + 1, fonts);
            let origin = step.origin([raster.width(), raster.height()]);
            composite(&mut output, &raster, origin[0] as i64, origin[1] as i64);
        }
        output
    }
}

pub fn demo_image(fonts: &Fonts) -> RgbaImage {
    let mut image = RgbaImage::from_pixel(1040, 620, Rgba([241, 245, 251, 255]));
    for (x, y, text, size, color) in [
        (42.0, 42.0, "FastShot", 54.0, [25, 38, 65, 255]),
        (
            44.0,
            130.0,
            "Скриншоты с удобными надписями",
            30.0,
            [37, 53, 78, 255],
        ),
        (
            44.0,
            208.0,
            "Ctrl+F12 — выделите область экрана.\nРисуйте и добавляйте надписи прямо на снимке.\nКопирование и сохранение возвращают в трей.",
            27.0,
            [61, 76, 99, 255],
        ),
        (
            44.0,
            400.0,
            "Распознавание текста работает локально.\nРусский и английский — без отправки снимка в сеть.",
            27.0,
            [61, 76, 99, 255],
        ),
        (
            44.0,
            525.0,
            "Capture. Annotate. Copy text.",
            26.0,
            [42, 87, 181, 255],
        ),
    ] {
        let note = TextNote {
            x,
            y,
            text: text.into(),
            size,
            color,
            background: None,
            ..Default::default()
        };
        composite(&mut image, &note.rasterize(fonts), x as i64, y as i64);
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_segment_scan_matches_the_full_distance_reference_pixel_for_pixel() {
        for (a, b) in [
            ([-12.3, 3.2], [91.75, 76.5]),
            ([91.75, 76.5], [-12.3, 3.2]),
            ([50.0, 2.0], [50.0, 77.0]),
            ([2.0, 40.0], [98.0, 40.0]),
            ([12.25, 39.5], [93.5, 39.500005]),
            ([20.0, 70.0], [80.0, 4.0]),
            ([31.5, 31.5], [31.5, 31.5]),
            ([120.0, 50.0], [180.0, 60.0]),
            ([-80.0, -20.0], [-30.0, 0.0]),
        ] {
            for width in [1.0, 3.0, 18.5, 40.0] {
                for merge in [false, true] {
                    let color = [244, 37, 48, if merge { 75 } else { 255 }];
                    let mut actual = RgbaImage::from_pixel(100, 80, Rgba([10, 30, 50, 40]));
                    let mut expected = actual.clone();
                    draw_segment(&mut actual, a, b, width, color, merge);
                    let dx = b[0] - a[0];
                    let dy = b[1] - a[1];
                    let length2 = dx * dx + dy * dy;
                    for (x, y, pixel) in expected.enumerate_pixels_mut() {
                        let px = x as f32 + 0.5;
                        let py = y as f32 + 0.5;
                        let t = if length2 > 0.0 {
                            (((px - a[0]) * dx + (py - a[1]) * dy) / length2).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let distance =
                            ((px - a[0] - t * dx).powi(2) + (py - a[1] - t * dy).powi(2)).sqrt();
                        let coverage = (width * 0.5 + 0.5 - distance).clamp(0.0, 1.0);
                        if coverage > 0.0 {
                            if merge {
                                let alpha = (color[3] as f32 * coverage).round() as u8;
                                if alpha > pixel[3] {
                                    *pixel = Rgba([color[0], color[1], color[2], alpha]);
                                }
                            } else {
                                blend(pixel, color, coverage);
                            }
                        }
                    }
                    assert_eq!(
                        actual, expected,
                        "Segment {a:?} -> {b:?}, width {width}, marker {merge}"
                    );
                }
            }
        }
    }

    #[test]
    fn note_undo_snapshot_preserves_strokes_and_filters_drafts_without_shifting_note_indices() {
        let mut document = Document::new(RgbaImage::new(20, 20));
        document.notes = vec![
            TextNote {
                text: String::new(),
                ..Default::default()
            },
            TextNote::default(),
            TextNote {
                text: "Last note".into(),
                ..Default::default()
            },
        ];
        document.marks.push(Mark {
            kind: MarkKind::Pen,
            points: vec![[2.0, 3.0], [8.0, 9.0]],
            width: 3.0,
            color: [255, 0, 0, 255],
        });
        let before = document.snapshot();
        let previous = document.notes[2].clone();
        document.notes[2].text = "Changed".into();
        assert!(document.snapshot_with_note(2, &previous) == before);
        let draft = document.notes[0].clone();
        document.notes[0].text = "First character".into();
        let undo = document.snapshot_with_note(0, &draft);
        assert_eq!(undo.notes.len(), 2);
        assert!(undo.notes[0] == document.notes[1] && undo.notes[1] == document.notes[2]);
        assert!(undo.marks == document.marks);
    }

    #[test]
    fn transparent_text_export_is_clipped_and_does_not_change_the_source() {
        let fonts = Fonts::load().unwrap();
        let base = RgbaImage::from_pixel(80, 60, Rgba([240, 240, 240, 255]));
        let mut document = Document::new(base.clone());
        document.notes.push(TextNote {
            x: -18.0,
            y: 32.0,
            text: "Тест\nTest".into(),
            size: 28.0,
            background: None,
            color: [15, 25, 35, 255],
            ..Default::default()
        });
        let flattened = document.flatten(&fonts);
        assert_eq!(flattened.dimensions(), (80, 60));
        assert_eq!(document.base, base);
        assert_ne!(flattened, base);
        assert_eq!(*flattened.get_pixel(79, 0), Rgba([240, 240, 240, 255]));
        assert!(flattened.pixels().all(|pixel| pixel[3] == 255));
    }

    #[test]
    fn a_new_edit_after_undo_discards_the_redo_branch() {
        let mut document = Document::new(RgbaImage::new(1, 1));
        document.checkpoint(document.snapshot());
        document.notes.push(TextNote::default());
        document.undo();
        assert!(document.notes.is_empty());
        document.redo();
        assert_eq!(document.notes.len(), 1);
        document.undo();
        document.checkpoint(document.snapshot());
        document.notes.push(TextNote {
            text: "Другая надпись".into(),
            ..Default::default()
        });
        document.redo();
        assert_eq!(document.notes[0].text, "Другая надпись");
    }

    #[test]
    fn undo_and_redo_preserve_both_drawing_and_text_layers() {
        let mut document = Document::new(RgbaImage::new(100, 100));
        document.checkpoint(document.snapshot());
        document.marks.push(Mark {
            kind: MarkKind::Arrow,
            points: vec![[10.0, 10.0], [70.0, 70.0]],
            width: 3.0,
            color: [255, 0, 0, 255],
        });
        document.checkpoint(document.snapshot());
        document.notes.push(TextNote::default());
        document.undo();
        assert_eq!(document.marks.len(), 1);
        assert!(document.notes.is_empty());
        document.undo();
        assert!(document.marks.is_empty());
        document.redo();
        document.redo();
        assert_eq!(document.marks.len(), 1);
        assert_eq!(document.notes.len(), 1);
    }
}
