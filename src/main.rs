#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod capture_input;
mod document;
mod native;
mod ocr;
mod ocr_selection;
mod overlay_layout;

use anyhow::{Context, Result, bail};
use document::{Document, Fonts, TextNote};
use image::{Rgba, RgbaImage};

fn smoke_check() -> Result<()> {
    let fonts = Fonts::load()?;
    std::fs::create_dir_all("artifacts")?;
    let mut document = Document::new(document::demo_image(&fonts));
    document.notes.push(TextNote {
        x: 470.0,
        y: 510.0,
        text: "Редактируемая надпись\nЖирный текст и фон".into(),
        size: 30.0,
        bold: true,
        ..Default::default()
    });
    document.flatten(&fonts).save("artifacts/demo.png")?;
    println!("PNG export: OK (artifacts/demo.png)");
    let languages = std::thread::spawn(ocr::languages).join().unwrap()?;
    for (tag, sample, expected) in [
        ("ru", "Проверка распознавания текста", "распознавания"),
        ("en-US", "Screen capture text recognition", "recognition"),
    ] {
        if !languages.iter().any(|language| language.tag == tag) {
            println!("OCR {tag}: SKIP (language not installed)");
            continue;
        }
        let mut sample_image = RgbaImage::from_pixel(1000, 130, Rgba([255, 255, 255, 255]));
        let text = TextNote {
            text: sample.into(),
            size: 48.0,
            color: [0, 0, 0, 255],
            background: None,
            ..Default::default()
        };
        document::composite(&mut sample_image, &text.rasterize(&fonts), 20, 20);
        let result = std::thread::spawn(move || ocr::recognize(&sample_image, tag))
            .join()
            .unwrap()?;
        println!("OCR {tag}: {result}");
        if !result.to_lowercase().contains(expected) {
            bail!("OCR smoke check failed for {tag}")
        }
        let small_image = TextNote {
            text: sample.into(),
            size: 14.0,
            color: [0, 0, 0, 255],
            background: Some([255; 4]),
            ..Default::default()
        }
        .rasterize(&fonts);
        let (width, height) = small_image.dimensions();
        let recognized = std::thread::spawn(move || ocr::recognize_words(&small_image, tag))
            .join()
            .unwrap()?;
        if height >= 40 || !recognized.text().to_lowercase().contains(expected) {
            bail!("Small-crop OCR smoke check failed for {tag}")
        }
        let words: Vec<_> = recognized
            .lines
            .iter()
            .flat_map(|line| &line.words)
            .collect();
        if words.is_empty()
            || words.iter().any(|word| {
                let [x, y, w, h] = word.bounds;
                x < 0.0
                    || y < 0.0
                    || w <= 0.0
                    || h <= 0.0
                    || x + w > width as f32 + 0.01
                    || y + h > height as f32 + 0.01
            })
        {
            bail!("OCR word coordinates fall outside the source image for {tag}")
        }
        println!(
            "Small-crop OCR {tag}: OK ({width} x {height}, {} words mapped to source coordinates)",
            words.len()
        );
    }
    let capture = native::capture_desktop().context("Desktop capture smoke check failed")?;
    if capture.image.width() == 0 || capture.image.height() == 0 {
        bail!("Desktop capture is empty")
    }
    println!(
        "Desktop capture: OK ({} x {}, image not saved)",
        capture.image.width(),
        capture.image.height()
    );
    Ok(())
}

fn run() -> Result<()> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let demo = arguments.iter().any(|argument| argument == "--demo");
    let capture_mode = arguments.iter().any(|argument| argument == "--capture");
    let smoke = arguments.iter().any(|argument| argument == "--smoke-check");
    if !demo && !capture_mode && !smoke {
        return native::run_tray();
    }
    let _ocr_runtime = ocr::Runtime::new()?;
    if arguments.iter().any(|argument| argument == "--smoke-check") {
        return smoke_check();
    }
    // Reserve Escape before capturing the desktop or initializing the UI.
    let capture_input = capture_input::CaptureInput::new()?;
    // Freeze the desktop before creating any overlay windows.
    let mut capture = native::capture_desktop()?;
    let fonts = Fonts::load()?;
    if demo {
        capture.image = document::demo_image(&fonts);
    }
    let languages = std::thread::spawn(ocr::languages)
        .join()
        .unwrap()
        .unwrap_or_default();
    if capture_input.take_escapes() > 0 {
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([64.0, 64.0])
            .with_decorations(false)
            .with_resizable(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_visible(false),
        ..Default::default()
    };
    eframe::run_native(
        "FastShot Overlay",
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::ScreenText::new(
                cc,
                capture,
                fonts,
                languages,
                demo,
                capture_input,
            )))
        }),
    )
    .map_err(|error| anyhow::anyhow!(error.to_string()))
}

fn main() {
    if let Err(error) = run() {
        if std::env::args().any(|argument| argument == "--smoke-check") {
            eprintln!("{error:#}");
        } else {
            native::show_error(&format!("{error:#}"));
        }
        std::process::exit(1);
    }
}
