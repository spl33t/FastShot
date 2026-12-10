use anyhow::{Context, Result, bail};
use image::{Rgba, RgbaImage};
use windows::{
    Globalization::Language,
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::System::{
        Com::{CO_MTA_USAGE_COOKIE, CoDecrementMTAUsage, CoIncrementMTAUsage},
        WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    },
    core::HSTRING,
};

/// Keep the process MTA alive while windows-rs caches agile activation factories.
/// The UI thread remains free to use the STA required by desktop shell dialogs.
pub struct Runtime(CO_MTA_USAGE_COOKIE);
impl Runtime {
    pub fn new() -> Result<Self> {
        Ok(Self(unsafe { CoIncrementMTAUsage()? }))
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe {
            let _ = CoDecrementMTAUsage(self.0);
        }
    }
}

struct Apartment;
impl Apartment {
    fn new() -> Result<Self> {
        // Every caller runs OCR on its own worker thread, outside the UI apartment.
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            RoUninitialize();
        }
    }
}

#[derive(Clone)]
pub struct OcrLanguage {
    pub tag: String,
    pub name: String,
}

pub fn languages() -> Result<Vec<OcrLanguage>> {
    let _apartment = Apartment::new()?;
    let languages = OcrEngine::AvailableRecognizerLanguages()?;
    let mut result = Vec::new();
    for index in 0..languages.Size()? {
        let language = languages.GetAt(index)?;
        result.push(OcrLanguage {
            tag: language.LanguageTag()?.to_string(),
            name: language.NativeName()?.to_string(),
        });
    }
    Ok(result)
}

pub fn recognize(image: &RgbaImage, language_tag: &str) -> Result<String> {
    let _apartment = Apartment::new()?;
    let image = prepare_image(image, OcrEngine::MaxImageDimension()?)?;
    let language = Language::CreateLanguage(&HSTRING::from(language_tag))?;
    let engine = OcrEngine::TryCreateFromLanguage(&language)
        .context("Для выбранного языка не установлен компонент распознавания Windows")?;
    let mut bgra = image.as_raw().clone();
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    let writer = DataWriter::new()?;
    writer.WriteBytes(&bgra)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Bgra8,
        image.width() as i32,
        image.height() as i32,
    )?;
    let result = engine.RecognizeAsync(&bitmap)?.get()?;
    let lines = result.Lines()?;
    let mut text = Vec::new();
    for index in 0..lines.Size()? {
        text.push(lines.GetAt(index)?.Text()?.to_string());
    }
    Ok(text.join("\n"))
}

fn prepare_image(source: &RgbaImage, maximum: u32) -> Result<RgbaImage> {
    if source.width() == 0 || source.height() == 0 {
        bail!("Снимок пуст")
    }
    if maximum < 64 {
        bail!("Неподдерживаемый максимальный размер OCR: {maximum}")
    }
    // Windows OCR silently returns no text when either image dimension is below
    // 40 pixels. Scale glyphs independently of the selection's whitespace, then
    // add a quiet border without changing the screenshot or its exported crop.
    const BORDER: u32 = 16;
    let available = maximum - BORDER * 2;
    let scale = (available as f64 / source.width().max(source.height()) as f64).min(4.0);
    let width = ((source.width() as f64 * scale).round() as u32).clamp(1, available);
    let height = ((source.height() as f64 * scale).round() as u32).clamp(1, available);
    let resized =
        image::imageops::resize(source, width, height, image::imageops::FilterType::Lanczos3);
    let corners = [
        source.get_pixel(0, 0),
        source.get_pixel(source.width() - 1, 0),
        source.get_pixel(0, source.height() - 1),
        source.get_pixel(source.width() - 1, source.height() - 1),
    ];
    let mut background = [0, 0, 0, 255];
    for channel in 0..3 {
        let mut values = corners.map(|pixel| pixel[channel]);
        values.sort_unstable();
        background[channel] = values[2];
    }
    let mut output = RgbaImage::from_pixel(
        (width + BORDER * 2).max(64),
        (height + BORDER * 2).max(64),
        Rgba(background),
    );
    let x = (output.width() - width) / 2;
    let y = (output.height() - height) / 2;
    image::imageops::overlay(&mut output, &resized, x as i64, y as i64);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_dark_crops_get_a_quiet_border_without_modifying_the_source() {
        let mut source = RgbaImage::from_pixel(24, 8, Rgba([28, 30, 34, 255]));
        // A foreground pixel in one corner must not turn the whole border white.
        source.put_pixel(0, 0, Rgba([255; 4]));
        source.put_pixel(12, 4, Rgba([255; 4]));
        let original = source.clone();
        let prepared = prepare_image(&source, 2600).unwrap();
        assert_eq!(prepared.dimensions(), (128, 64));
        assert_eq!(*prepared.get_pixel(0, 0), Rgba([28, 30, 34, 255]));
        assert_eq!(*prepared.get_pixel(127, 63), Rgba([28, 30, 34, 255]));
        assert!(prepared.pixels().any(|pixel| pixel[0] > 200));
        assert_eq!(source, original);
    }

    #[test]
    fn extreme_aspect_ratios_stay_inside_the_ocr_limit_with_nonzero_content() {
        for (width, height) in [(800, 2), (2, 800), (1, 1)] {
            let prepared =
                prepare_image(&RgbaImage::from_pixel(width, height, Rgba([255; 4])), 128).unwrap();
            assert!((64..=128).contains(&prepared.width()));
            assert!((64..=128).contains(&prepared.height()));
            assert!(prepared.pixels().all(|pixel| *pixel == Rgba([255; 4])));
        }
    }

    #[test]
    fn invalid_images_and_limits_return_errors_instead_of_panicking() {
        assert!(prepare_image(&RgbaImage::new(0, 10), 2600).is_err());
        assert!(prepare_image(&RgbaImage::new(10, 0), 2600).is_err());
        assert!(prepare_image(&RgbaImage::new(10, 10), 32).is_err());
    }
}
