use anyhow::{Context, Result, bail};
use image::RgbaImage;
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
    let language = Language::CreateLanguage(&HSTRING::from(language_tag))?;
    let engine = OcrEngine::TryCreateFromLanguage(&language)
        .context("Для выбранного языка не установлен компонент распознавания Windows")?;
    let maximum = OcrEngine::MaxImageDimension()?;
    let resized;
    let image = if image.width().max(image.height()) > maximum {
        resized = image::DynamicImage::ImageRgba8(image.clone())
            .resize(maximum, maximum, image::imageops::FilterType::Lanczos3)
            .to_rgba8();
        &resized
    } else {
        image
    };
    if image.width() == 0 || image.height() == 0 {
        bail!("Снимок пуст")
    }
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
