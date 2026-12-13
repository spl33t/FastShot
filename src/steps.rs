use crate::document::Fonts;
use ab_glyph::{Font, PxScale, ScaleFont, point};
use image::{Rgba, RgbaImage};

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub center: [f32; 2],
    pub diameter: f32,
    pub color: [u8; 4],
}

impl Step {
    pub fn origin(&self, size: [u32; 2]) -> [f32; 2] {
        [
            (self.center[0] - size[0] as f32 * 0.5).round(),
            (self.center[1] - size[1] as f32 * 0.5).round(),
        ]
    }

    /// The number comes from the document order, so deletion leaves no gaps.
    /// Both the canvas and PNG export use this raster.
    pub fn rasterize(&self, number: usize, fonts: &Fonts) -> RgbaImage {
        let diameter = self.diameter.clamp(16.0, 160.0);
        let side = diameter.ceil() as u32 + 2;
        let center = side as f32 * 0.5;
        let mut image = RgbaImage::new(side, side);
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            let distance = (x as f32 + 0.5 - center).hypot(y as f32 + 0.5 - center);
            let coverage = (diameter * 0.5 + 0.5 - distance).clamp(0.0, 1.0);
            *pixel = Rgba([
                self.color[0],
                self.color[1],
                self.color[2],
                (coverage * 255.0).round() as u8,
            ]);
        }

        let font = &fonts.0[0].bold;
        let text = number.to_string();
        let initial = font.as_scaled(PxScale::from(diameter * 0.72));
        let width: f32 = text
            .chars()
            .map(|ch| initial.h_advance(initial.glyph_id(ch)))
            .sum();
        let size = diameter * 0.72 * (diameter * 0.72 / width.max(1.0)).min(1.0);
        let scaled = font.as_scaled(PxScale::from(size));
        let mut x = 0.0;
        let mut glyphs = Vec::new();
        for character in text.chars() {
            let id = scaled.glyph_id(character);
            if let Some(glyph) =
                font.outline_glyph(id.with_scale_and_position(scaled.scale(), point(x, 0.0)))
            {
                glyphs.push(glyph);
            }
            x += scaled.h_advance(id);
        }
        let min_x = glyphs
            .iter()
            .map(|g| g.px_bounds().min.x)
            .fold(f32::INFINITY, f32::min);
        let min_y = glyphs
            .iter()
            .map(|g| g.px_bounds().min.y)
            .fold(f32::INFINITY, f32::min);
        let max_x = glyphs
            .iter()
            .map(|g| g.px_bounds().max.x)
            .fold(f32::NEG_INFINITY, f32::max);
        let max_y = glyphs
            .iter()
            .map(|g| g.px_bounds().max.y)
            .fold(f32::NEG_INFINITY, f32::max);
        let offset_x = (center - (min_x + max_x) * 0.5).round();
        let offset_y = (center - (min_y + max_y) * 0.5).round();
        // Choose readable digits for both light and dark user-selected fills.
        let luminance =
            299 * self.color[0] as u32 + 587 * self.color[1] as u32 + 114 * self.color[2] as u32;
        let foreground = if luminance >= 150_000 { 0.0 } else { 255.0 };
        for glyph in glyphs {
            let bounds = glyph.px_bounds();
            glyph.draw(|gx, gy, coverage| {
                let px = bounds.min.x as i32 + offset_x as i32 + gx as i32;
                let py = bounds.min.y as i32 + offset_y as i32 + gy as i32;
                if px >= 0 && py >= 0 && px < side as i32 && py < side as i32 {
                    let pixel = image.get_pixel_mut(px as u32, py as u32);
                    for channel in &mut pixel.0[..3] {
                        *channel = (*channel as f32 * (1.0 - coverage) + foreground * coverage)
                            .round() as u8;
                    }
                }
            });
        }
        image
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_numbers_fit_and_contrast_on_light_and_dark_circles() {
        let fonts = Fonts::load().unwrap();
        for color in [[244, 37, 48, 255], [255, 240, 80, 255]] {
            for diameter in [16.0, 36.0, 120.0] {
                let step = Step {
                    center: [0.0; 2],
                    diameter,
                    color,
                };
                for number in [1, 9, 10, 99, 100, 999] {
                    let image = step.rasterize(number, &fonts);
                    let side = image.width();
                    assert_eq!(image.height(), side);
                    assert_eq!(image.get_pixel(0, 0)[3], 0);
                    assert!(
                        image.pixels().any(|p| p[3] > 0 && p[3] < 255),
                        "Circle edges are antialiased"
                    );
                    let digits: Vec<_> = image
                        .enumerate_pixels()
                        .filter(|(_, _, p)| p[3] == 255 && p.0[..3] != color[..3])
                        .map(|(x, y, _)| (x, y))
                        .collect();
                    assert!(
                        !digits.is_empty(),
                        "No readable digits for {number} at {diameter}px"
                    );
                    assert!(
                        image
                            .pixels()
                            .any(|p| p[3] == 255 && p[1].abs_diff(color[1]) >= 80),
                        "Digits need visible contrast"
                    );
                    let min_x = digits.iter().map(|p| p.0).min().unwrap();
                    let max_x = digits.iter().map(|p| p.0).max().unwrap();
                    let min_y = digits.iter().map(|p| p.1).min().unwrap();
                    let max_y = digits.iter().map(|p| p.1).max().unwrap();
                    assert!(min_x > 0 && min_y > 0 && max_x < side - 1 && max_y < side - 1);
                    assert!((min_x as f32 + max_x as f32 + 1.0 - side as f32).abs() <= 3.0);
                    assert!(
                        (min_y as f32 + max_y as f32 + 1.0 - side as f32).abs() <= 3.0,
                        "Number {number}, diameter {diameter}, fill {color:?}, ink y={min_y}..{max_y}, side={side}"
                    );
                }
            }
        }
    }
}
