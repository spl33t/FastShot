//! The brush outline is an OS cursor, so its motion does not wait for a rendered frame.
use crate::native::NativeWindow;
use eframe::egui::{Pos2, Rect};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
        DeleteObject, ScreenToClient,
    },
    UI::{
        Input::KeyboardAndMouse::GetCapture,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            CreateIconIndirect, DestroyCursor, GetCursor, GetCursorPos, HCURSOR, HTCLIENT,
            ICONINFO, IDC_ARROW, LoadCursorW, PostMessageW, SetCursor, WM_MOUSEMOVE, WM_NCDESTROY,
            WM_SETCURSOR, WindowFromPoint,
        },
    },
};

const SUBCLASS_ID: usize = 0x4653_4355;

struct CursorImage {
    size: u32,
    hotspot: u32,
    bgra: Vec<u8>,
}

impl CursorImage {
    fn ring(radius: f32, pixels_per_point: f32) -> Self {
        let radius = radius.clamp(0.5, 256.0);
        let white_half = 1.5 * pixels_per_point.clamp(0.5, 8.0);
        let black_half = 0.5 * pixels_per_point.clamp(0.5, 8.0);
        let hotspot = (radius + white_half + 0.5).ceil() as u32;
        let size = hotspot * 2 + 1;
        let mut bgra = Vec::with_capacity((size * size * 4) as usize);
        for y in 0..size {
            for x in 0..size {
                let distance = (x as f32 - hotspot as f32).hypot(y as f32 - hotspot as f32);
                let edge = (distance - radius).abs();
                let white = (white_half + 0.5 - edge).clamp(0.0, 1.0);
                let black = (black_half + 0.5 - edge).clamp(0.0, 1.0);
                let rgb = (255.0 * white * (1.0 - black)).round() as u8;
                let alpha = (255.0 * (black + white * (1.0 - black))).round() as u8;
                bgra.extend_from_slice(&[rgb, rgb, rgb, alpha]);
            }
        }
        Self {
            size,
            hotspot,
            bgra,
        }
    }

    fn create(&self) -> windows::core::Result<OwnedCursor> {
        unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: self.size as i32,
                    biHeight: -(self.size as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let color = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            std::ptr::copy_nonoverlapping(self.bgra.as_ptr(), bits.cast(), self.bgra.len());
            // CreateBitmap uses word-aligned, monochrome scanlines.
            let stride = self.size.div_ceil(16) as usize * 2;
            let mut mask_bits = vec![0_u8; stride * self.size as usize];
            for y in 0..self.size as usize {
                for x in 0..self.size as usize {
                    if self.bgra[(y * self.size as usize + x) * 4 + 3] == 0 {
                        mask_bits[y * stride + x / 8] |= 0x80 >> (x % 8);
                    }
                }
            }
            let mask = CreateBitmap(
                self.size as i32,
                self.size as i32,
                1,
                1,
                Some(mask_bits.as_ptr().cast()),
            );
            let cursor = if mask.is_invalid() {
                Err(windows::core::Error::from_win32())
            } else {
                CreateIconIndirect(&ICONINFO {
                    fIcon: false.into(),
                    xHotspot: self.hotspot,
                    yHotspot: self.hotspot,
                    hbmMask: mask,
                    hbmColor: color,
                })
                .map(|icon| OwnedCursor(HCURSOR(icon.0)))
            };
            let _ = DeleteObject(color.into());
            if !mask.is_invalid() {
                let _ = DeleteObject(mask.into());
            }
            cursor
        }
    }
}

struct OwnedCursor(HCURSOR);
impl Drop for OwnedCursor {
    fn drop(&mut self) {
        unsafe {
            if GetCursor() == self.0 {
                SetCursor(LoadCursorW(None, IDC_ARROW).ok());
            }
            let _ = DestroyCursor(self.0);
        }
    }
}

struct State {
    window: HWND,
    cursor: Option<OwnedCursor>,
    key: Option<(u32, u32)>,
    enabled: bool,
    pixels_per_point: f32,
    excluded: Vec<Rect>,
}

pub struct BrushCursor {
    // The address passed to SetWindowSubclass must remain stable when ScreenText moves.
    state: Box<State>,
}

impl BrushCursor {
    pub fn new(window: NativeWindow) -> windows::core::Result<Self> {
        let mut state = Box::new(State {
            window: HWND(window.0 as _),
            cursor: None,
            key: None,
            enabled: false,
            pixels_per_point: 1.0,
            excluded: Vec::new(),
        });
        unsafe {
            SetWindowSubclass(
                state.window,
                Some(cursor_proc),
                SUBCLASS_ID,
                std::ptr::from_mut(state.as_mut()) as usize,
            )
            .ok()?;
        }
        Ok(Self { state })
    }

