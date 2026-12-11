use anyhow::{Context, Result};
use image::RgbaImage;
use std::borrow::Cow;

pub fn copy_image(image: &RgbaImage) -> Result<()> {
    arboard::Clipboard::new()
        .and_then(|mut clipboard| {
            clipboard.set_image(arboard::ImageData {
                width: image.width() as usize,
                height: image.height() as usize,
                bytes: Cow::Borrowed(image.as_raw()),
            })
        })
        .context("Не удалось скопировать снимок в буфер обмена")
}

pub fn copy_text(text: &str) -> Result<()> {
    arboard::Clipboard::new()
        .and_then(|mut clipboard| clipboard.set_text(text))
        .context("Не удалось скопировать текст в буфер обмена")
}
