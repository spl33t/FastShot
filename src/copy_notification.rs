use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    mem::size_of,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, w},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Notice {
    Copied { text: bool, saved: Option<PathBuf> },
    Saved { path: PathBuf, video: bool },
}

impl Notice {
    fn file(&self) -> Option<&Path> {
        match self {
            Self::Copied { saved, .. } => saved.as_deref(),
            Self::Saved { path, .. } => Some(path),
        }
    }

    fn message(&self) -> &'static str {
        match self {
            Self::Copied { text: true, .. } => "Текст скопирован в буфер",
            Self::Copied { saved: Some(_), .. } => "Скриншот скопирован в буфер и сохранён",
            Self::Copied { .. } => "Скриншот скопирован в буфер",
            Self::Saved { video: true, .. } => "Видео сохранено",
            Self::Saved { .. } => "Скриншот сохранён",
        }
    }
}

const fn rgb(red: u32, green: u32, blue: u32) -> COLORREF {
    COLORREF(red | green << 8 | blue << 16)
}
const BACKGROUND: COLORREF = rgb(250, 250, 253);
const INK: COLORREF = rgb(35, 32, 48);
const MUTED: COLORREF = rgb(106, 102, 120);
const ACCENT: COLORREF = rgb(113, 55, 225);

fn paint_background(window: HWND, dc: HDC) {
    unsafe {
        let mut rect = RECT::default();
        let _ = GetClientRect(window, &mut rect);
        SetDCBrushColor(dc, BACKGROUND);
        FillRect(dc, &rect, HBRUSH(GetStockObject(DC_BRUSH).0));
        let pen = CreatePen(PS_SOLID, 1, rgb(218, 214, 231));
        let old_pen = SelectObject(dc, pen.into());
        let old_brush = SelectObject(dc, GetStockObject(HOLLOW_BRUSH));
        let corner = (14 * GetDpiForWindow(window) / 96) as i32;
        let _ = RoundRect(dc, 0, 0, rect.right, rect.bottom, corner, corner);
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        let _ = DeleteObject(pen.into());
    }
}

/// A clickable acknowledgement owned by the tray, without foreground activation.
pub struct CopyNotification {
    window: HWND,
    title: HWND,
    message: HWND,
    detail: HWND,
    action: HWND,
    close: HWND,
    icon: HWND,
    fonts: Vec<HFONT>,
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(window, &mut paint);
                paint_background(window, dc);
                let _ = EndPaint(window, &paint);
                LRESULT(0)
            }
            WM_ERASEBKGND | WM_PRINTCLIENT => {
                paint_background(window, HDC(wp.0 as *mut _));
                LRESULT(1)
            }
            WM_TIMER => {
                let _ = KillTimer(Some(window), 1);
                let _ = ShowWindow(window, SW_HIDE);
                LRESULT(0)
            }
            WM_LBUTTONUP | WM_COMMAND => {
                if message == WM_COMMAND && wp.0 & 0xffff == 5 {
                    let _ = KillTimer(Some(window), 1);
                    let _ = ShowWindow(window, SW_HIDE);
                    return LRESULT(0);
                }
                if let Some(path) =
                    (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Option<PathBuf>).as_ref()
                    && let Some(path) = path
                {
                    crate::native::reveal_file(path);
                    let _ = KillTimer(Some(window), 1);
                    let _ = ShowWindow(window, SW_HIDE);
                }
                LRESULT(0)
            }
            WM_NCDESTROY => {
                let data = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut Option<PathBuf>;
                if !data.is_null() {
                    drop(Box::from_raw(data));
                }
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                DefWindowProcW(window, message, wp, lp)
            }
            WM_SETCURSOR => {
                let file = matches!(
                    (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Option<PathBuf>).as_ref(),
                    Some(Some(_))
                );
                if file || GetDlgCtrlID(HWND(wp.0 as *mut _)) == 5 {
                    if let Ok(cursor) = LoadCursorW(None, IDC_HAND) {
                        SetCursor(Some(cursor));
                    }
                    return LRESULT(1);
                }
                DefWindowProcW(window, message, wp, lp)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_CTLCOLORSTATIC => {
                let dc = HDC(wp.0 as *mut _);
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(
                    dc,
                    match GetDlgCtrlID(HWND(lp.0 as *mut _)) {
                        2 => INK,
                        4 => ACCENT,
                        _ => MUTED,
                    },
                );
                SetDCBrushColor(dc, BACKGROUND);
                LRESULT(GetStockObject(DC_BRUSH).0 as isize)
            }
            WM_CLOSE => {
                let _ = ShowWindow(window, SW_HIDE);
                LRESULT(0)
            }
            _ => DefWindowProcW(window, message, wp, lp),
        }
    }
}

