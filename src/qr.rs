use image::RgbaImage;

#[derive(Clone, Debug)]
pub struct Code {
    pub text: String,
    /// x, y, width and height in the original crop, just like OCR word bounds.
    pub bounds: [f32; 4],
}

impl Code {
    pub fn web_url(&self) -> Option<String> {
        let text = self.text.trim();
        if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return None;
        }
        let url = url::Url::parse(text).ok()?;
        (matches!(url.scheme(), "http" | "https") && url.has_host()).then(|| url.into())
    }
}

/// Decode both ordinary and light-on-dark QR codes without changing the source.
pub fn recognize(source: &RgbaImage) -> Vec<Code> {
    // The smallest standard QR grid is 21 by 21 modules.
    if source.width() < 21 || source.height() < 21 {
        return Vec::new();
    }
    let gray = image::imageops::grayscale(source);
    let mut codes: Vec<Code> = Vec::new();
    for inverted in [false, true] {
        let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(
            gray.width() as usize,
            gray.height() as usize,
            |x, y| {
                let value = gray.get_pixel(x as u32, y as u32)[0];
                if inverted { 255 - value } else { value }
            },
        );
        for grid in prepared.detect_grids() {
            let Ok((_, text)) = grid.decode() else {
                continue;
            };
            if text.is_empty() {
                continue;
            }
            let left = (grid.bounds.iter().map(|p| p.x).min().unwrap() as f32)
                .clamp(0.0, source.width() as f32);
            let top = (grid.bounds.iter().map(|p| p.y).min().unwrap() as f32)
                .clamp(0.0, source.height() as f32);
            let right = (grid.bounds.iter().map(|p| p.x).max().unwrap() as f32)
                .clamp(left, source.width() as f32);
            let bottom = (grid.bounds.iter().map(|p| p.y).max().unwrap() as f32)
                .clamp(top, source.height() as f32);
            let bounds = [left, top, right - left, bottom - top];
            // A second pass may find the same physical code. Keep separate codes
            // containing identical text when they occupy different locations.
            if bounds[2] > 0.0
                && bounds[3] > 0.0
                && !codes.iter().any(|code| {
                    code.text == text
                        && code
                            .bounds
                            .iter()
                            .zip(bounds)
                            .all(|(a, b)| (a - b).abs() < 3.0)
                })
            {
                codes.push(Code { text, bounds });
            }
        }
    }
    codes.sort_by(|a, b| {
        a.bounds[1]
            .total_cmp(&b.bounds[1])
            .then(a.bounds[0].total_cmp(&b.bounds[0]))
    });
    codes
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use image::Rgba;
    use qrcode::{Color, QrCode};

    pub(crate) fn sample(text: &str, scale: u32) -> RgbaImage {
        let code = QrCode::new(text.as_bytes()).unwrap();
        let size = (code.width() as u32 + 8) * scale;
        RgbaImage::from_fn(size, size, |x, y| {
            let x = (x / scale) as isize - 4;
            let y = (y / scale) as isize - 4;
            let dark = x >= 0
                && y >= 0
                && x < code.width() as isize
                && y < code.width() as isize
                && code[(x as usize, y as usize)] == Color::Dark;
            Rgba(if dark { [0, 0, 0, 255] } else { [255; 4] })
        })
    }

    #[test]
    fn decodes_urls_unicode_and_multiline_payloads_at_small_sizes() {
        for text in [
            "https://example.com/qr?x=1&y=2",
            "Привет, FastShot!\nВторая строка",
            "WIFI:T:WPA;S:Home;P:password;;",
        ] {
            for scale in [2, 5] {
                let image = sample(text, scale);
                let original = image.clone();
                let codes = recognize(&image);
                assert_eq!(codes.len(), 1, "{text} at scale {scale}");
                assert_eq!(codes[0].text, text);
                let [x, y, w, h] = codes[0].bounds;
                assert!(x > 0.0 && y > 0.0 && w > 0.0 && h > 0.0);
                assert!(x + w <= image.width() as f32 && y + h <= image.height() as f32);
                assert_eq!(image, original);
            }
        }
    }

    #[test]
    fn decodes_rotated_and_inverted_codes() {
        let text = "https://example.com/rotated";
        let image = sample(text, 4);
        for mut image in [image.clone(), image::imageops::rotate90(&image)] {
            image::imageops::invert(&mut image);
            let codes = recognize(&image);
            assert_eq!(codes.len(), 1);
            assert_eq!(codes[0].text, text);
        }
    }

    #[test]
    fn finds_multiple_codes_and_keeps_repeated_payloads_at_distinct_positions() {
        let qr = sample("https://example.com/repeated", 3);
        let mut image = RgbaImage::from_pixel(qr.width() * 3, qr.height() + 40, Rgba([255; 4]));
        image::imageops::overlay(&mut image, &qr, 10, 20);
        image::imageops::overlay(&mut image, &qr, (qr.width() * 2) as i64, 20);
        let codes = recognize(&image);
        assert_eq!(codes.len(), 2);
        assert_eq!(codes[0].text, codes[1].text);
        assert!(codes[0].bounds[0] < codes[1].bounds[0]);
    }

    #[test]
    fn blank_empty_and_incomplete_codes_return_no_results() {
        for image in [
            RgbaImage::new(0, 100),
            RgbaImage::new(100, 0),
            RgbaImage::from_pixel(100, 100, Rgba([255; 4])),
            image::imageops::crop_imm(&sample("incomplete", 4), 0, 0, 60, 60).to_image(),
        ] {
            assert!(recognize(&image).is_empty());
        }
    }

    #[test]
    fn only_complete_http_and_https_payloads_offer_a_browser_action() {
        for (text, expected) in [
            (
                "https://example.com/a?b=c",
                Some("https://example.com/a?b=c"),
            ),
            (" HTTP://example.com ", Some("http://example.com/")),
            ("WIFI:T:WPA;S:Home;P:password;;", None),
            ("javascript:alert(1)", None),
            ("file:///C:/Windows/explorer.exe", None),
            ("ms-settings:privacy", None),
            ("https://", None),
            ("example.com", None),
            ("text\nhttps://example.com", None),
            ("https://exam\nple.com", None),
        ] {
            let code = Code {
                text: text.into(),
                bounds: [0.0; 4],
            };
            assert_eq!(code.web_url().as_deref(), expected, "{text}");
        }
    }
}
