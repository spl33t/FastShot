use anyhow::Result;
use std::mem::size_of;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, w},
};

/// A short acknowledgement owned by the tray, with no foreground activation.
pub struct CopyNotification {
    window: HWND,
    title: HWND,
    message: HWND,
    font: HFONT,
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            WM_TIMER => {
                let _ = KillTimer(Some(window), 1);
                let _ = ShowWindow(window, SW_HIDE);
                LRESULT(0)
            }
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_CTLCOLORSTATIC => {
                SetBkMode(HDC(wp.0 as *mut _), TRANSPARENT);
                SetTextColor(HDC(wp.0 as *mut _), COLORREF(GetSysColor(COLOR_WINDOWTEXT)));
                LRESULT(GetSysColorBrush(COLOR_WINDOW).0 as isize)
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
                hbrBackground: GetSysColorBrush(COLOR_WINDOW),
                ..Default::default()
            };
            RegisterClassW(&class);
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT,
                class.lpszClassName,
                w!("FastShot — скопировано"),
                WS_POPUP | WS_BORDER,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance.into()),
                None,
            )?;
            let mut notice = Self {
                window,
                title: HWND::default(),
                message: HWND::default(),
                font: HFONT::default(),
            };
            SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA)?;
            // A repeated quick screenshot must not include its previous acknowledgement.
            SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE)?;
            for (target, id, text) in [
                (&mut notice.title, 1, "FastShot"),
                (&mut notice.message, 2, ""),
            ] {
                *target = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("STATIC"),
                    &HSTRING::from(text),
                    WS_CHILD | WS_VISIBLE,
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

    pub fn show(&mut self, text: bool) -> Result<()> {
        unsafe {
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
            let width = scale(370).min(work.right - work.left - scale(16));
            let height = scale(78);
            let mut font = LOGFONTW {
                lfHeight: -scale(13),
                ..Default::default()
            };
            for (target, source) in font.lfFaceName.iter_mut().zip("Segoe UI".encode_utf16()) {
                *target = source;
            }
            let replacement = CreateFontIndirectW(&font);
            for (window, y, height) in [(self.title, 10, 19), (self.message, 34, 33)] {
                SetWindowPos(
                    window,
                    None,
                    scale(14),
                    scale(y),
                    width - scale(28),
                    scale(height),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )?;
                SendMessageW(
                    window,
                    WM_SETFONT,
                    Some(WPARAM(replacement.0 as usize)),
                    Some(LPARAM(1)),
                );
            }
            if !self.font.0.is_null() {
                let _ = DeleteObject(self.font.into());
            }
            self.font = replacement;
            SetWindowTextW(
                self.message,
                if text {
                    w!("Текст скопирован в буфер обмена")
                } else {
                    w!("Скриншот скопирован в буфер обмена")
                },
            )?;
            SetWindowPos(
                self.window,
                Some(HWND_TOPMOST),
                work.right - width - scale(12),
                work.bottom - height - scale(12),
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
            SetTimer(Some(self.window), 1, 2400, None);
            Ok(())
        }
    }
    pub fn hide(&self) {
        unsafe {
            let _ = ShowWindow(self.window, SW_HIDE);
        }
    }
}

impl Drop for CopyNotification {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.window);
            if !self.font.0.is_null() {
                let _ = DeleteObject(self.font.into());
            }
        }
    }
}
