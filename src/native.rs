use crate::settings::{Action, Hotkey, Settings};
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
    sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering},
    time::{Duration, Instant},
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

pub fn monitor_rects() -> Vec<[i32; 4]> {
    unsafe extern "system" fn collect(
        _: HMONITOR,
        _: HDC,
        rect: *mut RECT,
        data: LPARAM,
    ) -> windows::core::BOOL {
        unsafe {
            if let Some(rect) = rect.as_ref() {
                let monitors = &mut *(data.0 as *mut Vec<[i32; 4]>);
                monitors.push([rect.left, rect.top, rect.right, rect.bottom]);
            }
        }
        true.into()
    }
    let mut monitors = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM((&mut monitors as *mut Vec<[i32; 4]>) as isize),
        );
    }
    monitors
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
    capture_desktop_with_cursor(false)
}

pub(crate) struct CapturedCursor {
    icon: HICON,
    position: POINT,
    hotspot: POINT,
}

impl CapturedCursor {
    pub(crate) fn current() -> Result<Option<Self>> {
        unsafe {
            let mut cursor = CURSORINFO {
                cbSize: size_of::<CURSORINFO>() as u32,
                ..Default::default()
            };
            GetCursorInfo(&mut cursor)?;
            if cursor.flags != CURSOR_SHOWING {
                return Ok(None);
            }
            let icon = CopyIcon(HICON(cursor.hCursor.0))?;
            let mut info = ICONINFO::default();
            if let Err(error) = GetIconInfo(icon, &mut info) {
                let _ = DestroyIcon(icon);
                return Err(error.into());
            }
            let _ = DeleteObject(info.hbmMask.into());
            if !info.hbmColor.0.is_null() {
                let _ = DeleteObject(info.hbmColor.into());
            }
            Ok(Some(Self {
                icon,
                position: cursor.ptScreenPos,
                hotspot: POINT {
                    x: info.xHotspot as i32,
                    y: info.yHotspot as i32,
                },
            }))
        }
    }
    pub(crate) fn draw(&self, target: HDC, origin: POINT) -> Result<()> {
        unsafe {
            DrawIconEx(
                target,
                self.position.x - origin.x - self.hotspot.x,
                self.position.y - origin.y - self.hotspot.y,
                self.icon,
                0,
                0,
                0,
                None,
                DI_NORMAL,
            )?;
        }
        Ok(())
    }
}
impl Drop for CapturedCursor {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyIcon(self.icon);
        }
    }
}