impl CopyNotification {
    pub fn new() -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance.into(),
                lpszClassName: w!("FastShotCopyNotification"),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            RegisterClassW(&class);
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                class.lpszClassName,
                w!("FastShot — скопировано"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance.into()),
                None,
            )?;
            SetWindowLongPtrW(
                window,
                GWLP_USERDATA,
                Box::into_raw(Box::new(None::<PathBuf>)) as isize,
            );
            let mut notice = Self {
                window,
                title: HWND::default(),
                message: HWND::default(),
                detail: HWND::default(),
                action: HWND::default(),
                close: HWND::default(),
                icon: HWND::default(),
                fonts: Vec::new(),
            };
            SetPropW(window, w!("FastShot.Notification"), Some(HANDLE(window.0)))?;
            SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA)?;
            // A repeated quick screenshot must not include its previous acknowledgement.
            SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE)?;
            for (target, id, text, style) in [
                (&mut notice.title, 1, "FastShot", 0x4000),
                (&mut notice.message, 2, "", 0x4000),
                (&mut notice.detail, 3, "", 0x4000),
                (&mut notice.action, 4, "Показать в папке  ↗", 0x4000),
                (&mut notice.close, 5, "×", 0x0001), // SS_CENTER
                (&mut notice.icon, 6, "", 0x0003),   // SS_ICON
            ] {
                *target = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("STATIC"),
                    &HSTRING::from(text),
                    WS_CHILD | WS_VISIBLE | WINDOW_STYLE(0x0100 | style), // SS_NOTIFY
                    0,
                    0,
                    1,
                    1,
                    Some(window),
                    Some(HMENU(id as *mut _)),
                    Some(instance.into()),
                    None,
                )?;
            }
            Ok(notice)
        }
    }

    pub fn show(&mut self, notice: &Notice) -> Result<()> {
        unsafe {
            *(GetWindowLongPtrW(self.window, GWLP_USERDATA) as *mut Option<PathBuf>) =
                notice.file().map(Path::to_owned);
            SetWindowTextW(
                self.window,
                if matches!(notice, Notice::Copied { .. }) {
                    w!("FastShot — скопировано")
                } else {
                    w!("FastShot — сохранено")
                },
            )?;
            let mut point = POINT::default();
            GetCursorPos(&mut point)?;
            let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(monitor, &mut info).ok()?;
            let mut dpi = 96;
            let mut dpi_y = 96;
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
            let scale = |value: i32| value * dpi as i32 / 96;
            let work = info.rcWork;
            let width = scale(440).min(work.right - work.left - scale(16));
            let height = scale(if notice.file().is_some() { 124 } else { 96 });
            let fonts: Vec<_> = [(12, 600), (14, 600), (12, 400), (18, 400)]
                .into_iter()
                .map(|(size, weight)| {
                    let mut font = LOGFONTW {
                        lfHeight: -scale(size),
                        lfWeight: weight,
                        lfQuality: CLEARTYPE_QUALITY,
                        ..Default::default()
                    };
                    for (target, source) in
                        font.lfFaceName.iter_mut().zip("Segoe UI".encode_utf16())
                    {
                        *target = source;
                    }
                    CreateFontIndirectW(&font)
                })
                .collect();
            if fonts.iter().any(|font| font.is_invalid()) {
                for font in fonts {
                    let _ = DeleteObject(font.into());
                }
                bail!("Не удалось создать шрифт уведомления");
            }
            for (window, x, y, width, height, font) in [
                (
                    self.title,
                    scale(68),
                    scale(14),
                    width - scale(112),
                    scale(18),
                    fonts[0],
                ),
                (
                    self.message,
                    scale(68),
                    scale(36),
                    width - scale(84),
                    scale(22),
                    fonts[1],
                ),
                (
                    self.detail,
                    scale(68),
                    scale(64),
                    width - scale(84),
                    scale(18),
                    fonts[2],
                ),
                (
                    self.action,
                    scale(68),
                    scale(90),
                    width - scale(84),
                    scale(20),
                    fonts[0],
                ),
                (
                    self.close,
                    width - scale(36),
                    scale(10),
                    scale(24),
                    scale(28),
                    fonts[3],
                ),
                (
                    self.icon,
                    scale(16),
                    scale(16),
                    scale(40),
                    scale(40),
                    fonts[0],
                ),
            ] {
                SetWindowPos(
                    window,
                    None,
                    x,
                    y,
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )?;
                SendMessageW(
                    window,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(1)),
                );
            }
            for font in std::mem::replace(&mut self.fonts, fonts) {
                let _ = DeleteObject(font.into());
            }
            // This resource is compiled from assets/fastshot.ico, whose frames
            // match assets/app-branding/sizes/app-icon/*.png.
            SendMessageW(
                self.icon,
                STM_SETICON,
                Some(WPARAM(
                    crate::native::application_icon(scale(40))?.0 as usize,
                )),
                None,
            );
            SetWindowTextW(self.message, &HSTRING::from(notice.message()))?;
            let detail = notice
                .file()
                .map(|path| {
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                })
                .unwrap_or_else(|| "Можно вставить в другое приложение".into());
            SetWindowTextW(self.detail, &HSTRING::from(detail))?;
            let _ = ShowWindow(
                self.action,
                if notice.file().is_some() {
                    SW_SHOWNOACTIVATE
                } else {
                    SW_HIDE
                },
            );
            let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, scale(14), scale(14));
            if SetWindowRgn(self.window, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
            }
            SetWindowPos(
                self.window,
                Some(HWND_TOPMOST),
                work.right - width - scale(12),
                work.bottom - height - scale(12),
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
            SetTimer(
                Some(self.window),
                1,
                if notice.file().is_some() { 6000 } else { 2400 },
                None,
            );
            Ok(())
        }
    }
    pub fn hide(&self) {
        unsafe {
            let _ = ShowWindow(self.window, SW_HIDE);
        }
    }

    // Render in the window's own process: capture exclusion deliberately hides
    // notifications from desktop screenshots and video, including QA captures.
    fn render_preview(&self, path: &Path) -> Result<()> {
        unsafe {
            let mut rect = RECT::default();
            GetClientRect(self.window, &mut rect)?;
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                bail!("Не удалось создать буфер уведомления");
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: rect.right,
                    biHeight: -rect.bottom,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bitmap) => bitmap,
                Err(error) => {
                    let _ = DeleteDC(dc);
                    return Err(error.into());
                }
            };
            let previous = SelectObject(dc, bitmap.into());
            SendMessageW(
                self.window,
                WM_PRINT,
                Some(WPARAM(dc.0 as usize)),
                Some(LPARAM(
                    (PRF_CLIENT | PRF_ERASEBKGND | PRF_CHILDREN) as isize,
                )),
            );
            let _ = GdiFlush();
            let mut pixels = std::slice::from_raw_parts(
                bits.cast::<u8>(),
                rect.right as usize * rect.bottom as usize * 4,
            )
            .to_vec();
            SelectObject(dc, previous);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
                pixel[3] = 255;
            }
            image::RgbaImage::from_raw(rect.right as u32, rect.bottom as u32, pixels)
                .context("Некорректный буфер уведомления")?
                .save(path)?;
        }
        Ok(())
    }
}

pub fn preview(directory: &Path) -> Result<()> {
    std::fs::create_dir_all(directory)?;
    let mut window = CopyNotification::new()?;
    let screenshot = directory.join("FastShot-2026-12-13-165400-123.png");
    for (name, notice) in [
        (
            "screenshot",
            Notice::Saved {
                path: screenshot.clone(),
                video: false,
            },
        ),
        (
            "copied-saved",
            Notice::Copied {
                text: false,
                saved: Some(screenshot),
            },
        ),
        (
            "video",
            Notice::Saved {
                path: directory.join("FastShot-2026-12-13-165400-123.mp4"),
                video: true,
            },
        ),
        (
            "copied",
            Notice::Copied {
                text: false,
                saved: None,
            },
        ),
        (
            "text",
            Notice::Copied {
                text: true,
                saved: None,
            },
        ),
    ] {
        window.show(&notice)?;
        window.render_preview(&directory.join(format!("{name}.png")))?;
    }
    Ok(())
}

impl Drop for CopyNotification {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.window);
            for font in self.fonts.drain(..) {
                let _ = DeleteObject(font.into());
            }
        }
    }
}
