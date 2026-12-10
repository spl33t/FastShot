use anyhow::{Context, Result, bail};
use image::RgbaImage;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, Win32WindowHandle, WindowHandle, WindowsDisplayHandle,
};
use std::{
    mem::size_of,
    num::NonZeroIsize,
    os::windows::process::CommandExt,
    process::{Child, Command},
    sync::atomic::{AtomicBool, AtomicIsize, Ordering},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

pub struct Capture {
    pub image: RgbaImage,
    pub x: i32,
    pub y: i32,
}
struct CaptureResources {
    screen: HDC,
    memory: HDC,
    bitmap: HBITMAP,
}
impl Drop for CaptureResources {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.memory);
            ReleaseDC(None, self.screen);
        }
    }
}
pub fn capture_desktop() -> Result<Capture> {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let height = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if width <= 0 || height <= 0 {
            bail!("Не удалось определить размер рабочего стола")
        }
        let screen = GetDC(None);
        if screen.0.is_null() {
            bail!("Не удалось получить рабочий стол")
        }
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let resources = CaptureResources {
            screen,
            memory,
            bitmap,
        };
        if memory.0.is_null() || bitmap.0.is_null() {
            bail!("Недостаточно памяти для снимка")
        }
        let previous = SelectObject(memory, bitmap.into());
        let copied = BitBlt(
            memory,
            0,
            0,
            width,
            height,
            Some(screen),
            x,
            y,
            SRCCOPY | CAPTUREBLT,
        );
        SelectObject(memory, previous);
        copied.context("Ошибка захвата рабочего стола")?;
        let mut bytes = vec![0; width as usize * height as usize * 4];
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        if GetDIBits(
            screen,
            bitmap,
            0,
            height as u32,
            Some(bytes.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        ) != height
        {
            bail!("Не удалось прочитать снимок")
        }
        for pixel in bytes.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        drop(resources);
        Ok(Capture {
            image: RgbaImage::from_raw(width as u32, height as u32, bytes)
                .context("Некорректный снимок")?,
            x,
            y,
        })
    }
}

#[derive(Clone, Copy)]
pub struct NativeWindow(pub isize);
impl HasWindowHandle for NativeWindow {
    fn window_handle(&self) -> std::result::Result<WindowHandle<'_>, HandleError> {
        let hwnd = NonZeroIsize::new(self.0).ok_or(HandleError::Unavailable)?;
        Ok(unsafe {
            WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(hwnd)))
        })
    }
}
impl HasDisplayHandle for NativeWindow {
    fn display_handle(&self) -> std::result::Result<DisplayHandle<'_>, HandleError> {
        Ok(unsafe {
            DisplayHandle::borrow_raw(RawDisplayHandle::Windows(WindowsDisplayHandle::new()))
        })
    }
}
pub fn configure_overlay(window: NativeWindow, x: i32, y: i32, width: i32, height: i32) {
    unsafe {
        let hwnd = HWND(window.0 as *mut std::ffi::c_void);
        SetWindowLongPtrW(hwnd, GWL_STYLE, WS_POPUP.0 as isize);
        SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            (WS_EX_TOPMOST | WS_EX_TOOLWINDOW).0 as isize,
        );
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            width,
            height,
            SWP_FRAMECHANGED | SWP_SHOWWINDOW,
        );
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn enforce_overlay_style(window: NativeWindow) -> bool {
    unsafe {
        let hwnd = HWND(window.0 as *mut std::ffi::c_void);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let extended = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let desired = (style & !(WS_OVERLAPPEDWINDOW.0 as isize)) | WS_POPUP.0 as isize;
        let desired_extended = (extended & !((WS_EX_APPWINDOW | WS_EX_WINDOWEDGE).0 as isize))
            | WS_EX_TOOLWINDOW.0 as isize;
        if style == desired && extended == desired_extended {
            return false;
        }
        SetWindowLongPtrW(hwnd, GWL_STYLE, desired);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired_extended);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        true
    }
}