pub fn capture_desktop_with_cursor(include_cursor: bool) -> Result<Capture> {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let cursor = if include_cursor {
            CapturedCursor::current()?
        } else {
            None
        };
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
        let copied = copied
            .context("Ошибка захвата рабочего стола")
            .and_then(|_| {
                if let Some(cursor) = &cursor {
                    cursor.draw(memory, POINT { x, y })?;
                }
                Ok(())
            });
        SelectObject(memory, previous);
        copied?;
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
pub fn reveal_file(path: &std::path::Path) {
    explorer::reveal_file(path);
}

mod explorer;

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
pub const CAPTURE_MESSAGE: u32 = WM_APP + 2;
const TRAY_CALLBACK: u32 = WM_APP + 1;
const MENU_CAPTURE: usize = 1;
const MENU_EXIT: usize = 2;
const MENU_SETTINGS: usize = 3;
const MENU_DRAW: usize = 4;
pub const SETTINGS_CHANGED: u32 = WM_APP + 3;
pub const CHANGE_HOTKEY: u32 = WM_APP + 4;
pub const COPY_NOTIFICATION: u32 = WM_APP + 5;
pub const UPDATE_COMMAND: u32 = WM_APP + 6;
pub const UPDATE_EXIT: u32 = WM_APP + 7;
const QUERY_HOTKEYS: u32 = WM_APP + 8;
const RESTORE_HOTKEYS: u32 = WM_APP + 9;
const UPDATES_TIMER: usize = 0xf501;
const HOTKEY_RETRY_INTERVAL: Duration = Duration::from_secs(5);
const MENU_QUICK_CAPTURE: usize = 5;
const MENU_VIDEO: usize = 6;
const MENU_OPEN_SAVE_DIRECTORY: usize = 7;
static HOOK_WINDOW: AtomicIsize = AtomicIsize::new(0);
static F12_DOWN: AtomicBool = AtomicBool::new(false);
static HOOK_BINDINGS: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

unsafe extern "system" fn keyboard_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let key = &*(lp.0 as *const KBDLLHOOKSTRUCT);
            if key.vkCode == VK_F12.0 as u32 {
                if wp.0 == WM_KEYUP as usize || wp.0 == WM_SYSKEYUP as usize {
                    if F12_DOWN.swap(false, Ordering::Relaxed) {
                        return LRESULT(1);
                    }
                } else if wp.0 == WM_KEYDOWN as usize || wp.0 == WM_SYSKEYDOWN as usize {
                    for (index, packed) in HOOK_BINDINGS.iter().enumerate() {
                        let packed = packed.load(Ordering::Relaxed);
                        if packed == 0 {
                            continue;
                        }
                        let binding = Hotkey::unpack(packed);
                        if (GetAsyncKeyState(VK_CONTROL.0 as i32) < 0) == binding.control
                            && (GetAsyncKeyState(VK_MENU.0 as i32) < 0) == binding.alt
                            && (GetAsyncKeyState(VK_SHIFT.0 as i32) < 0) == binding.shift
                            && GetAsyncKeyState(VK_LWIN.0 as i32) >= 0
                            && GetAsyncKeyState(VK_RWIN.0 as i32) >= 0
                        {
                            if !F12_DOWN.swap(true, Ordering::Relaxed) {
                                let hwnd =
                                    HWND(HOOK_WINDOW.load(Ordering::Relaxed)
                                        as *mut std::ffi::c_void);
                                let _ = PostMessageW(
                                    Some(hwnd),
                                    CAPTURE_MESSAGE,
                                    WPARAM(index + 1),
                                    LPARAM(0),
                                );
                            }
                            return LRESULT(1);
                        }
                    }
                }
            }
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

pub struct HotkeyRegistration {
    window: HWND,
    hook: Option<HHOOK>,
    id: i32,
}

impl HotkeyRegistration {
    fn new(window: HWND, id: i32, binding: Hotkey) -> Result<Self> {
        unsafe {
            let hook =
                match RegisterHotKey(Some(window), id, binding.modifiers(), binding.key as u32) {
                    Ok(()) => None,
                    // Windows reserves F12 for debuggers. Preserve the existing
                    // fallback for this key, with the user's exact modifier set.
                    Err(_) if binding.key == VK_F12.0 => {
                        HOOK_WINDOW.store(window.0 as isize, Ordering::Relaxed);
                        let hook = SetWindowsHookExW(
                            WH_KEYBOARD_LL,
                            Some(keyboard_hook),
                            Some(GetModuleHandleW(None)?.into()),
                            0,
                        )?;
                        HOOK_BINDINGS[(id - 1) as usize].store(binding.packed(), Ordering::Relaxed);
                        Some(hook)
                    }
                    Err(error) => {
                        return Err(error).context(format!(
                            "Сочетание {} уже занято или зарезервировано Windows",
                            binding.label()
                        ));
                    }
                };
            Ok(Self { window, hook, id })
        }
    }
}

impl Drop for HotkeyRegistration {
    fn drop(&mut self) {
        unsafe {
            if let Some(hook) = self.hook {
                let _ = UnhookWindowsHookEx(hook);
                HOOK_BINDINGS[(self.id - 1) as usize].store(0, Ordering::Relaxed);
                if HOOK_BINDINGS
                    .iter()
                    .all(|binding| binding.load(Ordering::Relaxed) == 0)
                {
                    HOOK_WINDOW.store(0, Ordering::Relaxed);
                    F12_DOWN.store(false, Ordering::Relaxed);
                }
            } else {
                let _ = UnregisterHotKey(Some(self.window), self.id);
            }
        }
    }
}

pub fn tray_window() -> Option<HWND> {
    let title =
        windows::core::HSTRING::from(format!("FastShot tray {}", Settings::instance_key().ok()?));
    unsafe { FindWindowW(w!("ScreenTextTrayHost"), &title).ok() }
}

pub fn change_capture_hotkeys(window: HWND, settings: &Settings) -> Result<()> {
    let binding = settings.binding(Action::Capture);
    if let Some(tray) = tray_window() {
        let changed = unsafe {
            SendMessageW(
                tray,
                CHANGE_HOTKEY,
                Some(WPARAM(binding.packed() as usize)),
                Some(LPARAM(
                    settings.binding(Action::CaptureScreen).packed() as isize
                )),
            )
        };
        if changed.0 == 0 {
            bail!(
                "Не удалось применить сочетания {} и {}: одно из них занято или недоступно.",
                binding.label(),
                settings.binding(Action::CaptureScreen).label()
            );
        }
        Ok(())
    } else {
        // Standalone settings can validate availability without leaving a
        // global registration behind after the window closes.
        drop(register_hotkeys(window, settings)?);
        Ok(())
    }
}

pub fn restore_capture_hotkeys(settings: &Settings) -> Result<()> {
    if let Some(tray) = tray_window() {
        let restored = unsafe {
            SendMessageW(
                tray,
                RESTORE_HOTKEYS,
                Some(WPARAM(settings.binding(Action::Capture).packed() as usize)),
                Some(LPARAM(
                    settings.binding(Action::CaptureScreen).packed() as isize
                )),
            )
        };
        if restored.0 == 0 {
            bail!("Не удалось восстановить прежние настройки горячих клавиш");
        }
    }
    Ok(())
}

pub fn unavailable_capture_hotkeys() -> Option<[bool; 2]> {
    let tray = tray_window()?;
    let mut result = 0usize;
    let success = unsafe {
        SendMessageTimeoutW(
            tray,
            QUERY_HOTKEYS,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            250,
            Some(&mut result),
        )
    };
    (success.0 != 0).then_some([result & 1 != 0, result & 2 != 0])
}

fn is_hotkey_conflict(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<windows::core::Error>()
        .is_some_and(|error| error.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult())
}

fn register_hotkeys(window: HWND, settings: &Settings) -> Result<[HotkeyRegistration; 2]> {
    Ok([
        HotkeyRegistration::new(window, 1, settings.binding(Action::Capture))?,
        HotkeyRegistration::new(window, 2, settings.binding(Action::CaptureScreen))?,
    ])
}

const NOTICE_DATA: usize = 0x46534e31;

// WM_COPYDATA wire layout. Both processes only borrow the payload for the
// duration of SendMessageTimeoutW; no cross-process pointers are retained.
#[repr(C)]
struct NoticePacket {
    tag: usize,
    size: u32,
    bytes: *mut std::ffi::c_void,
}

pub fn notify(notice: crate::copy_notification::Notice) {
    if let Some(tray) = tray_window() {
        let Ok(bytes) = serde_json::to_vec(&notice) else {
            return;
        };
        let data = NoticePacket {
            tag: NOTICE_DATA,
            size: bytes.len() as u32,
            bytes: bytes.as_ptr().cast_mut().cast(),
        };
        unsafe {
            let _ = SendMessageTimeoutW(
                tray,
                WM_COPYDATA,
                WPARAM(0),
                LPARAM((&data as *const NoticePacket) as isize),
                SMTO_ABORTIFHUNG,
                1000,
                None,
            );
        }
    }
}

pub fn quick_capture(settings: &Settings) -> Result<()> {
    let capture = capture_desktop_with_cursor(settings.include_cursor)?;
    let saved = settings
        .autosave
        .then(|| crate::settings::save_screenshot(&capture.image, &settings.save_directory))
        .transpose()?;
    crate::clipboard::copy_image(&capture.image)?;
    if settings.notify_copy {
        notify(crate::copy_notification::Notice::Copied { text: false, saved });
    }
    Ok(())
}

struct TrayState {
    icon: HICON,
    data: NOTIFYICONDATAW,
    child: Option<Child>,
    settings_child: Option<Child>,
    quick_child: Option<Child>,
    settings: Settings,
    hotkeys: [Option<HotkeyRegistration>; 2],
    hotkey_bindings: [Hotkey; 2],
    next_hotkey_retry: Instant,
    copy_notice: Option<crate::copy_notification::CopyNotification>,
    taskbar_message: u32,
    updater: Option<crate::updates::Manager>,
    update_settings: Option<HWND>,
    done: bool,
}
impl TrayState {
    fn arm_timer(&self, window: HWND) {
        let mut delay = self
            .updater
            .as_ref()
            .map_or(Duration::from_secs(30), |updater| {
                updater.poll_interval(self.settings.auto_update)
            });
        if self.hotkey_mask() != 0 {
            delay = delay.min(
                self.next_hotkey_retry
                    .saturating_duration_since(Instant::now()),
            );
        }
        unsafe {
            SetTimer(
                Some(window),
                UPDATES_TIMER,
                delay.as_millis().clamp(1, u32::MAX as u128) as u32,
                None,
            );
        }
    }

    fn hotkey_mask(&self) -> usize {
        usize::from(self.hotkeys[0].is_none()) | (usize::from(self.hotkeys[1].is_none()) << 1)
    }

    fn activate_hotkeys(&mut self, window: HWND, bindings: [Hotkey; 2]) -> Result<()> {
        drop(std::mem::take(&mut self.hotkeys));
        self.hotkey_bindings = bindings;
        self.next_hotkey_retry = Instant::now() + HOTKEY_RETRY_INTERVAL;
        for (index, binding) in bindings.into_iter().enumerate() {
            match HotkeyRegistration::new(window, index as i32 + 1, binding) {
                Ok(registration) => self.hotkeys[index] = Some(registration),
                Err(error) if is_hotkey_conflict(&error) => {}
                Err(error) => return Err(error),
            }
        }
        self.refresh_hotkey_tip();
        Ok(())
    }

    fn refresh_hotkey_tip(&mut self) {
        self.update_tip();
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &self.data);
        }
    }

    fn retry_hotkeys(&mut self, window: HWND) {
        if self.hotkey_mask() == 0 || Instant::now() < self.next_hotkey_retry {
            return;
        }
        self.next_hotkey_retry = Instant::now() + HOTKEY_RETRY_INTERVAL;
        let previous = self.hotkey_mask();
        for (index, binding) in self.hotkey_bindings.into_iter().enumerate() {
            if self.hotkeys[index].is_none() {
                self.hotkeys[index] =
                    HotkeyRegistration::new(window, index as i32 + 1, binding).ok();
            }
        }
        if self.hotkey_mask() != previous {
            self.refresh_hotkey_tip();
        }
    }

    fn poll_updates(&mut self) {
        if self.updater.is_none() {
            self.updater = crate::updates::Manager::new().ok().flatten();
        }
        let auto_update = self.settings.auto_update;
        let capture_active = [&mut self.child, &mut self.quick_child]
            .into_iter()
            .any(|child| {
                child
                    .as_mut()
                    .is_some_and(|child| !matches!(child.try_wait(), Ok(Some(_))))
            });
        let Some(updater) = &mut self.updater else {
            return;
        };
        updater.tick(auto_update);
        if updater.status.phase == crate::updates::Phase::Error {
            self.update_settings = None;
        }
        if updater.ready_for_manual_install(capture_active) {
            match updater.launch_requested(self.update_settings.is_some()) {
                Ok(()) => {
                    if let Some(window) = self.update_settings {
                        unsafe {
                            let _ = PostMessageW(Some(window), UPDATE_EXIT, WPARAM(0), LPARAM(0));
                        }
                    }
                    self.done = true;
                }
                Err(error) => {
                    updater.fail(format!("{error:#}"));
                    self.update_settings = None;
                }
            }
        }
    }

    fn set_hotkeys(&mut self, window: HWND, settings: &Settings) -> Result<()> {
        let bindings = [
            settings.binding(Action::Capture),
            settings.binding(Action::CaptureScreen),
        ];
        if self.hotkey_bindings == bindings {
            return Ok(());
        }
        let previous = self.hotkey_bindings;
        drop(std::mem::take(&mut self.hotkeys));
        match register_hotkeys(window, settings) {
            Ok(hotkey) => {
                self.hotkeys = hotkey.map(Some);
                self.hotkey_bindings = bindings;
                self.refresh_hotkey_tip();
                Ok(())
            }
            Err(error) => {
                self.activate_hotkeys(window, previous).context(format!(
                    "{error:#}. Не удалось восстановить прежние сочетания"
                ))?;
                Err(error)
            }
        }
    }

    fn quick_capture(&mut self) {
        if self
            .quick_child
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
        {
            return;
        }
        match std::env::current_exe().and_then(|exe| {
            Command::new(exe)
                .arg("--quick-capture")
                .creation_flags(0x08000000)
                .spawn()
        }) {
            Ok(child) => self.quick_child = Some(child),
            Err(error) => show_error(&format!("Не удалось сделать снимок всего экрана: {error}")),
        }
    }

    fn notify(&mut self, notice_data: crate::copy_notification::Notice) {
        if matches!(notice_data, crate::copy_notification::Notice::Copied { .. })
            && !self.settings.notify_copy
        {
            return;
        }
        if self.copy_notice.is_none() {
            self.copy_notice = crate::copy_notification::CopyNotification::new().ok();
        }
        if let Some(notice) = &mut self.copy_notice {
            let _ = notice.show(&notice_data);
        }
    }

    fn update_tip(&mut self) {
        self.data.szTip.fill(0);
        let tip = if self.hotkey_mask() != 0 {
            "FastShot — горячая клавиша недоступна; захват и настройки в меню трея".into()
        } else {
            format!(
                "FastShot — {}",
                self.settings.binding(Action::Capture).label()
            )
        };
        for (destination, source) in self.data.szTip.iter_mut().zip(tip.encode_utf16()) {
            *destination = source;
        }
    }

    fn open_save_directory(&self) {
        if let Err(error) = explorer::open_directory(&self.settings.save_directory) {
            show_error(&format!("Не удалось открыть папку сохранения: {error:#}"));
        }
    }

    fn open_settings(&mut self) {
        if let Some(child) = &mut self.settings_child
            && matches!(child.try_wait(), Ok(None))
        {
            focus_process(child.id());
            return;
        }
        match std::env::current_exe().and_then(|exe| {
            Command::new(exe)
                .arg("--settings")
                .creation_flags(0x08000000)
                .spawn()
        }) {
            Ok(child) => {
                unsafe {
                    let _ = AllowSetForegroundWindow(child.id());
                }
                self.settings_child = Some(child);
            }
            Err(error) => show_error(&format!("Не удалось открыть настройки: {error}")),
        }
    }

    fn capture(&mut self, live: bool) {
        self.capture_mode(if live { "--detach" } else { "--capture" });
    }

    fn capture_mode(&mut self, mode: &str) {
        if let Some(child) = &mut self.child
            && matches!(child.try_wait(), Ok(None))
        {
            focus_process(child.id());
            return;
        }
        match std::env::current_exe().and_then(|exe| {
            Command::new(exe)
                .arg(mode)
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
            // Give an active recorder time to finalize its MP4/GIF before exit.
            unsafe extern "system" fn close_child(
                window: HWND,
                parameter: LPARAM,
            ) -> windows::core::BOOL {
                unsafe {
                    let mut process = 0;
                    GetWindowThreadProcessId(window, Some(&mut process));
                    if process == parameter.0 as u32 && IsWindowVisible(window).as_bool() {
                        let mut title = [0u16; 32];
                        let length = GetWindowTextW(window, &mut title);
                        if String::from_utf16_lossy(&title[..length as usize]) == "FastShot" {
                            let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    true.into()
                }
            }
            unsafe {
                let _ = EnumWindows(Some(close_child), LPARAM(child.id() as isize));
            }
            let deadline = Instant::now() + Duration::from_secs(5);
            while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        if let Some(child) = &mut self.quick_child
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
            WM_TIMER if wp.0 == UPDATES_TIMER => {
                state.retry_hotkeys(hwnd);
                state.poll_updates();
                state.arm_timer(hwnd);
                LRESULT(0)
            }
            UPDATE_COMMAND => {
                if let Some(updater) = &mut state.updater {
                    if wp.0 == 1 {
                        updater.check(false);
                    } else if wp.0 == 2 && updater.install() {
                        state.update_settings = Some(HWND(lp.0 as *mut _));
                    }
                }
                // A user command wakes a tray whose next idle timer may be hours away.
                SetTimer(Some(hwnd), UPDATES_TIMER, 1, None);
                LRESULT(0)
            }
            CHANGE_HOTKEY => {
                let mut settings = state.settings.clone();
                settings
                    .hotkeys
                    .insert(Action::Capture, Hotkey::unpack(wp.0 as u32));
                if lp.0 != 0 {
                    settings
                        .hotkeys
                        .insert(Action::CaptureScreen, Hotkey::unpack(lp.0 as u32));
                }
                let changed = state.set_hotkeys(hwnd, &settings).is_ok();
                state.arm_timer(hwnd);
                LRESULT(isize::from(changed))
            }
            QUERY_HOTKEYS => LRESULT(state.hotkey_mask() as isize),
            RESTORE_HOTKEYS => {
                let bindings = [Hotkey::unpack(wp.0 as u32), Hotkey::unpack(lp.0 as u32)];
                let restored = state.activate_hotkeys(hwnd, bindings).is_ok();
                state.arm_timer(hwnd);
                LRESULT(isize::from(restored))
            }
            COPY_NOTIFICATION => {
                state.notify(crate::copy_notification::Notice::Copied {
                    text: wp.0 != 0,
                    saved: None,
                });
                LRESULT(0)
            }
            WM_COPYDATA => {
                if let Some(data) = (lp.0 as *const NoticePacket).as_ref()
                    && data.tag == NOTICE_DATA
                    && !data.bytes.is_null()
                    && data.size <= 65_536
                    && let Ok(notice) = serde_json::from_slice(std::slice::from_raw_parts(
                        data.bytes.cast::<u8>(),
                        data.size as usize,
                    ))
                {
                    state.notify(notice);
                    return LRESULT(1);
                }
                LRESULT(0)
            }
            SETTINGS_CHANGED => {
                match Settings::load().and_then(|settings| {
                    settings.validate()?;
                    state.set_hotkeys(hwnd, &settings)?;
                    state.settings = settings;
                    if !state.settings.notify_copy
                        && let Some(notice) = &state.copy_notice
                    {
                        notice.hide();
                    }
                    state.update_tip();
                    let _ = Shell_NotifyIconW(NIM_MODIFY, &state.data);
                    Ok(())
                }) {
                    Ok(()) => {}
                    Err(error) => show_error(&format!("Не удалось применить настройки: {error:#}")),
                }
                SetTimer(Some(hwnd), UPDATES_TIMER, 1, None);
                LRESULT(0)
            }
            WM_COMMAND if wp.0 & 0xffff == MENU_OPEN_SAVE_DIRECTORY => {
                state.open_save_directory();
                LRESULT(0)
            }
            WM_COMMAND if wp.0 & 0xffff == MENU_SETTINGS => {
                state.open_settings();
                LRESULT(0)
            }
            WM_COMMAND if wp.0 & 0xffff == MENU_DRAW => {
                state.capture(true);
                LRESULT(0)
            }
            WM_COMMAND if wp.0 & 0xffff == MENU_VIDEO => {
                state.capture_mode("--video");
                LRESULT(0)
            }
            WM_HOTKEY | CAPTURE_MESSAGE => {
                if wp.0 == 2 {
                    state.quick_capture();
                } else {
                    state.capture(false);
                }
                LRESULT(0)
            }
            TRAY_CALLBACK => {
                let notification = lp.0 as u32 & 0xffff;
                match notification {
                    WM_LBUTTONDBLCLK => state.capture(false),
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        if let Ok(menu) = CreatePopupMenu() {
                            let _ = AppendMenuW(
                                menu,
                                MF_STRING,
                                MENU_CAPTURE,
                                &windows::core::HSTRING::from(format!(
                                    "Сделать скриншот\t{}",
                                    state.settings.binding(Action::Capture).label()
                                )),
                            );
                            let _ = AppendMenuW(
                                menu,
                                MF_STRING,
                                MENU_QUICK_CAPTURE,
                                &windows::core::HSTRING::from(format!(
                                    "Весь экран без редактора\t{}",
                                    state.settings.binding(Action::CaptureScreen).label()
                                )),
                            );
                            let _ =
                                AppendMenuW(menu, MF_STRING, MENU_DRAW, w!("Рисовать на экране"));
                            let _ = AppendMenuW(
                                menu,
                                MF_STRING,
                                MENU_VIDEO,
                                w!("Записать видео области"),
                            );
                            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
                            let _ = AppendMenuW(
                                menu,
                                MF_STRING,
                                MENU_OPEN_SAVE_DIRECTORY,
                                w!("Открыть папку сохранения"),
                            );
                            let _ = AppendMenuW(menu, MF_STRING, MENU_SETTINGS, w!("Настройки…"));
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
                                state.capture(false);
                            }
                            if command == MENU_EXIT {
                                state.done = true;
                                PostQuitMessage(0);
                            }
                            if command == MENU_OPEN_SAVE_DIRECTORY {
                                state.open_save_directory();
                            }
                            if command == MENU_SETTINGS {
                                state.open_settings();
                            }
                            if command == MENU_DRAW {
                                state.capture(true);
                            }
                            if command == MENU_VIDEO {
                                state.capture_mode("--video");
                            }
                            if command == MENU_QUICK_CAPTURE {
                                state.quick_capture();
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
                // SendMessage can invoke us inside GetMessage's wait. A flag
                // alone does not release that wait when the tray timer sleeps.
                PostQuitMessage(0);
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

pub fn application_icon(size: i32) -> Result<HICON> {
    // Shared resource icons are owned by Windows and must not be destroyed.
    let image = unsafe {
        LoadImageW(
            Some(GetModuleHandleW(None)?.into()),
            windows::core::PCWSTR(std::ptr::without_provenance(1)), // MAKEINTRESOURCEW(1)
            IMAGE_ICON,
            size,
            size,
            LR_SHARED,
        )?
    };
    Ok(HICON(image.0))
}

pub fn set_window_icons(window: HWND) -> Result<()> {
    for (kind, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
        let icon = application_icon(unsafe { GetSystemMetrics(metric) })?;
        unsafe {
            SendMessageW(
                window,
                WM_SETICON,
                Some(WPARAM(kind as usize)),
                Some(LPARAM(icon.0 as isize)),
            );
        }
    }
    Ok(())
}

fn tray_icon() -> Result<HICON> {
    // The tray owns this copy and releases it in TrayState::drop.
    unsafe { Ok(CopyIcon(application_icon(GetSystemMetrics(SM_CXSMICON))?)?) }
}

pub fn run_tray(settings: Settings, apply_pending: bool) -> Result<()> {
    unsafe {
        let instance_key = Settings::instance_key()?;
        let mutex_name = if std::env::var_os("FASTSHOT_CONFIG_DIR").is_some() {
            format!("Local\\FastShot.Tray.{instance_key}")
        } else {
            // Share the normal-instance lock with earlier releases.
            "Local\\ScreenText.Tray.0.2".into()
        };
        let mutex = CreateMutexW(None, false, &windows::core::HSTRING::from(mutex_name))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(mutex)?;
            crate::installation::tray_ready(true);
            return Ok(());
        }
        let mut updater = crate::updates::Manager::new().ok().flatten();
        if apply_pending
            && settings.auto_update
            && crate::updates::automatic_updates_allowed()
            && let Some(manager) = &mut updater
        {
            match manager.apply_pending_on_startup() {
                Ok(true) => {
                    CloseHandle(mutex)?;
                    return Ok(());
                }
                Ok(false) => {}
                Err(error) => manager.fail(format!("Не удалось установить обновление: {error:#}")),
            }
        }
        crate::settings::initialize_first_run(&settings)?;
        let instance = GetModuleHandleW(None)?;
        let icon = tray_icon()?;
        let mut state = Box::new(TrayState {
            icon,
            data: NOTIFYICONDATAW::default(),
            child: None,
            settings_child: None,
            quick_child: None,
            hotkey_bindings: [
                settings.binding(Action::Capture),
                settings.binding(Action::CaptureScreen),
            ],
            settings,
            hotkeys: [None, None],
            next_hotkey_retry: Instant::now() + HOTKEY_RETRY_INTERVAL,
            copy_notice: None,
            taskbar_message: RegisterWindowMessageW(w!("TaskbarCreated")),
            updater,
            update_settings: None,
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
            &windows::core::HSTRING::from(format!("FastShot tray {instance_key}")),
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
        state.update_tip();
        if !Shell_NotifyIconW(NIM_ADD, &state.data).as_bool() {
            bail!("Не удалось добавить значок в трей")
        }
        state.activate_hotkeys(window, state.hotkey_bindings)?;
        crate::installation::tray_ready(false);
        if std::env::args().any(|argument| argument == "--show-settings") {
            state.open_settings();
        }
        // Sleep until work is due.
        SetTimer(Some(window), UPDATES_TIMER, 1, None);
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
        drop(std::mem::take(&mut state.hotkeys));
        let _ = KillTimer(Some(window), UPDATES_TIMER);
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

#[cfg(test)]
mod hotkey_tests {
    use super::*;

    #[test]
    fn occupied_shortcuts_are_recoverable_even_with_error_context() {
        let error: anyhow::Error =
            windows::core::Error::from_hresult(ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult()).into();
        assert!(is_hotkey_conflict(&error.context("Сочетание уже занято")));
        let other: anyhow::Error =
            windows::core::Error::from_hresult(ERROR_NOT_ENOUGH_MEMORY.to_hresult()).into();
        assert!(!is_hotkey_conflict(&other));
        assert!(!is_hotkey_conflict(&anyhow::anyhow!(
            "application initialization failed"
        )));
    }
}
