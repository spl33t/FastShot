use crate::{
    native,
    settings::{self, Action, AutosaveWhen, Hotkey, Settings},
};
use anyhow::{Context, Result};
use std::{mem::size_of, path::PathBuf};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
        UI::{
            Controls::*, HiDpi::*, Input::KeyboardAndMouse::EnableWindow, WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

const SAVE: usize = 1;
const CANCEL: usize = 2;
const APPLY: usize = 10;
const DEFAULTS: usize = 11;
const BROWSE: usize = 12;
const AUTOSTART: usize = 20;
const FOLDER: usize = 21;
const AUTOSAVE: usize = 22;
const WHEN: usize = 23;
const INCLUDE_CURSOR: usize = 24;
const NOTIFY_COPY: usize = 25;
const TABS: usize = 30;

struct Control {
    window: HWND,
    rect: [i32; 4],
    page: Option<usize>,
}

struct Window {
    settings: Settings,
    window: HWND,
    tabs: HWND,
    controls: Vec<Control>,
    hotkeys: Vec<(Action, HWND)>,
    font: HFONT,
    dpi: i32,
    page: usize,
    status: HWND,
}

impl Window {
    fn scaled(&self, value: i32) -> i32 {
        value * self.dpi / 96
    }

    fn add(
        &mut self,
        class: PCWSTR,
        title: &str,
        style: WINDOW_STYLE,
        id: usize,
        rect: [i32; 4],
        page: Option<usize>,
    ) -> Result<HWND> {
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                &HSTRING::from(title),
                WS_CHILD | WS_VISIBLE | style,
                self.scaled(rect[0]),
                self.scaled(rect[1]),
                self.scaled(rect[2]),
                self.scaled(rect[3]),
                Some(self.window),
                Some(HMENU(id as *mut _)),
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?
        };
        self.controls.push(Control { window, rect, page });
        Ok(window)
    }

    fn label(&mut self, title: &str, rect: [i32; 4], page: usize) -> Result<()> {
        self.add(w!("STATIC"), title, WINDOW_STYLE(0), 0, rect, Some(page))?;
        Ok(())
    }

    fn button(&mut self, title: &str, id: usize, rect: [i32; 4]) -> Result<HWND> {
        self.add(
            w!("BUTTON"),
            title,
            WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            id,
            rect,
            None,
        )
    }

    fn create_controls(&mut self) -> Result<()> {
        self.tabs = self.add(
            WC_TABCONTROLW,
            "",
            WS_TABSTOP | WS_CLIPSIBLINGS,
            TABS,
            [12, 12, 666, 346],
            None,
        )?;
        for (index, title) in ["Основные", "Горячие клавиши"].iter().enumerate()
        {
            let mut title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
            let item = TCITEMW {
                mask: TCIF_TEXT,
                pszText: windows::core::PWSTR(title.as_mut_ptr()),
                ..Default::default()
            };
            unsafe {
                SendMessageW(
                    self.tabs,
                    TCM_INSERTITEMW,
                    Some(WPARAM(index)),
                    Some(LPARAM((&item as *const TCITEMW) as isize)),
                );
            }
        }
        self.add(
            w!("STATIC"),
            "",
            WINDOW_STYLE(0),
            31,
            [16, 38, 658, 316],
            None,
        )?;
        self.add(
            w!("BUTTON"),
            "Запускать FastShot вместе с Windows",
            WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            AUTOSTART,
            [30, 50, 610, 25],
            Some(0),
        )?;
        for (id, title, y) in [
            (INCLUDE_CURSOR, "Сохранять курсор на скриншоте", 80),
            (
                NOTIFY_COPY,
                "Показывать уведомление о копировании в буфер",
                110,
            ),
        ] {
            self.add(
                w!("BUTTON"),
                title,
                WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
                id,
                [30, y, 610, 25],
                Some(0),
            )?;
        }
        self.label("Папка сохранения скриншотов", [30, 151, 600, 20], 0)?;
        self.add(
            w!("EDIT"),
            "",
            WS_TABSTOP | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            FOLDER,
            [30, 175, 515, 26],
            Some(0),
        )?;
        self.add(
            w!("BUTTON"),
            "Обзор…",
            WS_TABSTOP,
            BROWSE,
            [555, 175, 100, 26],
            Some(0),
        )?;
        self.add(
            w!("BUTTON"),
            "Автосохранение скриншотов",
            WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            AUTOSAVE,
            [30, 219, 610, 25],
            Some(0),
        )?;
        self.label("Когда сохранять", [30, 262, 150, 22], 0)?;
        let when = self.add(
            w!("COMBOBOX"),
            "",
            WS_TABSTOP | WINDOW_STYLE(CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0),
            WHEN,
            [185, 258, 470, 160],
            Some(0),
        )?;
        for text in [
            "При копировании готового снимка",
            "Сразу после выделения области",
        ] {
            let text = HSTRING::from(text);
            unsafe {
                SendMessageW(
                    when,
                    CB_ADDSTRING,
                    None,
                    Some(LPARAM(text.as_ptr() as isize)),
                );
            }
        }
        self.label("При копировании сохраняется снимок со всеми правками. После выделения — снимок до редактирования.",
            [30, 296, 615, 42], 0)?;
        self.label(
            "Щёлкните поле и нажмите новое сочетание клавиш. Esc всегда выходит из захвата.",
            [30, 51, 620, 25],
            1,
        )?;
        for (global, title, rect, first_row, rows) in [
            (true, "Захват экрана", [24, 77, 642, 54], 98, 1),
            (false, "Редактор", [24, 140, 642, 208], 162, 7),
        ] {
            self.add(
                w!("BUTTON"),
                title,
                WINDOW_STYLE(BS_GROUPBOX as u32),
                0,
                rect,
                Some(1),
            )?;
            for (order, (index, action)) in Action::ALL
                .into_iter()
                .enumerate()
                .filter(|(_, action)| {
                    matches!(action, Action::Capture | Action::CaptureScreen) == global
                })
                .enumerate()
            {
                let x = 36 + (order / rows) as i32 * 320;
                let y = first_row + (order % rows) as i32 * 26;
                self.label(action.title(), [x, y + 3, 155, 21], 1)?;
                let window = self.add(
                    HOTKEY_CLASSW,
                    "",
                    WS_TABSTOP | WS_BORDER,
                    100 + index,
                    [x + 158, y, 143, 24],
                    Some(1),
                )?;
                unsafe {
                    SendMessageW(window, HKM_SETRULES, Some(WPARAM(0)), Some(LPARAM(0)));
                }
                self.hotkeys.push((action, window));
            }
        }
        self.button("По умолчанию", DEFAULTS, [12, 378, 136, 28])?;
        self.button("Сохранить", SAVE, [365, 378, 100, 28])?;
        self.button("Отмена", CANCEL, [473, 378, 95, 28])?;
        self.button("Применить", APPLY, [576, 378, 102, 28])?;
        self.status = self.add(
            w!("STATIC"),
            "",
            WINDOW_STYLE(0),
            0,
            [160, 381, 195, 22],
            None,
        )?;
        self.set_values();
        self.layout()?;
        self.show_page();
        Ok(())
    }

    fn control(&self, id: usize) -> HWND {
        unsafe { GetDlgItem(Some(self.window), id as i32).unwrap_or_default() }
    }

    fn set_values(&self) {
        unsafe {
            for (id, checked) in [
                (INCLUDE_CURSOR, self.settings.include_cursor),
                (NOTIFY_COPY, self.settings.notify_copy),
            ] {
                SendMessageW(
                    self.control(id),
                    BM_SETCHECK,
                    Some(WPARAM(checked as usize)),
                    None,
                );
            }
            SendMessageW(
                self.control(AUTOSTART),
                BM_SETCHECK,
                Some(WPARAM(self.settings.autostart as usize)),
                None,
            );
            SendMessageW(
                self.control(AUTOSAVE),
                BM_SETCHECK,
                Some(WPARAM(self.settings.autosave as usize)),
                None,
            );
            let _ = SetWindowTextW(
                self.control(FOLDER),
                &HSTRING::from(self.settings.save_directory.as_os_str()),
            );
            SendMessageW(
                self.control(WHEN),
                CB_SETCURSEL,
                Some(WPARAM(usize::from(
                    self.settings.autosave_when == AutosaveWhen::Selection,
                ))),
                None,
            );
            let _ = EnableWindow(self.control(WHEN), self.settings.autosave);
            for (action, window) in &self.hotkeys {
                SendMessageW(
                    *window,
                    HKM_SETHOTKEY,
                    Some(WPARAM(self.settings.binding(*action).packed() as usize)),
                    None,
                );
            }
        }
    }

    fn read_values(&self) -> Settings {
        unsafe {
            let mut text = vec![0u16; GetWindowTextLengthW(self.control(FOLDER)) as usize + 1];
            let count = GetWindowTextW(self.control(FOLDER), &mut text);
            let mut settings = self.settings.clone();
            settings.save_directory =
                PathBuf::from(String::from_utf16_lossy(&text[..count as usize]).trim());
            settings.autostart =
                SendMessageW(self.control(AUTOSTART), BM_GETCHECK, None, None).0 == 1;
            settings.autosave =
                SendMessageW(self.control(AUTOSAVE), BM_GETCHECK, None, None).0 == 1;
            settings.include_cursor =
                SendMessageW(self.control(INCLUDE_CURSOR), BM_GETCHECK, None, None).0 == 1;
            settings.notify_copy =
                SendMessageW(self.control(NOTIFY_COPY), BM_GETCHECK, None, None).0 == 1;
            settings.autosave_when =
                if SendMessageW(self.control(WHEN), CB_GETCURSEL, None, None).0 == 1 {
                    AutosaveWhen::Selection
                } else {
                    AutosaveWhen::Copy
                };
            for (action, window) in &self.hotkeys {
                settings.hotkeys.insert(
                    *action,
                    Hotkey::unpack(SendMessageW(*window, HKM_GETHOTKEY, None, None).0 as u32),
                );
            }
            settings
        }
    }

    fn apply(&mut self) -> Result<()> {
        let settings = self.read_values();
        settings.validate()?;
        std::fs::create_dir_all(&settings.save_directory)
            .context("Не удалось создать папку скриншотов")?;
        let old_startup = settings::startup_command()?;
        let previous = self.settings.clone();
        native::change_capture_hotkeys(self.window, &settings)?;
        if let Err(error) =
            settings::enable_startup(settings.autostart).and_then(|_| settings.save())
        {
            let restored_startup = settings::set_startup_command(old_startup.as_deref());
            let restored_hotkey = native::change_capture_hotkeys(self.window, &previous);
            restored_startup.context(format!("{error:#}. Не удалось восстановить автозапуск"))?;
            restored_hotkey.context(format!(
                "{error:#}. Не удалось восстановить сочетание клавиш"
            ))?;
            return Err(error);
        }
        self.settings = settings;
        if let Some(tray) = native::tray_window() {
            unsafe {
                PostMessageW(Some(tray), native::SETTINGS_CHANGED, WPARAM(0), LPARAM(0))?;
            }
        }
        unsafe {
            SetWindowTextW(self.status, w!("Настройки сохранены"))?;
        }
        Ok(())
    }

    fn show_page(&self) {
        unsafe {
            for control in &self.controls {
                if let Some(page) = control.page {
                    let _ = ShowWindow(
                        control.window,
                        if page == self.page { SW_SHOW } else { SW_HIDE },
                    );
                }
            }
        }
    }

    fn layout(&mut self) -> Result<()> {
        let mut font = LOGFONTW {
            lfHeight: -self.scaled(13),
            ..Default::default()
        };
        for (target, source) in font.lfFaceName.iter_mut().zip("Segoe UI".encode_utf16()) {
            *target = source;
        }
        let new_font = unsafe { CreateFontIndirectW(&font) };
        unsafe {
            for control in &self.controls {
                let [x, y, width, height] = control.rect;
                SetWindowPos(
                    control.window,
                    None,
                    self.scaled(x),
                    self.scaled(y),
                    self.scaled(width),
                    self.scaled(height),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )?;
                SendMessageW(
                    control.window,
                    WM_SETFONT,
                    Some(WPARAM(new_font.0 as usize)),
                    Some(LPARAM(1)),
                );
            }
            if !self.font.0.is_null() {
                let _ = DeleteObject(self.font.into());
            }
        }
        self.font = new_font;
        Ok(())
    }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if message == WM_NCCREATE {
            let create = &*(lp.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(window, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        let pointer = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut Window;
        if pointer.is_null() {
            return DefWindowProcW(window, message, wp, lp);
        }
        let state = &mut *pointer;
        match message {
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN
                if lp.0 == state.control(31).0 as isize
                    || state.controls.iter().any(|control| {
                        control.window.0 as isize == lp.0 && control.page.is_some()
                    }) =>
            {
                SetBkMode(HDC(wp.0 as *mut _), TRANSPARENT);
                LRESULT(GetSysColorBrush(COLOR_WINDOW).0 as isize)
            }
            WM_COMMAND => {
                match wp.0 & 0xffff {
                    SAVE | APPLY => match state.apply() {
                        Ok(()) if wp.0 & 0xffff == SAVE => {
                            let _ = DestroyWindow(window);
                        }
                        Ok(()) => {}
                        Err(error) => {
                            let _ = MessageBoxW(
                                Some(window),
                                &HSTRING::from(format!("{error:#}")),
                                w!("Настройки FastShot"),
                                MB_OK | MB_ICONERROR,
                            );
                        }
                    },
                    CANCEL => {
                        let _ = DestroyWindow(window);
                    }
                    DEFAULTS => {
                        let previous = std::mem::take(&mut state.settings);
                        state.set_values();
                        state.settings = previous;
                    }
                    AUTOSAVE => {
                        let enabled =
                            SendMessageW(state.control(AUTOSAVE), BM_GETCHECK, None, None).0 == 1;
                        let _ = EnableWindow(state.control(WHEN), enabled);
                    }
                    BROWSE => {
                        let current = state.read_values();
                        if let Some(folder) = rfd::FileDialog::new()
                            .set_parent(&native::NativeWindow(window.0 as isize))
                            .set_directory(&current.save_directory)
                            .pick_folder()
                        {
                            let _ = SetWindowTextW(
                                state.control(FOLDER),
                                &HSTRING::from(folder.as_os_str()),
                            );
                        }
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_NOTIFY => {
                let notification = &*(lp.0 as *const NMHDR);
                if notification.idFrom == TABS && notification.code == TCN_SELCHANGE {
                    state.page = SendMessageW(state.tabs, TCM_GETCURSEL, None, None).0 as usize;
                    state.show_page();
                }
                LRESULT(0)
            }
            WM_DPICHANGED => {
                state.dpi = (wp.0 & 0xffff) as i32;
                let rect = &*(lp.0 as *const RECT);
                let _ = SetWindowPos(
                    window,
                    None,
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                let _ = state.layout();
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(window);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            WM_NCDESTROY => {
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                DefWindowProcW(window, message, wp, lp)
            }
            _ => DefWindowProcW(window, message, wp, lp),
        }
    }
}

pub fn run() -> Result<()> {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mutex = CreateMutexW(
            None,
            false,
            &HSTRING::from(format!(
                "Local\\FastShot.Settings.{}",
                Settings::instance_key()?
            )),
        )?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(existing) = FindWindowW(w!("FastShotSettings"), w!("Настройки FastShot"))
            {
                let _ = SetForegroundWindow(existing);
            }
            CloseHandle(mutex)?;
            return Ok(());
        }
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_WIN95_CLASSES,
        })
        .ok()?;
        let mut settings = Settings::load()?;
        settings.autostart = settings::startup_command()?.is_some();
        let mut state = Box::new(Window {
            settings,
            window: HWND::default(),
            tabs: HWND::default(),
            controls: Vec::new(),
            hotkeys: Vec::new(),
            font: HFONT::default(),
            dpi: GetDpiForSystem() as i32,
            page: 0,
            status: HWND::default(),
        });
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(None)?.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
            lpszClassName: w!("FastShotSettings"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut rect = RECT {
            right: state.scaled(690),
            bottom: state.scaled(420),
            ..Default::default()
        };
        AdjustWindowRectExForDpi(
            &mut rect,
            style,
            false,
            WINDOW_EX_STYLE::default(),
            state.dpi as u32,
        )?;
        let window = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            class.lpszClassName,
            w!("Настройки FastShot"),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            rect.right - rect.left,
            rect.bottom - rect.top,
            None,
            None,
            Some(class.hInstance),
            Some((&mut *state as *mut Window).cast()),
        )?;
        state.window = window;
        state.dpi = GetDpiForWindow(window) as i32;
        state.create_controls()?;
        let _ = ShowWindow(window, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(window);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            if !IsDialogMessageW(window, &message).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        let _ = DeleteObject(state.font.into());
        CloseHandle(mutex)?;
    }
    Ok(())
}
