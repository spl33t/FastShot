#[allow(dead_code)]
#[path = "../src/document.rs"]
mod document;
#[allow(dead_code)]
#[path = "../src/ocr.rs"]
mod ocr;
#[allow(dead_code)]
#[path = "../src/steps.rs"]
mod steps;

use anyhow::Result;
use document::{Fonts, TextNote};
use image::{Rgba, RgbaImage};
use std::{path::PathBuf, time::Instant};

fn main() -> Result<()> {
    let output = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or("artifacts/ocr-quality".into()),
    );
    std::fs::create_dir_all(&output)?;
    let _runtime = ocr::Runtime::new()?;
    let fonts = Fonts::load()?;
    let languages = ocr::languages()?;
    println!("language,size,background,height,result,milliseconds");
    for (language, text) in [
        ("en-US", "Small text example 12345"),
        ("ru", "Мелкий текст пример 12345"),
    ] {
        if !languages.iter().any(|item| item.tag == language) {
            continue;
        }
        for size in [10.0_f32, 14.0, 20.0] {
            for dark in [false, true] {
                let background = if dark { [28, 30, 34, 255] } else { [255; 4] };
                let foreground = if dark {
                    [245, 245, 245, 255]
                } else {
                    [15, 15, 15, 255]
                };
                let raster = TextNote {
                    text: text.into(),
                    size,
                    color: foreground,
                    background: Some(background),
                    ..Default::default()
                }
                .rasterize(&fonts);
                for height in [raster.height(), 39, 40, 64] {
                    let mut image =
                        RgbaImage::from_pixel(raster.width() + 8, height, Rgba(background));
                    image::imageops::overlay(
                        &mut image,
                        &raster,
                        4,
                        ((height - raster.height()) / 2) as i64,
                    );
                    let name = format!(
                        "{language}-{}-{}-{height}",
                        size as u32,
                        if dark { "dark" } else { "light" }
                    );
                    image.save(output.join(format!("{name}.png")))?;
                    std::fs::write(output.join(format!("{name}.txt")), text)?;
                    let started = Instant::now();
                    let result = ocr::recognize(&image, language)
                        .unwrap_or_else(|error| format!("ERROR {error}"));
                    println!(
                        "{language},{size},{},{height},{:?},{}",
                        if dark { "dark" } else { "light" },
                        result,
                        started.elapsed().as_millis()
                    );
                }
            }
        }
    }
    Ok(())
}
