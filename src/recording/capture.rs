use super::Region;
use anyhow::{Context, Result, bail};
use std::{mem::size_of, slice};
use windows::Win32::{
    Foundation::POINT,
    Graphics::Gdi::*,
    UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
};

pub struct DesktopFrames {
    screen: HDC,
    memory: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pixels: *mut u8,
    region: Region,
    size: [u32; 2],
}
impl DesktopFrames {
    pub fn new(region: Region, size: [u32; 2]) -> Result<Self> {
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let screen = GetDC(None);
            if screen.is_invalid() {
                bail!("Не удалось открыть захват экрана");
            }
            let memory = CreateCompatibleDC(Some(screen));
            if memory.is_invalid() {
                ReleaseDC(None, screen);
                bail!("Не удалось создать буфер видео");
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: size[0] as i32,
                    biHeight: -(size[1] as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut pixels = std::ptr::null_mut();
            let bitmap =
                match CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut pixels, None, 0) {
                    Ok(bitmap) => bitmap,
                    Err(error) => {
                        let _ = DeleteDC(memory);
                        ReleaseDC(None, screen);
                        return Err(error.into());
                    }
                };
            let previous = SelectObject(memory, bitmap.into());
            Ok(Self {
                screen,
                memory,
                bitmap,
                previous,
                pixels: pixels.cast(),
                region,
                size,
            })
        }
    }

    pub fn move_to(&mut self, position: [i32; 2]) {
        [self.region.x, self.region.y] = position;
    }

    pub fn frame(&mut self, cursor: bool, composite: impl FnOnce(&mut [u8])) -> Result<&mut [u8]> {
        unsafe {
            // Odd MP4 sizes are padded at the right/bottom, never stretched.
            std::ptr::write_bytes(
                self.pixels,
                0,
                self.size[0] as usize * self.size[1] as usize * 4,
            );
            BitBlt(
                self.memory,
                0,
                0,
                self.region.width as i32,
                self.region.height as i32,
                Some(self.screen),
                self.region.x,
                self.region.y,
                SRCCOPY | CAPTUREBLT,
            )
            .context("Не удалось получить видеокадр")?;
            // Finish GDI writes before touching the DIB from the CPU. Draw the
            // cursor last so annotations and the halo cannot tint its pixels.
            let _ = GdiFlush();
            composite(slice::from_raw_parts_mut(
                self.pixels,
                self.size[0] as usize * self.size[1] as usize * 4,
            ));
            if cursor && let Some(cursor) = crate::native::CapturedCursor::current()? {
                cursor.draw(
                    self.memory,
                    POINT {
                        x: self.region.x,
                        y: self.region.y,
                    },
                )?;
            }
            let _ = GdiFlush();
            Ok(slice::from_raw_parts_mut(
                self.pixels,
                self.size[0] as usize * self.size[1] as usize * 4,
            ))
        }
    }
}
impl Drop for DesktopFrames {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.memory, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.memory);
            ReleaseDC(None, self.screen);
        }
    }
}
