//! Incremental brush raster. The saved document remains independent of this cache.
use crate::document::{Mark, MarkKind, draw_segment};
use image::RgbaImage;

pub enum Change {
    Full,
    Partial([u32; 4]),
}

pub struct Raster {
    pub image: RgbaImage,
    pub origin: [f32; 2],
}

const MARGIN: u32 = 64;
const LIMIT: u32 = 16384;

fn copy_image(source: &RgbaImage, destination: &mut RgbaImage, x: u32, y: u32) {
    let source_stride = source.width() as usize * 4;
    let destination_stride = destination.width() as usize * 4;
    for row in 0..source.height() as usize {
        let offset = (row + y as usize) * destination_stride + x as usize * 4;
        destination.as_mut()[offset..offset + source_stride]
            .copy_from_slice(&source.as_raw()[row * source_stride..(row + 1) * source_stride]);
    }
}

impl Raster {
    pub fn new(mark: &Mark) -> Self {
        let (tight, origin) = mark.rasterize();
        let x = if tight.width() + MARGIN * 2 <= LIMIT {
            MARGIN
        } else {
            0
        };
        let y = if tight.height() + MARGIN * 2 <= LIMIT {
            MARGIN
        } else {
            0
        };
        let mut image = RgbaImage::new(tight.width() + x * 2, tight.height() + y * 2);
        copy_image(&tight, &mut image, x, y);
        Self {
            image,
            origin: [origin[0] - x as f32, origin[1] - y as f32],
        }
    }

    pub fn update(&mut self, previous: &Mark, mark: &Mark) -> Change {
        // The initial dot must be replaced by the first segment: blending it
        // twice would change antialiasing at the beginning of an opaque pen stroke.
        let append = matches!(mark.kind, MarkKind::Pen | MarkKind::Highlighter)
            && mark.kind == previous.kind
            && mark.width == previous.width
            && mark.color == previous.color
            && previous.points.len() >= 2
            && mark.points.len() > previous.points.len()
            && mark.points.starts_with(&previous.points);
        if !append {
            *self = Self::new(mark);
            return Change::Full;
        }
        let (tight_origin, tight_size) = mark.raster_bounds();
        let mut origin = self.origin;
        let mut end = [
            self.origin[0] + self.image.width() as f32,
            self.origin[1] + self.image.height() as f32,
        ];
        for axis in 0..2 {
            if tight_origin[axis] < origin[axis] {
                origin[axis] = tight_origin[axis] - MARGIN as f32;
            }
            let needed = tight_origin[axis] + tight_size[axis] as f32;
            if needed > end[axis] {
                end[axis] = needed + MARGIN as f32;
            }
        }
        let size = [
            (end[0] - origin[0]).round() as u32,
            (end[1] - origin[1]).round() as u32,
        ];
        if size[0] > LIMIT || size[1] > LIMIT {
            *self = Self::new(mark);
            return Change::Full;
        }
        let grew = origin != self.origin || size != [self.image.width(), self.image.height()];
        if grew {
            let mut image = RgbaImage::new(size[0], size[1]);
            copy_image(
                &self.image,
                &mut image,
                (self.origin[0] - origin[0]).round() as u32,
                (self.origin[1] - origin[1]).round() as u32,
            );
            self.image = image;
            self.origin = origin;
        }
        let tail = &mark.points[previous.points.len() - 1..];
        for pair in tail.windows(2) {
            draw_segment(
                &mut self.image,
                [pair[0][0] - origin[0], pair[0][1] - origin[1]],
                [pair[1][0] - origin[0], pair[1][1] - origin[1]],
                mark.width,
                mark.color,
                mark.kind == MarkKind::Highlighter,
            );
        }
        if grew {
            return Change::Full;
        }
        let padding = mark.width * 0.5 + 1.0;
        let min = |axis: usize| tail.iter().map(|p| p[axis]).fold(f32::INFINITY, f32::min);
        let max = |axis: usize| {
            tail.iter()
                .map(|p| p[axis])
                .fold(f32::NEG_INFINITY, f32::max)
        };
        let left = (min(0) - origin[0] - padding).floor().max(0.0) as u32;
        let top = (min(1) - origin[1] - padding).floor().max(0.0) as u32;
        let right = (max(0) - origin[0] + padding).ceil().min(size[0] as f32) as u32;
        let bottom = (max(1) - origin[1] + padding).ceil().min(size[1] as f32) as u32;
        Change::Partial([left, top, right - left, bottom - top])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_matches_export(mark: &Mark, raster: &Raster) {
        let (expected, origin) = mark.rasterize();
        let x = (origin[0] - raster.origin[0]).round() as u32;
        let y = (origin[1] - raster.origin[1]).round() as u32;
        for (px, py, pixel) in expected.enumerate_pixels() {
            let actual = raster.image.get_pixel(x + px, y + py);
            for channel in 0..4 {
                assert!(
                    actual[channel].abs_diff(pixel[channel]) <= 1,
                    "Preview differs from export at {px},{py}, channel {channel}: {actual:?} / {pixel:?}"
                );
            }
        }
    }

    #[test]
    fn incremental_brush_matches_export_through_growth_overlap_and_fractional_coordinates() {
        for kind in [MarkKind::Pen, MarkKind::Highlighter] {
            for width in [3.0, 18.0, 23.25] {
                let mut mark = Mark {
                    kind,
                    points: vec![[120.25, 90.5]],
                    width,
                    color: [
                        244,
                        37,
                        48,
                        if kind == MarkKind::Highlighter {
                            75
                        } else {
                            255
                        },
                    ],
                };
                let mut raster = Raster::new(&mark);
                assert_matches_export(&mark, &raster);
                let mut partial = 0;
                for point in [
                    [123.5, 91.0],
                    [127.5, 93.0],
                    [126.5, 91.0],
                    [120.25, 90.5],
                    [340.0, 260.0],
                    [-30.0, -20.0],
                    [8.5, 160.5],
                ] {
                    let before = mark.clone();
                    let old_image = raster.image.clone();
                    mark.points.push(point);
                    let change = raster.update(&before, &mark);
                    assert_matches_export(&mark, &raster);
                    if let Change::Partial([x, y, width, height]) = change {
                        partial += 1;
                        for (px, py, pixel) in raster.image.enumerate_pixels() {
                            if px < x || py < y || px >= x + width || py >= y + height {
                                assert_eq!(
                                    pixel,
                                    old_image.get_pixel(px, py),
                                    "Changed pixels outside the GPU upload"
                                );
                            }
                        }
                    }
                }
                assert!(partial >= 2);
                let before = mark.clone();
                mark.points.truncate(2);
                assert!(matches!(raster.update(&before, &mark), Change::Full));
                assert_matches_export(&mark, &raster);
                let before = mark.clone();
                mark.color = [20, 80, 220, 75];
                raster.update(&before, &mark);
                assert_matches_export(&mark, &raster);
            }
        }
    }
}