pub const CAPTURE_MESSAGE: u32 = WM_APP + 2;
const TRAY_CALLBACK: u32 = WM_APP + 1;
const MENU_CAPTURE: usize = 1;
const MENU_EXIT: usize = 2;
static HOOK_WINDOW: AtomicIsize = AtomicIsize::new(0);
static F12_DOWN: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn keyboard_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let key = &*(lp.0 as *const KBDLLHOOKSTRUCT);
            if key.vkCode == VK_F12.0 as u32 {
                if wp.0 == WM_KEYUP as usize || wp.0 == WM_SYSKEYUP as usize {
                    if F12_DOWN.swap(false, Ordering::Relaxed) {
                        return LRESULT(1);
                    }
                } else if (wp.0 == WM_KEYDOWN as usize || wp.0 == WM_SYSKEYDOWN as usize)
                    && GetAsyncKeyState(VK_CONTROL.0 as i32) < 0
                    && GetAsyncKeyState(VK_MENU.0 as i32) >= 0
                    && GetAsyncKeyState(VK_SHIFT.0 as i32) >= 0
                {
                    if !F12_DOWN.swap(true, Ordering::Relaxed) {
                        let hwnd =
                            HWND(HOOK_WINDOW.load(Ordering::Relaxed) as *mut std::ffi::c_void);
                        let _ = PostMessageW(Some(hwnd), CAPTURE_MESSAGE, WPARAM(0), LPARAM(0));
                    }
                    return LRESULT(1);
                }
            }
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

struct TrayState {
    icon: HICON,
    data: NOTIFYICONDATAW,
    child: Option<Child>,
    taskbar_message: u32,
    done: bool,
}
impl TrayState {
    fn capture(&mut self) {
        if let Some(child) = &mut self.child
            && matches!(child.try_wait(), Ok(None))
        {
            focus_process(child.id());
            return;
        }
        match std::env::current_exe().and_then(|exe| {
            Command::new(exe)
                .arg("--capture")
                .creation_flags(0x08000000)
                .spawn()
        }) {
            Ok(child) => {
                // The hotkey belongs to the tray process. Let its new overlay
                // activate itself so Escape works before the first mouse click.
                unsafe {
                    let _ = AllowSetForegroundWindow(child.id());
                }
                self.child = Some(child);
            }
            Err(error) => show_error(&format!("Не удалось открыть захват: {error}")),
        }
    }
}
impl Drop for TrayState {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
            let _ = DestroyIcon(self.icon);
        }
        if let Some(child) = &mut self.child
            && matches!(child.try_wait(), Ok(None))
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

unsafe extern "system" fn tray_proc(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if message == WM_NCCREATE {
            let create = &*(lp.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut TrayState;
        if pointer.is_null() {
            return DefWindowProcW(hwnd, message, wp, lp);
        }
        let state = &mut *pointer;
        if message == state.taskbar_message {
            let _ = Shell_NotifyIconW(NIM_ADD, &state.data);
            return LRESULT(0);
        }
        match message {
            WM_HOTKEY | CAPTURE_MESSAGE => {
                state.capture();
                LRESULT(0)
            }
            TRAY_CALLBACK => {
                let notification = lp.0 as u32 & 0xffff;
                match notification {
                    WM_LBUTTONDBLCLK => state.capture(),
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        if let Ok(menu) = CreatePopupMenu() {
                            let _ = AppendMenuW(
                                menu,
                                MF_STRING,
                                MENU_CAPTURE,
                                w!("Сделать скриншот\tCtrl+F12"),
                            );
                            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
                            let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT, w!("Выход"));
                            let mut position = POINT::default();
                            let _ = GetCursorPos(&mut position);
                            let _ = SetForegroundWindow(hwnd);
                            let command = TrackPopupMenu(
                                menu,
                                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                                position.x,
                                position.y,
                                None,
                                hwnd,
                                None,
                            )
                            .0 as usize;
                            let _ = DestroyMenu(menu);
                            if command == MENU_CAPTURE {
                                state.capture();
                            }
                            if command == MENU_EXIT {
                                state.done = true;
                            }
                            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
                        }
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                state.done = true;
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wp, lp),
        }
    }
}

unsafe extern "system" fn focus_window(hwnd: HWND, lp: LPARAM) -> windows::core::BOOL {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == lp.0 as u32 && IsWindowVisible(hwnd).as_bool() {
            let _ = SetForegroundWindow(hwnd);
            return false.into();
        }
        true.into()
    }
}
fn focus_process(pid: u32) {
    unsafe {
        let _ = EnumWindows(Some(focus_window), LPARAM(pid as isize));
    }
}

