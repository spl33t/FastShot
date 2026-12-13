use anyhow::{Context, Result, bail};
use base64::prelude::*;
use image::{ImageEncoder, RgbaImage};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const MAX_SIDE: u32 = 1600;
const PAGE: &str = include_str!("image_search.html");
const PREFIX: &str = "FastShot-Lens-";
static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

fn page(image: &RgbaImage) -> Result<String> {
    if image.width() == 0 || image.height() == 0 {
        bail!("Нет изображения для поиска");
    }
    let image = if image.width().max(image.height()) > MAX_SIDE {
        let longest = image.width().max(image.height()) as u64;
        let width = (image.width() as u64 * MAX_SIDE as u64 / longest).max(1) as u32;
        let height = (image.height() as u64 * MAX_SIDE as u64 / longest).max(1) as u32;
        image::imageops::thumbnail(image, width, height)
    } else {
        image.clone()
    };
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        image.as_raw(),
        image.width(),
        image.height(),
        image::ExtendedColorType::Rgba8,
    )?;
    let payload = serde_json::json!({"png": BASE64_STANDARD.encode(png), "width": image.width(), "height": image.height()});
    Ok(PAGE.replace("__FASTSHOT_PAYLOAD__", &payload.to_string()))
}

fn cache_directory() -> PathBuf {
    std::env::temp_dir().join("FastShot").join("image-search")
}

fn cleanup(directory: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|extension| extension != "html")
            || !entry.file_name().to_string_lossy().starts_with(PREFIX)
            || !entry.file_type().is_ok_and(|kind| kind.is_file())
        {
            continue;
        }
        if entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > Duration::from_secs(24 * 60 * 60))
        {
            let _ = fs::remove_file(path);
        }
    }
}

fn prepare_in(image: &RgbaImage, directory: &Path) -> Result<String> {
    let html = page(image)?;
    fs::create_dir_all(directory).context("Не удалось подготовить поиск по картинке")?;
    let now = SystemTime::now();
    cleanup(directory, now);
    let stamp = now.duration_since(UNIX_EPOCH)?.as_nanos();
    let number = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
    let path = directory.join(format!("{PREFIX}{stamp}-{number}.html"));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    if let Err(error) = file.write_all(html.as_bytes()) {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(error.into());
    }
    drop(file);
    let url = url::Url::from_file_path(&path)
        .map_err(|_| anyhow::anyhow!("Не удалось открыть поиск в браузере"))?;
    Ok(url.into())
}

pub fn prepare(image: &RgbaImage) -> Result<String> {
    // The browser submits the image and follows Google's redirect itself.
    // A result URL created by a separate WinHTTP session can be invalid there.
    prepare_in(image, &cache_directory())
}

pub fn smoke_check(directory: Option<&Path>) -> Result<()> {
    let image = RgbaImage::from_fn(160, 120, |x, y| {
        image::Rgba(if x < 80 && y < 80 {
            [70, 120, 220, 255]
        } else {
            [240, 160, 70, 255]
        })
    });
    let url = match directory {
        Some(directory) => prepare_in(&image, directory)?,
        None => prepare(&image)?,
    };
    println!("{url}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_form_contains_the_actual_png_and_uses_a_navigation_post_with_correct_dimensions() {
        for (size, expected) in [([320, 200], [320, 200]), ([3200, 1200], [1600, 600])] {
            let image = RgbaImage::from_pixel(size[0], size[1], image::Rgba([20, 120, 200, 255]));
            let html = page(&image).unwrap();
            let start = html
                .find("<script id=\"payload\" type=\"application/json\">")
                .unwrap()
                + "<script id=\"payload\" type=\"application/json\">".len();
            let end = html[start..].find("</script>").unwrap() + start;
            let payload: serde_json::Value = serde_json::from_str(&html[start..end]).unwrap();
            let png = BASE64_STANDARD
                .decode(payload["png"].as_str().unwrap())
                .unwrap();
            let decoded = image::load_from_memory(&png).unwrap().to_rgba8();
            assert_eq!([decoded.width(), decoded.height()], expected);
            assert_eq!(decoded.get_pixel(0, 0).0, [20, 120, 200, 255]);
            assert_eq!(payload["width"].as_u64(), Some(expected[0] as u64));
            assert_eq!(payload["height"].as_u64(), Some(expected[1] as u64));
            assert!(
                html.contains("method=\"post\"")
                    && html.contains("multipart/form-data")
                    && html.contains("form.submit()")
            );
            assert!(html.contains("https://lens.google.com/v3/upload"));
            assert!(!html.contains("fetch(") && !html.contains("vsrid="));
        }
        assert!(page(&RgbaImage::new(0, 0)).is_err());
    }

    #[test]
    fn each_request_gets_a_separate_local_page_and_cleanup_preserves_other_files() {
        let directory = crate::settings::tests::directory("lens bridge # русский");
        fs::create_dir_all(&directory).unwrap();
        let unrelated = directory.join("keep.html");
        fs::write(&unrelated, "user data").unwrap();
        let image = RgbaImage::from_pixel(2, 2, image::Rgba([70, 120, 220, 255]));
        let first = prepare_in(&image, &directory).unwrap();
        let second = prepare_in(&image, &directory).unwrap();
        assert_ne!(first, second);
        let first_path = url::Url::parse(&first).unwrap().to_file_path().unwrap();
        assert!(first_path.is_file());
        assert!(
            fs::read_to_string(&first_path)
                .unwrap()
                .contains("encoded_image")
        );
        cleanup(
            &directory,
            SystemTime::now() + Duration::from_secs(25 * 60 * 60),
        );
        assert!(!first_path.exists());
        assert_eq!(fs::read_to_string(unrelated).unwrap(), "user data");
        fs::remove_dir_all(directory).unwrap();
    }
}
