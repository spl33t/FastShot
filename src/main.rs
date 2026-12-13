#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod brush_cursor;
mod capture_input;
mod clipboard;
mod copy_notification;
mod document;
mod image_search;
mod installation;
mod memory_profile;
mod native;
mod ocr;
mod ocr_selection;
mod overlay_layout;
mod overlay_window;
mod qr;
mod recording;
mod settings;
mod settings_window;
mod steps;
mod stroke_preview;
mod translation;
mod updates;
mod window_stack;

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
    if arguments.first().map(String::as_str) == Some("--image-search-smoke-check") {
        return image_search::smoke_check(arguments.get(1).map(std::path::Path::new));
    }
    if arguments.first().map(String::as_str) == Some("--notification-preview") {
        let directory = arguments
            .get(1)
            .context("Укажите папку предпросмотра уведомлений")?;
        return copy_notification::preview(std::path::Path::new(directory));
    }
    if arguments.first().map(String::as_str) == Some("--recording-device-list") {
        let devices = recording::microphones()?;
        println!(
            "{}",
            serde_json::to_string(
                &devices
                    .iter()
                    .map(|device| serde_json::json!({"id": device.id, "name": device.name}))
                    .collect::<Vec<_>>()
            )?
        );
        return Ok(());
    }
    if arguments.first().map(String::as_str) == Some("--recording-smoke-check") {
        let output = arguments
            .get(1)
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| "artifacts/recording-encoders".into());
        return recording::encoding_smoke_check(&output);
    }
    #[cfg(feature = "memory-profile")]
    if arguments.first().map(String::as_str) == Some("--memory-graphics-probe") {
        return memory_profile::graphics_probe();
    }
    if arguments.iter().any(|argument| argument == "--welcome") {
        return installation::welcome();
    }
    if arguments
        .iter()
        .any(|argument| argument == "--update-smoke-check")
    {
        return updates::smoke_check();
    }
    if arguments
        .iter()
        .any(|argument| argument == "--translation-smoke-check")
    {
        for (text, target) in [("Hello world", "ru"), ("Привет, мир", "en")] {
            let result = translation::translate(&translation::Input {
                text: text.into(),
                target,
            })?;
            if result.trim().is_empty() || result == text {
                bail!("No translation returned");
            }
            println!("Google Translate ({target}): {result}");
        }
        return Ok(());
    }
    let demo = arguments.iter().any(|argument| argument == "--demo");
    let capture_mode = arguments.iter().any(|argument| argument == "--capture");
    let detach = arguments.iter().any(|argument| argument == "--detach");
    let video = arguments.iter().any(|argument| argument == "--video");
    let smoke = arguments.iter().any(|argument| argument == "--smoke-check");
    if arguments.iter().any(|argument| argument == "--settings") {
        return settings_window::run();
    }
    let settings =
        memory_profile::within(memory_profile::Part::Settings, settings::Settings::load)?;
    settings.validate()?;
    memory_profile::mark("settings_ready");
    if arguments
        .iter()
        .any(|argument| argument == "--quick-capture")
    {
        return native::quick_capture(&settings);
    }
    if !demo && !capture_mode && !detach && !video && !smoke {
        return native::run_tray(settings, !installation::restarted());
    }
    let _ocr_runtime = memory_profile::within(memory_profile::Part::OcrRuntime, ocr::Runtime::new)?;
    memory_profile::mark("ocr_runtime_ready");
    if arguments.iter().any(|argument| argument == "--smoke-check") {
        return smoke_check();
    }
    // Reserve Escape before capturing the desktop or initializing the UI.
    let capture_input = memory_profile::within(
        memory_profile::Part::CaptureInput,
        capture_input::CaptureInput::new,
    )?;
    memory_profile::mark("capture_input_ready");
    // Freeze the desktop before creating any overlay windows.
    let mut capture = memory_profile::within(memory_profile::Part::Capture, || {
        native::capture_desktop_with_cursor(settings.include_cursor && !demo)
    })?;
    memory_profile::detail(
        "capture_ready",
        || serde_json::json!({"dimensions":capture.image.dimensions(),"image_capacity":capture.image.as_raw().capacity()}),
    );
    let fonts = memory_profile::within(memory_profile::Part::Fonts, Fonts::load)?;
    memory_profile::detail(
        "fonts_ready",
        || serde_json::json!({"source_bytes":fonts.0.iter().map(|f|f.bytes.capacity()+f.bold_bytes.capacity()).sum::<usize>()}),
    );
    if demo {
        capture.image = document::demo_image(&fonts);
    }
    let languages = std::thread::spawn(|| {
        memory_profile::within(memory_profile::Part::OcrLanguages, ocr::languages)
    })
    .join()
    .unwrap()
    .unwrap_or_default();
    memory_profile::mark("ocr_languages_ready");
    if capture_input.take_escapes() > 0 {
        return Ok(());
    }
    let host = memory_profile::within(memory_profile::Part::NativeWindows, || {
        overlay_window::OverlayHost::new(&capture)
    })?;
    memory_profile::mark("native_host_ready");
    let owner = host.window();
    let options = eframe::NativeOptions {
        viewport: host.viewport(&capture),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: overlay_window::renderer_options(),
        ..Default::default()
    };
    memory_profile::mark("before_eframe");
    let result = memory_profile::within(memory_profile::Part::Renderer, || {
        eframe::run_native(
            "FastShot",
            options,
            Box::new(move |cc| {
                memory_profile::gpu("gpu_renderer_ready", cc.wgpu_render_state.as_ref());
                Ok(Box::new(memory_profile::within(
                    memory_profile::Part::EditorState,
                    || {
                        app::ScreenText::new(
                            cc,
                            capture,
                            fonts,
                            languages,
                            demo,
                            capture_input,
                            owner,
                        )
                    },
                )?))
            }),
        )
    });
    memory_profile::mark("eframe_returned");
    result.map_err(|error| anyhow::anyhow!(error.to_string()))
}

fn main() {
    installation::bootstrap();
    memory_profile::mark("entry");
    let result = run();
    memory_profile::mark("run_finished");
    if let Err(error) = result {
        if std::env::args().any(|argument| {
            matches!(
                argument.as_str(),
                "--smoke-check"
                    | "--translation-smoke-check"
                    | "--image-search-smoke-check"
                    | "--update-smoke-check"
                    | "--recording-smoke-check"
                    | "--recording-device-list"
            )
        }) {
            eprintln!("{error:#}");
        } else {
            native::show_error(&format!("{error:#}"));
        }
        std::process::exit(1);
    }
}