    pub fn update(&mut self, radius: Option<f32>, pixels_per_point: f32, excluded: Vec<Rect>) {
        let state = &mut self.state;
        state.enabled = radius.is_some();
        state.pixels_per_point = pixels_per_point;
        state.excluded = excluded;
        if let Some(radius) = radius {
            let physical_radius = radius * pixels_per_point;
            let key = (physical_radius.to_bits(), pixels_per_point.to_bits());
            if state.key != Some(key) {
                // Cache creation failures too; retain a visible system fallback.
                state.key = Some(key);
                state.cursor = CursorImage::ring(physical_radius, pixels_per_point)
                    .create()
                    .ok();
            }
        }
        let mut point = POINT::default();
        let owns_pointer = unsafe {
            GetCursorPos(&mut point).is_ok()
                && (WindowFromPoint(point) == state.window || GetCapture() == state.window)
        };
        if !state.window.is_invalid() && owns_pointer {
            // eframe applies its fallback cursor after App::update. Reassert ours afterwards,
            // including when the brush size changes without any mouse motion.
            unsafe {
                let _ = PostMessageW(
                    Some(state.window),
                    WM_SETCURSOR,
                    WPARAM(state.window.0 as usize),
                    LPARAM((WM_MOUSEMOVE << 16 | HTCLIENT) as isize),
                );
            }
        }
    }
}

impl Drop for BrushCursor {
    fn drop(&mut self) {
        unsafe {
            if !self.state.window.is_invalid() {
                let _ = RemoveWindowSubclass(self.state.window, Some(cursor_proc), SUBCLASS_ID);
            }
        }
    }
}

unsafe extern "system" fn cursor_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    if message == WM_NCDESTROY {
        unsafe {
            (*(data as *mut State)).window = HWND::default();
            let _ = RemoveWindowSubclass(window, Some(cursor_proc), SUBCLASS_ID);
        }
    } else if message == WM_SETCURSOR
        && wparam.0 == window.0 as usize
        && (lparam.0 as u32 & 0xffff) == HTCLIENT
    {
        // Runs on the same GUI thread as update; never lock egui or wait for rendering here.
        let state = unsafe { &*(data as *const State) };
        let mut point = POINT::default();
        // A queued refresh may arrive after the pointer has entered another window.
        if unsafe {
            GetCursorPos(&mut point).is_err()
                || (WindowFromPoint(point) != window && GetCapture() != window)
        } {
            return LRESULT(0);
        }
        if state.enabled
            && let Some(cursor) = &state.cursor
        {
            unsafe {
                if ScreenToClient(window, &mut point).as_bool() {
                    let position =
                        Pos2::new(point.x as f32, point.y as f32) / state.pixels_per_point;
                    if !state.excluded.iter().any(|rect| rect.contains(position)) {
                        SetCursor(Some(cursor.0));
                        return LRESULT(1);
                    }
                }
            }
        }
    }
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{
        Graphics::Gdi::{BITMAP, GetObjectW},
        UI::WindowsAndMessaging::GetIconInfo,
    };

    #[test]
    fn native_ring_preserves_brush_diameter_hotspot_alpha_and_dpi() {
        for pixels_per_point in [1.0, 1.25, 1.5, 2.0] {
            for width in [1.0, 3.0, 18.0, 44.0, 80.0] {
                let radius = width * 0.5;
                let image = CursorImage::ring(radius, pixels_per_point);
                assert_eq!(image.size, image.hotspot * 2 + 1);
                let pixel = |x: u32, y: u32| -> &[u8] {
                    let start = ((y * image.size + x) * 4) as usize;
                    &image.bgra[start..start + 4]
                };
                assert_eq!(pixel(0, 0), &[0, 0, 0, 0]);
                let edge_x = image.hotspot + radius.round() as u32;
                assert!(pixel(edge_x, image.hotspot)[3] > 200);
                for y in 0..image.size {
                    for x in 0..image.size {
                        assert_eq!(pixel(x, y), pixel(image.size - 1 - x, y));
                        assert_eq!(pixel(x, y), pixel(x, image.size - 1 - y));
                        assert!(pixel(x, y)[0] <= pixel(x, y)[3]);
                    }
                }
                let cursor = image.create().unwrap();
                let mut info = ICONINFO::default();
                unsafe {
                    GetIconInfo(cursor.0.into(), &mut info).unwrap();
                    assert!(!info.fIcon.as_bool());
                    assert_eq!(
                        (info.xHotspot, info.yHotspot),
                        (image.hotspot, image.hotspot)
                    );
                    let mut bitmap = BITMAP::default();
                    assert_ne!(
                        GetObjectW(
                            info.hbmColor.into(),
                            size_of::<BITMAP>() as i32,
                            Some(std::ptr::from_mut(&mut bitmap).cast())
                        ),
                        0
                    );
                    assert_eq!(
                        (bitmap.bmWidth, bitmap.bmHeight),
                        (image.size as i32, image.size as i32)
                    );
                    let _ = DeleteObject(info.hbmColor.into());
                    let _ = DeleteObject(info.hbmMask.into());
                }
            }
        }
    }
}