fn tray_icon() -> Result<HICON> {
    let mut pixels = vec![0_u8; 32 * 32 * 4];
    for y in 0..32 {
        for x in 0..32 {
            let inside = (3..29).contains(&x) && (3..29).contains(&y);
            if inside {
                let i = (y * 32 + x) * 4;
                let white = ((7..25).contains(&x) && (y == 7 || y == 24))
                    || ((7..25).contains(&y) && (x == 7 || x == 24))
                    || ((12..21).contains(&x) && (11..14).contains(&y))
                    || ((15..18).contains(&x) && (12..21).contains(&y));
                pixels[i..i + 4].copy_from_slice(if white {
                    &[255, 255, 255, 255]
                } else {
                    &[194, 106, 82, 255]
                });
            }
        }
    }
    let mask = [0_u8; 128];
    Ok(unsafe { CreateIcon(None, 32, 32, 1, 32, mask.as_ptr(), pixels.as_ptr())? })
}

pub fn run_tray() -> Result<()> {
    unsafe {
        let mutex = CreateMutexW(None, false, w!("Local\\ScreenText.Tray.0.2"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(mutex)?;
            return Ok(());
        }
        let instance = GetModuleHandleW(None)?;
        let icon = tray_icon()?;
        let mut state = Box::new(TrayState {
            icon,
            data: NOTIFYICONDATAW::default(),
            child: None,
            taskbar_message: RegisterWindowMessageW(w!("TaskbarCreated")),
            done: false,
        });
        let class = WNDCLASSW {
            lpfnWndProc: Some(tray_proc),
            hInstance: instance.into(),
            lpszClassName: w!("ScreenTextTrayHost"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.lpszClassName,
            w!("FastShot tray"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            Some((&mut *state as *mut TrayState).cast()),
        )?;
        state.data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        state.data.hWnd = window;
        state.data.uID = 1;
        state.data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        state.data.uCallbackMessage = TRAY_CALLBACK;
        state.data.hIcon = icon;
        for (destination, source) in state
            .data
            .szTip
            .iter_mut()
            .zip("FastShot — Ctrl+F12".encode_utf16())
        {
            *destination = source;
        }
        if !Shell_NotifyIconW(NIM_ADD, &state.data).as_bool() {
            bail!("Не удалось добавить значок в трей")
        }
        let registered =
            RegisterHotKey(Some(window), 1, MOD_CONTROL | MOD_NOREPEAT, VK_F12.0 as u32).is_ok();
        let hook = if !registered {
            HOOK_WINDOW.store(window.0 as isize, Ordering::Relaxed);
            Some(
                SetWindowsHookExW(
                    WH_KEYBOARD_LL,
                    Some(keyboard_hook),
                    Some(instance.into()),
                    0,
                )
                .context("Не удалось включить Ctrl+F12")?,
            )
        } else {
            None
        };
        let mut message = MSG::default();
        loop {
            if state.done {
                break;
            }
            if GetMessageW(&mut message, None, 0, 0).0 <= 0 {
                break;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        if registered {
            let _ = UnregisterHotKey(Some(window), 1);
        }
        if let Some(hook) = hook {
            let _ = UnhookWindowsHookEx(hook);
        }
        let _ = DestroyWindow(window);
        CloseHandle(mutex)?;
        drop(state);
    }
    Ok(())
}

pub fn show_error(message: &str) {
    let text = windows::core::HSTRING::from(message);
    unsafe {
        let _ = MessageBoxW(None, &text, w!("FastShot"), MB_OK | MB_ICONERROR);
    }
}
